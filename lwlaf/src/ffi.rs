//! The operating system calls the desktop modules share: user32/shell32/comdlg32 on Windows, libX11 (loaded at
//! run time, as Nrl does) on Linux and the BSDs, and the Objective-C runtime on macOS. Nothing beyond what every
//! install of the system has is linked.

#![allow(non_snake_case, clippy::upper_case_acronyms, dead_code)]

#[cfg(windows)]
pub mod win {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;
    pub type Handle = *mut c_void;

    pub fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// A NUL-terminated UTF-16 buffer back to text.
    pub fn narrow(units: &[u16]) -> String {
        String::from_utf16_lossy(&units[..units.iter().position(|&u| u == 0).unwrap_or(units.len())])
    }

    #[repr(C)]
    pub struct WndClassExW {
        pub size: u32,
        pub style: u32,
        pub proc_: unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize,
        pub cls_extra: i32,
        pub wnd_extra: i32,
        pub instance: Handle,
        pub icon: Handle,
        pub cursor: Handle,
        pub background: Handle,
        pub menu_name: *const u16,
        pub class_name: *const u16,
        pub icon_small: Handle,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    pub struct Msg {
        pub hwnd: Hwnd,
        pub message: u32,
        pub wparam: usize,
        pub lparam: isize,
        pub time: u32,
        pub pt: [i32; 2],
        pub private: u32,
    }

    #[repr(C)]
    pub struct NotifyIconDataW {
        pub size: u32,
        pub hwnd: Hwnd,
        pub id: u32,
        pub flags: u32,
        pub callback_message: u32,
        pub icon: Handle,
        pub tip: [u16; 128],
        pub state: u32,
        pub state_mask: u32,
        pub info: [u16; 256],
        pub timeout_or_version: u32,
        pub info_title: [u16; 64],
        pub info_flags: u32,
        pub guid: [u32; 4],
        pub balloon_icon: Handle,
    }

    #[repr(C)]
    pub struct OpenFileNameW {
        pub size: u32,
        pub owner: Hwnd,
        pub instance: Handle,
        pub filter: *const u16,
        pub custom_filter: *mut u16,
        pub max_custom_filter: u32,
        pub filter_index: u32,
        pub file: *mut u16,
        pub max_file: u32,
        pub file_title: *mut u16,
        pub max_file_title: u32,
        pub initial_dir: *const u16,
        pub title: *const u16,
        pub flags: u32,
        pub file_offset: u16,
        pub file_extension: u16,
        pub default_ext: *const u16,
        pub cust_data: isize,
        pub hook: *mut c_void,
        pub template_name: *const u16,
        pub reserved_ptr: *mut c_void,
        pub reserved: u32,
        pub flags_ex: u32,
    }

    #[repr(C)]
    pub struct BrowseInfoW {
        pub owner: Hwnd,
        pub root: *mut c_void,
        pub display_name: *mut u16,
        pub title: *const u16,
        pub flags: u32,
        pub callback: *mut c_void,
        pub lparam: isize,
        pub image: i32,
    }

    #[repr(C)]
    pub struct IconInfo {
        pub icon: i32,
        pub x_hotspot: u32,
        pub y_hotspot: u32,
        pub mask: Handle,
        pub color: Handle,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetModuleHandleW(name: *const u16) -> Handle;
        pub fn GetCurrentThreadId() -> u32;
        pub fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
        pub fn GlobalLock(mem: Handle) -> *mut c_void;
        pub fn GlobalUnlock(mem: Handle) -> i32;
        pub fn GlobalSize(mem: Handle) -> usize;
        pub fn GlobalFree(mem: Handle) -> Handle;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn RegisterClassExW(class: *const WndClassExW) -> u16;
        pub fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: Handle,
            instance: Handle,
            param: *mut c_void,
        ) -> Hwnd;
        pub fn DefWindowProcW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize;
        pub fn CallWindowProcW(proc_: isize, hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize;
        pub fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        pub fn TranslateMessage(msg: *const Msg) -> i32;
        pub fn DispatchMessageW(msg: *const Msg) -> isize;
        pub fn PostMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> i32;
        pub fn DestroyWindow(hwnd: Hwnd) -> i32;
        pub fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
        pub fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
        pub fn SystemParametersInfoW(action: u32, size: u32, data: *mut core::ffi::c_void, flags: u32) -> i32;
        pub fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn AdjustWindowRect(rect: *mut Rect, style: u32, menu: i32) -> i32;
        pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        pub fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        pub fn IsZoomed(hwnd: Hwnd) -> i32;
        pub fn IsIconic(hwnd: Hwnd) -> i32;
        pub fn IsWindowVisible(hwnd: Hwnd) -> i32;
        pub fn GetForegroundWindow() -> Hwnd;
        pub fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
        pub fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
        pub fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        pub fn CreateMenu() -> Handle;
        pub fn CreatePopupMenu() -> Handle;
        pub fn AppendMenuW(menu: Handle, flags: u32, id: usize, text: *const u16) -> i32;
        pub fn DestroyMenu(menu: Handle) -> i32;
        pub fn SetMenu(hwnd: Hwnd, menu: Handle) -> i32;
        pub fn DrawMenuBar(hwnd: Hwnd) -> i32;
        pub fn TrackPopupMenu(
            menu: Handle,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Hwnd,
            rect: *const Rect,
        ) -> i32;
        pub fn GetCursorPos(point: *mut [i32; 2]) -> i32;
        pub fn OpenClipboard(hwnd: Hwnd) -> i32;
        pub fn CloseClipboard() -> i32;
        pub fn EmptyClipboard() -> i32;
        pub fn GetClipboardData(format: u32) -> Handle;
        pub fn SetClipboardData(format: u32, mem: Handle) -> Handle;
        pub fn IsClipboardFormatAvailable(format: u32) -> i32;
        pub fn RegisterHotKey(hwnd: Hwnd, id: i32, modifiers: u32, key: u32) -> i32;
        pub fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> i32;
        pub fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, kind: u32) -> i32;
        pub fn CreateIconIndirect(info: *const IconInfo) -> Handle;
        pub fn DestroyIcon(icon: Handle) -> i32;
        pub fn LoadIconW(instance: Handle, name: *const u16) -> Handle;
        pub fn VkKeyScanW(ch: u16) -> i16;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        pub fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, data: *const c_void) -> Handle;
        pub fn DeleteObject(object: Handle) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        pub fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
        pub fn ShellExecuteW(
            hwnd: Hwnd,
            verb: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show: i32,
        ) -> Handle;
        pub fn SHBrowseForFolderW(info: *const BrowseInfoW) -> *mut c_void;
        pub fn SHGetPathFromIDListW(list: *const c_void, path: *mut u16) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        pub fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        pub fn CoTaskMemFree(mem: *mut c_void);
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        pub fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
        pub fn GetSaveFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }

    pub const WM_DESTROY: u32 = 0x0002;
    pub const WM_CLOSE: u32 = 0x0010;
    pub const WM_COMMAND: u32 = 0x0111;
    pub const WM_HOTKEY: u32 = 0x0312;
    pub const WM_APP: u32 = 0x8000;
    pub const WM_LBUTTONUP: u32 = 0x0202;
    pub const WM_RBUTTONUP: u32 = 0x0205;
    pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
    pub const GWLP_WNDPROC: i32 = -4;
    pub const MF_STRING: u32 = 0;
    pub const MF_GRAYED: u32 = 1;
    pub const MF_CHECKED: u32 = 8;
    pub const MF_POPUP: u32 = 0x10;
    pub const MF_SEPARATOR: u32 = 0x800;
    pub const CF_UNICODETEXT: u32 = 13;
    pub const CF_DIB: u32 = 8;
    pub const GMEM_MOVEABLE: u32 = 2;

    /// An RGBA image as an icon (the tray's).
    pub fn icon(width: u32, height: u32, rgba: &[u8]) -> Handle {
        let bgra: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let mask = vec![0u8; (width.div_ceil(16) * 2 * height) as usize];
        unsafe {
            let color = CreateBitmap(width as i32, height as i32, 1, 32, bgra.as_ptr() as *const c_void);
            let mask = CreateBitmap(width as i32, height as i32, 1, 1, mask.as_ptr() as *const c_void);
            let info = IconInfo { icon: 1, x_hotspot: 0, y_hotspot: 0, mask, color };
            let icon = CreateIconIndirect(&info);
            DeleteObject(color);
            DeleteObject(mask);
            icon
        }
    }
}

#[cfg(desk_unix)]
pub mod x11 {
    use std::ffi::{CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};

    pub type Display = c_void;
    pub type Window = c_ulong;

    unsafe extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    macro_rules! xlib {
        ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
            pub struct Xlib { $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }
            impl Xlib {
                pub fn load() -> Result<Xlib, String> {
                    let library = ["libX11.so.6", "libX11.so", "/usr/X11R7/lib/libX11.so"].iter().map(|n| { let n = CString::new(*n).expect("no nul"); unsafe { dlopen(n.as_ptr(), 2) } }).find(|h| !h.is_null()).ok_or("libX11 is not installed")?;
                    Ok(Xlib { $($name: unsafe {
                        let symbol = dlsym(library, concat!(stringify!($name), "\0").as_ptr() as *const c_char);
                        if symbol.is_null() { return Err(format!("libX11 has no {}", stringify!($name))); }
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(symbol)
                    },)* })
                }
            }
        };
    }

    xlib! {
        XOpenDisplay: fn(*const c_char) -> *mut Display;
        XDefaultRootWindow: fn(*mut Display) -> Window;
        XQueryTree: fn(*mut Display, Window, *mut Window, *mut Window, *mut *mut Window, *mut c_uint) -> c_int;
        XFetchName: fn(*mut Display, Window, *mut *mut c_char) -> c_int;
        XFree: fn(*mut c_void) -> c_int;
        XFlush: fn(*mut Display) -> c_int;
        XMoveWindow: fn(*mut Display, Window, c_int, c_int) -> c_int;
        XResizeWindow: fn(*mut Display, Window, c_uint, c_uint) -> c_int;
        XRaiseWindow: fn(*mut Display, Window) -> c_int;
        XSetInputFocus: fn(*mut Display, Window, c_int, c_ulong) -> c_int;
        XIconifyWindow: fn(*mut Display, Window, c_int) -> c_int;
        XMapWindow: fn(*mut Display, Window) -> c_int;
        XUnmapWindow: fn(*mut Display, Window) -> c_int;
        XGetGeometry: fn(*mut Display, Window, *mut Window, *mut c_int, *mut c_int, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int;
        XTranslateCoordinates: fn(*mut Display, Window, Window, c_int, c_int, *mut c_int, *mut c_int, *mut Window) -> c_int;
        XInternAtom: fn(*mut Display, *const c_char, c_int) -> c_ulong;
        XSendEvent: fn(*mut Display, Window, c_int, c_long, *mut [c_long; 24]) -> c_int;
        XGrabKey: fn(*mut Display, c_int, c_uint, Window, c_int, c_int, c_int) -> c_int;
        XUngrabKey: fn(*mut Display, c_int, c_uint, Window) -> c_int;
        XKeysymToKeycode: fn(*mut Display, c_ulong) -> u8;
        XStringToKeysym: fn(*const c_char) -> c_ulong;
        XPending: fn(*mut Display) -> c_int;
        XNextEvent: fn(*mut Display, *mut [c_long; 24]) -> c_int;
        XSelectInput: fn(*mut Display, Window, c_long) -> c_int;
        XDefaultScreen: fn(*mut Display) -> c_int;
    }

    /// One connection of this process's own, beside Nrl's: X window ids are the server's, so this one can move
    /// and raise Nrl's windows.
    pub struct Connection {
        pub x: Xlib,
        pub display: *mut Display,
    }

    /// The connection is only used behind a mutex.
    unsafe impl Send for Connection {}

    impl Connection {
        pub fn open() -> Result<Connection, String> {
            let x = Xlib::load()?;
            let display = unsafe { (x.XOpenDisplay)(std::ptr::null()) };
            if display.is_null() {
                return Err("cannot reach the X server (is DISPLAY set?)".into());
            }
            Ok(Connection { x, display })
        }

        /// The top-level window titled `title`, searched through the whole tree.
        pub fn find(&self, title: &str) -> Option<Window> {
            let root = unsafe { (self.x.XDefaultRootWindow)(self.display) };
            self.search(root, title, 0)
        }

        fn search(&self, window: Window, title: &str, depth: u32) -> Option<Window> {
            let mut name: *mut c_char = std::ptr::null_mut();
            unsafe {
                if (self.x.XFetchName)(self.display, window, &mut name) != 0 && !name.is_null() {
                    let found = std::ffi::CStr::from_ptr(name).to_string_lossy() == title;
                    (self.x.XFree)(name as *mut c_void);
                    if found {
                        return Some(window);
                    }
                }
            }
            if depth > 3 {
                return None;
            }
            let (mut root, mut parent, mut children, mut count) = (0, 0, std::ptr::null_mut(), 0);
            unsafe {
                if (self.x.XQueryTree)(self.display, window, &mut root, &mut parent, &mut children, &mut count) == 0
                    || children.is_null()
                {
                    return None;
                }
                let list = std::slice::from_raw_parts(children, count as usize).to_vec();
                (self.x.XFree)(children as *mut c_void);
                list.into_iter().find_map(|child| self.search(child, title, depth + 1))
            }
        }

        /// Sends a `_NET_WM_STATE` change (1 add, 0 remove) to the window manager.
        pub fn wm_state(&self, window: Window, add: bool, property: &str) {
            let atom = |name: &str| {
                let name = CString::new(name).expect("no nul");
                unsafe { (self.x.XInternAtom)(self.display, name.as_ptr(), 0) }
            };
            let mut event = [0 as c_long; 24];
            // XClientMessageEvent: type, serial, send_event, display, window, message_type, format, data.
            event[0] = 33;
            event[3] = self.display as c_long;
            event[4] = window as c_long;
            event[5] = atom("_NET_WM_STATE") as c_long;
            event[6] = 32;
            event[7] = add as c_long;
            event[8] = atom(property) as c_long;
            if property == "_NET_WM_STATE_MAXIMIZED_VERT" {
                event[9] = atom("_NET_WM_STATE_MAXIMIZED_HORZ") as c_long;
            }
            unsafe {
                let root = (self.x.XDefaultRootWindow)(self.display);
                (self.x.XSendEvent)(self.display, root, 0, (1 << 19) | (1 << 20), &mut event);
                (self.x.XFlush)(self.display);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(clippy::macro_metavars_in_unsafe)]
pub mod objc {
    use std::ffi::{CString, c_char, c_void};

    pub type Id = *mut c_void;
    pub type Sel = *mut c_void;

    #[link(name = "objc")]
    unsafe extern "C" {
        pub fn objc_getClass(name: *const c_char) -> Id;
        pub fn sel_registerName(name: *const c_char) -> Sel;
        pub fn objc_msgSend();
        pub fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
        pub fn objc_registerClassPair(class: Id);
        pub fn class_addMethod(class: Id, sel: Sel, imp: *const c_void, types: *const c_char) -> bool;
    }

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {}

    pub fn class(name: &str) -> Id {
        let name = CString::new(name).expect("no nul");
        unsafe { objc_getClass(name.as_ptr()) }
    }

    pub fn sel(name: &str) -> Sel {
        let name = CString::new(name).expect("no nul");
        unsafe { sel_registerName(name.as_ptr()) }
    }

    // `objc_msgSend` cast to the signature at hand; `send!(obj, "sel:", arg)`.
    #[macro_export]
    macro_rules! send {
        (@ty $arg:expr) => { _ };
        (@ret $ret:ty; $obj:expr, $sel:expr $(, $arg:expr)*) => {{
            #[allow(unused_unsafe, clippy::macro_metavars_in_unsafe)]
            unsafe {
                let f: unsafe extern "C" fn($crate::ffi::objc::Id, $crate::ffi::objc::Sel $(, $crate::send!(@ty $arg))*) -> $ret = std::mem::transmute($crate::ffi::objc::objc_msgSend as unsafe extern "C" fn());
                f($obj as $crate::ffi::objc::Id, $crate::ffi::objc::sel($sel) $(, $arg)*)
            }
        }};
        ($obj:expr, $sel:expr $(, $arg:expr)*) => {
            $crate::send!(@ret $crate::ffi::objc::Id; $obj, $sel $(, $arg)*)
        };
    }

    /// NSPoint and NSSize.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Point {
        pub x: f64,
        pub y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Rect {
        pub x: f64,
        pub y: f64,
        pub w: f64,
        pub h: f64,
    }

    #[cfg(target_arch = "x86_64")]
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_msgSend_stret();
    }

    /// `[obj frame]`: an NSRect comes back through `objc_msgSend_stret` on Intel.
    pub fn frame(obj: Id) -> Rect {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            let mut out = Rect::default();
            let f: unsafe extern "C" fn(*mut Rect, Id, Sel) =
                std::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn());
            f(&mut out, obj, sel("frame"));
            out
        }
        #[cfg(not(target_arch = "x86_64"))]
        crate::send!(@ret Rect; obj, "frame")
    }

    pub fn nsstring(text: &str) -> Id {
        let text = CString::new(text.replace('\0', "")).expect("no nul");
        crate::send!(class("NSString"), "stringWithUTF8String:", text.as_ptr())
    }

    pub fn string(ns: Id) -> String {
        if ns.is_null() {
            return String::new();
        }
        let bytes: *const c_char = crate::send!(@ret *const c_char; ns, "UTF8String");
        if bytes.is_null() {
            String::new()
        } else {
            unsafe { std::ffi::CStr::from_ptr(bytes) }.to_string_lossy().into_owned()
        }
    }
}
