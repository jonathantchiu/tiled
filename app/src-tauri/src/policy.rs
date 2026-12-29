use serde::Deserialize;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

/// A request from the engine that waits for an answer.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Permission {
    pub id: String,
    #[serde(rename = "sessionID")]
    pub session_id: String,
    pub action: String,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default)]
    pub metadata: serde_json::Value,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub source: Option<Source>,
}

/// The tool call that caused the request.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Source {
    pub id: String,
}

/// Any spelling: Mac disks usually treat .ENV and .env as the same file.
fn is_env(name: &str) -> bool {
    name.to_lowercase().contains(".env") && name != ".env.example"
}

/// Where a path really leads after following every shortcut, even if nothing exists there yet.
pub fn resolve(dir: &Path, path: &str) -> Option<PathBuf> {
    let full = dir.join(path);
    let mut todo: Vec<OsString> = full.components().rev().map(|c| c.as_os_str().to_owned()).collect();
    let mut real = PathBuf::new();
    let mut links = 0;
    while let Some(part) = todo.pop() {
        if part == ".." {
            real.pop();
            continue;
        }
        let next = real.join(&part); // an absolute shortcut target starts again from the root
        match fs::read_link(&next) {
            Ok(target) => {
                links += 1;
                if links > 40 {
                    return None;
                }
                todo.extend(target.components().rev().map(|c| c.as_os_str().to_owned()));
            }
            Err(_) => real = next,
        }
    }
    Some(real)
}

/// The path relative to the folder, or None when it really leads elsewhere.
pub fn inside(dir: &Path, path: &str) -> Option<PathBuf> {
    let root = resolve(dir, "")?;
    resolve(dir, path)?.strip_prefix(root).ok().map(Path::to_path_buf)
}

/// Files that usually hold keys or passwords.
fn is_key(name: &str) -> bool {
    let name = name.to_lowercase();
    let (stem, end) = name.rsplit_once('.').unwrap_or((&name, ""));
    let known = ["credentials", "credentials.json", ".netrc", ".npmrc", ".pypirc", ".git-credentials", ".htpasswd"];
    known.contains(&name.as_str())
        || ["pem", "key", "p8", "p12", "pfx", "ppk", "jks", "kdbx", "keychain", "keychain-db"].contains(&end)
        || (["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| name.starts_with(k)) && end != "pub")
        || (stem == "secrets" && ["json", "yaml", "yml", "toml"].contains(&end))
        || (name.contains("password") && ["", "txt", "csv", "md", "rtf", "doc", "docx", "xls", "xlsx", "numbers", "pages", "pdf", "json"].contains(&end))
}

pub fn is_secret_name(name: &str) -> bool {
    is_env(name) || is_key(name)
}

pub fn person_home() -> Option<PathBuf> {
    std::env::home_dir()?.canonicalize().ok()
}

/// True for the person's home folder and every folder that contains it.
pub fn holds_home(dir: &Path) -> bool {
    resolve(dir, "").zip(person_home()).is_some_and(|(dir, home)| home.starts_with(dir))
}

/// In a chat about the whole home folder, its hidden folders and Library are private. Keys, passwords and app data are there.
fn is_private(home: &Path, dir: &Path, path: &str) -> bool {
    let Some((dir, real)) = resolve(dir, "").zip(resolve(dir, path)) else { return true };
    let first = real.strip_prefix(home).ok().and_then(|rest| rest.iter().next()).map(|part| part.to_string_lossy().to_lowercase());
    home.starts_with(dir) && first.is_some_and(|name| name.starts_with('.') || name == "library")
}

/// True for a .env file or a file with keys, named directly or reached through a shortcut, and for what is private in the home folder.
pub fn is_secret(dir: &Path, path: &str) -> bool {
    let named = |p: &Path| p.file_name().is_some_and(|n| is_secret_name(&n.to_string_lossy()));
    named(Path::new(path)) || resolve(dir, path).is_none_or(|p| named(&p)) || person_home().is_none_or(|home| is_private(&home, dir, path))
}

fn safe_path(dir: &Path, path: &str) -> bool {
    dir.join(path).exists() && inside(dir, path).is_some() && !is_secret(dir, path)
}

/// True when a content search could print a .env file or a file with keys. OpenCode searches hidden files by default.
pub fn could_show_env(path: &Path, include: Option<&str>) -> bool {
    // Only a plain pattern like *.txt can rule .env files out.
    let extension = include
        .and_then(|i| i.strip_prefix("*."))
        .filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .map(|e| format!(".{}", e.to_lowercase()));
    let mut left = 20_000; // very large folders: ask instead of walking them
    let mut folders = if path.is_dir() { vec![path.to_path_buf()] } else { vec![] };
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(folder) else { return true };
        for entry in entries {
            left -= 1;
            let Ok(entry) = entry else { return true };
            let Ok(kind) = entry.file_type() else { return true };
            let name = entry.file_name().to_string_lossy().into_owned();
            if left < 0 {
                return true;
            }
            if kind.is_dir() {
                if name != ".git" {
                    folders.push(entry.path());
                }
            } else if is_secret_name(&name) && extension.as_ref().is_none_or(|e| name.to_lowercase().ends_with(e)) {
                return true;
            }
        }
    }
    false
}

/// The folder or file a search looks in.
pub fn searched(p: &Permission) -> Option<&str> {
    p.metadata.get("path").or_else(|| p.metadata.get("root"))?.as_str()
}

/// Read-only requests that may be answered without asking the person.
pub fn auto_allow(dir: &Path, p: &Permission) -> bool {
    match p.action.as_str() {
        "read" => !p.resources.is_empty() && p.resources.iter().all(|r| safe_path(dir, r)),
        "grep" | "glob" => {
            let Some(path) = searched(p).filter(|path| safe_path(dir, path)) else { return false };
            if p.action == "grep" {
                return !holds_home(&dir.join(path)) && !could_show_env(&dir.join(path), p.metadata.get("include").and_then(|i| i.as_str()));
            }
            p.resources.iter().all(|r| !r.starts_with('/') && !r.split('/').any(|part| part == ".."))
        }
        _ => false,
    }
}

/// Whether allowing this could change something. Unknown actions count as yes.
pub fn changes_files(p: &Permission) -> bool {
    !matches!(p.action.as_str(), "read" | "grep" | "glob" | "skill" | "webfetch" | "websearch")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::os::unix::fs::symlink;

    struct Folder {
        _temp: tempfile::TempDir,
        base: PathBuf,
        dir: PathBuf,
    }

    fn folder() -> Folder {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().to_path_buf();
        let dir = base.join("in side é");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::create_dir(base.join("in side é-other")).unwrap();
        for f in ["a.txt", "sub/b.txt", ".env", ".env.local", "prod.env"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        fs::write(base.join("secret.txt"), "x").unwrap();
        fs::write(base.join("in side é-other/c.txt"), "x").unwrap();
        symlink("../secret.txt", dir.join("link.txt")).unwrap();
        symlink("..", dir.join("up")).unwrap();
        symlink("a.txt", dir.join("near.txt")).unwrap();
        symlink(".env", dir.join("innocent.txt")).unwrap();
        Folder { _temp: temp, base, dir }
    }

    impl Folder {
        fn ask(&self, action: &str, resources: &[&str], metadata: Value) -> bool {
            let p = Permission {
                action: action.into(),
                resources: resources.iter().map(|r| r.to_string()).collect(),
                metadata,
                ..Default::default()
            };
            auto_allow(&self.dir, &p)
        }
        fn read(&self, path: &str) -> bool {
            self.ask("read", &[path], Value::Null)
        }
    }

    #[test]
    fn reads_inside_the_folder_are_allowed() {
        let f = folder();
        let full = f.dir.join("a.txt");
        for path in ["a.txt", "sub/b.txt", ".", "near.txt", full.to_str().unwrap()] {
            assert!(f.read(path), "{path}");
        }
    }

    #[test]
    fn reads_outside_the_folder_are_not() {
        let f = folder();
        let full = f.base.join("secret.txt");
        let paths = ["../secret.txt", "link.txt", "up/secret.txt", "../in side é-other/c.txt", full.to_str().unwrap(), "missing.txt"];
        for path in paths {
            assert!(!f.read(path), "{path}");
        }
        assert!(!f.ask("read", &["a.txt", "link.txt"], Value::Null));
        assert!(!f.ask("read", &[], Value::Null));
    }

    #[test]
    fn env_files_are_not_even_through_a_shortcut() {
        let f = folder();
        for path in [".env", ".env.local", "prod.env", "innocent.txt"] {
            assert!(!f.read(path), "{path}");
        }
    }

    #[test]
    fn env_protection_covers_other_spellings() {
        let f = folder();
        for name in [".envrc", "prod.env.bak", ".env.example"] {
            fs::write(f.dir.join(name), "x").unwrap();
        }
        for path in [".ENV", ".Env.Local", ".envrc", "prod.env.bak", "PROD.ENV"] {
            assert!(!f.read(path), "{path}");
        }
        assert!(!f.ask("grep", &["KEY"], json!({ "root": ".", "path": ".ENV" })));
        for path in [".env.example", "a.txt"] {
            assert!(f.read(path), "{path}");
        }
        fs::create_dir(f.dir.join("caps")).unwrap();
        fs::write(f.dir.join("caps/.ENV"), "x").unwrap();
        assert!(!f.ask("grep", &["KEY"], json!({ "root": ".", "path": "caps" })));
    }

    #[test]
    fn searches_follow_the_searched_path() {
        let f = folder();
        assert!(f.ask("grep", &["walnut"], json!({ "root": ".", "path": "sub" })));
        assert!(f.ask("glob", &["**/*"], json!({ "root": ".", "path": "sub" })));
        assert!(!f.ask("grep", &["walnut"], json!({ "root": ".", "path": "link.txt" })));
        assert!(!f.ask("glob", &["**/*"], json!({ "root": ".", "path": "up" })));
        assert!(!f.ask("grep", &["KEY"], json!({ "root": ".", "path": ".env" })));
        assert!(!f.ask("glob", &["../*"], json!({ "root": "." })));
        assert!(!f.ask("grep", &["walnut"], Value::Null));
    }

    #[test]
    fn a_search_that_could_show_an_env_file_is_not_allowed() {
        let f = folder();
        assert!(!f.ask("grep", &["KEY"], json!({ "root": "." })));
        assert!(f.ask("grep", &["KEY"], json!({ "root": ".", "include": "*.txt" })));
        for include in ["*.local", "*.LOCAL", "*.env", "{*.txt,.env}"] {
            assert!(!f.ask("grep", &["KEY"], json!({ "root": ".", "include": include })), "{include}");
        }
        assert!(f.ask("glob", &["**/*"], json!({ "root": "." })));
    }

    #[test]
    fn everything_else_needs_an_answer() {
        let f = folder();
        for action in ["edit", "shell", "external_directory", "webfetch", "websearch", "anything"] {
            assert!(!f.ask(action, &["a.txt"], json!({ "root": "." })), "{action}");
        }
    }

    #[test]
    fn hidden_folders_and_library_are_private_in_the_home_folder() {
        let f = folder();
        let home = f.dir.canonicalize().unwrap();
        for folder in [".ssh", "Library/Keychains", "Documents/.git"] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        symlink("../.ssh", home.join("Documents/keys")).unwrap();
        for dir in [&home, &home.join("..")] {
            let path = |p: &str| home.join(p).display().to_string();
            for secret in [".ssh/id_ed25519", ".zshrc", "Library/Keychains/login", "library/x", "Documents/keys/id"] {
                assert!(is_private(&home, dir, &path(secret)), "{secret}");
            }
            for open in ["", "Documents/a.txt", "Documents/.git/config"] {
                assert!(!is_private(&home, dir, &path(open)), "{open}");
            }
        }
        // A chat in one of these folders works there as in any other.
        assert!(!is_private(&home, &home.join(".ssh"), "config"));
    }

    #[test]
    fn a_folder_that_no_longer_exists_allows_nothing() {
        let f = folder();
        fs::remove_dir_all(&f.dir).unwrap();
        assert!(!f.read("a.txt"));
        assert!(!f.read("."));
        assert!(!f.ask("glob", &["**/*"], json!({ "root": "." })));
    }

    #[test]
    fn only_reading_actions_leave_files_alone() {
        let p = |action: &str| Permission { action: action.into(), ..Default::default() };
        for action in ["read", "grep", "glob", "skill", "webfetch", "websearch"] {
            assert!(!changes_files(&p(action)), "{action}");
        }
        for action in ["edit", "shell", "external_directory", "something new"] {
            assert!(changes_files(&p(action)), "{action}");
        }
    }
}
