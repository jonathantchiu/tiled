//! What the page can ask for, and everything that must be stopped when the app quits.
use crate::{
    api::Api,
    ask::Ask,
    chat::{self, Answer, Chat, ChatEvent, Level, Mode, Opened, Shared, Start},
    chats::Chats,
    engine::{Engine, Paths},
    files::{self, Listing, Preview},
    models::{self, Memory, ModelError, Models},
    notices::{self, Allowed, Pressed},
    record::{self, Record},
    skills::{self, Skill},
    terminal::Terminals,
    theme::{self, Theme},
    undo::Change,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewWindow,
    ipc::{Channel, InvokeResponseBody, Response},
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tokio::sync::{mpsc, oneshot, watch};

pub struct CurrentTheme {
    pub path: PathBuf,
    /// The last theme that was valid, so a typing mistake never leaves the app unstyled.
    pub now: Mutex<(Theme, Option<String>)>,
}

/// None when the person stopped or left before the work was done.
async fn unless_stopped<T>(stops: &mut watch::Receiver<u64>, work: impl Future<Output = T>) -> Option<T> {
    let done = tokio::select! {
        done = work => done,
        _ = stops.changed() => return None,
    };
    (!stops.has_changed().unwrap_or(true)).then_some(done)
}

pub struct App {
    paths: Paths,
    shared: Shared,
    models: Arc<Models>,
    engine: tokio::sync::Mutex<Option<Engine>>,
    chats: Chats,
    terminals: Terminals,
    /// The requests that wait for an answer, by session and name.
    asks: Mutex<HashMap<(String, String), Ask>>,
    /// Chats are opened one at a time, so that none is opened twice.
    opening: tokio::sync::Mutex<()>,
}

type Outcome<T> = Result<T, ModelError>;

fn failed(e: impl ToString) -> ModelError {
    ModelError::Failed(e.to_string())
}

/// For a notification. The page has its own words, with buttons.
fn in_words(problem: ModelError) -> String {
    match problem {
        ModelError::Failed(why) => why,
        ModelError::NoLmStudio => "LM Studio is not installed, or was moved.".into(),
        ModelError::NotDownloaded(model) => format!("{model} is not downloaded."),
        _ => "The model could not be loaded.".into(),
    }
}

/// The page has its own answer to a missing folder.
fn refused(why: String) -> ModelError {
    if why == chat::NO_FOLDER { ModelError::NoFolder } else { ModelError::Failed(why) }
}

impl App {
    pub fn new(paths: Paths) -> App {
        App {
            shared: Shared::new(&paths.data),
            models: Arc::new(Models::new(&paths.home)),
            paths,
            engine: Default::default(),
            chats: Default::default(),
            terminals: Default::default(),
            asks: Default::default(),
            opening: Default::default(),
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

    /// Loads a model. False when the person stopped first.
    async fn load(&self, stops: &mut watch::Receiver<u64>, model: String, anyway: bool) -> Outcome<bool> {
        let models = self.models.clone();
        // Runs on its own: stopping only stops the waiting, and the model is ready for the next message.
        let load = tauri::async_runtime::spawn(async move { models.load(&model, anyway).await });
        match unless_stopped(stops, load).await {
            Some(loaded) => loaded.map_err(failed)?.map(|()| true),
            None => Ok(false),
        }
    }

    /// Passes on what the chat reports, together with its session, until it is replaced or forgotten.
    fn add(&self, handle: &AppHandle, chat: Chat, model: String, mut events: mpsc::UnboundedReceiver<ChatEvent>) -> Arc<Chat> {
        let (handle, session) = (handle.clone(), chat.session().to_string());
        let chat = Arc::new(chat);
        let number = self.chats.put(&session, chat.clone(), model);
        tauri::async_runtime::spawn(async move {
            while let Some(event) = events.recv().await {
                let app = handle.state::<App>();
                if !app.chats.follow(&session, number, &event) {
                    break;
                }
                app.notice(&handle, &session, &event);
                let _ = handle.emit("chat", (&session, event));
            }
        });
        chat
    }

    /// Notifies about a request when the person is not in this app.
    fn notice(&self, handle: &AppHandle, session: &str, event: &ChatEvent) {
        let key = |id: &str| (session.to_string(), id.to_string());
        match event {
            ChatEvent::Ask { ask } => {
                self.asks.lock().unwrap().insert(key(&ask.id), ask.clone());
                if !handle.webview_windows().values().any(|w| w.is_focused().unwrap_or(false)) {
                    self.notify(handle, session, ask.id.clone(), None);
                }
            }
            ChatEvent::Answered { id, .. } => {
                self.asks.lock().unwrap().remove(&key(id));
                notices::clear(session, id);
            }
            _ => {}
        }
    }

    fn notify(&self, handle: &AppHandle, session: &str, id: String, problem: Option<String>) {
        let (handle, session) = (handle.clone(), session.to_string());
        tauri::async_runtime::spawn(async move {
            let app = handle.state::<App>();
            let title = match app.api().await {
                Ok(api) => api.info(&session).await.map(|info| info.title).unwrap_or_default(),
                Err(_) => String::new(),
            };
            // It may have been answered in the meantime.
            let asks = app.asks.lock().unwrap();
            if let Some(ask) = asks.get(&(session.clone(), id.clone())) {
                notices::show(&session, &id, &title, &notices::words(ask, problem.as_deref()));
            }
        });
    }

    async fn answer(&self, session: &str, id: &str, answer: Answer) -> Outcome<()> {
        let gone = || failed("This request is no longer waiting.");
        let mut stops = self.chats.stops(session).ok_or_else(gone)?;
        let (chat, model) = self.chats.get(session).zip(self.chats.model(session)).ok_or_else(gone)?;
        if !self.chats.is_working(session) {
            return Err(gone());
        }
        // The model unloads after 10 idle minutes, and an answer can take longer than that.
        if answer != Answer::Deny(None) && !self.load(&mut stops, model, true).await? {
            return Err(gone());
        }
        chat.answer(id, answer).await.map_err(failed)
    }

    async fn open(&self, handle: &AppHandle, session: &str) -> Outcome<(Arc<Chat>, Opened)> {
        let old = self.chats.get(session);
        if let Some(old) = &old {
            old.leave();
        }
        let (out, events) = mpsc::unbounded_channel();
        let (chat, opened) = Chat::open(self.api().await.map_err(failed)?, session, self.shared.clone(), out).await.map_err(failed)?;
        if let Some(old) = old {
            // Only the engine was started again, so the person's choice stays.
            chat.set_mode(old.mode()).await.map_err(failed)?;
        }
        Ok((self.add(handle, chat, opened.model.clone(), events), opened))
    }

    /// An opened chat. If its engine has stopped, it goes on with a new one.
    async fn chat(&self, handle: &AppHandle, session: &str) -> Outcome<Arc<Chat>> {
        let one = self.opening.lock().await;
        self.chat_alone(&one, handle, session).await
    }

    /// The same, for a caller that needs the lock a little longer.
    async fn chat_alone(&self, _one: &tokio::sync::MutexGuard<'_, ()>, handle: &AppHandle, session: &str) -> Outcome<Arc<Chat>> {
        let chat = self.chats.get(session).ok_or_else(|| failed("This chat is not open."))?;
        if chat.runs_on(&self.api().await.map_err(failed)?) {
            return Ok(chat);
        }
        Ok(self.open(handle, session).await?.0)
    }

    /// Gets a chat ready for work, and the model it needs. The lock keeps a change of the model from falling in between.
    async fn claim(&self, handle: &AppHandle, session: &str, shorten: bool) -> Outcome<(Arc<Chat>, String, watch::Receiver<u64>)> {
        let stops = self.chats.stops(session).ok_or_else(|| failed("This chat is not open."))?;
        let one = self.opening.lock().await;
        let chat = self.chat_alone(&one, handle, session).await?;
        Ok((chat, self.chats.claim(session, shorten)?, stops))
    }

    /// Stops every reply and forgets the chats. Waits a moment, so that half-written text is saved.
    async fn leave_all(&self) {
        self.chats.stop_all();
        let stops: Vec<_> = self.chats.working().into_iter().map(|chat| tauri::async_runtime::spawn(async move { chat.stop().await })).collect();
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            for stop in stops {
                let _ = stop.await;
            }
            while !self.chats.working().is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        for chat in self.chats.clear() {
            chat.leave(); // an answer that waits for its model may still hold it
        }
        for (session, id) in std::mem::take(&mut *self.asks.lock().unwrap()).into_keys() {
            notices::clear(&session, &id);
        }
    }

    /// Stops the engine, unloads the model, and stops LM Studio's server if this app started it.
    async fn close(&self) {
        self.terminals.close_all();
        self.leave_all().await;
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

/// Called first by every newly loaded page. It knows of no chats, so none may go on unseen.
#[tauri::command]
pub async fn hello(app: State<'_, App>, current: State<'_, CurrentTheme>) -> Outcome<Hello> {
    app.leave_all().await;
    app.terminals.close_all();
    let (theme, theme_error) = current.now.lock().unwrap().clone();
    Ok(Hello { theme, theme_error, home: app.paths.home.clone() })
}

#[derive(Serialize)]
pub struct Session {
    id: String,
    title: String,
    dir: Option<PathBuf>,
    used: u64,
}

/// The saved chats, the one used last first.
#[tauri::command]
pub async fn sessions(app: State<'_, App>) -> Outcome<Vec<Session>> {
    let all = app.api().await.map_err(failed)?.sessions().await.map_err(failed)?;
    // Without a message there is nothing to go on with. Without a note, the session is not from this app.
    let mut saved: Vec<Session> = all.into_iter().filter_map(|s| Some(Session { dir: s.folder?, used: s.used?, id: s.id, title: s.title })).collect();
    saved.sort_by_key(|s| std::cmp::Reverse(s.used));
    Ok(saved)
}

fn real_folder(dir: &Path) -> Outcome<PathBuf> {
    let real = dir.canonicalize().map_err(|e| failed(format!("{}: {e}", dir.display())))?;
    if real.is_dir() { Ok(real) } else { Err(failed(format!("{} is not a folder.", dir.display()))) }
}

#[derive(Serialize)]
pub struct Started {
    session: String,
    dir: Option<PathBuf>,
}

#[tauri::command]
pub async fn start(handle: AppHandle, app: State<'_, App>, mut start: Start) -> Outcome<Started> {
    start.dir = start.dir.map(|dir| real_folder(&dir)).transpose()?;
    let (model, dir) = (start.model.clone(), start.dir.clone());
    let (out, events) = mpsc::unbounded_channel();
    let chat = Chat::start(app.api().await.map_err(failed)?, start, app.shared.clone(), out).await.map_err(failed)?;
    Ok(Started { session: app.add(&handle, chat, model, events).session().into(), dir })
}

/// Goes on with a saved chat.
#[tauri::command]
pub async fn open(handle: AppHandle, app: State<'_, App>, session: String) -> Outcome<Opened> {
    let _one = app.opening.lock().await;
    Ok(app.open(&handle, &session).await?.1)
}

/// Makes sure the chat's model is loaded, then sends. False when it was stopped first.
#[tauri::command]
pub async fn send(handle: AppHandle, app: State<'_, App>, session: String, text: String, skill: Option<String>, anyway: bool) -> Outcome<bool> {
    let (chat, model, mut stops) = app.claim(&handle, &session, false).await?;
    if chat.has_folder() && chat.mode() != Mode::Bypass {
        notices::ask_permission();
    }
    let text = match skill.map(|name| skills::attach(&app.paths.home, &text, &name, chat.has_folder())) {
        Some(Err(why)) => {
            app.chats.release(&session);
            return Err(failed(why));
        }
        Some(Ok(with_skill)) => with_skill,
        None => text,
    };
    let sent = match app.load(&mut stops, model, anyway).await {
        Ok(true) => chat.send(&text).await.map(|()| true).map_err(refused),
        other => other,
    };
    if !matches!(sent, Ok(true)) {
        app.chats.release(&session);
    }
    sent
}

#[tauri::command]
pub async fn answer(app: State<'_, App>, session: String, id: String, answer: Answer) -> Outcome<()> {
    app.answer(&session, &id, answer).await
}

/// The person used a notification.
pub fn pressed(handle: &AppHandle, session: String, id: String, pressed: Pressed) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let app = handle.state::<App>();
        let answer = match pressed {
            Pressed::Allow => Answer::Allow,
            Pressed::Deny => Answer::Deny(None),
            Pressed::Show => {
                for window in handle.webview_windows().values() {
                    let _ = window.unminimize().and_then(|()| window.show()).and_then(|()| window.set_focus());
                }
                let _ = handle.emit("show", session);
                return;
            }
        };
        if let Err(why) = app.answer(&session, &id, answer).await {
            // Nothing is shown when the request is gone.
            app.notify(&handle, &session, id, Some(in_words(why)));
        }
    });
}

#[tauri::command]
pub async fn notifications() -> Allowed {
    notices::allowed().await
}

#[tauri::command]
pub fn notification_settings(handle: AppHandle) {
    notices::open_settings(&handle.config().identifier);
}

/// What the chat may do without asking. It ends with the app.
#[tauri::command]
pub async fn set_mode(handle: AppHandle, app: State<'_, App>, session: String, mode: Mode) -> Outcome<()> {
    app.chat(&handle, &session).await?.set_mode(mode).await.map_err(failed)
}

#[tauri::command]
pub async fn stop(app: State<'_, App>, session: String) -> Outcome<()> {
    app.chats.stop(&session);
    match app.chats.get(&session) {
        Some(chat) => chat.stop().await.map_err(failed),
        None => Ok(()),
    }
}

#[tauri::command]
pub async fn set_model(handle: AppHandle, app: State<'_, App>, session: String, model: String, level: Level) -> Outcome<()> {
    let one = app.opening.lock().await;
    let chat = app.chat_alone(&one, &handle, &session).await?;
    if app.chats.is_working(&session) {
        return Err(failed("Wait until the reply is finished, or stop it."));
    }
    chat.set_model(&model, level).await.map_err(failed)?;
    app.chats.set_model(&session, model);
    Ok(())
}

/// False when it was stopped before it began.
#[tauri::command]
pub async fn shorten(handle: AppHandle, app: State<'_, App>, session: String) -> Outcome<bool> {
    let (chat, model, mut stops) = app.claim(&handle, &session, true).await?;
    let begun = match app.load(&mut stops, model, true).await {
        Ok(true) => chat.shorten().await.map(|()| true).map_err(failed),
        other => other,
    };
    if !matches!(begun, Ok(true)) {
        app.chats.release(&session);
    }
    begun
}

#[tauri::command]
pub async fn undo_list(handle: AppHandle, app: State<'_, App>, session: String) -> Outcome<Vec<Change>> {
    app.chat(&handle, &session).await?.undo_list().await.map_err(refused)
}

#[tauri::command]
pub async fn undo(handle: AppHandle, app: State<'_, App>, session: String, expected: Vec<Change>) -> Outcome<()> {
    app.chat(&handle, &session).await?.undo(expected).await.map_err(refused)
}

/// Lets a chat go on in the folder the person chose, after its own was moved or deleted.
#[tauri::command]
pub async fn relocate(handle: AppHandle, app: State<'_, App>, session: String, dir: PathBuf) -> Outcome<PathBuf> {
    let dir = real_folder(&dir)?;
    app.chat(&handle, &session).await?.relocate(dir.clone()).await.map_err(failed)?;
    Ok(dir)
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

/// Loads a model while the person still types, so that the first reply comes sooner. A problem is reported when they send.
#[tauri::command]
pub async fn prepare(handle: AppHandle, model: String) {
    let models = handle.state::<App>().models.clone();
    let _ = models.load_if(&model, false, || handle.state::<App>().chats.nothing_works()).await;
}

#[tauri::command]
pub async fn skills(app: State<'_, App>) -> Outcome<Vec<Skill>> {
    Ok(skills::list(&app.paths.home))
}

#[tauri::command]
pub async fn rename(app: State<'_, App>, session: String, title: String) -> Outcome<()> {
    let title = title.trim();
    if title.is_empty() || !record::is_session(&session) {
        return Err(failed("A chat needs a name."));
    }
    app.api().await.map_err(failed)?.rename(&session, title).await.map_err(failed)
}

/// Deletes a chat for good, with its undo. The files in its folder stay.
#[tauri::command]
pub async fn delete(app: State<'_, App>, session: String) -> Outcome<()> {
    if !record::is_session(&session) {
        return Err(failed("This is not a session."));
    }
    let _one = app.opening.lock().await;
    if app.chats.is_working(&session) {
        return Err(failed("This chat is still working. Stop it first."));
    }
    app.api().await.map_err(failed)?.delete(&session).await.map_err(failed)?;
    if let Some(chat) = app.chats.forget(&session) {
        chat.leave();
    }
    Record::delete(&app.shared.data, &session);
    Ok(())
}

/// The file's watcher then tells the page.
#[tauri::command]
pub async fn save_theme(current: State<'_, CurrentTheme>, theme: Theme) -> Outcome<()> {
    let theme = theme::save(&current.path, theme).map_err(failed)?;
    *current.now.lock().unwrap() = (theme, None);
    Ok(())
}

#[tauri::command]
pub async fn list_files(dir: PathBuf, path: String) -> Outcome<Listing> {
    files::list(&dir, &path).map_err(failed)
}

#[tauri::command]
pub async fn preview_file(dir: PathBuf, path: String) -> Outcome<Preview> {
    files::preview(&dir, &path).map_err(failed)
}

#[tauri::command]
pub async fn picture(dir: PathBuf, path: String) -> Outcome<Response> {
    files::image(&dir, &path).map(Response::new).map_err(failed)
}

/// False when the file was only shown in Finder.
#[tauri::command]
pub async fn open_file(dir: PathBuf, path: String) -> Outcome<bool> {
    files::open(&dir, &path).map_err(failed)
}

/// Starts the person's shell. Without a folder it starts in the home folder.
#[tauri::command]
pub async fn open_terminal(app: State<'_, App>, dir: Option<PathBuf>, columns: u16, rows: u16, out: Channel<InvokeResponseBody>) -> Outcome<u32> {
    let shell = std::env::var_os("SHELL").filter(|s| Path::new(s).is_absolute()).unwrap_or_else(|| "/bin/zsh".into());
    let print = move |bytes: Option<Vec<u8>>| {
        let _ = out.send(bytes.map_or(InvokeResponseBody::Json("null".into()), InvokeResponseBody::Raw));
    };
    app.terminals.open(shell, dir.as_ref().unwrap_or(&app.paths.home), columns, rows, print).map_err(failed)
}

/// The page sends one at a time, so that nothing typed changes its order.
#[tauri::command]
pub async fn type_in_terminal(handle: AppHandle, terminal: u32, text: String) -> Outcome<()> {
    // A program that does not read could block this for long.
    let typing = tauri::async_runtime::spawn_blocking(move || handle.state::<App>().terminals.write(terminal, &text));
    typing.await.map_err(failed)?.map_err(failed)
}

#[tauri::command]
pub fn terminal_drawn(app: State<'_, App>, terminal: u32, bytes: usize) {
    app.terminals.drawn(terminal, bytes);
}

#[tauri::command]
pub fn resize_terminal(app: State<'_, App>, terminal: u32, columns: u16, rows: u16) {
    app.terminals.resize(terminal, columns, rows);
}

/// Quits, but asks first while a chat or a program in a terminal is working.
pub fn quit(handle: &AppHandle) {
    let handle = handle.clone();
    let app = handle.state::<App>();
    let question = match app.chats.working().len() {
        0 if app.terminals.busy() > 0 => "A program is still running in the terminal. Quitting ends it.".to_string(),
        0 => return handle.exit(0),
        1 => "A chat is still working. Quitting stops it.".to_string(),
        n => format!("{n} chats are still working. Quitting stops them."),
    };
    let buttons = MessageDialogButtons::OkCancelCustom("Stop and quit".into(), "Keep running".into());
    let question = handle.dialog().message(question).title("Quit?").buttons(buttons);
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
}
