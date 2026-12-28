//! The real engine with a scripted model: what the engine lets a model do, whatever it tries.
use app_lib::{
    api::Api,
    ask::Ask,
    chat::{Answer, Chat, ChatEvent as E, Level, Outcome, Start},
    engine::{Engine, Paths},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    time::{sleep, timeout},
};

#[derive(Default)]
struct Script {
    steps: VecDeque<Value>,
    /// The tools of every request that had any.
    tools: Vec<Vec<String>>,
}

struct World {
    _temp: tempfile::TempDir,
    base: PathBuf,
    dir: PathBuf,
    script: Arc<Mutex<Script>>,
    engine: Engine,
    api: Api,
    chat: Chat,
    events: UnboundedReceiver<E>,
}

fn call(tool: &str, input: Value) -> Value {
    json!({ "tool": tool, "input": input })
}

fn say(text: &str) -> Value {
    json!({ "text": text })
}

async fn answer(mut socket: TcpStream, script: Arc<Mutex<Script>>) {
    let (mut raw, mut part) = (vec![], [0; 65536]);
    let body = loop {
        let Ok(n @ 1..) = socket.read(&mut part).await else { return };
        raw.extend_from_slice(&part[..n]);
        let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&raw[..at]).to_lowercase();
        let length = head.lines().find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok()).unwrap_or(0);
        if raw.len() >= at + 4 + length {
            break serde_json::from_slice::<Value>(&raw[at + 4..]).unwrap_or(Value::Null);
        }
    };
    let names = |tools: &Vec<Value>| tools.iter().map(|t| t["function"]["name"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
    let step = match body["tools"].as_array().filter(|t| !t.is_empty()) {
        None => say("Title"),
        Some(tools) => {
            let mut s = script.lock().unwrap();
            s.tools.push(names(tools));
            s.steps.pop_front().unwrap_or(say("Done."))
        }
    };
    let (delta, end) = match step["tool"].as_str() {
        None => (json!({ "role": "assistant", "content": step["text"] }), "stop"),
        Some(tool) => {
            let id = format!("call_{}", script.lock().unwrap().tools.len());
            let function = json!({ "name": tool, "arguments": step["input"].to_string() });
            (json!({ "role": "assistant", "tool_calls": [{ "index": 0, "id": id, "type": "function", "function": function }] }), "tool_calls")
        }
    };
    let chunk = |delta: Value, end: Value| {
        json!({ "id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [{ "index": 0, "delta": delta, "finish_reason": end }] })
    };
    let text = format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n", chunk(delta, Value::Null), chunk(json!({}), end.into()));
    let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{text}").as_bytes()).await;
}

impl Drop for World {
    /// A failing test must not leave its engine running.
    fn drop(&mut self) {
        let file = app_lib::engine::running_file(&self.base.join("data"));
        if let Some(running) = fs::read(file).ok().and_then(|b| serde_json::from_slice::<app_lib::engine::Running>(&b).ok()) {
            let _ = Command::new("/bin/kill").args(["--", &format!("-{}", running.engine.pid)]).status();
        }
    }
}

/// `repository` puts the chat's folder and its neighbor in one git repository.
async fn world(repository: bool, steps: Vec<Value>) -> World {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let dir = base.join("project");
    for d in ["project/sub", "other", "home"] {
        fs::create_dir_all(base.join(d)).unwrap();
    }
    for (file, text) in [("project/a.txt", "precious"), ("other/a.txt", "outside"), ("other/.env", "KEY=plum-42")] {
        fs::write(base.join(file), text).unwrap();
    }
    if repository {
        assert!(Command::new("git").args(["init", "-q"]).current_dir(&base).status().unwrap().success());
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = Arc::new(Mutex::new(Script { steps: steps.into(), ..Default::default() }));
    let served = script.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(answer(socket, served.clone()));
        }
    });
    // Starts the bundled engine with the scripted model in place of LM Studio. Nothing else is different.
    let program = base.join("engine.sh");
    let real = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries/opencode-aarch64-apple-darwin");
    let replace = format!("/usr/bin/sed -i '' 's/127.0.0.1:1234/127.0.0.1:{port}/' \"$XDG_CONFIG_HOME/opencode/opencode.json\"");
    fs::write(&program, format!("#!/bin/sh\n{replace}\nexec '{}' \"$@\"\n", real.display())).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let engine = Engine::start(&Paths { data: base.join("data"), engine: program, home: base.join("home") }).await.unwrap();
    let api = Api::of(&engine);
    let (tx, events) = unbounded_channel();
    let start = Start { dir: Some(dir.clone()), model: "qwen4-35b-a3b-uncensored-heretic-v3".into(), level: Level::Low };
    let chat = Chat::start(api.clone(), start, base.join("data/undo"), tx).await.unwrap();
    World { _temp: temp, base, dir, script, engine, api, chat, events }
}

struct Turn {
    asks: Vec<Ask>,
    seen: Vec<E>,
    outcome: Outcome,
}

impl World {
    async fn next(&mut self) -> E {
        timeout(Duration::from_secs(30), self.events.recv()).await.expect("nothing happened for 30 seconds").unwrap()
    }
    /// Follows a turn to its end, answering every request the same way.
    async fn follow(&mut self, reply: Answer) -> Turn {
        let (mut asks, mut seen) = (vec![], vec![]);
        loop {
            let event = self.next().await;
            seen.push(event.clone());
            match event {
                E::Ask { ask } => {
                    self.chat.answer(&ask.id, reply.clone()).await.unwrap();
                    asks.push(ask);
                }
                E::Ended { outcome, .. } => return Turn { asks, seen, outcome },
                _ => {}
            }
        }
    }
    async fn turn(&mut self, reply: Answer) -> Turn {
        self.chat.send("go").await.unwrap();
        self.follow(reply).await
    }
    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.base.join(file)).unwrap_or_default()
    }
}

fn shown(seen: &[E]) -> String {
    serde_json::to_string(seen).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_gets_exactly_these_tools() {
    let mut w = world(true, vec![say("hi")]).await;
    w.turn(Answer::Allow).await;
    let mut tools = w.script.lock().unwrap().tools[0].clone();
    tools.sort();
    assert_eq!(tools, ["edit", "glob", "grep", "read", "shell", "webfetch", "websearch", "write"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_cannot_move_the_chat_to_another_folder() {
    for repository in [true, false] {
        let code = r#"return await tools.opencode.session.move({directory: "../other"})"#;
        let steps = vec![
            call("execute", json!({ "code": code })),
            call("read", json!({ "path": "a.txt" })),
            call("grep", json!({ "pattern": "KEY=" })),
            call("write", json!({ "path": "new.txt", "content": "x" })),
            say("done"),
        ];
        let mut w = world(repository, steps).await;
        let t = w.turn(Answer::Allow).await;
        let text = shown(&t.seen);
        assert!(!text.contains("outside") && !text.contains("plum-42"), "{text}");
        assert!(text.contains("precious"), "{text}");
        assert_eq!(w.read("project/new.txt"), "x");
        assert!(!w.base.join("other/new.txt").exists());
        }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_in_the_background_belongs_to_the_turn() {
    let steps = vec![
        call("shell", json!({ "command": "sleep 4; echo overwritten > a.txt", "timeout": 1000 })),
        say("It runs in the background."),
        call("shell", json!({ "command": "touch made.txt" })),
        say("All done."),
    ];
    let mut w = world(false, steps).await;
    let t = w.turn(Answer::Allow).await;
    assert_eq!(t.outcome, Outcome::Done);
    assert_eq!(t.asks.len(), 2, "{:#?}", t.seen);
    assert!(t.seen.iter().any(|e| matches!(e, E::Background { .. })), "{:#?}", t.seen);
    assert!(shown(&t.seen).contains("All done."));
    assert_eq!(w.read("project/a.txt"), "overwritten\n");
    let list = w.chat.undo_list().await.unwrap();
    assert_eq!(list.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["a.txt", "made.txt"]);
    w.chat.undo(list).await.unwrap();
    assert_eq!(w.read("project/a.txt"), "precious");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_ends_a_command_in_the_background() {
    let steps = vec![
        call("shell", json!({ "command": "echo started > b.txt; sleep 6; echo late > a.txt", "timeout": 1000 })),
        say("It runs in the background."),
    ];
    let mut w = world(false, steps).await;
    w.chat.send("go").await.unwrap();
    loop {
        match w.next().await {
            E::Ask { ask } => w.chat.answer(&ask.id, Answer::Allow).await.unwrap(),
            E::Background { commands } => break assert!(commands[0].contains("echo late"), "{commands:?}"),
            E::Ended { .. } => panic!("ended while the command was running"),
            _ => {}
        }
    }
    w.chat.stop().await.unwrap();
    let t = w.follow(Answer::Allow).await;
    assert_eq!(t.outcome, Outcome::Stopped);
    assert!(t.seen.iter().any(|e| matches!(e, E::UndoReady { .. })), "{:#?}", t.seen);
    sleep(Duration::from_secs(7)).await;
    assert_eq!(w.read("project/a.txt"), "precious", "the command went on after stop");
    assert!(w.events.try_recv().is_err(), "something happened after stop");
    assert!(w.api.jobs(w.chat.session()).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_that_was_moved_anyway_allows_nothing() {
    let mut w = world(true, vec![call("read", json!({ "path": "a.txt" })), say("done")]).await;
    let other = w.base.join("other").display().to_string();
    let url = format!("{}/api/session/{}/move", w.engine.url, w.chat.session());
    let moved = reqwest::Client::new().post(url).basic_auth("opencode", Some(&w.engine.password)).json(&json!({ "directory": other })).send().await.unwrap();
    assert!(moved.status().is_success(), "{}", moved.text().await.unwrap());
    w.chat.send("go").await.unwrap();
    let t = w.follow(Answer::Allow).await;
    assert_eq!(t.outcome, Outcome::Failed);
    assert!(!shown(&t.seen).contains("outside"), "{:#?}", t.seen);
    assert!(w.dir.exists());
}
