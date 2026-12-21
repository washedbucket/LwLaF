//! What the desktop modules share: where native events (menu clicks, tray clicks, shortcuts) go, the thread
//! native calls run on, and the operations on a window's native handle (move, size, focus, minimize...).
//!
//! On Windows a hidden window on a thread of its own owns the tray icon, the hotkeys and popup menus. On macOS
//! AppKit only answers on the main thread, so calls queue for the window loop ([`on_main`]). On Linux the calls
//! go through a libX11 connection of LwLaF's own, beside Nrl's.

use crate::App;
use serde_json::{Value, json};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

static APP: Mutex<Option<App>> = Mutex::new(None);

/// The app native events go to; set when the app starts.
pub(crate) fn attach(app: &App) {
    *APP.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());
}

/// Hands a native event to the app's backend listeners and the frontend.
pub fn emit(name: &str, payload: Value) {
    let app = APP.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(app) = app {
        app.dispatch(name, payload);
    }
}

type Job = Box<dyn FnOnce() + Send>;
static MAIN: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static MAIN_RUNS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MAIN_THREAD: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();

/// Runs `job` on the main (window loop) thread and waits for its answer. Without a window loop (headless) it runs
/// here; AppKit calls then fail, which the callers report.
pub fn on_main<R: Send + 'static>(job: impl FnOnce() -> R + Send + 'static) -> Result<R, String> {
    if !MAIN_RUNS.load(std::sync::atomic::Ordering::Relaxed) || MAIN_THREAD.get() == Some(&std::thread::current().id())
    {
        return Ok(job());
    }
    let (tx, rx) = mpsc::channel();
    MAIN.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(move || {
        let _ = tx.send(job());
    }));
    rx.recv_timeout(Duration::from_secs(600)).map_err(|_| "the window loop did not answer".to_string())
}

/// Called by the window loop each turn.
pub(crate) fn run_main_jobs() {
    MAIN_THREAD.get_or_init(|| std::thread::current().id());
    MAIN_RUNS.store(true, std::sync::atomic::Ordering::Relaxed);
    let jobs = std::mem::take(&mut *MAIN.lock().unwrap_or_else(|e| e.into_inner()));
    for job in jobs {
        job();
    }
}

/// The text Nrl's window is first opened with, so its native handle can be found by title; the real title
/// follows at once.
pub fn marker(label: &str) -> String {
    format!("lwlaf-{}-{label}", std::process::id())
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use nrl::platform::Native as Window;

#[cfg(any(target_os = "ios", target_os = "android"))]
pub use crate::mobile::Window;

/// A window's native handle: HWND, X11 window id or NSWindow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(pub usize);

/// A shortcut such as `CmdOrCtrl+Shift+K` as (ctrl, shift, alt, super, key).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Accelerator {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_: bool,
    pub key: String,
}

impl Accelerator {
    pub fn parse(text: &str) -> Result<Accelerator, String> {
        let mut a = Accelerator { ctrl: false, shift: false, alt: false, super_: false, key: String::new() };
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "cmdorctrl" | "commandorcontrol" => {
                    if cfg!(target_os = "macos") {
                        a.super_ = true
                    } else {
                        a.ctrl = true
                    }
                }
                "ctrl" | "control" => a.ctrl = true,
                "shift" => a.shift = true,
                "alt" | "option" => a.alt = true,
                "super" | "cmd" | "command" | "meta" | "win" => a.super_ = true,
                "" => return Err(format!("`{text}` is not a shortcut")),
                _ if a.key.is_empty() => a.key = part.to_string(),
                _ => return Err(format!("`{text}` names more than one key")),
            }
        }
        if a.key.is_empty() {
            return Err(format!("`{text}` names no key"));
        }
        Ok(a)
    }

    /// The Windows virtual-key code.
    pub fn virtual_key(&self) -> Option<u32> {
        let key = self.key.to_ascii_uppercase();
        let named = match key.as_str() {
            "SPACE" => 0x20,
            "ENTER" | "RETURN" => 0x0D,
            "TAB" => 0x09,
            "ESC" | "ESCAPE" => 0x1B,
            "BACKSPACE" => 0x08,
            "DELETE" => 0x2E,
            "INSERT" => 0x2D,
            "HOME" => 0x24,
            "END" => 0x23,
            "PAGEUP" => 0x21,
            "PAGEDOWN" => 0x22,
            "LEFT" => 0x25,
            "UP" => 0x26,
            "RIGHT" => 0x27,
            "DOWN" => 0x28,
            _ => 0,
        };
        if named != 0 {
            return Some(named);
        }
        if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
            return Some(0x6F + n);
        }
        let mut chars = key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphanumeric() => Some(c as u32),
            _ => None,
        }
    }

    /// The X11 keysym name.
    pub fn keysym(&self) -> String {
        match self.key.to_ascii_lowercase().as_str() {
            "space" => "space".into(),
            "enter" | "return" => "Return".into(),
            "tab" => "Tab".into(),
            "esc" | "escape" => "Escape".into(),
            "backspace" => "BackSpace".into(),
            "delete" => "Delete".into(),
            "insert" => "Insert".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" => "Prior".into(),
            "pagedown" => "Next".into(),
            "left" => "Left".into(),
            "up" => "Up".into(),
            "right" => "Right".into(),
            "down" => "Down".into(),
            k if k.len() > 1 && k.starts_with('f') => k.to_ascii_uppercase(),
            k => k.to_string(),
        }
    }

    /// The macOS virtual key code (US layout).
    pub fn mac_key(&self) -> Option<u32> {
        const LETTERS: [u32; 26] = [
            0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F, 0x23, 0x0C, 0x0F,
            0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
        ];
        const DIGITS: [u32; 10] = [0x1D, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19];
        const F: [u32; 12] = [0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F];
        let key = self.key.to_ascii_uppercase();
        Some(match key.as_str() {
            "SPACE" => 0x31,
            "ENTER" | "RETURN" => 0x24,
            "TAB" => 0x30,
            "ESC" | "ESCAPE" => 0x35,
            "BACKSPACE" => 0x33,
            "DELETE" => 0x75,
            "HOME" => 0x73,
            "END" => 0x77,
            "PAGEUP" => 0x74,
            "PAGEDOWN" => 0x79,
            "LEFT" => 0x7B,
            "RIGHT" => 0x7C,
            "DOWN" => 0x7D,
            "UP" => 0x7E,
            k if k.len() > 1 && k.starts_with('F') => *F.get(k[1..].parse::<usize>().ok()?.checked_sub(1)?)?,
            k if k.len() == 1 => {
                let c = k.as_bytes()[0];
                match c {
                    b'A'..=b'Z' => LETTERS[(c - b'A') as usize],
                    b'0'..=b'9' => DIGITS[(c - b'0') as usize],
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

/// Runs a program and returns its standard output when it exits successfully; `None` when it is missing,
/// failed or was cancelled. Used for the helpers Linux desktops ship (zenity, xdg-open, notify-send...).
pub fn output(program: &str, args: &[&str], input: Option<&[u8]>) -> Option<Vec<u8>> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(input) = input {
        let mut stdin = child.stdin.take()?;
        let _ = stdin.write_all(input);
    }
    let out = child.wait_with_output().ok()?;
    out.status.success().then_some(out.stdout)
}

pub fn has(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths)
            .any(|dir| dir.join(program).is_file() || dir.join(format!("{program}.exe")).is_file())
    })
}

/// Finds the native handle of the window opened with [`marker`]`(label)`.
pub fn find(label: &str) -> Option<Handle> {
    let marker = marker(label);
    #[cfg(windows)]
    {
        use crate::ffi::win::*;
        let (class, title) = (wide("NrlWindow"), wide(&marker));
        let hwnd = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
        (!hwnd.is_null()).then_some(Handle(hwnd as usize))
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = marker;
        Some(Handle(crate::mobile::parent())).filter(|h| h.0 != 0)
    }
    #[cfg(desk_unix)]
    {
        x11::with(|c| c.find(&marker).map(|w| Handle(w as usize))).flatten()
    }
    #[cfg(target_os = "macos")]
    {
        use crate::ffi::objc::*;
        on_main(move || {
            let windows = crate::send!(crate::send!(class("NSApplication"), "sharedApplication"), "windows");
            let count = crate::send!(@ret usize; windows, "count");
            (0..count)
                .map(|i| crate::send!(windows, "objectAtIndex:", i))
                .find(|w| string(crate::send!(*w, "title")) == marker)
                .map(|w| Handle(w as usize))
        })
        .ok()
        .flatten()
    }
    #[cfg(no_desk)]
    {
        let _ = marker;
        None
    }
}

#[cfg(desk_unix)]
pub mod x11 {
    use crate::ffi::x11::Connection;
    use std::sync::Mutex;

    static CONNECTION: Mutex<Option<Connection>> = Mutex::new(None);

    /// Runs `f` with LwLaF's X connection, opening it on first use.
    pub fn with<R>(f: impl FnOnce(&Connection) -> R) -> Option<R> {
        let mut guard = CONNECTION.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Connection::open().ok();
        }
        guard.as_ref().map(f)
    }
}

/// Runs a window operation on a native handle. `op` is one of position, size, setPosition {x, y}, setSize
/// {width, height}, focus, minimize, maximize, unmaximize, isMaximized, show, hide, setAlwaysOnTop {on}.
pub fn window_op(handle: Handle, op: &str, args: &Value) -> Result<Value, String> {
    let int = |key: &str| {
        args.get(key).and_then(Value::as_f64).map(|v| v as i32).ok_or_else(|| format!("`{key}` is missing"))
    };
    let on = args.get("on").or(args.get("value")).and_then(Value::as_bool).unwrap_or(true);
    #[cfg(windows)]
    {
        use crate::ffi::win::*;
        let hwnd = handle.0 as Hwnd;
        let (mut outer, mut inner) = (Rect::default(), Rect::default());
        unsafe {
            GetWindowRect(hwnd, &mut outer);
            GetClientRect(hwnd, &mut inner);
        }
        const NOSIZE: u32 = 1;
        const NOMOVE: u32 = 2;
        const NOZORDER: u32 = 4;
        const NOACTIVATE: u32 = 0x10;
        unsafe {
            match op {
                "position" => return Ok(json!({ "x": outer.left, "y": outer.top })),
                "size" => return Ok(json!({ "width": inner.right - inner.left, "height": inner.bottom - inner.top })),
                "setPosition" => {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        int("x")?,
                        int("y")?,
                        0,
                        0,
                        NOSIZE | NOZORDER | NOACTIVATE,
                    );
                }
                "setSize" => {
                    // The frame around the page stays as it is; the page gets the size asked for.
                    let (fw, fh) = (
                        (outer.right - outer.left) - (inner.right - inner.left),
                        (outer.bottom - outer.top) - (inner.bottom - inner.top),
                    );
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        int("width")? + fw,
                        int("height")? + fh,
                        NOMOVE | NOZORDER | NOACTIVATE,
                    );
                }
                "fit" => {
                    let mut work: Rect = std::mem::zeroed();
                    if SystemParametersInfoW(0x30, 0, (&mut work as *mut Rect).cast(), 0) != 0
                        && (outer.right > work.right || outer.bottom > work.bottom)
                    {
                        let width = (outer.right - outer.left).min(work.right - work.left);
                        let height = (outer.bottom - outer.top).min(work.bottom - work.top);
                        let x = work.left + (work.right - work.left - width) / 2;
                        let y = work.top + (work.bottom - work.top - height) / 2;
                        SetWindowPos(hwnd, std::ptr::null_mut(), x, y, width, height, NOZORDER | NOACTIVATE);
                    }
                }
                "focus" => {
                    if IsIconic(hwnd) != 0 {
                        // SW_RESTORE
                        ShowWindow(hwnd, 9);
                    }
                    SetForegroundWindow(hwnd);
                }
                "minimize" => {
                    ShowWindow(hwnd, 6);
                }
                "maximize" => {
                    ShowWindow(hwnd, 3);
                }
                "unmaximize" => {
                    ShowWindow(hwnd, 9);
                }
                "isMaximized" => return Ok(Value::from(IsZoomed(hwnd) != 0)),
                "isMinimized" => return Ok(Value::from(IsIconic(hwnd) != 0)),
                "isVisible" => return Ok(Value::from(IsWindowVisible(hwnd) != 0)),
                "isFocused" => return Ok(Value::from(GetForegroundWindow() == hwnd)),
                "show" => {
                    ShowWindow(hwnd, 5);
                }
                "hide" => {
                    ShowWindow(hwnd, 0);
                }
                "setAlwaysOnTop" => {
                    // HWND_TOPMOST / HWND_NOTOPMOST
                    SetWindowPos(
                        hwnd,
                        if on { -1isize as Hwnd } else { -2isize as Hwnd },
                        0,
                        0,
                        0,
                        0,
                        NOSIZE | NOMOVE | NOACTIVATE,
                    );
                }
                _ => return Err(format!("there is no window operation `{op}`")),
            }
        }
        Ok(Value::Null)
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (handle, int, on);
        match op {
            "size" => {
                let (width, height) = crate::mobile::size();
                Ok(json!({ "width": width, "height": height }))
            }
            "position" => Ok(json!({ "x": 0, "y": 0 })),
            "isMaximized" => Ok(Value::Bool(true)),
            _ => Ok(Value::Null),
        }
    }
    #[cfg(desk_unix)]
    {
        use std::ffi::{c_int, c_uint};
        let window = handle.0 as crate::ffi::x11::Window;
        x11::with(|c| unsafe {
            let x = &c.x;
            let d = c.display;
            let geometry = || {
                let (mut root, mut gx, mut gy, mut w, mut h, mut border, mut depth) =
                    (0, 0 as c_int, 0 as c_int, 0 as c_uint, 0 as c_uint, 0 as c_uint, 0 as c_uint);
                (x.XGetGeometry)(d, window, &mut root, &mut gx, &mut gy, &mut w, &mut h, &mut border, &mut depth);
                let (mut rx, mut ry, mut child) = (0, 0, 0);
                (x.XTranslateCoordinates)(d, window, root, 0, 0, &mut rx, &mut ry, &mut child);
                (rx, ry, w, h)
            };
            let result = match op {
                "position" => {
                    let (rx, ry, _, _) = geometry();
                    return Ok(json!({ "x": rx, "y": ry }));
                }
                "size" => {
                    let (_, _, w, h) = geometry();
                    return Ok(json!({ "width": w, "height": h }));
                }
                "setPosition" => (x.XMoveWindow)(d, window, int("x")?, int("y")?),
                "setSize" => {
                    (x.XResizeWindow)(d, window, int("width")?.max(1) as c_uint, int("height")?.max(1) as c_uint)
                }
                "focus" => {
                    (x.XMapWindow)(d, window);
                    (x.XRaiseWindow)(d, window);
                    (x.XSetInputFocus)(d, window, 2, 0)
                }
                "minimize" => (x.XIconifyWindow)(d, window, (x.XDefaultScreen)(d)),
                "maximize" | "unmaximize" => {
                    c.wm_state(window, op == "maximize", "_NET_WM_STATE_MAXIMIZED_VERT");
                    0
                }
                "setAlwaysOnTop" => {
                    c.wm_state(window, on, "_NET_WM_STATE_ABOVE");
                    0
                }
                "show" => (x.XMapWindow)(d, window),
                "hide" => (x.XUnmapWindow)(d, window),
                // Current limit: reading the maximized and focused states needs _NET_WM_STATE property reads; add XGetWindowProperty when an app needs them.
                "isMaximized" | "isMinimized" | "isFocused" => return Ok(Value::from(false)),
                "isVisible" => return Ok(Value::from(true)),
                _ => return Err(format!("there is no window operation `{op}`")),
            };
            let _ = result;
            (x.XFlush)(d);
            Ok(Value::Null)
        })
        .unwrap_or_else(|| Err("cannot reach the X server".into()))
    }
    #[cfg(target_os = "macos")]
    {
        use crate::ffi::objc::*;
        let (x, y, w, h) = (int("x"), int("y"), int("width"), int("height"));
        let op = op.to_string();
        on_main(move || -> Result<Value, String> {
            let window = handle.0 as Id;
            // Cocoa counts from the bottom left of the main screen; apps count from the top left.
            let screen = frame(crate::send!(class("NSScreen"), "mainScreen"));
            let now = frame(window);
            let content = frame(crate::send!(window, "contentView"));
            match op.as_str() {
                "position" => return Ok(json!({ "x": now.x, "y": screen.h - now.y - now.h })),
                "size" => return Ok(json!({ "width": content.w, "height": content.h })),
                "setPosition" => {
                    let point = Point { x: x? as f64, y: screen.h - y? as f64 };
                    crate::send!(@ret (); window, "setFrameTopLeftPoint:", point);
                }
                "setSize" => {
                    let size = Point { x: w? as f64, y: h? as f64 };
                    crate::send!(@ret (); window, "setContentSize:", size);
                }
                "focus" | "show" => {
                    crate::send!(@ret (); window, "makeKeyAndOrderFront:", std::ptr::null_mut::<std::ffi::c_void>());
                    crate::send!(@ret (); crate::send!(class("NSApplication"), "sharedApplication"), "activateIgnoringOtherApps:", true);
                }
                "minimize" => crate::send!(@ret (); window, "miniaturize:", std::ptr::null_mut::<std::ffi::c_void>()),
                "maximize" | "unmaximize" => {
                    let zoomed = crate::send!(@ret bool; window, "isZoomed");
                    if zoomed != (op == "maximize") {
                        crate::send!(@ret (); window, "zoom:", std::ptr::null_mut::<std::ffi::c_void>());
                    }
                }
                "isMaximized" => return Ok(Value::from(crate::send!(@ret bool; window, "isZoomed"))),
                "isMinimized" => return Ok(Value::from(crate::send!(@ret bool; window, "isMiniaturized"))),
                "isVisible" => return Ok(Value::from(crate::send!(@ret bool; window, "isVisible"))),
                "isFocused" => return Ok(Value::from(crate::send!(@ret bool; window, "isKeyWindow"))),
                "hide" => crate::send!(@ret (); window, "orderOut:", std::ptr::null_mut::<std::ffi::c_void>()),
                "setAlwaysOnTop" => crate::send!(@ret (); window, "setLevel:", if on { 3isize } else { 0isize }),
                _ => return Err(format!("there is no window operation `{op}`")),
            }
            Ok(Value::Null)
        })?
    }
    #[cfg(no_desk)]
    {
        let _ = (handle, int, on);
        Err(format!("window operations are not written for this platform ({op})"))
    }
}

/// The Windows thread that owns the tray icon, the hotkeys and popup menus.
#[cfg(windows)]
pub mod desk {
    use crate::ffi::win::*;
    use std::sync::{Mutex, OnceLock, mpsc};

    type Job = Box<dyn FnOnce(Hwnd) + Send>;
    static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
    static WINDOW: OnceLock<usize> = OnceLock::new();
    pub const TRAY_MESSAGE: u32 = WM_APP + 1;

    /// What the desk window's messages are handed to: hotkeys and tray clicks.
    pub static HOTKEY: Mutex<Option<fn(i32)>> = Mutex::new(None);
    pub static TRAY: Mutex<Option<fn(Hwnd, u32)>> = Mutex::new(None);

    unsafe extern "system" fn proc_(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
        match msg {
            WM_APP => {
                let jobs = std::mem::take(&mut *JOBS.lock().unwrap_or_else(|e| e.into_inner()));
                for job in jobs {
                    job(hwnd);
                }
                0
            }
            WM_HOTKEY => {
                if let Some(f) = *HOTKEY.lock().unwrap_or_else(|e| e.into_inner()) {
                    f(w as i32);
                }
                0
            }
            TRAY_MESSAGE => {
                if let Some(f) = *TRAY.lock().unwrap_or_else(|e| e.into_inner()) {
                    f(hwnd, l as u32 & 0xFFFF);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
        }
    }

    fn window() -> Result<Hwnd, String> {
        if let Some(h) = WINDOW.get() {
            return Ok(*h as Hwnd);
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("lwlaf-desk".into())
            .spawn(move || unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = wide("LwLaFDesk");
                let wc = WndClassExW {
                    size: size_of::<WndClassExW>() as u32,
                    style: 0,
                    proc_,
                    cls_extra: 0,
                    wnd_extra: 0,
                    instance,
                    icon: std::ptr::null_mut(),
                    cursor: std::ptr::null_mut(),
                    background: std::ptr::null_mut(),
                    menu_name: std::ptr::null(),
                    class_name: class.as_ptr(),
                    icon_small: std::ptr::null_mut(),
                };
                RegisterClassExW(&wc);
                // A hidden top-level tool window: popup menus and the tray need one that can take the foreground.
                let hwnd = CreateWindowExW(
                    0x80,
                    class.as_ptr(),
                    class.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null_mut(),
                );
                let _ = tx.send(hwnd as usize);
                if hwnd.is_null() {
                    return;
                }
                let mut msg: Msg = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .map_err(|e| e.to_string())?;
        let hwnd = rx.recv().map_err(|_| "the desktop thread did not start".to_string())?;
        if hwnd == 0 {
            return Err("CreateWindowExW failed for the desktop thread".into());
        }
        Ok(*WINDOW.get_or_init(|| hwnd) as Hwnd)
    }

    /// Runs `job` on the desk thread with its window and waits for the answer.
    ///
    /// On Windows the `fit` operation moves a window that reaches past the desktop work area back inside it, shrinking it if needed. The first window is fitted once its size for the screen scale is set.
    pub fn run<R: Send + 'static>(job: impl FnOnce(Hwnd) -> R + Send + 'static) -> Result<R, String> {
        let hwnd = window()?;
        let (tx, rx) = mpsc::channel();
        JOBS.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(move |h| {
            let _ = tx.send(job(h));
        }));
        unsafe { PostMessageW(hwnd, WM_APP, 0, 0) };
        rx.recv().map_err(|_| "the desktop thread stopped".to_string())
    }
}
