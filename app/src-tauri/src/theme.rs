use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub bg: String,
    pub pane: String,
    pub text: String,
    pub hot: String,
    pub ok: String,
    pub link: String,
    pub gap: u8,
    pub corner: u8,
}

impl Default for Theme {
    fn default() -> Self {
        let c = |s: &str| s.to_string();
        Theme {
            name: c("Signal"),
            bg: c("#162331"),
            pane: c("#142333"),
            text: c("#dce7f0"),
            hot: c("#4bf90b"),
            ok: c("#7fcfb6"),
            link: c("#8dbcf5"),
            gap: 9,
            corner: 22,
        }
    }
}

impl Theme {
    fn check(self) -> Result<Theme, String> {
        let colors = [
            ("bg", &self.bg),
            ("pane", &self.pane),
            ("text", &self.text),
            ("hot", &self.hot),
            ("ok", &self.ok),
            ("link", &self.link),
        ];
        for (key, value) in colors {
            let hex = value.strip_prefix('#').unwrap_or("");
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("\"{key}\" must be a color like #4bf90b"));
            }
        }
        if !(4..=28).contains(&self.gap) {
            return Err("\"gap\" must be from 4 to 28".into());
        }
        if self.corner > 22 {
            return Err("\"corner\" must be from 0 to 22".into());
        }
        Ok(self)
    }
}

/// Reads the theme, creating the file first if there is none.
pub fn load(path: &Path) -> Result<Theme, String> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&Theme::default()).map_err(|e| e.to_string())?;
        fs::write(path, text + "\n").map_err(|e| e.to_string())?;
    }
    read(path).map_err(|e| e.to_string())?
}

/// Writes a theme the person chose in the app. Whoever reads the file meanwhile sees the old or the new one, never half of it.
pub fn save(path: &Path, theme: Theme) -> Result<Theme, String> {
    let theme = theme.check()?;
    let text = serde_json::to_string_pretty(&theme).map_err(|e| e.to_string())?;
    // The file may be a shortcut to where the person keeps their settings.
    let real = path.canonicalize().unwrap_or_else(|_| path.into());
    let temporary = real.with_extension("json.new");
    let write = || {
        fs::create_dir_all(real.parent().unwrap_or(Path::new("/")))?;
        fs::write(&temporary, text + "\n")?;
        fs::rename(&temporary, &real)
    };
    write().map_err(|e: io::Error| format!("The theme could not be saved: {e}"))?;
    Ok(theme)
}

/// The outer error means the file is unreadable, the inner one that its contents are wrong.
fn read(path: &Path) -> io::Result<Result<Theme, String>> {
    let text = fs::read_to_string(path)?;
    Ok(serde_json::from_str::<Theme>(&text).map_err(|e| e.to_string()).and_then(Theme::check))
}

/// Calls back each time the contents change. The file may briefly disappear while an editor saves.
pub fn watch(path: PathBuf, on_change: impl Fn(Result<Theme, String>) + Send + 'static) {
    std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel();
        let Ok(mut watcher) = notify::recommended_watcher(tx) else { return };
        let Some(dir) = path.parent() else { return };
        let mut last = read(&path).ok();
        if watcher.watch(dir, RecursiveMode::NonRecursive).is_err() {
            return;
        }
        while rx.recv().is_ok() {
            std::thread::sleep(Duration::from_millis(50));
            while rx.try_recv().is_ok() {}
            let Ok(now) = read(&path) else { continue };
            if last.as_ref() != Some(&now) {
                on_change(now.clone());
                last = Some(now);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_theme_is_saved_where_a_shortcut_leads() {
        let temp = tempfile::tempdir().unwrap();
        let (path, real) = (temp.path().join("theme.json"), temp.path().join("dotfiles.json"));
        fs::write(&real, "{ broken").unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        let theme = Theme { gap: 12, ..Theme::default() };
        assert_eq!(save(&path, theme.clone()), Ok(theme.clone()));
        assert_eq!(load(&path), Ok(theme.clone()));
        assert!(path.is_symlink() && fs::read_to_string(&real).unwrap().contains("12"));
        assert!(save(&path, Theme { gap: 99, ..Theme::default() }).is_err());
        assert_eq!(load(&path), Ok(theme));
        assert!(save(&temp.path().join("new/theme.json"), Theme::default()).is_ok());
    }

    #[test]
    fn missing_file_is_created_with_signal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/theme.json");
        let theme = load(&path).unwrap();
        assert_eq!((theme.hot.as_str(), theme.gap, theme.corner), ("#4bf90b", 9, 22));
        assert_eq!((theme.bg.as_str(), theme.pane.as_str()), ("#162331", "#142333"));
        assert!(path.exists());
        assert_eq!(load(&path).unwrap(), theme);
    }

    #[test]
    fn bad_values_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        load(&path).unwrap();
        let good = fs::read_to_string(&path).unwrap();
        for bad in [
            good.replace("\"#4bf90b\"", "\"red; }\""),
            good.replace("\"gap\": 9", "\"gap\": 400"),
            good.replace("\"gap\": 9", "\"gap\": 2"),
            good.replace("\"corner\": 22", "\"corner\": 23"),
            "{ \"name\": ".to_string(),
        ] {
            assert_ne!(bad, good);
            fs::write(&path, &bad).unwrap();
            assert!(load(&path).is_err(), "{bad}");
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[test]
    fn a_change_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        load(&path).unwrap();
        let good = fs::read_to_string(&path).unwrap();
        let (tx, rx) = mpsc::channel();
        watch(path.clone(), move |t| drop(tx.send(t)));
        std::thread::sleep(Duration::from_millis(300));
        let next = |what: &str| rx.recv_timeout(Duration::from_secs(2)).expect(what);

        fs::write(&path, good.replace("#4bf90b", "#ff0000")).unwrap();
        assert_eq!(next("saved in place").unwrap().hot, "#ff0000");

        // Many editors write a new file and move it over the old one.
        let other = dir.path().join("theme.json.tmp");
        fs::write(&other, good.replace("#4bf90b", "#00ff00")).unwrap();
        fs::remove_file(&path).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        fs::rename(&other, &path).unwrap();
        assert_eq!(next("replaced").unwrap().hot, "#00ff00");

        fs::write(&path, "{").unwrap();
        assert!(next("broken").is_err());
    }
}
