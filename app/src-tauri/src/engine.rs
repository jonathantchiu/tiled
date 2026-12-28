use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::time::sleep;

const SETTINGS: &str = include_str!("../engine.json");

/// Commands run in the person's normal shell, without the engine's private folders and password.
const SHELL: &str = r#"#!/bin/sh
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_STATE_HOME
for name in $(/usr/bin/env | /usr/bin/sed -n 's/^\(OPENCODE[A-Z_]*\)=.*/\1/p'); do unset "$name"; done
export SHELL=/bin/zsh TMPDIR="$(/usr/bin/getconf DARWIN_USER_TEMP_DIR)"
exec /bin/zsh "$@"
"#;

pub struct Paths {
    /// Everything the app writes, including the engine's own files.
    pub data: PathBuf,
    /// The OpenCode program.
    pub engine: PathBuf,
    /// The person's home folder.
    pub home: PathBuf,
}

pub struct Engine {
    pub url: String,
    pub password: String,
    process: tokio::process::Child,
    running_file: PathBuf,
}

/// A process number can be reused, so it only counts together with its start time and program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub pid: i32,
    pub stamp: String,
}

/// Saved while the engine runs, to find it again after a crash.
#[derive(Serialize, Deserialize)]
pub struct Running {
    pub engine: Identity,
    pub app: Identity,
}

pub fn running_file(data: &Path) -> PathBuf {
    data.join("running.json")
}

pub fn identify(pid: i32) -> Option<Identity> {
    let out = Command::new("/bin/ps")
        .args(["-o", "stat=,lstart=,comm=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (state, stamp) = line.split_once(char::is_whitespace)?;
    (!state.starts_with('Z')).then(|| Identity { pid, stamp: stamp.trim().to_string() })
}

fn still_runs(i: &Identity) -> bool {
    identify(i.pid).as_ref() == Some(i)
}

pub fn shell(paths: &Paths) -> PathBuf {
    paths.data.join("shell/zsh")
}

/// Everything the engine and approved commands see. An app opened from Finder starts with almost nothing.
pub fn environment(paths: &Paths, password: &str) -> Vec<(String, String)> {
    let own = |name: &str| paths.data.join("engine").join(name).display().to_string();
    let inherited = ["USER", "LOGNAME", "SSH_AUTH_SOCK"];
    let mut env: Vec<(String, String)> = inherited.iter().filter_map(|k| Some((k.to_string(), std::env::var(k).ok()?))).collect();
    env.extend(
        [
            ("PATH", login_path().to_string()),
            ("HOME", paths.home.display().to_string()),
            ("LANG", "en_US.UTF-8".into()),
            ("SHELL", shell(paths).display().to_string()),
            ("TMPDIR", own("tmp")),
            ("XDG_CONFIG_HOME", own("config")),
            ("XDG_DATA_HOME", own("data")),
            ("XDG_CACHE_HOME", own("cache")),
            ("XDG_STATE_HOME", own("state")),
            ("OPENCODE_DISABLE_FREE_MODELS", "1".into()),
            // A project's own settings could switch approvals off.
            ("OPENCODE_CONFIG_PROJECT_DISABLE", "1".into()),
            ("OPENCODE_PASSWORD", password.into()),
        ]
        .map(|(k, v)| (k.to_string(), v)),
    );
    env
}

/// The PATH the person has in Terminal, so approved commands find node, git and similar.
fn login_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        const BASIC: &str = "/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin";
        ask_login_shell().filter(|p| p.contains("/usr/bin")).unwrap_or_else(|| BASIC.into())
    })
}

fn ask_login_shell() -> Option<String> {
    let mut child = Command::new("/bin/zsh")
        .args(["-lic", "printf '\\n@PATH@%s@END@' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = vec![];
        let mut part = [0; 4096];
        // Stop at the marker: a background job started by the shell can keep the output open.
        while let Ok(n @ 1..) = stdout.read(&mut part) {
            text.extend_from_slice(&part[..n]);
            if String::from_utf8_lossy(&text).contains("@END@") {
                break;
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
    });
    let text = rx.recv_timeout(Duration::from_secs(3));
    let _ = child.kill();
    let _ = child.wait();
    Some(text.ok()?.split_once("@PATH@")?.1.split_once("@END@")?.0.to_string())
}

/// Writes the engine's settings and the shell wrapper.
pub fn prepare(paths: &Paths) -> std::io::Result<()> {
    let config = paths.data.join("engine/config/opencode");
    fs::create_dir_all(&config)?;
    fs::create_dir_all(paths.data.join("engine/tmp"))?;
    fs::write(config.join("opencode.json"), SETTINGS)?;
    let shell = shell(paths);
    fs::create_dir_all(paths.data.join("shell"))?;
    fs::write(&shell, SHELL)?;
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755))
}

/// Signals the engine and everything it started.
fn signal(pid: i32, signal: i32) {
    if pid > 1 {
        // SAFETY: plain system call; a group that no longer exists is only an error result.
        unsafe { libc::kill(-pid, signal) };
    }
}

/// Ends an engine that a crash left behind. Leaves everything else alone.
async fn end_leftover(paths: &Paths) -> Result<(), String> {
    let file = running_file(&paths.data);
    let Some(old) = fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Running>(&b).ok()) else {
        return Ok(());
    };
    if still_runs(&old.engine) {
        if old.app.pid != std::process::id() as i32 && still_runs(&old.app) {
            return Err("The app is already open.".into());
        }
        signal(old.engine.pid, libc::SIGTERM);
        let start = Instant::now();
        while still_runs(&old.engine) && start.elapsed() < Duration::from_secs(5) {
            sleep(Duration::from_millis(50)).await;
        }
        if still_runs(&old.engine) {
            signal(old.engine.pid, libc::SIGKILL);
            sleep(Duration::from_millis(200)).await;
        }
    }
    let _ = fs::remove_file(file);
    Ok(())
}

impl Engine {
    pub async fn start(paths: &Paths) -> Result<Engine, String> {
        end_leftover(paths).await?;
        prepare(paths).map_err(|e| format!("Could not write {}: {e}", paths.data.display()))?;
        let password = random_password().map_err(|e| e.to_string())?;
        let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
        let log_file = paths.data.join("engine.log");
        let log = fs::File::create(&log_file).map_err(|e| e.to_string())?;
        let process = tokio::process::Command::new(&paths.engine)
            .args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
            .env_clear()
            .envs(environment(paths, &password))
            .current_dir(&paths.data)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log)
            .process_group(0) // so stopping also ends anything the model started
            .spawn()
            .map_err(|e| format!("Could not start {}: {e}", paths.engine.display()))?;
        let mut engine = Engine { url: format!("http://127.0.0.1:{port}"), password, process, running_file: running_file(&paths.data) };

        let me = std::process::id() as i32;
        if let (Some(engine_id), Some(app)) = (engine.process.id().and_then(|p| identify(p as i32)), identify(me)) {
            let running = serde_json::to_vec(&Running { engine: engine_id, app }).map_err(|e| e.to_string())?;
            fs::write(&engine.running_file, running).map_err(|e| e.to_string())?;
        }

        let http = reqwest::Client::builder().no_proxy().build().map_err(|e| e.to_string())?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) && matches!(engine.process.try_wait(), Ok(None)) {
            let info = http.get(format!("{}/api/info", engine.url)).basic_auth("opencode", Some(&engine.password));
            if info.send().await.is_ok_and(|r| r.status().is_success()) {
                return Ok(engine);
            }
            sleep(Duration::from_millis(100)).await;
        }
        engine.stop().await;
        let log = fs::read_to_string(log_file).unwrap_or_default();
        let last: Vec<&str> = log.lines().rev().take(5).collect();
        Err(format!("The engine did not start. {}", last.into_iter().rev().collect::<Vec<_>>().join(" ")))
    }

    pub fn has_stopped(&mut self) -> bool {
        !matches!(self.process.try_wait(), Ok(None))
    }

    pub async fn stop(mut self) {
        if let Some(pid) = self.process.id() {
            signal(pid as i32, libc::SIGTERM);
            if tokio::time::timeout(Duration::from_secs(5), self.process.wait()).await.is_err() {
                signal(pid as i32, libc::SIGKILL);
                let _ = self.process.wait().await;
            }
        }
        let _ = fs::remove_file(&self.running_file);
    }
}

fn random_password() -> std::io::Result<String> {
    let mut bytes = [0u8; 24];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
