use crate::policy::holds_home;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::CString,
    fs::{self, File, Metadata, Permissions},
    io::{self, BufRead, BufReader},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// A copy of a folder at one moment. Shares disk space with the original until files change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub id: String,
    pub dir: PathBuf,
    pub copy: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Unavailable {
    WholeHome,
    TooManyFiles,
    DiskNotSupported,
    Failed(String),
}

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Unavailable::WholeHome => write!(f, "a chat about the whole Mac is too large for it"),
            Unavailable::TooManyFiles => write!(f, "this folder has more than 100,000 files"),
            Unavailable::DiskNotSupported => write!(f, "this disk does not support instant copies"),
            Unavailable::Failed(e) => write!(f, "{e}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Changed,
    Deleted,
    Added,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
    /// Changed again after the reply that this list belongs to.
    #[serde(default)]
    pub later: bool,
}

impl Change {
    pub fn new(path: impl Into<String>, kind: ChangeKind) -> Change {
        Change { path: path.into(), kind, later: false }
    }
}

const MOST_FILES: usize = 100_000;
/// From sys/clonefile.h; the libc crate does not have it.
const CLONE_NOFOLLOW: u32 = 0x0001;

struct Entry {
    path: PathBuf,
    meta: Metadata,
}

type Files = BTreeMap<String, Entry>;

/// Lists files and shortcuts under a folder without following shortcuts. Returns folders separately, parents first.
fn walk(root: &Path, skip: &Path, most: usize) -> io::Result<Option<(Files, Vec<String>)>> {
    let mut files = Files::new();
    let mut folders = vec![];
    let mut todo = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = todo.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let path = entry.path();
            if path == skip {
                continue;
            }
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let meta = entry.metadata()?; // describes a shortcut itself, not its target
            if meta.is_dir() {
                todo.push((path, format!("{name}/")));
                folders.push(name);
            } else if meta.is_file() || meta.is_symlink() {
                files.insert(name, Entry { path, meta });
            }
            if files.len() + folders.len() > most {
                return Ok(None);
            }
        }
    }
    folders.sort();
    Ok(Some((files, folders)))
}

/// An instant copy that shares disk space with the original. Never follows a shortcut.
fn clone(from: &Path, to: &Path) -> io::Result<()> {
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    // SAFETY: both strings are valid and end with a zero byte for the whole call.
    match unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

fn new_id() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let id = LAST.fetch_max(now, Relaxed).max(now.saturating_sub(1)) + 1;
    LAST.fetch_max(id, Relaxed);
    format!("{id:020}")
}

/// Copies the folder. Fails instead of making a slow or partial copy.
pub fn take(dir: &Path, store: &Path) -> Result<Point, Unavailable> {
    let failed = |e: io::Error| Unavailable::Failed(e.to_string());
    let dir = dir.canonicalize().map_err(failed)?;
    if holds_home(&dir) {
        return Err(Unavailable::WholeHome);
    }
    fs::create_dir_all(store).map_err(failed)?;
    fs::set_permissions(store, Permissions::from_mode(0o700)).map_err(failed)?;
    let store = store.canonicalize().map_err(failed)?;
    let id = new_id();
    let copy = store.join(&id);
    fs::create_dir(&copy).map_err(failed)?; // its creation time marks the start of the copy
    let result = walk(&dir, &store, MOST_FILES).map_err(failed).and_then(|found| {
        let (files, folders) = found.ok_or(Unavailable::TooManyFiles)?;
        for folder in folders {
            fs::create_dir(copy.join(&folder)).map_err(failed)?;
        }
        for (name, entry) in files {
            match clone(&entry.path, &copy.join(name)) {
                Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EXDEV)) => return Err(Unavailable::DiskNotSupported),
                // Deleted while copying: the same as never having been there.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                other => other.map_err(failed)?,
            }
        }
        Ok(())
    });
    match result {
        Ok(()) => Ok(Point { id, dir, copy }),
        Err(e) => {
            let _ = fs::remove_dir_all(&copy);
            Err(e)
        }
    }
}

/// Whether a copy would work, without making one.
pub fn available(dir: &Path, store: &Path) -> Result<(), Unavailable> {
    let failed = |e: io::Error| Unavailable::Failed(e.to_string());
    if holds_home(dir) {
        return Err(Unavailable::WholeHome);
    }
    fs::create_dir_all(store).map_err(failed)?;
    let store = store.canonicalize().map_err(failed)?;
    let (files, _) = walk(dir, &store, MOST_FILES).map_err(failed)?.ok_or(Unavailable::TooManyFiles)?;
    let Some(any) = files.values().next() else { return Ok(()) };
    let probe = store.join(format!("probe-{}", new_id()));
    let result = clone(&any.path, &probe);
    let _ = fs::remove_file(probe);
    match result {
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EXDEV)) => Err(Unavailable::DiskNotSupported),
        other => other.map_err(failed),
    }
}

/// Deletes a copy that is no longer needed.
pub fn discard(p: &Point) {
    remove(&p.copy);
}

/// Renames first. A half-deleted copy under its old name would make an undo move the person's files away.
fn remove(copy: &Path) {
    let gone = copy.with_extension("gone");
    if fs::rename(copy, &gone).is_ok() {
        let _ = fs::remove_dir_all(gone);
    }
}

/// What is different now, sorted by path.
pub fn changes(p: &Point) -> Result<Vec<Change>, String> {
    compare(p).map_err(|e| e.to_string())
}

fn compare(p: &Point) -> io::Result<Vec<Change>> {
    let store = p.copy.parent().unwrap_or(&p.copy);
    let all = |root: &Path| walk(root, store, usize::MAX).map(|w| w.unwrap_or_default().0);
    let (before, mut now) = (all(&p.copy)?, all(&p.dir)?);
    let taken = fs::metadata(&p.copy)?.created()?.duration_since(UNIX_EPOCH).map_err(io::Error::other)?;
    let mut out = vec![];
    for (path, old) in before {
        match now.remove(&path) {
            None => out.push(Change::new(path, ChangeKind::Deleted)),
            Some(new) if differs(&old, &new, taken)? => out.push(Change::new(path, ChangeKind::Changed)),
            Some(_) => {}
        }
    }
    out.extend(now.into_keys().map(|path| Change::new(path, ChangeKind::Added)));
    out.sort();
    Ok(out)
}

fn differs(old: &Entry, new: &Entry, taken: Duration) -> io::Result<bool> {
    if old.meta.is_symlink() || new.meta.is_symlink() {
        return Ok(old.meta.is_symlink() != new.meta.is_symlink() || fs::read_link(&old.path)? != fs::read_link(&new.path)?);
    }
    if old.meta.len() != new.meta.len() || old.meta.mode() != new.meta.mode() {
        return Ok(true);
    }
    // The system sets this time on every change and programs cannot fake it, unlike the modified time.
    let touched = Duration::new(new.meta.ctime().max(0) as u64, new.meta.ctime_nsec() as u32) >= taken;
    if !touched && old.meta.modified()? == new.meta.modified()? {
        return Ok(false);
    }
    let (mut a, mut b) = (BufReader::new(File::open(&old.path)?), BufReader::new(File::open(&new.path)?));
    loop {
        let (x, y) = (a.fill_buf()?, b.fill_buf()?);
        let n = x.len().min(y.len());
        if n == 0 {
            return Ok(x.len() != y.len());
        }
        if x[..n] != y[..n] {
            return Ok(true);
        }
        a.consume(n);
        b.consume(n);
    }
}

/// Puts exactly these files back. Returns the point that undoes this undo.
/// New files are moved to `store/undone`, never deleted.
pub fn restore(p: &Point, files: &[Change], store: &Path) -> Result<Point, String> {
    let back = take(&p.dir, store).map_err(|e| format!("Undo is not possible now: {e}."))?;
    let undone = back.copy.with_file_name("undone").join(&back.id);
    // Moving new files away first clears shortcuts and folders that took an old file's place.
    let (added, old): (Vec<_>, Vec<_>) = files.iter().partition(|c| c.kind == ChangeKind::Added);
    for change in added {
        move_away(p, &undone, &change.path).map_err(|e| partly(&change.path, e))?;
    }
    for change in old {
        put_back(p, &back.id, &change.path).map_err(|e| partly(&change.path, e))?;
    }
    Ok(back)
}

fn partly(path: &str, e: io::Error) -> String {
    format!("Stopped at {path}: {e}. Some files may already be back.")
}

fn move_away(p: &Point, undone: &Path, path: &str) -> io::Result<()> {
    let target = undone.join(path);
    fs::create_dir_all(target.parent().unwrap_or(undone))?;
    fs::rename(p.dir.join(path), target)?;
    // Remove folders that are new and now empty.
    let mut folder = Path::new(path).parent();
    while let Some(f) = folder.filter(|f| !f.as_os_str().is_empty() && !p.copy.join(f).is_dir()) {
        if fs::remove_dir(p.dir.join(f)).is_err() {
            break;
        }
        folder = f.parent();
    }
    Ok(())
}

fn put_back(p: &Point, id: &str, path: &str) -> io::Result<()> {
    let target = p.dir.join(path);
    let parent = target.parent().unwrap_or(&p.dir);
    fs::create_dir_all(parent)?;
    if !parent.canonicalize()?.starts_with(&p.dir) {
        return Err(io::Error::other("its folder now leads somewhere else"));
    }
    if target.is_dir() && !target.is_symlink() {
        remove_empty_folders(&target)?;
    }
    let temporary = parent.join(format!(".undo-{id}"));
    clone(&p.copy.join(path), &temporary)?;
    fs::rename(&temporary, &target).inspect_err(|_| drop(fs::remove_file(&temporary)))
}

/// Fails, and removes nothing with contents, if there is a file anywhere inside.
fn remove_empty_folders(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        remove_empty_folders(&entry?.path())?;
    }
    fs::remove_dir(folder)
}

/// Deletes all but the newest copies. Files an undo moved away stay.
pub fn prune(store: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(store) else { return };
    let names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for name in names.iter().filter(|n| n.ends_with(".gone")) {
        let _ = fs::remove_dir_all(store.join(name)); // left over from a deletion that was cut off
    }
    let mut ids: Vec<&String> = names.iter().filter(|n| n.len() == 20 && n.bytes().all(|b| b.is_ascii_digit())).collect();
    ids.sort();
    for id in ids.iter().rev().skip(keep) {
        remove(&store.join(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Setup {
        _temp: tempfile::TempDir,
        dir: PathBuf,
        store: PathBuf,
    }

    fn setup() -> Setup {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let dir = base.join("project");
        fs::create_dir_all(dir.join("sub/deep")).unwrap();
        fs::write(dir.join("a.txt"), "one").unwrap();
        fs::write(dir.join("sub/deep/b.txt"), "two").unwrap();
        Setup { dir, store: base.join("undo"), _temp: temp }
    }

    impl Setup {
        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.dir.join(path)).unwrap()
        }
        fn write(&self, path: &str, text: &str) {
            fs::write(self.dir.join(path), text).unwrap()
        }
        fn undo(&self, p: &Point) -> Result<Point, String> {
            restore(p, &changes(p).unwrap(), &self.store)
        }
        /// Finds files moved away by an undo, by name.
        fn undone(&self, name: &str) -> Vec<PathBuf> {
            fn walk(dir: &Path, name: &str, out: &mut Vec<PathBuf>) {
                for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                    if e.file_type().unwrap().is_dir() {
                        walk(&e.path(), name, out)
                    } else if e.file_name() == name {
                        out.push(e.path())
                    }
                }
            }
            let mut out = vec![];
            walk(&self.store.join("undone"), name, &mut out);
            out
        }
    }

    fn change(path: &str, kind: ChangeKind) -> Change {
        Change::new(path, kind)
    }

    #[test]
    fn the_whole_home_folder_is_never_copied() {
        let store = tempfile::tempdir().unwrap();
        let home = std::env::home_dir().unwrap();
        for dir in [home.as_path(), home.parent().unwrap()] {
            assert_eq!(available(dir, store.path()), Err(Unavailable::WholeHome));
            assert_eq!(take(dir, store.path()), Err(Unavailable::WholeHome));
        }
        assert_eq!(fs::read_dir(store.path()).unwrap().count(), 0);
    }

    #[test]
    fn restores_a_changed_and_a_deleted_file() {
        let s = setup();
        fs::set_permissions(s.dir.join("a.txt"), fs::Permissions::from_mode(0o750)).unwrap();
        let time = |p: &str| fs::metadata(s.dir.join(p)).unwrap().modified().unwrap();
        let (a, b) = (time("a.txt"), time("sub/deep/b.txt"));
        let p = take(&s.dir, &s.store).unwrap();
        assert_eq!(changes(&p).unwrap(), []);
        std::thread::sleep(Duration::from_millis(20));
        s.write("a.txt", "ONE");
        fs::set_permissions(s.dir.join("a.txt"), fs::Permissions::from_mode(0o600)).unwrap();
        fs::remove_dir_all(s.dir.join("sub")).unwrap();
        assert_eq!(changes(&p).unwrap(), [change("a.txt", ChangeKind::Changed), change("sub/deep/b.txt", ChangeKind::Deleted)]);
        s.undo(&p).unwrap();
        assert_eq!((s.read("a.txt"), s.read("sub/deep/b.txt")), ("one".into(), "two".into()));
        assert_eq!(fs::metadata(s.dir.join("a.txt")).unwrap().permissions().mode() & 0o777, 0o750);
        assert_eq!((time("a.txt"), time("sub/deep/b.txt")), (a, b));
        assert_eq!(changes(&p).unwrap(), []);
    }

    #[test]
    fn notices_a_change_that_keeps_size_and_time() {
        let s = setup();
        let p = take(&s.dir, &s.store).unwrap();
        let time = fs::metadata(s.dir.join("a.txt")).unwrap().modified().unwrap();
        s.write("a.txt", "ONE");
        fs::File::options().write(true).open(s.dir.join("a.txt")).unwrap().set_modified(time).unwrap();
        assert_eq!(changes(&p).unwrap(), [change("a.txt", ChangeKind::Changed)]);
    }

    #[test]
    fn touching_a_file_is_not_a_change() {
        let s = setup();
        let p = take(&s.dir, &s.store).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        s.write("a.txt", "one");
        assert_eq!(changes(&p).unwrap(), []);
    }

    #[test]
    fn keeps_new_files() {
        let s = setup();
        let p = take(&s.dir, &s.store).unwrap();
        fs::create_dir_all(s.dir.join("new/place")).unwrap();
        s.write("new/place/made.txt", "precious");
        assert_eq!(changes(&p).unwrap(), [change("new/place/made.txt", ChangeKind::Added)]);
        s.undo(&p).unwrap();
        assert!(!s.dir.join("new").exists());
        let kept = s.undone("made.txt");
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read_to_string(&kept[0]).unwrap(), "precious");
    }

    /// Qwen4 overwrote this file with its own test lines, then deleted it.
    #[test]
    fn the_engine_test_accident() {
        let s = setup();
        s.write("sample.txt", &"line\n".repeat(42));
        let p = take(&s.dir, &s.store).unwrap();
        s.write("sample.txt", "a\nb\nc\n");
        fs::remove_file(s.dir.join("sample.txt")).unwrap();
        s.undo(&p).unwrap();
        assert_eq!(s.read("sample.txt").lines().count(), 42);
    }

    #[test]
    fn undo_can_be_undone() {
        let s = setup();
        let p = take(&s.dir, &s.store).unwrap();
        s.write("a.txt", "later");
        s.write("new.txt", "new");
        fs::remove_file(s.dir.join("sub/deep/b.txt")).unwrap();
        let back = s.undo(&p).unwrap();
        assert_eq!(s.read("a.txt"), "one");
        s.undo(&back).unwrap();
        assert_eq!((s.read("a.txt"), s.read("new.txt")), ("later".into(), "new".into()));
        assert!(!s.dir.join("sub/deep/b.txt").exists());
    }

    #[test]
    fn shortcuts_are_not_followed() {
        let s = setup();
        let outside = s.dir.with_file_name("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("real.txt"), "real").unwrap();
        symlink("../outside/real.txt", s.dir.join("link.txt")).unwrap();
        symlink("../outside", s.dir.join("folder")).unwrap();
        let p = take(&s.dir, &s.store).unwrap();
        assert_eq!(fs::read_link(p.copy.join("link.txt")).unwrap(), PathBuf::from("../outside/real.txt"));

        // A shortcut swapped for a file, and one that now leads elsewhere.
        fs::remove_file(s.dir.join("link.txt")).unwrap();
        s.write("link.txt", "real");
        fs::remove_file(s.dir.join("folder")).unwrap();
        symlink("/", s.dir.join("folder")).unwrap();
        assert_eq!(changes(&p).unwrap(), [change("folder", ChangeKind::Changed), change("link.txt", ChangeKind::Changed)]);
        s.undo(&p).unwrap();
        assert_eq!(fs::read_link(s.dir.join("link.txt")).unwrap(), PathBuf::from("../outside/real.txt"));
        assert_eq!(fs::read_link(s.dir.join("folder")).unwrap(), PathBuf::from("../outside"));
        assert_eq!(fs::read_to_string(outside.join("real.txt")).unwrap(), "real");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    }

    /// Restoring sub/deep/b.txt must not write through a shortcut that replaced sub.
    #[test]
    fn a_folder_replaced_by_a_shortcut_is_put_back() {
        let s = setup();
        let outside = s.dir.with_file_name("outside");
        fs::create_dir_all(outside.join("deep")).unwrap();
        fs::write(outside.join("deep/b.txt"), "outside").unwrap();
        let p = take(&s.dir, &s.store).unwrap();
        fs::remove_dir_all(s.dir.join("sub")).unwrap();
        symlink("../outside", s.dir.join("sub")).unwrap();
        s.undo(&p).unwrap();
        assert_eq!(s.read("sub/deep/b.txt"), "two");
        assert!(!s.dir.join("sub").is_symlink());
        assert_eq!(fs::read_to_string(outside.join("deep/b.txt")).unwrap(), "outside");
    }

    #[test]
    fn a_file_replaced_by_a_folder_is_put_back() {
        let s = setup();
        let p = take(&s.dir, &s.store).unwrap();
        fs::remove_file(s.dir.join("a.txt")).unwrap();
        fs::create_dir(s.dir.join("a.txt")).unwrap();
        s.write("a.txt/inner.txt", "new");
        s.undo(&p).unwrap();
        assert_eq!(s.read("a.txt"), "one");
        assert_eq!(s.undone("inner.txt").len(), 1);
    }

    #[test]
    fn names_with_spaces_and_accents() {
        let s = setup();
        let name = "Mes Fichiers été/résumé final.txt";
        fs::create_dir(s.dir.join("Mes Fichiers été")).unwrap();
        s.write(name, "1");
        let p = take(&s.dir, &s.store).unwrap();
        s.write(name, "2");
        s.write("Mes Fichiers été/ñew.txt", "3");
        let back = s.undo(&p).unwrap();
        assert_eq!(s.read(name), "1");
        s.undo(&back).unwrap();
        assert_eq!((s.read(name), s.read("Mes Fichiers été/ñew.txt")), ("2".into(), "3".into()));
    }

    #[test]
    fn large_folders_are_refused() {
        let s = setup();
        for d in 0..101 {
            let dir = s.dir.join(d.to_string());
            fs::create_dir(&dir).unwrap();
            for f in 0..1000 {
                // Links to one file are quick to make and count the same.
                fs::hard_link(s.dir.join("a.txt"), dir.join(f.to_string())).unwrap();
            }
        }
        let start = std::time::Instant::now();
        assert_eq!(take(&s.dir, &s.store), Err(Unavailable::TooManyFiles));
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
        assert_eq!(fs::read_dir(&s.store).map(|d| d.count()).unwrap_or(0), 0, "left a partial copy");
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let s = setup();
        assert!(matches!(take(&s.dir.join("gone"), &s.store), Err(Unavailable::Failed(_))));
    }

    #[test]
    fn a_store_inside_the_folder_is_not_copied() {
        let s = setup();
        let store = s.dir.join("undo");
        take(&s.dir, &store).unwrap();
        let p = take(&s.dir, &store).unwrap();
        assert!(!p.copy.join("undo").exists());
        assert_eq!(changes(&p).unwrap(), []);
    }

    /// How long a real folder takes: UNDO_FOLDER=… cargo test --release real_folder -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_folder() {
        let s = setup();
        let dir = PathBuf::from(std::env::var("UNDO_FOLDER").unwrap());
        let start = std::time::Instant::now();
        let p = take(&dir, &s.store).unwrap();
        println!("take {:?}, {} files", start.elapsed(), walk(&p.copy, Path::new(""), usize::MAX).unwrap().unwrap().0.len());
        let start = std::time::Instant::now();
        println!("{} changes in {:?}", changes(&p).unwrap().len(), start.elapsed());
    }

    #[test]
    fn prune_keeps_the_newest() {
        let s = setup();
        let points: Vec<Point> = (0..12).map(|_| take(&s.dir, &s.store).unwrap()).collect();
        prune(&s.store, 10);
        let left: Vec<bool> = points.iter().map(|p| p.copy.exists()).collect();
        assert_eq!(left, [vec![false; 2], vec![true; 10]].concat());
    }
}
