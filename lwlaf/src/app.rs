//! The backend side: commands the frontend calls (`lwlaf.invoke`), events both ways, the built-in `lwlaf:`
//! commands, and the handle the app's Rust code keeps. A *surface* carries messages to and from the frontend: the
//! webview's windows, or standard input and output when the app runs headless.
//!
//! Every call from a page carries its window's label and passes the capabilities ([`crate::acl`]) first: the
//! app's own commands always run, plugin commands (`plugin:<name>|<cmd>`) and built-ins (`lwlaf:<plugin>.<cmd>`)
//! need their permission. Tauri 2's names for its plugins (`plugin:dialog|open`, `plugin:clipboard-manager|
//! read_text`...) answer as the matching built-ins.

use crate::acl::{Acl, Scope};
use crate::assets::Assets;
use crate::pack::{Manifest, normalize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A backend command: JSON arguments in, a JSON result or an error message out. Runs on its own thread.
pub type Command = Arc<dyn Fn(Value, &App) -> Result<Value, String> + Send + Sync>;
pub type Listener = Arc<dyn Fn(Value, &App) + Send + Sync>;

/// What goes to the frontend.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Resolve {
        id: u64,
        ok: bool,
        value: Value,
    },
    Event {
        name: String,
        payload: Value,
    },
    Eval(String),
    /// The window's title.
    Title(String),
    Exit(i32),
}

impl Out {
    /// The same as JavaScript for a webview to run.
    pub fn script(&self) -> Option<String> {
        match self {
            Out::Resolve { id, ok, value } => Some(format!("window.lwlaf.__resolve({id},{ok},{value})")),
            Out::Event { name, payload } => {
                Some(format!("window.lwlaf.__event({},{payload})", Value::from(name.as_str())))
            }
            Out::Eval(js) => Some(js.clone()),
            Out::Title(_) | Out::Exit(_) => None,
        }
    }

    /// The same as one JSON line, for headless apps.
    pub fn line(&self) -> String {
        match self {
            Out::Resolve { id, ok, value } => json!({ "id": id, "ok": ok, "value": value }),
            Out::Event { name, payload } => json!({ "event": name, "payload": payload }),
            Out::Eval(js) => json!({ "eval": js }),
            Out::Title(title) => json!({ "title": title }),
            Out::Exit(code) => json!({ "exit": code }),
        }
        .to_string()
    }
}

/// Carries messages to the frontend.
pub trait Surface: Send + Sync {
    /// To every window.
    fn send(&self, out: Out);

    /// To the window labelled `label` only.
    fn send_to(&self, _label: &str, out: Out) {
        self.send(out)
    }

    /// Runs JavaScript in the page and returns its result as JSON text.
    fn eval(&self, _script: &str) -> Result<String, String> {
        Err("this app has no page".into())
    }

    /// A window operation: create, close, list, setTitle, handle, saveState, and the native ones
    /// ([`crate::native::window_op`]).
    fn window(&self, _label: &str, op: &str, _args: &Value) -> Result<Value, String> {
        Err(format!("this app has no windows (`{op}`)"))
    }
}

/// The script every page gets before its own.
pub const BRIDGE: &str = include_str!("bridge.js");

pub(crate) type Overlay = Arc<dyn Fn(&str, Option<Vec<u8>>) -> Option<Vec<u8>> + Send + Sync>;

/// A cheap, cloneable handle to the running app.
#[derive(Clone)]
pub struct App {
    surface: Arc<dyn Surface>,
    assets: Arc<Assets>,
    manifest: Arc<Manifest>,
    data: Arc<PathBuf>,
    commands: Arc<HashMap<String, Command>>,
    listeners: Arc<HashMap<String, Vec<Listener>>>,
    acl: Arc<Acl>,
    /// Paths the user picked in dialogs, added to the file scope (and whether each is a folder).
    granted: Arc<Mutex<Vec<(PathBuf, bool)>>>,
    /// The app's own command-line arguments (after `--`, or the ones the runtime does not take).
    args: Arc<Vec<String>>,
    hooks: Arc<crate::webview::Hooks>,
    states: Arc<crate::host::States>,
    /// Backend listeners added while the app runs: id, event, listener.
    heard: Arc<Mutex<Vec<(u32, String, Listener)>>>,
    next_heard: Arc<std::sync::atomic::AtomicU32>,
    overlay: Option<Overlay>,
    /// The page shield a webview set while the app runs; it replaces the builder's.
    shield: Arc<Mutex<Option<(crate::Filter, crate::Cosmetic)>>>,
    /// What each webview allows to be navigated to (`guard_navigation`).
    guards: Arc<Mutex<Vec<(String, NavigationGuard)>>>,
}

type NavigationGuard = Arc<dyn Fn(&str) -> bool + Send + Sync>;

impl App {
    /// Sets the page shield for every webview of the app, from now on (see [`crate::Builder::shield`]).
    /// Current limit: one shield for the whole app, the last set wins; a shield per webview needs the view in the host's filter.
    pub fn set_shield(
        &self,
        block: impl Fn(&str, &str, &str) -> bool + Send + Sync + 'static,
        cosmetic: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) {
        *self.shield.lock().unwrap_or_else(|e| e.into_inner()) = Some((Arc::new(block), Arc::new(cosmetic)));
    }

    pub(crate) fn shield(&self) -> Option<(crate::Filter, crate::Cosmetic)> {
        self.shield.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Asks `allow` before the webview `label` navigates to an address; false blocks it. Replaces an earlier guard of
    /// the same webview.
    pub fn guard_navigation(&self, label: &str, allow: impl Fn(&str) -> bool + Send + Sync + 'static) {
        let mut guards = self.guards.lock().unwrap_or_else(|e| e.into_inner());
        guards.retain(|(l, _)| l != label);
        guards.push((label.to_string(), Arc::new(allow)));
    }

    pub fn unguard_navigation(&self, label: &str) {
        self.guards.lock().unwrap_or_else(|e| e.into_inner()).retain(|(l, _)| l != label);
    }

    pub(crate) fn navigation_allowed(&self, label: &str, url: &str) -> bool {
        let guard = self
            .guards
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, g)| g.clone());
        guard.is_none_or(|guard| guard(url))
    }

    pub(crate) fn new(surface: Arc<dyn Surface>, assets: Assets, data: PathBuf, builder: &crate::Builder) -> App {
        let manifest = assets.manifest();
        let mut capabilities = manifest.capabilities.clone();
        capabilities.extend(builder.capabilities.iter().cloned());
        let mut acl = Acl::new(&capabilities, &manifest.permissions).unwrap_or_else(|e| {
            eprintln!("[lwlaf] {e}; the app runs with the core permissions only");
            Acl::new(&[], &[]).expect("empty capabilities read")
        });
        for (plugin, sets) in &builder.permission_sets {
            acl.add_sets(plugin, sets.clone());
        }
        let app = App {
            surface,
            assets: Arc::new(assets),
            manifest: Arc::new(manifest),
            data: Arc::new(data),
            commands: Arc::new(builder.commands.clone()),
            listeners: Arc::new(builder.listeners.clone()),
            acl: Arc::new(acl),
            granted: Arc::new(Mutex::new(Vec::new())),
            args: Arc::new(builder.args.clone()),
            hooks: Arc::new(builder.hooks.clone()),
            states: Arc::new(builder.states.clone()),
            heard: Arc::default(),
            next_heard: Arc::default(),
            overlay: builder.overlay.clone(),
            shield: Arc::default(),
            guards: Arc::default(),
        };
        crate::native::attach(&app);
        app
    }

    /// The value of type `T` the builder was given with `manage`; asking for one it never got is a bug.
    pub fn state<T: 'static>(&self) -> crate::State<'_, T> {
        self.try_state().unwrap_or_else(|| panic!("no managed state of type {}", std::any::type_name::<T>()))
    }

    pub fn try_state<T: 'static>(&self) -> Option<crate::State<'_, T>> {
        self.states.get(&std::any::TypeId::of::<T>()).and_then(|v| v.downcast_ref::<T>()).map(crate::State)
    }

    /// Listens in the backend, from now until [`App::unlisten`]: events the backend or a page emits, and native ones.
    pub fn listen(&self, event: &str, listener: impl Fn(Value, &App) + Send + Sync + 'static) -> u32 {
        let id = self.next_heard.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).push((id, event.to_string(), Arc::new(listener)));
        id
    }

    pub fn unlisten(&self, id: u32) {
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).retain(|(heard, ..)| *heard != id);
    }

    fn hear(&self, event: &str, payload: &Value) {
        // Called outside the lock, so a listener may listen, unlisten or emit.
        let listeners: Vec<Listener> = self
            .heard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, name, _)| name == event)
            .map(|(.., l)| l.clone())
            .collect();
        for listener in listeners {
            listener(payload.clone(), self);
        }
    }

    /// Whether the app keeps window `label` open although it was asked to close ([`crate::Builder::on_close_requested`]).
    pub(crate) fn keeps_open(&self, label: &str) -> bool {
        self.hooks.close.as_ref().is_some_and(|keep| keep(self, label))
    }

    /// Sends an event to every window (`lwlaf.listen(name, ...)`).
    pub fn emit(&self, name: &str, payload: impl serde::Serialize) {
        let payload = serde_json::to_value(payload).unwrap_or(Value::Null);
        self.hear(name, &payload);
        self.surface.send(Out::Event { name: name.into(), payload });
    }

    /// Sends an event to one window.
    pub fn emit_to(&self, label: &str, name: &str, payload: impl serde::Serialize) {
        let payload = serde_json::to_value(payload).unwrap_or(Value::Null);
        self.hear(name, &payload);
        self.surface.send_to(label, Out::Event { name: name.into(), payload });
    }

    /// Hands an event to the backend's listeners and then to every window: how native events (menus, tray,
    /// shortcuts, deep links, other instances) arrive.
    pub fn dispatch(&self, name: &str, payload: Value) {
        for listener in self.listeners.get(name).into_iter().flatten() {
            listener(payload.clone(), self);
        }
        if name == "lwlaf://quit" {
            self.exit(0);
        }
        self.emit(name, payload);
    }

    /// Runs JavaScript in the page.
    pub fn eval(&self, js: &str) {
        self.surface.send(Out::Eval(js.into()));
    }

    /// Runs JavaScript in the page and waits for its value.
    pub fn eval_result(&self, js: &str) -> Result<Value, String> {
        let text = self.surface.eval(js)?;
        serde_json::from_str(&text).map_err(|e| format!("the page returned unreadable data: {e}"))
    }

    pub fn set_title(&self, title: &str) {
        self.surface.send(Out::Title(title.into()));
    }

    pub fn exit(&self, code: i32) {
        self.surface.send(Out::Exit(code));
    }

    /// A file of the app (mods included).
    pub fn asset(&self, path: &str) -> Option<Vec<u8>> {
        let bundled = self.assets.read(path);
        match &self.overlay {
            Some(overlay) => overlay(path, bundled),
            None => bundled,
        }
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn config(&self) -> &Value {
        &self.manifest.config
    }

    /// The app's own folder for its data.
    pub fn data_dir(&self) -> &std::path::Path {
        &self.data
    }

    /// The app's own command-line arguments.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// A window operation by name (see [`Surface::window`]).
    pub fn window(&self, label: &str, op: &str, args: Value) -> Result<Value, String> {
        if op == "close" && self.keeps_open(label) {
            return Ok(Value::Null);
        }
        self.surface.window(label, op, &args)
    }

    /// Runs `js` in window `label` (`"window/child"` for a child webview) and hands its value to `callback` from
    /// another thread (wry's `evaluate_script_with_callback`).
    pub fn eval_with_callback(
        &self,
        label: &str,
        js: &str,
        callback: impl FnOnce(Result<Value, String>) + Send + 'static,
    ) {
        let (app, label, js) = (self.clone(), label.to_string(), js.to_string());
        std::thread::spawn(move || callback(app.window(&label, "eval", json!({ "script": js }))));
    }

    /// Loads an address (`app://localhost/...`, `https://...`, or a file of the app) into a window or child webview.
    pub fn load_url(&self, label: &str, url: &str) -> Result<(), String> {
        self.window(label, "loadUrl", json!({ "url": url })).map(|_| ())
    }

    pub fn load_html(&self, label: &str, html: &str) -> Result<(), String> {
        self.window(label, "loadHtml", json!({ "html": html })).map(|_| ())
    }

    pub fn reload(&self, label: &str) -> Result<(), String> {
        self.window(label, "reload", Value::Null).map(|_| ())
    }

    pub fn go_back(&self, label: &str) -> Result<(), String> {
        self.window(label, "back", Value::Null).map(|_| ())
    }

    pub fn go_forward(&self, label: &str) -> Result<(), String> {
        self.window(label, "forward", Value::Null).map(|_| ())
    }

    /// The address a window or child webview shows.
    pub fn url(&self, label: &str) -> Result<String, String> {
        self.window(label, "url", Value::Null).map(|v| v.as_str().unwrap_or("").to_string())
    }

    pub fn set_zoom(&self, label: &str, factor: f64) -> Result<(), String> {
        self.window(label, "setZoom", json!({ "factor": factor })).map(|_| ())
    }

    pub fn set_user_agent(&self, label: &str, agent: &str) -> Result<(), String> {
        self.window(label, "setUserAgent", json!({ "userAgent": agent })).map(|_| ())
    }

    pub fn set_background_color(&self, label: &str, color: &str) -> Result<(), String> {
        self.window(label, "setBackgroundColor", json!({ "color": color })).map(|_| ())
    }

    pub fn print(&self, label: &str) -> Result<(), String> {
        self.window(label, "print", Value::Null).map(|_| ())
    }

    /// Cookies of the webview: the persistent ones of the profile and the page's own (see [`webview`](crate::webview)).
    pub fn cookies(&self, label: &str) -> Result<Vec<Value>, String> {
        self.window(label, "cookies", Value::Null).map(|v| v.as_array().cloned().unwrap_or_default())
    }

    pub fn set_cookie(&self, label: &str, cookie: Value) -> Result<(), String> {
        self.window(label, "setCookie", cookie).map(|_| ())
    }

    pub fn delete_cookie(&self, label: &str, cookie: Value) -> Result<(), String> {
        self.window(label, "deleteCookie", cookie).map(|_| ())
    }

    pub fn clear_browsing_data(&self, label: &str) -> Result<(), String> {
        self.window(label, "clearBrowsingData", Value::Null).map(|_| ())
    }

    /// Opens the DevTools inspector of this run in the system's browser (needs `Builder::devtools(true)`).
    pub fn open_devtools(&self, label: &str) -> Result<(), String> {
        self.window(label, "openDevtools", Value::Null).map(|_| ())
    }

    /// Adds a webview inside a window at `bounds` (`x`, `y`, `width`, `height`, `url`, `visible`...): wry's `add_child`.
    /// It is addressed as `"window/label"` afterwards.
    pub fn create_webview(&self, window: &str, label: &str, mut options: Value) -> Result<String, String> {
        if !options.is_object() {
            options = json!({});
        }
        options["label"] = Value::from(label);
        self.window(window, "createWebview", options).map(|v| v.as_str().unwrap_or("").to_string())
    }

    /// Moves and resizes a child webview (wry's `set_bounds`).
    pub fn set_webview_bounds(&self, label: &str, x: i32, y: i32, width: u32, height: u32) -> Result<(), String> {
        self.window(label, "setBounds", json!({ "x": x, "y": y, "width": width, "height": height })).map(|_| ())
    }

    /// Opens a window: `options` as `lwlaf:window.create` takes them (`url`, `title`, `width`, `height`, `x`, `y`).
    pub fn create_window(&self, label: &str, options: Value) -> Result<(), String> {
        let mut options = if options.is_object() { options } else { json!({}) };
        options["label"] = Value::from(label);
        self.surface.window(label, "create", &options).map(|_| ())
    }

    pub fn close_window(&self, label: &str) -> Result<(), String> {
        self.surface.window(label, "close", &Value::Null).map(|_| ())
    }

    /// The native handle of window `label` (HWND, X11 window or NSWindow).
    pub fn window_handle(&self, label: &str) -> Result<crate::native::Handle, String> {
        let mut value = self.surface.window(label, "handle", &Value::Null);
        // `setup` runs beside the loop that records a new window's handle, so it may ask a moment too early.
        for _ in 0..50 {
            if !value.as_ref().is_err_and(|e| e.ends_with("is still opening")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            value = self.surface.window(label, "handle", &Value::Null);
        }
        let value = value?;
        value
            .as_u64()
            .map(|h| crate::native::Handle(h as usize))
            .ok_or_else(|| format!("the window `{label}` has no native handle yet"))
    }

    pub fn set_menu(&self, label: &str, items: Vec<crate::menu::MenuItem>) -> Result<(), String> {
        crate::menu::set(self, label, items)
    }

    pub fn popup_menu(&self, label: &str, items: Vec<crate::menu::MenuItem>) -> Result<Option<String>, String> {
        crate::menu::popup(self, label, items)
    }

    pub fn set_tray(&self, tray: crate::tray::Tray) -> Result<(), String> {
        crate::tray::set(self, tray)
    }

    /// Starts one of the manifest's sidecars; its output arrives as `lwlaf://process` events.
    pub fn spawn_sidecar(&self, name: &str, args: &[&str]) -> Result<u32, String> {
        crate::shell::spawn(
            crate::shell::sidecar(self, name)?,
            &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            None,
        )
    }

    /// Adds a path the user chose to the file scope of every window.
    pub fn grant_path(&self, path: &Path, folder: bool) {
        self.granted.lock().unwrap_or_else(|e| e.into_inner()).push((path.to_path_buf(), folder));
    }

    /// Whether window `label` may touch `path` through `lwlaf:fs.*`: inside its `fs` scope or picked by the user.
    pub fn fs_allowed(&self, label: &str, path: &Path) -> bool {
        self.in_scope(&self.acl.scope(label, "fs"), path)
    }

    fn in_scope(&self, scope: &Scope, path: &Path) -> bool {
        let granted = self
            .granted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(p, folder)| p == path || (*folder && path.starts_with(p)));
        granted || scope.allows_path(path, &self.data)
    }

    /// Takes one message from the main window (see [`App::message_from`]).
    pub fn message(&self, text: &str) {
        self.message_from("main", text)
    }

    /// Takes one message from window `label`: `{"id", "cmd", "args"}` calls a command, whose answer goes back to
    /// that window; `{"event", "payload"}` reaches the backend's listeners.
    pub fn message_from(&self, label: &str, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else { return };
        if let Some(text) = message.get("ipc").and_then(Value::as_str) {
            if let Some(handler) = self.hooks.ipc.clone() {
                let (app, label, text) = (self.clone(), label.to_string(), text.to_string());
                // A handler may open windows, which waits for the window loop, so it runs beside it.
                std::thread::spawn(move || handler(&app, &label, text));
            }
            return;
        }
        if let Some(event) = message.get("event").and_then(Value::as_str) {
            let payload = message.get("payload").cloned().unwrap_or(Value::Null);
            if crate::webview::internal(self, &self.hooks, label, event, &payload) {
                return;
            }
            let listeners: Vec<Listener> = self.listeners.get(event).cloned().unwrap_or_default();
            if !listeners.is_empty() || !self.heard.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                let (app, event) = (self.clone(), event.to_string());
                // Current limit: one thread per call; use a pool if apps make thousands of calls a second.
                std::thread::spawn(move || {
                    app.hear(&event, &payload);
                    for listener in listeners {
                        listener(payload.clone(), &app);
                    }
                });
            }
            return;
        }
        let (Some(id), Some(cmd)) =
            (message.get("id").and_then(Value::as_u64), message.get("cmd").and_then(Value::as_str))
        else {
            return;
        };
        let args = message.get("args").cloned().unwrap_or(Value::Null);
        let app = self.clone();
        let (cmd, label) = (cmd.to_string(), label.to_string());
        std::thread::spawn(move || {
            // A child webview ("window/child") has the permissions of its window; the answer goes back to the child.
            let result = app.call_as(Some(label.split('/').next().unwrap_or(&label)), &cmd, args);
            let (ok, value) = match result {
                Ok(value) => (true, value),
                Err(error) => (false, Value::from(error)),
            };
            app.surface.send_to(&label, Out::Resolve { id, ok, value });
        });
    }

    /// Runs a command by name as the main window would, permissions checked.
    pub fn call(&self, cmd: &str, args: Value) -> Result<Value, String> {
        self.call_as(Some("main"), cmd, args)
    }

    /// Runs a command for the backend itself: no permission or scope applies.
    pub fn call_backend(&self, cmd: &str, args: Value) -> Result<Value, String> {
        self.call_as(None, cmd, args)
    }

    /// Runs a command as window `label` would (`None`: the backend, unchecked).
    pub fn call_as(&self, label: Option<&str>, cmd: &str, args: Value) -> Result<Value, String> {
        if let Some(command) = self.commands.get(cmd) {
            if let Some(label) = label {
                match cmd.strip_prefix("plugin:").and_then(|c| c.split_once('|')) {
                    Some((plugin, name)) => drop(self.acl.check(label, plugin, name)?),
                    None if !self.acl.covers(label) => {
                        return Err(format!("the window `{label}` may not call the app's commands"));
                    }
                    None => {}
                }
            }
            return crate::host::as_caller(label.unwrap_or("main"), || command(args, self));
        }
        let builtin = match cmd.strip_prefix("plugin:").and_then(|c| c.split_once('|')) {
            Some((plugin, name)) => tauri_name(plugin, name).ok_or_else(|| format!("there is no command `{cmd}`"))?,
            None => cmd.to_string(),
        };
        let (plugin, name) = builtin
            .strip_prefix("lwlaf:")
            .and_then(|c| c.split_once('.'))
            .ok_or_else(|| format!("there is no command `{cmd}`"))?;
        let scope = match label {
            Some(label) => Some(self.acl.check(label, plugin, name)?),
            None => None,
        };
        self.builtin(label, scope.as_ref(), plugin, name, &args)
    }

    fn builtin(
        &self,
        label: Option<&str>,
        scope: Option<&Scope>,
        plugin: &str,
        cmd: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).ok_or_else(|| format!("`{key}` is missing"));
        let here = label.unwrap_or("main");
        match (plugin, cmd) {
            ("app", "info") => Ok(
                json!({ "id": self.manifest.id, "name": self.manifest.name, "version": self.manifest.version, "config": self.manifest.config }),
            ),
            ("app", "version") => Ok(Value::from(self.manifest.version.clone())),
            ("app", "name") => Ok(Value::from(self.manifest.name.clone())),
            ("app", "exit") | ("process", "exit") => {
                self.exit(args.get("code").and_then(Value::as_i64).unwrap_or(0) as i32);
                Ok(Value::Null)
            }
            ("process", "relaunch") | ("process", "restart") => {
                crate::shell::relaunch()?;
                self.exit(0);
                Ok(Value::Null)
            }
            ("asset", "read") => {
                let bytes = self.asset(text("path")?).ok_or("no such file in the app")?;
                Ok(match String::from_utf8(bytes) {
                    Ok(text) => json!({ "text": text }),
                    Err(e) => json!({ "base64": extras::encoding::base64(e.as_bytes()) }),
                })
            }
            ("event", "emit") => {
                self.dispatch(text("event")?, args.get("payload").cloned().unwrap_or(Value::Null));
                Ok(Value::Null)
            }
            ("event", "emitTo") => {
                self.emit_to(
                    text("target").or_else(|_| text("label"))?,
                    text("event")?,
                    args.get("payload").cloned().unwrap_or(Value::Null),
                );
                Ok(Value::Null)
            }
            ("window", op) => {
                let target = args.get("label").and_then(Value::as_str).unwrap_or(here).to_string();
                match op {
                    "current" | "label" => Ok(Value::from(here)),
                    _ => self.window(&target, op, window_args(args)),
                }
            }
            ("webview", op) => {
                let mut args = args.clone();
                if let Some(options) = args.get("options").and_then(Value::as_object).cloned() {
                    for (k, v) in options {
                        args.as_object_mut().map(|a| a.entry(k).or_insert(v));
                    }
                }
                let op = match op {
                    "create" | "createWebview" => "createWebview",
                    "webviewClose" => "close",
                    "webviewHide" => "hide",
                    "webviewShow" => "show",
                    "webviewPosition" => "position",
                    "webviewSize" => "size",
                    "setWebviewSize" => "setSize",
                    "setWebviewPosition" => "setPosition",
                    "setWebviewFocus" => "focus",
                    "setWebviewZoom" => "setZoom",
                    "setWebviewAutoResize" => "noop",
                    "getAllWebviews" => "webviews",
                    other => other,
                };
                let target = if op == "createWebview" {
                    args.get("window").or(args.get("windowLabel")).and_then(Value::as_str).unwrap_or(here)
                } else {
                    args.get("label").and_then(Value::as_str).unwrap_or(here)
                }
                .to_string();
                self.surface.window(&target, op, &window_args(&args))
            }
            ("windowState", "save") => self.surface.window(here, "saveState", args),
            ("windowState", "restore") => {
                self.surface.window(args.get("label").and_then(Value::as_str).unwrap_or(here), "restoreState", args)
            }
            ("menu", cmd) => crate::menu::call(self, here, cmd, args),
            ("tray", cmd) => crate::tray::call(self, cmd, args),
            ("dialog", cmd) => crate::dialog::call(self, cmd, args),
            ("notification", cmd) => crate::notify::call(cmd, args),
            ("clipboard", cmd) => crate::clipboard::call(cmd, args),
            ("shortcut", cmd) => crate::shortcut::call(cmd, args),
            ("shell", cmd) => crate::shell::call(self, label, scope, cmd, args),
            ("updater", cmd) => crate::update::call(self, cmd, args),
            ("cli", "matches") => crate::lifecycle::matches(&self.manifest.cli, &self.args),
            ("cli", "args") => Ok(Value::from(self.args.to_vec())),
            ("deepLink", "getCurrent") => {
                let links = crate::lifecycle::links(&self.args, &self.manifest.deep_links);
                Ok(if links.is_empty() { Value::Null } else { Value::from(links) })
            }
            ("deepLink", "register") => {
                let scheme = text("scheme")?;
                if label.is_some() && !self.manifest.deep_links.iter().any(|s| s == scheme) {
                    return Err(format!("`{scheme}` is not among the manifest's deep_links"));
                }
                crate::lifecycle::register_scheme(&self.manifest.id, &self.manifest.name, scheme).map(|_| Value::Null)
            }
            ("fs", cmd) => self.fs(label, scope, cmd, args),
            // HTTPS to public hosts through Cascade's network stack, with its address checks.
            ("net", "fetch") => {
                let url = text("url")?;
                if let Some(scope) = scope.filter(|s| !s.allow.is_empty()) {
                    let fits = |entries: &[Value]| {
                        entries
                            .iter()
                            .filter_map(|e| e.as_str().or(e.get("url").and_then(Value::as_str)))
                            .any(|p| crate::acl::glob(p, url))
                    };
                    if fits(&scope.deny) || !fits(&scope.allow) {
                        return Err(format!("{url} is outside the app's net scope"));
                    }
                }
                let method = args.get("method").and_then(Value::as_str).unwrap_or("GET").to_ascii_uppercase();
                let headers: Vec<(String, String)> = args
                    .get("headers")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                    .collect();
                let (status, kind, bytes) = http(
                    &method,
                    url,
                    &headers,
                    args.get("body").and_then(Value::as_str).map(str::to_string),
                    16 << 20,
                )?;
                Ok(match String::from_utf8(bytes) {
                    Ok(text) => json!({ "status": status, "contentType": kind, "text": text }),
                    Err(e) => {
                        json!({ "status": status, "contentType": kind, "base64": extras::encoding::base64(e.as_bytes()) })
                    }
                })
            }
            ("env", "get") => Ok(std::env::var(text("name")?).map(Value::from).unwrap_or(Value::Null)),
            _ => Err(format!("there is no command `lwlaf:{plugin}.{cmd}`")),
        }
    }

    /// A path for `lwlaf:fs.*`: relative paths are in the app's data folder (as they always were); absolute ones
    /// must be inside the window's scope or picked by the user. `..` is never taken.
    fn fs_path(&self, scope: Option<&Scope>, path: &str) -> Result<PathBuf, String> {
        let given = Path::new(path);
        if !given.is_absolute() {
            return Ok(self.data.join(normalize(path).ok_or("the path leaves the app's folder")?));
        }
        if given.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err("the path may not hold `..`".into());
        }
        match scope {
            Some(scope) if !self.in_scope(scope, given) => Err(format!("{path} is outside the app's file scope")),
            _ => Ok(given.to_path_buf()),
        }
    }

    fn fs(&self, _label: Option<&str>, scope: Option<&Scope>, cmd: &str, args: &Value) -> Result<Value, String> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).ok_or_else(|| format!("`{key}` is missing"));
        let path = |key: &str| self.fs_path(scope, text(key)?);
        let io = |e: std::io::Error| e.to_string();
        let parent = |p: &Path| p.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(io);
        match cmd {
            "readText" | "readTextFile" => std::fs::read_to_string(path("path")?).map(Value::from).map_err(io),
            "writeText" | "writeTextFile" => {
                let p = path("path")?;
                parent(&p)?;
                std::fs::write(p, text("text").or_else(|_| text("data"))?).map(|_| Value::Null).map_err(io)
            }
            "readFile" => std::fs::read(path("path")?).map(|b| Value::from(extras::encoding::base64(&b))).map_err(io),
            "writeFile" => {
                let p = path("path")?;
                parent(&p)?;
                let bytes = extras::encoding::base64_decode(text("base64")?).map_err(|e| e.to_string())?;
                std::fs::write(p, bytes).map(|_| Value::Null).map_err(io)
            }
            "list" | "readDir" => {
                let folder = match args.get("path").and_then(Value::as_str) {
                    Some(_) => path("path")?,
                    None => self.data.to_path_buf(),
                };
                let mut names: Vec<String> = std::fs::read_dir(folder)
                    .map_err(io)?
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                Ok(Value::from(names))
            }
            "exists" => Ok(Value::from(path("path")?.exists())),
            "mkdir" => std::fs::create_dir_all(path("path")?).map(|_| Value::Null).map_err(io),
            "remove" => {
                let p = path("path")?;
                if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
                    .map(|_| Value::Null)
                    .map_err(io)
            }
            "rename" => {
                std::fs::rename(path("from").or_else(|_| path("oldPath"))?, path("to").or_else(|_| path("newPath"))?)
                    .map(|_| Value::Null)
                    .map_err(io)
            }
            "stat" => {
                let meta = std::fs::metadata(path("path")?).map_err(io)?;
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64);
                Ok(
                    json!({ "size": meta.len(), "isFile": meta.is_file(), "isDirectory": meta.is_dir(), "mtime": modified }),
                )
            }
            _ => Err(format!("there is no command `lwlaf:fs.{cmd}`")),
        }
    }
}

/// Tauri 2 passes window values as `{value: {type, data: {...}}}` or `{value}`; the window built-ins take flat
/// fields.
fn window_args(args: &Value) -> Value {
    let mut out = args.as_object().cloned().unwrap_or_default();
    // `@tauri-apps/api` sends sizes and places as `{"Logical": {..}}` or `{"Physical": {..}}`.
    for unit in ["Logical", "Physical"] {
        if let Some(inner) = args.get("value").and_then(|v| v.get(unit)).and_then(Value::as_object) {
            out.extend(inner.iter().map(|(k, v)| (k.clone(), v.clone())));
            out.insert("type".into(), Value::from(unit));
            return Value::Object(out);
        }
    }
    match args.get("value") {
        Some(Value::Object(v)) => {
            for (k, x) in v.get("data").and_then(Value::as_object).unwrap_or(v) {
                out.entry(k.clone()).or_insert(x.clone());
            }
        }
        Some(Value::String(s)) => {
            out.entry("title").or_insert(Value::from(s.clone()));
        }
        Some(Value::Bool(b)) => {
            out.entry("on").or_insert(Value::from(*b));
        }
        _ => {}
    }
    Value::Object(out)
}

/// The built-in a Tauri plugin command name stands for: `plugin:clipboard-manager|read_text` is
/// `lwlaf:clipboard.readText`.
fn tauri_name(plugin: &str, name: &str) -> Option<String> {
    let plugin = match plugin {
        "clipboard-manager" => "clipboard",
        "global-shortcut" => "shortcut",
        "deep-link" => "deepLink",
        "opener" if matches!(name, "open_url" | "open_path") => return Some("lwlaf:shell.open".into()),
        "window-state" => "windowState",
        "app" | "window" | "webview" | "event" | "menu" | "tray" | "dialog" | "notification" | "shell" | "fs"
        | "process" | "cli" | "updater" | "http" => plugin,
        _ => return None,
    };
    let mut camel = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else {
            camel.push(if upper { c.to_ascii_uppercase() } else { c });
            upper = false;
        }
    }
    let camel = match (plugin, camel.as_str()) {
        ("cli", "cliMatches") => "matches".into(),
        ("shell", "stdinWrite") => "write".into(),
        ("http", "fetch") => return Some("lwlaf:net.fetch".into()),
        ("app", "getVersion") => "version".into(),
        ("app", "getName") => "name".into(),
        ("window", "setFocus") => "focus".into(),
        ("window", "getAllWindows") => "list".into(),
        ("window", "setCursorIcon") => "setCursor".into(),
        ("window", n) if n.starts_with("inner") || n.starts_with("outer") => {
            n.trim_start_matches("inner").trim_start_matches("outer").to_ascii_lowercase()
        }
        _ => camel,
    };
    Some(format!("lwlaf:{plugin}.{camel}"))
}

/// One HTTPS request to a public host through Cascade's network stack: (status, content type, body), the body
/// at most `limit` bytes.
pub fn http(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<String>,
    limit: usize,
) -> Result<(u16, String, Vec<u8>), String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async move {
        let method = netwrd::compat::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut request = netwrd::client(netwrd::Destination::Public).request(method, url);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let Some(body) = body {
            request = request.body(body);
        }
        let mut response = request.send().await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let kind = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let mut bytes = Vec::new();
        while let Some(piece) = response.chunk().await.map_err(|e| e.to_string())? {
            if bytes.len() + piece.len() > limit {
                return Err(format!("the response is larger than {} MB", limit >> 20));
            }
            bytes.extend_from_slice(&piece);
        }
        Ok((status, kind, bytes))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::{Builder as PackBuilder, Layers, Pack};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Out>>);

    impl Surface for Recorder {
        fn send(&self, out: Out) {
            self.0.lock().unwrap().push(out);
        }
    }

    fn app(permissions: &[&str], data: PathBuf) -> (App, Arc<Recorder>) {
        let mut pack = PackBuilder::new(Manifest {
            id: "t".into(),
            version: "1".into(),
            permissions: permissions.iter().map(|p| p.to_string()).collect(),
            ..Default::default()
        });
        pack.add("index.html", b"<p>hi</p>".to_vec()).unwrap();
        let assets = Assets::Packed(Layers::new(Pack::from_bytes(pack.build()).unwrap()));
        let builder = crate::Builder::new()
            .command("add", |args, _| Ok(json!(args[0].as_f64().unwrap_or(0.0) + args[1].as_f64().unwrap_or(0.0))))
            .on("ping", |payload, app| app.emit("pong", payload));
        let recorder = Arc::new(Recorder::default());
        (App::new(recorder.clone(), assets, data, &builder), recorder)
    }

    fn wait(recorder: &Recorder, count: usize) -> Vec<Out> {
        for _ in 0..500 {
            if recorder.0.lock().unwrap().len() >= count {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        recorder.0.lock().unwrap().clone()
    }

    #[test]
    fn commands_and_events_go_both_ways() {
        let dir = extras::tmp::tempdir().unwrap();
        let (app, recorder) = app(&[], dir.path().into());
        app.message(r#"{"id":7,"cmd":"add","args":[2,40]}"#);
        app.message(r#"{"event":"ping","payload":{"n":1}}"#);
        app.message("not json");
        let out = wait(&recorder, 2);
        assert!(out.contains(&Out::Resolve { id: 7, ok: true, value: json!(42.0) }));
        assert!(out.contains(&Out::Event { name: "pong".into(), payload: json!({ "n": 1 }) }));
        assert_eq!(
            Out::Resolve { id: 1, ok: false, value: json!("no") }.script().unwrap(),
            r#"window.lwlaf.__resolve(1,false,"no")"#
        );
        assert_eq!(
            app.call("lwlaf:asset.read", json!({ "path": "index.html" })).unwrap(),
            json!({ "text": "<p>hi</p>" })
        );
        assert!(app.call("nothing", Value::Null).is_err());
    }

    #[test]
    fn built_ins_need_their_permission_and_stay_in_the_data_folder() {
        let dir = extras::tmp::tempdir().unwrap();
        let (denied, _) = app(&[], dir.path().into());
        assert!(
            denied
                .call("lwlaf:fs.writeText", json!({ "path": "a.txt", "text": "x" }))
                .unwrap_err()
                .contains("permission")
        );
        assert!(denied.call("lwlaf:env.get", json!({ "name": "HOME" })).is_err());
        assert!(
            denied.call("lwlaf:net.fetch", json!({ "url": "https://example.com" })).unwrap_err().contains("permission")
        );
        // With the permission, the network stack's own checks still apply: no plain HTTP to private addresses.
        let (online, _) = app(&["net"], dir.path().into());
        assert!(online.call("lwlaf:net.fetch", json!({ "url": "http://127.0.0.1:1/" })).is_err());
        let (allowed, _) = app(&["fs"], dir.path().into());
        allowed.call("lwlaf:fs.writeText", json!({ "path": "notes/a.txt", "text": "x" })).unwrap();
        assert_eq!(allowed.call("lwlaf:fs.readText", json!({ "path": "notes/a.txt" })).unwrap(), json!("x"));
        assert_eq!(allowed.call("lwlaf:fs.list", json!({})).unwrap(), json!(["notes"]));
        assert!(allowed.call("lwlaf:fs.readText", json!({ "path": "../../etc/passwd" })).is_err());
    }
}
