//! LwLaF has this plugin built in: the frontend's calls reach it, and Rust through [`OpenerExt`].

use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime};

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}

pub struct Opener(());

/// Current limit: the program to open with is not chosen; the user's default opens it.
impl Opener {
    pub fn open_url(&self, url: impl AsRef<str>, _with: Option<impl AsRef<str>>) -> tauri::Result<()> {
        lwlaf::shell::open(url.as_ref()).map_err(tauri::Error::from)
    }

    pub fn open_path(&self, path: impl AsRef<str>, _with: Option<impl AsRef<str>>) -> tauri::Result<()> {
        lwlaf::shell::open(path.as_ref()).map_err(tauri::Error::from)
    }
}

pub trait OpenerExt<R: Runtime> {
    fn opener(&self) -> Opener;
}

impl<R: Runtime, M: Manager<R>> OpenerExt<R> for M {
    fn opener(&self) -> Opener {
        Opener(())
    }
}

pub fn open_url(url: impl AsRef<str>, with: Option<impl AsRef<str>>) -> tauri::Result<()> {
    Opener(()).open_url(url, with)
}

pub fn open_path(path: impl AsRef<str>, with: Option<impl AsRef<str>>) -> tauri::Result<()> {
    Opener(()).open_path(path, with)
}
