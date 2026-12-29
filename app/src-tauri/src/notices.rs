//! Mac notifications for requests that wait while the person is in another app. A request can be answered right in one.
use crate::ask::{Ask, Kind};
use block2::{Block, RcBlock};
use objc2::{
    ClassType, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_foundation::{NSArray, NSBundle, NSSet, NSString};
use serde::Serialize;
use std::{ptr::null_mut, sync::OnceLock, time::Duration};

/// What the person did with a notification.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    Allow,
    Deny,
    /// They clicked the notification itself.
    Show,
}

/// What a notification says.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// All of the request can be read in the notification, so it may be allowed there.
    pub can_allow: bool,
}

/// About what macOS shows of a notification that is folded open.
const MOST_CHARACTERS: usize = 260;
const MOST_LINES: usize = 6;

/// Characters that could hide or reorder part of a command.
fn hides(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

fn fits(text: &str) -> bool {
    text.chars().count() <= MOST_CHARACTERS && text.lines().count() <= MOST_LINES && !text.contains(hides)
}

/// The changed lines of an edit, or only their number when they are too many.
fn edit(patch: &str) -> String {
    let lines: Vec<&str> = patch.lines().skip_while(|l| !l.starts_with("@@")).filter(|l| l.starts_with(['+', '-'])).collect();
    let shown = lines.join("\n");
    if !shown.is_empty() && shown.chars().count() <= MOST_CHARACTERS / 2 && lines.len() < MOST_LINES && !shown.contains(hides) {
        return shown;
    }
    let count = |sign| lines.iter().filter(|l| l.starts_with(sign)).count();
    format!("{} lines added, {} removed. Click to see them.", count('+'), count('-'))
}

/// `problem` is why an earlier answer did not work.
pub fn words(ask: &Ask, problem: Option<&str>) -> Notice {
    let mut lines: Vec<String> = problem.map(str::to_string).into_iter().collect();
    lines.extend(ask.detail.iter().cloned());
    lines.extend(ask.patch.as_deref().map(edit));
    lines.extend(ask.warning.clone());
    if ask.no_undo {
        lines.push("Undo is not available.".into());
    }
    let (title, body) = (ask.title.clone(), lines.join("\n"));
    if fits(&body) && title.chars().count() < 80 && !title.contains(hides) && (ask.kind != Kind::Edit || ask.patch.is_some()) {
        return Notice { title, body, can_allow: true };
    }
    let start: String = body.chars().filter(|c| !hides(*c)).take(MOST_CHARACTERS / 2).collect();
    let title = title.chars().filter(|c| !hides(*c)).take(80).collect();
    Notice { title, body: format!("Too long to allow from here. Click to read all of it.\n{start}…"), can_allow: false }
}

const ALLOW: &str = "allow";
const DENY: &str = "deny";
/// Requests that can be allowed in the notification, and those that must be read in the app.
const SHORT: &str = "short";
const LONG: &str = "long";
/// A click on the notification itself.
const CLICK: &str = "com.apple.UNNotificationDefaultActionIdentifier";

/// UNAuthorizationOptions and UNNotificationPresentationOptions.
const SOUND_AND_ALERT: usize = 1 << 1 | 1 << 2;
const SOUND_LIST_BANNER: usize = 1 << 1 | 1 << 3 | 1 << 4;
/// UNNotificationActionOptions: not on a locked screen, and shown in red.
const UNLOCKED: usize = 1;
const RED: usize = 1 << 1;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

type Run = Box<dyn Fn(String, String, Pressed) + Send + Sync>;
static PRESSED: OnceLock<Run> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no requirements for its subclasses, and this one does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "TiledNotices"]
    struct Listener;

    impl Listener {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn answered(&self, _center: &AnyObject, response: &AnyObject, done: &Block<dyn Fn()>) {
            // SAFETY: the documented properties of a UNNotificationResponse.
            let (action, id): (Retained<NSString>, Retained<NSString>) = unsafe {
                let notification: Retained<AnyObject> = msg_send![response, notification];
                let request: Retained<AnyObject> = msg_send![&*notification, request];
                (msg_send![response, actionIdentifier], msg_send![&*request, identifier])
            };
            let pressed = match action.to_string().as_str() {
                ALLOW => Some(Pressed::Allow),
                DENY => Some(Pressed::Deny),
                CLICK => Some(Pressed::Show),
                _ => None,
            };
            if let Some((run, (pressed, (session, ask)))) = PRESSED.get().zip(pressed.zip(id.to_string().split_once(' ').map(|(s, a)| (s.to_string(), a.to_string())))) {
                run(session, ask, pressed);
            }
            done.call(());
        }

        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn shows(&self, _center: &AnyObject, _notification: &AnyObject, done: &Block<dyn Fn(usize)>) {
            done.call((SOUND_LIST_BANNER,));
        }
    }
);

/// None when the program does not run as an app, as during development. macOS would end it.
fn center() -> Option<Retained<AnyObject>> {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier()?;
    if !bundle.bundlePath().to_string().ends_with(".app") {
        return None;
    }
    // SAFETY: the documented class method, called in an app with an identifier.
    unsafe { msg_send![objc2::class!(UNUserNotificationCenter), currentNotificationCenter] }
}

fn id(session: &str, ask: &str) -> Retained<NSString> {
    NSString::from_str(&format!("{session} {ask}"))
}

/// Call once at the start. `run` gets the session, the request and what the person did.
pub fn start(run: impl Fn(String, String, Pressed) + Send + Sync + 'static) {
    let Some(center) = center() else { return };
    if PRESSED.set(Box::new(run)).is_err() {
        return;
    }
    let action = |id: &str, title: &str, options: usize| -> Retained<AnyObject> {
        // SAFETY: the documented class method with its documented types.
        unsafe { msg_send![objc2::class!(UNNotificationAction), actionWithIdentifier: &*NSString::from_str(id), title: &*NSString::from_str(title), options: options] }
    };
    let category = |id: &str, actions: &[Retained<AnyObject>]| -> Retained<AnyObject> {
        let none = NSArray::<NSString>::new();
        // SAFETY: as above.
        unsafe {
            msg_send![objc2::class!(UNNotificationCategory), categoryWithIdentifier: &*NSString::from_str(id), actions: &*NSArray::from_retained_slice(actions), intentIdentifiers: &*none, options: 0usize]
        }
    };
    let (allow, deny) = (action(ALLOW, "Approve", UNLOCKED), action(DENY, "Deny", RED));
    let categories = NSArray::from_retained_slice(&[category(SHORT, &[allow, deny.clone()]), category(LONG, &[deny])]);
    // SAFETY: as above. The center keeps only a weak reference, so the listener is leaked on purpose.
    unsafe {
        let listener: Retained<Listener> = msg_send![Listener::class(), new];
        let _: () = msg_send![&*center, setDelegate: Retained::into_raw(listener)];
        let set: Retained<NSSet> = msg_send![NSSet::<AnyObject>::class(), setWithArray: &*categories];
        let _: () = msg_send![&*center, setNotificationCategories: &*set];
        // What is left from before belongs to requests that no longer wait.
        let _: () = msg_send![&*center, removeAllDeliveredNotifications];
    }
}

/// Lets macOS ask the person whether this app may notify them. It asks only once.
pub fn ask_permission() {
    let Some(center) = center() else { return };
    let done = RcBlock::new(|_: Bool, _: *mut AnyObject| {});
    // SAFETY: the documented method. It copies the block.
    unsafe { msg_send![&*center, requestAuthorizationWithOptions: SOUND_AND_ALERT, completionHandler: &*done] }
}

/// `chat` is the title of the chat that asks.
pub fn show(session: &str, ask: &str, chat: &str, notice: &Notice) {
    let Some(center) = center() else { return };
    let text = NSString::from_str;
    let kind = if notice.can_allow { SHORT } else { LONG };
    // SAFETY: documented classes and setters with their documented types. A null trigger means now, and a null block that nobody waits.
    unsafe {
        let content: Retained<AnyObject> = msg_send![objc2::class!(UNMutableNotificationContent), new];
        let sound: Retained<AnyObject> = msg_send![objc2::class!(UNNotificationSound), defaultSound];
        let _: () = msg_send![&*content, setTitle: &*text(&notice.title)];
        let _: () = msg_send![&*content, setSubtitle: &*text(chat)];
        let _: () = msg_send![&*content, setBody: &*text(&notice.body)];
        let _: () = msg_send![&*content, setSound: &*sound];
        let _: () = msg_send![&*content, setCategoryIdentifier: &*text(kind)];
        let _: () = msg_send![&*content, setThreadIdentifier: &*text(session)];
        let request: Retained<AnyObject> =
            msg_send![objc2::class!(UNNotificationRequest), requestWithIdentifier: &*id(session, ask), content: &*content, trigger: null_mut::<AnyObject>()];
        let _: () = msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: null_mut::<Block<dyn Fn(*mut AnyObject)>>()];
    }
}

/// Takes a notification away, because its request was answered.
pub fn clear(session: &str, ask: &str) {
    let Some(center) = center() else { return };
    let ids = NSArray::from_retained_slice(&[id(session, ask)]);
    // SAFETY: the documented methods.
    unsafe {
        let _: () = msg_send![&*center, removePendingNotificationRequestsWithIdentifiers: &*ids];
        let _: () = msg_send![&*center, removeDeliveredNotificationsWithIdentifiers: &*ids];
    }
}

/// Whether the person sees notifications of this app.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Allowed {
    /// macOS has not asked yet.
    Unasked,
    Off,
    /// They disappear by themselves after a few seconds.
    Brief,
    /// They stay until they are answered.
    Lasting,
}

pub async fn allowed() -> Allowed {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    {
        let Some(center) = center() else { return Allowed::Off };
        let done = RcBlock::new(move |settings: *mut AnyObject| {
            // SAFETY: the documented properties of a UNNotificationSettings, which is there for the time of this call.
            let (status, style): (isize, isize) = unsafe { (msg_send![settings, authorizationStatus], msg_send![settings, alertStyle]) };
            let _ = tx.send(match (status, style) {
                (0, _) => Allowed::Unasked,
                (1, _) | (_, 0) => Allowed::Off,
                (_, 2) => Allowed::Lasting,
                _ => Allowed::Brief,
            });
        });
        // SAFETY: the documented method. It copies the block.
        let _: () = unsafe { msg_send![&*center, getNotificationSettingsWithCompletionHandler: &*done] };
    }
    tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.ok().flatten().unwrap_or(Allowed::Off)
}

/// Opens the page of System Settings about notifications.
pub fn open_settings(app: &str) {
    let _ = std::process::Command::new("/usr/bin/open").arg(format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={app}")).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(kind: Kind, title: &str, detail: &str) -> Ask {
        Ask {
            id: "p".into(), kind, title: title.into(), detail: if detail.is_empty() { vec![] } else { vec![detail.into()] },
            patch: None, files: vec![], can_allow_edits: false, can_change: true, warning: None, no_undo: false,
        }
    }

    #[test]
    fn a_short_command_can_be_allowed_with_everything_said_about_it() {
        let command = Ask { warning: Some("This can overwrite or delete: a.txt".into()), no_undo: true, ..ask(Kind::Command, "Run this command?", "rm a.txt") };
        let n = words(&command, None);
        assert_eq!((n.title.as_str(), n.can_allow), ("Run this command?", true));
        assert_eq!(n.body, "rm a.txt\nThis can overwrite or delete: a.txt\nUndo is not available.");
        assert!(words(&command, Some("That did not work.")).body.starts_with("That did not work.\nrm a.txt"));
    }

    #[test]
    fn what_is_not_completely_visible_cannot_be_allowed() {
        let long = format!("echo {}; rm -rf ~", "x".repeat(300));
        for hidden in [long.as_str(), "a\nb\nc\nd\ne\nf\nrm -rf ~", "ls \u{202e}~ fr- mr", "ls\rrm -rf ~", "ls\u{200b}"] {
            let n = words(&ask(Kind::Command, "Run this command?", hidden), None);
            assert!(!n.can_allow, "{hidden}");
            assert!(n.body.contains("Click to read") && !n.body.contains(hides), "{}", n.body);
        }
        assert!(!words(&ask(Kind::Edit, &format!("Change {}?", "x".repeat(200)), ""), None).can_allow);
        assert!(!words(&ask(Kind::Edit, "Change a.txt?", ""), None).can_allow, "nothing is known about the change");
    }

    #[test]
    fn an_edit_shows_its_lines_or_their_number() {
        let patch = |lines: &str| Ask { patch: Some(format!("--- a.txt\n+++ a.txt\n@@ -1 +1 @@\n same\n{lines}")), ..ask(Kind::Edit, "Change a.txt?", "") };
        assert_eq!(words(&patch("-red\n+blue\n"), None).body, "-red\n+blue");
        let n = words(&patch(&"+more\n".repeat(40)), None);
        assert_eq!((n.body.as_str(), n.can_allow), ("40 lines added, 0 removed. Click to see them.", true));
    }
}
