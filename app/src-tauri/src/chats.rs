//! The chats that were opened since the app started, and what they must know about each other.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The folders where replies are running right now.
#[derive(Default)]
pub struct Folders(Mutex<HashMap<String, Work>>);

struct Work {
    dir: PathBuf,
    /// The reply was allowed to change something.
    changes: bool,
}

/// One is the other, or contains it.
fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

impl Folders {
    pub fn working(&self, session: &str, dir: &Path) {
        self.0.lock().unwrap().insert(session.into(), Work { dir: dir.into(), changes: false });
    }
    pub fn changes(&self, session: &str) {
        if let Some(work) = self.0.lock().unwrap().get_mut(session) {
            work.changes = true;
        }
    }
    pub fn done(&self, session: &str) {
        self.0.lock().unwrap().remove(session);
    }
    fn others(&self, session: &str, dir: &Path, fits: impl Fn(&Work) -> bool) -> bool {
        self.0.lock().unwrap().iter().any(|(other, work)| other != session && overlap(&work.dir, dir) && fits(work))
    }
    /// Another reply is running in this folder, or in one inside or around it.
    pub fn others_work(&self, session: &str, dir: &Path) -> bool {
        self.others(session, dir, |_| true)
    }
    /// The same, for a reply that was already allowed to change something.
    pub fn others_change(&self, session: &str, dir: &Path) -> bool {
        self.others(session, dir, |work| work.changes)
    }
}
