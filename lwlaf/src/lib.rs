//! LwLaF, the Cascade application framework. An app is a prebuilt runtime plus a *pack* of its frontend, scripts
//! and manifest ([`pack`]); a new version is a new pack or a small mod holding what changed, so nothing is
//! recompiled. The backend registers commands and events ([`app`]); the frontend reaches them through `lwlaf`, or
//! the Tauri and Electron names it also answers to. Files are served in-process as `app://localhost/...`
//! ([`assets`]). Brought over from LiteView (by the same author) without its rendering engine: windows show pages drawn by
//! the system webview in Nrl's native window ([`window`]), and apps run headless without either.
//!
//! ```no_run
//! lwlaf::Builder::new()
//!     .command("greet", |args, _app| Ok(serde_json::json!(format!("Hello, {}!", args["name"].as_str().unwrap_or("you")))))
//!     .run();
//! ```
#![allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::large_enum_variant,
    clippy::new_ret_no_self,
    clippy::needless_return
)]

pub use lwlaf_packager::acl;
pub mod app;
pub mod assets;
pub use lwlaf_packager::bundle;
pub mod clipboard;
pub mod dialog;
mod ffi;
pub mod host;
pub mod lifecycle;
pub mod menu;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub mod mobile;
pub mod native;
pub mod notify;
pub use lwlaf_packager::pack;
/// Reading a Tauri project as it is.
pub use lwlaf_packager::tauri;
pub mod plugin;
pub mod shell;
pub mod shortcut;
pub mod smear;
pub mod tray;
pub mod update;
pub mod webview;
#[cfg(any(unix, windows))]
pub mod window;
pub use host::State;

pub use app::{App, BRIDGE, Out, Surface};
pub use menu::MenuItem;
pub use plugin::Plugin;
pub use serde_json::{Value, json};
pub use tray::Tray;
pub use webview::{Download, NewWindow, PageLoad, Request, Responder, Response};

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

/// The command-line options every LwLaF runtime takes.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Options {
    pub headless: bool,
    pub source: Option<PathBuf>,
    pub info: bool,
    pub quiet: bool,
    pub help: bool,
    /// What follows `--`, for the app itself.
    pub args: Vec<String>,
}

impl Options {
    pub const HELP: &str = "options: --headless  --pack <file>  --dir <folder>  --info  --quiet  -- <app arguments>";

    pub fn parse(mut words: impl Iterator<Item = String>) -> Options {
        let mut options = Options::default();
        while let Some(word) = words.next() {
            match word.as_str() {
                "--headless" => options.headless = true,
                "--pack" | "--dir" => options.source = words.next().map(PathBuf::from),
                "--info" => options.info = true,
                "--quiet" => options.quiet = true,
                "--help" | "-h" => options.help = true,
                "--" => {
                    options.args.extend(words);
                    break;
                }
                other => options.args.push(other.to_string()),
            }
        }
        options
    }
}

#[derive(Default)]
pub struct Builder {
    pub(crate) commands: HashMap<String, app::Command>,
    pub(crate) listeners: HashMap<String, Vec<app::Listener>>,
    setup: Option<Box<dyn FnOnce(&App) + Send>>,
    source: Option<PathBuf>,
    pub(crate) protocols: HashMap<String, SchemeHandler>,
    pub(crate) full_protocols: HashMap<String, webview::Protocol>,
    pub(crate) scripts: Vec<String>,
    pub(crate) navigation: Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>,
    pub(crate) page_load: Option<Arc<dyn Fn(&App, &str, u16) + Send + Sync>>,
    pub(crate) devtools: bool,
    pub(crate) capabilities: Vec<Value>,
    pub(crate) permission_sets: HashMap<String, HashMap<String, Vec<String>>>,
    pub(crate) args: Vec<String>,
    plugin_setups: Vec<Box<dyn FnOnce(&App) + Send>>,
    menu: Option<Vec<MenuItem>>,
    tray: Option<Tray>,
    shortcuts: Vec<String>,
    single_instance: Option<SingleInstance>,
    deep_links: Vec<String>,
    pub(crate) window_state: bool,
    pub(crate) windows: Vec<Value>,
    pub(crate) hooks: webview::Hooks,
    pub(crate) states: host::States,
    pub(crate) overlay: Option<app::Overlay>,
    pub(crate) smear: Option<smear::SmearHost>,
    pub(crate) filter: Option<Filter>,
    pub(crate) cosmetic: Option<Cosmetic>,
}

pub(crate) type Cosmetic = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub(crate) type Filter = Arc<dyn Fn(&str, &str, &str) -> bool + Send + Sync>;

pub(crate) type SchemeHandler = Arc<dyn Fn(&str) -> Option<(String, Vec<u8>)> + Send + Sync>;

type SingleInstance = Arc<dyn Fn(&App, Vec<String>, String) + Send + Sync>;

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets the backend replace or add the app's files: `overlay(path, bundled)` is what the page gets for `path`.
    pub fn overlay(
        mut self,
        overlay: impl Fn(&str, Option<Vec<u8>>) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        self.overlay = Some(Arc::new(overlay));
        self
    }

    pub fn smear(mut self, host: smear::SmearHost) -> Self {
        self.overlay = Some(smear::overlay(host.clone(), self.overlay.take()));
        self.smear = Some(host);
        self
    }

    /// Keeps a value for the life of the app; commands read it with [`App::state`].
    pub fn manage<T: Send + Sync + 'static>(mut self, value: T) -> Self {
        self.states.insert(std::any::TypeId::of::<T>(), Arc::new(value));
        self
    }

    /// `Builder::nest(prefix, app)` runs another app's builder setup inside this one. Its commands are registered as `prefix/name`, so equal names do not collide; its state, protocols, listeners and setups are added; its overlay serves only paths under `apps/prefix/`. The compat crate reaches it through `tauri::Builder::extend`, which hands the LwLaF builder to a function before the app runs.
    pub fn nest(mut self, prefix: &str, app: impl FnOnce(Builder) -> Builder) -> Self {
        let inner = app(Builder::new());
        self.commands.extend(inner.commands.into_iter().map(|(name, command)| (format!("{prefix}/{name}"), command)));
        self.protocols.extend(inner.protocols);
        self.full_protocols.extend(inner.full_protocols);
        for (event, listeners) in inner.listeners {
            self.listeners.entry(event).or_default().extend(listeners);
        }
        self.states.extend(inner.states);
        self.plugin_setups.extend(inner.plugin_setups);
        self.plugin_setups.extend(inner.setup);
        if let Some(own) = inner.overlay {
            let root = format!("apps/{prefix}/");
            let rest = self.overlay.take();
            self.overlay = Some(Arc::new(move |path: &str, bundled: Option<Vec<u8>>| match path.strip_prefix(&root) {
                Some(path) => own(path, bundled),
                None => match &rest {
                    Some(rest) => rest(path, bundled),
                    None => bundled,
                },
            }));
        }
        self
    }

    /// A command the frontend calls as `lwlaf.invoke(name, args)`.
    pub fn command(
        mut self,
        name: &str,
        command: impl Fn(Value, &App) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        self.commands.insert(name.to_string(), Arc::new(command));
        self
    }

    /// A command with typed arguments and result.
    pub fn typed_command<A: serde::de::DeserializeOwned, R: serde::Serialize>(
        self,
        name: &str,
        command: impl Fn(A, &App) -> Result<R, String> + Send + Sync + 'static,
    ) -> Self {
        self.command(name, move |value, app| {
            let args = serde_json::from_value(value).map_err(|e| format!("the arguments do not fit: {e}"))?;
            serde_json::to_value(command(args, app)?).map_err(|e| e.to_string())
        })
    }

    /// Answers `lwlaf.emit(event, payload)` from the frontend.
    pub fn on(mut self, event: &str, listener: impl Fn(Value, &App) + Send + Sync + 'static) -> Self {
        self.listeners.entry(event.to_string()).or_default().push(Arc::new(listener));
        self
    }

    /// Asked before a window closes; returning true keeps it open (hide it there to live on in the tray). `destroy`
    /// is not asked.
    /// Current limit: a click on the title bar's close button is caught on Windows only, until nrl reports close requests.
    pub fn on_close_requested(mut self, keep: impl Fn(&App, &str) -> bool + Send + Sync + 'static) -> Self {
        self.hooks.close = Some(Arc::new(keep));
        self
    }

    /// Runs once, when the app is ready.
    pub fn setup(mut self, setup: impl FnOnce(&App) + Send + 'static) -> Self {
        self.setup = Some(Box::new(setup));
        self
    }

    /// A custom scheme (`name://...`) answered from Rust: the rest of the address in, (MIME type, body) out; `None`
    /// answers 404. `app` is taken by the app's own files.
    pub fn protocol(
        mut self,
        name: &str,
        handler: impl Fn(&str) -> Option<(String, Vec<u8>)> + Send + Sync + 'static,
    ) -> Self {
        self.protocols.insert(name.to_string(), Arc::new(handler));
        self
    }

    /// A custom scheme answered with whole requests and responses (wry's `with_custom_protocol`); see
    /// [`webview::scheme`] for what the host passes on today.
    pub fn protocol_with(mut self, name: &str, handler: impl Fn(Request) -> Response + Send + Sync + 'static) -> Self {
        let protocol: webview::Protocol = Arc::new(move |request, responder| responder.respond(handler(request)));
        self.full_protocols.insert(name.to_string(), protocol);
        self
    }

    /// A custom scheme that answers later, from any thread (wry's `with_asynchronous_custom_protocol`).
    pub fn protocol_async(mut self, name: &str, handler: impl Fn(Request, Responder) + Send + Sync + 'static) -> Self {
        self.full_protocols.insert(name.to_string(), Arc::new(handler));
        self
    }

    /// `window.ipc.postMessage(text)` from any page: the app, the window's label, the text.
    pub fn ipc_handler(mut self, handler: impl Fn(&App, &str, String) + Send + Sync + 'static) -> Self {
        self.hooks.ipc = Some(Arc::new(handler));
        self
    }

    /// `window.open` and `target=_blank` links: the app, the window's label, the address.
    pub fn on_new_window(mut self, handler: impl Fn(&App, &str, &str) -> NewWindow + Send + Sync + 'static) -> Self {
        self.hooks.new_window = Some(Arc::new(handler));
        self
    }

    /// Downloads the page starts (links with `download`): [`Download::Requested`] may set the destination or
    /// return false to cancel, [`Download::Finished`] says how it ended.
    pub fn on_download(mut self, handler: impl Fn(&App, Download) -> bool + Send + Sync + 'static) -> Self {
        self.hooks.download = Some(Arc::new(handler));
        self
    }

    /// A page started or finished loading in a window: the app, the window's label, which, the address.
    pub fn on_page_load_event(mut self, handler: impl Fn(&App, &str, PageLoad, &str) + Send + Sync + 'static) -> Self {
        self.hooks.page_load = Some(Arc::new(handler));
        self
    }

    pub fn user_agent(mut self, agent: &str) -> Self {
        self.hooks.user_agent = Some(agent.to_string());
        self
    }

    /// A colour behind every page (`"#202020"`, `"red"`, `"rgba(0,0,0,.5)"`).
    pub fn background_color(mut self, color: &str) -> Self {
        self.hooks.background = Some(color.to_string());
        self
    }

    /// Where cookies, storage and caches live, instead of the app's `webview` folder.
    pub fn data_directory(mut self, path: impl Into<PathBuf>) -> Self {
        self.hooks.data_directory = Some(path.into());
        self
    }

    /// Sends every request through a proxy (`http://host:port`, `socks5://host:port`, `socks5h://host:port`).
    pub fn proxy(mut self, proxy: &str) -> Self {
        self.hooks.proxy = Some(proxy.to_string());
        self
    }

    /// A command-line switch for the system webview (`--autoplay-policy=no-user-gesture-required`).
    pub fn webview_arg(mut self, arg: &str) -> Self {
        self.hooks.args.push(arg.to_string());
        self
    }

    /// Keeps nothing between runs.
    pub fn incognito(mut self, on: bool) -> Self {
        self.hooks.incognito = on;
        self
    }

    /// JavaScript every page runs before its own, after the lwlaf bridge.
    pub fn init_script(mut self, script: &str) -> Self {
        self.scripts.push(script.to_string());
        self
    }

    /// Decides which addresses the window may load (pages and their requests); false blocks it. The app's own
    /// `app://` files are always allowed.
    pub fn navigation(mut self, allow: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        self.navigation = Some(Arc::new(allow));
        self
    }

    /// A page shield. Every request of every page, frame and worker is asked about as (address, page origin, Fetch
    /// destination); true blocks it. `cosmetic` answers the shield script's own addresses with element-hiding CSS.
    pub fn shield(
        mut self,
        block: impl Fn(&str, &str, &str) -> bool + Send + Sync + 'static,
        cosmetic: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.filter = Some(Arc::new(block));
        self.cosmetic = Some(Arc::new(cosmetic));
        self
    }

    /// Called when a page in the window finishes loading, with its address and HTTP status.
    pub fn on_page_load(mut self, handler: impl Fn(&App, &str, u16) + Send + Sync + 'static) -> Self {
        self.page_load = Some(Arc::new(handler));
        self
    }

    pub fn extensions(mut self, folder: impl Into<PathBuf>) -> Self {
        self.hooks.extensions = Some(folder.into());
        self
    }

    /// Serves Chromium's DevTools for the window on 127.0.0.1 (the port is written to `DevToolsActivePort` in the
    /// app's webview profile) and prints the page's console to standard error.
    pub fn devtools(mut self, on: bool) -> Self {
        self.devtools = on;
        self
    }

    /// Serves the app from a folder or a pack file instead of the appended pack.
    pub fn source(mut self, path: impl Into<PathBuf>) -> Self {
        self.source = Some(path.into());
        self
    }

    /// A capability beside the manifest's ([`acl`]), such as
    /// `json!({"identifier": "main", "windows": ["main"], "permissions": ["dialog:default"]})`.
    pub fn capability(mut self, capability: Value) -> Self {
        self.capabilities.push(capability);
        self
    }

    /// Takes a plugin's commands (`plugin:<name>|<cmd>`), listeners, permission sets, scripts and setup.
    pub fn plugin(mut self, plugin: Plugin) -> Self {
        for (name, command) in plugin.commands {
            self.commands.insert(format!("plugin:{}|{name}", plugin.name), command);
        }
        for (event, listener) in plugin.listeners {
            self.listeners.entry(event).or_default().push(listener);
        }
        self.scripts.extend(plugin.scripts);
        self.permission_sets.entry(plugin.name).or_default().extend(plugin.sets);
        self.plugin_setups.extend(plugin.setup);
        self
    }

    /// The app menu of the main window (the screen's menu bar on macOS); clicks arrive as `lwlaf://menu`.
    pub fn menu(mut self, items: Vec<MenuItem>) -> Self {
        self.menu = Some(items);
        self
    }

    /// A tray icon with its menu; clicks arrive as `lwlaf://tray`.
    pub fn tray(mut self, tray: Tray) -> Self {
        self.tray = Some(tray);
        self
    }

    /// A global shortcut registered at start; presses arrive as `lwlaf://shortcut`.
    pub fn global_shortcut(mut self, shortcut: &str) -> Self {
        self.shortcuts.push(shortcut.to_string());
        self
    }

    /// Keeps one instance running: a later start hands its arguments and folder to `on` (and to the frontend as
    /// `lwlaf://single-instance`), focuses the main window, and ends.
    pub fn single_instance(mut self, on: impl Fn(&App, Vec<String>, String) + Send + Sync + 'static) -> Self {
        self.single_instance = Some(Arc::new(on));
        self
    }

    /// A URL scheme that opens the app; links arrive as `deep-link://new-url` (with single instance, a link
    /// opened while the app runs reaches the running one).
    pub fn deep_link(mut self, scheme: &str) -> Self {
        self.deep_links.push(scheme.to_string());
        self
    }

    /// Keeps each window's place and size between runs.
    pub fn window_state(mut self, on: bool) -> Self {
        self.window_state = on;
        self
    }

    /// Another window opened at start: `{label, url, title, width, height, x, y}`.
    pub fn window(mut self, options: Value) -> Self {
        self.windows.push(options);
        self
    }

    /// Reads the command line, loads the app and runs it; exits with its code.
    pub fn run(self) -> ! {
        let code = self.run_with(Options::parse(std::env::args().skip(1))).unwrap_or_else(|e| {
            eprintln!("lwlaf: {e}");
            1
        });
        std::process::exit(code)
    }

    pub fn run_with(mut self, options: Options) -> Result<i32, String> {
        if options.help {
            println!("{}", Options::HELP);
            return Ok(0);
        }
        let quiet = options.quiet;
        let log = move |message: &str| {
            if !quiet {
                eprintln!("[lwlaf] {message}");
            }
        };
        let (base, install) = assets::Assets::locate(options.source.as_deref().or(self.source.as_deref()))?;
        let data = assets::data_dir(&base.manifest().id);
        let assets = base.with_mods(install.as_deref(), &data, &log);
        let manifest = assets.manifest();
        if options.info {
            println!(
                "{} {} ({})\nentry: {}\nheadless entry: {}",
                manifest.name, manifest.version, manifest.id, manifest.entry, manifest.headless_entry
            );
            return Ok(0);
        }
        self.args = options.args.clone();
        let mut instance = None;
        if self.single_instance.is_some() || manifest.single_instance {
            match lifecycle::claim(&data, &self.args)? {
                Some(claimed) => instance = Some(claimed),
                None => {
                    log("handed the arguments to the running instance");
                    return Ok(0);
                }
            }
        }
        self.deep_links.extend(manifest.deep_links.iter().cloned());
        self.window_state |= manifest.window.remember_state;
        let ready = self.ready(instance);
        if !options.headless && (!manifest.entry.is_empty() || self.smear.is_some()) {
            #[cfg(any(unix, windows))]
            return window::run(&self, assets, data, Some(ready));
            #[cfg(not(any(unix, windows)))]
            return Err("native windows on this platform are not written yet; run with --headless".into());
        }
        let (surface, exits) = Lines::new();
        let app = App::new(surface, assets, data, &self);
        ready(&app);
        Ok(headless(&app, std::io::stdin().lock(), exits))
    }

    /// What runs once the app exists: plugins' setup, the menu, tray and shortcuts, URL schemes, the
    /// single-instance listener, then the app's own setup.
    fn ready(&mut self, instance: Option<(std::net::TcpListener, String)>) -> Box<dyn FnOnce(&App) + Send> {
        let plugins = std::mem::take(&mut self.plugin_setups);
        let (menu, tray, shortcuts, setup) =
            (self.menu.take(), self.tray.take(), std::mem::take(&mut self.shortcuts), self.setup.take());
        let (single, schemes) = (self.single_instance.clone(), self.deep_links.clone());
        Box::new(move |app: &App| {
            for setup in plugins {
                setup(app);
            }
            let warn = |what: &str, result: Result<(), String>| {
                if let Err(e) = result {
                    eprintln!("[lwlaf] {what}: {e}");
                }
            };
            if let Some(items) = menu {
                warn("menu", app.set_menu("main", items));
            }
            if let Some(tray) = tray {
                warn("tray", app.set_tray(tray));
            }
            for shortcut in shortcuts {
                warn("shortcut", shortcut::register(&shortcut));
            }
            if !schemes.is_empty() {
                let (id, name, schemes) = (app.manifest().id.clone(), app.manifest().name.clone(), schemes.clone());
                std::thread::spawn(move || {
                    for scheme in schemes {
                        if let Err(e) = lifecycle::register_scheme(&id, &name, &scheme) {
                            eprintln!("[lwlaf] deep link {scheme}: {e}");
                        }
                    }
                });
            }
            if let Some((listener, token)) = instance {
                let app = app.clone();
                lifecycle::listen(listener, token, move |forwarded| {
                    let links = lifecycle::links(&forwarded.args, &schemes);
                    if let Some(on) = &single {
                        on(&app, forwarded.args.clone(), forwarded.cwd.clone());
                    }
                    app.dispatch("lwlaf://single-instance", json!({ "args": forwarded.args, "cwd": forwarded.cwd }));
                    if !links.is_empty() {
                        app.dispatch("deep-link://new-url", Value::from(links));
                    }
                    let _ = app.window("main", "focus", Value::Null);
                });
            }
            if let Some(setup) = setup {
                setup(app);
            }
        })
    }
}

/// The headless surface: what goes to the frontend is written to standard output as JSON lines.
struct Lines(Mutex<mpsc::Sender<i32>>);

impl Lines {
    fn new() -> (Arc<dyn Surface>, mpsc::Receiver<i32>) {
        let (send, receive) = mpsc::channel();
        (Arc::new(Lines(Mutex::new(send))), receive)
    }
}

impl Surface for Lines {
    fn send(&self, out: Out) {
        if let Out::Exit(code) = out {
            let _ = self.0.lock().unwrap_or_else(|e| e.into_inner()).send(code);
        }
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{}", out.line());
        let _ = stdout.flush();
    }
}

/// Feeds each input line to the app as a frontend message until the input ends or the app exits.
fn headless(app: &App, input: impl BufRead, exits: mpsc::Receiver<i32>) -> i32 {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if !line.trim().is_empty() {
            app.message(&line);
        }
        if let Ok(code) = exits.try_recv() {
            return code;
        }
    }
    // Calls still running get a moment to answer before the process ends.
    exits.recv_timeout(std::time::Duration::from_millis(200)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_read_like_the_runtime_flags() {
        let words = ["--headless", "--pack", "a.lwpak", "x", "--", "--info", "y"].map(String::from);
        let options = Options::parse(words.into_iter());
        assert!(options.headless && !options.info);
        assert_eq!(options.source, Some(PathBuf::from("a.lwpak")));
        assert_eq!(options.args, ["x", "--info", "y"]);
    }
}
