//! Turns the engine's saved messages into what the page shows for a reopened chat.
use crate::{
    chat::{error_of, output_of, text_of, used},
    record::Record,
    skills,
    undo::Change,
};
use serde::Serialize;
use serde_json::Value;

/// One thing that happened in a saved chat.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Past {
    You {
        text: String,
        /// The skill that was added to the message.
        #[serde(skip_serializing_if = "Option::is_none")]
        skill: Option<String>,
    },
    Thinking { text: String, seconds: u64 },
    Text { message: String, text: String },
    Tool { id: String, name: String, input: Value, ok: bool, output: String },
    Undo { changes: Vec<Change>, undone: bool },
    Shortened,
    Stopped,
    Denied,
    Failed { error: String },
    /// The app or the engine ended in the middle of the reply.
    CutOff,
}

const UNDID: &str = "\n\n(Note: I undid your last file changes: ";
const BACK: &str = "\n\n(Note: I brought back the file changes that I had undone: ";
const END: &str = ". Read files again before relying on them.)";

/// Tells the model, at the end of the person's next message, what happened to its changes.
pub fn note(changes: &[Change], undone: bool) -> String {
    let names: Vec<&str> = changes.iter().take(20).map(|c| c.path.as_str()).collect();
    let more = if changes.len() > 20 { " and others" } else { "" };
    format!("{}{}{more}{END}", if undone { UNDID } else { BACK }, names.join(", "))
}

/// Models that know tools from their training otherwise write commands as text and expect them to run.
pub const NO_TOOLS: &str = "\n\n(Note: You have no tools in this chat. You cannot search this Mac, open files or run commands, and commands you write do not run. If I ask for that, tell me to click \"no access to files\" below the message box and choose what you may use.)";
/// For a chat that got a folder after it had none.
pub const TOOLS: &str = "\n\n(Note: You now have tools in this chat. Use them to search, read and change files and to run commands on this Mac. Do not write commands as text.)";

/// The message as the person wrote it.
fn without_note(text: &str) -> &str {
    let text = [NO_TOOLS, TOOLS].iter().find_map(|note| text.strip_suffix(note)).unwrap_or(text);
    let start = if text.ends_with(END) { text.rfind(UNDID).max(text.rfind(BACK)) } else { None };
    &text[..start.unwrap_or(text.len())]
}

fn seconds(time: &Value) -> u64 {
    let at = |key: &str| time[key].as_f64().unwrap_or(0.0);
    ((at("completed") - at("created")).max(0.0) / 1000.0).round() as u64
}

fn part(message: &str, c: &Value) -> Option<Past> {
    let text = text_of(c, "text");
    match c["type"].as_str()? {
        "reasoning" if !text.trim().is_empty() => Some(Past::Thinking { text, seconds: seconds(&c["time"]) }),
        "text" if !text.trim().is_empty() => Some(Past::Text { message: message.into(), text }),
        "tool" => {
            let state = &c["state"];
            let (ok, output) = match state["status"].as_str() {
                Some("completed") => (true, output_of(&state["content"])),
                Some("error") => (false, error_of(state)),
                _ => (false, String::new()),
            };
            let input = if state["input"].is_object() { state["input"].clone() } else { Value::Object(Default::default()) };
            Some(Past::Tool { id: text_of(c, "id"), name: text_of(c, "name"), input, ok, output })
        }
        _ => None,
    }
}

/// `messages` are oldest first. `record` is what could still be undone.
pub fn past(messages: &[Value], record: Option<&Record>) -> Vec<Past> {
    let mut out = vec![];
    let mut undo = record.map(|r| (r.turn.clone(), Past::Undo { changes: r.changes.clone(), undone: r.undone }));
    let mut turn = String::new();
    let mut open = false;
    for m in messages {
        match m["type"].as_str().unwrap_or_default() {
            "user" => {
                if open {
                    out.push(Past::CutOff);
                }
                if let Some((_, offer)) = undo.take_if(|(of, _)| *of == turn) {
                    out.push(offer);
                }
                (open, turn) = (true, text_of(m, "id"));
                let (text, skill) = skills::split(without_note(m["text"].as_str().unwrap_or_default()));
                out.push(Past::You { text: text.into(), skill: skill.map(str::to_string) });
            }
            "assistant" => {
                open = true;
                let id = text_of(m, "id");
                out.extend(m["content"].as_array().into_iter().flatten().filter_map(|c| part(&id, c)));
            }
            "compaction" => match m["status"].as_str() {
                Some("completed") => out.push(Past::Shortened),
                Some("failed") => out.push(Past::Failed { error: format!("Could not shorten the chat: {}", error_of(m)) }),
                _ => out.push(Past::CutOff),
            },
            "idle" => {
                open = false;
                match m["outcome"].as_str() {
                    Some("interrupted") => {
                        let declined = matches!(out.last(), Some(Past::Tool { ok: false, output, .. }) if output.contains("declined"));
                        out.push(if declined { Past::Denied } else { Past::Stopped });
                    }
                    Some("failed") => out.push(Past::Failed { error: error_of(m) }),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if open {
        out.push(Past::CutOff);
    }
    out.extend(undo.map(|(_, offer)| offer));
    out
}

/// How much of the model's memory the chat fills, if that is known.
pub fn context(messages: &[Value]) -> Option<u64> {
    let last = messages.iter().rev().find(|m| m["tokens"].is_object() && m["type"] == "assistant" || m["status"] == "completed" && m["type"] == "compaction")?;
    (last["type"] == "assistant").then(|| used(&last["tokens"]).0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::{ChangeKind, Point};
    use serde_json::json;

    // Shapes as the engine saved them, without the parts that are not used.
    fn user(id: &str, text: &str) -> Value {
        json!({ "id": id, "type": "user", "text": text, "time": { "created": 1 } })
    }
    fn reply(id: &str, content: Value) -> Value {
        let tokens = json!({ "input": 1000, "output": 20, "reasoning": 5, "cache": { "read": 300, "write": 0 } });
        json!({ "id": id, "type": "assistant", "content": content, "tokens": tokens, "time": { "created": 1, "completed": 2 } })
    }
    fn idle(outcome: &str) -> Value {
        json!({ "id": "msg_i", "type": "idle", "outcome": outcome, "time": { "created": 1 } })
    }
    fn tool(state: Value) -> Value {
        json!({ "type": "tool", "id": "call_1", "name": "shell", "executed": false, "state": state })
    }
    fn text(t: &str) -> Value {
        json!({ "type": "text", "text": t })
    }
    fn you(t: &str) -> Past {
        Past::You { text: t.into(), skill: None }
    }
    fn said(m: &str, t: &str) -> Past {
        Past::Text { message: m.into(), text: t.into() }
    }

    #[test]
    fn a_whole_turn() {
        let thinking = json!({ "type": "reasoning", "text": "let me look", "time": { "created": 1000, "completed": 13400 } });
        let done = tool(json!({ "status": "completed", "input": { "command": "ls" }, "content": [{ "type": "text", "text": "a.txt\n" }] }));
        let messages = [user("u1", "hi"), reply("m1", json!([thinking, done])), reply("m2", json!([text("One file.")])), idle("succeeded")];
        let expected = [
            you("hi"),
            Past::Thinking { text: "let me look".into(), seconds: 12 },
            Past::Tool { id: "call_1".into(), name: "shell".into(), input: json!({ "command": "ls" }), ok: true, output: "a.txt\n".into() },
            said("m2", "One file."),
        ];
        assert_eq!(past(&messages, None), expected);
        assert_eq!(context(&messages), Some(1325));
    }

    #[test]
    fn how_a_turn_ended() {
        let end = |content: Value, last: Value| past(&[user("u1", "hi"), reply("m1", content), last], None).pop().unwrap();
        let aborted = |message: &str| tool(json!({ "status": "error", "input": {}, "error": { "type": "aborted", "message": message } }));
        assert_eq!(end(json!([text("half")]), idle("interrupted")), Past::Stopped);
        assert_eq!(end(json!([aborted("The user declined this tool call")]), idle("interrupted")), Past::Denied);
        assert_eq!(end(json!([aborted("Tool execution interrupted")]), idle("interrupted")), Past::Stopped);
        let mut failed = idle("failed");
        failed["error"] = json!({ "type": "x", "message": "out of memory" });
        assert_eq!(end(json!([]), failed), Past::Failed { error: "out of memory".into() });
        // Denied with a reason goes on.
        let refused = tool(json!({ "status": "error", "input": {}, "error": { "type": "permission.rejected", "message": "other way" } }));
        let messages = [user("u1", "hi"), reply("m1", json!([refused])), reply("m2", json!([text("ok")])), idle("succeeded")];
        assert_eq!(past(&messages, None).last(), Some(&said("m2", "ok")));
    }

    #[test]
    fn a_reply_that_was_cut_off_says_so() {
        let running = tool(json!({ "status": "running", "input": { "command": "ls" } }));
        let messages = [user("u1", "one"), reply("m1", json!([running, text("")])), user("u2", "two"), reply("m2", json!([text("hm")])), idle("succeeded")];
        let seen = past(&messages, None);
        assert!(matches!(&seen[1], Past::Tool { ok: false, output, .. } if output.is_empty()), "{seen:#?}");
        assert_eq!(seen[2..], [Past::CutOff, you("two"), said("m2", "hm")]);
        assert_eq!(past(&messages[..1], None), [you("one"), Past::CutOff]);
        assert_eq!(past(&[], None), []);
    }

    #[test]
    fn a_shortened_chat_keeps_its_messages() {
        let shortened = json!({ "id": "c1", "type": "compaction", "status": "completed", "reason": "manual", "summary": "secret notes" });
        let failed = json!({ "id": "c2", "type": "compaction", "status": "failed", "error": { "type": "x", "message": "too short" } });
        let messages = [user("u1", "hi"), reply("m1", json!([text("yes")])), idle("succeeded"), shortened, idle("succeeded"), failed, idle("succeeded")];
        let seen = past(&messages, None);
        assert_eq!(seen[..3], [you("hi"), said("m1", "yes"), Past::Shortened]);
        assert!(matches!(&seen[3..], [Past::Failed { error }] if error.contains("too short")));
        assert_eq!(context(&messages), None, "unknown until the next reply");
    }

    #[test]
    fn undo_stands_after_its_reply() {
        let changes = vec![Change::new("a.txt", ChangeKind::Changed)];
        let point = Point { id: "1".into(), dir: "/x".into(), copy: "/y".into() };
        let mut record = Record::new("u1".into(), point, changes.clone());
        let messages = [
            user("u1", "one"), reply("m1", json!([text("changed")])), idle("succeeded"),
            reply("m2", json!([text("the command ended")])), idle("succeeded"),
            user("u2", "two"), reply("m3", json!([text("ok")])), idle("succeeded"),
        ];
        let offer = Past::Undo { changes: changes.clone(), undone: false };
        assert_eq!(past(&messages, Some(&record)), [you("one"), said("m1", "changed"), said("m2", "the command ended"), offer.clone(), you("two"), said("m3", "ok")]);
        record.turn = "unknown".into();
        assert_eq!(past(&messages, Some(&record)).last(), Some(&offer));
    }

    #[test]
    fn the_note_to_the_model_is_not_shown() {
        let changes = vec![Change::new("a, b (Note).txt", ChangeKind::Changed); 30];
        for undone in [true, false] {
            let text = format!("next{}", note(&changes, undone));
            assert!(text.contains("a, b (Note).txt") && text.contains("and others"));
            assert_eq!(past(&[user("u1", &text), idle("succeeded")], None), [you("next")]);
        }
        let own = "see (Note: this). Read files again before relying on them.)";
        assert_eq!(without_note(own), own);
    }

    #[test]
    fn notes_about_tools_are_not_shown() {
        for note in [NO_TOOLS, TOOLS] {
            assert_eq!(past(&[user("u1", &format!("next{note}")), idle("succeeded")], None), [Past::You { text: "next".into(), skill: None }]);
        }
    }

    #[test]
    fn a_skill_shows_as_its_name() {
        let skill = "\n\n(Skill \"tidy\": follow these instructions for this request. Its files are in /x.)\n\nSort.\n\n(End of skill \"tidy\".)";
        for after in ["", &note(&[Change::new("a.txt", ChangeKind::Changed)], true)] {
            let messages = [user("u1", &format!("next{skill}{after}")), idle("succeeded")];
            assert_eq!(past(&messages, None), [Past::You { text: "next".into(), skill: Some("tidy".into()) }]);
        }
    }
}
