use app_lib::engine::{self, Engine, Identity, Paths, Running};
use app_lib::models::{self, ModelError, Models};
use std::{collections::HashMap, fs, path::PathBuf, process::Command, time::SystemTime};

struct Setup {
    paths: Paths,
    _temp: tempfile::TempDir,
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap()
}

fn setup() -> Setup {
    let temp = tempfile::tempdir().unwrap();
    let engine = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries/opencode-aarch64-apple-darwin");
    assert!(engine.exists(), "run app/scripts/fetch-engine.sh first");
    // A space, as in "Application Support".
    let data = temp.path().canonicalize().unwrap().join("app data");
    Setup { paths: Paths { data, engine, home: home() }, _temp: temp }
}

/// Files of an older OpenCode install that must never change.
fn old_data() -> Vec<(PathBuf, u64, SystemTime)> {
    let mut found = vec![];
    for place in [".config/opencode", ".local/share/opencode", ".local/share/opencode/log", ".local/state/opencode", ".cache/opencode"] {
        let Ok(entries) = fs::read_dir(home().join(place)) else { continue };
        for entry in entries.flatten() {
            let meta = entry.metadata().unwrap();
            found.push((entry.path(), meta.len(), meta.modified().unwrap()));
        }
    }
    found.sort();
    found
}

async fn status(url: &str, password: Option<&str>) -> Option<u16> {
    let mut request = reqwest::Client::builder().no_proxy().build().unwrap().get(format!("{url}/api/info"));
    if let Some(p) = password {
        request = request.basic_auth("opencode", Some(p));
    }
    request.send().await.ok().map(|r| r.status().as_u16())
}

#[tokio::test(flavor = "multi_thread")]
async fn needs_its_password_and_stops_cleanly() {
    let s = setup();
    let before = old_data();
    let engine = Engine::start(&s.paths).await.unwrap();
    let (url, password) = (engine.url.clone(), engine.password.clone());
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert!(password.len() >= 32);
    assert_eq!(status(&url, None).await, Some(401));
    assert_eq!(status(&url, Some("wrong")).await, Some(401));
    assert_eq!(status(&url, Some(&password)).await, Some(200));

    let saved: Running = serde_json::from_slice(&fs::read(engine::running_file(&s.paths.data)).unwrap()).unwrap();
    assert_eq!(engine::identify(saved.engine.pid), Some(saved.engine.clone()));
    engine.stop().await;
    assert_eq!(engine::identify(saved.engine.pid), None, "still running");
    assert_eq!(status(&url, Some(&password)).await, None);
    assert!(!engine::running_file(&s.paths.data).exists());
    assert_eq!(old_data(), before, "an older OpenCode install changed");
}

#[test]
fn keeps_its_own_folders_but_the_real_home() {
    let s = setup();
    let before = old_data();
    // Blocks the older install, in case the folder settings do not work.
    let block = format!(
        "(version 1)(allow default)(deny file-write* (subpath \"{0}/.config/opencode\")(subpath \"{0}/.local/share/opencode\"))",
        home().display()
    );
    let out = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", &block])
        .arg(&s.paths.engine)
        .args(["debug", "paths"])
        .env_clear()
        .envs(engine::environment(&s.paths, "x"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let mut own = 0;
    for line in text.lines().filter(|l| l.contains('/')) {
        let path = &line[line.find('/').unwrap()..];
        if line.trim_start().starts_with("home") {
            assert_eq!(PathBuf::from(path.trim()), home());
        } else {
            assert!(path.starts_with(s.paths.data.to_str().unwrap()), "{line}");
            own += 1;
        }
    }
    assert!(own >= 4, "{text}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(old_data(), before, "an older OpenCode install changed");
}

#[test]
fn commands_see_the_normal_environment() {
    let s = setup();
    engine::prepare(&s.paths).unwrap();
    let env: HashMap<_, _> = engine::environment(&s.paths, "hunter2").into_iter().collect();
    assert_eq!(env["SHELL"], engine::shell(&s.paths).display().to_string());
    // OpenCode chooses its options by this name.
    assert_eq!(engine::shell(&s.paths).file_name().unwrap(), "zsh");
    let out = Command::new(&env["SHELL"])
        .args(["+o", "nomatch", "-c", "echo $HOME; echo \"[$XDG_CONFIG_HOME$XDG_DATA_HOME]\"; echo $TMPDIR; env | grep -c -e OPENCODE -e hunter2; echo $SHELL; command -v node; echo no*match"])
        .env_clear() // like an app opened from Finder
        .envs(&env)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..2], [home().to_str().unwrap(), "[]"], "{out:?}");
    assert!(lines[2].starts_with("/var/folders/"), "{text}");
    assert_eq!(lines[3..5], ["0", "/bin/zsh"], "{out:?}");
    assert!(lines[5].ends_with("/node"), "{text}");
    assert_eq!(lines[6], "no*match");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_left_from_a_crash_is_ended() {
    let s = setup();
    let first = Engine::start(&s.paths).await.unwrap();
    let saved: Running = serde_json::from_slice(&fs::read(engine::running_file(&s.paths.data)).unwrap()).unwrap();
    std::mem::forget(first);
    assert!(engine::identify(saved.engine.pid).is_some());
    let second = Engine::start(&s.paths).await.unwrap();
    assert_eq!(engine::identify(saved.engine.pid), None, "the first engine still runs");
    second.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unrelated_process_is_never_ended() {
    let s = setup();
    let mut other = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let wrong = Identity { pid: other.id() as i32, stamp: "Thu Jan  1 00:00:00 1970 opencode".into() };
    fs::create_dir_all(&s.paths.data).unwrap();
    fs::write(engine::running_file(&s.paths.data), serde_json::to_vec(&Running { engine: wrong.clone(), app: wrong }).unwrap()).unwrap();
    let engine = Engine::start(&s.paths).await.unwrap();
    engine.stop().await;
    assert!(other.try_wait().unwrap().is_none(), "it was ended");
    other.kill().unwrap();
    other.wait().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_does_not_end_the_first_ones_engine() {
    let s = setup();
    let first = Engine::start(&s.paths).await.unwrap();
    let file = engine::running_file(&s.paths.data);
    let mut saved: Running = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let mut other_app = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    saved.app = engine::identify(other_app.id() as i32).unwrap();
    fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let error = Engine::start(&s.paths).await.err().unwrap();
    assert!(error.contains("already open"), "{error}");
    assert_eq!(status(&first.url, Some(&first.password)).await, Some(200));
    other_app.kill().unwrap();
    other_app.wait().unwrap();
    first.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_program_is_explained() {
    let mut s = setup();
    s.paths.engine = "/nowhere/opencode".into();
    assert!(Engine::start(&s.paths).await.err().unwrap().contains("/nowhere/opencode"));
}

#[tokio::test]
async fn a_missing_model_is_named() {
    let m = Models::new(&home());
    assert_eq!(m.load("nope", false).await, Err(ModelError::NotDownloaded("nope".into())));
    let known = m.list().await.unwrap();
    assert!(known.iter().any(|k| k == models::MUSE), "{known:?}");
    assert!(!known.iter().any(|k| k.contains("embedding")), "{known:?}");
}

#[tokio::test]
async fn a_missing_lm_studio_is_named() {
    let m = Models::new(&PathBuf::from("/nowhere"));
    assert_eq!(m.list().await, Err(ModelError::NoLmStudio));
    assert_eq!(m.load(models::MUSE, false).await, Err(ModelError::NoLmStudio));
}

#[tokio::test]
async fn memory_is_measured() {
    let m = models::memory().await;
    assert!((1..=100).contains(&m.free_percent), "{m:?}");
}

/// Loads both models in turn, about a minute.
#[tokio::test]
#[ignore]
async fn one_model_is_loaded_at_a_time() {
    let m = Models::new(&home());
    let loaded = || {
        let out = Command::new(home().join(".lmstudio/bin/lms")).args(["ps", "--json"]).output().unwrap();
        let list: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
        println!("{list:?}");
        list.iter().map(|l| l["modelKey"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    m.load(models::QWEN, false).await.unwrap();
    assert_eq!(loaded(), [models::QWEN]);
    let start = std::time::Instant::now();
    m.load(models::QWEN, false).await.unwrap();
    assert!(start.elapsed().as_secs() < 5, "loaded it twice");
    m.load(models::MUSE, false).await.unwrap();
    assert_eq!(loaded(), [models::MUSE]);
    m.release().await;
    assert!(loaded().is_empty());
}
