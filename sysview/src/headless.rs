//! A webview without a visible window, for programs that need a page they can navigate and script but not show: the
//! agent's browser tools are the user. `Headless::start(Options)` starts a thread that owns a hidden host window and one
//! `Webview`, runs that thread's message loop, and takes jobs over a channel; `navigate` and `eval` block the caller until
//! the page has loaded or the script has answered, or until the timeout passes.
//!
//! Only Windows is written: the hidden window is a `STATIC` pop-up that is never shown, which WebView2 accepts as a
//! parent. On other systems `start` returns an error that says so (`supported()` tells in advance), because WebKitGTK
//! needs an X11 window and WKWebView the main thread.

use crate::{Action, Bounds, Config, Handlers, Webview};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Block = Arc<dyn Fn(&str, &str, &str) -> bool + Send + Sync>;
pub type Cosmetic = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
pub type Allow = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// `config` is the usual webview configuration (its `intercept_web` is set when `block` or `cosmetic` is given), `scripts`
/// run in every document before its own, `width` and `height` size the page. `allow` is asked about every navigation;
/// `block(url, page origin, destination)` about every sub-request; `cosmetic(url)` may answer a request with a stylesheet.
#[derive(Clone, Default)]
pub struct Options {
    pub config: Config,
    pub scripts: Vec<String>,
    pub width: u32,
    pub height: u32,
    pub allow: Option<Allow>,
    pub block: Option<Block>,
    pub cosmetic: Option<Cosmetic>,
}

enum Job {
    Navigate(String, Sender<Result<(), String>>),
    Eval(String, Sender<Result<String, String>>),
}

pub struct Headless {
    jobs: Mutex<Sender<Job>>,
}

pub fn supported() -> bool {
    cfg!(windows)
}

fn origin_of(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}", rest.split(['/', '?', '#']).next().unwrap_or("")),
        None => String::new(),
    }
}

impl Headless {
    pub fn start(options: Options) -> Result<Headless, String> {
        if !supported() {
            return Err(
                "headless pages need a window to host the system webview, which is only written for Windows".into()
            );
        }
        let (jobs, queue) = mpsc::channel();
        let (started, ready) = mpsc::channel();
        std::thread::Builder::new()
            .name("sysview-headless".into())
            .spawn(move || run(options, queue, started))
            .map_err(|e| e.to_string())?;
        ready.recv().map_err(|_| "the headless webview thread stopped".to_string())??;
        Ok(Headless { jobs: Mutex::new(jobs) })
    }

    fn send(&self, job: Job) -> Result<(), String> {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(job)
            .map_err(|_| "the headless webview stopped".to_string())
    }

    pub fn navigate(&self, url: &str, timeout: Duration) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.send(Job::Navigate(url.to_string(), tx))?;
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err("the page did not finish loading in time".into()),
            Err(RecvTimeoutError::Disconnected) => Err("the headless webview stopped".into()),
        }
    }

    pub fn eval(&self, script: &str, timeout: Duration) -> Result<String, String> {
        let (tx, rx) = mpsc::channel();
        self.send(Job::Eval(script.to_string(), tx))?;
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err("the script did not finish in time".into()),
            Err(RecvTimeoutError::Disconnected) => Err("the headless webview stopped".into()),
        }
    }
}

/// The thread: waits for the webview to be created, installs the scripts, reports back to `start`, then loops on
/// messages and jobs. A navigation job finishes when the page reports it has loaded, failed, crashed or been refused by
/// `allow`.
fn run(options: Options, queue: mpsc::Receiver<Job>, started: Sender<Result<(), String>>) {
    let host = match host::open() {
        Ok(host) => host,
        Err(e) => {
            let _ = started.send(Err(e));
            return;
        }
    };
    let waiting: Rc<RefCell<Option<Sender<Result<(), String>>>>> = Rc::default();
    let page: Rc<RefCell<String>> = Rc::default();
    let crashed: Rc<RefCell<Option<String>>> = Rc::default();
    let mut config = options.config.clone();
    config.intercept_web = options.block.is_some() || options.cosmetic.is_some();
    let mut handlers = Handlers::default();
    {
        let (allow, waiting, page) = (options.allow.clone(), waiting.clone(), page.clone());
        handlers.navigating = Rc::new(move |url, _| {
            if let Some(allow) = &allow
                && !allow(url)
            {
                if let Some(reply) = waiting.borrow_mut().take() {
                    let _ = reply.send(Err(format!("{url} is blocked")));
                }
                return false;
            }
            *page.borrow_mut() = origin_of(url);
            true
        });
    }
    {
        let (waiting, page) = (waiting.clone(), page.clone());
        handlers.loaded = Rc::new(move |url, ok| {
            *page.borrow_mut() = origin_of(url);
            if let Some(reply) = waiting.borrow_mut().take() {
                let _ = reply.send(if ok { Ok(()) } else { Err(format!("{url} did not load")) });
            }
        });
    }
    {
        let (crashed, waiting) = (crashed.clone(), waiting.clone());
        handlers.crashed = Rc::new(move |reason| {
            *crashed.borrow_mut() = Some(reason.to_string());
            if let Some(reply) = waiting.borrow_mut().take() {
                let _ = reply.send(Err(format!("the page crashed: {reason}")));
            }
        });
    }
    {
        let (block, cosmetic, page) = (options.block.clone(), options.cosmetic.clone(), page.clone());
        handlers.request = Rc::new(move |request, _| {
            if let Some(css) = cosmetic.as_ref().and_then(|answer| answer(&request.url)) {
                return Action::Respond(crate::Response {
                    status: 200,
                    headers: vec![
                        ("content-type".into(), "text/css; charset=utf-8".into()),
                        ("access-control-allow-origin".into(), "*".into()),
                    ],
                    body: css.into_bytes(),
                });
            }
            if let Some(block) = &block
                && block(&request.url, &page.borrow(), request.destination)
            {
                return Action::Block;
            }
            Action::Pass
        });
    }
    let view: Rc<RefCell<Option<Result<Webview, String>>>> = Rc::default();
    let bounds = Bounds { x: 0, y: 0, width: options.width.max(1), height: options.height.max(1) };
    let slot = view.clone();
    Webview::create(host.handle, bounds, config, handlers, Box::new(move |made| *slot.borrow_mut() = Some(made)));
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while view.borrow().is_none() {
        if std::time::Instant::now() > deadline {
            let _ = started.send(Err("the system webview did not start in time".into()));
            return;
        }
        host::pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    let webview = match view.borrow_mut().take() {
        Some(Ok(webview)) => webview,
        Some(Err(e)) => {
            let _ = started.send(Err(e));
            return;
        }
        None => return,
    };
    let installed: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let slot = installed.clone();
    webview.init_scripts(options.scripts.clone(), Box::new(move |result| *slot.borrow_mut() = Some(result)));
    while installed.borrow().is_none() {
        host::pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    if let Some(Err(e)) = installed.borrow_mut().take() {
        let _ = started.send(Err(e));
        return;
    }
    let _ = started.send(Ok(()));
    loop {
        host::pump();
        match queue.recv_timeout(Duration::from_millis(5)) {
            Ok(Job::Navigate(url, reply)) => {
                if let Some(reason) = crashed.borrow().clone() {
                    let _ = reply.send(Err(format!("the page crashed earlier: {reason}")));
                    continue;
                }
                *waiting.borrow_mut() = Some(reply);
                if let Err(e) = webview.navigate(&url)
                    && let Some(reply) = waiting.borrow_mut().take()
                {
                    let _ = reply.send(Err(e));
                }
            }
            Ok(Job::Eval(script, reply)) => {
                webview.eval(
                    &script,
                    Box::new(move |result| {
                        let _ = reply.send(result);
                    }),
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    webview.close();
}

#[cfg(windows)]
mod host {
    use crate::win::ffi::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, Msg, PeekMessageW, TranslateMessage, wide,
    };

    pub struct Host {
        pub handle: usize,
    }

    pub fn open() -> Result<Host, String> {
        let class = wide("STATIC");
        let title = wide("sysview");
        let handle = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0x8000_0000,
                0,
                0,
                1280,
                800,
                0,
                0,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == 0 {
            return Err("the window that hosts the headless webview could not be created".into());
        }
        Ok(Host { handle: handle as usize })
    }

    impl Drop for Host {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.handle as isize) };
        }
    }

    pub fn pump() {
        let mut message: Msg = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut message, 0, 0, 0, 1) } != 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

#[cfg(not(windows))]
mod host {
    pub struct Host {
        pub handle: usize,
    }

    pub fn open() -> Result<Host, String> {
        Err("headless pages are only written for Windows".into())
    }

    pub fn pump() {}
}
