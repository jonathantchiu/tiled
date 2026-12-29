use crate::policy::{Permission, changes_files, inside, is_secret, resolve, searched};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Edit,
    Command,
    Outside,
    Secret,
    Web,
    Other,
}

/// A request in words a person can judge.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub detail: Vec<String>,
    pub patch: Option<String>,
    pub files: Vec<String>,
    pub can_allow_edits: bool,
    /// Allowing it could change something, so the person must know when undo is not possible.
    pub can_change: bool,
    pub warning: Option<String>,
    /// It can change something, and undo is known not to work. For notifications: the page knows it already.
    #[serde(skip)]
    pub no_undo: bool,
}

/// `input` is what the model passed to the tool, when known. It holds the exact command.
pub fn describe(dir: &Path, p: &Permission, input: Option<&Value>) -> Ask {
    let mut ask = Ask {
        id: p.id.clone(),
        kind: Kind::Other,
        title: "Allow this?".into(),
        detail: p.resources.clone(),
        patch: None,
        files: vec![],
        can_allow_edits: false,
        can_change: changes_files(p),
        warning: None,
        no_undo: false,
    };
    let leads_outside = |paths: &[String]| paths.iter().any(|f| inside(dir, f).is_none());
    let real = |f: &String| resolve(dir, f).map_or(f.clone(), |r| r.display().to_string());
    match p.action.as_str() {
        "edit" => describe_edit(dir, p, &mut ask),
        "shell" => {
            ask.kind = Kind::Command;
            ask.title = "Run this command?".into();
            let text = |key| input.and_then(|i| i.get(key)).and_then(Value::as_str);
            if let Some(command) = text("command") {
                ask.detail = vec![command.into()];
            }
            let mut at_risk: Vec<String> = vec![];
            for file in ask.detail.iter().flat_map(|c| can_lose(dir, c)) {
                if !at_risk.contains(&file) {
                    at_risk.push(file);
                }
            }
            let mut warnings = vec![];
            if text("command").is_none() {
                warnings.push("The exact command is not known. These are its parts, without how they are joined.".to_string());
            }
            if !at_risk.is_empty() {
                warnings.push(format!("This can overwrite or delete: {}", at_risk.join(", ")));
            }
            ask.warning = (!warnings.is_empty()).then(|| warnings.join(" "));
            if let Some(folder) = text("workdir") {
                ask.detail.push(format!("in {folder}"));
            }
        }
        "read" if leads_outside(&p.resources) => {
            ask.kind = Kind::Outside;
            ask.title = "Read something outside this folder?".into();
            ask.detail = p.resources.iter().map(real).collect();
        }
        "read" if p.resources.iter().any(|f| is_secret(dir, f)) => {
            ask.kind = Kind::Secret;
            ask.title = format!("Read {}? It may hold passwords or keys.", p.resources.join(", "));
        }
        "read" => ask.title = "Read this?".into(),
        "grep" | "glob" => {
            let place = searched(p).unwrap_or("an unknown place").to_string();
            if leads_outside(std::slice::from_ref(&place)) || p.resources.iter().any(|r| r.starts_with('/') || r.contains("..")) {
                ask.kind = Kind::Outside;
                ask.title = "Search outside this folder?".into();
                ask.detail.push(format!("in {}", real(&place)));
            } else {
                ask.kind = Kind::Secret;
                ask.title = "Search here? The results may show passwords or keys.".into();
                ask.detail.push(format!("in {place}"));
            }
        }
        "external_directory" => {
            ask.kind = Kind::Outside;
            ask.title = "Use a folder outside this one?".into();
            ask.warning = Some("Undo does not cover anything outside this folder.".into());
        }
        "webfetch" | "websearch" => {
            ask.kind = Kind::Web;
            ask.title = if p.action == "webfetch" { "Open this web page?" } else { "Search the web for this?" }.into();
        }
        _ => {
            ask.detail.insert(0, p.action.clone());
            ask.detail.extend(p.message.clone());
            if !p.metadata.is_null() {
                ask.detail.push(p.metadata.to_string());
            }
        }
    }
    ask
}

fn describe_edit(dir: &Path, p: &Permission, ask: &mut Ask) {
    let listed = p.metadata.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |f: &Value, key: &str| f.get(key).and_then(Value::as_str).map(str::to_string);
    // Judge every path in either list, in case they disagree.
    for file in listed.iter().filter_map(|f| text(f, "file")).chain(p.resources.iter().cloned()) {
        if !ask.files.iter().any(|known| resolve(dir, known) == resolve(dir, &file)) {
            ask.files.push(file);
        }
    }
    let patches: Vec<String> = listed.iter().filter_map(|f| text(f, "patch")).collect();
    if !patches.is_empty() {
        ask.patch = Some(patches.join("\n"));
    }
    let verb = match listed.first().and_then(|f| text(f, "status")).as_deref() {
        Some("added") => "Create",
        Some("deleted") => "Delete",
        _ => "Change",
    };
    ask.kind = Kind::Edit;
    ask.detail = vec![];
    ask.title = match ask.files.as_slice() {
        [] => "Change files?".into(),
        [one] => format!("{verb} {one}?"),
        many => format!("Change {} files?", many.len()),
    };
    let outside: Vec<&String> = ask.files.iter().filter(|f| inside(dir, f).is_none()).collect();
    if !outside.is_empty() {
        ask.kind = Kind::Outside;
        ask.title = "Change a file outside this folder?".into();
        ask.warning = Some("Undo does not cover anything outside this folder.".into());
        ask.detail = outside.iter().map(|f| resolve(dir, f).map_or(f.to_string(), |r| r.display().to_string())).collect();
    } else if ask.files.iter().any(|f| is_secret(dir, f)) {
        ask.kind = Kind::Secret;
    } else {
        // A git hook would run later without asking.
        let in_git = |f: &String| inside(dir, f).is_none_or(|r| r.iter().any(|c| c.eq_ignore_ascii_case(".git")));
        ask.can_allow_edits = !ask.files.is_empty() && !patches.is_empty() && !ask.files.iter().any(in_git);
    }
}

#[derive(Default)]
struct Word {
    text: String,
    wild: bool,
}

/// Splits a command into words, with an Err for each operator between them.
fn split(command: &str) -> Vec<Result<Word, char>> {
    let mut out = vec![];
    let mut word: Option<Word> = None;
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => word.get_or_insert_default().text.push(c),
            (_, '\\') => word.get_or_insert_default().text.extend(chars.next()),
            (Some(_), c) => word.get_or_insert_default().text.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, ' ' | '\t') => out.extend(word.take().map(Ok)),
            (None, ';' | '|' | '&' | '<' | '>' | '(' | ')' | '`' | '\n') => {
                out.extend(word.take().map(Ok));
                out.push(Err(c));
            }
            (None, c) => {
                let w = word.get_or_insert_default();
                w.wild |= matches!(c, '*' | '?');
                w.text.push(c);
            }
        }
    }
    out.extend(word.map(Ok));
    out
}

/// Existing files a command may overwrite or delete. A hint only: it never decides whether to ask.
fn can_lose(dir: &Path, command: &str) -> Vec<String> {
    let is_file = |w: &str| dir.join(w).is_file();
    let mut found = vec![];
    let mut parts: Vec<Word> = vec![];
    let mut tokens = split(command).into_iter().peekable();
    loop {
        let token = tokens.next();
        match token {
            Some(Ok(word)) => parts.push(word),
            Some(Err('<')) => drop(tokens.next_if(Result::is_ok)),
            Some(Err('>')) => {
                let appends = tokens.next_if(|t| matches!(t, Err('>'))).is_some();
                tokens.next_if(|t| matches!(t, Err('|')));
                if let Some(Ok(target)) = tokens.next_if(Result::is_ok)
                    && !appends && is_file(&target.text) {
                        found.push(target.text);
                    }
            }
            end => {
                let part = std::mem::take(&mut parts);
                let mut words = part.into_iter().skip_while(|w| {
                    w.text.contains('=') || matches!(w.text.as_str(), "sudo" | "env" | "command" | "exec" | "nohup" | "time" | "xargs")
                });
                let name = words.next().map(|w| w.text.rsplit('/').next().unwrap_or_default().to_string());
                let args = words.filter(|w| !w.text.starts_with('-'));
                match name.as_deref() {
                    Some("rm" | "mv") => {
                        found.extend(args.filter(|w| w.wild || dir.join(&w.text).symlink_metadata().is_ok()).map(|w| w.text))
                    }
                    Some("cp") => found.extend(args.last().filter(|w| is_file(&w.text)).map(|w| w.text)),
                    Some("tee" | "truncate") => found.extend(args.filter(|w| is_file(&w.text)).map(|w| w.text)),
                    _ => {}
                }
                if end.is_none() {
                    return found;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink, path::PathBuf};

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("project");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::create_dir(temp.path().join("outside")).unwrap();
        for f in ["a.txt", "sample.txt", "my notes.txt", ".ENV", "sub/b.txt", "../outside/real.txt"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        symlink("../outside/real.txt", dir.join("link.txt")).unwrap();
        symlink("../outside/not yet.txt", dir.join("dangling.txt")).unwrap();
        symlink("../outside", dir.join("out")).unwrap();
        (temp, dir)
    }

    fn request(action: &str, resources: &[&str], metadata: Value) -> Permission {
        Permission {
            id: "per_1".into(),
            action: action.into(),
            resources: resources.iter().map(|r| r.to_string()).collect(),
            metadata,
            ..Default::default()
        }
    }

    fn edit(dir: &Path, file: &str, status: &str) -> Ask {
        let patch = "@@ -1 +1 @@\n-red\n+blue\n";
        let meta = json!({ "files": [{ "file": file, "patch": patch, "status": status, "additions": 1, "deletions": 1 }] });
        describe(dir, &request("edit", &[file], meta), None)
    }

    fn warning(dir: &Path, command: &str) -> Option<String> {
        describe(dir, &request("shell", &[command], Value::Null), Some(&json!({ "command": command }))).warning
    }

    #[test]
    fn an_edit_shows_its_patch() {
        let (_t, dir) = folder();
        let a = edit(&dir, "a.txt", "modified");
        assert_eq!((a.kind, a.id.as_str(), a.title.as_str()), (Kind::Edit, "per_1", "Change a.txt?"));
        assert!(a.patch.unwrap().contains("+blue"));
        assert_eq!(a.files, ["a.txt"]);
        assert!(a.can_allow_edits);
        assert_eq!(edit(&dir, "sub/new.txt", "added").title, "Create sub/new.txt?");
        assert!(edit(&dir, "sub/new.txt", "added").can_allow_edits);
        assert_eq!(edit(&dir, "a.txt", "deleted").title, "Delete a.txt?");
    }

    #[test]
    fn an_edit_that_leads_outside_says_where() {
        let (t, dir) = folder();
        let outside = t.path().canonicalize().unwrap().join("outside");
        for (file, real) in [
            ("link.txt", "real.txt"),
            ("dangling.txt", "not yet.txt"),
            ("out/new.txt", "new.txt"),
            ("../outside/real.txt", "real.txt"),
            ("missing/../../outside/x.txt", "x.txt"),
        ] {
            let a = edit(&dir, file, "modified");
            assert_eq!(a.kind, Kind::Outside, "{file}");
            assert!(!a.can_allow_edits, "{file}");
            assert!(a.detail.contains(&outside.join(real).display().to_string()), "{file}: {:?}", a.detail);
            assert!(a.patch.is_some(), "{file}");
        }
    }

    #[test]
    fn allow_edits_is_not_offered_for_secrets_or_git() {
        let (_t, dir) = folder();
        assert_eq!(edit(&dir, ".env", "modified").kind, Kind::Secret);
        assert!(!edit(&dir, ".env", "modified").can_allow_edits);
        assert!(!edit(&dir, ".git/hooks/pre-commit", "added").can_allow_edits);
        assert!(!edit(&dir, "sub/.GIT/config", "modified").can_allow_edits);
    }

    #[test]
    fn an_edit_without_details_is_not_covered_by_allow_edits() {
        let (_t, dir) = folder();
        let a = describe(&dir, &request("edit", &[], Value::Null), None);
        assert!(!a.can_allow_edits);
        let two = json!({ "files": [{ "file": "a.txt", "patch": "1" }, { "file": "link.txt", "patch": "2" }] });
        let a = describe(&dir, &request("edit", &["a.txt", "link.txt"], two), None);
        assert_eq!((a.kind, a.can_allow_edits), (Kind::Outside, false));
        assert_eq!(a.patch.unwrap(), "1\n2");
        // The two lists disagree: judge every path in either.
        let hidden = json!({ "files": [{ "file": "a.txt", "patch": "1" }] });
        assert!(!describe(&dir, &request("edit", &["a.txt", "link.txt"], hidden), None).can_allow_edits);
    }

    #[test]
    fn a_command_shows_every_part_in_order() {
        let (_t, dir) = folder();
        let p = request("shell", &["ls", "rm notes.txt"], Value::Null);
        let a = describe(&dir, &p, None);
        assert_eq!((a.kind, a.detail), (Kind::Command, vec!["ls".to_string(), "rm notes.txt".to_string()]));
        // The list has no `&&`, so the exact command is better when known.
        let a = describe(&dir, &p, Some(&json!({ "command": "ls && rm notes.txt" })));
        assert_eq!(a.detail, ["ls && rm notes.txt"]);
        let a = describe(&dir, &p, Some(&json!({ "command": "ls", "workdir": "/tmp" })));
        assert_eq!(a.detail, ["ls", "in /tmp"]);
    }

    #[test]
    fn a_command_that_can_lose_data_is_flagged() {
        let (_t, dir) = folder();
        let says = |files: &str| Some(format!("This can overwrite or delete: {files}"));
        assert_eq!(warning(&dir, "printf 'a\\n' > sample.txt"), says("sample.txt"));
        assert_eq!(warning(&dir, "chmod +x c.sh && printf 'a' >sample.txt && ./c.sh sample.txt"), says("sample.txt"));
        assert_eq!(warning(&dir, "rm sample.txt a.txt"), says("sample.txt, a.txt"));
        assert_eq!(warning(&dir, "ls; rm -rf sub"), says("sub"));
        assert_eq!(warning(&dir, "rm 'my notes.txt'"), says("my notes.txt"));
        assert_eq!(warning(&dir, "rm my\\ notes.txt"), says("my notes.txt"));
        assert_eq!(warning(&dir, "rm *.txt"), says("*.txt"));
        assert_eq!(warning(&dir, "mv sample.txt a.txt"), says("sample.txt, a.txt"));
        assert_eq!(warning(&dir, "cp a.txt sample.txt"), says("sample.txt"));
        assert_eq!(warning(&dir, "echo x | tee sample.txt"), says("sample.txt"));
        assert_eq!(warning(&dir, "truncate -s 0 sample.txt"), says("sample.txt"));
        assert_eq!(warning(&dir, "/bin/rm ./sample.txt"), says("./sample.txt"));
        for safe in ["ls sample.txt", "wc -l < sample.txt", "echo x > new.txt", "echo x >> sample.txt", "rm gone.txt", "ls 2>&1", "echo 'rm sample.txt'"] {
            assert_eq!(warning(&dir, safe), None, "{safe}");
        }
    }

    #[test]
    fn a_command_that_is_not_known_exactly_says_so() {
        let (_t, dir) = folder();
        let p = request("shell", &["cat a.txt", "rm -rf sub"], Value::Null);
        for input in [None, Some(json!({ "code": "await tools.shell(x)" }))] {
            let w = describe(&dir, &p, input.as_ref()).warning.unwrap();
            assert!(w.contains("exact command is not known") && w.contains("sub"), "{w}");
        }
        assert_eq!(warning(&dir, "ls"), None);
    }

    #[test]
    fn what_undo_covers_is_known_for_every_request() {
        let (_t, dir) = folder();
        let can = |action: &str| describe(&dir, &request(action, &["a.txt"], Value::Null), None).can_change;
        assert!(edit(&dir, ".env", "modified").can_change);
        assert!(["edit", "shell", "external_directory", "teleport"].into_iter().all(can));
        assert!(!["read", "grep", "glob", "webfetch", "websearch"].into_iter().any(can));
        let says = |a: Ask| a.warning.unwrap_or_default().contains("Undo does not cover");
        assert!(says(edit(&dir, "link.txt", "modified")));
        assert!(says(describe(&dir, &request("external_directory", &["/etc/*"], Value::Null), None)));
        assert!(!says(edit(&dir, "a.txt", "modified")));
    }

    #[test]
    fn a_secret_file_is_called_one() {
        let (_t, dir) = folder();
        let a = describe(&dir, &request("read", &[".ENV"], Value::Null), None);
        assert_eq!((a.kind, a.title.as_str()), (Kind::Secret, "Read .ENV? It may hold passwords or keys."));
        let a = describe(&dir, &request("grep", &["KEY"], json!({ "root": "." })), None);
        assert_eq!(a.kind, Kind::Secret);
        assert_eq!(a.detail, ["KEY", "in ."]);
    }

    #[test]
    fn reading_outside_says_where() {
        let (t, dir) = folder();
        let real = t.path().canonicalize().unwrap().join("outside/real.txt").display().to_string();
        let a = describe(&dir, &request("read", &["link.txt"], Value::Null), None);
        assert_eq!((a.kind, a.detail), (Kind::Outside, vec![real]));
        let a = describe(&dir, &request("external_directory", &["/etc/*"], Value::Null), None);
        assert_eq!((a.kind, a.detail), (Kind::Outside, vec!["/etc/*".to_string()]));
    }

    #[test]
    fn a_web_address_is_shown_in_full() {
        let (_t, dir) = folder();
        let a = describe(&dir, &request("webfetch", &["https://example.com/?q=1"], Value::Null), None);
        assert_eq!((a.kind, a.detail), (Kind::Web, vec!["https://example.com/?q=1".to_string()]));
    }

    #[test]
    fn an_unknown_action_shows_the_raw_request() {
        let (_t, dir) = folder();
        let a = describe(&dir, &request("teleport", &["mars"], json!({ "speed": 9 })), None);
        assert_eq!(a.kind, Kind::Other);
        let text = a.detail.join("\n");
        for part in ["teleport", "mars", "speed"] {
            assert!(text.contains(part), "{text}");
        }
    }
}
