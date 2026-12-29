use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};
use tokio::process::Command;

pub const CONTEXT: u32 = 65536;
pub const MUSE: &str = "muse-glimmer-1.5-30b-uncensored";
pub const QWEN: &str = "qwen4-35b-a3b-uncensored-heretic-v3";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub free_percent: u8,
    pub swap_used_mb: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "info")]
pub enum ModelError {
    NoLmStudio,
    NotDownloaded(String),
    LowMemory(Memory),
    /// This other chat is working with another model, and only one fits in memory.
    OtherModel { session: String, model: String },
    /// The chat's folder is gone.
    NoFolder,
    Failed(String),
}

pub struct Models {
    lms: PathBuf,
    started_server: AtomicBool,
    loaded: AtomicBool,
    /// Loading and unloading happen one at a time.
    turn: tokio::sync::Mutex<()>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    model_key: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    identifier: Option<String>,
    context_length: Option<u32>,
}

impl Models {
    pub fn new(home: &Path) -> Models {
        Models {
            lms: home.join(".lmstudio/bin/lms"),
            started_server: false.into(),
            loaded: false.into(),
            turn: Default::default(),
        }
    }

    async fn lms(&self, args: &[&str]) -> Result<String, ModelError> {
        if !self.lms.exists() {
            return Err(ModelError::NoLmStudio);
        }
        let run = Command::new(&self.lms).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
        let out = match tokio::time::timeout(Duration::from_secs(300), run).await {
            Ok(out) => out.map_err(|e| ModelError::Failed(e.to_string()))?,
            Err(_) => return Err(ModelError::Failed("LM Studio did not answer".into())),
        };
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let text = String::from_utf8_lossy(if out.stderr.is_empty() { &out.stdout } else { &out.stderr }).trim().to_string();
        Err(ModelError::Failed(text))
    }

    async fn entries(&self, what: &str) -> Result<Vec<Entry>, ModelError> {
        let text = self.lms(&[what, "--json"]).await?;
        serde_json::from_str(&text).map_err(|e| ModelError::Failed(format!("LM Studio's list was not readable: {e}")))
    }

    /// Names of the downloaded chat models.
    pub async fn list(&self) -> Result<Vec<String>, ModelError> {
        Ok(self.entries("ls").await?.into_iter().filter(|m| m.kind.as_deref() == Some("llm")).map(|m| m.model_key).collect())
    }

    /// Makes this the one loaded model. `anyway` skips the memory check.
    pub async fn load(&self, id: &str, anyway: bool) -> Result<(), ModelError> {
        self.load_if(id, anyway, || true).await
    }

    /// The same, unless it is no longer `wanted` once it is this load's turn.
    pub async fn load_if(&self, id: &str, anyway: bool, wanted: impl Fn() -> bool) -> Result<(), ModelError> {
        let _turn = self.turn.lock().await;
        if !wanted() {
            return Ok(());
        }
        let loaded = self.entries("ps").await?;
        if !loaded.iter().any(|m| m.model_key == id && m.context_length == Some(CONTEXT)) {
            if !self.list().await?.iter().any(|m| m == id) {
                return Err(ModelError::NotDownloaded(id.into()));
            }
            // Two of these do not fit in memory. Anything else the person loaded is left alone.
            for m in loaded.iter().filter(|m| [MUSE, QWEN].contains(&m.model_key.as_str())) {
                self.lms(&["unload", m.identifier.as_deref().unwrap_or(&m.model_key)]).await?;
            }
            let now = memory().await;
            if !anyway && now.free_percent < 35 {
                return Err(ModelError::LowMemory(now));
            }
            self.serve().await?;
            self.lms(&["load", id, "-c", &CONTEXT.to_string(), "--parallel", "3", "--ttl", "600", "-y"]).await?;
            self.loaded.store(true, Relaxed);
        }
        self.serve().await
    }

    async fn serve(&self) -> Result<(), ModelError> {
        let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build();
        let up = match http {
            Ok(http) => http.get("http://127.0.0.1:1234/v1/models").send().await.is_ok_and(|r| r.status().is_success()),
            Err(_) => false,
        };
        if !up {
            self.lms(&["server", "start", "--port", "1234"]).await?;
            self.started_server.store(true, Relaxed);
        }
        Ok(())
    }

    /// Unloads what this app loaded, and stops the LM Studio server if this app started it.
    pub async fn release(&self) {
        let _turn = self.turn.lock().await;
        if self.loaded.swap(false, Relaxed) {
            for m in self.entries("ps").await.unwrap_or_default() {
                if [MUSE, QWEN].contains(&m.model_key.as_str()) {
                    let _ = self.lms(&["unload", m.identifier.as_deref().unwrap_or(&m.model_key)]).await;
                }
            }
        }
        if self.started_server.swap(false, Relaxed) {
            let _ = self.lms(&["server", "stop"]).await;
        }
    }
}

pub async fn memory() -> Memory {
    async fn number(program: &str, args: &[&str], after: &str) -> f64 {
        let out = Command::new(program).args(args).output().await.map(|o| o.stdout).unwrap_or_default();
        let text = String::from_utf8_lossy(&out).into_owned();
        let rest = text.split_once(after).map_or("", |(_, rest)| rest.trim_start());
        rest.split(|c: char| !c.is_ascii_digit() && c != '.').next().and_then(|n| n.parse().ok()).unwrap_or(0.0)
    }
    let (free, swap) = tokio::join!(
        number("/usr/bin/memory_pressure", &["-Q"], "free percentage:"),
        number("/usr/sbin/sysctl", &["-n", "vm.swapusage"], "used ="),
    );
    Memory { free_percent: free as u8, swap_used_mb: swap as u64 }
}
