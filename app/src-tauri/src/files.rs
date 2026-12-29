//! The files pane: what the person sees of a chat's folder. The model has no part in this.
use serde::Serialize;
use std::{
    fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
    process::Command,
};

#[derive(Debug, PartialEq, Serialize)]
pub struct Item {
    pub name: String,
    pub folder: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Listing {
    pub items: Vec<Item>,
    /// How many were left out.
    pub more: usize,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Preview {
    Text { text: String, cut: bool },
    Image,
    Other { bytes: u64 },
}

const MOST_ITEMS: usize = 1000;
const MOST_TEXT: u64 = 200_000;
const MOST_IMAGE: u64 = 30_000_000;

/// `path` is relative to the folder and cannot climb out of it.
fn full(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if !dir.is_absolute() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err("This is not in the folder.".into());
    }
    Ok(dir.join(path))
}

pub fn list(dir: &Path, path: &str) -> Result<Listing, String> {
    let entries = fs::read_dir(full(dir, path)?).map_err(|e| e.to_string())?;
    let mut items: Vec<Item> = entries
        .flatten()
        .map(|e| Item { name: e.file_name().to_string_lossy().into_owned(), folder: fs::metadata(e.path()).is_ok_and(|m| m.is_dir()) })
        .filter(|i| i.name != ".DS_Store")
        .collect();
    items.sort_by_cached_key(|i| (!i.folder, i.name.to_lowercase(), i.name.clone()));
    let more = items.len().saturating_sub(MOST_ITEMS);
    items.truncate(MOST_ITEMS);
    Ok(Listing { items, more })
}

fn is_image(path: &Path) -> bool {
    let known = ["png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "ico", "svg", "avif", "tiff"];
    path.extension().is_some_and(|e| known.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// Only plain files: reading a pipe or a device could wait forever.
fn plain(path: &Path) -> Result<u64, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.is_file() { Ok(meta.len()) } else { Err("This is not a file.".into()) }
}

pub fn preview(dir: &Path, path: &str) -> Result<Preview, String> {
    let path = full(dir, path)?;
    let bytes = plain(&path)?;
    if is_image(&path) && bytes <= MOST_IMAGE {
        return Ok(Preview::Image);
    }
    let mut start = vec![];
    fs::File::open(&path).and_then(|f| f.take(MOST_TEXT).read_to_end(&mut start)).map_err(|e| e.to_string())?;
    let cut = bytes > MOST_TEXT;
    let good = match std::str::from_utf8(&start) {
        Ok(text) => text,
        // The cut may go through the middle of a character.
        Err(e) if cut && e.error_len().is_none() => std::str::from_utf8(&start[..e.valid_up_to()]).unwrap_or_default(),
        Err(_) => return Ok(Preview::Other { bytes }),
    };
    if good.contains('\0') { Ok(Preview::Other { bytes }) } else { Ok(Preview::Text { text: good.into(), cut }) }
}

pub fn image(dir: &Path, path: &str) -> Result<Vec<u8>, String> {
    let path = full(dir, path)?;
    if !is_image(&path) || plain(&path)? > MOST_IMAGE {
        return Err("This picture cannot be shown.".into());
    }
    fs::read(path).map_err(|e| e.to_string())
}

/// Opening these would run them, and a model may have written them.
fn would_run(path: &Path) -> bool {
    let known = [
        "app", "command", "tool", "terminal", "pkg", "mpkg", "dmg", "workflow", "action", "scpt", "scptd", "applescript", "jar", "webloc", "inetloc",
        "fileloc", "url", "prefpane", "mobileconfig", "shortcut", "saver", "qlgenerator", "plugin", "bundle", "term",
    ];
    let real = path.canonicalize().unwrap_or_else(|_| path.into());
    let known = |p: &Path| p.extension().is_some_and(|e| known.contains(&e.to_string_lossy().to_lowercase().as_str()));
    known(path) || known(&real) || fs::metadata(&real).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Opens a file in its normal app. False when it was only shown in Finder, because opening would run it.
pub fn open(dir: &Path, path: &str) -> Result<bool, String> {
    let path = full(dir, path)?;
    fs::metadata(&path).map_err(|e| e.to_string())?;
    let run = would_run(&path);
    let mut open = Command::new("/usr/bin/open");
    if run {
        open.arg("-R");
    }
    let out = open.arg(&path).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(!run) } else { Err("No app can open this file.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn folders_come_first_and_nothing_climbs_out() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for d in ["src", "Assets"] {
            fs::create_dir(dir.join(d)).unwrap();
        }
        for f in ["b.txt", "A.txt", ".env", ".DS_Store", "src/x.js"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        symlink("src", dir.join("link")).unwrap();
        symlink("gone", dir.join("broken")).unwrap();
        let names = |path: &str| list(dir, path).unwrap().items.into_iter().map(|i| (i.name, i.folder)).collect::<Vec<_>>();
        let expected = [("Assets", true), ("link", true), ("src", true), (".env", false), ("A.txt", false), ("b.txt", false), ("broken", false)];
        assert_eq!(names(""), expected.map(|(n, f)| (n.to_string(), f)));
        assert_eq!(names("src"), [("x.js".to_string(), false)]);
        for bad in ["..", "src/../..", "/etc"] {
            assert!(list(dir, bad).is_err() && preview(dir, bad).is_err() && open(dir, bad).is_err(), "{bad}");
        }
        assert!(list(dir, "nothing").is_err());
    }

    #[test]
    fn long_lists_are_cut() {
        let temp = tempfile::tempdir().unwrap();
        for i in 0..MOST_ITEMS + 5 {
            fs::write(temp.path().join(i.to_string()), "").unwrap();
        }
        let l = list(temp.path(), "").unwrap();
        assert_eq!((l.items.len(), l.more), (MOST_ITEMS, 5));
    }

    #[test]
    fn a_preview_fits_the_file() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let write = |name: &str, bytes: &[u8]| fs::write(dir.join(name), bytes).unwrap();
        write("a.txt", "héllo".as_bytes());
        write("empty", b"");
        write("data", &[0, 159, 146, 150]);
        write("zero", b"a\0b");
        write("big.txt", "é".repeat(MOST_TEXT as usize).as_bytes());
        write("odd.txt", format!("a{}", "é".repeat(MOST_TEXT as usize)).as_bytes());
        write("p.PNG", b"x");
        let text = |t: &str| Preview::Text { text: t.into(), cut: false };
        assert_eq!(preview(dir, "a.txt").unwrap(), text("héllo"));
        assert_eq!(preview(dir, "empty").unwrap(), text(""));
        assert_eq!(preview(dir, "data").unwrap(), Preview::Other { bytes: 4 });
        assert_eq!(preview(dir, "zero").unwrap(), Preview::Other { bytes: 3 });
        for f in ["big.txt", "odd.txt"] {
            assert!(matches!(preview(dir, f).unwrap(), Preview::Text { cut: true, text } if text.ends_with('é')), "{f}");
        }
        assert_eq!(preview(dir, "p.PNG").unwrap(), Preview::Image);
        assert_eq!(image(dir, "p.PNG").unwrap(), b"x");
        assert!(image(dir, "a.txt").is_err());
        assert!(Command::new("mkfifo").arg(dir.join("pipe")).status().unwrap().success());
        assert!(preview(dir, "pipe").is_err());
    }

    #[test]
    fn programs_are_never_opened() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for f in ["notes.txt", "run.command", "script.sh", "Link.webloc"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        fs::set_permissions(dir.join("script.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("run.command", dir.join("innocent.txt")).unwrap();
        assert!(!would_run(&dir.join("notes.txt")));
        for f in ["run.command", "script.sh", "Link.webloc", "innocent.txt"] {
            assert!(would_run(&dir.join(f)), "{f}");
        }
    }
}
