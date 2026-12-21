//! LwLaF has this plugin built in: the frontend's calls reach it; Rust restarts and exits through the app handle.

use tauri::plugin::TauriPlugin;

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}
