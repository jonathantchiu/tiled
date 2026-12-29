use crate::{
    api::Api,
    ask::{self, Ask},
    chats::Folders,
    history::{self, Past},
    models::CONTEXT,
    policy::{self, Permission},
    record::{self, Record},
    safe,
    undo::{self, Change, Point},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{
        mpsc::{self, UnboundedSender},
        oneshot,
    },
    time::sleep,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Low,
    High,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Start {
    pub title: String,
    /// None means "just chat": no folder and no tools.
    pub dir: Option<PathBuf>,
    pub model: String,
    pub level: Level,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "reason")]
pub enum Answer {
    Allow,
    AllowEdits,
    Deny(Option<String>),
}

/// What a chat may do without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Only reading in its folder.
    #[default]
    Ask,
    /// Also changing files in its folder that undo covers.
    Edits,
    /// Also what loses nothing and shows no passwords, anywhere on this Mac. See safe.rs.
    Safe,
    /// Everything.
    Bypass,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Done,
    Stopped,
    Denied,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ChatEvent {
    Reading,
    Thinking { delta: String },
    Text { message: String, delta: String },
    ToolStarted { id: String, name: String, input: Value },
    ToolDone { id: String, ok: bool, output: String },
    Ask { ask: Ask },
    Answered { id: String, allowed: bool },
    /// The model has finished writing, but commands it started still run.
    Background { commands: Vec<String> },
    Mode { mode: Mode },
    UndoReady { changes: Vec<Change> },
    UndoUnavailable { reason: String },
    Context { used: u64, limit: u64 },
    Speed { tokens_per_second: f32 },
    Shortened,
    Ended { outcome: Outcome, error: Option<String> },
}

/// What all chats of the app have in common.
#[derive(Clone)]
pub struct Shared {
    /// Everything the app writes.
    pub data: PathBuf,
    pub folders: Arc<Folders>,
}

impl Shared {
    pub fn new(data: impl Into<PathBuf>) -> Shared {
        Shared { data: data.into(), folders: Default::default() }
    }
}

/// Why nothing can be sent in a saved chat until the person chooses its folder again.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Blocked {
    /// The folder is gone, or its place now leads somewhere else.
    Missing,
    /// The engine works in another folder than the app noted down.
    Moved,
}

/// A saved chat, as the page needs it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub dir: Option<PathBuf>,
    pub model: String,
    pub level: Level,
    pub title: String,
    pub past: Vec<Past>,
    pub context: Option<u64>,
    pub limit: u64,
    pub blocked: Option<Blocked>,
}

/// One conversation. All work happens in one background task, so nothing is answered twice.
pub struct Chat {
    session: String,
    commands: mpsc::UnboundedSender<Command>,
    api: Api,
    gone: Arc<AtomicBool>,
    folder: Arc<AtomicBool>,
    mode: Arc<Mutex<Mode>>,
}

type Reply<T> = oneshot::Sender<Result<T, String>>;

enum Command {
    Send(String, Reply<()>),
    Answer(String, Answer, Reply<()>),
    Stop(Reply<()>),
    SetModel(String, Level, Reply<()>),
    SetMode(Mode, Reply<()>),
    Shorten(Reply<()>),
    UndoList(Reply<Vec<Change>>),
    Undo(Vec<Change>, Reply<()>),
    Relocate(PathBuf, Reply<()>),
    Leave,
}

enum Net {
    Up,
    Event(Value),
    Down,
    Gone,
    /// The engine finished the turn with this number.
    Idle(u64),
}

impl Chat {
    pub async fn start(api: Api, s: Start, shared: Shared, out: UnboundedSender<ChatEvent>) -> Result<Chat, String> {
        let dir = match &s.dir {
            Some(dir) => dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?,
            None => nowhere(&shared.data)?,
        };
        let session = api.create(&s.title, &dir, s.dir.as_ref().map(|_| dir.as_path()), &s.model, s.level).await?;
        Chat::run(Task { api, session, dir, folder: Arc::new(s.dir.is_some().into()), shared, out, ..Task::empty() }).await
    }

    /// Goes on with a saved chat. Nothing it was once allowed to do is still allowed.
    pub async fn open(api: Api, session: &str, shared: Shared, out: UnboundedSender<ChatEvent>) -> Result<(Chat, Opened), String> {
        if !record::is_session(session) {
            return Err("This is not a session.".into());
        }
        let info = api.info(session).await?;
        let folder = info.folder.ok_or("This session was not made by this app.")?;
        let dir = match &folder {
            Some(dir) => dir.clone(),
            None => {
                api.deny_all(session).await?;
                nowhere(&shared.data)?
            }
        };
        let blocked = match () {
            _ if info.directory != dir.display().to_string() => Some(Blocked::Moved),
            _ if !in_place(&dir) => Some(Blocked::Missing),
            _ => None,
        };
        let messages = api.history(session).await?;
        let record = if blocked.is_none() {
            let (data, id) = (shared.data.clone(), session.to_string());
            blocking(move || Record::load(&data, &id)).await?.filter(|r| r.point.dir == dir)
        } else {
            None
        };
        let opened = Opened {
            dir: folder.clone(),
            model: info.model,
            level: info.level,
            title: info.title,
            past: history::past(&messages, record.as_ref()),
            context: history::context(&messages),
            limit: CONTEXT.into(),
            blocked,
        };
        let message = messages.iter().rfind(|m| m["type"] == "user").map(|m| text_of(m, "id")).unwrap_or_default();
        let task = Task { api, session: session.into(), dir, folder: Arc::new(folder.is_some().into()), shared, out, record, message, blocked, ..Task::empty() };
        Ok((Chat::run(task).await?, opened))
    }

    async fn run(task: Task) -> Result<Chat, String> {
        let (commands, inbox) = mpsc::unbounded_channel();
        let (net_in, net) = mpsc::unbounded_channel();
        let (ready, is_ready) = oneshot::channel();
        let listener = tokio::spawn(listen(task.api.clone(), net_in.clone()));
        let chat = Chat {
            folder: task.folder.clone(),
            mode: task.mode.clone(),
            session: task.session.clone(),
            commands,
            api: task.api.clone(),
            gone: task.gone.clone(),
        };
        let task = Task { net_in, ready: Some(ready), ..task };
        tokio::spawn(async move {
            task.run(inbox, net).await;
            listener.abort();
        });
        match tokio::time::timeout(Duration::from_secs(10), is_ready).await {
            Ok(Ok(())) => Ok(chat),
            _ => Err("The engine did not open a live connection.".into()),
        }
    }

    /// False when its engine has stopped. The chat can then be opened again on a new one.
    pub fn runs_on(&self, api: &Api) -> bool {
        !self.gone.load(SeqCst) && self.api.same(api)
    }

    /// Ends the chat now, whoever still holds on to it. Nothing is answered afterwards.
    pub fn leave(&self) {
        let _ = self.commands.send(Command::Leave);
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    async fn ask<T>(&self, command: impl FnOnce(Reply<T>) -> Command) -> Result<T, String> {
        let (tx, rx) = oneshot::channel();
        let closed = || "This chat has ended.".to_string();
        self.commands.send(command(tx)).map_err(|_| closed())?;
        rx.await.map_err(|_| closed())?
    }

    /// Returns once the engine has the message. The reply arrives as events.
    pub async fn send(&self, text: &str) -> Result<(), String> {
        self.ask(|r| Command::Send(text.into(), r)).await
    }
    pub async fn answer(&self, id: &str, answer: Answer) -> Result<(), String> {
        self.ask(|r| Command::Answer(id.into(), answer, r)).await
    }
    pub async fn stop(&self) -> Result<(), String> {
        self.ask(Command::Stop).await
    }
    pub async fn set_model(&self, model: &str, level: Level) -> Result<(), String> {
        self.ask(|r| Command::SetModel(model.into(), level, r)).await
    }
    /// Also possible during a reply. A request that already waits still needs its answer.
    pub async fn set_mode(&self, mode: Mode) -> Result<(), String> {
        self.ask(|r| Command::SetMode(mode, r)).await
    }
    pub fn mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }
    pub async fn shorten(&self) -> Result<(), String> {
        self.ask(Command::Shorten).await
    }
    /// What an undo would change back right now.
    pub async fn undo_list(&self) -> Result<Vec<Change>, String> {
        self.ask(Command::UndoList).await
    }
    pub async fn undo(&self, expected: Vec<Change>) -> Result<(), String> {
        self.ask(|r| Command::Undo(expected, r)).await
    }
    /// False for "just chat", where the model has no tools.
    pub fn has_folder(&self) -> bool {
        self.folder.load(SeqCst)
    }

    /// Goes on in another folder, given by its real location.
    pub async fn relocate(&self, dir: PathBuf) -> Result<(), String> {
        self.ask(|r| Command::Relocate(dir, r)).await
    }
}

/// Keeps a live connection open, and gives up when the engine stays unreachable.
async fn listen(api: Api, net: UnboundedSender<Net>) {
    let mut last_up = Instant::now();
    loop {
        let mut up = false;
        let _ = api
            .listen(|event| {
                up |= event["type"] == "server.connected";
                let _ = net.send(if event["type"] == "server.connected" { Net::Up } else { Net::Event(event) });
            })
            .await;
        if up {
            last_up = Instant::now();
            let _ = net.send(Net::Down);
        }
        if last_up.elapsed() > Duration::from_secs(3) {
            let _ = net.send(Net::Gone);
            return;
        }
        sleep(Duration::from_millis(200)).await;
    }
}

#[derive(Default)]
struct Tool {
    name: String,
    input: Value,
    started: bool,
    done: bool,
}

/// One piece of reply text and how much of it the page already has.
#[derive(Default)]
struct Part {
    shown: String,
    /// Something was missed: wait for the full text.
    broken: bool,
}

/// What belongs to one turn and is forgotten when the next one starts.
#[derive(Default)]
struct Turn {
    parts: BTreeMap<(String, u64), Part>,
    /// Messages already shown in full after a reconnection.
    complete: HashSet<String>,
    tools: HashMap<String, Tool>,
    reconnected: bool,
    asked: BTreeMap<String, Permission>,
    handled: HashSet<String>,
    /// Requests seen before their tool call, with the number of looks so far.
    waiting: HashMap<String, u32>,
    copy: Option<Point>,
    /// Requests that were shown with the warning about another chat in this folder.
    warned: HashSet<String>,
    no_undo: bool,
    stopped: bool,
    denied: bool,
    failure: Option<String>,
    last_failed: Option<(String, u32)>,
    give_up: Option<Instant>,
    /// The model has finished, but commands it started may still run.
    background: bool,
    /// The background commands the page knows about.
    still: Vec<String>,
    /// Looks in a row that found no running command.
    quiet: u32,
    /// Ended for good: the engine must not go on by itself.
    over: bool,
    first_token: Option<Instant>,
    writing: Duration,
}

struct Task {
    api: Api,
    session: String,
    dir: PathBuf,
    /// False for "just chat".
    folder: Arc<AtomicBool>,
    shared: Shared,
    out: UnboundedSender<ChatEvent>,
    net_in: UnboundedSender<Net>,
    ready: Option<oneshot::Sender<()>>,
    running: bool,
    shortening: bool,
    gone: Arc<AtomicBool>,
    blocked: Option<Blocked>,
    number: u64,
    /// The person's last message.
    message: String,
    turn: Turn,
    mode: Arc<Mutex<Mode>>,
    /// What the model must hear about its tools, with the next message.
    tools_note: &'static str,
    record: Option<Record>,
}

const MOVED: &str = "The chat was moved to another folder, so it was stopped. Start a new session.";
const BOTH: &str = "Another chat is changing files in this folder. Undo may cover both.";
/// The page offers to choose the folder again when it sees this.
pub const NO_FOLDER: &str = "The folder of this chat was moved or deleted.";

/// The empty folder where "just chat" sessions run.
fn nowhere(data: &Path) -> Result<PathBuf, String> {
    let empty = data.join("just-chat");
    std::fs::create_dir_all(&empty).and_then(|()| empty.canonicalize()).map_err(|e| e.to_string())
}

/// The folder is there, and nothing on the way to it leads elsewhere.
fn in_place(dir: &Path) -> bool {
    dir.is_dir() && dir.canonicalize().is_ok_and(|real| real == dir)
}

pub fn text_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

pub fn error_of(data: &Value) -> String {
    let message = text_of(&data["error"], "message");
    if message.is_empty() { "Something went wrong.".into() } else { message }
}

pub fn output_of(content: &Value) -> String {
    let parts: Vec<String> = content.as_array().into_iter().flatten().map(|c| text_of(c, "text")).collect();
    let text = parts.join("\n");
    match text.char_indices().nth(20_000) {
        Some((end, _)) => format!("{}\n… cut, too long to show", &text[..end]),
        None => text,
    }
}

/// How much of the model's memory a step used, and how much of that it wrote.
pub fn used(tokens: &Value) -> (u64, u64) {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let written = n(&tokens["output"]) + n(&tokens["reasoning"]);
    (n(&tokens["input"]) + n(&tokens["cache"]["read"]) + n(&tokens["cache"]["write"]) + written, written)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string())
}

impl Task {
    fn empty() -> Task {
        Task {
            api: Api::new("", ""),
            session: String::new(),
            dir: PathBuf::new(),
            folder: Default::default(),
            shared: Shared::new(""),
            out: mpsc::unbounded_channel().0,
            net_in: mpsc::unbounded_channel().0,
            ready: None,
            running: false,
            shortening: false,
            gone: Default::default(),
            blocked: None,
            number: 0,
            message: String::new(),
            turn: Turn::default(),
            mode: Default::default(),
            tools_note: "",
            record: None,
        }
    }

    fn emit(&self, event: ChatEvent) {
        let _ = self.out.send(event);
    }

    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Command>, mut net: mpsc::UnboundedReceiver<Net>) {
        if !self.has_folder() {
            self.tools_note = history::NO_TOOLS;
        }
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                command = inbox.recv() => match command {
                    None | Some(Command::Leave) => break,
                    Some(command) => self.command(command).await,
                },
                Some(message) = net.recv() => self.net(message).await,
                _ = tick.tick(), if self.running || self.shortening => self.check().await,
            }
        }
        if self.running {
            let _ = self.api.interrupt(&self.session).await;
            self.end_background().await;
        }
        self.shared.folders.done(&self.session);
    }

    async fn command(&mut self, command: Command) {
        match command {
            Command::Send(text, r) => drop(r.send(self.send(&text).await)),
            Command::Answer(id, answer, r) => drop(r.send(self.answer(&id, answer).await)),
            Command::Stop(r) => drop(r.send(self.stop().await)),
            Command::SetModel(model, level, r) => drop(r.send(self.set_model(&model, level).await)),
            Command::SetMode(mode, r) => {
                self.set_mode(mode);
                if mode == Mode::Safe {
                    self.allow_what_is_safe().await;
                }
                let _ = r.send(Ok(()));
            }
            Command::Shorten(r) => drop(r.send(self.shorten().await)),
            Command::UndoList(r) => drop(r.send(self.undo_list().await)),
            Command::Undo(expected, r) => drop(r.send(self.undo(expected).await)),
            Command::Relocate(dir, r) => drop(r.send(self.relocate(dir).await)),
            Command::Leave => {}
        }
    }

    fn has_folder(&self) -> bool {
        self.folder.load(SeqCst)
    }

    fn mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }

    fn set_mode(&mut self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
        self.emit(ChatEvent::Mode { mode });
    }

    fn free(&self) -> Result<(), String> {
        match () {
            _ if self.gone.load(SeqCst) => Err("The engine has stopped. Try again.".into()),
            _ if self.running => Err("Wait until the reply is finished, or stop it.".into()),
            _ if self.shortening => Err("The chat is still being shortened.".into()),
            _ => Ok(()),
        }
    }

    async fn send(&mut self, text: &str) -> Result<(), String> {
        self.free()?;
        if self.has_folder() && (self.blocked.is_some() || !in_place(&self.dir)) {
            return Err(NO_FOLDER.into());
        }
        let note = self.record.as_ref().and_then(|r| r.tell.as_ref().map(|changes| history::note(changes, r.undone)));
        self.turn = Turn::default();
        self.number += 1;
        self.message = self.api.prompt(&self.session, &(text.to_string() + &note.unwrap_or_default() + self.tools_note)).await?;
        self.tools_note = "";
        if let Some(record) = self.record.as_mut().filter(|r| r.tell.is_some()) {
            record.tell = None;
            self.save_record();
        }
        self.begin();
        Ok(())
    }

    fn begin(&mut self) {
        self.running = true;
        self.shared.folders.working(&self.session, &self.dir);
        self.emit(ChatEvent::Reading);
    }

    /// Without the file, undo still works until the app closes.
    fn save_record(&self) {
        if let Some(record) = &self.record {
            let _ = record.save(&self.shared.data, &self.session);
        }
    }

    async fn relocate(&mut self, dir: PathBuf) -> Result<(), String> {
        self.free()?;
        if !in_place(&dir) {
            return Err(format!("{} is not a folder.", dir.display()));
        }
        self.api.relocate(&self.session, &dir).await?;
        Record::forget(&self.shared.data, &self.session);
        (self.dir, self.blocked, self.record) = (dir, None, None);
        if !self.folder.swap(true, SeqCst) {
            self.tools_note = history::TOOLS;
        }
        self.set_mode(Mode::Ask);
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), String> {
        if !self.running && !self.shortening {
            return Ok(());
        }
        self.turn.stopped = true;
        if self.turn.background {
            // The engine is idle, so it would not confirm anything.
            self.end_early(String::new()).await;
            return Ok(());
        }
        self.interrupt().await
    }

    /// Asks the engine to stop. If it never confirms, the turn ends anyway after a while.
    async fn interrupt(&mut self) -> Result<(), String> {
        self.turn.give_up.get_or_insert_with(|| Instant::now() + Duration::from_secs(10));
        self.api.interrupt(&self.session).await
    }

    async fn fail(&mut self, why: String) {
        if self.turn.failure.is_none() {
            self.turn.failure = Some(why);
            let _ = self.interrupt().await;
        }
    }

    /// Not during a reply: its next step would load a second model next to the first.
    async fn set_model(&mut self, model: &str, level: Level) -> Result<(), String> {
        self.free()?;
        self.api.set_model(&self.session, model, level).await
    }

    async fn shorten(&mut self) -> Result<(), String> {
        self.free()?;
        self.turn = Turn::default();
        self.api.compact(&self.session).await?;
        self.shortening = true;
        Ok(())
    }

    async fn end(&mut self, outcome: Outcome, error: Option<String>) {
        if !self.running && !self.shortening {
            return;
        }
        if self.turn.reconnected {
            self.catch_up().await;
        }
        (self.running, self.shortening, self.turn.background) = (false, false, false);
        if outcome != Outcome::Done && !self.gone.load(SeqCst) {
            // Before looking at the changes, so that nothing changes afterwards.
            self.turn.over = true;
            self.end_background().await;
        }
        for id in std::mem::take(&mut self.turn.asked).into_keys() {
            self.emit(ChatEvent::Answered { id, allowed: false });
        }
        if let Some(copy) = self.turn.copy.take() {
            let point = copy.clone();
            match blocking(move || undo::changes(&point)).await.and_then(|c| c) {
                Ok(changes) if changes.is_empty() => {
                    // The undo from before is still good.
                    match &self.record {
                        Some(_) => self.save_record(),
                        None => Record::forget(&self.shared.data, &self.session),
                    }
                    undo::discard(&copy);
                }
                Ok(changes) => {
                    self.record = Some(Record::new(self.message.clone(), copy, changes.clone()));
                    self.save_record();
                    self.emit(ChatEvent::UndoReady { changes });
                }
                Err(reason) => self.emit(ChatEvent::UndoUnavailable { reason }),
            }
        }
        self.shared.folders.done(&self.session);
        self.emit(ChatEvent::Ended { outcome, error });
    }

    /// Ends the turn for whichever reason came first.
    async fn end_early(&mut self, fallback: String) {
        let turn = &mut self.turn;
        match turn.failure.take() {
            Some(why) => self.end(Outcome::Failed, Some(why)).await,
            None if turn.stopped => self.end(Outcome::Stopped, None).await,
            None if turn.denied => self.end(Outcome::Denied, None).await,
            None => self.end(Outcome::Failed, Some(fallback)).await,
        }
    }

    async fn finished(&mut self) {
        if self.turn.denied || self.turn.stopped || self.turn.failure.is_some() {
            return self.end_early(String::new()).await;
        }
        match self.api.jobs(&self.session).await {
            Ok(jobs) if jobs.is_empty() => self.end(Outcome::Done, None).await,
            _ => {
                self.turn.background = true;
                self.look_at_background().await;
            }
        }
    }

    /// The engine moves slow commands to the background and goes on by itself when they finish.
    /// Until then the turn stays open, so that it can be stopped and undone as a whole.
    async fn look_at_background(&mut self) {
        let Ok(jobs) = self.api.jobs(&self.session).await else { return };
        let still: Vec<String> = jobs.iter().filter(|j| j.status == "running").map(|j| j.command.clone().unwrap_or_default()).collect();
        if still.is_empty() {
            // The engine needs a moment to go on, and longer when it still has a result to read.
            self.turn.quiet += 1;
            if self.turn.quiet >= if jobs.is_empty() { 2 } else { 10 } {
                self.end(Outcome::Done, None).await;
            }
            return;
        }
        self.turn.quiet = 0;
        if still != self.turn.still {
            self.turn.still = still.clone();
            self.emit(ChatEvent::Background { commands: still });
        }
    }

    async fn end_background(&self) {
        for job in self.api.jobs(&self.session).await.unwrap_or_default() {
            let _ = self.api.cancel(&job.id).await;
        }
    }

    /// The engine went on by itself, for example because a background command finished.
    async fn went_on(&mut self) {
        if self.turn.over {
            let _ = self.api.interrupt(&self.session).await;
        } else if self.running {
            (self.turn.background, self.turn.quiet) = (false, 0);
            self.turn.still.clear();
        } else {
            self.turn = Turn::default();
            self.number += 1;
            self.begin();
        }
    }

    /// Requests name files relative to the folder the engine works in. It must be the chat's own.
    async fn at_home(&mut self) -> Result<bool, String> {
        let home = self.api.folder(&self.session).await? == self.dir.display().to_string();
        if !home {
            self.fail(MOVED.into()).await;
        }
        Ok(home)
    }

    /// Once a second: finds requests whose live event was missed or that no longer wait.
    async fn check(&mut self) {
        if self.turn.give_up.is_some_and(|t| t < Instant::now()) {
            return self.end_early("It did not stop in time.".into()).await;
        }
        if !self.running {
            return;
        }
        let Ok(pending) = self.api.pending(&self.session).await else { return };
        let gone: Vec<String> = self.turn.asked.keys().filter(|id| !pending.iter().any(|p| p.id == **id)).cloned().collect();
        for id in gone {
            self.turn.asked.remove(&id);
            self.emit(ChatEvent::Answered { id, allowed: false });
        }
        for p in pending {
            self.permission(p).await;
        }
        if self.turn.background {
            self.look_at_background().await;
        }
    }

    async fn net(&mut self, message: Net) {
        match message {
            Net::Up => {
                if let Some(ready) = self.ready.take() {
                    let _ = ready.send(());
                } else if self.running {
                    self.turn.reconnected = true;
                    self.catch_up().await;
                    let (api, session, net, number) = (self.api.clone(), self.session.clone(), self.net_in.clone(), self.number);
                    tokio::spawn(async move {
                        if api.wait(&session).await.is_ok() {
                            // Let live events that are already on their way arrive first.
                            sleep(Duration::from_millis(500)).await;
                            let _ = net.send(Net::Idle(number));
                        }
                    });
                }
            }
            Net::Down => self.turn.parts.values_mut().for_each(|p| p.broken = true),
            Net::Gone => {
                self.gone.store(true, SeqCst);
                self.turn.reconnected = false;
                self.end(Outcome::Failed, Some("The engine stopped. Send a message to go on.".into())).await;
            }
            Net::Idle(number) if number == self.number && self.running => {
                self.turn.reconnected = true;
                self.finished().await;
            }
            Net::Idle(_) => {}
            Net::Event(event) if event["data"]["sessionID"] == self.session.as_str() => {
                self.event(event["type"].as_str().unwrap_or_default(), &event["data"]).await
            }
            Net::Event(_) => {}
        }
    }

    async fn event(&mut self, kind: &str, data: &Value) {
        match kind {
            "session.compaction.ended" => {
                self.shortening = false;
                return self.emit(ChatEvent::Shortened);
            }
            "session.compaction.failed" if self.shortening => {
                return self.end(Outcome::Failed, Some(format!("Could not shorten the chat: {}", error_of(data)))).await;
            }
            "session.execution.started" if !self.shortening => return self.went_on().await,
            _ if !self.running => return,
            _ => {}
        }
        let message = text_of(data, "assistantMessageID");
        let part = (message.clone(), data["ordinal"].as_u64().unwrap_or(0));
        let id = text_of(data, "id");
        match kind {
            "session.step.started" => {
                (self.turn.first_token, self.turn.writing) = (None, Duration::ZERO);
                self.emit(ChatEvent::Reading);
            }
            "session.step.first-token" => self.turn.first_token = Some(Instant::now()),
            "session.step.streamed" => self.turn.writing = self.turn.first_token.map_or(Duration::ZERO, |t| t.elapsed()),
            "session.step.ended" => self.measure(&data["tokens"]),
            "session.reasoning.delta" => self.emit(ChatEvent::Thinking { delta: text_of(data, "delta") }),
            "session.text.started" => drop(self.turn.parts.entry(part).or_default()),
            "session.text.delta" if !self.turn.complete.contains(&message) => {
                let broken = self.turn.reconnected; // an unknown part may have started while disconnected
                let known = self.turn.parts.entry(part).or_insert(Part { broken, ..Default::default() });
                if !known.broken {
                    let delta = text_of(data, "delta");
                    known.shown += &delta;
                    self.emit(ChatEvent::Text { message, delta });
                }
            }
            "session.text.ended" if !self.turn.complete.contains(&message) => self.complete_text(part, &text_of(data, "text")),
            "session.tool.input.started" => self.turn.tools.entry(id).or_default().name = text_of(data, "name"),
            "session.tool.called" => self.tool_started(id, None, &data["input"]),
            "session.tool.success" => self.tool_done(id, true, output_of(&data["content"])),
            "session.tool.failed" => {
                self.tool_done(id.clone(), false, error_of(data));
                self.count_failure(&id, error_of(data)).await;
            }
            "session.retry.scheduled" if data["attempt"].as_u64() >= Some(3) => self.fail(error_of(data)).await,
            "permission.asked" => {
                if let Ok(p) = serde_json::from_value(data.clone()) {
                    self.permission(p).await;
                }
            }
            "session.execution.succeeded" => self.finished().await,
            "session.execution.failed" => self.end_early(error_of(data)).await,
            "session.execution.interrupted" => self.end_early("The reply was interrupted.".into()).await,
            _ => {}
        }
    }

    fn measure(&mut self, tokens: &Value) {
        let (used, written) = used(tokens);
        self.emit(ChatEvent::Context { used, limit: CONTEXT.into() });
        if self.turn.writing > Duration::from_millis(200) && written > 0 {
            self.emit(ChatEvent::Speed { tokens_per_second: written as f32 / self.turn.writing.as_secs_f32() });
        }
    }

    /// Shows whatever part of a finished text the page does not have yet.
    fn complete_text(&mut self, part: (String, u64), full: &str) {
        let known = self.turn.parts.entry(part.clone()).or_default();
        if let Some(rest) = full.strip_prefix(known.shown.as_str()).filter(|r| !r.is_empty()) {
            let delta = rest.to_string();
            known.shown = full.into();
            self.emit(ChatEvent::Text { message: part.0, delta });
        }
    }

    fn tool_started(&mut self, id: String, name: Option<String>, input: &Value) {
        let tool = self.turn.tools.entry(id.clone()).or_default();
        if let Some(name) = name {
            tool.name = name;
        }
        tool.input = input.clone();
        if !std::mem::replace(&mut tool.started, true) {
            let (name, input) = (tool.name.clone(), tool.input.clone());
            self.emit(ChatEvent::ToolStarted { id, name, input });
        }
    }

    fn tool_done(&mut self, id: String, ok: bool, output: String) {
        if !std::mem::replace(&mut self.turn.tools.entry(id.clone()).or_default().done, true) {
            self.emit(ChatEvent::ToolDone { id, ok, output });
        }
        if ok {
            self.turn.last_failed = None;
        }
    }

    async fn count_failure(&mut self, id: &str, error: String) {
        // A step that never ran was cut off with the reply. The engine tries that again by itself.
        let Some(step) = self.turn.tools.get(id).filter(|t| t.started).map(|t| format!("{} {}", t.name, t.input)) else { return };
        let count = match self.turn.last_failed.take() {
            Some((last, count)) if last == step => count + 1,
            _ => 1,
        };
        self.turn.last_failed = Some((step, count));
        if count >= 3 {
            self.fail(format!("The same step failed three times, so it was stopped: {error}")).await;
        }
    }

    /// Reads the turn's messages to fill in what a lost connection missed.
    async fn catch_up(&mut self) {
        let Ok(messages) = self.api.messages(&self.session).await else { return };
        let this_turn: Vec<Value> = messages.into_iter().take_while(|m| m["type"] != "user").collect();
        for m in this_turn.iter().rev().filter(|m| m["type"] == "assistant") {
            let id = text_of(m, "id");
            let complete = !m["time"]["completed"].is_null();
            let content = m["content"].as_array().cloned().unwrap_or_default();
            let known: Vec<u64> = self.turn.parts.keys().filter(|(message, _)| *message == id).map(|(_, n)| *n).collect();
            for (rank, c) in content.iter().filter(|c| c["type"] == "text").enumerate() {
                // A text the page has never seen may still be arriving: leave it until the message is complete.
                if let Some(n) = known.get(rank).copied().or(complete.then_some(rank as u64))
                    && !self.turn.complete.contains(&id) {
                        self.complete_text((id.clone(), n), &text_of(c, "text"));
                    }
            }
            if complete {
                self.turn.complete.insert(id);
            }
            for c in content.iter().filter(|c| c["type"] == "tool") {
                let (id, state) = (text_of(c, "id"), &c["state"]);
                if state["input"].is_object() {
                    self.tool_started(id.clone(), Some(text_of(c, "name")), &state["input"]);
                }
                match state["status"].as_str() {
                    Some("completed") => self.tool_done(id, true, output_of(&state["content"])),
                    Some("error") => self.tool_done(id, false, error_of(state)),
                    _ => {}
                }
            }
        }
    }

    async fn permission(&mut self, p: Permission) {
        if !self.turn.handled.insert(p.id.clone()) {
            return;
        }
        match self.at_home().await {
            Ok(true) => {}
            Ok(false) => return,
            Err(_) => {
                self.turn.handled.remove(&p.id); // tried again at the next check
                return;
            }
        }
        let bypass = self.mode() == Mode::Bypass;
        if bypass || policy::auto_allow(&self.dir, &p) {
            if bypass && policy::changes_files(&p) {
                // Without a copy it goes on: the page then says that undo is not available.
                let _ = self.ready_to_undo().await;
                self.shared.folders.changes(&self.session);
            }
            if self.api.allow(&self.session, &p.id).await.is_err() {
                self.turn.handled.remove(&p.id); // tried again at the next check
            }
            return;
        }
        // The exact command is in the tool call, which may have been missed or may still be on its way.
        let source = p.source.as_ref().map(|s| s.id.clone()).unwrap_or_default();
        let known = |turn: &Turn| source.is_empty() || turn.tools.get(&source).is_some_and(|t| t.started);
        if !known(&self.turn) {
            self.catch_up().await;
            let tries = self.turn.waiting.entry(p.id.clone()).or_default();
            *tries += 1;
            if *tries < 3 && !known(&self.turn) {
                self.turn.handled.remove(&p.id); // looked at again within a second
                return;
            }
        }
        if self.mode() == Mode::Safe && self.is_safe(&p).await {
            if self.api.allow(&self.session, &p.id).await.is_err() {
                self.turn.handled.remove(&p.id);
            }
            return;
        }
        let mut ask = ask::describe(&self.dir, &p, self.turn.tools.get(&source).map(|t| &t.input));
        let shared = policy::changes_files(&p) && self.shared.folders.others_change(&self.session, &self.dir);
        if shared {
            self.turn.warned.insert(p.id.clone());
            ask.warning = Some(ask.warning.map_or(BOTH.into(), |w| format!("{w} {BOTH}")));
        }
        if self.mode() == Mode::Edits && !shared && ask.can_allow_edits && self.ready_to_undo().await.is_ok() {
            self.shared.folders.changes(&self.session);
            if self.api.allow(&self.session, &p.id).await.is_err() {
                self.turn.handled.remove(&p.id);
            }
            return;
        }
        if policy::changes_files(&p) && self.turn.copy.is_none() && !self.turn.no_undo {
            let (dir, store) = (self.dir.clone(), self.store());
            let possible = blocking(move || undo::available(&dir, &store).map_err(|e| e.to_string())).await.and_then(|r| r);
            if let Err(reason) = possible {
                self.turn.no_undo = true;
                self.emit(ChatEvent::UndoUnavailable { reason });
            }
        }
        ask.no_undo = self.turn.no_undo && policy::changes_files(&p);
        self.turn.asked.insert(p.id.clone(), p);
        self.emit(ChatEvent::Ask { ask });
    }

    /// Whether "allow safe actions" covers it. Makes the copy for undo first when it changes something.
    async fn is_safe(&mut self, p: &Permission) -> bool {
        let level = |chat: &Self| {
            let input = p.source.as_ref().and_then(|s| chat.turn.tools.get(&s.id)).map(|t| &t.input);
            safe::judge(&chat.dir, p, input)
        };
        let before = match level(self) {
            None => return false,
            Some(safe::Level::Read) => return true,
            before => before,
        };
        // Undo in one chat would also take back what the other one did.
        if self.shared.folders.others_change(&self.session, &self.dir) {
            return false;
        }
        let undo = self.ready_to_undo().await;
        // The copy can take a while, so look again.
        if level(self) != before || (before == Some(safe::Level::Edit) && undo.is_err()) {
            return false;
        }
        self.shared.folders.changes(&self.session);
        true
    }

    /// For requests that already waited when the mode was chosen.
    async fn allow_what_is_safe(&mut self) {
        for p in self.turn.asked.values().cloned().collect::<Vec<_>>() {
            if self.at_home().await == Ok(true) && self.is_safe(&p).await && self.api.allow(&self.session, &p.id).await.is_ok() {
                self.turn.asked.remove(&p.id);
                self.emit(ChatEvent::Answered { id: p.id, allowed: true });
            }
        }
    }

    /// Where copies for undo are kept.
    fn store(&self) -> PathBuf {
        self.shared.data.join("undo")
    }

    /// Makes sure this turn's copy exists before anything changes.
    async fn ready_to_undo(&mut self) -> Result<(), String> {
        if self.turn.copy.is_some() {
            return Ok(());
        }
        if self.turn.no_undo {
            return Err("undo is not available".into());
        }
        let (dir, store) = (self.dir.clone(), self.store());
        let made = blocking(move || {
            let made = undo::take(&dir, &store).map_err(|e| e.to_string());
            undo::prune(&store, 10);
            made
        });
        match made.await.and_then(|r| r) {
            Ok(point) => {
                // If the app ends before the reply does, this is what is left to undo it.
                let _ = Record::unfinished(self.message.clone(), point.clone()).save(&self.shared.data, &self.session);
                self.turn.copy = Some(point);
                Ok(())
            }
            Err(reason) => {
                self.turn.no_undo = true;
                self.emit(ChatEvent::UndoUnavailable { reason: reason.clone() });
                Err(reason)
            }
        }
    }

    async fn answer(&mut self, id: &str, answer: Answer) -> Result<(), String> {
        let Some(p) = self.turn.asked.get(id).cloned() else {
            return Err("This request is no longer waiting.".into());
        };
        let allowed = !matches!(answer, Answer::Deny(_));
        if let Answer::Deny(reason) = &answer {
            let reason = reason.as_deref().map(str::trim).filter(|r| !r.is_empty());
            self.api.deny(&self.session, id, reason).await?;
            self.turn.denied |= reason.is_none();
        } else {
            if !self.at_home().await? {
                return Err(MOVED.into());
            }
            // The other chat may have started after this request was shown.
            if policy::changes_files(&p) && self.shared.folders.others_change(&self.session, &self.dir) && self.turn.warned.insert(id.into()) {
                return Err(format!("{BOTH} Allow again to go ahead."));
            }
            // Only the first failure stops here: the person must know before allowing it without undo.
            if policy::changes_files(&p) && !self.turn.no_undo
                && let Err(reason) = self.ready_to_undo().await {
                    return Err(format!("This cannot be undone: {reason}. Allow again to go ahead without undo."));
                }
            if policy::changes_files(&p) {
                self.shared.folders.changes(&self.session);
            }
            self.api.allow(&self.session, id).await?;
        }
        self.turn.asked.remove(id);
        self.emit(ChatEvent::Answered { id: id.into(), allowed });
        if answer == Answer::AllowEdits && ask::describe(&self.dir, &p, None).can_allow_edits {
            if self.mode() == Mode::Ask {
                self.set_mode(Mode::Edits);
            }
            let shared = self.shared.folders.others_change(&self.session, &self.dir);
            for other in self.turn.asked.values().filter(|_| !shared).cloned().collect::<Vec<_>>() {
                if ask::describe(&self.dir, &other, None).can_allow_edits && self.api.allow(&self.session, &other.id).await.is_ok() {
                    self.turn.asked.remove(&other.id);
                    self.emit(ChatEvent::Answered { id: other.id, allowed: true });
                }
            }
        }
        Ok(())
    }

    async fn undo_list(&mut self) -> Result<Vec<Change>, String> {
        let record = self.record.clone().ok_or("There is nothing to undo.")?;
        if !in_place(&self.dir) {
            return Err(NO_FOLDER.into());
        }
        blocking(move || record.list()).await?
    }

    async fn undo(&mut self, expected: Vec<Change>) -> Result<(), String> {
        if self.running {
            return Err("Wait until the reply is finished, or stop it.".into());
        }
        let record = self.record.clone().ok_or("There is nothing to undo.")?;
        if !in_place(&self.dir) {
            return Err(NO_FOLDER.into());
        }
        // Meanwhile a chat that wants to change files here gets a warning.
        if !self.shared.folders.start_undo(&self.session, &self.dir) {
            return Err("Another chat is working in this folder. Wait until it is finished, or stop it.".into());
        }
        let store = self.store();
        let restored = blocking(move || record.restore(&expected, &store)).await.and_then(|r| r);
        self.shared.folders.done(&self.session);
        self.record = Some(restored?);
        self.save_record();
        Ok(())
    }
}
