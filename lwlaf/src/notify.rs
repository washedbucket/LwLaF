//! Desktop notifications: the tray balloon (a toast on Windows 10 and later), the notification server over
//! `notify-send` or `gdbus` on Linux, and Notification Center through `osascript` on macOS.

use serde_json::Value;

pub fn send(title: &str, body: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use crate::ffi::win::*;
        let (title, body) = (title.to_string(), body.to_string());
        // The tray's own icon carries the balloon when there is one; otherwise a passing icon does.
        let own = !crate::tray::win_shown();
        crate::native::desk::run(move |hwnd| {
            let id = if own { 2 } else { 1 };
            let mut data = crate::tray::win_data(hwnd, id);
            // NIF_INFO (| NIF_ICON)
            data.flags = 0x10 | if own { 2 } else { 0 };
            if own {
                data.icon = unsafe { LoadIconW(std::ptr::null_mut(), 32512 as *const u16) };
            }
            crate::tray::win_copy(&mut data.info_title, &title);
            crate::tray::win_copy(&mut data.info, &body);
            // NIIF_INFO
            data.info_flags = 1;
            let ok = unsafe { Shell_NotifyIconW(if own { 0 } else { 1 }, &mut data) } != 0;
            if !ok && own {
                // An icon left from an earlier notification is still there; reuse it.
                unsafe { Shell_NotifyIconW(1, &mut data) };
            }
        })?;
        if own {
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(10));
                let _ = crate::native::desk::run(|hwnd| {
                    let mut data = crate::tray::win_data(hwnd, 2);
                    unsafe { Shell_NotifyIconW(2, &mut data) };
                });
            });
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification {} with title {}",
            crate::dialog::apple_string(body),
            crate::dialog::apple_string(title)
        );
        crate::native::output("osascript", &["-e", &script], None)
            .map(|_| ())
            .ok_or_else(|| "osascript could not show the notification".into())
    }
    #[cfg(desk_unix)]
    {
        if crate::native::output("notify-send", &["--", title, body], None).is_some() {
            return Ok(());
        }
        let call = [
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.Notify",
        ];
        let (t, b) = (format!("{title:?}"), format!("{body:?}"));
        let args: Vec<&str> = call.iter().copied().chain(["'lwlaf'", "0", "''", &t, &b, "[]", "{}", "5000"]).collect();
        crate::native::output("gdbus", &args, None)
            .map(|_| ())
            .ok_or_else(|| "no notification server answered (install libnotify's notify-send)".into())
    }
    #[cfg(any(no_desk, phone))]
    {
        let _ = (title, body);
        Err("notifications are not written for this platform".into())
    }
}

/// `lwlaf:notification.*`: send {title, body}, isPermissionGranted, requestPermission.
pub fn call(cmd: &str, args: &Value) -> Result<Value, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    match cmd {
        "send" | "notify" => send(&text("title"), &text("body")).map(|_| Value::Null),
        // Desktop systems ask nothing of the app before it notifies.
        "isPermissionGranted" => Ok(Value::from(true)),
        "requestPermission" => Ok(Value::from("granted")),
        _ => Err(format!("there is no command `lwlaf:notification.{cmd}`")),
    }
}
