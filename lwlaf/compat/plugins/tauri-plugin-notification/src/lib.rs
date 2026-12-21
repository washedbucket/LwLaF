//! LwLaF has this plugin built in: the frontend's calls reach it, and Rust through [`NotificationExt`].

use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime};

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}

#[derive(Default)]
pub struct Notification {
    title: String,
    body: String,
}

impl Notification {
    pub fn builder(&self) -> Notification {
        Notification::default()
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    pub fn show(self) -> tauri::Result<()> {
        lwlaf::notify::send(&self.title, &self.body).map_err(tauri::Error::from)
    }
}

pub trait NotificationExt<R: Runtime> {
    fn notification(&self) -> Notification;
}

impl<R: Runtime, M: Manager<R>> NotificationExt<R> for M {
    fn notification(&self) -> Notification {
        Notification::default()
    }
}
