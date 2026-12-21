//! A second start hands its arguments to the running app.

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Runtime};

pub fn init<R: Runtime>(on: impl Fn(&AppHandle<R>, Vec<String>, String) + Send + Sync + 'static) -> TauriPlugin<R> {
    TauriPlugin::configure(move |builder| {
        builder.single_instance(move |app, args, cwd| on(&AppHandle::from_lwlaf(app), args, cwd))
    })
}
