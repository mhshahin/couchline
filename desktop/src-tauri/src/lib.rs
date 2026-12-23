//! Couchline desktop app: Tauri commands over the session, settings and links.

mod commands;
mod links;
mod net;
mod player;
mod session;
mod settings;
mod sync;
mod updates;

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{Emitter, Manager};

pub struct AppState {
    settings: Mutex<settings::Settings>,
    settings_path: PathBuf,
    session: tokio::sync::Mutex<Option<std::sync::Arc<session::Session>>>,
    audio: Mutex<Option<livekit::PlatformAudio>>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        // A second launch (for example from a couchline:// link) focuses this
        // window; the deep-link plugin then delivers the URL.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let settings_path = app.path().app_config_dir()?.join("settings.json");
            app.manage(AppState {
                settings: Mutex::new(settings::Settings::load(&settings_path)),
                settings_path,
                session: tokio::sync::Mutex::new(None),
                audio: Mutex::new(None),
            });
            use tauri_plugin_deep_link::DeepLinkExt;
            // Registering couchline:// links is a convenience: links can still be
            // pasted into the app. On Linux it shells out to
            // `update-desktop-database`, which minimal desktops may lack, so a
            // failure must not stop the app from starting.
            #[cfg(any(windows, target_os = "linux"))]
            if let Err(error) = app.deep_link().register_all() {
                log::warn!("could not register couchline:// links: {error}");
            }
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    let _ = handle.emit("deep-link", url.to_string());
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::set_name,
            commands::pending_links,
            commands::add_server,
            commands::remove_server,
            commands::update_server,
            commands::share_server,
            commands::create_room,
            commands::join_room,
            commands::parse_link,
            commands::leave_room,
            commands::room_state,
            commands::set_muted,
            commands::set_deafened,
            commands::set_muted_for_me,
            commands::start_playback,
            commands::stop_playback,
            commands::ask_for_media,
            commands::push_position,
            commands::audio_devices,
            commands::set_audio_device,
            commands::set_noise_suppression,
            updates::check_for_update,
            updates::install_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Couchline");
}
