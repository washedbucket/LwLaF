//! LwLaF has this plugin built in: the frontend's calls reach it, and Rust opens through [`ShellExt`]; processes are started with `std::process`.

use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime};

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}

pub struct Shell(());

impl Shell {
    pub fn open(&self, path: impl Into<String>, _with: Option<()>) -> tauri::Result<()> {
        lwlaf::shell::open(&path.into()).map_err(tauri::Error::from)
    }
}

pub trait ShellExt<R: Runtime> {
    fn shell(&self) -> Shell;
}

impl<R: Runtime, M: Manager<R>> ShellExt<R> for M {
    fn shell(&self) -> Shell {
        Shell(())
    }
}
