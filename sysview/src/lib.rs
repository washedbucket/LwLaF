//! This file is the public API of the `sysview` crate. It defines the types that every platform backend uses, such as bounds, configuration, requests, responses, cookies and handlers, and the `Webview` type that wraps the backend for the current platform. The file picks the backend module at compile time: GTK on Linux, WebView2 on Windows, WebKit on macOS and iOS, `android.webkit.WebView` on Android, and a stub for other systems.
//!
//!
//! - `Bounds`, `Config`: the size and position of the web view, and the settings used to create it.
//! - `Request` and `Response`: a custom scheme request and its answer.
//! - `Action` and `Cookie`: a navigation action and a cookie.
//! - `Handlers` with its default: the callbacks the web view can call.
//! - `Done<T>` and `Reply`: one-time callbacks for asynchronous results.
//! - `Webview`: a wrapper with `create`, `navigate`, `load_html`, `eval`, `init_script` and the other methods, each forwarded to the backend.
//! - `headless`: a webview with no window of its own (see `headless.md`).
//! - `extensions_supported` and `pump`: report support and run the event loop.
#![allow(clippy::type_complexity)]

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

pub mod headless;

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as platform;

#[cfg(target_os = "linux")]
mod gtk;
#[cfg(target_os = "linux")]
use gtk as platform;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod mac;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use mac as platform;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
use android as platform;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android")))]
mod unsupported;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android")))]
use unsupported as platform;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub type Post = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Config {
    pub folder: Option<PathBuf>,
    pub profile: Option<String>,
    pub incognito: bool,
    pub proxy: Option<String>,
    pub user_agent: Option<String>,
    pub devtools: bool,
    pub extensions: Vec<PathBuf>,
    pub schemes: Vec<String>,
    pub intercept_web: bool,
    pub background: Option<[u8; 4]>,
    pub post: Option<Post>,
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub top_level: bool,
    pub destination: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub type Reply = Box<dyn FnOnce(Response) + Send>;

pub enum Action {
    Pass,
    Block,
    Respond(Response),
    Later,
}

#[derive(Clone, Debug, Default)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: Option<f64>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: u8,
}

#[derive(Clone)]
pub struct Handlers {
    pub message: Rc<dyn Fn(String)>,
    pub navigating: Rc<dyn Fn(&str, bool) -> bool>,
    pub loaded: Rc<dyn Fn(&str, bool)>,
    pub title: Rc<dyn Fn(&str)>,
    pub new_window: Rc<dyn Fn(&str)>,
    pub download: Rc<dyn Fn(&str, &mut PathBuf) -> bool>,
    pub downloaded: Rc<dyn Fn(&str, Option<PathBuf>, bool)>,
    pub crashed: Rc<dyn Fn(&str)>,
    pub request: Rc<dyn Fn(Request, Reply) -> Action>,
    pub drag: Rc<dyn Fn(&str, f32, f32, Vec<String>)>,
}

impl Default for Handlers {
    fn default() -> Handlers {
        Handlers {
            message: Rc::new(|_| {}),
            navigating: Rc::new(|_, _| true),
            loaded: Rc::new(|_, _| {}),
            title: Rc::new(|_| {}),
            new_window: Rc::new(|_| {}),
            download: Rc::new(|_, _| true),
            downloaded: Rc::new(|_, _, _| {}),
            crashed: Rc::new(|_| {}),
            request: Rc::new(|_, _| Action::Pass),
            drag: Rc::new(|_, _, _, _| {}),
        }
    }
}

pub type Done<T> = Box<dyn FnOnce(Result<T, String>)>;

pub fn extensions_supported() -> bool {
    platform::extensions_supported()
}

pub fn pump() {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android"))]
    platform::pump();
}

/// Waits up to `limit` for a window message or a [`wake`], so that neither has to sit out a fixed sleep.
pub fn idle(limit: std::time::Duration) {
    #[cfg(windows)]
    platform::idle(limit);
    #[cfg(not(windows))]
    std::thread::sleep(limit);
}

/// Ends one thread's [`idle`] early. Call it after queueing work for a window thread.
pub fn wake() {
    #[cfg(windows)]
    platform::wake();
}

pub struct Webview(platform::Webview);

impl Webview {
    pub fn create(parent: usize, bounds: Bounds, config: Config, handlers: Handlers, ready: Done<Webview>) {
        platform::Webview::create(parent, bounds, config, handlers, Box::new(move |made| ready(made.map(Webview))))
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        self.0.navigate(url)
    }

    pub fn load_html(&self, html: &str) -> Result<(), String> {
        self.0.load_html(html)
    }

    pub fn eval(&self, script: &str, done: Done<String>) {
        self.0.eval(script, done)
    }

    pub fn init_script(&self, script: &str) -> Result<(), String> {
        self.0.init_script(script)
    }

    pub fn init_scripts(&self, scripts: Vec<String>, done: Done<()>) {
        self.0.init_scripts(scripts, done)
    }

    pub fn post_message(&self, message: &str) -> Result<(), String> {
        self.0.post_message(message)
    }

    pub fn set_bounds(&self, bounds: Bounds) -> Result<(), String> {
        self.0.set_bounds(bounds)
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        self.0.set_visible(visible)
    }

    pub fn focus(&self) -> Result<(), String> {
        self.0.focus()
    }

    pub fn reload(&self) -> Result<(), String> {
        self.0.reload()
    }

    pub fn stop(&self) -> Result<(), String> {
        self.0.stop()
    }

    pub fn go_back(&self) -> Result<(), String> {
        self.0.go_back()
    }

    pub fn go_forward(&self) -> Result<(), String> {
        self.0.go_forward()
    }

    pub fn url(&self) -> String {
        self.0.url()
    }

    pub fn set_zoom(&self, factor: f64) -> Result<(), String> {
        self.0.set_zoom(factor)
    }

    pub fn zoom(&self) -> f64 {
        self.0.zoom()
    }

    pub fn set_user_agent(&self, agent: &str) -> Result<(), String> {
        self.0.set_user_agent(agent)
    }

    pub fn set_background(&self, color: [u8; 4]) -> Result<(), String> {
        self.0.set_background(color)
    }

    pub fn cookies(&self, url: Option<&str>, done: Done<Vec<Cookie>>) {
        self.0.cookies(url, done)
    }

    pub fn set_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        self.0.set_cookie(cookie)
    }

    pub fn delete_cookie(&self, name: &str, domain: &str, path: &str) -> Result<(), String> {
        self.0.delete_cookie(name, domain, path)
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        self.0.clear_cookies()
    }

    pub fn print_pdf(&self, done: Done<Vec<u8>>) {
        self.0.print_pdf(done)
    }

    pub fn open_devtools(&self) -> Result<(), String> {
        self.0.open_devtools()
    }

    pub fn close(&self) {
        self.0.close()
    }
}
