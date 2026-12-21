//! This file is the macOS and iOS web view backend of the `sysview` crate. It creates a WebKit web view in a parent window, handles navigation decisions and custom scheme answers through Objective-C delegate classes, and sets up the web data store and proxy settings. The backend uses the raw bindings in `objc.rs`.
//!
//!
//! - `State` and `state_of`: the state held by the delegate object.
//! - `decide(block, policy)`: returns a navigation decision to WebKit.
//! - `answer_task(task, response)`: sends a response to a custom scheme task.
//! - `delegate_class`: creates the Objective-C class that receives WebKit callbacks.
//! - `container` and `data_store`: the view container and the web data store.
//! - `fnv(bytes)`: a hash used to name the data store.
//! - `proxy_configuration(proxy)`: turns a proxy address into a configuration object.
//! - `Webview` and its methods: the same operations as the other backends.

#![allow(unused_unsafe)]

mod objc;

use crate::{Action, Bounds, Config, Cookie, Done, Handlers, Request, Response};
use objc::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::rc::Rc;

pub fn pump() {}

pub fn extensions_supported() -> bool {
    !class("WKWebExtensionController").is_null() && !class("WKWebExtension").is_null()
}

struct State {
    handlers: Handlers,
    post: Option<crate::Post>,
    label_view: Cell<Id>,
    downloads: RefCell<HashMap<usize, (String, PathBuf)>>,
}

unsafe fn state_of<'a>(this: Id) -> &'a State {
    unsafe { &*(get_state(this) as *const State) }
}

unsafe fn decide(block: Id, policy: isize) {
    unsafe { call_block_value(block, policy) }
}

extern "C" fn did_receive(this: Id, _: Sel, _: Id, message: Id) {
    unsafe {
        let body = send!(message, "body"; Id);
        let text = ns_to_string(body);
        (state_of(this).handlers.message)(text);
    }
}

extern "C" fn decide_action(this: Id, _: Sel, _: Id, action: Id, handler: Id) {
    unsafe {
        let state = state_of(this);
        let request = send!(action, "request"; Id);
        let url = ns_to_string(send!(send!(request, "URL"; Id), "absoluteString"; Id));
        if responds(action, "shouldPerformDownload") && send!(action, "shouldPerformDownload"; bool) {
            decide(handler, 2);
            return;
        }
        let frame = send!(action, "targetFrame"; Id);
        if !frame.is_null() && !send!(frame, "isMainFrame"; bool) {
            decide(handler, 1);
            return;
        }
        let user = send!(action, "navigationType"; isize) == 0;
        decide(handler, if (state.handlers.navigating)(&url, user) { 1 } else { 0 });
    }
}

extern "C" fn decide_response(_: Id, _: Sel, _: Id, response: Id, handler: Id) {
    unsafe {
        let shows = send!(response, "canShowMIMEType"; bool);
        decide(handler, if shows { 1 } else { 2 });
    }
}

extern "C" fn finished(this: Id, _: Sel, view: Id, _: Id) {
    unsafe {
        let state = state_of(this);
        let url = ns_to_string(send!(send!(view, "URL"; Id), "absoluteString"; Id));
        (state.handlers.title)(&ns_to_string(send!(view, "title"; Id)));
        (state.handlers.loaded)(&url, true);
    }
}

extern "C" fn failed(this: Id, _: Sel, view: Id, _: Id) {
    unsafe {
        let state = state_of(this);
        let url = ns_to_string(send!(send!(view, "URL"; Id), "absoluteString"; Id));
        (state.handlers.loaded)(&url, false);
    }
}

extern "C" fn terminated(this: Id, _: Sel, _: Id) {
    unsafe { (state_of(this).handlers.crashed)("the page's process ended") };
}

extern "C" fn create_view(this: Id, _: Sel, _: Id, _: Id, action: Id, _: Id) -> Id {
    unsafe {
        let request = send!(action, "request"; Id);
        let url = ns_to_string(send!(send!(request, "URL"; Id), "absoluteString"; Id));
        (state_of(this).handlers.new_window)(&url);
    }
    null_mut()
}

extern "C" fn became_download(this: Id, _: Sel, _: Id, _: Id, download: Id) {
    unsafe { send!(download, "setDelegate:", this => Id; ()) };
}

extern "C" fn destination(this: Id, _: Sel, download: Id, response: Id, suggested: Id, handler: Id) {
    unsafe {
        let state = state_of(this);
        let url = ns_to_string(send!(send!(response, "URL"; Id), "absoluteString"; Id));
        let name = ns_to_string(suggested);
        let mut path = std::env::temp_dir().join(if name.is_empty() { "download".to_string() } else { name });
        if !(state.handlers.download)(&url, &mut path) {
            call_block_value(handler, 0);
            return;
        }
        state.downloads.borrow_mut().insert(download as usize, (url, path.clone()));
        call_block_value(
            handler,
            send!(class("NSURL"), "fileURLWithPath:", ns_string(&path.to_string_lossy()) => Id; Id) as isize,
        );
    }
}

extern "C" fn download_done(this: Id, _: Sel, download: Id) {
    unsafe {
        let state = state_of(this);
        if let Some((url, path)) = state.downloads.borrow_mut().remove(&(download as usize)) {
            (state.handlers.downloaded)(&url, Some(path), true);
        }
    }
}

extern "C" fn download_failed(this: Id, _: Sel, download: Id, _: Id, _: Id) {
    unsafe {
        let state = state_of(this);
        if let Some((url, _)) = state.downloads.borrow_mut().remove(&(download as usize)) {
            (state.handlers.downloaded)(&url, None, false);
        }
    }
}

extern "C" fn start_task(this: Id, _: Sel, _: Id, task: Id) {
    unsafe {
        let state = state_of(this);
        let request = send!(task, "request"; Id);
        let url = ns_to_string(send!(send!(request, "URL"; Id), "absoluteString"; Id));
        let method = ns_to_string(send!(request, "HTTPMethod"; Id));
        let body = ns_to_bytes(send!(request, "HTTPBody"; Id));
        let headers = ns_dictionary_pairs(send!(request, "allHTTPHeaderFields"; Id));
        let asked = Request { method, url, headers, body, top_level: false, destination: "" };
        let kept = retain(task) as usize;
        let post = state.post.clone();
        let reply: crate::Reply = Box::new(move |response| {
            let job = move || answer_task(kept as Id, response);
            match post {
                Some(post) => post(Box::new(job)),
                None => job(),
            }
        });
        match (state.handlers.request)(asked, reply) {
            Action::Respond(response) => answer_task(kept as Id, response),
            Action::Block => answer_task(kept as Id, Response { status: 403, ..Default::default() }),
            Action::Pass => answer_task(kept as Id, Response { status: 404, ..Default::default() }),
            Action::Later => {}
        }
    }
}

extern "C" fn stop_task(_: Id, _: Sel, _: Id, _: Id) {}

unsafe fn answer_task(task: Id, response: Response) {
    unsafe {
        let request = send!(task, "request"; Id);
        let url = send!(request, "URL"; Id);
        let headers = ns_dictionary(&response.headers);
        let status = if response.status == 0 { 200 } else { response.status as isize };
        let made = send!(send!(class("NSHTTPURLResponse"), "alloc"; Id), "initWithURL:statusCode:HTTPVersion:headerFields:", url => Id, status => isize, ns_string("HTTP/1.1") => Id, headers => Id; Id);
        send!(task, "didReceiveResponse:", made => Id; ());
        let data = ns_data(&response.body);
        send!(task, "didReceiveData:", data => Id; ());
        send!(task, "didFinish"; ());
        release(made);
        release(task);
    }
}

fn delegate_class() -> Class {
    use std::sync::OnceLock;
    static CLASS: OnceLock<usize> = OnceLock::new();
    *CLASS.get_or_init(|| unsafe {
        let class = allocate_class("LwLaFDelegate");
        add_state_ivar(class);
        add_method(class, "userContentController:didReceiveScriptMessage:", did_receive as *const c_void, "v@:@@");
        add_method(
            class,
            "webView:decidePolicyForNavigationAction:decisionHandler:",
            decide_action as *const c_void,
            "v@:@@@",
        );
        add_method(
            class,
            "webView:decidePolicyForNavigationResponse:decisionHandler:",
            decide_response as *const c_void,
            "v@:@@@",
        );
        add_method(class, "webView:didFinishNavigation:", finished as *const c_void, "v@:@@");
        add_method(class, "webView:didFailNavigation:withError:", failed as *const c_void, "v@:@@@");
        add_method(class, "webView:didFailProvisionalNavigation:withError:", failed as *const c_void, "v@:@@@");
        add_method(class, "webViewWebContentProcessDidTerminate:", terminated as *const c_void, "v@:@");
        add_method(
            class,
            "webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:",
            create_view as *const c_void,
            "@@:@@@@",
        );
        add_method(class, "webView:navigationResponse:didBecomeDownload:", became_download as *const c_void, "v@:@@@");
        add_method(class, "webView:navigationAction:didBecomeDownload:", became_download as *const c_void, "v@:@@@");
        add_method(
            class,
            "download:decideDestinationUsingResponse:suggestedFilename:completionHandler:",
            destination as *const c_void,
            "v@:@@@@",
        );
        add_method(class, "downloadDidFinish:", download_done as *const c_void, "v@:@");
        add_method(class, "download:didFailWithError:resumeData:", download_failed as *const c_void, "v@:@@@");
        add_method(class, "webView:startURLSchemeTask:", start_task as *const c_void, "v@:@@");
        add_method(class, "webView:stopURLSchemeTask:", stop_task as *const c_void, "v@:@@");
        register_class(class);
        class as usize
    }) as Class
}

#[cfg(target_os = "macos")]
thread_local! {
    static CONTAINERS: RefCell<HashMap<usize, usize>> = RefCell::new(HashMap::new());
}

#[cfg(target_os = "ios")]
fn container(parent: Id) -> Id {
    parent
}

#[cfg(target_os = "macos")]
fn container(window: Id) -> Id {
    CONTAINERS.with(|all| {
        *all.borrow_mut().entry(window as usize).or_insert_with(|| unsafe {
            let flipped = flipped_class();
            let content = send!(window, "contentView"; Id);
            let bounds = bounds_of(content);
            let view = send!(send!(flipped, "alloc"; Id), "initWithFrame:", bounds => Rect; Id);
            send!(view, "setAutoresizingMask:", 18usize => usize; ());
            send!(content, "addSubview:", view => Id; ());
            view as usize
        }) as Id
    })
}

/// Makes the web view see through to what is behind it (`clear`), or opaque again. WKWebView on macOS has a
/// `drawsBackground` switch; on iOS the view and its scroll view carry the background color.
fn clear_background(view: Id, clear: bool) {
    unsafe {
        #[cfg(target_os = "macos")]
        send!(view, "setValue:forKey:", send!(class("NSNumber"), "numberWithBool:", !clear => bool; Id) => Id, ns_string("drawsBackground") => Id; ());
        #[cfg(target_os = "ios")]
        {
            send!(view, "setOpaque:", !clear => bool; ());
            if clear {
                let none = send!(class("UIColor"), "clearColor"; Id);
                send!(view, "setBackgroundColor:", none => Id; ());
                send!(send!(view, "scrollView"; Id), "setBackgroundColor:", none => Id; ());
            }
        }
    }
}

pub struct Webview {
    inner: Rc<Inner>,
}

struct Inner {
    view: Id,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    window: Id,
    _delegate: Id,
    zoom: Cell<f64>,
}

fn data_store(config: &Config) -> Id {
    unsafe {
        let store_class = class("WKWebsiteDataStore");
        let store = if config.incognito {
            send!(store_class, "nonPersistentDataStore"; Id)
        } else if let Some(profile) = &config.profile {
            let hash = fnv(profile.as_bytes());
            let uuid = format!(
                "{:08X}-{:04X}-4{:03X}-8{:03X}-{:012X}",
                (hash >> 96) as u32,
                (hash >> 80) as u16,
                (hash >> 68) as u16 & 0xfff,
                (hash >> 56) as u16 & 0xfff,
                hash as u64 & 0xffff_ffff_ffff
            );
            let identifier =
                send!(send!(class("NSUUID"), "alloc"; Id), "initWithUUIDString:", ns_string(&uuid) => Id; Id);
            if responds(store_class, "dataStoreForIdentifier:") {
                send!(store_class, "dataStoreForIdentifier:", identifier => Id; Id)
            } else {
                send!(store_class, "nonPersistentDataStore"; Id)
            }
        } else {
            send!(store_class, "defaultDataStore"; Id)
        };
        if let Some(proxy) = &config.proxy
            && let Some(settings) = proxy_configuration(proxy)
            && responds(store, "setProxyConfigurations:")
        {
            send!(store, "setProxyConfigurations:", ns_array(&[settings]) => Id; ());
        }
        store
    }
}

fn fnv(bytes: &[u8]) -> u128 {
    let mut hash: u128 = 0x6c62272e07bb014262b821756295c58d;
    for byte in bytes {
        hash ^= *byte as u128;
        hash = hash.wrapping_mul(0x0000000001000000000000000000013B);
    }
    hash
}

fn proxy_configuration(proxy: &str) -> Option<Id> {
    let (scheme, rest) = proxy.split_once("://")?;
    let (host, port) = rest.trim_end_matches('/').rsplit_once(':')?;
    let (host, port) = (std::ffi::CString::new(host).ok()?, std::ffi::CString::new(port).ok()?);
    unsafe {
        let endpoint = nw_endpoint_create_host(host.as_ptr(), port.as_ptr());
        if endpoint.is_null() {
            return None;
        }
        let made = if scheme.starts_with("socks") {
            nw_proxy_config_create_socksv5(endpoint)
        } else {
            nw_proxy_config_create_http_connect(endpoint, null_mut())
        };
        (!made.is_null()).then_some(made)
    }
}

impl Webview {
    pub fn create(parent: usize, bounds: Bounds, config: Config, handlers: Handlers, ready: Done<Webview>) {
        if parent == 0 {
            return ready(Err("the window has no native handle".to_string()));
        }
        unsafe {
            let window = parent as Id;
            let delegate = send!(send!(delegate_class() as Id, "alloc"; Id), "init"; Id);
            let state = Box::new(State {
                handlers: handlers.clone(),
                post: config.post.clone(),
                label_view: Cell::new(null_mut()),
                downloads: RefCell::new(HashMap::new()),
            });
            set_state(delegate, Box::into_raw(state) as *mut c_void);
            let configuration = send!(send!(class("WKWebViewConfiguration"), "alloc"; Id), "init"; Id);
            send!(configuration, "setWebsiteDataStore:", data_store(&config) => Id; ());
            let content = send!(configuration, "userContentController"; Id);
            send!(content, "addScriptMessageHandler:name:", delegate => Id, ns_string("ipc") => Id; ());
            for scheme in &config.schemes {
                send!(configuration, "setURLSchemeHandler:forURLScheme:", delegate => Id, ns_string(scheme) => Id; ());
            }
            if config.devtools && cfg!(target_os = "macos") {
                let preferences = send!(configuration, "preferences"; Id);
                send!(preferences, "setValue:forKey:", send!(class("NSNumber"), "numberWithBool:", true => bool; Id) => Id, ns_string("developerExtrasEnabled") => Id; ());
            }
            if !config.extensions.is_empty() {
                load_extensions(configuration, &config.extensions);
            }
            let view = send!(send!(class("WKWebView"), "alloc"; Id), "initWithFrame:configuration:", rect_of(bounds) => Rect, configuration => Id; Id);
            send!(view, "setNavigationDelegate:", delegate => Id; ());
            send!(view, "setUIDelegate:", delegate => Id; ());
            if config.devtools && responds(view, "setInspectable:") {
                send!(view, "setInspectable:", true => bool; ());
            }
            if let Some(agent) = &config.user_agent {
                send!(view, "setCustomUserAgent:", ns_string(agent) => Id; ());
            }
            if let Some([_, _, _, alpha]) = config.background
                && alpha == 0
            {
                clear_background(view, true);
            }
            state_of(delegate).label_view.set(view);
            send!(container(window), "addSubview:", view => Id; ());
            ready(Ok(Webview { inner: Rc::new(Inner { view, window, _delegate: delegate, zoom: Cell::new(1.0) }) }));
        }
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        unsafe {
            let target = send!(class("NSURL"), "URLWithString:", ns_string(url) => Id; Id);
            if target.is_null() {
                return Err(format!("`{url}` is not an address"));
            }
            let request = send!(class("NSURLRequest"), "requestWithURL:", target => Id; Id);
            send!(self.inner.view, "loadRequest:", request => Id; Id);
        }
        Ok(())
    }

    pub fn load_html(&self, html: &str) -> Result<(), String> {
        unsafe {
            send!(self.inner.view, "loadHTMLString:baseURL:", ns_string(html) => Id, null_mut::<c_void>() => Id; Id)
        };
        Ok(())
    }

    pub fn eval(&self, script: &str, done: Done<String>) {
        let literal = serde_literal(script);
        let wrapped = format!(
            "(function(){{ const v = (0, eval)({literal}); return v === undefined ? 'null' : JSON.stringify(v); }})()"
        );
        let mut done = Some(done);
        let handler = block(move |value, error| {
            let Some(done) = done.take() else { return };
            if value.is_null() {
                done(Err(if error.is_null() {
                    "the script returned nothing".to_string()
                } else {
                    unsafe { ns_to_string(send!(error, "localizedDescription"; Id)) }
                }));
            } else {
                done(Ok(unsafe { ns_to_string(value) }));
            }
        });
        unsafe {
            send!(self.inner.view, "evaluateJavaScript:completionHandler:", ns_string(&wrapped) => Id, handler => Id; ())
        };
    }

    pub fn init_script(&self, script: &str) -> Result<(), String> {
        unsafe {
            let content = send!(send!(self.inner.view, "configuration"; Id), "userContentController"; Id);
            let made = send!(send!(class("WKUserScript"), "alloc"; Id), "initWithSource:injectionTime:forMainFrameOnly:", ns_string(script) => Id, 0isize => isize, false => bool; Id);
            send!(content, "addUserScript:", made => Id; ());
        }
        Ok(())
    }

    pub fn init_scripts(&self, scripts: Vec<String>, done: Done<()>) {
        for script in &scripts {
            if let Err(e) = self.init_script(script) {
                return done(Err(e));
            }
        }
        done(Ok(()))
    }

    pub fn post_message(&self, message: &str) -> Result<(), String> {
        let script = format!("window.__lwlaf_receive && window.__lwlaf_receive({});", serde_literal(message));
        self.eval(&script, Box::new(|_| {}));
        Ok(())
    }

    pub fn set_bounds(&self, bounds: Bounds) -> Result<(), String> {
        unsafe { send!(self.inner.view, "setFrame:", rect_of(bounds) => Rect; ()) };
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        unsafe { send!(self.inner.view, "setHidden:", !visible => bool; ()) };
        Ok(())
    }

    pub fn focus(&self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        unsafe {
            send!(self.inner.window, "makeFirstResponder:", self.inner.view => Id; bool)
        };
        #[cfg(target_os = "ios")]
        unsafe {
            send!(self.inner.view, "becomeFirstResponder"; bool)
        };
        Ok(())
    }

    pub fn reload(&self) -> Result<(), String> {
        unsafe { send!(self.inner.view, "reload"; Id) };
        Ok(())
    }

    pub fn stop(&self) -> Result<(), String> {
        unsafe { send!(self.inner.view, "stopLoading"; ()) };
        Ok(())
    }

    pub fn go_back(&self) -> Result<(), String> {
        unsafe { send!(self.inner.view, "goBack"; Id) };
        Ok(())
    }

    pub fn go_forward(&self) -> Result<(), String> {
        unsafe { send!(self.inner.view, "goForward"; Id) };
        Ok(())
    }

    pub fn url(&self) -> String {
        unsafe { ns_to_string(send!(send!(self.inner.view, "URL"; Id), "absoluteString"; Id)) }
    }

    pub fn set_zoom(&self, factor: f64) -> Result<(), String> {
        self.inner.zoom.set(factor);
        #[cfg(target_os = "macos")]
        unsafe {
            send!(self.inner.view, "setPageZoom:", factor => f64; ())
        };
        #[cfg(target_os = "ios")]
        self.eval(&format!("document.documentElement.style.zoom = {factor};"), Box::new(|_| {}));
        Ok(())
    }

    pub fn zoom(&self) -> f64 {
        self.inner.zoom.get()
    }

    pub fn set_user_agent(&self, agent: &str) -> Result<(), String> {
        unsafe { send!(self.inner.view, "setCustomUserAgent:", ns_string(agent) => Id; ()) };
        Ok(())
    }

    pub fn set_background(&self, color: [u8; 4]) -> Result<(), String> {
        clear_background(self.inner.view, color[3] == 0);
        Ok(())
    }

    fn store(&self) -> Id {
        unsafe { send!(send!(self.inner.view, "configuration"; Id), "websiteDataStore"; Id) }
    }

    pub fn cookies(&self, url: Option<&str>, done: Done<Vec<Cookie>>) {
        let filter = url.map(str::to_string);
        let mut done = Some(done);
        let handler = block(move |list, _| {
            let Some(done) = done.take() else { return };
            let mut out = Vec::new();
            unsafe {
                for cookie in ns_array_items(list) {
                    let domain = ns_to_string(send!(cookie, "domain"; Id));
                    if let Some(filter) = &filter
                        && !filter.contains(domain.trim_start_matches('.'))
                    {
                        continue;
                    }
                    let expires = send!(cookie, "expiresDate"; Id);
                    let same = send!(cookie, "sameSitePolicy"; Id);
                    out.push(Cookie {
                        name: ns_to_string(send!(cookie, "name"; Id)),
                        value: ns_to_string(send!(cookie, "value"; Id)),
                        domain,
                        path: ns_to_string(send!(cookie, "path"; Id)),
                        expires: (!expires.is_null()).then(|| send!(expires, "timeIntervalSince1970"; f64)),
                        http_only: send!(cookie, "isHTTPOnly"; bool),
                        secure: send!(cookie, "isSecure"; bool),
                        same_site: match ns_to_string(same).as_str() {
                            "strict" => 2,
                            "lax" => 1,
                            _ => 0,
                        },
                    });
                }
            }
            done(Ok(out));
        });
        unsafe { send!(send!(self.store(), "httpCookieStore"; Id), "getAllCookies:", handler => Id; ()) };
    }

    pub fn set_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        unsafe {
            let mut pairs = vec![
                ("Name".to_string(), cookie.name.clone()),
                ("Value".to_string(), cookie.value.clone()),
                ("Domain".to_string(), cookie.domain.clone()),
                ("Path".to_string(), if cookie.path.is_empty() { "/".to_string() } else { cookie.path.clone() }),
            ];
            if cookie.secure {
                pairs.push(("Secure".to_string(), "TRUE".to_string()));
            }
            let properties = ns_dictionary_keyed(&pairs);
            let made = send!(class("NSHTTPCookie"), "cookieWithProperties:", properties => Id; Id);
            if made.is_null() {
                return Err("the cookie is not valid".to_string());
            }
            send!(send!(self.store(), "httpCookieStore"; Id), "setCookie:completionHandler:", made => Id, null_mut::<c_void>() => Id; ());
        }
        Ok(())
    }

    pub fn delete_cookie(&self, name: &str, domain: &str, path: &str) -> Result<(), String> {
        let (name, domain, path) = (name.to_string(), domain.to_string(), path.to_string());
        let store = self.store() as usize;
        let handler = block(move |list, _| unsafe {
            for cookie in ns_array_items(list) {
                if ns_to_string(send!(cookie, "name"; Id)) == name
                    && ns_to_string(send!(cookie, "domain"; Id)).trim_start_matches('.')
                        == domain.trim_start_matches('.')
                    && ns_to_string(send!(cookie, "path"; Id)) == path
                {
                    send!(send!(store as Id, "httpCookieStore"; Id), "deleteCookie:completionHandler:", cookie => Id, null_mut::<c_void>() => Id; ());
                }
            }
        });
        unsafe { send!(send!(self.store(), "httpCookieStore"; Id), "getAllCookies:", handler => Id; ()) };
        Ok(())
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        unsafe {
            let kinds = send!(class("WKWebsiteDataStore"), "allWebsiteDataTypes"; Id);
            let since = send!(class("NSDate"), "dateWithTimeIntervalSince1970:", 0f64 => f64; Id);
            send!(self.store(), "removeDataOfTypes:modifiedSince:completionHandler:", kinds => Id, since => Id, block(|_, _| {}) => Id; ());
        }
        Ok(())
    }

    pub fn print_pdf(&self, done: Done<Vec<u8>>) {
        if !unsafe { responds(self.inner.view, "createPDFWithConfiguration:completionHandler:") } {
            return done(Err("this macOS cannot print to PDF".to_string()));
        }
        let mut done = Some(done);
        let handler = block(move |data, error| {
            let Some(done) = done.take() else { return };
            if data.is_null() {
                done(Err(if error.is_null() {
                    "the page could not be printed".to_string()
                } else {
                    unsafe { ns_to_string(send!(error, "localizedDescription"; Id)) }
                }));
            } else {
                done(Ok(unsafe { ns_to_bytes(data) }));
            }
        });
        unsafe {
            send!(self.inner.view, "createPDFWithConfiguration:completionHandler:", null_mut::<c_void>() => Id, handler => Id; ())
        };
    }

    pub fn open_devtools(&self) -> Result<(), String> {
        unsafe {
            if !responds(self.inner.view, "_inspector") {
                return Err("open the inspector from Safari's Develop menu".to_string());
            }
            let inspector = send!(self.inner.view, "_inspector"; Id);
            send!(inspector, "show"; ());
        }
        Ok(())
    }

    pub fn close(&self) {
        unsafe {
            send!(self.inner.view, "removeFromSuperview"; ());
        }
    }
}

unsafe fn load_extensions(configuration: Id, folders: &[PathBuf]) {
    unsafe {
        let controller_class = class("WKWebExtensionController");
        let extension_class = class("WKWebExtension");
        if controller_class.is_null() || extension_class.is_null() {
            return;
        }
        let controller = send!(send!(controller_class, "alloc"; Id), "init"; Id);
        send!(configuration, "setWebExtensionController:", controller => Id; ());
        let controller = controller as usize;
        for folder in folders {
            let location = send!(class("NSURL"), "fileURLWithPath:isDirectory:", ns_string(&folder.to_string_lossy()) => Id, true => bool; Id);
            let handler = block(move |extension, _| {
                if extension.is_null() {
                    return;
                }
                let context = send!(class("WKWebExtensionContext"), "contextForExtension:", extension => Id; Id);
                send!(controller as Id, "loadExtensionContext:error:", context => Id, null_mut::<c_void>() => Id; bool);
            });
            send!(extension_class, "extensionWithResourceBaseURL:completionHandler:", location => Id, handler => Id; ());
        }
    }
}

fn serde_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
