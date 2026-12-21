//! Opening windows from Rust, and the sizes and addresses that takes.

use crate::webview::Settings;
use crate::{Error, Manager, Result, Runtime, Url, WebviewWindow, Wry};
use serde_json::{Value, json};
use std::marker::PhantomData;
use std::path::PathBuf;

#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum WebviewUrl {
    /// A page of the app.
    App(PathBuf),
    External(Url),
    /// An address on one of the app's own URI schemes.
    CustomProtocol(Url),
}

impl Default for WebviewUrl {
    fn default() -> Self {
        WebviewUrl::App("index.html".into())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LogicalSize<T> {
    pub width: T,
    pub height: T,
}

impl<T> LogicalSize<T> {
    pub fn new(width: T, height: T) -> Self {
        LogicalSize { width, height }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LogicalPosition<T> {
    pub x: T,
    pub y: T,
}

impl<T> LogicalPosition<T> {
    pub fn new(x: T, y: T) -> Self {
        LogicalPosition { x, y }
    }
}

pub struct WebviewWindowBuilder<'a, R: Runtime = Wry, M: Manager<R> = crate::AppHandle<R>> {
    manager: &'a M,
    label: String,
    settings: Settings,
    runtime: PhantomData<fn() -> R>,
}

impl<'a, R: Runtime, M: Manager<R>> WebviewWindowBuilder<'a, R, M> {
    pub fn new(manager: &'a M, label: impl Into<String>, url: WebviewUrl) -> Self {
        let mut settings = Settings::default();
        settings.url(&url);
        WebviewWindowBuilder { manager, label: label.into(), settings, runtime: PhantomData }
    }

    crate::webview::settings_methods!(R);

    pub fn title(self, title: impl Into<String>) -> Self {
        let title = title.into();
        self.set("title", json!(title))
    }

    pub fn inner_size(self, width: f64, height: f64) -> Self {
        self.set("width", json!(width.round() as u32)).set("height", json!(height.round() as u32))
    }

    pub fn min_inner_size(self, width: f64, height: f64) -> Self {
        self.set("min_width", json!(width.round() as u32)).set("min_height", json!(height.round() as u32))
    }

    pub fn position(self, x: f64, y: f64) -> Self {
        self.set("x", json!(x.round() as i32)).set("y", json!(y.round() as i32))
    }

    pub fn resizable(self, on: bool) -> Self {
        self.set("resizable", json!(on))
    }

    pub fn decorations(self, on: bool) -> Self {
        self.set("decorations", json!(on))
    }

    pub fn transparent(self, on: bool) -> Self {
        self.set("transparent", json!(on))
    }

    pub fn maximized(self, on: bool) -> Self {
        self.set("maximized", json!(on))
    }

    pub fn build(self) -> Result<WebviewWindow<R>> {
        let app = self.manager.app_handle();
        let options = Value::Object(self.settings.options.clone());
        self.settings.apply(&app.app, &self.label);
        app.app.create_window(&self.label, options).map_err(Error)?;
        Ok(app.window(&self.label))
    }
}
