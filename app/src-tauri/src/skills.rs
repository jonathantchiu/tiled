//! The person's skills: folders with instructions in a SKILL.md. The app adds one to a message only when the person picks it.
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skill {
    pub name: String,
    pub about: String,
    /// Roughly how much of the model's memory it takes.
    pub tokens: usize,
    #[serde(skip)]
    folder: PathBuf,
}

/// Larger ones would fill most of a chat.
const MOST: usize = 120_000;

const NO_TOOLS: &str = "They are complete below. You have no tools in this chat and cannot open files or run commands, so do the work directly in your reply.";

/// Splits the settings at the top from the instructions.
fn parts(text: &str) -> (&str, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---\n") else { return ("", text) };
    match rest.split_once("\n---") {
        Some((head, body)) => (head, body.trim_start_matches('-').trim_start()),
        None => ("", text),
    }
}

/// One text from the settings. It may be quoted, or go on in indented lines.
fn setting(head: &str, key: &str) -> Option<String> {
    let mut lines = head.lines().skip_while(|l| l.split_once(':').is_none_or(|(k, _)| k != key));
    let first = lines.next()?.split_once(':')?.1.trim();
    let mut words = if [">", "|", ">-", "|-", ">+", "|+"].contains(&first) { vec![] } else { vec![first] };
    words.extend(lines.take_while(|l| l.starts_with([' ', '\t']) || l.is_empty()).map(str::trim).filter(|l| !l.is_empty()));
    let text = words.join(" ");
    let bare = ['"', '\''].iter().find_map(|q| text.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(&text);
    Some(bare.replace("\\\"", "\"")).filter(|t| !t.is_empty())
}

fn read(folder: PathBuf) -> Option<(Skill, String)> {
    let name = folder.file_name()?.to_str()?.to_string();
    // A quote or a line break would confuse the marks around a skill in a message.
    if name.starts_with('.') || name.contains(['"', '\n', '/']) || name.contains(char::is_whitespace) {
        return None;
    }
    let file = folder.join("SKILL.md");
    if !fs::metadata(&file).ok()?.is_file() {
        return None;
    }
    let text = fs::read_to_string(file).ok()?.replace("\r\n", "\n");
    let (head, body) = parts(&text);
    let first = || body.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with(['#', '`', '<', '-'])).map(str::to_string);
    let about = setting(head, "description").or_else(first).unwrap_or_default();
    Some((Skill { name, about, tokens: body.len() / 4, folder }, body.trim().to_string()))
}

fn all(home: &Path) -> BTreeMap<String, (Skill, String)> {
    let mut found = BTreeMap::new();
    for place in [".claude/skills", ".agents/skills"] {
        for entry in fs::read_dir(home.join(place)).into_iter().flatten().flatten() {
            if let Some((skill, body)) = read(entry.path()) {
                found.entry(skill.name.clone()).or_insert((skill, body));
            }
        }
    }
    found
}

/// Every skill by name. Read anew each time, so changes show at once.
pub fn list(home: &Path) -> Vec<Skill> {
    all(home).into_values().map(|(skill, _)| skill).collect()
}

fn start(name: &str) -> String {
    format!("\n\n(Skill \"{name}\": follow these instructions for this request.")
}
fn end(name: &str) -> String {
    format!("\n\n(End of skill \"{name}\".)")
}

/// The message with a skill's instructions added at its end. Without `tools` the model must not look for the skill's files.
pub fn attach(home: &Path, text: &str, name: &str, tools: bool) -> Result<String, String> {
    let (skill, body) = all(home).remove(name).ok_or_else(|| format!("The skill \"{name}\" is no longer there."))?;
    if body.len() > MOST {
        return Err(format!("The skill \"{name}\" is too long for these models."));
    }
    let about = if tools { format!("Its files are in {}.", skill.folder.display()) } else { NO_TOOLS.into() };
    Ok(format!("{text}{} {about})\n\n{body}{}", start(name), end(name)))
}

/// The message as the person wrote it, and the skill that was added.
pub fn split(text: &str) -> (&str, Option<&str>) {
    let known = || {
        let name = text.strip_suffix("\".)")?.rsplit_once("\n\n(End of skill \"")?.1;
        Some((&text[..text.find(&start(name))?], name))
    };
    known().map_or((text, None), |(own, name)| (own, Some(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(skills: &[(&str, &str)]) -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        for (folder, text) in skills {
            let folder = home.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("SKILL.md"), text).unwrap();
        }
        home
    }

    #[test]
    fn descriptions_are_read_however_they_are_written() {
        let home = home(&[
            (".claude/skills/plain", "---\nname: x\ndescription: Does it: well\nother: 1\n---\n# Title\nBody"),
            (".claude/skills/quoted", "---\ndescription: \"Say \\\"hi\\\"\"\n---\nBody"),
            (".claude/skills/folded", "---\ndescription: >\n  One\n  two\nname: y\n---\nBody"),
            (".claude/skills/wrapped", "---\r\ndescription: One\r\n  two\r\n---\r\nBody"),
            (".claude/skills/none", "# Title\n\nChecks the pipeline.\n"),
            (".claude/skills/.trash", "hidden"),
            (".agents/skills/plain", "---\ndescription: second place\n---\n"),
            (".agents/skills/only-here", "---\ndescription: here\n---\n"),
        ]);
        fs::create_dir_all(home.path().join(".agents/skills/synced/inner")).unwrap();
        let seen: Vec<(String, String)> = list(home.path()).into_iter().map(|s| (s.name, s.about)).collect();
        let expected = [
            ("folded", "One two"), ("none", "Checks the pipeline."), ("only-here", "here"),
            ("plain", "Does it: well"), ("quoted", "Say \"hi\""), ("wrapped", "One two"),
        ];
        assert_eq!(seen, expected.map(|(a, b)| (a.to_string(), b.to_string())));
        assert!(list(Path::new("/nowhere")).is_empty());
    }

    #[test]
    fn a_message_gets_the_instructions_and_gives_the_name_back() {
        let home = home(&[(".claude/skills/tidy", "---\ndescription: d\n---\nSort it.\n\n---\nThen (End of skill \"x\".) stop.")]);
        let text = attach(home.path(), "my notes", "tidy", true).unwrap();
        assert!(text.contains("Sort it.") && text.contains("Then (End") && !text.contains("description"), "{text}");
        assert!(text.contains(&home.path().join(".claude/skills/tidy").display().to_string()));
        assert_eq!(split(&text), ("my notes", Some("tidy")));
        let text = attach(home.path(), "my notes", "tidy", false).unwrap();
        assert!(text.contains("no tools") && !text.contains(".claude"), "{text}");
        assert_eq!(split(&text), ("my notes", Some("tidy")));
        assert_eq!(split("plain"), ("plain", None));
        assert_eq!(split("ends (End of skill \"x\".)"), ("ends (End of skill \"x\".)", None));
        assert!(attach(home.path(), "x", "../tidy", true).is_err());
    }

    #[test]
    fn a_skill_that_would_fill_the_chat_is_refused() {
        let home = home(&[(".claude/skills/huge", &"word ".repeat(30_000))]);
        assert!(attach(home.path(), "x", "huge", true).unwrap_err().contains("too long"));
    }
}
