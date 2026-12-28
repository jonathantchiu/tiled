//! What the page can ask for, and everything that must be stopped when the app quits.
use crate::{
    api::Api,
    chat::{Answer, Chat, ChatEvent, Level, Shared, Start},
    engine::{Engine, Paths},
    models::{self, Memory, ModelError, Models},
    theme::Theme,
    undo::Change,
};
use serde::Serialize;
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering::SeqCst},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tokio::sync::{mpsc, oneshot, watch};

/// The last theme that was valid, so a typing mistake never leaves the app unstyled.
pub struct CurrentTheme(pub Mutex<(Theme, Option<String>)>);

#[derive(Clone)]
struct Current {
    chat: Arc<Chat>,
    model: String,
}

/// The open chat. Every start and every leaving gets a new number, and only the newest one counts.
struct Slot<T>(Mutex<(u64, Option<T>)>);

impl<T> Default for Slot<T> {
    fn default() -> Slot<T> {
        Slot(Mutex::new((0, None)))
    }
}

impl<T: Clone> Slot<T> {
    fn number(&self) -> u64 {
        self.0.lock().unwrap().0
    }
    fn get(&self) -> Option<T> {
        self.0.lock().unwrap().1.clone()
    }
    /// Empties it. Returns the new number and what was there.
    fn clear(&self) -> (u64, Option<T>) {
        let mut slot = self.0.lock().unwrap();
        slot.0 += 1;
        (slot.0, slot.1.take())
    }
    /// Gives the value back when something newer has happened since `number`.
    fn put(&self, number: u64, value: T) -> Result<(), T> {
        let mut slot = self.0.lock().unwrap();
        if slot.0 != number {
            return Err(value);
        }
        slot.1 = Some(value);
        Ok(())
    }
    fn change(&self, change: impl FnOnce(&mut T)) {
        if let Some(value) = self.0.lock().unwrap().1.as_mut() {
            change(value);
        }
    }
}

/// None when the person stopped or left before the work was done.
async fn unless_stopped<T>(stops: &mut watch::Receiver<u64>, work: impl Future<Output = T>) -> Option<T> {
    let done = tokio::select! {
        done = work => done,
        _ = stops.changed() => return None,
    };
    (!stops.has_changed().unwrap_or(true)).then_some(done)
}

/// Keeps the Mac awake while the model works, but not while it waits for the person.
/// Sleep would cut off the reply. The screen may still turn off.
#[derive(Default)]
struct Awake(Mutex<Option<Child>>);

impl Awake {
    fn follow(&self, event: &ChatEvent) {
        match event {
            ChatEvent::Reading | ChatEvent::Answered { .. } | ChatEvent::Background { .. } => {
                let mut kept = self.0.lock().unwrap();
                if kept.is_none() {
                    // It also ends by itself when this app is gone.
                    let app = std::process::id().to_string();
                    *kept = Command::new("/usr/bin/caffeinate").args(["-i", "-w", &app]).stdin(Stdio::null()).spawn().ok();
                }
            }
            ChatEvent::Ask { .. } | ChatEvent::Ended { .. } => self.release(),
            _ => {}
        }
    }
    fn release(&self) {
        if let Some(mut child) = self.0.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    #[cfg(test)]
    fn pid(&self) -> Option<u32> {
        self.0.lock().unwrap().as_ref().map(Child::id)
    }
}

const IDLE: u8 = 0;
const REPLYING: u8 = 1;
const SHORTENING: u8 = 2;

pub struct App {
    shared: Shared,
    paths: Paths,
    models: Arc<Models>,
    engine: tokio::sync::Mutex<Option<Engine>>,
    current: Slot<Current>,
    activity: AtomicU8,
    awake: Awake,
    /// Grows with every stop, to give up on a message or an answer that waits for its model.
    stops: watch::Sender<u64>,
}

type Outcome<T> = Result<T, ModelError>;

fn failed(e: impl ToString) -> ModelError {
    ModelError::Failed(e.to_string())
}

impl App {
    pub fn new(paths: Paths) -> App {
        App {
            models: Arc::new(Models::new(&paths.home)),
            shared: Shared::new(&paths.data),
            paths,
            engine: Default::default(),
            current: Default::default(),
            activity: Default::default(),
            awake: Default::default(),
            stops: watch::channel(0).0,
        }
    }

    /// The running engine. Starts one if there is none or it has stopped.
    pub async fn api(&self) -> Result<Api, String> {
        let mut engine = self.engine.lock().await;
        if engine.as_mut().is_none_or(Engine::has_stopped) {
            *engine = None;
            *engine = Some(Engine::start(&self.paths).await?);
        }
        Ok(Api::of(engine.as_ref().unwrap()))
    }

    fn current(&self) -> Outcome<Current> {
        self.current.get().ok_or_else(|| failed("There is no open chat."))
    }

    /// Loads a model. False when the person stopped or left first.
    async fn load(&self, stops: &mut watch::Receiver<u64>, model: String, anyway: bool) -> Outcome<bool> {
        let models = self.models.clone();
        // Runs on its own: stopping only stops the waiting, and the model is ready for the next message.
        let load = tauri::async_runtime::spawn(async move { models.load(&model, anyway).await });
        match unless_stopped(stops, load).await {
            Some(loaded) => loaded.map_err(failed)?.map(|()| true),
            None => Ok(false),
        }
    }

    /// Ends the current chat. Returns the number for the next one.
    fn leave(&self) -> u64 {
        let (number, old) = self.current.clear();
        self.stops.send_modify(|n| *n += 1);
        self.activity.store(IDLE, SeqCst);
        self.awake.release();
        if let Some(old) = old {
            old.chat.leave(); // an answer that waits for its model may still hold it
        }
        number
    }

    /// Stops the engine, unloads the model, and stops LM Studio's server if this app started it.
    async fn close(&self) {
        self.leave();
        if let Some(engine) = self.engine.lock().await.take() {
            engine.stop().await;
        }
        self.models.release().await;
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    theme: Theme,
    theme_error: Option<String>,
    home: PathBuf,
}

#[tauri::command]
pub fn hello(app: State<App>, current: State<CurrentTheme>) -> Hello {
    let (theme, theme_error) = current.0.lock().unwrap().clone();
    Hello { theme, theme_error, home: app.paths.home.clone() }
}

#[tauri::command]
pub async fn start(handle: AppHandle, app: State<'_, App>, start: Start) -> Outcome<Option<PathBuf>> {
    let number = app.leave();
    let dir = match &start.dir {
        Some(dir) => {
            let dir = dir.canonicalize().map_err(|e| failed(format!("{}: {e}", dir.display())))?;
            if !dir.is_dir() {
                return Err(failed(format!("{} is not a folder.", dir.display())));
            }
            Some(dir)
        }
        None => None,
    };
    let model = start.model.clone();
    let (out, mut events) = mpsc::unbounded_channel();
    let chat = Chat::start(app.api().await.map_err(failed)?, start, app.shared.clone(), out).await.map_err(failed)?;
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            let app = handle.state::<App>();
            if app.current.number() != number {
                break;
            }
            app.awake.follow(&event);
            match event {
                // The engine can also go on by itself after a turn has ended.
                ChatEvent::Reading => app.activity.store(REPLYING, SeqCst),
                ChatEvent::Ended { .. } => app.activity.store(IDLE, SeqCst),
                // A reply can also be shortened midway, and then goes on.
                ChatEvent::Shortened => drop(app.activity.compare_exchange(SHORTENING, IDLE, SeqCst, SeqCst)),
                _ => {}
            }
            let _ = handle.emit("chat", event);
        }
    });
    let current = Current { chat: Arc::new(chat), model };
    app.current.put(number, current).map_err(|_| failed("Another chat was opened in the meantime."))?;
    Ok(dir)
}

/// Makes sure the chat's model is loaded, then sends. False when it was stopped first.
#[tauri::command]
pub async fn send(app: State<'_, App>, text: String, anyway: bool) -> Outcome<bool> {
    let mut stops = app.stops.subscribe();
    let Current { chat, model } = app.current()?;
    if !app.load(&mut stops, model, anyway).await? {
        return Ok(false);
    }
    app.activity.store(REPLYING, SeqCst);
    chat.send(&text).await.map_err(|e| {
        app.activity.store(IDLE, SeqCst);
        failed(e)
    })?;
    Ok(true)
}

#[tauri::command]
pub async fn answer(app: State<'_, App>, id: String, answer: Answer) -> Outcome<()> {
    let mut stops = app.stops.subscribe();
    let Current { chat, model } = app.current()?;
    // The model unloads after 10 idle minutes, and an answer can take longer than that.
    if answer != Answer::Deny(None) && !app.load(&mut stops, model, true).await? {
        return Err(failed("This request is no longer waiting."));
    }
    chat.answer(&id, answer).await.map_err(failed)
}

#[tauri::command]
pub async fn stop(app: State<'_, App>) -> Outcome<()> {
    app.stops.send_modify(|n| *n += 1);
    app.current()?.chat.stop().await.map_err(failed)
}

#[tauri::command]
pub async fn set_model(app: State<'_, App>, model: String, level: Level) -> Outcome<()> {
    app.current()?.chat.set_model(&model, level).await.map_err(failed)?;
    app.current.change(|current| current.model = model);
    Ok(())
}

#[tauri::command]
pub async fn shorten(app: State<'_, App>) -> Outcome<()> {
    let Current { chat, model } = app.current()?;
    app.models.load(&model, true).await?;
    app.activity.store(SHORTENING, SeqCst);
    chat.shorten().await.map_err(|e| {
        app.activity.store(IDLE, SeqCst);
        failed(e)
    })
}

#[tauri::command]
pub async fn undo_list(app: State<'_, App>) -> Outcome<Vec<Change>> {
    app.current()?.chat.undo_list().await.map_err(failed)
}

#[tauri::command]
pub async fn undo(app: State<'_, App>, expected: Vec<Change>) -> Outcome<()> {
    app.current()?.chat.undo(expected).await.map_err(failed)
}

#[tauri::command]
pub fn leave(app: State<App>) {
    app.leave();
}

#[tauri::command]
pub async fn pick_folder(window: WebviewWindow) -> Option<PathBuf> {
    let (tx, rx) = oneshot::channel();
    window.dialog().file().set_parent(&window).pick_folder(move |folder| drop(tx.send(folder)));
    rx.await.ok()??.into_path().ok()
}

#[tauri::command]
pub fn open_link(url: String) -> Outcome<()> {
    if !is_web_link(&url) {
        return Err(failed("Only web links can be opened."));
    }
    Command::new("/usr/bin/open").arg(&url).spawn().map(drop).map_err(failed)
}

/// Other kinds of links could open files or start apps.
pub fn is_web_link(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(|c: char| c.is_control() || c.is_whitespace())
}

#[tauri::command]
pub async fn memory() -> Memory {
    models::memory().await
}

/// Quits, but asks first while a chat is working.
pub fn quit(handle: &AppHandle) {
    let handle = handle.clone();
    if handle.state::<App>().activity.load(SeqCst) == IDLE {
        return handle.exit(0);
    }
    let buttons = MessageDialogButtons::OkCancelCustom("Stop and quit".into(), "Keep running".into());
    let question = handle.dialog().message("A chat is still working. Quitting stops it.").title("Quit?").buttons(buttons);
    question.show(move |yes| {
        if yes {
            handle.exit(0);
        }
    });
}

/// The last thing that runs, however the app was asked to quit.
pub fn close(handle: &AppHandle) {
    for window in handle.webview_windows().values() {
        let _ = window.hide();
    }
    let app = handle.state::<App>();
    tauri::async_runtime::block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(20), app.close()).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_that_starts_late_does_not_replace_a_newer_one() {
        let slot = Slot::default();
        let first = slot.clear().0;
        let second = slot.clear().0;
        assert!(slot.put(second, "second").is_ok());
        assert_eq!(slot.put(first, "first"), Err("first"));
        assert_eq!(slot.get(), Some("second"));
        assert_eq!(slot.clear().1, Some("second"));
        assert_eq!(slot.get(), None);
        assert_eq!(slot.put(second, "second"), Err("second"), "left while it was starting");
    }

    #[tokio::test]
    async fn work_that_was_stopped_gives_no_result() {
        let (stop, mut stops) = watch::channel(0);
        assert_eq!(unless_stopped(&mut stops, async { 1 }).await, Some(1));
        let slow = async {
            stop.send_modify(|n| *n += 1);
            2
        };
        assert_eq!(unless_stopped(&mut stops, slow).await, None);
        stops.borrow_and_update();
        stop.send_modify(|n| *n += 1);
        assert_eq!(unless_stopped(&mut stops, std::future::pending::<u8>()).await, None);
    }

    #[test]
    fn the_mac_stays_awake_only_while_the_model_works() {
        let awake = Awake::default();
        let ask = || ChatEvent::Answered { id: "p".into(), allowed: true };
        awake.follow(&ChatEvent::Reading);
        let pid = awake.pid().unwrap();
        awake.follow(&ask());
        assert_eq!(awake.pid(), Some(pid), "one is enough");
        std::thread::sleep(Duration::from_millis(300));
        let kept = Command::new("/usr/bin/pmset").args(["-g", "assertions"]).output().unwrap();
        assert!(String::from_utf8_lossy(&kept.stdout).contains(&format!("pid {pid}(caffeinate)")));
        awake.follow(&ChatEvent::Ended { outcome: crate::chat::Outcome::Done, error: None });
        assert_eq!(awake.pid(), None);
        assert!(crate::engine::identify(pid as i32).is_none(), "still running");
    }
}
