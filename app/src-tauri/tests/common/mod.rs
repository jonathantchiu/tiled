//! A stand-in engine: answers the routes the app uses, and lets a test decide what happens.
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{broadcast, watch},
    task::JoinHandle,
};

pub const SESSION: &str = "ses_1";

#[derive(Default)]
pub struct State {
    pub pending: Vec<Value>,
    pub messages: Vec<Value>,
    pub requests: Vec<(String, Value)>,
    pub replies: Vec<Reply>,
    pub refuse_prompts: bool,
    /// Where the engine says the chat works. Set when it is created.
    pub folder: Value,
    pub jobs: Vec<Value>,
    /// What the engine keeps about the session, besides its folder.
    pub info: Value,
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub body: Value,
    /// What a file looked like in the newest copy at the moment the reply arrived.
    pub copied: Option<String>,
}

#[derive(Clone)]
enum Out {
    Event(String),
    Drop,
}

pub struct Fake {
    pub url: String,
    pub session: String,
    pub state: Arc<Mutex<State>>,
    out: broadcast::Sender<Out>,
    pub idle: watch::Sender<bool>,
    server: JoinHandle<()>,
    connections: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl Fake {
    /// `store` is where copies are made; `watched` is the file to look up in them.
    pub async fn start(store: PathBuf, watched: &str) -> Fake {
        Fake::named(SESSION, store, watched).await
    }

    pub async fn named(session: &str, store: PathBuf, watched: &str) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let (out, _) = broadcast::channel(1000);
        let (idle, _) = watch::channel(false);
        let connections: Arc<Mutex<Vec<JoinHandle<()>>>> = Default::default();
        let (s, o, i, c, watched) = (state.clone(), out.clone(), idle.clone(), connections.clone(), watched.to_string());
        let name = session.to_string();
        let server = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let task = tokio::spawn(serve(socket, s.clone(), o.clone(), i.subscribe(), store.clone(), watched.clone(), name.clone()));
                c.lock().unwrap().push(task);
            }
        });
        Fake { url, session: session.into(), state, out, idle, server, connections }
    }

    pub fn event(&self, kind: &str, mut data: Value) {
        data["sessionID"] = self.session.clone().into();
        let _ = self.out.send(Out::Event(json!({ "type": kind, "data": data }).to_string()));
    }

    pub fn raw(&self, event: &Value) {
        let _ = self.out.send(Out::Event(event.to_string()));
    }

    pub fn text(&self, message: &str, delta: &str) {
        self.event("session.text.delta", json!({ "assistantMessageID": message, "ordinal": 0, "delta": delta }));
    }

    /// Calls a tool and asks for permission. `quiet` leaves out the live event.
    pub fn ask(&self, id: &str, action: &str, resources: &[&str], metadata: Value, quiet: bool) {
        let p = json!({ "id": id, "sessionID": self.session, "action": action, "resources": resources, "metadata": metadata });
        self.state.lock().unwrap().pending.push(p.clone());
        if !quiet {
            self.event("permission.asked", p);
        }
    }

    pub fn edit(&self, id: &str, file: &str) {
        let files = json!({ "files": [{ "file": file, "patch": "-red\n+blue", "status": "modified" }] });
        self.ask(id, "edit", &[file], files, false);
    }

    pub fn finish(&self) {
        self.idle.send_replace(true);
        self.event("session.execution.succeeded", json!({}));
    }

    pub fn job(&self, id: &str, command: &str, status: &str) {
        let job = json!({ "kind": "shell", "id": id, "sessionID": self.session, "status": status, "command": command });
        let mut s = self.state.lock().unwrap();
        s.jobs.retain(|j| j["id"] != id);
        s.jobs.push(job);
    }

    pub fn drop_events(&self) {
        let _ = self.out.send(Out::Drop);
    }

    pub fn die(&self) {
        self.server.abort();
        for c in self.connections.lock().unwrap().drain(..) {
            c.abort();
        }
    }

    pub fn replies(&self) -> Vec<Reply> {
        self.state.lock().unwrap().replies.clone()
    }

    pub fn requests(&self, path: &str) -> Vec<Value> {
        let state = self.state.lock().unwrap();
        state.requests.iter().filter(|(p, _)| p.ends_with(path)).map(|(_, b)| b.clone()).collect()
    }
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<State>>, out: broadcast::Sender<Out>, mut idle: watch::Receiver<bool>, store: PathBuf, watched: String, session: String) {
    let mut raw = vec![];
    let mut part = [0; 4096];
    let (head, mut body) = loop {
        let Ok(n @ 1..) = socket.read(&mut part).await else { return };
        raw.extend_from_slice(&part[..n]);
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break (String::from_utf8_lossy(&raw[..at]).into_owned(), raw[at + 4..].to_vec());
        }
    };
    let header = |name: &str| head.lines().find_map(|l| l.to_lowercase().strip_prefix(name).map(|v| v.trim().to_string()));
    let length: usize = header("content-length:").map_or(0, |v| v.parse().unwrap());
    while body.len() < length {
        let Ok(n @ 1..) = socket.read(&mut part).await else { return };
        body.extend_from_slice(&part[..n]);
    }
    let mut words = head.split_whitespace();
    let (method, target) = (words.next().unwrap(), words.next().unwrap());
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let asked = |name: &str| query.split('&').find_map(|q| q.strip_prefix(name)?.strip_prefix('='));
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut status = 200;
    let mut answer = json!({ "data": {} });

    if header("authorization:").is_none() {
        status = 401;
    } else if path == "/api/event" {
        let mut events = out.subscribe();
        let first = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\ndata: {\"type\":\"server.connected\",\"data\":{}}\n\n";
        if socket.write_all(first.as_bytes()).await.is_err() {
            return;
        }
        while let Ok(Out::Event(text)) = events.recv().await {
            // Split inside a character now and then, as real networks do.
            let bytes = format!("data: {text}\n\n").into_bytes();
            let (a, b) = bytes.split_at(bytes.len() / 2);
            if socket.write_all(a).await.is_err() || socket.flush().await.is_err() || socket.write_all(b).await.is_err() {
                return;
            }
        }
        return;
    } else if path.ends_with("/wait") {
        let _ = idle.wait_for(|i| *i).await;
    } else if method == "GET" && path.ends_with("/permission") {
        answer = json!({ "data": state.lock().unwrap().pending });
    } else if method == "GET" && path.ends_with("/message") {
        // Kept newest first. Like the engine, returns at most 200 and a place to go on from.
        let mut all = state.lock().unwrap().messages.clone();
        if asked("order") == Some("asc") || asked("cursor").is_some() {
            all.reverse();
        }
        let from: usize = asked("cursor").map_or(0, |c| c.parse().unwrap());
        let limit: usize = asked("limit").map_or(50, |l| l.parse().unwrap());
        status = if limit > 200 { 400 } else { 200 };
        let part: Vec<Value> = all.into_iter().skip(from).take(limit).collect();
        answer = json!({ "cursor": { "next": (from + part.len()).to_string() }, "data": part });
    } else if method == "GET" && path == "/api/experimental/job" {
        answer = json!({ "data": state.lock().unwrap().jobs });
    } else if method == "GET" && path == format!("/api/session/{session}") {
        let s = state.lock().unwrap();
        let mut info = if s.info.is_object() { s.info.clone() } else { json!({}) };
        (info["id"], info["location"]) = (session.clone().into(), json!({ "directory": s.folder }));
        answer = json!({ "data": info });
    } else if path.ends_with("/reply") {
        let id = path.split('/').rev().nth(1).unwrap();
        let newest = std::fs::read_dir(&store).into_iter().flatten().flatten().map(|e| e.path()).max();
        let copied = newest.and_then(|p| std::fs::read_to_string(p.join(&watched)).ok());
        let mut s = state.lock().unwrap();
        s.pending.retain(|p| p["id"] != id);
        s.replies.push(Reply { body: body.clone(), copied });
        if body["decision"] == "reject" && body["message"].is_null() {
            s.pending.clear();
            let _ = out.send(Out::Event(json!({ "type": "session.execution.interrupted", "data": { "sessionID": session, "reason": "user" } }).to_string()));
        }
    } else {
        let mut s = state.lock().unwrap();
        s.requests.push((path.to_string(), body.clone()));
        if let Some(id) = path.strip_prefix("/api/experimental/job/").and_then(|p| p.strip_suffix("/cancel")) {
            s.jobs.retain(|j| j["id"] != id);
        }
        if path == "/api/session" {
            s.folder = body["location"]["directory"].clone();
            s.info = body.clone();
            answer = json!({ "data": { "id": session } });
        } else if path.ends_with("/move") {
            s.folder = body["directory"].clone();
        } else if method == "PATCH" {
            for (key, value) in body.as_object().unwrap() {
                s.info[key] = value.clone();
            }
        } else if path.ends_with("/prompt") && s.refuse_prompts {
            status = 500;
        } else if path.ends_with("/prompt") {
            answer = json!({ "data": { "id": format!("u{}", s.requests.iter().filter(|(p, _)| p.ends_with("/prompt")).count()) } });
        } else if path.ends_with("/interrupt") {
            let _ = out.send(Out::Event(json!({ "type": "session.execution.interrupted", "data": { "sessionID": session, "reason": "user" } }).to_string()));
        }
    }
    let text = answer.to_string();
    let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len()).as_bytes()).await;
}
