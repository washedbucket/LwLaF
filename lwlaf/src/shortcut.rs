//! Global shortcuts, heard while the app is in the background: RegisterHotKey on Windows, a key grab on the X
//! root window on Linux, and Carbon's hot keys on macOS. A press reaches the app as the `lwlaf://shortcut` event
//! with `{shortcut, state: "Pressed"}`.

use crate::native::Accelerator;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// Registered shortcuts by their text, with the id the system knows them by.
static REGISTERED: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);

#[allow(dead_code)]
fn pressed(id: usize) {
    let name = REGISTERED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|r| r.iter().find(|(_, v)| **v == id).map(|(k, _)| k.clone()));
    if let Some(shortcut) = name {
        crate::native::emit("lwlaf://shortcut", json!({ "shortcut": shortcut, "state": "Pressed" }));
    }
}

pub fn is_registered(shortcut: &str) -> bool {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|r| r.contains_key(shortcut))
}

pub fn register(shortcut: &str) -> Result<(), String> {
    if is_registered(shortcut) {
        return Ok(());
    }
    let accelerator = Accelerator::parse(shortcut)?;
    let id = {
        let mut guard = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
        let registered = guard.get_or_insert_with(HashMap::new);
        (1..).find(|n| !registered.values().any(|v| v == n)).expect("free id")
    };
    imp::register(id, &accelerator)?;
    REGISTERED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(shortcut.to_string(), id);
    Ok(())
}

pub fn unregister(shortcut: &str) -> Result<(), String> {
    let id = REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|r| r.remove(shortcut));
    match id {
        Some(id) => imp::unregister(id, &Accelerator::parse(shortcut)?),
        None => Ok(()),
    }
}

pub fn unregister_all() -> Result<(), String> {
    let all: Vec<String> = REGISTERED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|r| r.keys().cloned().collect())
        .unwrap_or_default();
    all.iter().try_for_each(|s| unregister(s))
}

/// `lwlaf:shortcut.*`: register {shortcut or shortcuts}, unregister, unregisterAll, isRegistered.
pub fn call(cmd: &str, args: &Value) -> Result<Value, String> {
    let list: Vec<String> = match args.get("shortcuts").or(args.get("shortcut")) {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    match cmd {
        "register" => list.iter().try_for_each(|s| register(s)).map(|_| Value::Null),
        "unregister" => list.iter().try_for_each(|s| unregister(s)).map(|_| Value::Null),
        "unregisterAll" => unregister_all().map(|_| Value::Null),
        "isRegistered" => Ok(Value::from(list.first().is_some_and(|s| is_registered(s)))),
        _ => Err(format!("there is no command `lwlaf:shortcut.{cmd}`")),
    }
}

#[cfg(windows)]
mod imp {
    use super::Accelerator;
    use crate::ffi::win::*;
    use crate::native::desk;

    pub fn register(id: usize, a: &Accelerator) -> Result<(), String> {
        let key = a.virtual_key().ok_or_else(|| format!("the key `{}` cannot be a global shortcut", a.key))?;
        // MOD_ALT 1, MOD_CONTROL 2, MOD_SHIFT 4, MOD_WIN 8, MOD_NOREPEAT 0x4000
        let mods = a.alt as u32 | (a.ctrl as u32) << 1 | (a.shift as u32) << 2 | (a.super_ as u32) << 3 | 0x4000;
        *desk::HOTKEY.lock().unwrap_or_else(|e| e.into_inner()) = Some(|id| super::pressed(id as usize));
        let ok = desk::run(move |hwnd| unsafe { RegisterHotKey(hwnd, id as i32, mods, key) } != 0)?;
        if ok { Ok(()) } else { Err("the shortcut is taken by another program".into()) }
    }

    pub fn unregister(id: usize, _: &Accelerator) -> Result<(), String> {
        desk::run(move |hwnd| unsafe { UnregisterHotKey(hwnd, id as i32) }).map(|_| ())
    }
}

#[cfg(desk_unix)]
mod imp {
    use super::Accelerator;
    use crate::native::x11::with;
    use std::collections::HashMap;
    use std::ffi::{CString, c_long, c_uint};
    use std::sync::{Mutex, Once};

    /// (keycode, modifiers) -> id.
    static GRABS: Mutex<Option<HashMap<(u8, c_uint), usize>>> = Mutex::new(None);
    static LISTEN: Once = Once::new();
    /// Lock (Caps) and Mod2 (Num Lock) change nothing about which shortcut was meant.
    const IGNORED: [c_uint; 4] = [0, 2, 16, 18];

    fn code(a: &Accelerator) -> Result<(u8, c_uint), String> {
        let name = CString::new(a.keysym()).map_err(|e| e.to_string())?;
        let code = with(|c| unsafe { (c.x.XKeysymToKeycode)(c.display, (c.x.XStringToKeysym)(name.as_ptr())) })
            .ok_or("cannot reach the X server")?;
        if code == 0 {
            return Err(format!("the key `{}` is not on this keyboard", a.key));
        }
        // ShiftMask 1, ControlMask 4, Mod1Mask (Alt) 8, Mod4Mask (Super) 64
        Ok((code, a.shift as c_uint | (a.ctrl as c_uint) << 2 | (a.alt as c_uint) << 3 | (a.super_ as c_uint) << 6))
    }

    pub fn register(id: usize, a: &Accelerator) -> Result<(), String> {
        let (code, mods) = code(a)?;
        with(|c| unsafe {
            let root = (c.x.XDefaultRootWindow)(c.display);
            for extra in IGNORED {
                (c.x.XGrabKey)(c.display, code as i32, mods | extra, root, 0, 1, 1);
            }
            (c.x.XFlush)(c.display);
        });
        GRABS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert((code, mods), id);
        LISTEN.call_once(|| {
            std::thread::spawn(|| {
                loop {
                    let presses = with(|c| {
                        let mut out = Vec::new();
                        while unsafe { (c.x.XPending)(c.display) } > 0 {
                            let mut event = [0 as c_long; 24];
                            unsafe { (c.x.XNextEvent)(c.display, &mut event) };
                            // XKeyEvent: state and keycode are the two ints at byte 80.
                            if event[0] as i32 == 2 {
                                let word = event[10] as u64;
                                let (state, keycode) = ((word & 0xFFFF_FFFF) as c_uint, (word >> 32) as u8);
                                out.push((keycode, state & 0x4D));
                            }
                        }
                        out
                    })
                    .unwrap_or_default();
                    for key in presses {
                        let id =
                            GRABS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|g| g.get(&key).copied());
                        if let Some(id) = id {
                            super::pressed(id);
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
            });
        });
        Ok(())
    }

    pub fn unregister(_: usize, a: &Accelerator) -> Result<(), String> {
        let (code, mods) = code(a)?;
        GRABS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).remove(&(code, mods));
        with(|c| unsafe {
            let root = (c.x.XDefaultRootWindow)(c.display);
            for extra in IGNORED {
                (c.x.XUngrabKey)(c.display, code as i32, mods | extra, root);
            }
            (c.x.XFlush)(c.display);
        });
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Accelerator;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, Once};

    #[repr(C)]
    struct HotKeyId {
        signature: u32,
        id: u32,
    }

    #[repr(C)]
    struct EventTypeSpec {
        class: u32,
        kind: u32,
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn RegisterEventHotKey(
            code: u32,
            modifiers: u32,
            id: HotKeyId,
            target: *mut c_void,
            options: u32,
            out: *mut *mut c_void,
        ) -> i32;
        fn UnregisterEventHotKey(hotkey: *mut c_void) -> i32;
        fn InstallEventHandler(
            target: *mut c_void,
            handler: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
            count: u32,
            types: *const EventTypeSpec,
            data: *mut c_void,
            out: *mut *mut c_void,
        ) -> i32;
        fn GetEventParameter(
            event: *mut c_void,
            name: u32,
            kind: u32,
            actual: *mut u32,
            size: usize,
            actual_size: *mut usize,
            data: *mut c_void,
        ) -> i32;
    }

    const SIGNATURE: u32 = u32::from_be_bytes(*b"lwlf");
    static REFS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
    static HANDLER: Once = Once::new();

    extern "C" fn handler(_: *mut c_void, event: *mut c_void, _: *mut c_void) -> i32 {
        let mut id = HotKeyId { signature: 0, id: 0 };
        let hkid = u32::from_be_bytes(*b"hkid");
        let got = unsafe {
            GetEventParameter(
                event,
                hkid,
                hkid,
                std::ptr::null_mut(),
                size_of::<HotKeyId>(),
                std::ptr::null_mut(),
                &mut id as *mut HotKeyId as *mut c_void,
            )
        };
        if got == 0 && id.signature == SIGNATURE {
            super::pressed(id.id as usize);
        }
        0
    }

    pub fn register(id: usize, a: &Accelerator) -> Result<(), String> {
        let code = a.mac_key().ok_or_else(|| format!("the key `{}` cannot be a global shortcut", a.key))?;
        // cmdKey 0x100, shiftKey 0x200, optionKey 0x800, controlKey 0x1000
        let mods = (a.super_ as u32) << 8 | (a.shift as u32) << 9 | (a.alt as u32) << 11 | (a.ctrl as u32) << 12;
        let reference = crate::native::on_main(move || unsafe {
            HANDLER.call_once(|| {
                let spec = EventTypeSpec { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
                InstallEventHandler(
                    GetApplicationEventTarget(),
                    handler,
                    1,
                    &spec,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
            });
            let mut out = std::ptr::null_mut();
            let status = RegisterEventHotKey(
                code,
                mods,
                HotKeyId { signature: SIGNATURE, id: id as u32 },
                GetApplicationEventTarget(),
                0,
                &mut out,
            );
            (status == 0).then_some(out as usize)
        })?
        .ok_or("the shortcut is taken")?;
        REFS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, reference);
        Ok(())
    }

    pub fn unregister(id: usize, _: &Accelerator) -> Result<(), String> {
        if let Some(reference) = REFS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|r| r.remove(&id)) {
            crate::native::on_main(move || unsafe { UnregisterEventHotKey(reference as *mut c_void) })?;
        }
        Ok(())
    }
}

#[cfg(any(no_desk, phone))]
mod imp {
    use super::Accelerator;
    pub fn register(_: usize, _: &Accelerator) -> Result<(), String> {
        Err("global shortcuts are not written for this platform".into())
    }
    pub fn unregister(_: usize, _: &Accelerator) -> Result<(), String> {
        Ok(())
    }
}
