//! The part of Tauri's Rust interface most apps and plugins use, over LwLaF: commands, managed state, events,
//! windows and their events, menus, the tray, plugins, channels, paths and the async runtime. What is not here
//! fails at compile time, naming what is missing.

pub mod async_runtime;
pub mod event;
pub mod http;
pub mod image;
pub mod ipc;
pub mod menu;
pub mod plugin;
mod protocol;
pub mod tray;
#[macro_use]
pub mod webview;
pub mod webview_window;
pub mod window;

pub use event::{Event, EventId, Listener};
pub use protocol::{UriSchemeContext, UriSchemeResponder};
#[doc(hidden)]
pub use serde;
pub use tauri_macros::{command, generate_context, generate_handler};
pub use url::Url;
pub use webview::WebviewBuilder;
pub use webview_window::{LogicalPosition, LogicalSize, WebviewUrl, WebviewWindowBuilder};
pub use window::WindowEvent;

use serde::Serialize;
pub use serde_json::Value;
use serde_json::json;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};

/// What `generate_context!` knows at compile time: the folder with `tauri.conf.json`, and the project's icon.
pub struct Context {
    pub dir: &'static str,
    pub icon: Option<&'static [u8]>,
}

/// Tauri code is generic over its webview; there is one here, under the same name.
pub trait Runtime: Sized + Send + Sync + 'static {}

pub struct Wry;

impl Runtime for Wry {}

static ICON: OnceLock<Option<image::Image<'static>>> = OnceLock::new();
/// The project folder in a development run, where resources have not been installed beside the program.
static PROJECT: OnceLock<PathBuf> = OnceLock::new();

#[derive(Debug)]
pub struct Error(String);

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl From<String> for Error {
    fn from(e: String) -> Error {
        Error(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error(e.to_string())
    }
}

/// Managed values live as long as the app, and `manage` is called from `setup` too, so they are kept here for good
/// rather than in LwLaF's builder, which is closed by then.
type States = RwLock<Option<HashMap<TypeId, &'static (dyn Any + Send + Sync)>>>;
static STATES: States = RwLock::new(None);

fn keep<T: Send + Sync + 'static>(value: T) -> bool {
    let mut states = STATES.write().unwrap_or_else(|e| e.into_inner());
    let states = states.get_or_insert_with(HashMap::new);
    if states.contains_key(&TypeId::of::<T>()) {
        return false;
    }
    states.insert(TypeId::of::<T>(), Box::leak(Box::new(value)));
    true
}

fn kept<T: Send + Sync + 'static>() -> Option<&'static T> {
    STATES.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&TypeId::of::<T>())?.downcast_ref()
}

/// A borrow of a managed value.
pub struct State<'a, T: Send + Sync + 'static>(&'a T);

impl<'a, T: Send + Sync + 'static> State<'a, T> {
    pub fn inner(&self) -> &'a T {
        self.0
    }
}

impl<T: Send + Sync + 'static> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for State<'_, T> {}

impl<T: Send + Sync + 'static> std::ops::Deref for State<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0
    }
}

/// What the app calls itself and which version it is.
#[derive(Debug, Clone)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
}

/// A handle to the running app.
pub struct AppHandle<R: Runtime = Wry> {
    app: lwlaf::App,
    runtime: PhantomData<fn() -> R>,
}

impl<R: Runtime> Clone for AppHandle<R> {
    fn clone(&self) -> Self {
        AppHandle::new(self.app.clone())
    }
}

impl<R: Runtime> AppHandle<R> {
    fn new(app: lwlaf::App) -> AppHandle<R> {
        AppHandle { app, runtime: PhantomData }
    }

    #[doc(hidden)]
    pub fn from_lwlaf(app: &lwlaf::App) -> AppHandle<R> {
        AppHandle::new(app.clone())
    }

    pub fn exit(&self, code: i32) {
        self.app.exit(code)
    }

    /// Starts the program again and leaves this run.
    pub fn restart(&self) -> ! {
        if let Err(e) = lwlaf::shell::relaunch() {
            eprintln!("restart: {e}");
        }
        self.app.exit(0);
        std::process::exit(0)
    }

    pub fn default_window_icon(&self) -> Option<&image::Image<'static>> {
        ICON.get()?.as_ref()
    }

    pub fn set_menu(&self, menu: menu::Menu<R>) -> Result<()> {
        lwlaf::menu::set(&self.app, "main", menu.items).map_err(Error)
    }

    /// The LwLaF app underneath, for what this interface does not cover.
    pub fn lwlaf(&self) -> &lwlaf::App {
        &self.app
    }

    fn window(&self, label: &str) -> WebviewWindow<R> {
        WebviewWindow { handle: self.clone(), label: label.to_string() }
    }
}

/// The app as `setup` sees it.
pub struct App<R: Runtime = Wry> {
    handle: AppHandle<R>,
}

impl<R: Runtime> App<R> {
    pub fn handle(&self) -> &AppHandle<R> {
        &self.handle
    }

    pub fn default_window_icon(&self) -> Option<&image::Image<'static>> {
        self.handle.default_window_icon()
    }

    pub fn set_menu(&self, menu: menu::Menu<R>) -> Result<()> {
        self.handle.set_menu(menu)
    }
}

/// One window; `Window`, `Webview` and `WebviewWindow` are the same thing here.
pub struct WebviewWindow<R: Runtime = Wry> {
    handle: AppHandle<R>,
    label: String,
}

pub type Window<R = Wry> = WebviewWindow<R>;
pub type Webview<R = Wry> = WebviewWindow<R>;

impl<R: Runtime> Clone for WebviewWindow<R> {
    fn clone(&self) -> Self {
        WebviewWindow { handle: self.handle.clone(), label: self.label.clone() }
    }
}

impl<R: Runtime> WebviewWindow<R> {
    pub fn label(&self) -> &str {
        self.short()
    }

    fn op(&self, op: &str, args: Value) -> Result<Value> {
        self.handle.app.window(&self.label, op, args).map_err(Error)
    }

    pub fn set_title(&self, title: &str) -> Result<()> {
        self.op("setTitle", json!({ "title": title })).map(drop)
    }

    pub fn show(&self) -> Result<()> {
        self.op("show", Value::Null).map(drop)
    }

    pub fn hide(&self) -> Result<()> {
        self.op("hide", Value::Null).map(drop)
    }

    /// Asks the window to close; a `CloseRequested` handler may keep it.
    pub fn close(&self) -> Result<()> {
        self.op("close", Value::Null).map(drop)
    }

    pub fn destroy(&self) -> Result<()> {
        self.op("destroy", Value::Null).map(drop)
    }

    pub fn set_focus(&self) -> Result<()> {
        self.op("focus", Value::Null).map(drop)
    }

    pub fn minimize(&self) -> Result<()> {
        self.op("minimize", Value::Null).map(drop)
    }

    pub fn unminimize(&self) -> Result<()> {
        self.op("unminimize", Value::Null).map(drop)
    }

    pub fn maximize(&self) -> Result<()> {
        self.op("maximize", Value::Null).map(drop)
    }

    pub fn unmaximize(&self) -> Result<()> {
        self.op("unmaximize", Value::Null).map(drop)
    }

    pub fn is_visible(&self) -> Result<bool> {
        Ok(self.op("isVisible", Value::Null)?.as_bool().unwrap_or(false))
    }

    pub fn eval(&self, script: impl AsRef<str>) -> Result<()> {
        self.op("eval", json!({ "script": script.as_ref() })).map(drop)
    }

    /// Runs `script` and hands the JSON text of its value to `callback` from another thread; a failure reads as `null`.
    pub fn eval_with_callback(
        &self,
        script: impl AsRef<str>,
        callback: impl FnOnce(String) + Send + 'static,
    ) -> Result<()> {
        self.handle.app.eval_with_callback(&self.label, script.as_ref(), move |value| {
            callback(value.map(|v| v.to_string()).unwrap_or_else(|_| "null".into()))
        });
        Ok(())
    }

    pub fn set_zoom(&self, factor: f64) -> Result<()> {
        self.op("setZoom", json!({ "factor": factor })).map(drop)
    }

    /// The window a child webview sits in (itself for a window).
    pub fn window(&self) -> WebviewWindow<R> {
        let parent = self.label.split('/').next().unwrap_or(&self.label).to_string();
        WebviewWindow { handle: self.handle.clone(), label: parent }
    }

    pub fn on_window_event(&self, handler: impl Fn(&WindowEvent) + Send + Sync + 'static) {
        window::watch(Some(self.label.clone()), Arc::new(move |_, event| handler(event)));
    }
}

/// What the app, a handle and a window can all reach.
pub trait Manager<R: Runtime = Wry> {
    fn app_handle(&self) -> &AppHandle<R>;

    fn manage<T: Send + Sync + 'static>(&self, value: T) -> bool {
        keep(value)
    }

    fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        self.try_state().unwrap_or_else(|| panic!("no managed state of type {}", std::any::type_name::<T>()))
    }

    fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'_, T>> {
        kept().map(State)
    }

    fn webview_windows(&self) -> HashMap<String, WebviewWindow<R>> {
        let app = self.app_handle();
        let labels = app.app.window("main", "list", Value::Null).ok();
        let labels = labels.as_ref().and_then(Value::as_array);
        labels.into_iter().flatten().filter_map(Value::as_str).map(|l| (l.to_string(), app.window(l))).collect()
    }

    /// A webview or window by the label Tauri code knows it by.
    fn get_webview(&self, label: &str) -> Option<Webview<R>> {
        self.app_handle().webviews().remove(label)
    }

    fn webviews(&self) -> HashMap<String, Webview<R>> {
        self.app_handle().webviews()
    }

    fn package_info(&self) -> PackageInfo {
        let manifest = self.app_handle().app.manifest();
        PackageInfo { name: manifest.name.clone(), version: manifest.version.clone() }
    }

    fn get_webview_window(&self, label: &str) -> Option<WebviewWindow<R>> {
        self.webview_windows().remove(label)
    }

    fn get_window(&self, label: &str) -> Option<WebviewWindow<R>> {
        self.get_webview_window(label)
    }

    fn path(&self) -> path::PathResolver<'_> {
        path::PathResolver(&self.app_handle().app)
    }
}

pub trait Emitter<R: Runtime = Wry>: Manager<R> {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<()> {
        self.app_handle().app.emit(event, payload);
        Ok(())
    }

    fn emit_to<S: Serialize + Clone>(&self, label: &str, event: &str, payload: S) -> Result<()> {
        self.app_handle().app.emit_to(label, event, payload);
        Ok(())
    }
}

impl<R: Runtime> Manager<R> for AppHandle<R> {
    fn app_handle(&self) -> &AppHandle<R> {
        self
    }
}

impl<R: Runtime> Manager<R> for App<R> {
    fn app_handle(&self) -> &AppHandle<R> {
        &self.handle
    }
}

impl<R: Runtime> Manager<R> for WebviewWindow<R> {
    fn app_handle(&self) -> &AppHandle<R> {
        &self.handle
    }
}

impl<R: Runtime, T: Manager<R>> Emitter<R> for T {}

pub mod path {
    use super::{Error, PROJECT, PathBuf, Result};

    #[non_exhaustive]
    #[derive(Debug, Clone, Copy)]
    pub enum BaseDirectory {
        Resource,
        AppData,
        AppConfig,
        AppLocalData,
        AppCache,
        AppLog,
        Home,
        Document,
        Download,
        Desktop,
        Temp,
    }

    pub struct PathResolver<'a>(pub(crate) &'a lwlaf::App);

    impl PathResolver<'_> {
        fn variable(&self, name: &str) -> Result<PathBuf> {
            lwlaf::acl::variable(name, self.0.data_dir())
                .ok_or_else(|| Error(format!("there is no ${name} folder here")))
        }

        /// LwLaF keeps one folder per app for data, settings, cache and logs.
        pub fn app_data_dir(&self) -> Result<PathBuf> {
            self.variable("APPDATA")
        }

        pub fn app_config_dir(&self) -> Result<PathBuf> {
            self.variable("APPDATA")
        }

        pub fn app_local_data_dir(&self) -> Result<PathBuf> {
            self.variable("APPDATA")
        }

        pub fn app_cache_dir(&self) -> Result<PathBuf> {
            self.variable("APPDATA")
        }

        pub fn app_log_dir(&self) -> Result<PathBuf> {
            self.variable("APPDATA")
        }

        pub fn resolve(&self, path: impl AsRef<std::path::Path>, base: BaseDirectory) -> Result<PathBuf> {
            let folder = match base {
                BaseDirectory::Resource => self.resource_dir()?,
                BaseDirectory::AppData
                | BaseDirectory::AppConfig
                | BaseDirectory::AppLocalData
                | BaseDirectory::AppCache
                | BaseDirectory::AppLog => self.app_data_dir()?,
                BaseDirectory::Home => self.home_dir()?,
                BaseDirectory::Document => self.document_dir()?,
                BaseDirectory::Download => self.download_dir()?,
                BaseDirectory::Desktop => self.desktop_dir()?,
                BaseDirectory::Temp => self.temp_dir()?,
            };
            Ok(folder.join(path))
        }

        /// Beside the program; the project folder in a development run.
        pub fn resource_dir(&self) -> Result<PathBuf> {
            match PROJECT.get() {
                Some(project) => Ok(project.clone()),
                None => self.variable("RESOURCE"),
            }
        }

        pub fn home_dir(&self) -> Result<PathBuf> {
            self.variable("HOME")
        }

        pub fn document_dir(&self) -> Result<PathBuf> {
            self.variable("DOCUMENT")
        }

        pub fn download_dir(&self) -> Result<PathBuf> {
            self.variable("DOWNLOAD")
        }

        pub fn desktop_dir(&self) -> Result<PathBuf> {
            self.variable("DESKTOP")
        }

        pub fn temp_dir(&self) -> Result<PathBuf> {
            self.variable("TEMP")
        }
    }
}

/// Holds commands back until `setup` is done: in Tauri it runs before any window can call.
#[derive(Default)]
struct Gate(Mutex<bool>, Condvar);

impl Gate {
    fn open(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.1.notify_all();
    }

    fn wait(&self) {
        let mut open = self.0.lock().unwrap_or_else(|e| e.into_inner());
        while !*open {
            open = self.1.wait(open).unwrap_or_else(|e| e.into_inner());
        }
    }
}

type Setup = Box<dyn FnOnce(&mut App) -> std::result::Result<(), Box<dyn std::error::Error>> + Send>;
type MenuMaker = Box<dyn FnOnce(&AppHandle) -> Result<menu::Menu> + Send>;

#[derive(Default)]
pub struct Builder {
    commands: Vec<(&'static str, ipc::Command)>,
    plugins: Vec<plugin::TauriPlugin>,
    protocols: Vec<(String, protocol::Handler)>,
    setup: Option<Setup>,
    menu: Option<MenuMaker>,
    on_menu: Vec<menu::Handler<Wry>>,
    extensions: Vec<fn(lwlaf::Builder) -> lwlaf::Builder>,
}

/// What the app tells [`Built::run`]'s callback.
#[non_exhaustive]
#[derive(Debug)]
pub enum RunEvent {
    Ready,
    Exit,
}

impl Builder {
    pub fn new() -> Builder {
        Builder::default()
    }

    pub fn plugin(mut self, plugin: plugin::TauriPlugin) -> Builder {
        self.plugins.push(plugin);
        self
    }

    pub fn manage<T: Send + Sync + 'static>(self, value: T) -> Builder {
        keep(value);
        self
    }

    pub fn extend(mut self, extension: fn(lwlaf::Builder) -> lwlaf::Builder) -> Builder {
        self.extensions.push(extension);
        self
    }

    pub fn invoke_handler(mut self, handlers: ipc::Handlers) -> Builder {
        self.commands = handlers.0;
        self
    }

    pub fn setup(
        mut self,
        setup: impl FnOnce(&mut App) -> std::result::Result<(), Box<dyn std::error::Error>> + Send + 'static,
    ) -> Builder {
        self.setup = Some(Box::new(setup));
        self
    }

    /// A scheme of the app's own (`name://localhost/...`), answered later from any thread.
    pub fn register_asynchronous_uri_scheme_protocol(
        mut self,
        name: impl Into<String>,
        handler: impl Fn(UriSchemeContext<'_>, http::Request<Vec<u8>>, UriSchemeResponder) + Send + Sync + 'static,
    ) -> Builder {
        self.protocols.push((name.into(), Box::new(handler)));
        self
    }

    /// The same, answered at once.
    pub fn register_uri_scheme_protocol<T: Into<std::borrow::Cow<'static, [u8]>>>(
        self,
        name: impl Into<String>,
        handler: impl Fn(UriSchemeContext<'_>, http::Request<Vec<u8>>) -> http::Response<T> + Send + Sync + 'static,
    ) -> Builder {
        self.register_asynchronous_uri_scheme_protocol(name, move |context, request, responder| {
            responder.respond(handler(context, request))
        })
    }

    pub fn menu(mut self, make: impl FnOnce(&AppHandle) -> Result<menu::Menu> + Send + 'static) -> Builder {
        self.menu = Some(Box::new(make));
        self
    }

    pub fn on_menu_event(mut self, handler: impl Fn(&AppHandle, menu::MenuEvent) + Send + Sync + 'static) -> Builder {
        self.on_menu.push(Arc::new(handler));
        self
    }

    pub fn on_window_event(self, handler: impl Fn(&Window, &WindowEvent) + Send + Sync + 'static) -> Builder {
        window::watch(None, Arc::new(handler));
        self
    }

    pub fn build(self, context: Context) -> Result<Built> {
        Ok(Built { builder: self, context })
    }

    /// Runs the app and leaves the process with its exit code when that is not zero.
    pub fn run(self, context: Context) -> Result<()> {
        self.build(context)?.run(|_, _| {})
    }
}

/// A built app, waiting for [`Built::run`].
pub struct Built {
    builder: Builder,
    context: Context,
}

impl Built {
    pub fn run(self, callback: impl FnMut(&AppHandle, RunEvent) + Send + 'static) -> Result<()> {
        let Built {
            builder: Builder { commands, plugins, protocols, setup, menu: make_menu, on_menu, extensions },
            context,
        } = self;
        let _ = ICON.set(context.icon.and_then(|bytes| image::Image::from_bytes(bytes).ok()));
        let callback = Arc::new(Mutex::new(callback));
        let running: Arc<OnceLock<AppHandle>> = Arc::default();
        let gate = Arc::new(Gate::default());
        let held = |command: ipc::Command| {
            let gate = gate.clone();
            move |args: Value, app: &lwlaf::App| {
                // Like a command, a request waits for `setup`.
                gate.wait();
                let handle = AppHandle::new(app.clone());
                command(&ipc::Invoke::new(&args, &handle))
            }
        };
        let mut builder = lwlaf::Builder::default()
            .on_close_requested(window::close_requested)
            .on_page_load_event(webview::page_load)
            .on_new_window(webview::new_window)
            .on_download(webview::download);
        for (name, command) in commands {
            builder = builder.command(name, held(command));
        }
        for plugin in plugins {
            builder = plugin.install(builder, &held);
        }
        for extension in extensions {
            builder = extension(builder);
        }
        for (name, handler) in protocols {
            let (gate, running) = (gate.clone(), running.clone());
            builder = builder.protocol_async(&name, move |request, responder| {
                gate.wait();
                let Some(app) = running.get() else { return };
                let context = UriSchemeContext { app, label: &request.window };
                handler(
                    context,
                    http::Request::new(request.method, request.uri, request.headers, request.body),
                    UriSchemeResponder(responder),
                );
            });
        }
        let (opened, ready, started) = (gate.clone(), callback.clone(), running.clone());
        builder = builder.setup(move |app| {
            let handle: AppHandle = AppHandle::new(app.clone());
            let _ = started.set(handle.clone());
            window::listen(&handle);
            for handler in on_menu {
                menu::listen(&handle, handler);
            }
            let run = || -> std::result::Result<(), String> {
                if let Some(make) = make_menu {
                    handle.set_menu(make(&handle).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                }
                match setup {
                    Some(setup) => setup(&mut App { handle: handle.clone() }).map_err(|e| e.to_string()),
                    None => Ok(()),
                }
            };
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
            if let Err(e) = done.unwrap_or_else(|_| Err("it panicked".into())) {
                eprintln!("setup failed: {e}");
                std::process::exit(1);
            }
            opened.open();
            (ready.lock().unwrap_or_else(|e| e.into_inner()))(&handle, RunEvent::Ready);
        });
        let mut options = lwlaf::Options::parse(std::env::args().skip(1));
        // A development build has no pack appended yet: its files are the project's.
        let packed =
            std::env::current_exe().ok().and_then(|exe| lwlaf::pack::read_embedded(&exe).ok().flatten()).is_some();
        if cfg!(debug_assertions) && !packed {
            let _ = PROJECT.set(PathBuf::from(context.dir));
            options.source.get_or_insert_with(|| PathBuf::from(context.dir));
        }
        let code = builder.run_with(options).map_err(Error)?;
        if let Some(handle) = running.get() {
            (callback.lock().unwrap_or_else(|e| e.into_inner()))(handle, RunEvent::Exit);
        }
        match code {
            0 => Ok(()),
            code => std::process::exit(code),
        }
    }
}
