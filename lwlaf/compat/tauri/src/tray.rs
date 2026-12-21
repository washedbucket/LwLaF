//! The tray icon built in Rust. There is one: building another replaces it.

use crate::image::Image;
use crate::menu::{Menu, MenuEvent};
use crate::{AppHandle, Error, Manager, Result, Runtime, Wry};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButtonState {
    Up,
    Down,
}

#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum TrayIconEvent {
    Click { button: MouseButton, button_state: MouseButtonState },
    DoubleClick { button: MouseButton },
}

pub struct TrayIcon<R: Runtime = Wry> {
    app: AppHandle<R>,
}

impl<R: Runtime> Manager<R> for TrayIcon<R> {
    fn app_handle(&self) -> &AppHandle<R> {
        &self.app
    }
}

type OnIcon<R> = Arc<dyn Fn(&TrayIcon<R>, TrayIconEvent) + Send + Sync>;

pub struct TrayIconBuilder<R: Runtime = Wry> {
    tray: lwlaf::Tray,
    on_menu: Option<crate::menu::Handler<R>>,
    on_icon: Option<OnIcon<R>>,
}

impl<R: Runtime> Default for TrayIconBuilder<R> {
    fn default() -> Self {
        TrayIconBuilder { tray: lwlaf::Tray::default(), on_menu: None, on_icon: None }
    }
}

impl<R: Runtime> TrayIconBuilder<R> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_id(_: impl Into<String>) -> Self {
        Self::default()
    }

    pub fn icon(mut self, icon: Image<'_>) -> Self {
        self.tray.image = Some((icon.width(), icon.height(), icon.rgba().to_vec()));
        self
    }

    pub fn tooltip(mut self, text: impl AsRef<str>) -> Self {
        self.tray.tooltip = text.as_ref().to_string();
        self
    }

    pub fn title(mut self, text: impl AsRef<str>) -> Self {
        self.tray.title = text.as_ref().to_string();
        self
    }

    pub fn menu(mut self, menu: &Menu<R>) -> Self {
        self.tray.menu = menu.items.clone();
        self
    }

    /// The menu opens on a right click here; a left click is reported to the icon handler.
    pub fn show_menu_on_left_click(self, _: bool) -> Self {
        self
    }

    pub fn on_menu_event(mut self, handler: impl Fn(&AppHandle<R>, MenuEvent) + Send + Sync + 'static) -> Self {
        self.on_menu = Some(Arc::new(handler));
        self
    }

    pub fn on_tray_icon_event(mut self, handler: impl Fn(&TrayIcon<R>, TrayIconEvent) + Send + Sync + 'static) -> Self {
        self.on_icon = Some(Arc::new(handler));
        self
    }

    pub fn build<M: Manager<R>>(self, manager: &M) -> Result<TrayIcon<R>> {
        let app = manager.app_handle().clone();
        lwlaf::tray::set(&app.app, self.tray).map_err(Error)?;
        if let Some(handler) = self.on_menu {
            crate::menu::listen(&app, handler);
        }
        if let Some(handler) = self.on_icon {
            let handle = app.clone();
            app.app.listen("lwlaf://tray", move |payload, _| {
                let click = |button| TrayIconEvent::Click { button, button_state: MouseButtonState::Up };
                let event = match payload["kind"].as_str() {
                    Some("click") => click(MouseButton::Left),
                    Some("rightClick") => click(MouseButton::Right),
                    Some("doubleClick") => TrayIconEvent::DoubleClick { button: MouseButton::Left },
                    _ => return,
                };
                let (handler, tray) = (handler.clone(), TrayIcon { app: handle.clone() });
                std::thread::spawn(move || handler(&tray, event));
            });
        }
        Ok(TrayIcon { app })
    }
}
