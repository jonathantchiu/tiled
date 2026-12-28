pub mod api;
pub mod ask;
pub mod chat;
pub mod engine;
pub mod models;
pub mod policy;
pub mod theme;
pub mod undo;

use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
use theme::Theme;

/// The last theme that was valid, so a typing mistake never leaves the app unstyled.
struct CurrentTheme(Mutex<(Theme, Option<String>)>);

#[tauri::command]
fn get_theme(current: State<CurrentTheme>) -> (Theme, Option<String>) {
    current.0.lock().unwrap().clone()
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![get_theme])
        .setup(|app| {
            let name = app.config().product_name.clone().unwrap_or_default().to_lowercase();
            let path = app.path().home_dir()?.join(".config").join(name).join("theme.json");
            app.manage(CurrentTheme(Mutex::new(match theme::load(&path) {
                Ok(theme) => (theme, None),
                Err(error) => (Theme::default(), Some(error)),
            })));
            let handle = app.handle().clone();
            theme::watch(path, move |result| {
                let state = handle.state::<CurrentTheme>();
                let mut current = state.0.lock().unwrap();
                match result {
                    Ok(theme) => *current = (theme, None),
                    Err(error) => current.1 = Some(error),
                }
                let _ = handle.emit("theme", current.clone());
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
