//! This file is the Android web view backend of the `sysview` crate. Each `Webview` is an `android.webkit.WebView` that the Java class `dev.lwlaf.WebHost` (in `android/dev/lwlaf/WebHost.java`) creates inside the app's activity. Rust calls the class through raw JNI function table calls that pass strings only, and the page's events come back through exported `Java_dev_lwlaf_WebHost_*` functions.
//!
//! The parent handle is a pointer to the `ANativeActivity` of the running activity. Android calls the callbacks on its own threads, but the handlers belong to the app's thread, so the callbacks queue an `Event` and `pump` runs the handler on the thread that calls it. A navigation decision and a custom scheme answer are waited for by the Android thread for a limited time (and allow the navigation, or fail the request, when the app thread does not answer in time).
//!
//! - `Activity`: the first fields of `ANativeActivity` that this file reads.
//! - `with_env` and `host_call`: attach the thread and call a static method of `WebHost`.
//! - `Event` and `QUEUE`: what the Android threads hand to the app's thread.
//! - `Webview` and its methods: the same operations as the other backends. `init_script` runs the script when each page starts, and custom scheme requests carry no body.
//! - `pump()`: runs the queued events.

use crate::{Action, Bounds, Config, Cookie, Done, Handlers, Request, Response};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[repr(C)]
struct Activity {
    callbacks: *mut c_void,
    vm: *mut c_void,
    env: *mut c_void,
    object: *mut c_void,
}

type Env = *mut *const *const c_void;

#[repr(C)]
union Value {
    object: *mut c_void,
    long: i64,
    int: i32,
    boolean: u8,
}

unsafe fn entry<T: Copy>(table: *mut *const *const c_void, index: usize) -> T {
    unsafe { std::mem::transmute_copy(&*(*table).add(index)) }
}

const EXCEPTION_CLEAR: usize = 17;
const NEW_GLOBAL_REF: usize = 21;
const GET_OBJECT_CLASS: usize = 31;
const GET_METHOD_ID: usize = 33;
const CALL_OBJECT_METHOD: usize = 36;
const GET_STATIC_METHOD_ID: usize = 113;
const CALL_STATIC_VOID_METHOD: usize = 143;
const CALL_STATIC_OBJECT_METHOD: usize = 116;
const NEW_STRING: usize = 163;
const GET_STRING_LENGTH: usize = 164;
const GET_STRING_CHARS: usize = 165;
const RELEASE_STRING_CHARS: usize = 166;

static ACTIVITY: Mutex<usize> = Mutex::new(0);
static CLASS: OnceLock<usize> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);

unsafe fn text(env: Env, value: &str) -> *mut c_void {
    let units: Vec<u16> = value.encode_utf16().collect();
    let make: unsafe extern "system" fn(Env, *const u16, i32) -> *mut c_void = unsafe { entry(env, NEW_STRING) };
    unsafe { make(env, units.as_ptr(), units.len() as i32) }
}

unsafe fn read(env: Env, string: *mut c_void) -> String {
    if string.is_null() {
        return String::new();
    }
    unsafe {
        let length: unsafe extern "system" fn(Env, *mut c_void) -> i32 = entry(env, GET_STRING_LENGTH);
        let chars: unsafe extern "system" fn(Env, *mut c_void, *mut u8) -> *const u16 = entry(env, GET_STRING_CHARS);
        let release: unsafe extern "system" fn(Env, *mut c_void, *const u16) = entry(env, RELEASE_STRING_CHARS);
        let units = chars(env, string, std::ptr::null_mut());
        if units.is_null() {
            return String::new();
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(units, length(env, string).max(0) as usize));
        release(env, string, units);
        out
    }
}

/// Runs `body` on this thread attached to the Java VM of the activity.
fn with_env<T>(body: impl FnOnce(Env, *mut c_void) -> T) -> Option<T> {
    let activity = *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) as *const Activity;
    if activity.is_null() {
        return None;
    }
    unsafe {
        let vm = (*activity).vm as Env;
        let attach: unsafe extern "system" fn(Env, *mut Env, *mut c_void) -> i32 = entry(vm, 4);
        let detach: unsafe extern "system" fn(Env) -> i32 = entry(vm, 5);
        let mut env: Env = std::ptr::null_mut();
        if attach(vm, &mut env, std::ptr::null_mut()) != 0 {
            return None;
        }
        let out = body(env, (*activity).object);
        let clear: unsafe extern "system" fn(Env) = entry(env, EXCEPTION_CLEAR);
        clear(env);
        detach(vm);
        Some(out)
    }
}

/// The `dev.lwlaf.WebHost` class, found through the activity's class loader (a native thread's own loader does not
/// see the app's classes) and kept as a global reference.
unsafe fn host_class(env: Env, activity: *mut c_void) -> *mut c_void {
    if let Some(class) = CLASS.get() {
        return *class as *mut c_void;
    }
    unsafe {
        let class_of: unsafe extern "system" fn(Env, *mut c_void) -> *mut c_void = entry(env, GET_OBJECT_CLASS);
        let method: unsafe extern "system" fn(Env, *mut c_void, *const c_char, *const c_char) -> *mut c_void =
            entry(env, GET_METHOD_ID);
        let object_call: unsafe extern "system" fn(Env, *mut c_void, *mut c_void, *const Value) -> *mut c_void =
            entry(env, CALL_OBJECT_METHOD);
        let global: unsafe extern "system" fn(Env, *mut c_void) -> *mut c_void = entry(env, NEW_GLOBAL_REF);
        let activity_class = class_of(env, activity);
        let get_loader = method(env, activity_class, c"getClassLoader".as_ptr(), c"()Ljava/lang/ClassLoader;".as_ptr());
        let loader = object_call(env, activity, get_loader, std::ptr::null());
        let loader_class = class_of(env, loader);
        let load = method(env, loader_class, c"loadClass".as_ptr(), c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr());
        let name = text(env, "dev.lwlaf.WebHost");
        let class = object_call(env, loader, load, [Value { object: name }].as_ptr());
        if class.is_null() {
            return std::ptr::null_mut();
        }
        let kept = global(env, class) as usize;
        *CLASS.get_or_init(|| kept) as *mut c_void
    }
}

fn host_void(name: &CStr, signature: &CStr, build: impl FnOnce(Env, *mut c_void) -> Vec<Value>) -> Result<(), String> {
    with_env(|env, activity| unsafe {
        let class = host_class(env, activity);
        if class.is_null() {
            return Err("the activity does not contain dev.lwlaf.WebHost".to_string());
        }
        let method: unsafe extern "system" fn(Env, *mut c_void, *const c_char, *const c_char) -> *mut c_void =
            entry(env, GET_STATIC_METHOD_ID);
        let call: unsafe extern "system" fn(Env, *mut c_void, *mut c_void, *const Value) =
            entry(env, CALL_STATIC_VOID_METHOD);
        let id = method(env, class, name.as_ptr(), signature.as_ptr());
        if id.is_null() {
            return Err(format!("WebHost has no method {}", name.to_string_lossy()));
        }
        let values = build(env, activity);
        call(env, class, id, values.as_ptr());
        Ok(())
    })
    .unwrap_or_else(|| Err("the activity is not available".to_string()))
}

fn host_string(name: &CStr, signature: &CStr, build: impl FnOnce(Env) -> Vec<Value>) -> String {
    with_env(|env, activity| unsafe {
        let class = host_class(env, activity);
        if class.is_null() {
            return String::new();
        }
        let method: unsafe extern "system" fn(Env, *mut c_void, *const c_char, *const c_char) -> *mut c_void =
            entry(env, GET_STATIC_METHOD_ID);
        let call: unsafe extern "system" fn(Env, *mut c_void, *mut c_void, *const Value) -> *mut c_void =
            entry(env, CALL_STATIC_OBJECT_METHOD);
        let id = method(env, class, name.as_ptr(), signature.as_ptr());
        if id.is_null() {
            return String::new();
        }
        let values = build(env);
        read(env, call(env, class, id, values.as_ptr()))
    })
    .unwrap_or_default()
}

fn run(id: u64, op: &str, arg: &str) -> Result<(), String> {
    host_void(c"run", c"(JLjava/lang/String;Ljava/lang/String;)V", |env, _| unsafe {
        vec![Value { long: id as i64 }, Value { object: text(env, op) }, Value { object: text(env, arg) }]
    })
}

enum Event {
    Message(u64, String),
    Started(u64, String),
    Finished(u64, String),
    Failed(u64, String),
    Crashed(u64, String),
    Title(u64, String),
    Result(u64, String, String),
    Navigating(u64, String, bool, mpsc::Sender<bool>),
    Request(u64, Request, mpsc::Sender<Option<Response>>),
}

impl Event {
    fn id(&self) -> u64 {
        match self {
            Event::Message(id, _)
            | Event::Started(id, _)
            | Event::Finished(id, _)
            | Event::Failed(id, _)
            | Event::Crashed(id, _)
            | Event::Title(id, _)
            | Event::Result(id, _, _)
            | Event::Navigating(id, _, _, _)
            | Event::Request(id, _, _) => *id,
        }
    }
}

static QUEUE: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

fn push(event: Event) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back(event);
}

struct Inner {
    id: u64,
    handlers: Handlers,
    pending: RefCell<HashMap<String, Done<String>>>,
    zoom: std::cell::Cell<f64>,
}

thread_local! {
    static VIEWS: RefCell<HashMap<u64, Rc<Inner>>> = RefCell::new(HashMap::new());
}

pub fn extensions_supported() -> bool {
    false
}

/// Runs the events the Android threads queued, on the calling (app) thread.
pub fn pump() {
    loop {
        let Some(event) = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front() else { return };
        let Some(view) = VIEWS.with(|all| all.borrow().get(&event.id()).cloned()) else {
            match event {
                Event::Navigating(_, _, _, reply) => {
                    let _ = reply.send(false);
                }
                Event::Request(_, _, reply) => {
                    let _ = reply.send(None);
                }
                _ => {}
            }
            continue;
        };
        match event {
            Event::Message(_, text) => (view.handlers.message)(text),
            Event::Started(_, url) => (view.handlers.loaded)(&url, false),
            Event::Finished(_, url) => (view.handlers.loaded)(&url, true),
            Event::Failed(_, url) => (view.handlers.loaded)(&url, false),
            Event::Crashed(_, url) => (view.handlers.crashed)(&url),
            Event::Title(_, title) => (view.handlers.title)(&title),
            Event::Result(_, token, value) => {
                if let Some(done) = view.pending.borrow_mut().remove(&token) {
                    done(Ok(value));
                }
            }
            Event::Navigating(_, url, top, reply) => {
                let _ = reply.send((view.handlers.navigating)(&url, top));
            }
            Event::Request(_, request, reply) => {
                let sender = reply.clone();
                let later: crate::Reply = Box::new(move |response| {
                    let _ = sender.send(Some(response));
                });
                match (view.handlers.request)(request, later) {
                    Action::Pass => {
                        let _ = reply.send(None);
                    }
                    Action::Block => {
                        let _ = reply.send(Some(Response { status: 403, ..Response::default() }));
                    }
                    Action::Respond(response) => {
                        let _ = reply.send(Some(response));
                    }
                    Action::Later => {}
                }
            }
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_lwlaf_WebHost_nativeEvent(
    env: Env,
    _class: *mut c_void,
    id: i64,
    kind: i32,
    first: *mut c_void,
    second: *mut c_void,
) {
    let (a, b) = unsafe { (read(env, first), read(env, second)) };
    let id = id as u64;
    push(match kind {
        0 => Event::Message(id, a),
        1 => Event::Started(id, a),
        2 => Event::Finished(id, a),
        3 => Event::Failed(id, a),
        4 => Event::Crashed(id, a),
        5 => Event::Title(id, a),
        _ => Event::Result(id, a, b),
    });
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_lwlaf_WebHost_nativeNavigating(
    env: Env,
    _class: *mut c_void,
    id: i64,
    url: *mut c_void,
    top: u8,
) -> u8 {
    let url = unsafe { read(env, url) };
    let (reply, answer) = mpsc::channel();
    push(Event::Navigating(id as u64, url, top != 0, reply));
    answer.recv_timeout(Duration::from_millis(500)).unwrap_or(true) as u8
}

fn parse_headers(block: &str) -> Vec<(String, String)> {
    block
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect()
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n =
            (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_lwlaf_WebHost_nativeRequest(
    env: Env,
    _class: *mut c_void,
    id: i64,
    method: *mut c_void,
    url: *mut c_void,
    headers: *mut c_void,
    top: u8,
) -> *mut c_void {
    let request = unsafe {
        Request {
            method: read(env, method),
            url: read(env, url),
            headers: parse_headers(&read(env, headers)),
            body: Vec::new(),
            top_level: top != 0,
            destination: if top != 0 { "document" } else { "" },
        }
    };
    let (reply, answer) = mpsc::channel();
    push(Event::Request(id as u64, request, reply));
    match answer.recv_timeout(Duration::from_secs(30)) {
        Ok(Some(response)) => {
            let mut out = format!("{}\n", response.status);
            for (name, value) in &response.headers {
                out.push_str(&format!("{name}: {value}\n"));
            }
            out.push('\n');
            out.push_str(&base64(&response.body));
            unsafe { text(env, &out) }
        }
        _ => std::ptr::null_mut(),
    }
}

fn js_literal(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Makes the page's `window.webkit.messageHandlers.ipc.postMessage` (the macOS contract) reach `WebHost`.
const BRIDGE: &str = "if (!window.webkit) { window.webkit = { messageHandlers: { ipc: { postMessage: function (m) { window.__lwlaf_android.postMessage(typeof m === 'string' ? m : JSON.stringify(m)); } } } }; }";

pub struct Webview {
    inner: Rc<Inner>,
}

impl Webview {
    pub fn create(parent: usize, bounds: Bounds, config: Config, handlers: Handlers, ready: Done<Webview>) {
        if parent == 0 {
            return ready(Err("the window has no native handle".to_string()));
        }
        *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) = parent;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let agent = config.user_agent.clone().unwrap_or_default();
        let schemes = config.schemes.join(",");
        let made = host_void(
            c"create",
            c"(Landroid/app/Activity;JIIIILjava/lang/String;Ljava/lang/String;Z)V",
            |env, activity| unsafe {
                vec![
                    Value { object: activity },
                    Value { long: id as i64 },
                    Value { int: bounds.x },
                    Value { int: bounds.y },
                    Value { int: bounds.width as i32 },
                    Value { int: bounds.height as i32 },
                    Value { object: text(env, &agent) },
                    Value { object: text(env, &schemes) },
                    Value { boolean: config.devtools as u8 },
                ]
            },
        );
        if let Err(e) = made {
            return ready(Err(e));
        }
        let inner =
            Rc::new(Inner { id, handlers, pending: RefCell::new(HashMap::new()), zoom: std::cell::Cell::new(1.0) });
        VIEWS.with(|all| all.borrow_mut().insert(id, inner.clone()));
        let view = Webview { inner };
        if let Err(e) = view.init_script(BRIDGE) {
            return ready(Err(e));
        }
        ready(Ok(view));
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        run(self.inner.id, "navigate", url)
    }

    pub fn load_html(&self, html: &str) -> Result<(), String> {
        run(self.inner.id, "html", html)
    }

    pub fn eval(&self, script: &str, done: Done<String>) {
        let token = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
        self.inner.pending.borrow_mut().insert(token.clone(), done);
        if let Err(e) = run(self.inner.id, &format!("eval:{token}"), script)
            && let Some(done) = self.inner.pending.borrow_mut().remove(&token)
        {
            done(Err(e));
        }
    }

    pub fn init_script(&self, script: &str) -> Result<(), String> {
        run(self.inner.id, "script", script)
    }

    pub fn init_scripts(&self, scripts: Vec<String>, done: Done<()>) {
        done(scripts.iter().try_for_each(|script| self.init_script(script)));
    }

    pub fn post_message(&self, message: &str) -> Result<(), String> {
        let script = format!("window.__lwlaf_receive && window.__lwlaf_receive({});", js_literal(message));
        self.eval(&script, Box::new(|_| {}));
        Ok(())
    }

    pub fn set_bounds(&self, bounds: Bounds) -> Result<(), String> {
        run(self.inner.id, "bounds", &format!("{},{},{},{}", bounds.x, bounds.y, bounds.width, bounds.height))
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        run(self.inner.id, "visible", if visible { "1" } else { "0" })
    }

    pub fn focus(&self) -> Result<(), String> {
        run(self.inner.id, "focus", "")
    }

    pub fn reload(&self) -> Result<(), String> {
        run(self.inner.id, "reload", "")
    }

    pub fn stop(&self) -> Result<(), String> {
        run(self.inner.id, "stop", "")
    }

    pub fn go_back(&self) -> Result<(), String> {
        run(self.inner.id, "back", "")
    }

    pub fn go_forward(&self) -> Result<(), String> {
        run(self.inner.id, "forward", "")
    }

    pub fn url(&self) -> String {
        let id = self.inner.id as i64;
        host_string(c"url", c"(J)Ljava/lang/String;", |_| vec![Value { long: id }])
    }

    pub fn set_zoom(&self, factor: f64) -> Result<(), String> {
        self.inner.zoom.set(factor);
        run(self.inner.id, "zoom", &factor.to_string())
    }

    pub fn zoom(&self) -> f64 {
        self.inner.zoom.get()
    }

    pub fn set_user_agent(&self, agent: &str) -> Result<(), String> {
        run(self.inner.id, "agent", agent)
    }

    pub fn set_background(&self, color: [u8; 4]) -> Result<(), String> {
        let argb = (color[3] as u32) << 24 | (color[0] as u32) << 16 | (color[1] as u32) << 8 | color[2] as u32;
        run(self.inner.id, "background", &argb.to_string())
    }

    pub fn cookies(&self, url: Option<&str>, done: Done<Vec<Cookie>>) {
        let address = url.map(str::to_string).unwrap_or_else(|| self.url());
        let id = self.inner.id as i64;
        let all = host_string(c"cookies", c"(JLjava/lang/String;)Ljava/lang/String;", |env| unsafe {
            vec![Value { long: id }, Value { object: text(env, &address) }]
        });
        let domain =
            address.split("://").nth(1).and_then(|rest| rest.split(['/', ':']).next()).unwrap_or("").to_string();
        done(Ok(all
            .split("; ")
            .filter_map(|pair| pair.split_once('='))
            .map(|(name, value)| Cookie {
                name: name.to_string(),
                value: value.to_string(),
                domain: domain.clone(),
                path: "/".to_string(),
                ..Cookie::default()
            })
            .collect()));
    }

    pub fn set_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        let host = cookie.domain.trim_start_matches('.');
        let scheme = if cookie.secure { "https" } else { "http" };
        let mut value = format!(
            "{}={}; Path={}",
            cookie.name,
            cookie.value,
            if cookie.path.is_empty() { "/" } else { &cookie.path }
        );
        if cookie.secure {
            value.push_str("; Secure");
        }
        if cookie.http_only {
            value.push_str("; HttpOnly");
        }
        run(self.inner.id, "cookie", &format!("{scheme}://{host}|{value}"))
    }

    pub fn delete_cookie(&self, name: &str, domain: &str, path: &str) -> Result<(), String> {
        let host = domain.trim_start_matches('.');
        let path = if path.is_empty() { "/" } else { path };
        run(self.inner.id, "cookie", &format!("https://{host}|{name}=; Path={path}; Max-Age=0"))
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        run(self.inner.id, "clear-cookies", "")
    }

    pub fn print_pdf(&self, done: Done<Vec<u8>>) {
        done(Err("printing to PDF is not available on Android yet".to_string()));
    }

    pub fn open_devtools(&self) -> Result<(), String> {
        Err("open chrome://inspect on a computer to inspect this web view".to_string())
    }

    pub fn close(&self) {
        let _ = run(self.inner.id, "close", "");
        VIEWS.with(|all| all.borrow_mut().remove(&self.inner.id));
    }
}
