//! Menus: the app menu (a window's menu bar on Windows, the menu bar of the screen on macOS) and context menus
//! that pop up at the pointer. A click reaches the app as the `lwlaf://menu` event with `{id, window}`.
//!
//! Linux has no menu bar of the system's own for X11 windows, so there the page draws it (the bridge listens to
//! `lwlaf://menu-bar` and `lwlaf://menu-popup`) and clicks come back the same way.

use crate::App;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg_attr(any(no_desk, phone), allow(unused_imports))]
use serde_json::json;

/// One entry of a menu: a command, a submenu (`items`), or a separator.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MenuItem {
    pub id: String,
    #[serde(alias = "label")]
    pub text: String,
    pub enabled: Option<bool>,
    pub checked: Option<bool>,
    /// Shown beside the text, such as `CmdOrCtrl+S`; on macOS it also works as the key.
    pub accelerator: String,
    pub items: Vec<MenuItem>,
    pub separator: bool,
    /// `quit` ends the app.
    pub role: String,
}

impl MenuItem {
    pub fn new(id: &str, text: &str) -> MenuItem {
        MenuItem { id: id.into(), text: text.into(), ..Default::default() }
    }

    pub fn submenu(text: &str, items: Vec<MenuItem>) -> MenuItem {
        MenuItem { text: text.into(), items, ..Default::default() }
    }

    pub fn separator() -> MenuItem {
        MenuItem { separator: true, ..Default::default() }
    }
}

pub fn items(value: &Value) -> Result<Vec<MenuItem>, String> {
    let list = value.get("items").unwrap_or(value);
    serde_json::from_value(list.clone()).map_err(|e| format!("the menu does not fit: {e}"))
}

/// Puts `items` up as the app menu of window `label`.
pub fn set(app: &App, label: &str, items: Vec<MenuItem>) -> Result<(), String> {
    #[cfg(windows)]
    {
        let handle = app.window_handle(label)?;
        win::set_bar(handle, label, &items)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (app, label);
        let name = app.manifest().name.clone();
        crate::native::on_main(move || mac::set_bar(&name, &items))?
    }
    #[cfg(desk_unix)]
    {
        app.emit_to(label, "lwlaf://menu-bar", &items);
        Ok(())
    }
    #[cfg(any(no_desk, phone))]
    {
        let _ = (app, label, items);
        Err("menus are not written for this platform".into())
    }
}

/// Shows `items` at the pointer and returns the id picked, if any. On Linux the page draws the menu and the pick
/// arrives later as `lwlaf://menu`, so this returns `None` there.
pub fn popup(app: &App, label: &str, items: Vec<MenuItem>) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let picked = {
        let _ = app;
        crate::native::desk::run(move |hwnd| win::popup(hwnd, &items))?
    };
    #[cfg(target_os = "macos")]
    let picked = {
        let _ = app;
        crate::native::on_main(move || mac::popup(&items))?
    };
    #[cfg(desk_unix)]
    let picked = {
        app.emit_to(label, "lwlaf://menu-popup", &items);
        None
    };
    #[cfg(any(no_desk, phone))]
    {
        let _ = (app, label, items);
        Err("menus are not written for this platform".into())
    }
    #[cfg(not(any(no_desk, phone)))]
    {
        if let Some(id) = &picked {
            crate::native::emit("lwlaf://menu", json!({ "id": id, "window": label }));
        }
        Ok(picked)
    }
}

/// `lwlaf:menu.*`: set {items}, popup {items}.
pub fn call(app: &App, label: &str, cmd: &str, args: &Value) -> Result<Value, String> {
    let label = args.get("window").and_then(Value::as_str).unwrap_or(label);
    match cmd {
        "set" => set(app, label, items(args)?).map(|_| Value::Null),
        "popup" => popup(app, label, items(args)?).map(|id| id.map(Value::from).unwrap_or(Value::Null)),
        _ => Err(format!("there is no command `lwlaf:menu.{cmd}`")),
    }
}

#[cfg(windows)]
pub(crate) mod win {
    use super::MenuItem;
    use crate::ffi::win::*;
    use crate::native::Handle;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Appends `items` to a new menu; command ids are `base + 1 + index into ids`.
    pub fn build(items: &[MenuItem], popup: bool, ids: &mut Vec<String>, base: usize) -> crate::ffi::win::Handle {
        let menu = unsafe { if popup { CreatePopupMenu() } else { CreateMenu() } };
        for item in items {
            if item.separator {
                unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
                continue;
            }
            let text = if item.accelerator.is_empty() {
                item.text.clone()
            } else {
                format!("{}\t{}", item.text, item.accelerator.replace("CmdOrCtrl", "Ctrl"))
            };
            let text = wide(&text);
            let mut flags = MF_STRING;
            if item.enabled == Some(false) {
                flags |= MF_GRAYED;
            }
            if item.checked == Some(true) {
                flags |= MF_CHECKED;
            }
            if item.items.is_empty() {
                ids.push(if item.role == "quit" { "\u{0}quit".into() } else { item.id.clone() });
                unsafe { AppendMenuW(menu, flags, base + ids.len(), text.as_ptr()) };
            } else {
                let sub = build(&item.items, true, ids, base);
                unsafe { AppendMenuW(menu, flags | MF_POPUP, sub as usize, text.as_ptr()) };
            }
        }
        menu
    }

    /// Runs on the desk thread, which owns `hwnd`.
    pub fn popup(hwnd: Hwnd, items: &[MenuItem]) -> Option<String> {
        let mut ids = Vec::new();
        let menu = build(items, true, &mut ids, 0);
        let mut point = [0i32; 2];
        let picked = unsafe {
            GetCursorPos(&mut point);
            SetForegroundWindow(hwnd);
            // TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON
            let id = TrackPopupMenu(menu, 0x100 | 0x80 | 0x2, point[0], point[1], 0, hwnd, std::ptr::null());
            PostMessageW(hwnd, 0, 0, 0);
            DestroyMenu(menu);
            id
        };
        let id = ids.get((picked as usize).checked_sub(1)?)?.clone();
        if id == "\u{0}quit" {
            crate::native::emit("lwlaf://quit", serde_json::Value::Null);
            return None;
        }
        Some(id)
    }

    struct Bar {
        old: isize,
        menu: usize,
        label: String,
        ids: Vec<String>,
    }

    static BARS: Mutex<Option<HashMap<usize, Bar>>> = Mutex::new(None);
    const BASE: usize = 1000;

    unsafe extern "system" fn subclass(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
        let (old, hit) = {
            let bars = BARS.lock().unwrap_or_else(|e| e.into_inner());
            let Some(bar) = bars.as_ref().and_then(|b| b.get(&(hwnd as usize))) else {
                return unsafe { DefWindowProcW(hwnd, msg, w, l) };
            };
            let hit = (msg == WM_COMMAND && (w >> 16) & 0xFFFF == 0)
                .then(|| {
                    (w & 0xFFFF)
                        .checked_sub(BASE + 1)
                        .and_then(|i| bar.ids.get(i))
                        .map(|id| (bar.label.clone(), id.clone()))
                })
                .flatten();
            (bar.old, hit)
        };
        if let Some((label, id)) = hit {
            if id == "\u{0}quit" {
                crate::native::emit("lwlaf://quit", serde_json::Value::Null);
            } else {
                crate::native::emit("lwlaf://menu", json!({ "id": id, "window": label }));
            }
            return 0;
        }
        unsafe { CallWindowProcW(old, hwnd, msg, w, l) }
    }

    pub fn set_bar(handle: Handle, label: &str, items: &[MenuItem]) -> Result<(), String> {
        let hwnd = handle.0 as Hwnd;
        let mut ids = Vec::new();
        let menu = build(items, false, &mut ids, BASE);
        let mut bars = BARS.lock().unwrap_or_else(|e| e.into_inner());
        let bars = bars.get_or_insert_with(HashMap::new);
        let previous = bars.remove(&handle.0);
        let old = match &previous {
            Some(bar) => bar.old,
            // The window belongs to Nrl's thread; its procedure is wrapped so WM_COMMAND reaches LwLaF.
            None => unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, subclass as *const () as isize) },
        };
        bars.insert(handle.0, Bar { old, menu: menu as usize, label: label.to_string(), ids });
        unsafe {
            SetMenu(hwnd, menu);
            DrawMenuBar(hwnd);
            if let Some(bar) = previous {
                DestroyMenu(bar.menu as crate::ffi::win::Handle);
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use super::MenuItem;
    use crate::ffi::objc::*;
    use crate::send;
    use serde_json::json;
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    /// What each menu item's tag stands for: (source, id). Sources: `menu`, `popup`, `tray`.
    /// Current limit: tags are never reused, so rebuilding menus thousands of times grows this list; recycle per source if an app does that.
    static TAGS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    static PICKED: Mutex<Option<String>> = Mutex::new(None);
    static TARGET: OnceLock<usize> = OnceLock::new();

    extern "C" fn action(_this: Id, _cmd: Sel, sender: Id) {
        let tag = send!(@ret isize; sender, "tag");
        let hit = TAGS.lock().unwrap_or_else(|e| e.into_inner()).get(tag as usize).cloned();
        match hit {
            Some((source, id)) if source == "popup" => *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(id),
            Some((source, id)) if source == "tray" => crate::native::emit(
                "lwlaf://tray",
                json!({ "kind": if id == "\u{0}click" { "click" } else { "menu" }, "id": id }),
            ),
            Some((_, id)) => crate::native::emit("lwlaf://menu", json!({ "id": id, "window": "main" })),
            None => {}
        }
    }

    /// A `myapp://...` link the system opened the app with (the GURL Apple event).
    extern "C" fn url_event(_this: Id, _cmd: Sel, event: Id, _reply: Id) {
        let descriptor = send!(event, "paramDescriptorForKeyword:", u32::from_be_bytes(*b"----"));
        let url = string(send!(descriptor, "stringValue"));
        if !url.is_empty() {
            crate::native::emit("deep-link://new-url", json!([url]));
        }
    }

    /// Hands links the system opens the app with to the app; called once on the main thread.
    pub fn listen_urls() {
        let manager = send!(class("NSAppleEventManager"), "sharedAppleEventManager");
        let gurl = u32::from_be_bytes(*b"GURL");
        send!(@ret (); manager, "setEventHandler:andSelector:forEventClass:andEventID:", target(), sel("lwlafUrl:withReply:"), gurl, gurl);
    }

    /// The object menu items send their action to.
    pub fn target() -> Id {
        *TARGET.get_or_init(|| {
            let name = std::ffi::CString::new("LwLaFTarget").expect("no nul");
            let types = std::ffi::CString::new("v@:@").expect("no nul");
            let url_types = std::ffi::CString::new("v@:@@").expect("no nul");
            unsafe {
                let class = objc_allocateClassPair(class("NSObject"), name.as_ptr(), 0);
                class_addMethod(class, sel("lwlafAction:"), action as *const c_void, types.as_ptr());
                class_addMethod(class, sel("lwlafUrl:withReply:"), url_event as *const c_void, url_types.as_ptr());
                objc_registerClassPair(class);
                send!(send!(class, "alloc"), "init") as usize
            }
        }) as Id
    }

    pub fn tag(source: &str, id: &str) -> isize {
        let mut tags = TAGS.lock().unwrap_or_else(|e| e.into_inner());
        tags.push((source.into(), id.into()));
        tags.len() as isize - 1
    }

    fn key_equivalent(accelerator: &str) -> (String, usize) {
        let Ok(a) = crate::native::Accelerator::parse(accelerator) else { return (String::new(), 0) };
        let mask =
            (a.shift as usize) << 17 | (a.ctrl as usize) << 18 | (a.alt as usize) << 19 | (a.super_ as usize) << 20;
        (if a.key.chars().count() == 1 { a.key.to_lowercase() } else { String::new() }, mask)
    }

    pub fn build(items: &[MenuItem], source: &str, title: &str) -> Id {
        let menu = send!(send!(class("NSMenu"), "alloc"), "initWithTitle:", nsstring(title));
        send!(@ret (); menu, "setAutoenablesItems:", false);
        for item in items {
            if item.separator {
                send!(@ret (); menu, "addItem:", send!(class("NSMenuItem"), "separatorItem"));
                continue;
            }
            let (key, mask) = key_equivalent(&item.accelerator);
            let action = if !item.items.is_empty() {
                std::ptr::null_mut()
            } else if item.role == "quit" {
                sel("terminate:")
            } else {
                sel("lwlafAction:")
            };
            let ns = send!(
                send!(class("NSMenuItem"), "alloc"),
                "initWithTitle:action:keyEquivalent:",
                nsstring(&item.text),
                action,
                nsstring(&key)
            );
            if mask != 0 {
                send!(@ret (); ns, "setKeyEquivalentModifierMask:", mask);
            }
            if !item.items.is_empty() {
                send!(@ret (); ns, "setSubmenu:", build(&item.items, source, &item.text));
            } else if item.role != "quit" {
                send!(@ret (); ns, "setTarget:", target());
                send!(@ret (); ns, "setTag:", tag(source, &item.id));
            }
            send!(@ret (); ns, "setEnabled:", item.enabled != Some(false));
            send!(@ret (); ns, "setState:", if item.checked == Some(true) { 1isize } else { 0isize });
            send!(@ret (); menu, "addItem:", ns);
        }
        menu
    }

    /// The screen's menu bar: the app menu with Quit first, then `items` as menus.
    pub fn set_bar(name: &str, items: &[MenuItem]) -> Result<(), String> {
        let quit = MenuItem {
            text: format!("Quit {name}"),
            role: "quit".into(),
            accelerator: "Cmd+Q".into(),
            ..Default::default()
        };
        let mut top = vec![MenuItem::submenu(name, vec![quit])];
        top.extend(items.iter().cloned().map(|mut m| {
            if m.items.is_empty() {
                m = MenuItem::submenu(&m.text.clone(), vec![m]);
            }
            m
        }));
        let bar = build(&top, "menu", "");
        let app = send!(class("NSApplication"), "sharedApplication");
        send!(@ret (); app, "setMainMenu:", bar);
        Ok(())
    }

    pub fn popup(items: &[MenuItem]) -> Option<String> {
        *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let menu = build(items, "popup", "");
        let at = send!(@ret Point; class("NSEvent"), "mouseLocation");
        send!(@ret bool; menu, "popUpMenuPositioningItem:atLocation:inView:", std::ptr::null_mut::<c_void>(), at, std::ptr::null_mut::<c_void>());
        PICKED.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}
