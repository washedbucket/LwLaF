//! The windowed app: the system's webview (WebView2, WKWebView, WebKitGTK) shows the pages inside Nrl's native
//! windows, and the app's files are served to it from the pack as `app://localhost/...`. Nothing listens on a
//! port; the frontend reaches the backend through `window.__lwlaf_post`, which the webview carries to the app.
//!
//! Each window has a label (`main` for the first) and a native window. On Windows and Linux each native window runs
//! on a thread of its own, and its webviews with it, so their callbacks stay on that thread; AppKit and GTK want
//! every window on one thread, so on macOS and Linux the loop below drives them all.

use crate::app::{App, BRIDGE, Out, Surface};
use crate::assets::{self, Assets};
use crate::native::{self, Handle};
use nrl::ui::{Event, FileDrop};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use sysview::{Action, Bounds, Config, Handlers, Webview};

const EVAL_TIMEOUT: Duration = Duration::from_secs(30);

const POST: &str = "window.__lwlaf_post = (text) => { const message = String(text); if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(message); else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.ipc) window.webkit.messageHandlers.ipc.postMessage(message); };";

type Job = Box<dyn FnOnce(&Rc<Webview>) + Send>;
type Place = (i32, i32, u32, u32);

struct Spec {
    key: String,
    label: String,
    options: Value,
    ctx: Arc<Ctx>,
    place: Option<Place>,
    visible: bool,
}

enum ToWin {
    Title(String),
    Decorations(bool),
    Limits((u32, u32), bool),
    Fullscreen(bool),
    Drag,
    Close,
    Pane(String, Job),
    Open(Spec),
    Place(String, Place),
    ClosePane(String),
    Run(Box<dyn FnOnce() + Send>),
}

enum FromWin {
    Opened(String, Option<Handle>),
    Input(String, Event),
    Closed(String),
    Title(String, String),
    Crashed(String, String),
    Failed(String, String),
}

struct Pane {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    visible: bool,
    url: String,
    zoom: f64,
}

impl Pane {
    fn new(place: Place, visible: bool) -> Pane {
        Pane { x: place.0, y: place.1, width: place.2, height: place.3, visible, url: String::new(), zoom: 1.0 }
    }
}

struct Win {
    to: mpsc::Sender<ToWin>,
    handle: Option<Handle>,
    title: String,
    own_title: bool,
    fullscreen: std::sync::atomic::AtomicBool,
    state: Option<Value>,
    main: Pane,
    children: Vec<(String, Pane)>,
    limits: Limits,
    scale: f32,
}

struct Create {
    options: Value,
    reply: mpsc::Sender<Result<Value, String>>,
}

struct Ctx {
    app: OnceLock<App>,
    page: Arc<Page>,
    hooks: crate::webview::Hooks,
    navigation: Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>,
    page_load: Option<Arc<dyn Fn(&App, &str, u16) + Send + Sync>>,
    filter: Option<crate::Filter>,
    cosmetic: Option<crate::Cosmetic>,
    scripts: Vec<String>,
    protocols: HashMap<String, crate::SchemeHandler>,
    full: HashMap<String, crate::webview::Protocol>,
    devtools: bool,
    folder: PathBuf,
    csp: String,
    smear: Option<crate::smear::SmearHost>,
}

struct Page {
    windows: Mutex<HashMap<String, Win>>,
    loop_tx: Mutex<mpsc::Sender<Out>>,
    creates: Mutex<mpsc::Sender<Create>>,
    data: PathBuf,
    remember: bool,
}

#[derive(Default)]
struct Panes {
    views: HashMap<String, Rc<Webview>>,
    waiting: HashMap<String, Vec<Job>>,
    places: HashMap<String, Place>,
    client: (u32, u32),
    scale: f32,
    tiny: bool,
}

impl Panes {
    fn bounds(&self, key: &str) -> Bounds {
        if self.tiny && key.is_empty() {
            return Bounds { x: 0, y: 0, width: 1, height: 1 };
        }
        match self.places.get(key) {
            Some((x, y, width, height)) if !key.is_empty() => {
                let device = |v: f32| (v * self.scale).round();
                Bounds {
                    x: device(*x as f32) as i32,
                    y: device(*y as f32) as i32,
                    width: device(*width as f32).max(1.0) as u32,
                    height: device(*height as f32).max(1.0) as u32,
                }
            }
            _ => Bounds { x: 0, y: 0, width: self.client.0, height: self.client.1 },
        }
    }

    fn layout(&self) {
        for (key, view) in &self.views {
            let _ = view.set_bounds(self.bounds(key));
        }
    }
}

thread_local! {
    static LOCAL: RefCell<HashMap<String, Rc<RefCell<Panes>>>> = RefCell::new(HashMap::new());
}

fn split(label: &str) -> (&str, Option<&str>) {
    match label.split_once('/') {
        Some((window, child)) => (window, Some(child)),
        None => (label, None),
    }
}

fn origin_of(url: &str) -> String {
    url.split_once("://")
        .map(|(scheme, rest)| format!("{scheme}://{}", rest.split(['/', '?', '#']).next().unwrap_or("")))
        .unwrap_or_default()
}

fn extension_folders(root: Option<&str>) -> Vec<PathBuf> {
    let Some(root) = root.map(PathBuf::from) else { return Vec::new() };
    if root.join("manifest.json").is_file() {
        return vec![root];
    }
    let mut folders: Vec<PathBuf> = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("manifest.json").is_file())
        .collect();
    folders.sort();
    folders
}

impl Ctx {
    fn app(&self) -> &App {
        self.app.get().expect("windows open after the app exists")
    }

    fn config(&self, options: &Value, label: &str, own: &mpsc::Sender<ToWin>) -> Config {
        let flag = |key: &str| options.get(key).and_then(Value::as_bool);
        let text = |key: &str| options.get(key).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string);
        let mut schemes = vec!["app".to_string()];
        schemes.extend(self.protocols.keys().chain(self.full.keys()).filter(|name| *name != "app").cloned());
        let own = Mutex::new(own.clone());
        let post: sysview::Post = Arc::new(move |job| {
            let _ = own.lock().unwrap_or_else(|e| e.into_inner()).send(ToWin::Run(job));
            sysview::wake();
        });
        let transparent = flag("transparent") == Some(true);
        Config {
            folder: Some(text("dataDirectory").map(PathBuf::from).unwrap_or_else(|| self.folder.clone())),
            profile: (flag("isolated") == Some(true)).then(|| label.to_string()),
            incognito: flag("incognito").unwrap_or(self.hooks.incognito),
            proxy: text("proxy").or_else(|| self.hooks.proxy.clone()),
            user_agent: text("userAgent").or_else(|| self.hooks.user_agent.clone()),
            devtools: self.devtools,
            extensions: extension_folders(
                options
                    .get("extensions")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.hooks.extensions.as_ref().map(|p| p.to_string_lossy().to_string()))
                    .as_deref(),
            ),
            schemes,
            intercept_web: self.filter.is_some() || self.cosmetic.is_some() || self.app().shield().is_some(),
            background: transparent.then_some([0, 0, 0, 0]),
            post: Some(post),
        }
    }

    fn scripts_for(&self, label: &str, options: &Value) -> Vec<String> {
        let mut out = vec![
            format!("Object.defineProperty(window, '__LWLAF_LABEL__', {{ value: {} }});", Value::from(label)),
            POST.to_string(),
            BRIDGE.to_string(),
        ];
        out.extend(crate::webview::scripts(&self.hooks, options));
        if options.get("transparent").and_then(Value::as_bool) == Some(true) {
            out.push(crate::webview::background_script("transparent"));
        }
        out.extend(self.scripts.iter().cloned());
        out
    }

    fn navigating(&self, label: &str, url: &str) -> bool {
        if !url.starts_with("app://") {
            if let Some(allow) = &self.navigation
                && !allow(url)
            {
                return false;
            }
            if !self.app().navigation_allowed(label, url) {
                return false;
            }
        }
        if let Some(handler) = self.hooks.page_load.clone() {
            let (app, label, url) = (self.app().clone(), label.to_string(), url.to_string());
            std::thread::spawn(move || handler(&app, &label, crate::webview::PageLoad::Started, &url));
        }
        true
    }

    fn loaded(&self, label: &str, url: &str, ok: bool) {
        self.page.set_url(label, url);
        let (app, label, url) = (self.app().clone(), label.to_string(), url.to_string());
        let (page_load, event) = (self.page_load.clone(), self.hooks.page_load.clone());
        std::thread::spawn(move || {
            if let Some(handler) = page_load {
                handler(&app, &url, if ok { 200 } else { 0 });
            }
            if let Some(handler) = event {
                handler(&app, &label, crate::webview::PageLoad::Finished, &url);
            }
        });
    }

    fn asset(&self, rest: &str) -> Action {
        let plain = rest.split(['?', '#']).next().unwrap_or(rest);
        let Some(path) = assets::app_path(&format!("app://{plain}")) else {
            return Action::Respond(sysview::Response { status: 404, ..Default::default() });
        };
        let Some(bytes) = self.app().asset(&path) else {
            return Action::Respond(sysview::Response { status: 404, ..Default::default() });
        };
        let kind = assets::mime(&path);
        let mut headers = vec![("content-type".to_string(), kind.to_string())];
        if !self.csp.is_empty() && kind.starts_with("text/html") {
            headers.push(("content-security-policy".to_string(), self.csp.clone()));
        }
        Action::Respond(sysview::Response { status: 200, headers, body: bytes })
    }

    fn request(&self, label: &str, request: sysview::Request, reply: sysview::Reply) -> Action {
        if let Some((scheme, rest)) = request.url.split_once("://") {
            if scheme == "app" {
                return self.asset(rest);
            }
            if let Some(handler) = self.protocols.get(scheme) {
                return Action::Respond(match handler(rest) {
                    Some((kind, body)) => {
                        sysview::Response { status: 200, headers: vec![("content-type".to_string(), kind)], body }
                    }
                    None => sysview::Response { status: 404, ..Default::default() },
                });
            }
            if let Some(protocol) = self.full.get(scheme).cloned() {
                let asked = crate::webview::Request {
                    uri: request.url.clone(),
                    method: request.method,
                    headers: request.headers,
                    body: request.body,
                    window: label.to_string(),
                };
                std::thread::spawn(move || {
                    let (tx, rx) = mpsc::channel();
                    protocol(asked, crate::webview::Responder::new(tx));
                    let answer = rx
                        .recv_timeout(Duration::from_secs(30))
                        .unwrap_or_else(|_| crate::webview::Response::not_found());
                    reply(sysview::Response { status: answer.status, headers: answer.headers, body: answer.body });
                });
                return Action::Later;
            }
        }
        let shield = self.app().shield();
        let cosmetic = shield.as_ref().map(|(_, cosmetic)| cosmetic.clone()).or_else(|| self.cosmetic.clone());
        if let Some(css) = cosmetic.and_then(|answer| answer(&request.url)) {
            return Action::Respond(sysview::Response {
                status: 200,
                headers: vec![
                    ("content-type".to_string(), "text/css; charset=utf-8".to_string()),
                    ("access-control-allow-origin".to_string(), "*".to_string()),
                ],
                body: css.into_bytes(),
            });
        }
        let block = shield.map(|(block, _)| block).or_else(|| self.filter.clone());
        if let Some(block) = block {
            let origin = origin_of(&self.page.url_of(label));
            if block(&request.url, &origin, request.destination) {
                return Action::Block;
            }
        }
        Action::Pass
    }

    fn handlers(
        self: &Arc<Ctx>,
        label: &str,
        tx: &mpsc::Sender<FromWin>,
        screen: Option<Rc<RefCell<crate::smear::Screen>>>,
    ) -> Handlers {
        let (ctx, name, own_screen) = (self.clone(), label.to_string(), screen.clone());
        let message = Rc::new(move |text: String| {
            if let Some(screen) = &own_screen
                && let Some(payload) = crate::smear::host_payload(&text)
            {
                screen.borrow_mut().message(&payload);
                return;
            }
            ctx.app().message_from(&name, &text)
        }) as Rc<dyn Fn(String)>;
        let (ctx, name) = (self.clone(), label.to_string());
        let navigating =
            Rc::new(move |url: &str, _: bool| ctx.navigating(&name, url)) as Rc<dyn Fn(&str, bool) -> bool>;
        let (ctx, name) = (self.clone(), label.to_string());
        let loaded = Rc::new(move |url: &str, ok: bool| {
            if let Some(screen) = &screen {
                screen.borrow_mut().page_loaded();
            }
            ctx.loaded(&name, url, ok)
        }) as Rc<dyn Fn(&str, bool)>;
        let (sender, name) = (tx.clone(), label.to_string());
        let title = Rc::new(move |text: &str| {
            let _ = sender.send(FromWin::Title(name.clone(), text.to_string()));
        }) as Rc<dyn Fn(&str)>;
        let (ctx, name) = (self.clone(), label.to_string());
        let new_window = Rc::new(move |url: &str| {
            if ctx.hooks.new_window.is_some() {
                crate::webview::popup(ctx.app(), &ctx.hooks, &name, url);
            }
        }) as Rc<dyn Fn(&str)>;
        let ctx = self.clone();
        let download = Rc::new(move |url: &str, destination: &mut PathBuf| {
            let Some(handler) = ctx.hooks.download.clone() else { return true };
            let name = destination.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            match crate::webview::download_target(ctx.app(), &handler, url, &name) {
                Some(chosen) => {
                    *destination = chosen;
                    true
                }
                None => false,
            }
        }) as Rc<dyn Fn(&str, &mut PathBuf) -> bool>;
        let ctx = self.clone();
        let downloaded = Rc::new(move |url: &str, path: Option<PathBuf>, success: bool| {
            let Some(handler) = ctx.hooks.download.clone() else { return };
            let (app, url) = (ctx.app().clone(), url.to_string());
            std::thread::spawn(move || {
                handler(&app, crate::webview::Download::Finished { url: &url, path, success });
            });
        }) as Rc<dyn Fn(&str, Option<PathBuf>, bool)>;
        let (sender, name) = (tx.clone(), label.to_string());
        let crashed = Rc::new(move |reason: &str| {
            let _ = sender.send(FromWin::Crashed(name.clone(), reason.to_string()));
        }) as Rc<dyn Fn(&str)>;
        let (ctx, name) = (self.clone(), label.to_string());
        let request =
            Rc::new(move |request: sysview::Request, reply: sysview::Reply| ctx.request(&name, request, reply))
                as Rc<dyn Fn(sysview::Request, sysview::Reply) -> Action>;
        let (sender, name) = (tx.clone(), label.to_string());
        let drag = Rc::new(move |kind: &str, x: f32, y: f32, paths: Vec<String>| {
            let at = nrl::geometry::Point { x, y };
            let drop = match kind {
                "enter" => FileDrop::Enter(at),
                "over" => FileDrop::Over(at),
                "leave" => FileDrop::Leave,
                "drop" => FileDrop::Drop(at, paths),
                _ => return,
            };
            let _ = sender.send(FromWin::Input(name.clone(), Event::FileDrop(drop)));
        }) as Rc<dyn Fn(&str, f32, f32, Vec<String>)>;
        Handlers { message, navigating, loaded, title, new_window, download, downloaded, crashed, request, drag }
    }
}

impl Page {
    fn set_url(&self, label: &str, url: &str) {
        let (window, child) = split(label);
        if let Some(win) = self.windows.lock().unwrap_or_else(|e| e.into_inner()).get_mut(window) {
            match child {
                None => win.main.url = url.to_string(),
                Some(child) => {
                    if let Some((_, pane)) = win.children.iter_mut().find(|(l, _)| l == child) {
                        pane.url = url.to_string();
                    }
                }
            }
        }
    }

    fn url_of(&self, label: &str) -> String {
        let (window, child) = split(label);
        let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        match (windows.get(window), child) {
            (Some(win), None) => win.main.url.clone(),
            (Some(win), Some(child)) => {
                win.children.iter().find(|(l, _)| l == child).map(|(_, p)| p.url.clone()).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    fn pane(&self, label: &str, job: Job) -> Result<(), String> {
        let (window, child) = split(label);
        let key = child.unwrap_or("").to_string();
        let local = LOCAL.with(|local| local.borrow().get(window).cloned());
        if let Some(panes) = local {
            let view = panes.borrow().views.get(&key).cloned();
            match view {
                Some(view) => job(&view),
                None => panes.borrow_mut().waiting.entry(key).or_default().push(job),
            }
            return Ok(());
        }
        let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let win = windows.get(window).ok_or_else(|| format!("there is no webview `{label}`"))?;
        win.to.send(ToWin::Pane(key, job)).map_err(|_| format!("the window `{window}` is closed"))?;
        sysview::wake();
        Ok(())
    }

    fn ask<T: Send + 'static>(
        &self,
        label: &str,
        run: impl FnOnce(&Rc<Webview>, sysview::Done<T>) + Send + 'static,
    ) -> Result<T, String> {
        if LOCAL.with(|local| local.borrow().contains_key(split(label).0)) {
            return Err("an answer cannot be waited for on the window's own thread".to_string());
        }
        let (tx, rx) = mpsc::channel();
        self.pane(
            label,
            Box::new(move |view| {
                run(
                    view,
                    Box::new(move |answer| {
                        let _ = tx.send(answer);
                    }),
                )
            }),
        )?;
        rx.recv_timeout(EVAL_TIMEOUT).map_err(|_| "the webview did not answer".to_string())?
    }

    fn everywhere(&self, script: &str) {
        let mut labels = Vec::new();
        for (label, win) in self.windows.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            labels.push(label.clone());
            labels.extend(win.children.iter().map(|(child, _)| format!("{label}/{child}")));
        }
        for label in labels {
            let script = script.to_string();
            let _ = self.pane(
                &label,
                Box::new(move |view| {
                    view.eval(&script, Box::new(|_| {}));
                }),
            );
        }
    }

    fn eval_json(&self, label: &str, script: &str) -> Result<Value, String> {
        let script = script.to_string();
        let text = self.ask(label, move |view, done| view.eval(&script, done))?;
        serde_json::from_str(&text).map_err(|e| format!("the page returned unreadable data: {e}"))
    }
}

fn cookie_of(args: &Value, host: &str) -> Result<sysview::Cookie, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    Ok(sysview::Cookie {
        name: text("name").ok_or("`name` is missing")?.to_string(),
        value: text("value").unwrap_or("").to_string(),
        domain: text("domain")
            .map(str::to_string)
            .filter(|d| !d.is_empty())
            .or_else(|| (!host.is_empty()).then(|| host.to_string()))
            .ok_or("`domain` is missing")?,
        path: text("path").unwrap_or("/").to_string(),
        expires: args.get("expires").and_then(Value::as_f64),
        http_only: flag("httpOnly"),
        secure: flag("secure"),
        same_site: match text("sameSite").map(str::to_ascii_lowercase).as_deref() {
            Some("strict") => 2,
            Some("none") => 0,
            _ => 1,
        },
    })
}

fn host_of(url: &str) -> String {
    origin_of(url)
        .split_once("://")
        .map(|(_, host)| host.split(':').next().unwrap_or("").to_string())
        .unwrap_or_default()
}

impl Surface for Page {
    fn send(&self, out: Out) {
        match (&out, out.script()) {
            (Out::Exit(_) | Out::Title(_), _) => {
                let _ = self.loop_tx.lock().unwrap_or_else(|e| e.into_inner()).send(out);
            }
            (_, Some(script)) => self.everywhere(&script),
            _ => {}
        }
    }

    fn send_to(&self, label: &str, out: Out) {
        match out.script() {
            Some(script) => {
                let _ = self.pane(
                    label,
                    Box::new(move |view| {
                        view.eval(&script, Box::new(|_| {}));
                    }),
                );
            }
            None => self.send(out),
        }
    }

    fn eval(&self, script: &str) -> Result<String, String> {
        let script = script.to_string();
        self.ask("main", move |view, done| view.eval(&script, done))
    }

    fn window(&self, label: &str, op: &str, args: &Value) -> Result<Value, String> {
        let (window, child) = split(label);
        let text = |key: &str| args.get(key).and_then(Value::as_str).ok_or_else(|| format!("`{key}` is missing"));
        let num = |key: &str| args.get(key).and_then(Value::as_f64);
        match op {
            "setImeArea" | "setCursor" | "setCursorIcon" | "closeDevtools" | "noop" => return Ok(Value::Null),
            "create" => {
                let (reply, answer) = mpsc::channel();
                let mut options = args.clone();
                options["label"] = Value::from(args.get("label").and_then(Value::as_str).unwrap_or(label));
                self.creates
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(Create { options, reply })
                    .map_err(|_| "the window loop ended")?;
                return answer.recv_timeout(EVAL_TIMEOUT).map_err(|_| "the window loop did not answer".to_string())?;
            }
            "createWebview" => {
                let (reply, answer) = mpsc::channel();
                let mut options = args.clone();
                options["parent"] = Value::from(label);
                self.creates
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(Create { options, reply })
                    .map_err(|_| "the window loop ended")?;
                return answer.recv_timeout(EVAL_TIMEOUT).map_err(|_| "the window loop did not answer".to_string())?;
            }
            "list" => {
                return Ok(Value::from(
                    self.windows.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect::<Vec<_>>(),
                ));
            }
            "webviews" => {
                let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
                return Ok(Value::from(
                    windows
                        .iter()
                        .flat_map(|(l, w)| {
                            std::iter::once(l.clone()).chain(w.children.iter().map(move |(c, _)| format!("{l}/{c}")))
                        })
                        .collect::<Vec<_>>(),
                ));
            }
            "hostUserAgent" => return Ok(Value::Null),
            _ => {}
        }
        match op {
            "eval" => return self.eval_json(label, text("script")?),
            "reload" => {
                return self
                    .pane(
                        label,
                        Box::new(|view| {
                            let _ = view.reload();
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "back" => {
                return self
                    .pane(
                        label,
                        Box::new(|view| {
                            let _ = view.go_back();
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "forward" => {
                return self
                    .pane(
                        label,
                        Box::new(|view| {
                            let _ = view.go_forward();
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "printToPdf" => {
                let pdf = self.ask(label, |view, done| view.print_pdf(done))?;
                return Ok(Value::from(extras::encoding::base64(&pdf)));
            }
            "print" => {
                let pdf = self.ask(label, |view, done| view.print_pdf(done))?;
                let file = std::env::temp_dir().join(format!("lwlaf-print-{}.pdf", std::process::id()));
                std::fs::write(&file, pdf).map_err(|e| e.to_string())?;
                crate::shell::open(&file.to_string_lossy())?;
                return Ok(Value::Null);
            }
            "isDevtoolsOpen" => return Ok(Value::from(false)),
            "devtoolsUrl" => return Err("DevTools open in their own window".to_string()),
            "openDevtools" => {
                return self
                    .pane(
                        label,
                        Box::new(|view| {
                            let _ = view.open_devtools();
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "loadUrl" => {
                let url = address(text("url")?);
                return self
                    .pane(
                        label,
                        Box::new(move |view| {
                            let _ = view.navigate(&url);
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "loadHtml" => {
                let html = text("html")?.to_string();
                return self
                    .pane(
                        label,
                        Box::new(move |view| {
                            let _ = view.load_html(&html);
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "setUserAgent" => {
                let agent = text("userAgent").or_else(|_| text("agent"))?.to_string();
                let script = crate::webview::user_agent_script(&agent);
                return self
                    .pane(
                        label,
                        Box::new(move |view| {
                            let _ = view.set_user_agent(&agent);
                            let _ = view.init_script(&script);
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "setBackgroundColor" => {
                let color = args.get("color").and_then(crate::webview::css_color).ok_or("`color` is missing")?;
                let script = crate::webview::background_script(&color);
                return self
                    .pane(
                        label,
                        Box::new(move |view| {
                            let _ = view.init_script(&script);
                            view.eval(&script, Box::new(|_| {}));
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "clearBrowsingData" => {
                return self
                    .pane(
                        label,
                        Box::new(|view| {
                            let _ = view.clear_cookies();
                            view.eval(crate::webview::CLEAR_SCRIPT, Box::new(|_| {}));
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "setCookie" => {
                let cookie = cookie_of(args, &host_of(&self.url_of(label)))?;
                return self
                    .pane(
                        label,
                        Box::new(move |view| {
                            let _ = view.set_cookie(&cookie);
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "deleteCookie" => {
                let name = text("name")?.to_string();
                let domain = text("domain").map(str::to_string).unwrap_or_else(|_| host_of(&self.url_of(label)));
                let path = args.get("path").and_then(Value::as_str).unwrap_or("/").to_string();
                return self
                    .pane(
                        label,
                        Box::new(move |view| {
                            let _ = view.delete_cookie(&name, &domain, &path);
                        }),
                    )
                    .map(|_| Value::Null);
            }
            "cookies" => {
                let url = args.get("url").and_then(Value::as_str).map(str::to_string);
                let cookies = self.ask(label, move |view, done| view.cookies(url.as_deref(), done))?;
                return Ok(Value::from(cookies.iter().map(crate::webview::cookie_json).collect::<Vec<_>>()));
            }
            "reparent" => return Err("a webview cannot be moved to another window".to_string()),
            _ => {}
        }
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let win = windows.get_mut(window).ok_or_else(|| format!("there is no window `{window}`"))?;
        if let Some(child) = child {
            let at = win
                .children
                .iter()
                .position(|(l, _)| l == child)
                .ok_or_else(|| format!("there is no webview `{label}`"))?;
            let to = win.to.clone();
            let pane = &mut win.children[at].1;
            return match op {
                "url" => Ok(Value::from(pane.url.clone())),
                "zoom" => Ok(Value::from(pane.zoom)),
                "setZoom" => {
                    pane.zoom = num("factor").or(num("scale")).unwrap_or(1.0).clamp(0.25, 5.0);
                    let factor = pane.zoom;
                    let _ = to.send(ToWin::Pane(
                        child.to_string(),
                        Box::new(move |view| {
                            let _ = view.set_zoom(factor);
                        }),
                    ));
                    Ok(Value::Null)
                }
                "show" | "hide" => {
                    pane.visible = op == "show";
                    let visible = pane.visible;
                    let _ = to.send(ToWin::Pane(
                        child.to_string(),
                        Box::new(move |view| {
                            let _ = view.set_visible(visible);
                        }),
                    ));
                    Ok(Value::Null)
                }
                "isVisible" => Ok(Value::from(pane.visible)),
                "position" => Ok(json!({ "x": pane.x, "y": pane.y })),
                "size" => Ok(json!({ "width": pane.width, "height": pane.height })),
                "bounds" => Ok(json!({ "x": pane.x, "y": pane.y, "width": pane.width, "height": pane.height })),
                "setPosition" | "setSize" | "setBounds" => {
                    if op != "setSize" {
                        pane.x = num("x").map_or(pane.x, |v| v as i32);
                        pane.y = num("y").map_or(pane.y, |v| v as i32);
                    }
                    if op != "setPosition" {
                        pane.width = num("width").map_or(pane.width, |v| v.max(1.0) as u32);
                        pane.height = num("height").map_or(pane.height, |v| v.max(1.0) as u32);
                    }
                    let _ = to.send(ToWin::Place(child.to_string(), (pane.x, pane.y, pane.width, pane.height)));
                    Ok(Value::Null)
                }
                "focus" => {
                    let _ = to.send(ToWin::Pane(
                        child.to_string(),
                        Box::new(|view| {
                            let _ = view.focus();
                        }),
                    ));
                    Ok(Value::Null)
                }
                "close" | "destroy" => {
                    win.children.remove(at);
                    let _ = to.send(ToWin::ClosePane(child.to_string()));
                    Ok(Value::Null)
                }
                _ => Ok(Value::Null),
            };
        }
        match op {
            "url" => Ok(Value::from(win.main.url.clone())),
            "zoom" => Ok(Value::from(win.main.zoom)),
            "setZoom" => {
                win.main.zoom = num("factor").or(num("scale")).unwrap_or(1.0).clamp(0.25, 5.0);
                let factor = win.main.zoom;
                let _ = win.to.send(ToWin::Pane(
                    String::new(),
                    Box::new(move |view| {
                        let _ = view.set_zoom(factor);
                    }),
                ));
                Ok(Value::Null)
            }
            "close" | "destroy" => {
                let _ = win.to.send(ToWin::Close);
                Ok(Value::Null)
            }
            "setTitle" => {
                let title = args.get("title").and_then(Value::as_str).ok_or("`title` is missing")?;
                let _ = win.to.send(ToWin::Title(title.to_string()));
                Ok(Value::Null)
            }
            "title" => Ok(Value::from(win.title.clone())),
            "scaleFactor" => Ok(Value::from(win.scale as f64)),
            "startDragging" => {
                let _ = win.to.send(ToWin::Drag);
                Ok(Value::Null)
            }
            "setDecorations" | "setFullscreen" => {
                let on = args.get("on").or(args.get("value")).and_then(Value::as_bool).ok_or("`on` is missing")?;
                let _ =
                    win.to.send(if op == "setDecorations" { ToWin::Decorations(on) } else { ToWin::Fullscreen(on) });
                if op == "setFullscreen" {
                    win.fullscreen.store(on, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(Value::Null)
            }
            "isFullscreen" => Ok(Value::from(win.fullscreen.load(std::sync::atomic::Ordering::Relaxed))),
            "focus" => {
                let _ = win.to.send(ToWin::Pane(
                    String::new(),
                    Box::new(|view| {
                        let _ = view.focus();
                    }),
                ));
                Ok(Value::Null)
            }
            "toggleMaximize" => {
                let handle = win.handle.ok_or("the window is still opening")?;
                drop(windows);
                let zoomed = native::window_op(handle, "isMaximized", &Value::Null)? == Value::Bool(true);
                native::window_op(handle, if zoomed { "unmaximize" } else { "maximize" }, &Value::Null)
            }
            "handle" => win
                .handle
                .map(|h| Value::from(h.0 as u64))
                .ok_or_else(|| format!("the window `{label}` is still opening")),
            "saveState" => {
                let handle = win.handle.ok_or("the window is still opening")?;
                drop(windows);
                crate::lifecycle::state::save(
                    &self.data,
                    label,
                    snapshot(handle).ok_or("the window's place cannot be read")?,
                );
                Ok(Value::Null)
            }
            "restoreState" => {
                let handle = win.handle.ok_or("the window is still opening")?;
                drop(windows);
                restore(&self.data, label, handle);
                Ok(Value::Null)
            }
            "navigate" => {
                let url = address(args.get("url").and_then(Value::as_str).ok_or("`url` is missing")?);
                win.to
                    .send(ToWin::Pane(
                        String::new(),
                        Box::new(move |view| {
                            let _ = view.navigate(&url);
                        }),
                    ))
                    .map(|_| Value::Null)
                    .map_err(|_| "the window is closed".to_string())
            }
            "bounds" => {
                let handle = win.handle.ok_or_else(|| format!("the window `{window}` is still opening"))?;
                drop(windows);
                let (position, size) = (
                    native::window_op(handle, "position", &Value::Null)?,
                    native::window_op(handle, "size", &Value::Null)?,
                );
                Ok(json!({ "x": position["x"], "y": position["y"], "width": size["width"], "height": size["height"] }))
            }
            "setBounds" => {
                let handle = win.handle.ok_or_else(|| format!("the window `{window}` is still opening"))?;
                let args = scaled(args, win.scale);
                drop(windows);
                native::window_op(handle, "setPosition", &args)
                    .and_then(|_| native::window_op(handle, "setSize", &args))
            }
            _ => {
                let handle = win.handle.ok_or_else(|| format!("the window `{label}` is still opening"))?;
                let scale = win.scale;
                drop(windows);
                match op {
                    "setSize" | "setPosition" => native::window_op(handle, op, &scaled(args, scale)),
                    _ => native::window_op(handle, op, args),
                }
            }
        }
    }
}

/// A window's place, size and whether it is maximized.
fn snapshot(handle: Handle) -> Option<Value> {
    let position = native::window_op(handle, "position", &Value::Null).ok()?;
    let size = native::window_op(handle, "size", &Value::Null).ok()?;
    let maximized = native::window_op(handle, "isMaximized", &Value::Null).unwrap_or(Value::Bool(false));
    Some(
        json!({ "x": position["x"], "y": position["y"], "width": size["width"], "height": size["height"], "maximized": maximized }),
    )
}

fn restore(data: &std::path::Path, label: &str, handle: Handle) {
    let Some(saved) = crate::lifecycle::state::load(data, label) else { return };
    let _ = native::window_op(handle, "setPosition", &saved);
    let _ = native::window_op(handle, "setSize", &saved);
    if saved["maximized"] == Value::Bool(true) {
        let _ = native::window_op(handle, "maximize", &Value::Null);
    }
}

/// A window's address: the app's own files unless it is a full URL.
fn address(url: &str) -> String {
    if url.contains("://") { url.to_string() } else { format!("app://localhost/{}", url.trim_start_matches('/')) }
}

/// `args` with its sizes and places turned into device pixels, unless it says it holds those already.
fn scaled(args: &Value, scale: f32) -> Value {
    let mut out = args.clone();
    if args.get("type").and_then(Value::as_str) != Some("Physical") {
        for key in ["x", "y", "width", "height"] {
            if let Some(v) = args.get(key).and_then(Value::as_f64) {
                out[key] = Value::from((v * scale as f64).round() as i64);
            }
        }
    }
    out
}

/// The sizes a window keeps to and whether it opens maximized; manifests say `min_width`, scripts `minWidth`.
#[derive(Clone, Copy)]
struct Limits {
    min: (u32, u32),
    /// The size a window that cannot be resized keeps.
    fixed: Option<(u32, u32)>,
    maximized: bool,
}

impl Limits {
    fn read(options: &Value) -> Limits {
        let get = |camel: &str, snake: &str| options.get(camel).or_else(|| options.get(snake));
        let number = |camel: &str, snake: &str, default: u32| {
            get(camel, snake).and_then(Value::as_u64).map_or(default, |v| v as u32)
        };
        let flag = |key: &str, default: bool| options.get(key).and_then(Value::as_bool).unwrap_or(default);
        let min = (number("minWidth", "min_width", 0), number("minHeight", "min_height", 0));
        let fixed =
            (!flag("resizable", true)).then(|| (number("width", "width", 800), number("height", "height", 600)));
        Limits { min, fixed, maximized: flag("maximized", false) }
    }

    /// The size to put a window back to, when it was made smaller than allowed or resized though fixed.
    fn correct(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width == 0 || height == 0 {
            // minimized
            return None;
        }
        let wanted = self.fixed.unwrap_or((width.max(self.min.0), height.max(self.min.1)));
        (wanted != (width, height)).then_some(wanted)
    }
}

/// The title bar's close button, asked of the app before Nrl's window procedure destroys the window.
#[cfg(windows)]
mod closing {
    use crate::ffi::win::*;
    use crate::{App, native::Handle};
    use std::collections::HashMap;
    use std::sync::Mutex;

    static WATCHED: Mutex<Option<HashMap<usize, (isize, String, App)>>> = Mutex::new(None);

    unsafe extern "system" fn proc_(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
        let found =
            WATCHED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&(hwnd as usize)).cloned());
        let Some((old, label, app)) = found else { return unsafe { DefWindowProcW(hwnd, msg, w, l) } };
        if msg == WM_CLOSE && app.keeps_open(&label) {
            return 0;
        }
        unsafe { CallWindowProcW(old, hwnd, msg, w, l) }
    }

    pub fn watch(handle: Handle, label: &str, app: &App) {
        // Held across the swap, so a message arriving at once waits for the entry.
        //
        // A webview is created asynchronously, so its bounds are applied again once it is ready: the window may have been resized (for example by removing its frame) in the meantime.
        let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        let old = unsafe { SetWindowLongPtrW(handle.0 as Hwnd, GWLP_WNDPROC, proc_ as *const () as isize) };
        watched.get_or_insert_with(HashMap::new).insert(handle.0, (old, label.to_string(), app.clone()));
    }
}

struct Worker {
    label: String,
    native: native::Window,
    rx: mpsc::Receiver<ToWin>,
    tx: mpsc::Sender<FromWin>,
    own: mpsc::Sender<ToWin>,
    handle: Option<Handle>,
    panes: Rc<RefCell<Panes>>,
    scale: f32,
    screen: Option<Rc<RefCell<crate::smear::Screen>>>,
}

impl Worker {
    fn open(
        label: &str,
        title: &str,
        width: u32,
        height: u32,
        transparent: bool,
        rx: mpsc::Receiver<ToWin>,
        own: mpsc::Sender<ToWin>,
        tx: mpsc::Sender<FromWin>,
    ) -> Result<Worker, String> {
        let mut native = native::Window::open(&native::marker(label), width, height)?;
        let mut handle = None;
        for _ in 0..10 {
            handle = native::find(label);
            if handle.is_some() {
                break;
            }
            let _ = native.events(false);
            std::thread::sleep(Duration::from_millis(10));
        }
        native.set_title(title);
        if transparent {
            native.set_transparent(true);
        }
        let scale = native.scale();
        if let (true, Some(handle)) = (scale != 1.0, handle) {
            let _ = native::window_op(handle, "setSize", &scaled(&json!({ "width": width, "height": height }), scale));
        }
        #[cfg(windows)]
        if let Some(handle) = handle {
            let _ = native::window_op(handle, "fit", &Value::Null);
        }
        let client = handle
            .and_then(|h| native::window_op(h, "size", &Value::Null).ok())
            .map(|size| {
                (
                    size["width"].as_f64().unwrap_or(0.0).max(1.0) as u32,
                    size["height"].as_f64().unwrap_or(0.0).max(1.0) as u32,
                )
            })
            .unwrap_or(((width as f32 * scale) as u32, (height as f32 * scale) as u32));
        let panes = Rc::new(RefCell::new(Panes { client, scale, ..Default::default() }));
        LOCAL.with(|local| local.borrow_mut().insert(label.to_string(), panes.clone()));
        #[cfg(windows)]
        if let Some(handle) = handle {
            clip_children(handle);
        }
        let _ = tx.send(FromWin::Opened(label.to_string(), handle));
        let _ = tx.send(FromWin::Input(label.to_string(), Event::Scale(scale)));
        Ok(Worker { label: label.to_string(), native, rx, tx, own, handle, panes, scale, screen: None })
    }

    fn make(&mut self, spec: Spec) {
        let Some(handle) = self.handle else {
            let _ = self.tx.send(FromWin::Failed(spec.label, "the window has no native handle".to_string()));
            return;
        };
        let key = spec.key.clone();
        if let Some(place) = spec.place {
            self.panes.borrow_mut().places.insert(key.clone(), place);
        }
        let hosted = if key.is_empty() && spec.options.get("smear").and_then(Value::as_bool) == Some(true) {
            spec.ctx.smear.clone()
        } else {
            None
        };
        if let Some(host) = &hosted {
            let client = self.panes.borrow().client;
            self.screen =
                Some(Rc::new(RefCell::new(crate::smear::Screen::new(host, spec.ctx.app(), self.scale, client))));
            self.panes.borrow_mut().tiny = true;
        }
        let bounds = self.panes.borrow().bounds(&key);
        let mut config = spec.ctx.config(&spec.options, &spec.label, &self.own);
        if hosted.is_some() {
            config.background = Some([0, 0, 0, 0]);
        }
        if !config.extensions.is_empty() && !sysview::extensions_supported() {
            eprintln!("[lwlaf] `{}` asked for browser extensions, which this system's webview cannot load", spec.label);
        }
        let handlers = spec.ctx.handlers(&spec.label, &self.tx, self.screen.clone());
        let scripts = spec.ctx.scripts_for(&spec.label, &spec.options);
        let url = address(spec.options.get("url").and_then(Value::as_str).unwrap_or(if key.is_empty() {
            "index.html"
        } else {
            "about:blank"
        }));
        let (visible, label, tx, panes) = (spec.visible, spec.label.clone(), self.tx.clone(), self.panes.clone());
        Webview::create(
            handle.0,
            bounds,
            config,
            handlers,
            Box::new(move |made| match made {
                Err(e) => {
                    let _ = tx.send(FromWin::Failed(label, e));
                }
                Ok(view) => {
                    let view = Rc::new(view);
                    let ready = view.clone();
                    view.init_scripts(
                        scripts,
                        Box::new(move |done| {
                            if let Err(e) = done {
                                let _ = tx.send(FromWin::Failed(label, e));
                                return;
                            }
                            if !visible {
                                let _ = ready.set_visible(false);
                            }
                            let _ = ready.navigate(&url);
                            let waiting = {
                                let mut all = panes.borrow_mut();
                                all.views.insert(key.clone(), ready.clone());
                                let _ = ready.set_bounds(all.bounds(&key));
                                all.waiting.remove(&key).unwrap_or_default()
                            };
                            for job in waiting {
                                job(&ready);
                            }
                        }),
                    );
                }
            }),
        );
    }

    fn step(&mut self) -> Option<bool> {
        let mut busy = false;
        while let Ok(message) = self.rx.try_recv() {
            busy = true;
            match message {
                ToWin::Title(title) => self.native.set_title(&title),
                ToWin::Decorations(on) => self.native.set_decorations(on),
                ToWin::Limits(min, resizable) => {
                    self.native.set_min_size((min != (0, 0)).then_some(min));
                    if !resizable {
                        self.native.set_resizable(false);
                    }
                }
                ToWin::Fullscreen(on) => self.native.set_fullscreen(on),
                ToWin::Drag => {
                    self.native.start_drag();
                    let _ = self.tx.send(FromWin::Input(
                        self.label.clone(),
                        Event::MouseUp(nrl::geometry::Point { x: -1.0, y: -1.0 }),
                    ));
                }
                ToWin::Close => {
                    self.close_all();
                    let _ = self.tx.send(FromWin::Closed(self.label.clone()));
                    return None;
                }
                ToWin::Pane(key, job) => {
                    let view = self.panes.borrow().views.get(&key).cloned();
                    match view {
                        Some(view) => job(&view),
                        None => self.panes.borrow_mut().waiting.entry(key).or_default().push(job),
                    }
                }
                ToWin::Open(spec) => self.make(spec),
                ToWin::Place(key, place) => {
                    let view = {
                        let mut panes = self.panes.borrow_mut();
                        panes.places.insert(key.clone(), place);
                        panes.views.get(&key).cloned().map(|view| (view, panes.bounds(&key)))
                    };
                    if let Some((view, bounds)) = view {
                        let _ = view.set_bounds(bounds);
                    }
                }
                ToWin::ClosePane(key) => {
                    let view = {
                        let mut panes = self.panes.borrow_mut();
                        panes.places.remove(&key);
                        panes.waiting.remove(&key);
                        panes.views.remove(&key)
                    };
                    if let Some(view) = view {
                        view.close();
                    }
                }
                ToWin::Run(job) => job(),
            }
        }
        let Some(events) = self.native.events(false) else {
            self.close_all();
            let _ = self.tx.send(FromWin::Closed(self.label.clone()));
            return None;
        };
        for event in events {
            if let Some(screen) = &self.screen {
                screen.borrow_mut().input(&event);
            }
            match event {
                Event::Resize(width, height) => {
                    busy = true;
                    {
                        let mut panes = self.panes.borrow_mut();
                        if width >= 1.0 && height >= 1.0 {
                            panes.client = (width as u32, height as u32);
                        }
                    }
                    self.panes.borrow().layout();
                    if let Some(screen) = &self.screen {
                        let client = self.panes.borrow().client;
                        screen.borrow_mut().resized(client.0, client.1, self.scale);
                    }
                    let _ = self.tx.send(FromWin::Input(self.label.clone(), Event::Resize(width, height)));
                }
                Event::Scale(scale) => {
                    busy = true;
                    self.scale = scale;
                    self.panes.borrow_mut().scale = scale;
                    self.panes.borrow().layout();
                    if let Some(screen) = &self.screen {
                        let client = self.panes.borrow().client;
                        screen.borrow_mut().resized(client.0, client.1, scale);
                    }
                    let _ = self.tx.send(FromWin::Input(self.label.clone(), Event::Scale(scale)));
                }
                Event::FileDrop(drop) => {
                    busy = true;
                    let _ = self.tx.send(FromWin::Input(self.label.clone(), Event::FileDrop(drop)));
                }
                _ => {}
            }
        }
        if let Some(screen) = self.screen.clone() {
            busy |= screen.borrow_mut().frame(&mut self.native);
        }
        Some(busy)
    }

    fn close_all(&mut self) {
        let views: Vec<Rc<Webview>> = self.panes.borrow_mut().views.drain().map(|(_, view)| view).collect();
        for view in views {
            view.close();
        }
        LOCAL.with(|local| local.borrow_mut().remove(&self.label));
    }
}

#[cfg(windows)]
fn clip_children(handle: Handle) {
    use crate::ffi::win::*;
    const GWL_STYLE: i32 = -16;
    const WS_CLIPCHILDREN: isize = 0x0200_0000;
    unsafe {
        let hwnd = handle.0 as Hwnd;
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_CLIPCHILDREN);
    }
}

#[derive(Default)]
struct Natives {
    #[cfg(not(windows))]
    workers: Vec<Worker>,
}

impl Natives {
    #[allow(clippy::too_many_arguments)]
    fn open(
        &mut self,
        label: String,
        title: String,
        width: u32,
        height: u32,
        transparent: bool,
        rx: mpsc::Receiver<ToWin>,
        own: mpsc::Sender<ToWin>,
        tx: mpsc::Sender<FromWin>,
    ) -> Result<(), String> {
        #[cfg(not(windows))]
        {
            self.workers.push(Worker::open(&label, &title, width, height, transparent, rx, own, tx)?);
            Ok(())
        }
        #[cfg(windows)]
        {
            let (opened_tx, opened) = mpsc::channel();
            std::thread::Builder::new()
                .name(format!("lwlaf-window-{label}"))
                .spawn(move || match Worker::open(&label, &title, width, height, transparent, rx, own, tx) {
                    Ok(mut worker) => {
                        let _ = opened_tx.send(Ok(()));
                        while let Some(busy) = worker.step() {
                            if !busy {
                                sysview::idle(Duration::from_millis(4));
                            }
                        }
                    }
                    Err(e) => {
                        let _ = opened_tx.send(Err(e));
                    }
                })
                .map_err(|e| e.to_string())?;
            opened.recv().map_err(|_| "the window thread ended".to_string())?
        }
    }

    fn step(&mut self) -> bool {
        #[cfg(not(windows))]
        {
            sysview::pump();
            let mut busy = false;
            self.workers.retain_mut(|w| match w.step() {
                Some(b) => {
                    busy |= b;
                    true
                }
                None => false,
            });
            busy
        }
        #[cfg(windows)]
        false
    }
}

fn open_child(ctx: &Arc<Ctx>, options: &Value) -> Result<Value, String> {
    let parent = options.get("parent").and_then(Value::as_str).ok_or("`parent` is missing")?.to_string();
    let label = options.get("label").and_then(Value::as_str).ok_or("`label` is missing")?.to_string();
    if label.contains('/') {
        return Err("a webview label cannot hold `/`".into());
    }
    let number = |key: &str| options.get(key).and_then(Value::as_f64);
    let place = (
        number("x").unwrap_or(0.0) as i32,
        number("y").unwrap_or(0.0) as i32,
        number("width").unwrap_or(400.0).max(1.0) as u32,
        number("height").unwrap_or(300.0).max(1.0) as u32,
    );
    let visible = options.get("visible").and_then(Value::as_bool).unwrap_or(true);
    let full = format!("{parent}/{label}");
    let mut windows = ctx.page.windows.lock().unwrap_or_else(|e| e.into_inner());
    let win = windows.get_mut(&parent).ok_or_else(|| format!("there is no window `{parent}`"))?;
    if win.children.iter().any(|(l, _)| *l == label) {
        return Err(format!("the window `{parent}` has a webview `{label}` already"));
    }
    win.children.push((label.clone(), Pane::new(place, visible)));
    let spec = Spec {
        key: label,
        label: full.clone(),
        options: options.clone(),
        ctx: ctx.clone(),
        place: Some(place),
        visible,
    };
    win.to.send(ToWin::Open(spec)).map_err(|_| format!("the window `{parent}` closed"))?;
    Ok(Value::from(full))
}

fn open(
    ctx: &Arc<Ctx>,
    natives: &mut Natives,
    from_tx: &mpsc::Sender<FromWin>,
    options: &Value,
) -> Result<Value, String> {
    if options.get("parent").is_some() {
        return open_child(ctx, options);
    }
    let limits = Limits::read(options);
    let label = options.get("label").and_then(Value::as_str).unwrap_or("main").to_string();
    if ctx.page.windows.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&label) {
        return Err(format!("a window `{label}` is open already"));
    }
    let size = |key: &str, default: u32| options.get(key).and_then(Value::as_u64).map(|v| v as u32).unwrap_or(default);
    let (width, height) = (size("width", 800), size("height", 600));
    let title = options.get("title").and_then(Value::as_str).unwrap_or("").to_string();
    let transparent = options.get("transparent").and_then(Value::as_bool).unwrap_or(false);
    let (to, rx) = mpsc::channel();
    ctx.page.windows.lock().unwrap_or_else(|e| e.into_inner()).insert(
        label.clone(),
        Win {
            to: to.clone(),
            handle: None,
            title: title.clone(),
            own_title: !title.is_empty(),
            fullscreen: Default::default(),
            state: None,
            main: Pane::new((0, 0, width, height), true),
            children: Vec::new(),
            limits,
            scale: 1.0,
        },
    );
    let _ = to.send(ToWin::Open(Spec {
        key: String::new(),
        label: label.clone(),
        options: options.clone(),
        ctx: ctx.clone(),
        place: None,
        visible: true,
    }));
    if let Err(e) = natives.open(label.clone(), title, width, height, transparent, rx, to.clone(), from_tx.clone()) {
        ctx.page.windows.lock().unwrap_or_else(|e| e.into_inner()).remove(&label);
        return Err(e);
    }
    if options.get("decorations") == Some(&Value::Bool(false)) {
        let _ = to.send(ToWin::Decorations(false));
    }
    Ok(Value::from(label))
}

pub fn run(
    builder: &crate::Builder,
    assets: Assets,
    data: PathBuf,
    setup: Option<Box<dyn FnOnce(&App) + Send>>,
) -> Result<i32, String> {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetProcessDpiAwarenessContext(context: isize) -> i32;
        }
        unsafe { SetProcessDpiAwarenessContext(-4) };
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("NRL_X11").is_none() {
        unsafe { std::env::set_var("NRL_X11", "1") };
    }
    let manifest = assets.manifest();
    let (loop_tx, loop_rx) = mpsc::channel();
    let (creates_tx, creates_rx) = mpsc::channel();
    let page = Arc::new(Page {
        windows: Mutex::new(HashMap::new()),
        loop_tx: Mutex::new(loop_tx),
        creates: Mutex::new(creates_tx),
        data: data.clone(),
        remember: builder.window_state,
    });
    let app = App::new(page.clone(), assets, data.clone(), builder);
    let ctx = Arc::new(Ctx {
        app: OnceLock::new(),
        page: page.clone(),
        hooks: builder.hooks.clone(),
        navigation: builder.navigation.clone(),
        page_load: builder.page_load.clone(),
        filter: builder.filter.clone(),
        cosmetic: builder.cosmetic.clone(),
        scripts: builder.scripts.clone(),
        protocols: builder.protocols.clone(),
        full: builder.full_protocols.clone(),
        devtools: builder.devtools,
        folder: builder.hooks.data_directory.clone().unwrap_or_else(|| data.join("webview")),
        csp: manifest.csp.clone(),
        smear: builder.smear.clone(),
    });
    let _ = ctx.app.set(app.clone());
    let (from_tx, from_rx) = mpsc::channel();
    #[cfg(target_os = "macos")]
    crate::menu::mac::listen_urls();
    let mut natives = Natives::default();
    let main = json!({ "label": "main", "url": manifest.entry, "title": manifest.window.title, "width": manifest.window.width, "height": manifest.window.height, "decorations": manifest.window.decorations, "min_width": manifest.window.min_width, "min_height": manifest.window.min_height, "resizable": manifest.window.resizable, "maximized": manifest.window.maximized, "transparent": manifest.window.transparent });
    let mut main = main;
    if ctx.smear.is_some() {
        main["url"] = Value::from("host.html");
        main["smear"] = Value::Bool(true);
        main["transparent"] = Value::Bool(false);
    }
    open(&ctx, &mut natives, &from_tx, &main)?;
    for extra in manifest.windows.iter().chain(&builder.windows) {
        if let Err(e) = open(&ctx, &mut natives, &from_tx, extra) {
            eprintln!("[lwlaf] window: {e}");
        }
    }
    if let Some(setup) = setup {
        let app = app.clone();
        std::thread::spawn(move || setup(&app));
    }
    let mut saved_at = Instant::now();
    let save_all = |page: &Page| {
        if page.remember {
            for (label, win) in page.windows.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                if let Some(state) = &win.state {
                    crate::lifecycle::state::save(&page.data, label, state.clone());
                }
            }
        }
    };
    loop {
        native::run_main_jobs();
        let mut busy = natives.step();
        while let Ok(out) = loop_rx.try_recv() {
            match out {
                Out::Exit(code) => {
                    save_all(&page);
                    return Ok(code);
                }
                Out::Title(title) => {
                    let _ = page.window("main", "setTitle", &json!({ "title": title }));
                }
                _ => {}
            }
        }
        while let Ok(create) = creates_rx.try_recv() {
            let _ = create.reply.send(open(&ctx, &mut natives, &from_tx, &create.options));
        }
        while let Ok(message) = from_rx.try_recv() {
            busy = true;
            match message {
                FromWin::Opened(label, handle) => {
                    if let Some(win) = page.windows.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&label) {
                        win.handle = handle;
                    }
                    #[cfg(windows)]
                    if let (true, Some(handle)) = (builder.hooks.close.is_some(), handle) {
                        closing::watch(handle, &label, &app);
                    }
                    if let (true, Some(handle)) = (page.remember, handle) {
                        restore(&data, &label, handle);
                    }
                    let maximized = page
                        .windows
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(&label)
                        .is_some_and(|w| w.limits.maximized);
                    if let (true, Some(handle)) = (maximized, handle) {
                        let _ = native::window_op(handle, "maximize", &Value::Null);
                    }
                    app.dispatch("lwlaf://window-created", json!({ "label": label }));
                }
                FromWin::Input(label, event) => match event {
                    Event::Scale(scale) => {
                        let mut windows = page.windows.lock().unwrap_or_else(|e| e.into_inner());
                        let Some(win) = windows.get_mut(&label) else { continue };
                        win.scale = scale;
                        let device = |v: u32| (v as f32 * scale).round() as u32;
                        let _ = win.to.send(ToWin::Limits(
                            (device(win.limits.min.0), device(win.limits.min.1)),
                            win.limits.fixed.is_none(),
                        ));
                        drop(windows);
                        app.emit_to(&label, "tauri://scale-change", json!({ "scaleFactor": scale }));
                    }
                    Event::Resize(w, h) => {
                        let scale =
                            page.windows.lock().unwrap_or_else(|e| e.into_inner()).get(&label).map_or(1.0, |w| w.scale);
                        let (width, height) = ((w / scale).round() as u32, (h / scale).round() as u32);
                        let back = page
                            .windows
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&label)
                            .filter(|_| !cfg!(windows))
                            .and_then(|win| Some((win.handle?, win.limits.correct(width, height)?)));
                        if let Some((handle, (width, height))) = back {
                            let _ = native::window_op(handle, "setSize", &json!({ "width": width, "height": height }));
                        }
                        app.emit_to(&label, "tauri://resize", json!({ "width": w, "height": h, "label": label }));
                    }
                    Event::FileDrop(drop) => {
                        let at = |p: &nrl::geometry::Point| json!({ "x": p.x, "y": p.y });
                        match drop {
                            FileDrop::Enter(p) => {
                                app.emit_to(&label, "tauri://drag-enter", json!({ "paths": [], "position": at(&p) }))
                            }
                            FileDrop::Over(p) => {
                                app.emit_to(&label, "tauri://drag-over", json!({ "position": at(&p) }))
                            }
                            FileDrop::Leave => app.emit_to(&label, "tauri://drag-leave", Value::Null),
                            FileDrop::Drop(p, paths) => {
                                app.emit_to(&label, "tauri://drag-drop", json!({ "paths": paths, "position": at(&p) }))
                            }
                        }
                    }
                    _ => {}
                },
                FromWin::Title(label, title) => {
                    if !label.contains('/') {
                        let mut windows = page.windows.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(win) = windows.get_mut(&label).filter(|w| !w.own_title) {
                            win.title = title.clone();
                            let _ = win.to.send(ToWin::Title(title));
                        }
                    }
                }
                FromWin::Crashed(label, reason) => {
                    if label == "main" {
                        return Err(reason);
                    }
                    eprintln!("[lwlaf] the page of `{label}` crashed: {reason}");
                    let _ = page.window(&label, "close", &Value::Null);
                }
                FromWin::Failed(label, reason) => {
                    eprintln!("[lwlaf] the webview of `{label}` did not start: {reason}");
                    if label == "main" {
                        return Err(reason);
                    }
                }
                FromWin::Closed(label) => {
                    let win = page.windows.lock().unwrap_or_else(|e| e.into_inner()).remove(&label);
                    if let Some(win) = win
                        && let (true, Some(state)) = (page.remember, win.state)
                    {
                        crate::lifecycle::state::save(&data, &label, state);
                    }
                    app.dispatch("tauri://destroyed", json!({ "label": label }));
                    if page.windows.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                        return Ok(0);
                    }
                }
            }
        }
        if page.remember && saved_at.elapsed() > Duration::from_secs(1) {
            saved_at = Instant::now();
            let handles: Vec<(String, Handle)> = page
                .windows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter_map(|(l, w)| Some((l.clone(), w.handle?)))
                .collect();
            for (label, handle) in handles {
                let state = snapshot(handle);
                if let Some(win) = page.windows.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&label) {
                    win.state = state.or(win.state.take());
                }
            }
        }
        if !busy {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}
