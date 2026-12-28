//! What the page can ask for, and everything that must be stopped when the app quits.
use crate::{
    api::Api,
    chat::{Answer, Chat, ChatEvent, Level, Start},
    engine::{Engine, Paths},
    models::{self, Memory, ModelError, Models},
    theme::Theme,
    undo::Change,
};
use serde::Serialize;
use std::{
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, AtomicU64, Ordering::SeqCst},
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

const IDLE: u8 = 0;
const REPLYING: u8 = 1;
const SHORTENING: u8 = 2;

pub struct App {
    paths: Paths,
    models: Arc<Models>,
    engine: tokio::sync::Mutex<Option<Engine>>,
    current: Mutex<Option<Current>>,
    /// Grows with every new chat, so late events of an old one are dropped.
    number: AtomicU64,
    activity: AtomicU8,
    /// Grows with every stop, to give up on a message that waits for its model.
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
            paths,
            engine: Default::default(),
            current: Default::default(),
            number: Default::default(),
            activity: Default::default(),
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
        self.current.lock().unwrap().clone().ok_or_else(|| failed("There is no open chat."))
    }

    fn leave(&self) {
        self.number.fetch_add(1, SeqCst);
        self.stops.send_modify(|n| *n += 1);
        self.activity.store(IDLE, SeqCst);
        // Dropping a chat stops its reply.
        self.current.lock().unwrap().take();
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
    app.leave();
    let number = app.number.load(SeqCst);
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
    let chat = Chat::start(app.api().await.map_err(failed)?, start, app.paths.data.join("undo"), out).await.map_err(failed)?;
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            let app = handle.state::<App>();
            if app.number.load(SeqCst) != number {
                break;
            }
            match event {
                ChatEvent::Ended { .. } => app.activity.store(IDLE, SeqCst),
                // A reply can also be shortened midway, and then goes on.
                ChatEvent::Shortened => drop(app.activity.compare_exchange(SHORTENING, IDLE, SeqCst, SeqCst)),
                _ => {}
            }
            let _ = handle.emit("chat", event);
        }
    });
    *app.current.lock().unwrap() = Some(Current { chat: Arc::new(chat), model });
    Ok(dir)
}

/// Makes sure the chat's model is loaded, then sends. False when it was stopped first.
#[tauri::command]
pub async fn send(app: State<'_, App>, text: String, anyway: bool) -> Outcome<bool> {
    let Current { chat, model } = app.current()?;
    let mut stops = app.stops.subscribe();
    let models = app.models.clone();
    // Runs on its own: stopping only stops the waiting, and the model is ready for the next message.
    let load = tauri::async_runtime::spawn(async move { models.load(&model, anyway).await });
    tokio::select! {
        loaded = load => loaded.map_err(failed)??,
        _ = stops.changed() => return Ok(false),
    }
    if stops.has_changed().unwrap_or(true) {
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
    let Current { chat, model } = app.current()?;
    if answer != Answer::Deny(None) {
        // The model unloads after 10 idle minutes, and an answer can take longer than that.
        app.models.load(&model, true).await?;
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
    if let Some(current) = app.current.lock().unwrap().as_mut() {
        current.model = model;
    }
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
