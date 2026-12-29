//! The chats that were opened since the app started, and what they must know about each other.
use crate::{
    chat::{Chat, ChatEvent},
    models::ModelError,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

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
    /// Keeps the folder for an undo until `done`. False when another chat works there.
    pub fn start_undo(&self, session: &str, dir: &Path) -> bool {
        let mut all = self.0.lock().unwrap();
        if all.iter().any(|(other, work)| other != session && overlap(&work.dir, dir)) {
            return false;
        }
        all.insert(session.into(), Work { dir: dir.into(), changes: true });
        true
    }
    pub fn changes(&self, session: &str) {
        if let Some(work) = self.0.lock().unwrap().get_mut(session) {
            work.changes = true;
        }
    }
    pub fn done(&self, session: &str) {
        self.0.lock().unwrap().remove(session);
    }
    /// Another chat was allowed to change something in this folder, or in one inside or around it, and is not finished.
    pub fn others_change(&self, session: &str, dir: &Path) -> bool {
        self.0.lock().unwrap().iter().any(|(other, work)| other != session && work.changes && overlap(&work.dir, dir))
    }
}

/// Keeps the Mac awake while a model works, but not while every chat waits for the person.
/// Sleep would cut off the reply. The screen may still turn off.
#[derive(Default)]
struct Awake {
    needed_by: HashSet<String>,
    keeper: Option<Child>,
}

impl Awake {
    fn follow(&mut self, session: &str, event: &ChatEvent) {
        match event {
            ChatEvent::Reading | ChatEvent::Answered { .. } | ChatEvent::Background { .. } => drop(self.needed_by.insert(session.into())),
            ChatEvent::Ask { .. } | ChatEvent::Ended { .. } => drop(self.needed_by.remove(session)),
            _ => {}
        }
        self.keep();
    }
    fn forget(&mut self, session: &str) {
        self.needed_by.remove(session);
        self.keep();
    }
    fn keep(&mut self) {
        if self.needed_by.is_empty() {
            if let Some(mut child) = self.keeper.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        } else if self.keeper.is_none() {
            // It also ends by itself when this app is gone.
            let app = std::process::id().to_string();
            self.keeper = Command::new("/usr/bin/caffeinate").args(["-i", "-w", &app]).stdin(Stdio::null()).spawn().ok();
        }
    }
}

/// The number of chats that were tested together on one loaded model.
const MOST: usize = 3;

#[derive(Clone, Copy, PartialEq)]
enum Doing {
    Nothing,
    /// From the moment a message is on its way until the reply has ended. Waiting for an answer counts.
    Replying,
    Shortening,
}

struct Open<T> {
    chat: T,
    /// Every opening gets a new number, so that late events of an older one do not count.
    number: u64,
    model: String,
    doing: Doing,
    /// Grows with every stop, to give up on a message or an answer that waits for its model.
    stops: watch::Sender<u64>,
}

struct Inner<T> {
    open: HashMap<String, Open<T>>,
    last: u64,
    awake: Awake,
}

pub struct Chats<T = Arc<Chat>>(Mutex<Inner<T>>);

impl<T> Default for Chats<T> {
    fn default() -> Chats<T> {
        Chats(Mutex::new(Inner { open: HashMap::new(), last: 0, awake: Awake::default() }))
    }
}

impl<T: Clone> Chats<T> {
    fn with<R>(&self, session: &str, run: impl FnOnce(&mut Open<T>) -> R) -> Option<R> {
        self.0.lock().unwrap().open.get_mut(session).map(run)
    }

    /// Adds a chat, or replaces the one of the same session. Returns its number.
    pub fn put(&self, session: &str, chat: T, model: String) -> u64 {
        let mut inner = self.0.lock().unwrap();
        inner.last += 1;
        inner.awake.forget(session);
        let number = inner.last;
        let old = inner.open.remove(session);
        // Whoever waits for a stop of this session goes on doing so.
        let stops = old.map_or_else(|| watch::channel(0).0, |old| old.stops);
        inner.open.insert(session.into(), Open { chat, number, model, doing: Doing::Nothing, stops });
        number
    }

    pub fn get(&self, session: &str) -> Option<T> {
        self.with(session, |open| open.chat.clone())
    }

    pub fn model(&self, session: &str) -> Option<String> {
        self.with(session, |open| open.model.clone())
    }

    pub fn set_model(&self, session: &str, model: String) {
        self.with(session, |open| open.model = model);
    }

    /// Marks a chat as working and returns the model it needs. Only one model fits in memory, so all working chats must use the same one.
    pub fn claim(&self, session: &str, shorten: bool) -> Result<String, ModelError> {
        let failed = |why: &str| Err(ModelError::Failed(why.into()));
        let mut inner = self.0.lock().unwrap();
        let Some(this) = inner.open.get(session) else { return failed("This chat is not open.") };
        if this.doing != Doing::Nothing {
            return failed("Wait until the reply is finished, or stop it.");
        }
        let others = || inner.open.iter().filter(|(_, open)| open.doing != Doing::Nothing);
        if let Some((other, open)) = others().find(|(_, open)| open.model != this.model) {
            return Err(ModelError::OtherModel { session: other.clone(), model: open.model.clone() });
        }
        if others().count() >= MOST {
            return failed("Three chats are already working. Wait for one, or stop it.");
        }
        let doing = if shorten { Doing::Shortening } else { Doing::Replying };
        let this = inner.open.get_mut(session).unwrap();
        this.doing = doing;
        Ok(this.model.clone())
    }

    /// The work did not start after all.
    pub fn release(&self, session: &str) {
        self.with(session, |open| open.doing = Doing::Nothing);
    }

    /// Keeps up with what a chat reports. False when the chat was replaced or forgotten.
    pub fn follow(&self, session: &str, number: u64, event: &ChatEvent) -> bool {
        let mut inner = self.0.lock().unwrap();
        let Some(open) = inner.open.get_mut(session).filter(|open| open.number == number) else { return false };
        match event {
            // The engine can also go on by itself after a turn has ended.
            ChatEvent::Reading => open.doing = Doing::Replying,
            ChatEvent::Ended { .. } => open.doing = Doing::Nothing,
            // A reply can also be shortened midway, and then goes on.
            ChatEvent::Shortened if open.doing == Doing::Shortening => open.doing = Doing::Nothing,
            _ => {}
        }
        inner.awake.follow(session, event);
        true
    }

    /// The chats that are not finished.
    pub fn working(&self) -> Vec<T> {
        self.0.lock().unwrap().open.values().filter(|open| open.doing != Doing::Nothing).map(|open| open.chat.clone()).collect()
    }

    pub fn is_working(&self, session: &str) -> bool {
        self.with(session, |open| open.doing != Doing::Nothing).unwrap_or(false)
    }

    /// Changes when the person stops this chat.
    pub fn stops(&self, session: &str) -> Option<watch::Receiver<u64>> {
        self.with(session, |open| open.stops.subscribe())
    }

    pub fn stop(&self, session: &str) {
        self.with(session, |open| open.stops.send_modify(|n| *n += 1));
    }

    pub fn stop_all(&self) {
        self.0.lock().unwrap().open.values().for_each(|open| open.stops.send_modify(|n| *n += 1));
    }

    pub fn nothing_works(&self) -> bool {
        self.working().is_empty()
    }

    /// Forgets one chat and returns it.
    pub fn forget(&self, session: &str) -> Option<T> {
        let mut inner = self.0.lock().unwrap();
        inner.awake.forget(session);
        inner.open.remove(session).map(|open| open.chat)
    }

    /// Forgets every chat and returns them.
    pub fn clear(&self) -> Vec<T> {
        let mut inner = self.0.lock().unwrap();
        inner.awake.needed_by.clear();
        inner.awake.keep();
        inner.open.drain().map(|(_, open)| open.chat).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ask::{Ask, Kind},
        chat::Outcome,
        models::{MUSE, QWEN},
    };
    use std::time::Duration;

    fn chats(models: &[&str]) -> (Chats<usize>, Vec<u64>) {
        let chats = Chats::default();
        let numbers = models.iter().enumerate().map(|(n, model)| chats.put(&format!("ses_{n}"), n, model.to_string())).collect();
        (chats, numbers)
    }
    fn ended() -> ChatEvent {
        ChatEvent::Ended { outcome: Outcome::Done, error: None }
    }
    fn asks() -> ChatEvent {
        let ask = Ask { id: "p".into(), kind: Kind::Edit, title: String::new(), detail: vec![], patch: None, files: vec![], can_allow_edits: false, can_change: true, warning: None, no_undo: false };
        ChatEvent::Ask { ask }
    }

    #[test]
    fn another_model_is_refused_while_a_chat_works() {
        let (chats, numbers) = chats(&[MUSE, QWEN]);
        chats.claim("ses_0", false).unwrap();
        assert_eq!(chats.claim("ses_1", false), Err(ModelError::OtherModel { session: "ses_0".into(), model: MUSE.into() }));
        chats.set_model("ses_1", MUSE.into());
        chats.claim("ses_1", false).unwrap();
        chats.release("ses_1");
        chats.set_model("ses_1", QWEN.into());
        assert!(chats.follow("ses_0", numbers[0], &ended()));
        chats.claim("ses_1", true).unwrap();
        assert!(chats.claim("ses_0", false).is_err(), "shortening uses the model too");
        chats.follow("ses_1", numbers[1], &ChatEvent::Shortened);
        chats.claim("ses_0", false).unwrap();
        assert!(matches!(chats.claim("ses_9", false), Err(ModelError::Failed(_))));
    }

    #[test]
    fn a_chat_that_waits_for_an_answer_keeps_its_model() {
        let (chats, numbers) = chats(&[MUSE, QWEN]);
        chats.claim("ses_0", false).unwrap();
        for event in [ChatEvent::Reading, asks(), ChatEvent::Shortened] {
            chats.follow("ses_0", numbers[0], &event);
        }
        assert!(matches!(chats.claim("ses_1", false), Err(ModelError::OtherModel { .. })));
        assert!(chats.claim("ses_0", false).is_err(), "one reply at a time");
        assert_eq!(chats.working(), [0]);
    }

    #[test]
    fn a_fourth_chat_is_refused() {
        let (chats, _) = chats(&[MUSE; 4]);
        for n in 0..3 {
            chats.claim(&format!("ses_{n}"), false).unwrap();
        }
        assert!(matches!(chats.claim("ses_3", false), Err(ModelError::Failed(why)) if why.contains("Three chats")));
        chats.release("ses_1");
        chats.claim("ses_3", false).unwrap();
    }

    #[test]
    fn late_events_of_a_replaced_chat_do_not_count() {
        let (chats, numbers) = chats(&[MUSE]);
        let stops = chats.stops("ses_0").unwrap();
        let new = chats.put("ses_0", 7, MUSE.into());
        assert!(!chats.follow("ses_0", numbers[0], &ChatEvent::Reading));
        assert!(!chats.is_working("ses_0"));
        assert!(chats.follow("ses_0", new, &ChatEvent::Reading));
        assert!(chats.is_working("ses_0"));
        chats.stop("ses_0");
        assert!(stops.has_changed().unwrap(), "a stop still reaches who waited before");
        assert_eq!(chats.clear(), [7]);
        assert!(!chats.follow("ses_0", new, &ChatEvent::Reading));
    }

    #[test]
    fn the_mac_stays_awake_while_any_chat_works() {
        let (chats, n) = chats(&[MUSE, MUSE]);
        let pid = || chats.0.lock().unwrap().awake.keeper.as_ref().map(Child::id);
        chats.follow("ses_0", n[0], &ChatEvent::Reading);
        let first = pid().unwrap();
        chats.follow("ses_1", n[1], &ChatEvent::Reading);
        chats.follow("ses_0", n[0], &asks());
        assert_eq!(pid(), Some(first), "one is enough, and still needed");
        std::thread::sleep(Duration::from_millis(300));
        let kept = Command::new("/usr/bin/pmset").args(["-g", "assertions"]).output().unwrap();
        assert!(String::from_utf8_lossy(&kept.stdout).contains(&format!("pid {first}(caffeinate)")));
        chats.follow("ses_1", n[1], &ended());
        assert_eq!(pid(), None, "the other one only waits for the person");
        assert!(crate::engine::identify(first as i32).is_none(), "still running");
        chats.follow("ses_0", n[0], &ChatEvent::Answered { id: "p".into(), allowed: true });
        assert!(pid().is_some());
        chats.clear();
        assert_eq!(pid(), None);
    }

    #[test]
    fn folders_side_by_side_do_not_warn() {
        let folders = Folders::default();
        folders.working("ses_0", Path::new("/a/site"));
        folders.changes("ses_0");
        for (dir, both) in [("/a/site", true), ("/a", true), ("/a/site/src", true), ("/a/site2", false), ("/b", false)] {
            assert_eq!(folders.others_change("ses_1", Path::new(dir)), both, "{dir}");
        }
        assert!(!folders.others_change("ses_0", Path::new("/a/site")), "itself does not count");
        folders.working("ses_0", Path::new("/a/site"));
        assert!(!folders.others_change("ses_1", Path::new("/a")), "a new reply has changed nothing yet");
    }

    #[test]
    fn an_undo_and_a_reply_know_about_each_other() {
        let (folders, dir) = (Folders::default(), Path::new("/a/site"));
        assert!(folders.start_undo("ses_0", dir));
        assert!(folders.others_change("ses_1", Path::new("/a")), "the other chat must warn");
        assert!(!folders.start_undo("ses_1", dir));
        folders.done("ses_0");
        folders.working("ses_1", dir);
        assert!(!folders.start_undo("ses_0", dir));
        folders.done("ses_1");
        assert!(folders.start_undo("ses_0", dir));
    }

    #[test]
    fn a_claim_names_the_model_to_load() {
        let (chats, _) = chats(&[MUSE]);
        chats.set_model("ses_0", QWEN.into());
        assert_eq!(chats.claim("ses_0", false), Ok(QWEN.into()));
    }

    #[test]
    fn a_forgotten_chat_is_gone_and_no_longer_works() {
        let (chats, numbers) = chats(&[MUSE, QWEN]);
        chats.claim("ses_0", false).unwrap();
        assert!(!chats.nothing_works());
        assert_eq!(chats.forget("ses_0"), Some(0));
        assert!(chats.nothing_works() && chats.get("ses_0").is_none());
        assert!(!chats.follow("ses_0", numbers[0], &ChatEvent::Reading));
        assert_eq!(chats.forget("ses_0"), None);
        assert!(chats.claim("ses_1", false).is_ok());
    }
}
