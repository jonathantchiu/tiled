use crate::{chat::Level, engine::Engine, policy::Permission};
use futures_util::StreamExt;
use reqwest::{Client, Method, Response};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Talks to a running engine.
#[derive(Clone)]
pub struct Api {
    url: String,
    password: String,
    http: Client,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Job {
    pub id: String,
    #[serde(default)]
    pub command: Option<String>,
    pub status: String,
}

/// What the engine keeps about a session.
#[derive(Clone, Debug)]
pub struct Info {
    pub id: String,
    pub title: String,
    pub model: String,
    pub level: Level,
    /// Where the engine works.
    pub directory: String,
    /// The app's own note of the folder. The inner None is "just chat", the outer one a session this app did not note down.
    pub folder: Option<Option<PathBuf>>,
    /// When the last message was sent, in milliseconds since 1970. None before the first one.
    pub used: Option<u64>,
}

impl Info {
    fn of(v: &Value) -> Info {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        Info {
            id: text(&v["id"]),
            title: text(&v["title"]),
            model: text(&v["model"]["id"]),
            level: if v["model"]["variant"] == "low" { Level::Low } else { Level::High },
            directory: text(&v["location"]["directory"]),
            folder: v["metadata"][NOTE].get("folder").map(|f| f.as_str().map(PathBuf::from)),
            used: v["time"]["busy"].as_f64().map(|t| t as u64),
        }
    }
}

/// The key for the app's own data in a session.
const NOTE: &str = "app";

fn note(folder: Option<&Path>) -> Value {
    json!({ NOTE: { "folder": folder.map(|f| f.display().to_string()) } })
}

/// The most the engine returns at once.
const PAGE: usize = 200;

const QUICK: Duration = Duration::from_secs(30);

fn nothing_allowed() -> Value {
    json!([{ "action": "*", "resource": "*", "effect": "deny" }])
}

impl Api {
    pub fn new(url: &str, password: &str) -> Api {
        let http = Client::builder().no_proxy().connect_timeout(Duration::from_secs(5)).build().unwrap_or_default();
        Api { url: url.into(), password: password.into(), http }
    }

    /// True when both talk to the same running engine.
    pub fn same(&self, other: &Api) -> bool {
        (&self.url, &self.password) == (&other.url, &other.password)
    }

    pub fn of(engine: &Engine) -> Api {
        Api::new(&engine.url, &engine.password)
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>, limit: Option<Duration>) -> Result<Response, String> {
        let mut request = self.http.request(method, format!("{}{path}", self.url)).basic_auth("opencode", Some(&self.password));
        if let Some(limit) = limit {
            request = request.timeout(limit);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|e| format!("The engine did not answer: {e}"))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let message = serde_json::from_str::<Value>(&text).ok().and_then(|v| Some(v.get("message")?.as_str()?.to_string()));
        Err(format!("The engine refused ({status}): {}", message.unwrap_or(text)))
    }

    async fn post(&self, path: &str, body: Option<Value>) -> Result<(), String> {
        self.call(Method::POST, path, body, Some(QUICK)).await.map(drop)
    }

    async fn read<T: DeserializeOwned>(response: Response) -> Result<T, String> {
        let mut value: Value = response.json().await.map_err(|e| e.to_string())?;
        let data = value.get_mut("data").map(Value::take).unwrap_or(value);
        serde_json::from_value(data).map_err(|e| format!("The engine's answer was not understood: {e}"))
    }

    fn model(model: &str, level: Level) -> Value {
        json!({ "providerID": "lmstudio", "id": model, "variant": level })
    }

    /// `folder` is None for "just chat", which takes every tool away. The engine then works in `dir`, an empty folder.
    pub async fn create(&self, title: &str, dir: &Path, folder: Option<&Path>, model: &str, level: Level) -> Result<String, String> {
        // Without a title the engine asks the model for one, which delays the first reply.
        let title = if title.trim().is_empty() { "new session" } else { title };
        let mut body = json!({ "title": title, "location": { "directory": dir }, "model": Api::model(model, level), "metadata": note(folder) });
        if folder.is_none() {
            body["permissions"] = nothing_allowed();
        }
        let made: Value = Api::read(self.call(Method::POST, "/api/session", Some(body), Some(QUICK)).await?).await?;
        made["id"].as_str().map(str::to_string).ok_or_else(|| "The engine did not create a session".into())
    }

    async fn patch(&self, session: &str, body: Value) -> Result<(), String> {
        self.call(Method::PATCH, &format!("/api/session/{session}"), Some(body), Some(QUICK)).await.map(drop)
    }

    pub async fn rename(&self, session: &str, title: &str) -> Result<(), String> {
        self.patch(session, json!({ "title": title })).await
    }

    /// Deletes a session and its messages for good.
    pub async fn delete(&self, session: &str) -> Result<(), String> {
        self.call(Method::DELETE, &format!("/api/session/{session}"), None, Some(QUICK)).await.map(drop)
    }

    /// Takes every tool away from a session.
    pub async fn deny_all(&self, session: &str) -> Result<(), String> {
        self.patch(session, json!({ "permissions": nothing_allowed() })).await
    }

    /// Lets the session go on in another folder. A "just chat" session gets its tools back.
    pub async fn relocate(&self, session: &str, dir: &Path) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/move"), Some(json!({ "directory": dir }))).await?;
        self.patch(session, json!({ "metadata": note(Some(dir)), "permissions": [] })).await
    }

    /// Everything on a list that comes in parts.
    async fn pages(&self, path: &str) -> Result<Vec<Value>, String> {
        let mut all: Vec<Value> = vec![];
        let mut from = "order=asc".to_string();
        loop {
            let page: Value = self.call(Method::GET, &format!("{path}?limit={PAGE}&{from}"), None, Some(QUICK)).await?.json().await.map_err(|e| e.to_string())?;
            let items = page["data"].as_array().ok_or("The engine's list was not understood.")?;
            all.extend(items.iter().cloned());
            match page["cursor"]["next"].as_str() {
                Some(next) if items.len() == PAGE => from = format!("cursor={next}"),
                _ => return Ok(all),
            }
        }
    }

    /// Every session that was not started by another one.
    pub async fn sessions(&self) -> Result<Vec<Info>, String> {
        Ok(self.pages("/api/session").await?.iter().filter(|s| s["parentID"].is_null()).map(Info::of).collect())
    }

    /// Every message of a session, oldest first.
    pub async fn history(&self, session: &str) -> Result<Vec<Value>, String> {
        self.pages(&format!("/api/session/{session}/message")).await
    }

    pub async fn info(&self, session: &str) -> Result<Info, String> {
        let info: Value = Api::read(self.call(Method::GET, &format!("/api/session/{session}"), None, Some(QUICK)).await?).await?;
        Ok(Info::of(&info))
    }

    pub async fn set_model(&self, session: &str, model: &str, level: Level) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/model"), Some(json!({ "model": Api::model(model, level) }))).await
    }

    /// Returns the name of the new message.
    pub async fn prompt(&self, session: &str, text: &str) -> Result<String, String> {
        let path = format!("/api/session/{session}/prompt");
        let sent: Value = Api::read(self.call(Method::POST, &path, Some(json!({ "text": text })), Some(QUICK)).await?).await?;
        Ok(sent["id"].as_str().unwrap_or_default().to_string())
    }

    pub async fn compact(&self, session: &str) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/compact"), Some(json!({}))).await
    }

    pub async fn interrupt(&self, session: &str) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/interrupt"), None).await
    }

    pub async fn pending(&self, session: &str) -> Result<Vec<Permission>, String> {
        Api::read(self.call(Method::GET, &format!("/api/session/{session}/permission"), None, Some(QUICK)).await?).await
    }

    /// The folder the engine is really working in.
    pub async fn folder(&self, session: &str) -> Result<String, String> {
        let directory = self.info(session).await?.directory;
        if directory.is_empty() { Err("The engine did not name the chat's folder.".into()) } else { Ok(directory) }
    }

    /// Commands that go on in the background: those still running, and those whose result the model has not read yet.
    pub async fn jobs(&self, session: &str) -> Result<Vec<Job>, String> {
        Api::read(self.call(Method::GET, &format!("/api/experimental/job?sessionID={session}"), None, Some(QUICK)).await?).await
    }

    /// Ends a background command without telling the model.
    pub async fn cancel(&self, job: &str) -> Result<(), String> {
        self.post(&format!("/api/experimental/job/{job}/cancel?quiet=true"), None).await
    }

    pub async fn allow(&self, session: &str, request: &str) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/permission/{request}/reply"), Some(json!({ "decision": "once" }))).await
    }

    pub async fn deny(&self, session: &str, request: &str, reason: Option<&str>) -> Result<(), String> {
        let mut body = json!({ "decision": "reject" });
        if let Some(reason) = reason {
            body["message"] = reason.into();
        }
        self.post(&format!("/api/session/{session}/permission/{request}/reply"), Some(body)).await
    }

    /// Newest first.
    pub async fn messages(&self, session: &str) -> Result<Vec<Value>, String> {
        Api::read(self.call(Method::GET, &format!("/api/session/{session}/message?limit=200&order=desc"), None, Some(QUICK)).await?).await
    }

    /// Returns when the session has nothing left to do.
    pub async fn wait(&self, session: &str) -> Result<(), String> {
        self.call(Method::POST, &format!("/api/experimental/session/{session}/wait"), None, None).await.map(drop)
    }

    /// Passes on live events until the connection closes. Missed events are never sent again.
    pub async fn listen(&self, mut on_event: impl FnMut(Value)) -> Result<(), String> {
        let mut stream = self.call(Method::GET, "/api/event", None, None).await?.bytes_stream();
        let mut line = vec![];
        let mut data = String::new();
        while let Some(part) = stream.next().await {
            for byte in part.map_err(|e| e.to_string())? {
                if byte != b'\n' {
                    line.push(byte);
                    continue;
                }
                let text = String::from_utf8_lossy(&line).trim_end_matches('\r').to_string();
                line.clear();
                if let Some(rest) = text.strip_prefix("data:") {
                    data.push_str(rest.trim_start());
                } else if text.is_empty() && !data.is_empty() {
                    if let Ok(event) = serde_json::from_str(&data) {
                        on_event(event);
                    }
                    data.clear();
                }
            }
        }
        Ok(())
    }
}
