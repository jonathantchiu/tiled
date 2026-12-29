//! What a chat's last reply with changes did to its folder, saved so that undo survives a restart.
use crate::undo::{self, Change, ChangeKind, Point};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The message that started the reply.
    pub turn: String,
    pub point: Point,
    /// What the reply changed, compared with the point.
    pub changes: Vec<Change>,
    /// When the reply ended, in nanoseconds since 1970. 0 when it was cut off, so nobody knows.
    pub ended: u64,
    pub undone: bool,
    /// Files changed back, or brought back again, that the model has not been told about.
    pub tell: Option<Vec<Change>>,
}

/// Session names come from the page, so nothing that could be a path may pass.
pub fn is_session(id: &str) -> bool {
    id.strip_prefix("ses_").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn file(data: &Path, session: &str) -> Option<PathBuf> {
    is_session(session).then(|| data.join("records").join(format!("{session}.json")))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

impl Record {
    pub fn new(turn: String, point: Point, changes: Vec<Change>) -> Record {
        Record { turn, point, changes, ended: now(), undone: false, tell: None }
    }

    /// Saved before the first change, in case the reply never gets to its end.
    pub fn unfinished(turn: String, point: Point) -> Record {
        Record { ended: 0, ..Record::new(turn, point, vec![]) }
    }

    /// None when there is nothing left that could be undone.
    pub fn load(data: &Path, session: &str) -> Option<Record> {
        let mut record: Record = serde_json::from_slice(&fs::read(file(data, session)?).ok()?).ok()?;
        if !record.point.copy.is_dir() {
            return None;
        }
        if record.changes.is_empty() {
            // The reply was cut off. What is different now is the best guess, and stays so from here on.
            record.changes = undo::changes(&record.point).ok()?;
            for change in &mut record.changes {
                change.later = true;
            }
            if record.changes.is_empty() {
                return None;
            }
            let _ = record.save(data, session);
        }
        Some(record)
    }

    pub fn save(&self, data: &Path, session: &str) -> io::Result<()> {
        let file = file(data, session).ok_or_else(|| io::Error::other("not a session"))?;
        fs::create_dir_all(data.join("records"))?;
        let temporary = file.with_extension("new");
        fs::write(&temporary, serde_json::to_vec(self)?)?;
        fs::rename(temporary, file)
    }

    pub fn forget(data: &Path, session: &str) {
        if let Some(file) = file(data, session) {
            let _ = fs::remove_file(file);
        }
    }

    /// Forgets the undo of a deleted chat, with its copy. Files an undo moved away stay.
    pub fn delete(data: &Path, session: &str) {
        let saved = file(data, session).and_then(|f| fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Record>(&b).ok());
        if let Some(record) = saved.filter(|r| r.point.copy.starts_with(data.join("undo"))) {
            undo::discard(&record.point);
        }
        Record::forget(data, session);
    }

    /// What an undo would change back right now. Leaves out files that this reply did not touch.
    pub fn list(&self) -> Result<Vec<Change>, String> {
        if !self.point.copy.is_dir() {
            return Err("The copy for this undo is no longer kept. Only the last 10 changed replies can be undone.".into());
        }
        let known = |path: &str| self.changes.iter().find(|c| c.path == path);
        let mut out = vec![];
        for mut change in undo::changes(&self.point)? {
            let Some(old) = known(&change.path) else { continue };
            change.later = self.ended == 0 || old.kind != change.kind || (change.kind != ChangeKind::Deleted && self.touched(&change.path));
            out.push(change);
        }
        Ok(out)
    }

    /// The system sets this time on every change, and programs cannot fake it.
    fn touched(&self, path: &str) -> bool {
        let time = |m: fs::Metadata| m.ctime().max(0) as u64 * 1_000_000_000 + m.ctime_nsec().max(0) as u64;
        fs::symlink_metadata(self.point.dir.join(path)).map_or(true, |m| time(m) > self.ended)
    }

    /// Changes the files back, if `expected` is still exactly the list. Returns the record that undoes this.
    pub fn restore(&self, expected: &[Change], store: &Path) -> Result<Record, String> {
        if self.list()? != expected {
            return Err("More files changed since this list was made. Look at the new list first.".into());
        }
        let point = undo::restore(&self.point, expected, store)?;
        let opposite = |c: &Change| {
            let kind = match c.kind {
                ChangeKind::Changed => ChangeKind::Changed,
                ChangeKind::Deleted => ChangeKind::Added,
                ChangeKind::Added => ChangeKind::Deleted,
            };
            Change::new(c.path.clone(), kind)
        };
        // Bringing changes back before the model heard about the undo leaves it nothing to hear.
        let tell = if self.tell.is_some() { None } else { Some(expected.to_vec()) };
        Ok(Record { turn: self.turn.clone(), point, changes: expected.iter().map(opposite).collect(), ended: now(), undone: !self.undone, tell })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, time::Duration};

    const ID: &str = "ses_d41b04670fferl25";

    struct Setup {
        _temp: tempfile::TempDir,
        dir: PathBuf,
        data: PathBuf,
    }

    impl Setup {
        fn new() -> Setup {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let dir = base.join("project");
            fs::create_dir_all(dir.join("sub")).unwrap();
            for (f, text) in [("a.txt", "red"), ("b.txt", "one"), ("sub/c.txt", "see")] {
                fs::write(dir.join(f), text).unwrap();
            }
            Setup { dir, data: base.join("data"), _temp: temp }
        }
        fn store(&self) -> PathBuf {
            self.data.join("undo")
        }
        fn write(&self, f: &str, text: &str) {
            fs::write(self.dir.join(f), text).unwrap();
        }
        fn read(&self, f: &str) -> String {
            fs::read_to_string(self.dir.join(f)).unwrap()
        }
        /// A reply that changes a.txt, adds new.txt and deletes sub/c.txt, saved and loaded again.
        fn reply(&self) -> Record {
            let point = undo::take(&self.dir, &self.store()).unwrap();
            self.write("a.txt", "blue");
            self.write("new.txt", "new");
            fs::remove_file(self.dir.join("sub/c.txt")).unwrap();
            let changes = undo::changes(&point).unwrap();
            std::thread::sleep(Duration::from_millis(5));
            Record::new("msg_1".into(), point, changes).save(&self.data, ID).unwrap();
            std::thread::sleep(Duration::from_millis(5));
            Record::load(&self.data, ID).unwrap()
        }
    }

    #[test]
    fn a_saved_record_can_undo_after_a_restart() {
        let s = Setup::new();
        let record = s.reply();
        let list = record.list().unwrap();
        assert_eq!(list, record.changes);
        assert_eq!(list.len(), 3);
        record.restore(&list, &s.store()).unwrap();
        assert_eq!((s.read("a.txt"), s.read("sub/c.txt")), ("red".into(), "see".into()));
        assert!(!s.dir.join("new.txt").exists());
    }

    #[test]
    fn files_changed_only_later_are_left_alone() {
        let s = Setup::new();
        let record = s.reply();
        s.write("b.txt", "mine");
        s.write("mine.txt", "mine too");
        let list = record.list().unwrap();
        assert!(!list.iter().any(|c| ["b.txt", "mine.txt"].contains(&c.path.as_str())), "{list:?}");
        record.restore(&list, &s.store()).unwrap();
        assert_eq!((s.read("a.txt"), s.read("b.txt"), s.read("mine.txt")), ("red".into(), "mine".into(), "mine too".into()));
    }

    #[test]
    fn a_file_changed_again_is_marked() {
        let s = Setup::new();
        let record = s.reply();
        s.write("a.txt", "mine");
        s.write("sub/c.txt", "written again");
        let later = |list: Vec<Change>| list.into_iter().filter(|c| c.later).map(|c| c.path).collect::<Vec<_>>();
        let first = record.list().unwrap();
        assert_eq!(later(first.clone()), ["a.txt", "sub/c.txt"]);
        s.write("new.txt", "mine");
        assert_eq!(later(record.list().unwrap()), ["a.txt", "new.txt", "sub/c.txt"]);
        assert!(record.restore(&first, &s.store()).is_err(), "the list was out of date");
        assert_eq!(s.read("a.txt"), "mine");
    }

    #[test]
    fn an_undo_of_a_saved_undo_brings_it_back() {
        let s = Setup::new();
        let record = s.reply();
        let undone = record.restore(&record.list().unwrap(), &s.store()).unwrap();
        assert!(undone.undone && undone.tell.is_some());
        undone.save(&s.data, ID).unwrap();
        let undone = Record::load(&s.data, ID).unwrap();
        let list = undone.list().unwrap();
        assert_eq!(list, undone.changes, "nothing is marked as changed later");
        let back = undone.restore(&list, &s.store()).unwrap();
        assert_eq!((s.read("a.txt"), s.read("new.txt")), ("blue".into(), "new".into()));
        assert!(!s.dir.join("sub/c.txt").exists());
        assert!(!back.undone && back.tell.is_none(), "the model already knows this state");
    }

    #[test]
    fn a_missing_copy_gives_no_record() {
        let s = Setup::new();
        let record = s.reply();
        undo::discard(&record.point);
        assert_eq!(Record::load(&s.data, ID), None);
        assert_eq!(Record::load(&s.data, "ses_other"), None);
    }

    #[test]
    fn a_bad_session_id_gives_no_record() {
        let s = Setup::new();
        let record = s.reply();
        for id in ["", "ses_", "../x", "ses_/x", "ses_..", "ses_a.json", "msg_1"] {
            assert!(!is_session(id), "{id}");
            assert_eq!(Record::load(&s.data, id), None);
            assert!(record.save(&s.data, id).is_err());
        }
    }

    /// Undo compares with the copy: files missing from it would look new and be moved away.
    #[test]
    fn a_half_deleted_copy_is_never_offered() {
        let s = Setup::new();
        let record = s.reply();
        let locked = record.point.copy.join("sub");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
        undo::prune(&s.store(), 0);
        let gone = record.point.copy.with_extension("gone");
        assert!(gone.exists(), "the test did not cut the deletion off");
        assert_eq!(Record::load(&s.data, ID), None);
        fs::set_permissions(gone.join("sub"), fs::Permissions::from_mode(0o700)).unwrap();
        undo::prune(&s.store(), 0);
        assert!(!gone.exists());
    }
}
