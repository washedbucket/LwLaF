//! LwLaF has this plugin built in: the frontend's calls reach it, and `init` only keeps the app's code as it is.

use tauri::plugin::TauriPlugin;

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}
