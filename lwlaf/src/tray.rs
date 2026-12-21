//! The system tray icon (the menu bar's status item on macOS) with its menu. Clicks reach the app as the
//! `lwlaf://tray` event: `{kind: "click"}` or `{kind: "menu", id}`.

use crate::App;
use crate::menu::MenuItem;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tray {
    /// A PNG among the app's files (16 to 32 pixels square reads best).
    pub icon: String,
    pub tooltip: String,
    /// Text beside the icon (macOS only).
    pub title: String,
    pub menu: Vec<MenuItem>,
    /// The icon as (width, height, RGBA), for a backend that has the pixels; used instead of `icon`.
    #[serde(skip)]
    pub image: Option<(u32, u32, Vec<u8>)>,
}

/// The icon as (width, height, RGBA), read from the app's files.
fn icon(app: &App, tray: &Tray) -> Option<(u32, u32, Vec<u8>)> {
    if tray.image.is_some() {
        return tray.image.clone();
    }
    if tray.icon.is_empty() {
        return None;
    }
    nrl::pixmap::png::decode(&app.asset(&tray.icon)?)
}

pub fn set(app: &App, tray: Tray) -> Result<(), String> {
    let image = icon(app, &tray);
    #[cfg(windows)]
    {
        win::set(tray, image)
    }
    #[cfg(target_os = "macos")]
    {
        crate::native::on_main(move || mac::set(&tray, image))?
    }
    #[cfg(desk_unix)]
    {
        linux::set(&tray, image)
    }
    #[cfg(any(no_desk, phone))]
    {
        let _ = (tray, image);
        Err("the tray is not written for this platform".into())
    }
}

pub fn remove() -> Result<(), String> {
    #[cfg(windows)]
    return win::remove();
    #[cfg(target_os = "macos")]
    return crate::native::on_main(mac::remove);
    #[cfg(desk_unix)]
    return linux::remove();
    #[cfg(any(no_desk, phone))]
    Ok(())
}

/// `lwlaf:tray.*`: set {icon, tooltip, title, menu}, remove.
pub fn call(app: &App, cmd: &str, args: &Value) -> Result<Value, String> {
    match cmd {
        "set" => set(app, serde_json::from_value(args.clone()).map_err(|e| format!("the tray does not fit: {e}"))?)
            .map(|_| Value::Null),
        "remove" => remove().map(|_| Value::Null),
        _ => Err(format!("there is no command `lwlaf:tray.{cmd}`")),
    }
}

#[cfg(windows)]
mod win {
    use super::Tray;
    use crate::ffi::win::*;
    use crate::menu::MenuItem;
    use crate::native::desk;
    use serde_json::json;
    use std::sync::Mutex;

    static MENU: Mutex<Vec<MenuItem>> = Mutex::new(Vec::new());
    static SHOWN: Mutex<bool> = Mutex::new(false);

    fn clicked(hwnd: Hwnd, mouse: u32) {
        match mouse {
            WM_LBUTTONUP => crate::native::emit("lwlaf://tray", json!({ "kind": "click" })),
            WM_LBUTTONDBLCLK => crate::native::emit("lwlaf://tray", json!({ "kind": "doubleClick" })),
            WM_RBUTTONUP => {
                let items = MENU.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if items.is_empty() {
                    crate::native::emit("lwlaf://tray", json!({ "kind": "rightClick" }));
                } else if let Some(id) = crate::menu::win::popup(hwnd, &items) {
                    crate::native::emit("lwlaf://tray", json!({ "kind": "menu", "id": id }));
                }
            }
            _ => {}
        }
    }

    pub fn data(hwnd: Hwnd, id: u32) -> NotifyIconDataW {
        let mut data: NotifyIconDataW = unsafe { std::mem::zeroed() };
        data.size = size_of::<NotifyIconDataW>() as u32;
        data.hwnd = hwnd;
        data.id = id;
        data
    }

    pub fn copy(into: &mut [u16], text: &str) {
        let room = into.len() - 1;
        for (slot, unit) in into.iter_mut().zip(text.encode_utf16().take(room)) {
            *slot = unit;
        }
    }

    pub fn set(tray: Tray, image: Option<(u32, u32, Vec<u8>)>) -> Result<(), String> {
        *MENU.lock().unwrap_or_else(|e| e.into_inner()) = tray.menu.clone();
        *desk::TRAY.lock().unwrap_or_else(|e| e.into_inner()) = Some(clicked);
        desk::run(move |hwnd| {
            let mut data = data(hwnd, 1);
            // NIF_MESSAGE | NIF_ICON | NIF_TIP
            data.flags = 1 | 2 | 4;
            data.callback_message = desk::TRAY_MESSAGE;
            data.icon = match &image {
                Some((w, h, rgba)) => icon(*w, *h, rgba),
                None => unsafe { LoadIconW(std::ptr::null_mut(), 32512 as *const u16) },
            };
            copy(&mut data.tip, &tray.tooltip);
            let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
            let ok = unsafe { Shell_NotifyIconW(if *shown { 1 } else { 0 }, &mut data) } != 0;
            *shown |= ok;
            if ok { Ok(()) } else { Err("Shell_NotifyIconW failed".to_string()) }
        })?
    }

    pub fn shown() -> bool {
        *SHOWN.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn remove() -> Result<(), String> {
        desk::run(|hwnd| {
            let mut data = data(hwnd, 1);
            unsafe { Shell_NotifyIconW(2, &mut data) };
            *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = false;
        })
    }
}

#[cfg(windows)]
pub(crate) use win::{copy as win_copy, data as win_data, shown as win_shown};

#[cfg(target_os = "macos")]
mod mac {
    use super::Tray;
    use crate::ffi::objc::*;
    use crate::send;
    use std::sync::Mutex;

    static ITEM: Mutex<usize> = Mutex::new(0);

    pub fn set(tray: &Tray, image: Option<(u32, u32, Vec<u8>)>) -> Result<(), String> {
        let mut item = ITEM.lock().unwrap_or_else(|e| e.into_inner());
        if *item == 0 {
            let bar = send!(class("NSStatusBar"), "systemStatusBar");
            let created = send!(bar, "statusItemWithLength:", -1.0f64);
            send!(created, "retain");
            *item = created as usize;
        }
        let status = *item as Id;
        let button = send!(status, "button");
        if let Some((w, h, rgba)) = image {
            let png = nrl::pixmap::png::encode(w, h, &rgba);
            let data = send!(class("NSData"), "dataWithBytes:length:", png.as_ptr(), png.len());
            let picture = send!(send!(class("NSImage"), "alloc"), "initWithData:", data);
            send!(@ret (); picture, "setSize:", Point { x: 18.0, y: 18.0 });
            send!(@ret (); button, "setImage:", picture);
        }
        send!(@ret (); button, "setTitle:", nsstring(&tray.title));
        send!(@ret (); button, "setToolTip:", nsstring(&tray.tooltip));
        if tray.menu.is_empty() {
            send!(@ret (); status, "setMenu:", std::ptr::null_mut::<std::ffi::c_void>());
            send!(@ret (); button, "setTarget:", crate::menu::mac::target());
            send!(@ret (); button, "setAction:", sel("lwlafAction:"));
            send!(@ret (); button, "setTag:", crate::menu::mac::tag("tray", "\u{0}click"));
        } else {
            send!(@ret (); status, "setMenu:", crate::menu::mac::build(&tray.menu, "tray", ""));
        }
        Ok(())
    }

    pub fn remove() {
        let mut item = ITEM.lock().unwrap_or_else(|e| e.into_inner());
        if *item != 0 {
            let bar = send!(class("NSStatusBar"), "systemStatusBar");
            send!(@ret (); bar, "removeStatusItem:", *item as Id);
            *item = 0;
        }
    }
}

#[cfg(desk_unix)]
mod linux {
    use super::Tray;
    use ::tray::{Event, Item, MenuItem as Entry, Tray as Plain};
    use serde_json::json;
    use std::sync::Mutex;

    static ITEM: Mutex<Option<Item>> = Mutex::new(None);

    /// The tray as a StatusNotifierItem on the session bus, with the menu nested as given.
    pub fn set(tray: &Tray, image: Option<(u32, u32, Vec<u8>)>) -> Result<(), String> {
        remove()?;
        fn convert(items: &[crate::menu::MenuItem]) -> Vec<Entry> {
            items
                .iter()
                .map(|i| Entry {
                    id: i.id.clone(),
                    text: i.text.clone(),
                    enabled: i.enabled,
                    checked: i.checked,
                    separator: i.separator,
                    items: convert(&i.items),
                })
                .collect()
        }
        let plain = Plain { title: tray.title.clone(), tooltip: tray.tooltip.clone(), menu: convert(&tray.menu) };
        let item = ::tray::start(
            &plain,
            image,
            Box::new(|event| match event {
                Event::Click => crate::native::emit("lwlaf://tray", json!({ "kind": "click" })),
                Event::Menu(id) => crate::native::emit("lwlaf://tray", json!({ "kind": "menu", "id": id })),
            }),
        )?;
        *ITEM.lock().unwrap_or_else(|e| e.into_inner()) = Some(item);
        Ok(())
    }

    pub fn remove() -> Result<(), String> {
        ITEM.lock().unwrap_or_else(|e| e.into_inner()).take();
        Ok(())
    }
}
