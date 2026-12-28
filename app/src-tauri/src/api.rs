use crate::{chat::Level, engine::Engine, policy::Permission};
use futures_util::StreamExt;
use reqwest::{Client, Method, Response};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::time::Duration;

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

const QUICK: Duration = Duration::from_secs(30);

impl Api {
    pub fn new(url: &str, password: &str) -> Api {
        let http = Client::builder().no_proxy().connect_timeout(Duration::from_secs(5)).build().unwrap_or_default();
        Api { url: url.into(), password: password.into(), http }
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

    pub async fn create(&self, dir: &str, model: &str, level: Level) -> Result<String, String> {
        let body = json!({ "location": { "directory": dir }, "model": Api::model(model, level) });
        let made: Value = Api::read(self.call(Method::POST, "/api/session", Some(body), Some(QUICK)).await?).await?;
        made["id"].as_str().map(str::to_string).ok_or_else(|| "The engine did not create a session".into())
    }

    /// Takes every tool away from a session.
    pub async fn deny_all(&self, session: &str) -> Result<(), String> {
        let body = json!({ "permissions": [{ "action": "*", "resource": "*", "effect": "deny" }] });
        self.call(Method::PATCH, &format!("/api/session/{session}"), Some(body), Some(QUICK)).await.map(drop)
    }

    pub async fn set_model(&self, session: &str, model: &str, level: Level) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/model"), Some(json!({ "model": Api::model(model, level) }))).await
    }

    pub async fn prompt(&self, session: &str, text: &str) -> Result<(), String> {
        self.post(&format!("/api/session/{session}/prompt"), Some(json!({ "text": text }))).await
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
        let info: Value = Api::read(self.call(Method::GET, &format!("/api/session/{session}"), None, Some(QUICK)).await?).await?;
        info["location"]["directory"].as_str().map(str::to_string).ok_or_else(|| "The engine did not name the chat's folder.".into())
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
