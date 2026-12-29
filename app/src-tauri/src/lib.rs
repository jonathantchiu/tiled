pub mod api;
pub mod app;
pub mod ask;
pub mod chat;
pub mod chats;
pub mod engine;
pub mod files;
pub mod history;
pub mod models;
pub mod notices;
pub mod policy;
pub mod record;
pub mod safe;
pub mod skills;
pub mod terminal;
pub mod theme;
pub mod undo;

use app::{App, CurrentTheme};
use engine::Paths;
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WindowEvent,
    menu::{Menu, MenuItem, PredefinedMenuItem as Item, Submenu},
};
use theme::Theme;

/// The usual menus, with a Quit that can ask first.
fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let name = app.package_info().name.clone();
    let quit = MenuItem::with_id(app, "quit", format!("Quit {name}"), true, Some("Cmd+Q"))?;
    let line = || Item::separator(app);
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                &name,
                true,
                &[&Item::about(app, None, None)?, &line()?, &Item::hide(app, None)?, &Item::hide_others(app, None)?, &line()?, &quit],
            )?,
            &Submenu::with_items(
                app,
                "Edit",
                true,
                &[
                    &Item::undo(app, None)?,
                    &Item::redo(app, None)?,
                    &line()?,
                    &Item::cut(app, None)?,
                    &Item::copy(app, None)?,
                    &Item::paste(app, None)?,
                    &Item::select_all(app, None)?,
                ],
            )?,
            &Submenu::with_items(app, "Window", true, &[&Item::minimize(app, None)?, &Item::fullscreen(app, None)?])?,
        ],
    )
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .menu(menu)
        .on_menu_event(|handle, event| {
            if event.id() == "quit" {
                app::quit(handle);
            }
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                app::quit(window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            app::hello,
            app::sessions,
            app::start,
            app::open,
            app::send,
            app::answer,
            app::stop,
            app::set_model,
            app::set_mode,
            app::notifications,
            app::notification_settings,
            app::shorten,
            app::undo_list,
            app::undo,
            app::relocate,
            app::pick_folder,
            app::open_link,
            app::memory,
            app::prepare,
            app::skills,
            app::rename,
            app::delete,
            app::save_theme,
            app::list_files,
            app::preview_file,
            app::picture,
            app::open_file,
            app::open_terminal,
            app::type_in_terminal,
            app::terminal_drawn,
            app::resize_terminal,
        ])
        .setup(|app| {
            let home = app.path().home_dir()?;
            let name = app.config().product_name.clone().unwrap_or_default().to_lowercase();
            let path = home.join(".config").join(name).join("theme.json");
            app.manage(CurrentTheme { path: path.clone(), now: Mutex::new(match theme::load(&path) {
                Ok(theme) => (theme, None),
                Err(error) => (Theme::default(), Some(error)),
            }) });
            let handle = app.handle().clone();
            theme::watch(path, move |result| {
                let state = handle.state::<CurrentTheme>();
                let mut current = state.now.lock().unwrap();
                match result {
                    Ok(theme) => *current = (theme, None),
                    Err(error) => current.1 = Some(error),
                }
                let _ = handle.emit("theme", current.clone());
            });

            // The engine is packaged next to the app's own program.
            let engine = std::env::current_exe()?.with_file_name("opencode");
            app.manage(App::new(Paths { data: app.path().app_data_dir()?, engine, home }));
            let handle = app.handle().clone();
            notices::start(move |session, ask, pressed| app::pressed(&handle, session, ask, pressed));
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                // Started early so the first message does not wait. A problem is reported when a chat needs it.
                let _ = handle.state::<App>().api().await;
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app could not start");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            app::close(handle);
        }
    });
}
