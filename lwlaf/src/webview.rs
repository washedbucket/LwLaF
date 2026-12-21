//! What wry gives a page, on top of the lwlaf bridge: window.ipc.postMessage, and the new-window, download and
//! page-start hooks the app asked for (window.__LWLAF_HOOKS__ says which). Put into every view after the bridge.

use crate::app::App;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

/// A request to a custom protocol.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// The whole address, `name://rest`.
    pub uri: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The window (`"window"` or `"window/child"`) that asked; empty when none did (a worker).
    pub window: String,
}

/// The answer to one.
#[derive(Debug, Clone, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn ok(content_type: &str, body: impl Into<Vec<u8>>) -> Response {
        Response { status: 200, headers: vec![("content-type".into(), content_type.into())], body: body.into() }
    }

    pub fn not_found() -> Response {
        Response { status: 404, ..Default::default() }
    }

    pub fn header(mut self, name: &str, value: &str) -> Response {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Where an asynchronous protocol handler sends its answer, from any thread.
pub struct Responder(mpsc::Sender<Response>);

impl Responder {
    pub(crate) fn new(sender: mpsc::Sender<Response>) -> Responder {
        Responder(sender)
    }
}

impl Responder {
    pub fn respond(self, response: Response) {
        let _ = self.0.send(response);
    }
}

pub type Protocol = Arc<dyn Fn(Request, Responder) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLoad {
    Started,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewWindow {
    /// Opens the address in a new window of the app.
    Allow,
    Deny,
}

/// Downloads the page starts. `Requested` may change the destination (the user's Downloads folder by default)
/// and returns false to cancel.
pub enum Download<'a> {
    Requested { url: &'a str, destination: &'a mut PathBuf },
    Finished { url: &'a str, path: Option<PathBuf>, success: bool },
}

pub type IpcHandler = Arc<dyn Fn(&App, &str, String) + Send + Sync>;
pub type NewWindowHandler = Arc<dyn Fn(&App, &str, &str) -> NewWindow + Send + Sync>;
pub type DownloadHandler = Arc<dyn Fn(&App, Download) -> bool + Send + Sync>;
pub type PageLoadHandler = Arc<dyn Fn(&App, &str, PageLoad, &str) + Send + Sync>;

/// The handlers and defaults of [`crate::Builder`] that belong to the webview.
#[derive(Default, Clone)]
pub struct Hooks {
    /// `window.ipc.postMessage(text)`: the app, the window's label, the text.
    pub ipc: Option<IpcHandler>,
    /// `window.open` and `target=_blank` links: the app, the window's label, the address.
    pub new_window: Option<NewWindowHandler>,
    pub download: Option<DownloadHandler>,
    /// The app, the window's label, started or finished, the address.
    pub page_load: Option<PageLoadHandler>,
    pub user_agent: Option<String>,
    /// A CSS colour behind the page.
    pub background: Option<String>,
    /// Where cookies and storage live; the app's `webview` folder when `None`.
    pub data_directory: Option<PathBuf>,
    /// Nothing is kept between runs: a fresh temporary profile.
    pub incognito: bool,
    /// `http://host:port`, `socks5://host:port` or `socks5h://host:port`.
    pub proxy: Option<String>,
    /// Extra command-line switches for the system webview (`--autoplay-policy=no-user-gesture-required`).
    pub args: Vec<String>,
    pub extensions: Option<PathBuf>,
    /// Asked when a window is about to close: true keeps it open.
    pub close: Option<std::sync::Arc<dyn Fn(&App, &str) -> bool + Send + Sync>>,
}

/// The scripts one view gets after the bridge: the hook flags, wry's page side, the user agent, the background,
/// and the window's own `initScripts`.
pub fn scripts(hooks: &Hooks, options: &Value) -> Vec<String> {
    let flags = json!({ "newWindow": hooks.new_window.is_some(), "download": hooks.download.is_some(), "pageLoad": hooks.page_load.is_some() });
    let mut out = vec![
        format!("Object.defineProperty(window, '__LWLAF_HOOKS__', {{ value: {flags} }});"),
        include_str!("webview.js").to_string(),
    ];
    if let Some(agent) = options.get("userAgent").and_then(Value::as_str).or(hooks.user_agent.as_deref()) {
        out.push(user_agent_script(agent));
    }
    if let Some(color) = options.get("backgroundColor").and_then(css_color).or_else(|| hooks.background.clone()) {
        out.push(background_script(&color));
    }
    out.extend(
        options
            .get("initScripts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string),
    );
    out
}

/// `#rrggbbaa`-less CSS from `"red"`, `"#336699"` or `[r, g, b, a]` (0 to 255).
pub fn css_color(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_string());
    }
    let parts = value.as_array()?;
    let n = |i: usize| parts.get(i).and_then(Value::as_f64);
    Some(format!("rgba({},{},{},{})", n(0)?, n(1)?, n(2)?, n(3).unwrap_or(255.0) / 255.0))
}

/// What a page sees as `navigator.userAgent`; the header itself is the host's (`Host::set_user_agent`).
pub fn user_agent_script(agent: &str) -> String {
    let agent = Value::from(agent);
    format!(
        "(() => {{ const ua = {agent}; for (const key of ['userAgent', 'appVersion']) Object.defineProperty(Navigator.prototype, key, {{ get: () => key === 'userAgent' ? ua : ua.replace(/^Mozilla\\//, ''), configurable: true }}); }})();"
    )
}

/// Current limit: a rule on the root element, which the page's own background overrides.
pub fn background_script(color: &str) -> String {
    let rule = Value::from(format!("html {{ background-color: {color}; }}"));
    format!(
        "(() => {{ const style = document.createElement('style'); style.textContent = {rule}; document.documentElement.appendChild(style); }})();"
    )
}

/// Current limit: CSS `zoom` on the root element, re-applied after each load; text-only and per-page zoom of the host
/// would need a host call.
pub fn zoom_script(factor: f64) -> String {
    format!("document.documentElement && (document.documentElement.style.zoom = '{factor}');")
}

/// Cookies the page can set from script (not HttpOnly ones).
pub fn set_cookie_script(cookie: &Value) -> Result<String, String> {
    let text = |key: &str| cookie.get(key).and_then(Value::as_str);
    let mut line = format!("{}={}", text("name").ok_or("`name` is missing")?, text("value").unwrap_or(""));
    if let Some(path) = text("path") {
        line.push_str(&format!("; path={path}"));
    }
    if let Some(domain) = text("domain") {
        line.push_str(&format!("; domain={domain}"));
    }
    if let Some(expires) = cookie.get("expires").and_then(Value::as_u64) {
        line.push_str(&format!(
            "; max-age={}",
            expires.saturating_sub(
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
            )
        ));
    }
    if cookie.get("secure").and_then(Value::as_bool) == Some(true) {
        line.push_str("; secure");
    }
    if let Some(same_site) = text("sameSite") {
        line.push_str(&format!("; samesite={same_site}"));
    }
    Ok(format!("document.cookie = {};", Value::from(line)))
}

pub fn delete_cookie_script(cookie: &Value) -> Result<String, String> {
    let mut gone = cookie.clone();
    gone["value"] = Value::from("");
    gone["expires"] = Value::from(1);
    let script = set_cookie_script(&gone)?;
    Ok(script.replace("max-age=0", "max-age=0; expires=Thu, 01 Jan 1970 00:00:00 GMT"))
}

/// Forgets what script can reach (local and session storage, caches, IndexedDB, service workers); the cookies go
/// with the host's jar.
pub const CLEAR_SCRIPT: &str = "(async () => { try { for (const c of document.cookie.split(';')) { const n = c.split('=')[0].trim(); if (n) document.cookie = n + '=; max-age=0; path=/'; } localStorage.clear(); sessionStorage.clear(); for (const k of await caches.keys()) await caches.delete(k); for (const d of (await indexedDB.databases())) indexedDB.deleteDatabase(d.name); for (const r of await navigator.serviceWorker.getRegistrations()) await r.unregister(); } catch (e) {} return true; })()";

/// A cookie of the host's jar as the frontend sees it.
pub fn cookie_json(c: &sysview::Cookie) -> Value {
    let same_site = ["None", "Lax", "Strict"].get(c.same_site as usize).copied().unwrap_or("Lax");
    json!({ "name": c.name, "value": c.value, "domain": c.domain, "hostOnly": !c.domain.starts_with('.'), "path": c.path, "secure": c.secure, "httpOnly": c.http_only, "sameSite": same_site, "expires": c.expires })
}

/// `a=b; c=d` from `document.cookie` as cookie objects of `host`.
pub fn page_cookies(header: &str, host: &str) -> Vec<Value> {
    header
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .map(|(name, value)| json!({ "name": name, "value": value, "domain": host, "path": "/", "httpOnly": false }))
        .collect()
}

static POPUPS: AtomicU32 = AtomicU32::new(1);

/// Takes the events the page-side shim sends; true when the app's hooks consumed it.
pub fn internal(app: &App, hooks: &Hooks, window: &str, event: &str, payload: &Value) -> bool {
    let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    match event {
        "lwlaf://cursor" => {
            let _ = app.window(window, "setCursor", payload.clone());
            true
        }
        "lwlaf://ime" => {
            let _ = app.window(window, "setImeArea", payload.clone());
            true
        }
        "lwlaf://page-start" if hooks.page_load.is_some() => {
            if let Some(handler) = &hooks.page_load {
                handler(app, window, PageLoad::Started, &text("url"));
            }
            true
        }
        "lwlaf://new-window" if hooks.new_window.is_some() => {
            popup(app, hooks, window, &text("url"));
            true
        }
        "lwlaf://download" if hooks.download.is_some() => {
            let (app, handler, payload) = (app.clone(), hooks.download.clone(), payload.clone());
            std::thread::spawn(move || {
                if let Some(handler) = handler {
                    download(&app, &handler, &payload);
                }
            });
            true
        }
        _ => false,
    }
}

/// A page asked for a new window: the app's handler says whether it opens.
pub fn popup(app: &App, hooks: &Hooks, window: &str, url: &str) {
    let (app, handler, window, url) = (app.clone(), hooks.new_window.clone(), window.to_string(), url.to_string());
    // Opening a window waits for the window loop, so this runs beside it.
    std::thread::spawn(move || {
        if let Some(handler) = handler
            && handler(&app, &window, &url) == NewWindow::Allow
        {
            let label = format!("popup-{}", POPUPS.fetch_add(1, Ordering::Relaxed));
            let _ = app.create_window(&label, json!({ "url": url }));
        }
    });
}

/// Where the host puts a download the app has seen (`None` cancels it): the user's Downloads folder by default.
pub fn download_target(app: &App, handler: &DownloadHandler, url: &str, filename: &str) -> Option<PathBuf> {
    let folder = crate::acl::variable("DOWNLOAD", app.data_dir()).unwrap_or_else(|| app.data_dir().join("downloads"));
    let mut destination = folder.join(safe_name(filename));
    handler(app, Download::Requested { url, destination: &mut destination }).then_some(destination)
}

/// A file name that cannot leave its folder.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").trim().replace(':', "_");
    if base.is_empty() || base == ".." || base == "." { "download".into() } else { base }
}

fn download(app: &App, handler: &DownloadHandler, payload: &Value) {
    let url = payload.get("url").and_then(Value::as_str).unwrap_or("").to_string();
    let name = safe_name(payload.get("filename").and_then(Value::as_str).unwrap_or(""));
    let folder = crate::acl::variable("DOWNLOAD", app.data_dir()).unwrap_or_else(|| app.data_dir().join("downloads"));
    let mut destination = folder.join(name);
    if !handler(app, Download::Requested { url: &url, destination: &mut destination }) {
        return;
    }
    let bytes = match payload.get("data").and_then(Value::as_str) {
        Some(data) => extras::encoding::base64_decode(data).map_err(|e| e.to_string()),
        None if url.starts_with("http://") || url.starts_with("https://") => {
            crate::app::http("GET", &url, &[], None, 512 << 20).and_then(|(status, _, body)| {
                if (200..300).contains(&status) { Ok(body) } else { Err(format!("the server answered {status}")) }
            })
        }
        None => Err(format!("{url} cannot be downloaded")),
    };
    let saved = bytes.and_then(|bytes| {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&destination, bytes).map_err(|e| e.to_string())
    });
    match saved {
        Ok(()) => handler(app, Download::Finished { url: &url, path: Some(destination), success: true }),
        Err(e) => {
            eprintln!("[lwlaf] download of {url}: {e}");
            handler(app, Download::Finished { url: &url, path: None, success: false })
        }
    };
}
