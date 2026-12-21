//! This file is the Windows web view backend of the `sysview` crate. It uses Microsoft WebView2. The installed WebView2 Runtime is found and loaded by `loader.rs` (see `loader.md`). The backend creates the browser environment, the web view, the custom request handler and the response streams.
//!
//!
//! - `environment(config, then)` and `finish_environment`: create and share the environment, one per profile name.
//! - `profile_name(name)`: turns the configured profile name into a folder name.
//! - `Webview` and `Inner`: the web view and its state.
//! - `make_response`, `read_stream`, `read_headers`: build responses and read request bodies and headers.
//! - `reason(status)`: the text for an HTTP status code.
//! - `deliver(shipment, response)`: sends a response back to the thread that owns the web view.

mod abi;
mod com;
pub(crate) mod ffi;
mod loader;

use crate::{Action, Bounds, Config, Cookie, Done, Handlers, Post, Request, Response};
use abi::*;
use com::*;
use ffi::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

macro_rules! call {
    ($ptr:expr, $table:ty, $method:ident $(, $arg:expr)*) => {{
        let raw = $ptr.raw();
        unsafe { (table::<$table>(raw).$method)(raw $(, $arg)*) }
    }};
}

macro_rules! rcall {
    ($raw:expr, $table:ty, $method:ident $(, $arg:expr)*) => {{
        let raw: *mut c_void = $raw;
        unsafe { (table::<$table>(raw).$method)(raw $(, $arg)*) }
    }};
}

#[repr(C)]
struct StreamTable {
    base: IUnknownVtbl,
    read: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut u32) -> HRESULT,
}

struct Environment {
    ptr: Option<Ptr>,
    waiting: Vec<Done<Ptr>>,
}

thread_local! {
    static ENVIRONMENTS: RefCell<HashMap<String, Environment>> = RefCell::new(HashMap::new());
}

fn finish_environment(key: &str, result: Result<Ptr, String>) {
    let waiting = ENVIRONMENTS.with(|all| {
        let mut all = all.borrow_mut();
        let entry = all.get_mut(key)?;
        match &result {
            Ok(ptr) => entry.ptr = Some(ptr.clone()),
            Err(_) => {
                let waiting = std::mem::take(&mut entry.waiting);
                all.remove(key);
                return Some(waiting);
            }
        }
        Some(std::mem::take(&mut entry.waiting))
    });
    for then in waiting.unwrap_or_default() {
        then(result.clone());
    }
}

fn environment(config: &Config, then: Done<Ptr>) {
    let key = format!("{:?}|{:?}|{:?}|{}", config.folder, config.proxy, config.schemes, !config.extensions.is_empty());
    let mut then = Some(then);
    let ready = ENVIRONMENTS.with(|all| {
        let mut all = all.borrow_mut();
        match all.get_mut(&key) {
            Some(entry) => match &entry.ptr {
                Some(ptr) => Some(ptr.clone()),
                None => {
                    entry.waiting.extend(then.take());
                    None
                }
            },
            None => {
                all.insert(key.clone(), Environment { ptr: None, waiting: then.take().into_iter().collect() });
                None
            }
        }
    });
    if let Some(ptr) = ready {
        if let Some(then) = then {
            then(Ok(ptr));
        }
        return;
    }
    if then.is_some() {
        return;
    }
    let started =
        ENVIRONMENTS.with(|all| all.borrow().get(&key).is_some_and(|e| e.waiting.len() == 1 && e.ptr.is_none()));
    if !started {
        return;
    }
    let folder = config.folder.clone().unwrap_or_else(|| std::env::temp_dir().join("lwlaf-webview2"));
    let _ = std::fs::create_dir_all(&folder);
    let arguments = config.proxy.as_ref().map(|proxy| format!("--proxy-server={proxy}")).unwrap_or_default();
    let options = options(&arguments, &config.schemes, !config.extensions.is_empty());
    let for_key = key.clone();
    let handler = outcome(IID_ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler, move |code, environment| {
        let result = if code < 0 {
            Err(format!("the WebView2 environment did not start: 0x{:08x}", code as u32))
        } else {
            borrowed(environment).ok_or_else(|| "the WebView2 environment is missing".to_string())
        };
        finish_environment(&for_key, result);
        S_OK
    });
    match unsafe { loader::create_environment(&folder.to_string_lossy(), options.raw(), handler.raw()) } {
        Ok(hr) if hr < 0 => {
            finish_environment(&key, Err(format!("the WebView2 runtime did not answer: 0x{:08x}", hr as u32)))
        }
        Ok(_) => {}
        Err(e) => finish_environment(&key, Err(e)),
    }
}

fn profile_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(60).collect();
    if clean.is_empty() { "profile".to_string() } else { clean }
}

struct Inner {
    controller: Ptr,
    view: Ptr,
    zoom: Cell<f64>,
}

pub struct Webview {
    inner: Rc<Inner>,
}

fn rect(bounds: Bounds) -> RECT {
    RECT {
        left: bounds.x,
        top: bounds.y,
        right: bounds.x + bounds.width as i32,
        bottom: bounds.y + bounds.height as i32,
    }
}

fn text_out(hr: HRESULT, out: PWSTR) -> String {
    if hr < 0 { String::new() } else { unsafe { take_wide(out) } }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

fn make_response(environment: &Ptr, response: &Response) -> Option<Ptr> {
    let stream = unsafe { Ptr::own(SHCreateMemStream(response.body.as_ptr(), response.body.len() as u32)) }?;
    let headers: String = response.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let mut out = null_mut();
    let status = if response.status == 0 { 200 } else { response.status };
    let hr = call!(
        environment,
        ICoreWebView2Environment_Vtbl,
        CreateWebResourceResponse,
        stream.raw(),
        status as i32,
        wide(reason(status)).as_ptr(),
        wide(&headers).as_ptr(),
        &mut out
    );
    if hr < 0 { None } else { unsafe { Ptr::own(out) } }
}

fn read_stream(stream: *mut c_void) -> Vec<u8> {
    let mut body = Vec::new();
    if stream.is_null() {
        return body;
    }
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let mut read = 0u32;
        let hr = unsafe {
            (table::<StreamTable>(stream).read)(stream, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read)
        };
        if hr < 0 || read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read as usize]);
        if read == 0 {
            break;
        }
    }
    body
}

fn read_headers(request: &Ptr) -> Vec<(String, String)> {
    let mut headers = null_mut();
    if call!(request, ICoreWebView2WebResourceRequest_Vtbl, Headers, &mut headers) < 0 {
        return Vec::new();
    }
    let Some(headers) = (unsafe { Ptr::own(headers) }) else { return Vec::new() };
    let mut iterator = null_mut();
    if call!(headers, ICoreWebView2HttpRequestHeaders_Vtbl, GetIterator, &mut iterator) < 0 {
        return Vec::new();
    }
    let Some(iterator) = (unsafe { Ptr::own(iterator) }) else { return Vec::new() };
    let mut out = Vec::new();
    loop {
        let mut has = 0;
        if call!(iterator, ICoreWebView2HttpHeadersCollectionIterator_Vtbl, HasCurrentHeader, &mut has) < 0 || has == 0
        {
            break;
        }
        let (mut name, mut value) = (null_mut(), null_mut());
        if call!(iterator, ICoreWebView2HttpHeadersCollectionIterator_Vtbl, GetCurrentHeader, &mut name, &mut value)
            >= 0
        {
            out.push(unsafe { (take_wide(name), take_wide(value)) });
        }
        let mut more = 0;
        if call!(iterator, ICoreWebView2HttpHeadersCollectionIterator_Vtbl, MoveNext, &mut more) < 0 || more == 0 {
            break;
        }
    }
    out
}

struct Shipment {
    args: Ptr,
    deferral: Ptr,
    environment: Ptr,
}

unsafe impl Send for Shipment {}

enum Slot {
    Waiting,
    Ready(Response),
    Armed(Shipment),
}

fn deliver(shipment: Shipment, response: Response) {
    if let Some(made) = make_response(&shipment.environment, &response) {
        call!(shipment.args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, SetResponse, made.raw());
    }
    call!(shipment.deferral, ICoreWebView2Deferral_Vtbl, Complete);
}

fn answer_request(environment: &Ptr, handlers: &Handlers, post: &Option<Post>, args: *mut c_void) {
    let Some(request) = ({
        let mut out = null_mut();
        if rcall!(args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, Request, &mut out) < 0 {
            None
        } else {
            unsafe { Ptr::own(out) }
        }
    }) else {
        return;
    };
    let (mut uri, mut method) = (null_mut(), null_mut());
    call!(request, ICoreWebView2WebResourceRequest_Vtbl, Uri, &mut uri);
    call!(request, ICoreWebView2WebResourceRequest_Vtbl, Method, &mut method);
    let (url, method) = unsafe { (take_wide(uri), take_wide(method)) };
    let mut context = 0;
    rcall!(args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, ResourceContext, &mut context);
    let mut content = null_mut();
    let body = if method.eq_ignore_ascii_case("GET")
        || method.eq_ignore_ascii_case("HEAD")
        || call!(request, ICoreWebView2WebResourceRequest_Vtbl, Content, &mut content) < 0
    {
        Vec::new()
    } else {
        let stream = unsafe { Ptr::own(content) };
        stream.as_ref().map(|s| read_stream(s.raw())).unwrap_or_default()
    };
    let destination = match context {
        1 => "document",
        2 => "style",
        3 => "image",
        4 => "video",
        5 => "font",
        6 => "script",
        7 | 8 | 10 | 11 | 14 => "empty",
        9 => "track",
        12 => "manifest",
        _ => "",
    };
    let asked = Request { method, url, headers: read_headers(&request), body, top_level: context == 1, destination };
    let slot = Arc::new(Mutex::new(Slot::Waiting));
    let for_reply = slot.clone();
    let post = post.clone();
    let reply: crate::Reply = Box::new(move |response| {
        let mut slot = for_reply.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *slot, Slot::Waiting) {
            Slot::Armed(shipment) => match &post {
                Some(post) => post(Box::new(move || deliver(shipment, response))),
                None => deliver(shipment, response),
            },
            _ => *slot = Slot::Ready(response),
        }
    });
    match (handlers.request)(asked, reply) {
        Action::Pass => {}
        Action::Block => {
            if let Some(made) = make_response(environment, &Response { status: 403, ..Default::default() }) {
                rcall!(args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, SetResponse, made.raw());
            }
        }
        Action::Respond(response) => {
            if let Some(made) = make_response(environment, &response) {
                rcall!(args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, SetResponse, made.raw());
            }
        }
        Action::Later => {
            let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Slot::Ready(response) = std::mem::replace(&mut *slot, Slot::Waiting) {
                if let Some(made) = make_response(environment, &response) {
                    rcall!(args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, SetResponse, made.raw());
                }
                return;
            }
            let mut deferral = null_mut();
            if rcall!(args, ICoreWebView2WebResourceRequestedEventArgs_Vtbl, GetDeferral, &mut deferral) < 0 {
                return;
            }
            let (Some(deferral), Some(args)) = (unsafe { Ptr::own(deferral) }, borrowed(args)) else { return };
            *slot = Slot::Armed(Shipment { args, deferral, environment: environment.clone() });
        }
    }
}

fn download_started(handlers: &Handlers, args: *mut c_void) {
    let mut operation = null_mut();
    if rcall!(args, ICoreWebView2DownloadStartingEventArgs_Vtbl, DownloadOperation, &mut operation) < 0 {
        return;
    }
    let Some(operation) = (unsafe { Ptr::own(operation) }) else { return };
    let (mut uri, mut path) = (null_mut(), null_mut());
    call!(operation, ICoreWebView2DownloadOperation_Vtbl, Uri, &mut uri);
    rcall!(args, ICoreWebView2DownloadStartingEventArgs_Vtbl, ResultFilePath, &mut path);
    let (url, default) = unsafe { (take_wide(uri), take_wide(path)) };
    let mut destination = PathBuf::from(default);
    rcall!(args, ICoreWebView2DownloadStartingEventArgs_Vtbl, SetHandled, 1);
    if !(handlers.download)(&url, &mut destination) {
        rcall!(args, ICoreWebView2DownloadStartingEventArgs_Vtbl, SetCancel, 1);
        return;
    }
    rcall!(
        args,
        ICoreWebView2DownloadStartingEventArgs_Vtbl,
        SetResultFilePath,
        wide(&destination.to_string_lossy()).as_ptr()
    );
    let done = handlers.downloaded.clone();
    let changed = pair(IID_ICoreWebView2StateChangedEventHandler, move |sender, _| {
        let mut state = 0;
        rcall!(sender, ICoreWebView2DownloadOperation_Vtbl, State, &mut state);
        if state != 0 {
            let (mut uri, mut path) = (null_mut(), null_mut());
            rcall!(sender, ICoreWebView2DownloadOperation_Vtbl, Uri, &mut uri);
            rcall!(sender, ICoreWebView2DownloadOperation_Vtbl, ResultFilePath, &mut path);
            let (url, file) = unsafe { (take_wide(uri), take_wide(path)) };
            let success = state == 2;
            done(&url, success.then(|| PathBuf::from(file)), success);
        }
        S_OK
    });
    let mut token = 0i64;
    call!(operation, ICoreWebView2DownloadOperation_Vtbl, add_StateChanged, changed.raw(), &mut token);
}

impl Webview {
    pub fn create(parent: usize, bounds: Bounds, config: Config, handlers: Handlers, ready: Done<Webview>) {
        unsafe { CoInitializeEx(null_mut(), 2) };
        let for_config = config.clone();
        environment(
            &config,
            Box::new(move |environment| match environment {
                Err(e) => ready(Err(e)),
                Ok(environment) => controller(environment, parent, bounds, for_config, handlers, ready),
            }),
        );
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, Navigate, wide(url).as_ptr()))
    }

    pub fn load_html(&self, html: &str) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, NavigateToString, wide(html).as_ptr()))
    }

    pub fn eval(&self, script: &str, done: Done<String>) {
        let mut done = Some(done);
        let handler = outcome(IID_ICoreWebView2ExecuteScriptCompletedHandler, move |code, json| {
            if let Some(done) = done.take() {
                done(if code < 0 {
                    Err(format!("the script did not run: 0x{:08x}", code as u32))
                } else {
                    Ok(unsafe { from_wide(json as *const u16) })
                });
            }
            S_OK
        });
        let hr = call!(self.inner.view, ICoreWebView2_Vtbl, ExecuteScript, wide(script).as_ptr(), handler.raw());
        if hr < 0 {
            drop(handler);
        }
    }

    pub fn init_script(&self, script: &str) -> Result<(), String> {
        let handler = outcome(IID_ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler, |_, _| S_OK);
        check(call!(
            self.inner.view,
            ICoreWebView2_Vtbl,
            AddScriptToExecuteOnDocumentCreated,
            wide(script).as_ptr(),
            handler.raw()
        ))
    }

    pub fn init_scripts(&self, scripts: Vec<String>, done: Done<()>) {
        let queue = Rc::new(RefCell::new(std::collections::VecDeque::from(scripts)));
        add_scripts(self.inner.clone(), queue, Rc::new(RefCell::new(Some(done))));
    }

    pub fn post_message(&self, message: &str) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, PostWebMessageAsString, wide(message).as_ptr()))
    }

    pub fn set_bounds(&self, bounds: Bounds) -> Result<(), String> {
        check(call!(self.inner.controller, ICoreWebView2Controller_Vtbl, SetBounds, rect(bounds)))
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        check(call!(self.inner.controller, ICoreWebView2Controller_Vtbl, SetIsVisible, visible as BOOL))
    }

    pub fn focus(&self) -> Result<(), String> {
        check(call!(self.inner.controller, ICoreWebView2Controller_Vtbl, MoveFocus, 0))
    }

    pub fn reload(&self) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, Reload))
    }

    pub fn stop(&self) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, Stop))
    }

    pub fn go_back(&self) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, GoBack))
    }

    pub fn go_forward(&self) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, GoForward))
    }

    pub fn url(&self) -> String {
        let mut out = null_mut();
        let hr = call!(self.inner.view, ICoreWebView2_Vtbl, Source, &mut out);
        text_out(hr, out)
    }

    pub fn set_zoom(&self, factor: f64) -> Result<(), String> {
        self.inner.zoom.set(factor);
        check(call!(self.inner.controller, ICoreWebView2Controller_Vtbl, SetZoomFactor, factor))
    }

    pub fn zoom(&self) -> f64 {
        self.inner.zoom.get()
    }

    pub fn set_user_agent(&self, agent: &str) -> Result<(), String> {
        let mut settings = null_mut();
        check(call!(self.inner.view, ICoreWebView2_Vtbl, Settings, &mut settings))?;
        let settings = unsafe { Ptr::own(settings) }.ok_or("the page has no settings")?;
        let settings =
            settings.query(&IID_ICoreWebView2Settings2).ok_or("this WebView2 runtime cannot change the user agent")?;
        check(call!(settings, ICoreWebView2Settings2_Vtbl, SetUserAgent, wide(agent).as_ptr()))
    }

    pub fn set_background(&self, color: [u8; 4]) -> Result<(), String> {
        let controller = self
            .inner
            .controller
            .query(&IID_ICoreWebView2Controller2)
            .ok_or("this WebView2 runtime cannot change the background")?;
        check(call!(
            controller,
            ICoreWebView2Controller2_Vtbl,
            SetDefaultBackgroundColor,
            COREWEBVIEW2_COLOR { R: color[0], G: color[1], B: color[2], A: color[3] }
        ))
    }

    fn cookie_manager(&self) -> Result<Ptr, String> {
        let view = self.inner.view.query(&IID_ICoreWebView2_2).ok_or("this WebView2 runtime has no cookie manager")?;
        let mut manager = null_mut();
        check(call!(view, ICoreWebView2_2_Vtbl, CookieManager, &mut manager))?;
        unsafe { Ptr::own(manager) }.ok_or_else(|| "the cookie manager is missing".to_string())
    }

    pub fn cookies(&self, url: Option<&str>, done: Done<Vec<Cookie>>) {
        let manager = match self.cookie_manager() {
            Ok(manager) => manager,
            Err(e) => return done(Err(e)),
        };
        let mut done = Some(done);
        let handler = outcome(IID_ICoreWebView2GetCookiesCompletedHandler, move |code, list| {
            let Some(done) = done.take() else { return S_OK };
            if code < 0 {
                done(Err(format!("the cookies could not be read: 0x{:08x}", code as u32)));
                return S_OK;
            }
            let mut count = 0u32;
            rcall!(list, ICoreWebView2CookieList_Vtbl, Count, &mut count);
            let mut out = Vec::new();
            for at in 0..count {
                let mut cookie = null_mut();
                if rcall!(list, ICoreWebView2CookieList_Vtbl, GetValueAtIndex, at, &mut cookie) < 0 {
                    continue;
                }
                let Some(cookie) = (unsafe { Ptr::own(cookie) }) else { continue };
                let text = |read: &dyn Fn(*mut PWSTR) -> HRESULT| {
                    let mut value = null_mut();
                    let hr = read(&mut value);
                    text_out(hr, value)
                };
                let name = text(&|out| call!(cookie, ICoreWebView2Cookie_Vtbl, Name, out));
                let value = text(&|out| call!(cookie, ICoreWebView2Cookie_Vtbl, Value, out));
                let domain = text(&|out| call!(cookie, ICoreWebView2Cookie_Vtbl, Domain, out));
                let path = text(&|out| call!(cookie, ICoreWebView2Cookie_Vtbl, Path, out));
                let (mut expires, mut http_only, mut secure, mut same_site, mut session) = (0f64, 0, 0, 0, 0);
                call!(cookie, ICoreWebView2Cookie_Vtbl, Expires, &mut expires);
                call!(cookie, ICoreWebView2Cookie_Vtbl, IsHttpOnly, &mut http_only);
                call!(cookie, ICoreWebView2Cookie_Vtbl, IsSecure, &mut secure);
                call!(cookie, ICoreWebView2Cookie_Vtbl, SameSite, &mut same_site);
                call!(cookie, ICoreWebView2Cookie_Vtbl, IsSession, &mut session);
                out.push(Cookie {
                    name,
                    value,
                    domain,
                    path,
                    expires: (session == 0).then_some(expires),
                    http_only: http_only != 0,
                    secure: secure != 0,
                    same_site: same_site as u8,
                });
            }
            done(Ok(out));
            S_OK
        });
        let address = wide(url.unwrap_or(""));
        let hr = call!(manager, ICoreWebView2CookieManager_Vtbl, GetCookies, address.as_ptr(), handler.raw());
        if hr < 0 {
            drop(handler);
        }
    }

    pub fn set_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        let manager = self.cookie_manager()?;
        let mut made = null_mut();
        check(call!(
            manager,
            ICoreWebView2CookieManager_Vtbl,
            CreateCookie,
            wide(&cookie.name).as_ptr(),
            wide(&cookie.value).as_ptr(),
            wide(&cookie.domain).as_ptr(),
            wide(if cookie.path.is_empty() { "/" } else { &cookie.path }).as_ptr(),
            &mut made
        ))?;
        let made = unsafe { Ptr::own(made) }.ok_or("the cookie could not be made")?;
        if let Some(expires) = cookie.expires {
            call!(made, ICoreWebView2Cookie_Vtbl, SetExpires, expires);
        }
        call!(made, ICoreWebView2Cookie_Vtbl, SetIsHttpOnly, cookie.http_only as BOOL);
        call!(made, ICoreWebView2Cookie_Vtbl, SetIsSecure, cookie.secure as BOOL);
        call!(made, ICoreWebView2Cookie_Vtbl, SetSameSite, cookie.same_site as i32);
        check(call!(manager, ICoreWebView2CookieManager_Vtbl, AddOrUpdateCookie, made.raw()))
    }

    pub fn delete_cookie(&self, name: &str, domain: &str, path: &str) -> Result<(), String> {
        let manager = self.cookie_manager()?;
        check(call!(
            manager,
            ICoreWebView2CookieManager_Vtbl,
            DeleteCookiesWithDomainAndPath,
            wide(name).as_ptr(),
            wide(domain).as_ptr(),
            wide(path).as_ptr()
        ))
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        let manager = self.cookie_manager()?;
        check(call!(manager, ICoreWebView2CookieManager_Vtbl, DeleteAllCookies))
    }

    pub fn print_pdf(&self, done: Done<Vec<u8>>) {
        let Some(view) = self.inner.view.query(&IID_ICoreWebView2_7) else {
            return done(Err("this WebView2 runtime cannot print to PDF".to_string()));
        };
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let file = std::env::temp_dir().join(format!(
            "lwlaf-print-{}-{}.pdf",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let for_file = file.clone();
        let mut done = Some(done);
        let handler = outcome(IID_ICoreWebView2PrintToPdfCompletedHandler, move |code, ok| {
            let Some(done) = done.take() else { return S_OK };
            let printed = code >= 0 && (ok as usize as u32) != 0;
            let result = if printed {
                std::fs::read(&for_file).map_err(|e| e.to_string())
            } else {
                Err(format!("the page could not be printed: 0x{:08x}", code as u32))
            };
            let _ = std::fs::remove_file(&for_file);
            done(result);
            S_OK
        });
        let hr = call!(
            view,
            ICoreWebView2_7_Vtbl,
            PrintToPdf,
            wide(&file.to_string_lossy()).as_ptr(),
            null_mut(),
            handler.raw()
        );
        if hr < 0 {
            drop(handler);
        }
    }

    pub fn open_devtools(&self) -> Result<(), String> {
        check(call!(self.inner.view, ICoreWebView2_Vtbl, OpenDevToolsWindow))
    }

    pub fn close(&self) {
        call!(self.inner.controller, ICoreWebView2Controller_Vtbl, Close);
    }
}

const DRAG_SHIM: &str = "(() => { const web = window.chrome && window.chrome.webview; if (!web) return; const post = (kind, event, files) => { const message = JSON.stringify({ lwlaf_drag: kind, x: event.clientX, y: event.clientY }); if (files) web.postMessageWithAdditionalObjects(message, files); else web.postMessage(message); }; const carries = (event) => event.dataTransfer && Array.from(event.dataTransfer.types || []).includes('Files'); let inside = false; addEventListener('dragenter', (event) => { if (carries(event) && !inside) { inside = true; post('enter', event); } }, true); addEventListener('dragover', (event) => { if (carries(event)) post('over', event); }, true); addEventListener('dragleave', (event) => { if (inside && event.relatedTarget === null) { inside = false; post('leave', event); } }, true); addEventListener('drop', (event) => { if (carries(event)) { inside = false; post('drop', event, Array.from(event.dataTransfer.files)); } }, true); })();";

fn drag_message(text: &str) -> Option<(String, f32, f32)> {
    let rest = text.strip_prefix("{\"lwlaf_drag\":\"")?;
    let (kind, rest) = rest.split_once('"')?;
    let number = |key: &str| -> f32 {
        let at = rest.find(key).map(|i| i + key.len()).unwrap_or(0);
        rest[at..].split([',', '}']).next().and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
    };
    Some((kind.to_string(), number("\"x\":"), number("\"y\":")))
}

fn dropped_paths(args: *mut c_void) -> Vec<String> {
    let Some(arguments) = borrowed(args) else { return Vec::new() };
    let Some(second) = arguments.query(&IID_ICoreWebView2WebMessageReceivedEventArgs2) else { return Vec::new() };
    let mut view = null_mut();
    if call!(second, ICoreWebView2WebMessageReceivedEventArgs2_Vtbl, AdditionalObjects, &mut view) < 0 {
        return Vec::new();
    }
    let Some(view) = (unsafe { Ptr::own(view) }) else { return Vec::new() };
    let mut count = 0u32;
    call!(view, ICoreWebView2ObjectCollectionView_Vtbl, Count, &mut count);
    let mut out = Vec::new();
    for at in 0..count {
        let mut item = null_mut();
        if call!(view, ICoreWebView2ObjectCollectionView_Vtbl, GetValueAtIndex, at, &mut item) < 0 {
            continue;
        }
        let Some(item) = (unsafe { Ptr::own(item) }) else { continue };
        let Some(file) = item.query(&IID_ICoreWebView2File) else { continue };
        let mut path = null_mut();
        if call!(file, ICoreWebView2File_Vtbl, Path, &mut path) >= 0 {
            out.push(unsafe { take_wide(path) });
        }
    }
    out
}

pub fn extensions_supported() -> bool {
    true
}

fn add_scripts(
    inner: Rc<Inner>,
    queue: Rc<RefCell<std::collections::VecDeque<String>>>,
    done: Rc<RefCell<Option<Done<()>>>>,
) {
    let Some(script) = queue.borrow_mut().pop_front() else {
        if let Some(done) = done.borrow_mut().take() {
            done(Ok(()));
        }
        return;
    };
    let (next_inner, next_queue, next_done) = (inner.clone(), queue.clone(), done.clone());
    let handler = outcome(IID_ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler, move |code, _| {
        if code < 0 {
            if let Some(done) = next_done.borrow_mut().take() {
                done(Err(format!("a script could not be added: 0x{:08x}", code as u32)));
            }
        } else {
            add_scripts(next_inner.clone(), next_queue.clone(), next_done.clone());
        }
        S_OK
    });
    let hr = call!(
        inner.view,
        ICoreWebView2_Vtbl,
        AddScriptToExecuteOnDocumentCreated,
        wide(&script).as_ptr(),
        handler.raw()
    );
    if hr < 0
        && let Some(done) = done.borrow_mut().take()
    {
        done(Err(format!("a script could not be added: 0x{:08x}", hr as u32)));
    }
}

fn controller(
    environment: Ptr,
    parent: usize,
    bounds: Bounds,
    config: Config,
    handlers: Handlers,
    ready: Done<Webview>,
) {
    let wanted =
        config.profile.as_deref().map(profile_name).or_else(|| config.incognito.then(|| "private".to_string()));
    let incognito = config.incognito;
    let for_environment = environment.clone();
    let ready = Rc::new(RefCell::new(Some(ready)));
    let for_ready = ready.clone();
    let handler = outcome(IID_ICoreWebView2CreateCoreWebView2ControllerCompletedHandler, move |code, controller| {
        let Some(ready) = for_ready.borrow_mut().take() else { return S_OK };
        if code < 0 {
            ready(Err(format!("the webview did not start: 0x{:08x}", code as u32)));
            return S_OK;
        }
        ready(
            borrowed(controller)
                .ok_or_else(|| "the webview controller is missing".to_string())
                .and_then(|controller| attach(controller, for_environment.clone(), bounds, &config, &handlers)),
        );
        S_OK
    });
    let parent = parent as HWND;
    let hr = match wanted {
        Some(profile) => match environment.query(&IID_ICoreWebView2Environment10) {
            Some(create) => {
                let mut options = null_mut();
                let hr =
                    call!(create, ICoreWebView2Environment10_Vtbl, CreateCoreWebView2ControllerOptions, &mut options);
                match (hr >= 0).then(|| unsafe { Ptr::own(options) }).flatten() {
                    Some(options) => {
                        call!(options, ICoreWebView2ControllerOptions_Vtbl, SetProfileName, wide(&profile).as_ptr());
                        call!(
                            options,
                            ICoreWebView2ControllerOptions_Vtbl,
                            SetIsInPrivateModeEnabled,
                            incognito as BOOL
                        );
                        call!(
                            create,
                            ICoreWebView2Environment10_Vtbl,
                            CreateCoreWebView2ControllerWithOptions,
                            parent,
                            options.raw(),
                            handler.raw()
                        )
                    }
                    None => {
                        if hr < 0 {
                            hr
                        } else {
                            E_FAIL
                        }
                    }
                }
            }
            None => {
                if let Some(ready) = ready.borrow_mut().take() {
                    ready(Err("this WebView2 runtime is too old for separate profiles".to_string()));
                }
                return;
            }
        },
        None => call!(environment, ICoreWebView2Environment_Vtbl, CreateCoreWebView2Controller, parent, handler.raw()),
    };
    if hr < 0
        && let Some(ready) = ready.borrow_mut().take()
    {
        ready(Err(format!("the webview could not be created: 0x{:08x}", hr as u32)));
    }
}

fn attach(
    controller: Ptr,
    environment: Ptr,
    bounds: Bounds,
    config: &Config,
    handlers: &Handlers,
) -> Result<Webview, String> {
    check(call!(controller, ICoreWebView2Controller_Vtbl, SetBounds, rect(bounds)))?;
    let mut view = null_mut();
    check(call!(controller, ICoreWebView2Controller_Vtbl, CoreWebView2, &mut view))?;
    let view = unsafe { Ptr::own(view) }.ok_or("the webview has no page")?;
    let mut settings = null_mut();
    if call!(view, ICoreWebView2_Vtbl, Settings, &mut settings) >= 0
        && let Some(settings) = unsafe { Ptr::own(settings) }
    {
        call!(settings, ICoreWebView2Settings_Vtbl, SetAreDevToolsEnabled, config.devtools as BOOL);
        call!(settings, ICoreWebView2Settings_Vtbl, SetIsStatusBarEnabled, 0);
        if let Some(agent) = &config.user_agent
            && let Some(settings) = settings.query(&IID_ICoreWebView2Settings2)
        {
            call!(settings, ICoreWebView2Settings2_Vtbl, SetUserAgent, wide(agent).as_ptr());
        }
    }
    if let Some(color) = config.background
        && let Some(second) = controller.query(&IID_ICoreWebView2Controller2)
    {
        call!(
            second,
            ICoreWebView2Controller2_Vtbl,
            SetDefaultBackgroundColor,
            COREWEBVIEW2_COLOR { R: color[0], G: color[1], B: color[2], A: color[3] }
        );
    }
    let shim = outcome(IID_ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler, |_, _| S_OK);
    call!(view, ICoreWebView2_Vtbl, AddScriptToExecuteOnDocumentCreated, wide(DRAG_SHIM).as_ptr(), shim.raw());
    if !config.extensions.is_empty()
        && let Some(view13) = view.query(&IID_ICoreWebView2_13)
    {
        let mut profile = null_mut();
        if call!(view13, ICoreWebView2_13_Vtbl, Profile, &mut profile) >= 0
            && let Some(profile) = unsafe { Ptr::own(profile) }
            && let Some(profile) = profile.query(&IID_ICoreWebView2Profile7)
        {
            for folder in &config.extensions {
                let handler = outcome(IID_ICoreWebView2ProfileAddBrowserExtensionCompletedHandler, |_, _| S_OK);
                call!(
                    profile,
                    ICoreWebView2Profile7_Vtbl,
                    AddBrowserExtension,
                    wide(&folder.to_string_lossy()).as_ptr(),
                    handler.raw()
                );
            }
        }
    }
    let mut token = 0i64;

    let h = handlers.clone();
    let starting = pair(IID_ICoreWebView2NavigationStartingEventHandler, move |_, args| {
        let (mut uri, mut user) = (null_mut(), 0);
        rcall!(args, ICoreWebView2NavigationStartingEventArgs_Vtbl, Uri, &mut uri);
        rcall!(args, ICoreWebView2NavigationStartingEventArgs_Vtbl, IsUserInitiated, &mut user);
        let url = unsafe { take_wide(uri) };
        if !(h.navigating)(&url, user != 0) {
            rcall!(args, ICoreWebView2NavigationStartingEventArgs_Vtbl, SetCancel, 1);
        }
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_NavigationStarting, starting.raw(), &mut token))?;

    let h = handlers.clone();
    let completed = pair(IID_ICoreWebView2NavigationCompletedEventHandler, move |sender, args| {
        let mut success = 0;
        rcall!(args, ICoreWebView2NavigationCompletedEventArgs_Vtbl, IsSuccess, &mut success);
        let mut source = null_mut();
        let hr = rcall!(sender, ICoreWebView2_Vtbl, Source, &mut source);
        (h.loaded)(&text_out(hr, source), success != 0);
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_NavigationCompleted, completed.raw(), &mut token))?;

    let h = handlers.clone();
    let title = pair(IID_ICoreWebView2DocumentTitleChangedEventHandler, move |sender, _| {
        let mut out = null_mut();
        let hr = rcall!(sender, ICoreWebView2_Vtbl, DocumentTitle, &mut out);
        (h.title)(&text_out(hr, out));
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_DocumentTitleChanged, title.raw(), &mut token))?;

    let h = handlers.clone();
    let message = pair(IID_ICoreWebView2WebMessageReceivedEventHandler, move |_, args| {
        let mut out = null_mut();
        if rcall!(args, ICoreWebView2WebMessageReceivedEventArgs_Vtbl, TryGetWebMessageAsString, &mut out) >= 0 {
            let text = unsafe { take_wide(out) };
            match drag_message(&text) {
                Some((kind, x, y)) => (h.drag)(&kind, x, y, dropped_paths(args)),
                None => (h.message)(text),
            }
        }
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_WebMessageReceived, message.raw(), &mut token))?;

    let h = handlers.clone();
    let window = pair(IID_ICoreWebView2NewWindowRequestedEventHandler, move |_, args| {
        let mut uri = null_mut();
        rcall!(args, ICoreWebView2NewWindowRequestedEventArgs_Vtbl, Uri, &mut uri);
        rcall!(args, ICoreWebView2NewWindowRequestedEventArgs_Vtbl, SetHandled, 1);
        (h.new_window)(&unsafe { take_wide(uri) });
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_NewWindowRequested, window.raw(), &mut token))?;

    let h = handlers.clone();
    let failed = pair(IID_ICoreWebView2ProcessFailedEventHandler, move |_, args| {
        let mut kind = 0;
        rcall!(args, ICoreWebView2ProcessFailedEventArgs_Vtbl, ProcessFailedKind, &mut kind);
        if matches!(kind, 0 | 1) {
            (h.crashed)(if kind == 0 { "the browser process ended" } else { "the page's process ended" });
        }
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_ProcessFailed, failed.raw(), &mut token))?;

    let (h, env, post) = (handlers.clone(), environment.clone(), config.post.clone());
    let requested = pair(IID_ICoreWebView2WebResourceRequestedEventHandler, move |_, args| {
        answer_request(&env, &h, &post, args);
        S_OK
    });
    check(call!(view, ICoreWebView2_Vtbl, add_WebResourceRequested, requested.raw(), &mut token))?;
    let mut filters: Vec<String> = config.schemes.iter().map(|scheme| format!("{scheme}://*")).collect();
    if config.intercept_web {
        filters.push("http://*".to_string());
        filters.push("https://*".to_string());
        filters.push("ws://*".to_string());
        filters.push("wss://*".to_string());
    }
    for filter in filters {
        check(call!(view, ICoreWebView2_Vtbl, AddWebResourceRequestedFilter, wide(&filter).as_ptr(), 0))?;
    }

    if let Some(downloads) = view.query(&IID_ICoreWebView2_4) {
        let h = handlers.clone();
        let started = pair(IID_ICoreWebView2DownloadStartingEventHandler, move |_, args| {
            download_started(&h, args);
            S_OK
        });
        call!(downloads, ICoreWebView2_4_Vtbl, add_DownloadStarting, started.raw(), &mut token);
    }

    Ok(Webview { inner: Rc::new(Inner { controller, view, zoom: Cell::new(1.0) }) })
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(attributes: *const std::ffi::c_void, manual: i32, initial: i32, name: *const u16) -> isize;
    fn SetEvent(event: isize) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MsgWaitForMultipleObjectsEx(count: u32, handles: *const isize, ms: u32, mask: u32, flags: u32) -> u32;
}

/// One auto-reset event for the process: a wake releases one idle window thread, the others time out as before.
fn event() -> isize {
    static EVENT: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    // SAFETY: no attributes and no name; the handle lives as long as the process.
    *EVENT.get_or_init(|| unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) })
}

pub fn idle(limit: std::time::Duration) {
    const QS_ALLINPUT: u32 = 0x04FF;
    const MWMO_INPUTAVAILABLE: u32 = 0x0004;
    let handle = event();
    // SAFETY: one valid handle is passed and the count says so.
    unsafe { MsgWaitForMultipleObjectsEx(1, &handle, limit.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
}

pub fn wake() {
    // SAFETY: the handle comes from `event`.
    unsafe { SetEvent(event()) };
}
