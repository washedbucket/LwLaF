//! LwLaF has this plugin built in: the frontend's calls reach it, and Rust through [`ClipboardExt`].

use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime};

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}

pub struct Clipboard(());

impl Clipboard {
    pub fn write_text<'a>(&self, text: impl Into<std::borrow::Cow<'a, str>>) -> tauri::Result<()> {
        lwlaf::clipboard::write_text(&text.into()).map_err(tauri::Error::from)
    }

    pub fn read_text(&self) -> tauri::Result<String> {
        lwlaf::clipboard::read_text()
            .map_err(tauri::Error::from)?
            .ok_or_else(|| tauri::Error::from("the clipboard holds no text".to_string()))
    }
}

pub trait ClipboardExt<R: Runtime> {
    fn clipboard(&self) -> Clipboard;
}

impl<R: Runtime, M: Manager<R>> ClipboardExt<R> for M {
    fn clipboard(&self) -> Clipboard {
        Clipboard(())
    }
}
