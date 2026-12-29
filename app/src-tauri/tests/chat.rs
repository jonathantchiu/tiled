mod common;

use app_lib::{
    api::Api,
    ask::Kind,
    chat::{Answer, Blocked, Chat, ChatEvent as E, Level, Mode, Opened, Outcome, Shared, Start},
    history::Past,
    undo::{Change, ChangeKind},
};
use common::Fake;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::symlink, path::PathBuf, time::Duration};
use tokio::{
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    time::{sleep, timeout},
};

struct Setup {
    _temp: tempfile::TempDir,
    fake: Fake,
    chat: Chat,
    events: UnboundedReceiver<E>,
    dir: PathBuf,
    store: PathBuf,
    shared: Shared,
}

async fn setup() -> Setup {
    setup_with(true).await
}

async fn setup_with(folder: bool) -> Setup {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (dir, store) = (base.join("project"), base.join("data/undo"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.txt"), "red").unwrap();
    fs::write(base.join("secret.txt"), "walnut").unwrap();
    symlink("../secret.txt", dir.join("link.txt")).unwrap();
    let fake = Fake::start(store.clone(), "a.txt").await;
    let (tx, events) = unbounded_channel();
    let start = Start { title: "fix it".into(), dir: folder.then(|| dir.clone()), model: "muse".into(), level: Level::High };
    let shared = Shared::new(base.join("data"));
    let chat = Chat::start(Api::new(&fake.url, "pw"), start, shared.clone(), tx).await.unwrap();
    Setup { _temp: temp, fake, chat, events, dir, store, shared }
}

impl Setup {
    /// Waits for the first event that fits, returning everything up to it.
    async fn until(&mut self, what: &str, fits: impl Fn(&E) -> bool) -> Vec<E> {
        let mut seen = vec![];
        loop {
            match timeout(Duration::from_secs(5), self.events.recv()).await {
                Ok(Some(e)) => {
                    let hit = fits(&e);
                    seen.push(e);
                    if hit {
                        return seen;
                    }
                }
                _ => panic!("no {what} after {seen:#?}"),
            }
        }
    }
    /// Drops the chat and opens it again as after a restart of the app.
    async fn reopen(&mut self) -> Opened {
        self.chat.leave();
        self.shared = Shared::new(self.shared.data.clone());
        let (tx, events) = unbounded_channel();
        let (chat, opened) = Chat::open(Api::new(&self.fake.url, "pw"), "ses_1", self.shared.clone(), tx).await.unwrap();
        (self.chat, self.events) = (chat, events);
        opened
    }
    /// One reply that changes a.txt from red to blue.
    async fn change(&mut self) {
        self.chat.send("hi").await.unwrap();
        self.fake.edit("p1", "a.txt");
        self.asked("p1").await;
        self.chat.answer("p1", Answer::Allow).await.unwrap();
        fs::write(self.dir.join("a.txt"), "blue").unwrap();
        self.fake.finish();
        self.ended().await;
    }
    async fn asked(&mut self, id: &str) -> app_lib::ask::Ask {
        match self.until(id, |e| matches!(e, E::Ask { ask } if ask.id == id)).await.pop() {
            Some(E::Ask { ask }) => ask,
            _ => unreachable!(),
        }
    }
    async fn ended(&mut self) -> (Vec<E>, Outcome, Option<String>) {
        let seen = self.until("end", |e| matches!(e, E::Ended { .. })).await;
        let Some(E::Ended { outcome, error }) = seen.last().cloned() else { unreachable!() };
        (seen, outcome, error)
    }
    async fn nothing_for(&mut self, time: Duration) -> Vec<E> {
        sleep(time).await;
        let mut seen = vec![];
        while let Ok(e) = self.events.try_recv() {
            seen.push(e);
        }
        seen
    }
    async fn replied(&self, count: usize) -> Vec<common::Reply> {
        for _ in 0..100 {
            if self.fake.replies().len() >= count {
                return self.fake.replies();
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("only {:?}", self.fake.replies());
    }
    fn copies(&self) -> usize {
        fs::read_dir(&self.store).map(|d| d.count()).unwrap_or(0)
    }
}

fn texts(events: &[E]) -> String {
    events.iter().filter_map(|e| if let E::Text { delta, .. } = e { Some(delta.as_str()) } else { None }).collect()
}

#[tokio::test]
async fn a_folder_chat_starts_in_its_folder() {
    let s = setup().await;
    let body = &s.fake.requests("/api/session")[0];
    assert_eq!(body["location"]["directory"], s.dir.to_str().unwrap());
    assert_eq!(body["model"], json!({ "providerID": "lmstudio", "id": "muse", "variant": "high" }));
    assert_eq!((&body["title"], &body["metadata"]), (&json!("fix it"), &json!({ "app": { "folder": s.dir } })));
    assert!(body["permissions"].is_null());
    s.chat.set_model("qwen", Level::Low).await.unwrap();
    assert_eq!(s.fake.requests("/model")[0]["model"], json!({ "providerID": "lmstudio", "id": "qwen", "variant": "low" }));
}

#[tokio::test]
async fn just_chat_denies_every_action_in_an_empty_folder() {
    let s = setup_with(false).await;
    let place = PathBuf::from(s.fake.requests("/api/session")[0]["location"]["directory"].as_str().unwrap());
    assert!(place.starts_with(s.store.parent().unwrap()));
    assert_eq!(fs::read_dir(place).unwrap().count(), 0);
    let body = &s.fake.requests("/api/session")[0];
    assert_eq!(body["permissions"], json!([{ "action": "*", "resource": "*", "effect": "deny" }]));
    assert_eq!(body["metadata"], json!({ "app": { "folder": null } }));
}

#[tokio::test]
async fn a_reply_arrives_piece_by_piece() {
    let mut s = setup().await;
    s.chat.send("hé").await.unwrap();
    assert_eq!(s.fake.requests("/prompt")[0]["text"], "hé");
    let m = json!({ "assistantMessageID": "m1" });
    s.fake.event("session.step.started", m.clone());
    s.fake.event("session.step.first-token", m.clone());
    s.fake.event("session.reasoning.delta", json!({ "assistantMessageID": "m1", "ordinal": 0, "delta": "hm" }));
    s.fake.text("m1", "Bonjour ");
    s.fake.text("m1", "été 🌞");
    s.fake.event("session.text.ended", json!({ "assistantMessageID": "m1", "ordinal": 0, "text": "Bonjour été 🌞" }));
    sleep(Duration::from_millis(300)).await;
    s.fake.event("session.step.streamed", m);
    s.fake.event("session.step.ended", json!({ "assistantMessageID": "m1", "tokens": { "input": 4000, "output": 20, "reasoning": 10, "cache": { "read": 100, "write": 0 } } }));
    s.fake.finish();
    let (seen, outcome, _) = s.ended().await;
    assert_eq!(outcome, Outcome::Done);
    assert!(matches!(seen[0], E::Reading));
    assert_eq!(texts(&seen), "Bonjour été 🌞");
    assert!(seen.iter().any(|e| matches!(e, E::Thinking { delta } if delta == "hm")));
    assert!(seen.iter().any(|e| matches!(e, E::Context { used: 4130, limit: 65536 })), "{seen:#?}");
    let speed = seen.iter().find_map(|e| if let E::Speed { tokens_per_second } = e { Some(*tokens_per_second) } else { None }).unwrap();
    assert!((40.0..110.0).contains(&speed), "{speed}");
}

#[tokio::test]
async fn other_sessions_are_ignored() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.text("m1", "mine");
    let other = json!({ "type": "session.text.delta", "data": { "sessionID": "ses_2", "assistantMessageID": "m9", "ordinal": 0, "delta": "theirs" } });
    s.fake.raw(&other);
    s.fake.finish();
    assert_eq!(texts(&s.ended().await.0), "mine");
}

#[tokio::test]
async fn tools_are_shown_with_their_output() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    let id = |extra: Value| {
        let mut v = json!({ "assistantMessageID": "m1", "id": "t1" });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    s.fake.event("session.tool.input.started", id(json!({ "name": "shell" })));
    s.fake.event("session.tool.called", id(json!({ "input": { "command": "ls && pwd" } })));
    let source = json!({ "type": "tool", "messageID": "m1", "id": "t1" });
    s.fake.event("permission.asked", json!({ "id": "p1", "action": "shell", "resources": ["ls", "pwd"], "source": source }));
    s.fake.state.lock().unwrap().pending.push(json!({ "id": "p1", "sessionID": "ses_1", "action": "shell", "resources": ["ls", "pwd"], "source": source }));
    let ask = s.asked("p1").await;
    assert_eq!((ask.kind, ask.detail), (Kind::Command, vec!["ls && pwd".to_string()]));
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    s.fake.event("session.tool.success", id(json!({ "content": [{ "type": "text", "text": "a.txt\n" }] })));
    s.fake.finish();
    let (seen, ..) = s.ended().await;
    assert!(seen.iter().any(|e| matches!(e, E::ToolDone { id, ok: true, output } if id == "t1" && output == "a.txt\n")), "{seen:#?}");
}

#[tokio::test]
async fn safe_reads_are_answered_without_asking() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "read", &["a.txt"], Value::Null, false);
    assert_eq!(s.replied(1).await[0].body["decision"], "once");
    s.fake.finish();
    let (seen, ..) = s.ended().await;
    assert!(!seen.iter().any(|e| matches!(e, E::Ask { .. })), "{seen:#?}");
    assert_eq!(s.copies(), 0);
}

#[tokio::test]
async fn an_outside_read_is_asked() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "read", &["link.txt"], Value::Null, false);
    assert_eq!(s.asked("p1").await.kind, Kind::Outside);
    sleep(Duration::from_millis(1500)).await;
    assert!(s.fake.replies().is_empty());
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    assert_eq!(s.fake.replies()[0].body["decision"], "once");
    assert_eq!(s.copies(), 0, "reading needs no copy");
}

#[tokio::test]
async fn the_copy_is_made_before_the_first_approved_change() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    assert_eq!(s.copies(), 0);
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    assert_eq!(s.fake.replies()[0].copied.as_deref(), Some("red"));
    fs::write(s.dir.join("a.txt"), "blue").unwrap();

    // A second change in the same turn keeps the first copy.
    s.fake.edit("p2", "a.txt");
    s.asked("p2").await;
    s.chat.answer("p2", Answer::Allow).await.unwrap();
    assert_eq!(s.fake.replies()[1].copied.as_deref(), Some("red"));
    assert_eq!(s.copies(), 1);
    s.fake.finish();
    let (seen, ..) = s.ended().await;
    let expected = vec![Change::new("a.txt", ChangeKind::Changed)];
    assert!(seen.iter().any(|e| matches!(e, E::UndoReady { changes } if *changes == expected)), "{seen:#?}");

    assert_eq!(s.chat.undo_list().await.unwrap(), expected);
    s.chat.undo(expected.clone()).await.unwrap();
    assert_eq!(fs::read_to_string(s.dir.join("a.txt")).unwrap(), "red");
    // The model must not believe its edit is still there.
    s.chat.send("next").await.unwrap();
    let text = s.fake.requests("/prompt")[1]["text"].as_str().unwrap().to_string();
    assert!(text.starts_with("next") && text.contains("undid") && text.contains("a.txt"), "{text}");
    assert!(s.chat.undo(expected).await.is_err(), "undo during a reply");
}

#[tokio::test]
async fn undo_can_be_undone_from_the_chat() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    fs::write(s.dir.join("a.txt"), "blue").unwrap();
    s.fake.finish();
    s.ended().await;
    for expected in ["red", "blue"] {
        s.chat.undo(s.chat.undo_list().await.unwrap()).await.unwrap();
        assert_eq!(fs::read_to_string(s.dir.join("a.txt")).unwrap(), expected);
    }
    // Back where the model left it, so there is nothing to tell it.
    s.chat.send("next").await.unwrap();
    assert_eq!(s.fake.requests("/prompt")[1]["text"], "next");
}

#[tokio::test]
async fn a_turn_without_changes_leaves_no_copy() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "shell", &["ls"], Value::Null, false);
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    s.fake.finish();
    let (seen, ..) = s.ended().await;
    assert!(!seen.iter().any(|e| matches!(e, E::UndoReady { .. })));
    assert_eq!(s.copies(), 0);
}

#[tokio::test]
async fn denied_changes_make_no_copy() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Deny(None)).await.unwrap();
    assert_eq!(s.fake.replies()[0].body, json!({ "decision": "reject" }));
    let (seen, outcome, _) = s.ended().await;
    assert_eq!(outcome, Outcome::Denied);
    assert!(seen.iter().any(|e| matches!(e, E::Answered { id, allowed: false } if id == "p1")));
    assert_eq!(s.copies(), 0);
}

#[tokio::test]
async fn deny_with_a_reason_sends_it() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Deny(Some("use b.txt".into()))).await.unwrap();
    assert_eq!(s.fake.replies()[0].body, json!({ "decision": "reject", "message": "use b.txt" }));
    s.fake.text("m2", "ok");
    s.fake.finish();
    let (seen, outcome, _) = s.ended().await;
    assert_eq!((texts(&seen).as_str(), outcome), ("ok", Outcome::Done));
    // A blank reason is no reason.
    s.chat.send("again").await.unwrap();
    s.fake.edit("p2", "a.txt");
    s.asked("p2").await;
    s.chat.answer("p2", Answer::Deny(Some("  ".into()))).await.unwrap();
    assert_eq!(s.ended().await.1, Outcome::Denied);
}

#[tokio::test]
async fn allow_edits_covers_edits_only() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::AllowEdits).await.unwrap();
    s.fake.edit("p2", "new.txt");
    assert_eq!(s.replied(2).await[1].body["decision"], "once");

    s.fake.ask("p3", "shell", &["ls"], Value::Null, false);
    s.asked("p3").await;
    s.fake.edit("p4", "link.txt");
    assert_eq!(s.asked("p4").await.kind, Kind::Outside);
    s.fake.edit("p5", ".env");
    assert_eq!(s.asked("p5").await.kind, Kind::Secret);
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(s.fake.replies().len(), 2);
    s.fake.finish();
    s.ended().await;

    // It lasts for the chat, and the next turn still gets its own copy first.
    s.chat.send("more").await.unwrap();
    s.fake.edit("p6", "a.txt");
    assert_eq!(s.replied(3).await[2].copied.as_deref(), Some("red"));
}

#[tokio::test]
async fn allow_edits_on_something_else_allows_only_that() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "shell", &["ls"], Value::Null, false);
    s.asked("p1").await;
    s.chat.answer("p1", Answer::AllowEdits).await.unwrap();
    s.fake.edit("p2", "a.txt");
    s.asked("p2").await;
}

#[tokio::test]
async fn a_request_missed_by_the_live_connection_is_found_once() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "read", &["link.txt"], Value::Null, true);
    let start = std::time::Instant::now();
    s.asked("p1").await;
    assert!(start.elapsed() < Duration::from_secs(2));
    let later = s.nothing_for(Duration::from_millis(2500)).await;
    assert!(!later.iter().any(|e| matches!(e, E::Ask { .. })), "{later:#?}");
}

#[tokio::test]
async fn a_request_the_engine_drops_disappears() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.fake.state.lock().unwrap().pending.clear();
    s.until("answered", |e| matches!(e, E::Answered { id, allowed: false } if id == "p1")).await;
    assert!(s.chat.answer("p1", Answer::Allow).await.is_err());
}

#[tokio::test]
async fn an_answer_counts_once() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    assert!(s.chat.answer("p1", Answer::Allow).await.is_err());
    assert!(s.chat.answer("nope", Answer::Allow).await.is_err());
    assert_eq!(s.fake.replies().len(), 1);
}

#[tokio::test]
async fn a_dropped_connection_is_restored() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.text("m1", "one ");
    s.until("text", |e| matches!(e, E::Text { .. })).await;
    s.fake.drop_events();
    sleep(Duration::from_millis(50)).await;
    s.fake.text("m1", "two "); // nobody hears this
    s.fake.state.lock().unwrap().messages = vec![
        json!({ "type": "assistant", "id": "m1", "time": {}, "content": [{ "type": "text", "text": "one two " }] }),
        json!({ "type": "user", "id": "u1", "text": "hi" }),
    ];
    sleep(Duration::from_millis(1000)).await;
    s.fake.text("m1", "three");
    s.fake.event("session.text.ended", json!({ "assistantMessageID": "m1", "ordinal": 0, "text": "one two three" }));
    s.fake.event("session.text.started", json!({ "assistantMessageID": "m2", "ordinal": 0 }));
    s.fake.text("m2", "four");
    s.fake.finish();
    let (seen, outcome, _) = s.ended().await;
    assert_eq!((texts(&seen).as_str(), outcome), ("two threefour", Outcome::Done), "{seen:#?}");
}

#[tokio::test]
async fn an_end_missed_while_disconnected_is_noticed() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.text("m1", "one ");
    s.until("text", |e| matches!(e, E::Text { .. })).await;
    s.fake.drop_events();
    sleep(Duration::from_millis(50)).await;
    s.fake.finish();
    s.fake.state.lock().unwrap().messages = vec![
        json!({ "type": "assistant", "id": "m2", "time": { "completed": 2 }, "content": [{ "type": "text", "text": "done" }] }),
        json!({ "type": "assistant", "id": "m1", "time": { "completed": 1 }, "content": [{ "type": "text", "text": "one two" }] }),
        json!({ "type": "user", "id": "u1", "text": "hi" }),
        json!({ "type": "assistant", "id": "m0", "time": { "completed": 1 }, "content": [{ "type": "text", "text": "an earlier turn" }] }),
    ];
    let (seen, outcome, _) = s.ended().await;
    assert_eq!((texts(&seen).as_str(), outcome), ("twodone", Outcome::Done), "{seen:#?}");
}

#[tokio::test]
async fn an_engine_that_stops_ends_the_turn() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.fake.die();
    let (_, outcome, error) = s.ended().await;
    assert_eq!(outcome, Outcome::Failed);
    assert!(error.unwrap().contains("engine"));
    assert!(s.fake.replies().is_empty());
    assert!(s.chat.answer("p1", Answer::Allow).await.is_err());
    assert_eq!(s.copies(), 0);
}

#[tokio::test]
async fn the_same_failing_step_three_times_stops_the_turn() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    let fail = |id: &str, command: &str| {
        s.fake.event("session.tool.input.started", json!({ "assistantMessageID": "m", "id": id, "name": "shell" }));
        s.fake.event("session.tool.called", json!({ "assistantMessageID": "m", "id": id, "input": { "command": command } }));
        s.fake.event("session.tool.failed", json!({ "assistantMessageID": "m", "id": id, "error": { "type": "x", "message": "no such file" } }));
    };
    fail("t1", "cat x");
    fail("t2", "cat x");
    fail("t3", "cat y");
    fail("t4", "cat x");
    fail("t5", "cat x");
    sleep(Duration::from_millis(300)).await;
    assert!(s.fake.requests("/interrupt").is_empty());
    fail("t6", "cat x");
    let (seen, outcome, error) = s.ended().await;
    assert_eq!(outcome, Outcome::Failed);
    let error = error.unwrap();
    assert!(error.contains("three times") && error.contains("no such file"), "{error}");
    assert_eq!(seen.iter().filter(|e| matches!(e, E::ToolDone { ok: false, .. })).count(), 6);
    assert_eq!(s.fake.requests("/interrupt").len(), 1);
}

#[tokio::test]
async fn stop_ends_the_turn_and_its_requests() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.stop().await.unwrap();
    assert_eq!(s.ended().await.1, Outcome::Stopped);
    assert!(s.chat.answer("p1", Answer::Allow).await.is_err());
    s.chat.stop().await.unwrap(); // nothing to stop is fine
    s.chat.send("again").await.unwrap();
}

#[tokio::test]
async fn only_one_turn_runs_at_a_time() {
    let mut s = setup().await;
    s.chat.send("one").await.unwrap();
    assert!(s.chat.send("two").await.is_err());
    s.fake.finish();
    s.ended().await;
    s.fake.state.lock().unwrap().refuse_prompts = true;
    assert!(s.chat.send("three").await.is_err());
    s.fake.state.lock().unwrap().refuse_prompts = false;
    s.chat.send("four").await.unwrap();
}

#[tokio::test]
async fn a_model_that_cannot_be_reached_is_reported() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    for attempt in 1..=3 {
        s.fake.event("session.retry.scheduled", json!({ "assistantMessageID": "m", "attempt": attempt, "at": 0, "error": { "type": "x", "message": "connection refused" } }));
    }
    let (_, outcome, error) = s.ended().await;
    assert_eq!(outcome, Outcome::Failed);
    assert!(error.unwrap().contains("connection refused"));
}

#[tokio::test]
async fn a_failed_turn_says_why() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.event("session.execution.failed", json!({ "error": { "type": "x", "message": "out of memory" } }));
    let (_, outcome, error) = s.ended().await;
    assert_eq!((outcome, error.as_deref()), (Outcome::Failed, Some("out of memory")));
}

#[tokio::test]
async fn shortening_is_reported() {
    let mut s = setup().await;
    s.chat.shorten().await.unwrap();
    assert_eq!(s.fake.requests("/compact").len(), 1);
    assert!(s.chat.send("hi").await.is_err(), "still shortening");
    s.fake.event("session.compaction.ended", json!({ "reason": "manual", "text": "summary" }));
    s.until("shortened", |e| matches!(e, E::Shortened)).await;
    s.chat.send("hi").await.unwrap();
    s.fake.finish();
    s.ended().await;
    s.chat.shorten().await.unwrap();
    s.fake.event("session.compaction.failed", json!({ "reason": "manual", "error": { "type": "x", "message": "too short" } }));
    let (_, outcome, error) = s.ended().await;
    assert_eq!(outcome, Outcome::Failed);
    assert!(error.unwrap().contains("too short"));
}

#[tokio::test]
async fn undo_that_is_not_possible_is_said_before_asking() {
    let mut s = setup().await;
    // A file where the copies should go makes every copy fail.
    fs::create_dir_all(s.store.parent().unwrap()).unwrap();
    fs::write(&s.store, "in the way").unwrap();
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    let seen = s.until("ask", |e| matches!(e, E::Ask { .. })).await;
    assert!(seen.iter().any(|e| matches!(e, E::UndoUnavailable { .. })), "{seen:#?}");
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    assert_eq!(s.fake.replies().len(), 1);
}

#[tokio::test]
async fn a_copy_that_fails_late_needs_a_second_yes() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    let _ = fs::remove_dir_all(&s.store);
    fs::write(&s.store, "in the way").unwrap();
    assert!(s.chat.answer("p1", Answer::Allow).await.unwrap_err().contains("undo"));
    assert!(s.fake.replies().is_empty());
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    assert_eq!(s.fake.replies().len(), 1);
}

/// The live event was missed, so the exact command comes from the session's messages.
#[tokio::test]
async fn a_missed_command_is_still_shown_exactly() {
    let mut s = setup().await;
    {
        let mut state = s.fake.state.lock().unwrap();
        let tool = json!({ "type": "tool", "id": "t1", "name": "shell", "state": { "status": "running", "input": { "command": "ls && pwd" } } });
        state.messages = vec![json!({ "type": "assistant", "id": "m1", "time": {}, "content": [tool] }), json!({ "type": "user", "id": "u1" })];
        let source = json!({ "type": "tool", "messageID": "m1", "id": "t1" });
        state.pending.push(json!({ "id": "p1", "sessionID": "ses_1", "action": "shell", "resources": ["ls", "pwd"], "source": source }));
    }
    s.chat.send("hi").await.unwrap();
    assert_eq!(s.asked("p1").await.detail, ["ls && pwd"]);
}

/// The once-a-second check can see a request before its tool call arrives.
#[tokio::test]
async fn a_request_seen_too_early_waits_for_its_command() {
    let mut s = setup().await;
    let source = json!({ "type": "tool", "messageID": "m1", "id": "t1" });
    let p = json!({ "id": "p1", "sessionID": "ses_1", "action": "shell", "resources": ["ls", "pwd"], "source": source });
    s.fake.state.lock().unwrap().pending.push(p.clone());
    s.chat.send("hi").await.unwrap();
    let early = s.nothing_for(Duration::from_millis(400)).await;
    assert!(!early.iter().any(|e| matches!(e, E::Ask { .. })), "{early:#?}");
    s.fake.event("session.tool.input.started", json!({ "assistantMessageID": "m1", "id": "t1", "name": "shell" }));
    s.fake.event("session.tool.called", json!({ "assistantMessageID": "m1", "id": "t1", "input": { "command": "ls && pwd" } }));
    s.fake.event("permission.asked", p);
    assert_eq!(s.asked("p1").await.detail, ["ls && pwd"]);
}

#[tokio::test]
async fn a_request_without_a_known_command_is_still_asked() {
    let mut s = setup().await;
    let source = json!({ "type": "tool", "messageID": "m1", "id": "t1" });
    s.fake.state.lock().unwrap().pending.push(json!({ "id": "p1", "sessionID": "ses_1", "action": "shell", "resources": ["ls", "pwd"], "source": source }));
    s.chat.send("hi").await.unwrap();
    assert_eq!(s.asked("p1").await.detail, ["ls", "pwd"]);
}

/// The next step of the reply would load a second model, and both do not fit in memory.
#[tokio::test]
async fn the_model_stays_the_same_during_a_reply() {
    let s = setup().await;
    s.chat.send("hi").await.unwrap();
    assert!(s.chat.set_model("qwen", Level::Low).await.is_err());
    assert!(s.fake.requests("/model").is_empty());
}

#[tokio::test]
async fn a_turn_goes_on_while_its_command_runs_in_the_background() {
    let mut s = setup().await;
    s.chat.send("build").await.unwrap();
    s.fake.ask("p1", "shell", &["make"], Value::Null, false);
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    s.fake.job("j1", "make", "running");
    s.fake.finish();
    s.until("background", |e| matches!(e, E::Background { commands } if commands == &["make"])).await;
    assert!(s.chat.send("next").await.is_err());
    let quiet = s.nothing_for(Duration::from_millis(2500)).await;
    assert!(quiet.is_empty(), "{quiet:#?}");
    assert_eq!(s.copies(), 1);

    // The command changes a file, then the engine goes on by itself.
    fs::write(s.dir.join("a.txt"), "blue").unwrap();
    s.fake.state.lock().unwrap().jobs.clear();
    s.fake.event("session.execution.started", json!({}));
    s.fake.event("session.step.started", json!({ "assistantMessageID": "m2" }));
    s.fake.ask("p2", "shell", &["touch b"], Value::Null, false);
    s.asked("p2").await;
    s.chat.answer("p2", Answer::Allow).await.unwrap();
    s.fake.finish();
    let (seen, outcome, _) = s.ended().await;
    assert_eq!(outcome, Outcome::Done);
    assert!(seen.iter().any(|e| matches!(e, E::UndoReady { changes } if changes[0].path == "a.txt")), "{seen:#?}");
}

#[tokio::test]
async fn a_turn_ends_when_its_background_command_is_gone() {
    let mut s = setup().await;
    s.chat.send("build").await.unwrap();
    s.fake.job("j1", "make", "running");
    s.fake.finish();
    s.until("background", |e| matches!(e, E::Background { .. })).await;
    s.fake.state.lock().unwrap().jobs.clear();
    assert_eq!(s.ended().await.1, Outcome::Done);
}

#[tokio::test]
async fn stopping_ends_background_commands() {
    let mut s = setup().await;
    s.chat.send("build").await.unwrap();
    s.fake.job("j1", "make", "running");
    s.fake.finish();
    s.until("background", |e| matches!(e, E::Background { .. })).await;
    s.chat.stop().await.unwrap();
    assert_eq!(s.ended().await.1, Outcome::Stopped);
    assert_eq!(s.fake.requests("/j1/cancel").len(), 1);

    // The engine must not go on by itself afterwards.
    let before = s.fake.requests("/interrupt").len();
    s.fake.event("session.execution.started", json!({}));
    let seen = s.nothing_for(Duration::from_millis(500)).await;
    assert!(seen.is_empty(), "{seen:#?}");
    assert_eq!(s.fake.requests("/interrupt").len(), before + 1);
}

#[tokio::test]
async fn an_engine_that_goes_on_by_itself_is_a_new_turn() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.finish();
    s.ended().await;
    s.fake.event("session.execution.started", json!({}));
    s.until("a new turn", |e| matches!(e, E::Reading)).await;
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    assert_eq!(s.copies(), 1);
    s.chat.stop().await.unwrap();
    assert_eq!(s.ended().await.1, Outcome::Stopped);
}

#[tokio::test]
async fn a_chat_that_was_moved_allows_nothing() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.fake.state.lock().unwrap().folder = json!("/somewhere/else");
    assert!(s.chat.answer("p1", Answer::Allow).await.unwrap_err().contains("another folder"));
    let (_, outcome, error) = s.ended().await;
    assert_eq!(outcome, Outcome::Failed);
    assert!(error.unwrap().contains("another folder"));

    s.chat.send("again").await.unwrap();
    s.fake.ask("p2", "read", &["a.txt"], Value::Null, false);
    assert_eq!(s.ended().await.1, Outcome::Failed);
    assert!(s.fake.replies().iter().all(|r| r.body["decision"] != "once"), "{:?}", s.fake.replies());
}

#[tokio::test]
async fn nothing_is_allowed_after_leaving() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.job("j1", "make", "running");
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.leave();
    assert!(s.chat.answer("p1", Answer::Allow).await.is_err());
    sleep(Duration::from_millis(300)).await;
    assert!(s.fake.replies().is_empty());
    assert_eq!(s.fake.requests("/interrupt").len(), 1);
    assert_eq!(s.fake.requests("/j1/cancel").len(), 1);
}

#[tokio::test]
async fn steps_cut_off_before_they_ran_are_not_repeated_failures() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    // The reply broke off while the model was still writing three steps.
    for id in ["t1", "t2", "t3"] {
        s.fake.event("session.tool.input.started", json!({ "id": id, "name": "read" }));
        s.fake.event("session.tool.failed", json!({ "id": id, "error": { "message": "Timed out" } }));
    }
    s.fake.event("session.step.started", json!({ "assistantMessageID": "m2" }));
    s.fake.text("m2", "Again.");
    s.fake.finish();
    let (seen, outcome, _) = s.ended().await;
    assert_eq!((outcome, texts(&seen).as_str()), (Outcome::Done, "Again."));
}

#[tokio::test]
async fn a_reopened_chat_shows_what_was_said() {
    let mut s = setup().await;
    s.change().await;
    s.fake.state.lock().unwrap().messages = vec![
        json!({ "type": "idle", "id": "i1", "outcome": "succeeded" }),
        json!({ "type": "assistant", "id": "m1", "time": {}, "content": [{ "type": "text", "text": "done" }], "tokens": { "input": 7, "output": 3 } }),
        json!({ "type": "user", "id": "u1", "text": "hi" }),
    ];
    let o = s.reopen().await;
    assert_eq!((o.title.as_str(), o.model.as_str(), o.level, o.dir.as_ref()), ("fix it", "muse", Level::High, Some(&s.dir)));
    assert_eq!((o.blocked, o.context), (None, Some(10)));
    let change = Change::new("a.txt", ChangeKind::Changed);
    let said = |t: &str| Past::Text { message: "m1".into(), text: t.into() };
    assert_eq!(o.past, [Past::You { text: "hi".into(), skill: None }, said("done"), Past::Undo { changes: vec![change.clone()], undone: false }]);

    let list = s.chat.undo_list().await.unwrap();
    assert_eq!(list, [change]);
    s.chat.undo(list).await.unwrap();
    assert_eq!(fs::read_to_string(s.dir.join("a.txt")).unwrap(), "red");
}

#[tokio::test]
async fn the_model_hears_about_an_undo_after_a_restart() {
    let mut s = setup().await;
    s.change().await;
    s.chat.undo(s.chat.undo_list().await.unwrap()).await.unwrap();
    let o = s.reopen().await;
    assert!(matches!(&o.past[..], [Past::Undo { undone: true, .. }]), "{:?}", o.past);
    s.chat.send("next").await.unwrap();
    let text = s.fake.requests("/prompt")[1]["text"].as_str().unwrap().to_string();
    assert!(text.starts_with("next") && text.contains("undid") && text.contains("a.txt"), "{text}");
    s.fake.finish();
    s.ended().await;
    // Only once, and bringing the changes back is told as that.
    s.reopen().await;
    s.chat.send("more").await.unwrap();
    assert_eq!(s.fake.requests("/prompt")[2]["text"], "more");
    s.fake.finish();
    s.ended().await;
    s.chat.undo(s.chat.undo_list().await.unwrap()).await.unwrap();
    s.chat.send("again").await.unwrap();
    let text = s.fake.requests("/prompt")[3]["text"].as_str().unwrap().to_string();
    assert!(text.contains("brought back") && !text.contains("undid"), "{text}");
}

#[tokio::test]
async fn a_reopened_chat_asks_again_after_allow_edits() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::AllowEdits).await.unwrap();
    s.fake.finish();
    s.ended().await;
    s.reopen().await;
    s.chat.send("more").await.unwrap();
    s.fake.edit("p2", "a.txt");
    s.asked("p2").await;
    s.fake.ask("p3", "read", &["link.txt"], Value::Null, false);
    assert_eq!(s.asked("p3").await.kind, Kind::Outside);
    s.fake.ask("p4", "read", &["a.txt"], Value::Null, false);
    assert_eq!(s.replied(2).await[1].body["decision"], "once", "reading inside the folder needs no question");
}

#[tokio::test]
async fn a_reopened_just_chat_still_has_no_tools() {
    let mut s = setup_with(false).await;
    s.fake.state.lock().unwrap().info["permissions"] = Value::Null; // whatever happened to it
    let o = s.reopen().await;
    assert_eq!((o.dir, o.blocked), (None, None));
    assert_eq!(s.fake.requests("/ses_1")[0]["permissions"], json!([{ "action": "*", "resource": "*", "effect": "deny" }]));
}

#[tokio::test]
async fn just_chat_tells_the_model_once_that_it_has_no_tools() {
    let mut s = setup_with(false).await;
    for text in ["find my file", "more"] {
        s.chat.send(text).await.unwrap();
        s.fake.finish();
        s.ended().await;
    }
    let sent = s.fake.requests("/prompt");
    let first = sent[0]["text"].as_str().unwrap();
    assert!(first.starts_with("find my file") && first.contains("no tools"), "{first}");
    assert_eq!(sent[1]["text"], "more");
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    assert_eq!(s.fake.requests("/prompt")[0]["text"], "hi");
    s.fake.finish();
    s.ended().await;
}

#[tokio::test]
async fn just_chat_can_be_given_a_folder() {
    let mut s = setup_with(false).await;
    s.chat.send("hi").await.unwrap();
    s.fake.finish();
    s.ended().await;
    assert!(!s.chat.has_folder());
    s.chat.relocate(s.dir.clone()).await.unwrap();
    assert!(s.chat.has_folder());
    assert_eq!(s.fake.requests("/move")[0]["directory"], s.dir.to_str().unwrap());
    assert_eq!(s.fake.requests("/ses_1").last().unwrap(), &json!({ "metadata": { "app": { "folder": s.dir } }, "permissions": [] }));
    for text in ["now", "again"] {
        s.chat.send(text).await.unwrap();
        s.fake.finish();
        s.ended().await;
    }
    let sent = s.fake.requests("/prompt");
    let now = sent[1]["text"].as_str().unwrap();
    assert!(now.starts_with("now") && now.contains("have tools"), "{now}");
    assert_eq!(sent[2]["text"], "again");

    // It asks like any other chat, also after a restart.
    let o = s.reopen().await;
    assert_eq!((o.dir, o.blocked), (Some(s.dir.clone()), None));
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
}

#[tokio::test]
async fn bypass_allows_everything_and_still_makes_the_copy_first() {
    let mut s = setup().await;
    s.chat.set_mode(Mode::Bypass).await.unwrap();
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "read", &["link.txt"], Value::Null, false);
    assert_eq!(s.replied(1).await[0].copied, None, "reading needs no copy");
    s.fake.ask("p2", "shell", &["rm a.txt"], Value::Null, false);
    assert_eq!(s.replied(2).await[1].copied.as_deref(), Some("red"));
    fs::write(s.dir.join("a.txt"), "blue").unwrap();
    s.fake.edit("p3", ".env");
    s.fake.ask("p4", "external_directory", &["/etc/*"], Value::Null, true); // its live event was missed
    assert!(s.replied(4).await.iter().all(|r| r.body["decision"] == "once"));
    s.fake.finish();
    let (seen, outcome, _) = s.ended().await;
    assert_eq!(outcome, Outcome::Done);
    assert!(!seen.iter().any(|e| matches!(e, E::Ask { .. })), "{seen:#?}");
    assert!(seen.iter().any(|e| matches!(e, E::UndoReady { .. })));
}

/// A command as the engine asks for it, with the tool call that holds its exact text.
fn command(s: &Setup, id: &str, text: &str) {
    let tool = format!("t-{id}");
    let source = json!({ "type": "tool", "messageID": "m1", "id": tool });
    s.fake.event("session.tool.input.started", json!({ "assistantMessageID": "m1", "id": tool, "name": "shell" }));
    s.fake.event("session.tool.called", json!({ "assistantMessageID": "m1", "id": tool, "input": { "command": text } }));
    // The engine leaves out parts of a command here.
    let request = json!({ "id": id, "sessionID": "ses_1", "action": "shell", "resources": ["ls"], "source": source });
    s.fake.event("permission.asked", request.clone());
    s.fake.state.lock().unwrap().pending.push(request);
}

#[tokio::test]
async fn safe_actions_run_and_the_rest_asks() {
    let mut s = setup().await;
    s.chat.set_mode(Mode::Safe).await.unwrap();
    s.chat.send("hi").await.unwrap();
    command(&s, "p1", "ls -la");
    assert_eq!(s.replied(1).await[0].copied, None, "looking needs no copy");
    command(&s, "p2", "mkdir new && cp a.txt new/");
    assert_eq!(s.replied(2).await[1].copied.as_deref(), Some("red"), "undo covers it");
    s.fake.ask("p3", "webfetch", &["https://example.com"], Value::Null, false);
    assert!(s.replied(3).await.iter().all(|r| r.body["decision"] == "once"));
    command(&s, "p4", "rm a.txt");
    assert_eq!(s.asked("p4").await.detail, ["rm a.txt"]);
    s.fake.ask("p5", "shell", &["ls"], Value::Null, false); // its exact text is not known
    s.asked("p5").await;
    s.fake.edit("p6", ".env");
    s.asked("p6").await;
    assert_eq!(s.fake.replies().len(), 3);
}

#[tokio::test]
async fn safe_actions_do_not_edit_a_file_without_undo() {
    for works in [true, false] {
        let mut s = setup().await;
        if !works {
            fs::create_dir_all(s.store.parent().unwrap()).unwrap();
            fs::write(&s.store, "in the way").unwrap();
        }
        s.chat.set_mode(Mode::Safe).await.unwrap();
        s.chat.send("hi").await.unwrap();
        command(&s, "p1", "mkdir new"); // loses nothing, so it needs no undo
        s.replied(1).await;
        command(&s, "p2", "echo more >> a.txt");
        if works {
            s.replied(2).await;
        } else {
            s.asked("p2").await;
        }
    }
}

#[tokio::test]
async fn choosing_safe_actions_allows_what_waits_and_is_safe() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    command(&s, "p1", "ls");
    s.asked("p1").await;
    command(&s, "p2", "rm a.txt");
    s.asked("p2").await;
    s.chat.set_mode(Mode::Safe).await.unwrap();
    s.replied(1).await;
    s.until("p1", |e| matches!(e, E::Answered { id, allowed: true } if id == "p1")).await;
    assert!(s.chat.answer("p1", Answer::Allow).await.is_err());
    s.chat.answer("p2", Answer::Deny(None)).await.unwrap();
}

#[tokio::test]
async fn bypass_can_be_turned_off_during_a_reply() {
    let mut s = setup().await;
    s.chat.set_mode(Mode::Bypass).await.unwrap();
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p1", "shell", &["ls"], Value::Null, false);
    s.replied(1).await;
    s.chat.set_mode(Mode::Ask).await.unwrap();
    s.fake.ask("p2", "shell", &["ls"], Value::Null, false);
    let seen = s.until("p2", |e| matches!(e, E::Ask { ask } if ask.id == "p2")).await;
    let modes: Vec<Mode> = seen.iter().filter_map(|e| if let E::Mode { mode } = e { Some(*mode) } else { None }).collect();
    assert_eq!(modes, [Mode::Bypass, Mode::Ask]);
}

#[tokio::test]
async fn bypass_does_not_follow_a_chat_that_was_moved() {
    let mut s = setup().await;
    s.chat.set_mode(Mode::Bypass).await.unwrap();
    s.chat.send("hi").await.unwrap();
    s.fake.state.lock().unwrap().folder = "/elsewhere".into();
    s.fake.ask("p1", "shell", &["ls"], Value::Null, false);
    assert_eq!(s.ended().await.1, Outcome::Failed);
    assert!(s.fake.replies().is_empty());
}

#[tokio::test]
async fn bypass_ends_with_the_app_and_with_a_new_folder() {
    let mut s = setup().await;
    s.chat.set_mode(Mode::Bypass).await.unwrap();
    assert_eq!(s.chat.mode(), Mode::Bypass);
    let other = s.dir.with_file_name("other");
    fs::create_dir(&other).unwrap();
    s.chat.relocate(other).await.unwrap();
    assert_eq!(s.chat.mode(), Mode::Ask);
    s.chat.set_mode(Mode::Bypass).await.unwrap();
    s.reopen().await;
    assert_eq!(s.chat.mode(), Mode::Ask);
}

#[tokio::test]
async fn allow_edits_shows_as_the_mode_of_the_chat() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::AllowEdits).await.unwrap();
    s.until("mode", |e| matches!(e, E::Mode { mode: Mode::Edits })).await;
    assert_eq!(s.chat.mode(), Mode::Edits);
}

#[tokio::test]
async fn a_folder_that_became_a_shortcut_is_missing() {
    let mut s = setup().await;
    s.change().await;
    let elsewhere = s.dir.with_file_name("elsewhere");
    fs::rename(&s.dir, &elsewhere).unwrap();
    symlink(&elsewhere, &s.dir).unwrap();
    let o = s.reopen().await;
    assert_eq!(o.blocked, Some(Blocked::Missing));
    assert!(!o.past.iter().any(|p| matches!(p, Past::Undo { .. })));
    assert!(s.chat.undo_list().await.is_err());
    assert_eq!(s.chat.send("hi").await.unwrap_err(), app_lib::chat::NO_FOLDER);
    assert_eq!(s.fake.requests("/prompt").len(), 1);

    // The person chooses its new place.
    s.chat.relocate(elsewhere.clone()).await.unwrap();
    assert_eq!(s.fake.requests("/move")[0]["directory"], elsewhere.to_str().unwrap());
    let o = s.reopen().await;
    assert_eq!((o.blocked, o.dir), (None, Some(elsewhere)));
    s.chat.send("hi").await.unwrap();
    s.fake.ask("p9", "read", &["a.txt"], Value::Null, false);
    s.replied(2).await;
}

#[tokio::test]
async fn a_folder_that_disappears_while_the_chat_is_open_stops_sending() {
    let mut s = setup().await;
    s.change().await;
    fs::rename(&s.dir, s.dir.with_file_name("elsewhere")).unwrap();
    assert_eq!(s.chat.send("hi").await.unwrap_err(), app_lib::chat::NO_FOLDER);
}

#[tokio::test]
async fn a_chat_in_another_folder_than_recorded_is_blocked() {
    let mut s = setup().await;
    let other = s.dir.with_file_name("other");
    fs::create_dir(&other).unwrap();
    s.fake.state.lock().unwrap().folder = json!(other);
    assert_eq!(s.reopen().await.blocked, Some(Blocked::Moved));
    assert!(s.chat.send("hi").await.is_err());
}

#[tokio::test]
async fn long_history_is_complete() {
    let mut s = setup().await;
    let user = |n: usize| json!({ "type": "user", "id": format!("u{n}"), "text": n.to_string() });
    s.fake.state.lock().unwrap().messages = (0..450).rev().map(user).collect();
    let texts: Vec<String> = s.reopen().await.past.into_iter().filter_map(|p| if let Past::You { text, .. } = p { Some(text) } else { None }).collect();
    assert_eq!(texts, (0..450).map(|n| n.to_string()).collect::<Vec<_>>());
}

#[tokio::test]
async fn sessions_of_others_are_not_opened() {
    let s = setup().await;
    let open = async |id: &str| Chat::open(Api::new(&s.fake.url, "pw"), id, s.shared.clone(), unbounded_channel().0).await.map(|(_, o)| o);
    assert!(open("../../x").await.is_err());
    s.fake.state.lock().unwrap().info["metadata"] = Value::Null;
    assert!(open("ses_1").await.is_err());
}

/// Another chat in the same folder, with an engine of its own.
async fn neighbor(s: &Setup) -> (Fake, Chat, UnboundedReceiver<E>) {
    let fake = Fake::named("ses_2", s.store.clone(), "a.txt").await;
    let (tx, events) = unbounded_channel();
    let start = Start { title: "other".into(), dir: Some(s.dir.clone()), model: "muse".into(), level: Level::High };
    let chat = Chat::start(Api::new(&fake.url, "pw"), start, s.shared.clone(), tx).await.unwrap();
    (fake, chat, events)
}

#[tokio::test]
async fn undo_waits_for_another_chat_in_the_same_folder() {
    let mut s = setup().await;
    s.change().await;
    let (fake, other, mut events) = neighbor(&s).await;
    other.send("work").await.unwrap();
    let list = s.chat.undo_list().await.unwrap();
    assert!(s.chat.undo(list.clone()).await.unwrap_err().contains("Another chat"));
    assert_eq!(fs::read_to_string(s.dir.join("a.txt")).unwrap(), "blue");
    fake.finish();
    while !matches!(events.recv().await.unwrap(), E::Ended { .. }) {}
    s.chat.undo(list).await.unwrap();
    assert_eq!(fs::read_to_string(s.dir.join("a.txt")).unwrap(), "red");
}

#[tokio::test]
async fn two_chats_changing_one_folder_are_warned_about() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    assert_eq!(s.asked("p1").await.warning, None);
    s.chat.answer("p1", Answer::AllowEdits).await.unwrap();

    let (fake, other, mut events) = neighbor(&s).await;
    other.send("work").await.unwrap();
    fake.edit("q1", "b.txt");
    let warning = loop {
        if let E::Ask { ask } = events.recv().await.unwrap() {
            break ask.warning.unwrap();
        }
    };
    assert!(warning.contains("Another chat is changing files"), "{warning}");
    other.answer("q1", Answer::Allow).await.unwrap();

    // Edits were allowed in the first chat, but not together with someone else's.
    s.fake.edit("p2", "a.txt");
    assert!(s.asked("p2").await.warning.unwrap().contains("Another chat"));
    other.leave();
    sleep(Duration::from_millis(300)).await;
    s.fake.edit("p3", "a.txt");
    assert_eq!(s.replied(2).await[1].body["decision"], "once");
}

#[tokio::test]
async fn a_warning_that_comes_after_the_box_was_drawn_needs_a_second_yes() {
    let mut s = setup().await;
    let (fake, other, mut events) = neighbor(&s).await;
    s.chat.send("hi").await.unwrap();
    other.send("work").await.unwrap();
    s.fake.edit("p1", "a.txt");
    fake.edit("q1", "b.txt");
    assert_eq!(s.asked("p1").await.warning, None);
    while !matches!(events.recv().await.unwrap(), E::Ask { .. }) {}
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    let why = other.answer("q1", Answer::Allow).await.unwrap_err();
    assert!(why.contains("Another chat is changing files") && why.contains("Allow again"), "{why}");
    assert!(fake.state.lock().unwrap().replies.is_empty(), "nothing may run yet");
    other.answer("q1", Answer::Allow).await.unwrap();
}

#[tokio::test]
async fn a_reply_that_was_cut_off_can_be_undone() {
    let mut s = setup().await;
    s.chat.send("hi").await.unwrap();
    s.fake.edit("p1", "a.txt");
    s.asked("p1").await;
    s.chat.answer("p1", Answer::Allow).await.unwrap();
    fs::write(s.dir.join("a.txt"), "blue").unwrap();
    // Leaving in the middle writes nothing more, just like a crash.
    for _ in 0..2 {
        let o = s.reopen().await;
        let Some(Past::Undo { changes, undone: false }) = o.past.last() else { panic!("{:?}", o.past) };
        assert_eq!((changes.len(), changes[0].path.as_str(), changes[0].later), (1, "a.txt", true));
        // Made after the crash, so it is not part of the reply.
        fs::write(s.dir.join("mine.txt"), "mine").unwrap();
    }
    s.chat.undo(s.chat.undo_list().await.unwrap()).await.unwrap();
    assert_eq!(fs::read_to_string(s.dir.join("a.txt")).unwrap(), "red");
    assert!(s.dir.join("mine.txt").exists());
}

#[tokio::test]
async fn a_reply_without_changes_keeps_the_undo_before_it() {
    let mut s = setup().await;
    s.change().await;
    s.chat.send("more").await.unwrap();
    s.fake.edit("p2", "a.txt");
    s.asked("p2").await;
    s.chat.answer("p2", Answer::Allow).await.unwrap();
    s.fake.finish();
    s.ended().await;
    let o = s.reopen().await;
    assert!(matches!(o.past.last(), Some(Past::Undo { changes, .. }) if changes == &[Change::new("a.txt", ChangeKind::Changed)]), "{:?}", o.past);
}

#[tokio::test]
async fn undo_stays_out_of_a_folder_that_became_a_shortcut() {
    let mut s = setup().await;
    s.change().await;
    let list = s.chat.undo_list().await.unwrap();
    let elsewhere = s.dir.with_file_name("elsewhere");
    fs::rename(&s.dir, &elsewhere).unwrap();
    symlink(&elsewhere, &s.dir).unwrap();
    assert_eq!(s.chat.undo_list().await.unwrap_err(), app_lib::chat::NO_FOLDER);
    assert_eq!(s.chat.undo(list).await.unwrap_err(), app_lib::chat::NO_FOLDER);
    assert_eq!(fs::read_to_string(elsewhere.join("a.txt")).unwrap(), "blue");
}

#[tokio::test]
async fn an_undo_whose_copy_was_cleaned_up_says_so() {
    let mut s = setup().await;
    s.change().await;
    fs::remove_dir_all(&s.store).unwrap();
    assert!(s.chat.undo_list().await.unwrap_err().contains("no longer kept"));
}
