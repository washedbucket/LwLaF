//! Webviews inside a window, and what both builders (`WebviewBuilder`, `WebviewWindowBuilder`) set on a webview:
//! its profile and proxy, scripts, the page shield and the handlers for navigation, popups, downloads and loads.

use crate::{AppHandle, Result, Runtime, Url, WebviewUrl, WebviewWindow, Wry};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub use crate::Webview;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageLoadEvent {
    Started,
    Finished,
}

pub struct PageLoadPayload<'a> {
    url: &'a Url,
    event: PageLoadEvent,
}

impl PageLoadPayload<'_> {
    pub fn url(&self) -> &Url {
        self.url
    }

    pub fn event(&self) -> PageLoadEvent {
        self.event
    }
}

/// What a page asked of its new window (`window.open`'s features); none of it is known here.
#[derive(Debug, Clone, Default)]
pub struct NewWindowFeatures {}

#[non_exhaustive]
pub enum NewWindowResponse<R: Runtime = Wry> {
    /// Opens the address in a new window of the app.
    Allow,
    Deny,
    /// The handler opened a window itself.
    Create {
        window: WebviewWindow<R>,
    },
}

#[non_exhaustive]
pub enum DownloadEvent<'a> {
    /// A download starts: `destination` may be changed; false cancels it.
    Requested {
        url: Url,
        destination: &'a mut PathBuf,
    },
    Finished {
        url: Url,
        path: Option<PathBuf>,
        success: bool,
    },
}

type Navigation = Arc<dyn Fn(&Url) -> bool + Send + Sync>;
type PageLoad = Arc<dyn Fn(&lwlaf::App, &str, PageLoadEvent, &Url) + Send + Sync>;
/// True to allow the new window.
type NewWindow = Arc<dyn Fn(&lwlaf::App, &str, Url) -> bool + Send + Sync>;
type Download = Arc<dyn for<'e> Fn(&lwlaf::App, &str, DownloadEvent<'e>) -> bool + Send + Sync>;
type Block = Arc<dyn Fn(&str, &str, &str) -> bool + Send + Sync>;
type Cosmetic = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Default, Clone)]
struct Handlers {
    page_load: Option<PageLoad>,
    new_window: Option<NewWindow>,
    download: Option<Download>,
}

/// What a builder collected, applied when the webview is made.
#[derive(Default)]
pub(crate) struct Settings {
    pub options: Map<String, Value>,
    pub(crate) scripts: Vec<String>,
    handlers: Handlers,
    pub(crate) navigation: Option<Navigation>,
    pub(crate) shield: Option<(Block, Cosmetic)>,
}

/// The handlers of each webview, by its LwLaF label (`window` or `window/child`).
static HANDLERS: Mutex<Option<HashMap<String, Handlers>>> = Mutex::new(None);
/// The webview that loaded a page last, and which webview each running download belongs to.
static LATEST: Mutex<String> = Mutex::new(String::new());
static DOWNLOADS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn handlers(label: &str) -> Handlers {
    HANDLERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|h| h.get(label)).cloned().unwrap_or_default()
}

impl Settings {
    pub(crate) fn url(&mut self, url: &WebviewUrl) {
        let url = match url {
            WebviewUrl::App(path) => path.to_string_lossy().replace('\\', "/"),
            WebviewUrl::External(url) | WebviewUrl::CustomProtocol(url) => url.to_string(),
        };
        self.options.insert("url".into(), Value::from(url));
    }

    /// Applies the settings to the webview `label` (LwLaF's, `window` or `window/child`) about to be made.
    pub(crate) fn apply(mut self, app: &lwlaf::App, label: &str) {
        if !self.scripts.is_empty() {
            self.options.insert("initScripts".into(), json!(self.scripts));
        }
        if let Some((block, cosmetic)) = self.shield.take() {
            app.set_shield(move |a, o, d| block(a, o, d), move |u| cosmetic(u));
        }
        if let Some(allow) = self.navigation.take() {
            app.guard_navigation(label, move |url| Url::parse(url).map(|u| allow(&u)).unwrap_or(false));
        }
        let mut all = HANDLERS.lock().unwrap_or_else(|e| e.into_inner());
        all.get_or_insert_with(HashMap::new).insert(label.to_string(), self.handlers);
    }
}

// The settings both builders share.
macro_rules! settings_methods {
    ($runtime:ident) => {
        fn set(mut self, key: &str, value: serde_json::Value) -> Self {
            self.settings.options.insert(key.into(), value);
            self
        }

        /// Runs before the page's own scripts. Current limit: the script is added to the page's document; frames of the
        /// page get it when the host runs scripts in every frame.
        pub fn initialization_script(mut self, script: impl Into<String>) -> Self {
            let script = script.into();
            if !script.is_empty() {
                self.settings.scripts.push(script);
            }
            self
        }

        pub fn initialization_script_for_all_frames(self, script: impl Into<String>) -> Self {
            self.initialization_script(script)
        }

        pub fn user_agent(self, agent: &str) -> Self {
            self.set("userAgent", serde_json::json!(agent))
        }

        /// `http://host:port`, `socks5://host:port` or `socks5h://host:port`; this webview's own host process.
        pub fn proxy_url(self, url: $crate::Url) -> Self {
            self.set("proxy", serde_json::json!(url.as_str().trim_end_matches('/')))
        }

        /// Where this webview keeps cookies and storage; its own host process.
        pub fn data_directory(self, folder: std::path::PathBuf) -> Self {
            self.set("dataDirectory", serde_json::json!(folder.to_string_lossy()))
        }

        pub fn isolated(self, on: bool) -> Self {
            self.set("isolated", serde_json::json!(on))
        }

        pub fn incognito(self, on: bool) -> Self {
            self.set("incognito", serde_json::json!(on))
        }

        /// The page shield (`block` is asked about every request as (address, page origin, Fetch destination), true
        /// blocks it; `cosmetic` answers the shield script's addresses with element-hiding CSS).
        /// Current limit: one shield for the whole app, the last one set wins.
        pub fn shield(
            mut self,
            block: impl Fn(&str, &str, &str) -> bool + Send + Sync + 'static,
            cosmetic: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
        ) -> Self {
            self.settings.shield = Some((std::sync::Arc::new(block), std::sync::Arc::new(cosmetic)));
            self
        }

        pub fn background_color(self, color: $crate::window::Color) -> Self {
            self.set("backgroundColor", serde_json::json!([color.0, color.1, color.2, color.3]))
        }

        /// Asked before a top-level navigation; false blocks it.
        /// Current limit: the host does not say which webview navigates, so the guards of the webviews whose page has the
        /// initiating origin answer, or all of them when none has.
        pub fn on_navigation(mut self, handler: impl Fn(&$crate::Url) -> bool + Send + Sync + 'static) -> Self {
            self.settings.navigation = Some(std::sync::Arc::new(handler));
            self
        }

        pub fn on_page_load(
            mut self,
            handler: impl Fn(&$crate::webview::Webview<$runtime>, $crate::webview::PageLoadPayload<'_>)
            + Send
            + Sync
            + 'static,
        ) -> Self {
            self.settings.handlers_page_load(move |app, label, event, url| {
                handler(
                    &$crate::webview::Webview::<$runtime>::of(app, label),
                    $crate::webview::PageLoadPayload::new(url, event),
                )
            });
            self
        }

        pub fn on_new_window(
            mut self,
            handler: impl Fn(
                $crate::Url,
                $crate::webview::NewWindowFeatures,
            ) -> $crate::webview::NewWindowResponse<$runtime>
            + Send
            + Sync
            + 'static,
        ) -> Self {
            self.settings.handlers_new_window(move |_, _, url| {
                matches!(
                    handler(url, $crate::webview::NewWindowFeatures::default()),
                    $crate::webview::NewWindowResponse::Allow
                )
            });
            self
        }

        /// A download of a page of this webview. Current limit: the host does not say which webview downloads, so it is
        /// the one that loaded a page last.
        pub fn on_download(
            mut self,
            handler: impl for<'e> Fn(&$crate::webview::Webview<$runtime>, $crate::webview::DownloadEvent<'e>) -> bool
            + Send
            + Sync
            + 'static,
        ) -> Self {
            // LwLaF's DevTools are the app's (`Builder::devtools`), not each webview's.
            self.settings.handlers_download(move |app, label, event| {
                handler(&$crate::webview::Webview::<$runtime>::of(app, label), event)
            });
            self
        }

        pub fn devtools(self, _on: bool) -> Self {
            self
        }

        /// WebView2 extensions: the app's `extensions` permission loads them.
        pub fn browser_extensions_enabled(self, _on: bool) -> Self {
            self
        }

        pub fn extensions_path(self, folder: std::path::PathBuf) -> Self {
            self.set("extensions", serde_json::json!(folder.to_string_lossy()))
        }

        pub fn accept_first_mouse(self, _on: bool) -> Self {
            self
        }

        pub fn focused(self, _on: bool) -> Self {
            self
        }
    };
}
pub(crate) use settings_methods;

impl Settings {
    pub(crate) fn handlers_page_load(
        &mut self,
        f: impl Fn(&lwlaf::App, &str, PageLoadEvent, &Url) + Send + Sync + 'static,
    ) {
        self.handlers.page_load = Some(Arc::new(f));
    }

    pub(crate) fn handlers_new_window(&mut self, f: impl Fn(&lwlaf::App, &str, Url) -> bool + Send + Sync + 'static) {
        self.handlers.new_window = Some(Arc::new(f));
    }

    pub(crate) fn handlers_download(
        &mut self,
        f: impl for<'e> Fn(&lwlaf::App, &str, DownloadEvent<'e>) -> bool + Send + Sync + 'static,
    ) {
        self.handlers.download = Some(Arc::new(f));
    }
}

impl<'a> PageLoadPayload<'a> {
    pub(crate) fn new(url: &'a Url, event: PageLoadEvent) -> Self {
        PageLoadPayload { url, event }
    }
}

impl<R: Runtime> Webview<R> {
    pub(crate) fn of(app: &lwlaf::App, label: &str) -> Webview<R> {
        WebviewWindow { handle: AppHandle::from_lwlaf(app), label: label.to_string() }
    }
}

/// A webview to add to a window with `Window::add_child`.
pub struct WebviewBuilder<R: Runtime = Wry> {
    label: String,
    pub(crate) settings: Settings,
    runtime: PhantomData<fn() -> R>,
}

impl<R: Runtime> WebviewBuilder<R> {
    pub fn new(label: impl Into<String>, url: WebviewUrl) -> Self {
        let mut settings = Settings::default();
        settings.url(&url);
        WebviewBuilder { label: label.into(), settings, runtime: PhantomData }
    }

    settings_methods!(R);

    pub fn transparent(self, on: bool) -> Self {
        self.set("transparent", json!(on))
    }

    pub fn auto_resize(self) -> Self {
        self
    }

    /// Adds the webview to `window` (a LwLaF window label) at a place and size in logical pixels.
    pub(crate) fn add_to(
        mut self,
        handle: &AppHandle<R>,
        window: &str,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<Webview<R>> {
        let full = format!("{window}/{}", self.label);
        for (key, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            self.settings.options.insert(key.into(), json!(value.round()));
        }
        let options = Value::Object(self.settings.options.clone());
        self.settings.apply(&handle.app, &full);
        handle.app.create_webview(window, &self.label, options).map_err(crate::Error)?;
        Ok(Webview::of(&handle.app, &full))
    }
}

/// The page load events of every webview go to its handler.
pub(crate) fn page_load(app: &lwlaf::App, label: &str, load: lwlaf::PageLoad, url: &str) {
    *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = label.to_string();
    let (Some(handler), Ok(url)) = (handlers(label).page_load, Url::parse(url)) else { return };
    handler(
        app,
        label,
        if load == lwlaf::PageLoad::Started { PageLoadEvent::Started } else { PageLoadEvent::Finished },
        &url,
    );
}

pub(crate) fn new_window(app: &lwlaf::App, label: &str, url: &str) -> lwlaf::NewWindow {
    let (Some(handler), Ok(url)) = (handlers(label).new_window, Url::parse(url)) else {
        return lwlaf::NewWindow::Allow;
    };
    if handler(app, label, url) { lwlaf::NewWindow::Allow } else { lwlaf::NewWindow::Deny }
}

pub(crate) fn download(app: &lwlaf::App, event: lwlaf::Download) -> bool {
    let latest = LATEST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let all = HANDLERS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    match event {
        lwlaf::Download::Requested { url, destination } => {
            let label = if all.get(&latest).is_some_and(|h| h.download.is_some()) {
                Some(latest)
            } else {
                all.iter().find(|(_, h)| h.download.is_some()).map(|(l, _)| l.clone())
            };
            let (Some(label), Ok(parsed)) = (label, Url::parse(url)) else { return true };
            DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner()).push((url.to_string(), label.clone()));
            let Some(handler) = all.get(&label).and_then(|h| h.download.clone()) else { return true };
            handler(app, &label, DownloadEvent::Requested { url: parsed, destination })
        }
        lwlaf::Download::Finished { url, path, success } => {
            let label = {
                let mut running = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
                running.iter().position(|(u, _)| u == url).map(|at| running.remove(at).1)
            };
            let (Some(label), Ok(parsed)) = (label, Url::parse(url)) else { return true };
            let Some(handler) = all.get(&label).and_then(|h| h.download.clone()) else { return true };
            handler(app, &label, DownloadEvent::Finished { url: parsed, path, success })
        }
    }
}

impl<R: Runtime> WebviewWindow<R> {
    /// The label Tauri code knows the webview by: a child's own, without its window's.
    pub(crate) fn short(&self) -> &str {
        self.label.rsplit('/').next().unwrap_or(&self.label)
    }

    pub fn navigate(&self, url: Url) -> Result<()> {
        self.op("loadUrl", json!({ "url": url.to_string() })).map(drop)
    }

    pub fn url(&self) -> Result<Url> {
        let value = self.op("url", Value::Null)?;
        Url::parse(value.as_str().unwrap_or("")).map_err(|e| crate::Error(e.to_string()))
    }

    pub fn reload(&self) -> Result<()> {
        self.op("reload", Value::Null).map(drop)
    }

    pub fn go_back(&self) -> Result<()> {
        self.op("back", Value::Null).map(drop)
    }

    pub fn go_forward(&self) -> Result<()> {
        self.op("forward", Value::Null).map(drop)
    }

    pub fn set_size(&self, size: crate::LogicalSize<f64>) -> Result<()> {
        self.op("setSize", json!({ "width": size.width.round(), "height": size.height.round() })).map(drop)
    }

    pub fn set_position(&self, position: crate::LogicalPosition<f64>) -> Result<()> {
        self.op("setPosition", json!({ "x": position.x.round(), "y": position.y.round() })).map(drop)
    }

    pub fn inner_size(&self) -> Result<crate::window::PhysicalSize<u32>> {
        let size = self.op("size", Value::Null)?;
        let get = |key: &str| size.get(key).and_then(Value::as_f64).unwrap_or(0.0) as u32;
        Ok(crate::window::PhysicalSize { width: get("width"), height: get("height") })
    }

    /// Adds a webview to this window at a place and size in logical pixels.
    pub fn add_child(
        &self,
        builder: WebviewBuilder<R>,
        position: crate::LogicalPosition<f64>,
        size: crate::LogicalSize<f64>,
    ) -> Result<Webview<R>> {
        builder.add_to(&self.handle, &self.label, position.x, position.y, size.width, size.height)
    }

    pub fn webviews(&self) -> Vec<Webview<R>> {
        let prefix = format!("{}/", self.label);
        self.handle.webviews().into_iter().filter(|(_, w)| w.label.starts_with(&prefix)).map(|(_, w)| w).collect()
    }
}

impl<R: Runtime> AppHandle<R> {
    /// Every webview and window, by the label Tauri code knows it by.
    pub fn webviews(&self) -> HashMap<String, Webview<R>> {
        let all = self.app.window("main", "webviews", Value::Null).ok();
        all.as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|full| (full.rsplit('/').next().unwrap_or(full).to_string(), self.window(full)))
            .collect()
    }
}

impl<R: Runtime> crate::App<R> {
    pub fn webviews(&self) -> HashMap<String, Webview<R>> {
        self.handle.webviews()
    }
}
