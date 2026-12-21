//! Open, save and folder dialogs and message boxes: the common dialogs on Windows, zenity or kdialog on Linux,
//! and AppKit's own through `osascript` on macOS. A path the user picks is added to the app's file scope, as in
//! Tauri, so `lwlaf:fs.*` may then read or write it.

use crate::App;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileDialog {
    pub title: String,
    pub default_path: String,
    pub filters: Vec<Filter>,
    pub multiple: bool,
    pub directory: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MessageDialog {
    pub title: String,
    pub message: String,
    /// info, warning or error.
    pub kind: String,
    /// ok, okCancel or yesNo.
    pub buttons: String,
}

/// An AppleScript string literal.
pub fn apple_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Paths the user picked, or `None` when the dialog was cancelled.
pub fn open(options: &FileDialog) -> Result<Option<Vec<PathBuf>>, String> {
    #[cfg(windows)]
    return win::open(options);
    #[cfg(target_os = "macos")]
    {
        let prompt = format!(" with prompt {}", apple_string(&options.title));
        let place = if options.default_path.is_empty() {
            String::new()
        } else {
            format!(" default location (POSIX file {})", apple_string(&options.default_path))
        };
        let script = if options.directory {
            format!("POSIX path of (choose folder{prompt}{place})")
        } else {
            let types: Vec<String> = options
                .filters
                .iter()
                .flat_map(|f| f.extensions.iter())
                .filter(|e| *e != "*")
                .map(|e| apple_string(e))
                .collect();
            let kinds = if types.is_empty() { String::new() } else { format!(" of type {{{}}}", types.join(",")) };
            if options.multiple {
                format!(
                    "set picked to choose file{prompt}{kinds}{place} with multiple selections allowed\nset out to \"\"\nrepeat with f in picked\nset out to out & POSIX path of f & linefeed\nend repeat\nout"
                )
            } else {
                format!("POSIX path of (choose file{prompt}{kinds}{place})")
            }
        };
        return Ok(crate::native::output("osascript", &["-e", &script], None).map(lines));
    }
    #[cfg(desk_unix)]
    return Ok(linux::open(options));
    #[cfg(any(no_desk, phone))]
    {
        let _ = options;
        Err("dialogs are not written for this platform".into())
    }
}

pub fn save(options: &FileDialog) -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    return win::save(options);
    #[cfg(target_os = "macos")]
    {
        let path = std::path::Path::new(&options.default_path);
        let mut script = format!("POSIX path of (choose file name with prompt {}", apple_string(&options.title));
        if let Some(name) = path.file_name() {
            script += &format!(" default name {}", apple_string(&name.to_string_lossy()));
        }
        if let Some(dir) = path.parent().filter(|d| d.is_dir()) {
            script += &format!(" default location (POSIX file {})", apple_string(&dir.to_string_lossy()));
        }
        script += ")";
        return Ok(crate::native::output("osascript", &["-e", &script], None)
            .map(lines)
            .and_then(|p| p.into_iter().next()));
    }
    #[cfg(desk_unix)]
    return Ok(linux::save(options));
    #[cfg(any(no_desk, phone))]
    {
        let _ = options;
        Err("dialogs are not written for this platform".into())
    }
}

/// True for OK or Yes.
pub fn message(options: &MessageDialog) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use crate::ffi::win::*;
        let buttons = match options.buttons.as_str() {
            "okCancel" => 1,
            "yesNo" => 4,
            _ => 0,
        };
        let icon = match options.kind.as_str() {
            "error" => 0x10,
            "warning" => 0x30,
            _ => 0x40,
        };
        let (text, title) = (wide(&options.message), wide(&options.title));
        // MB_SETFOREGROUND | MB_TASKMODAL
        let answer = unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), buttons | icon | 0x10000 | 0x2000)
        };
        Ok(answer == 1 || answer == 6)
    }
    #[cfg(target_os = "macos")]
    {
        let buttons = match options.buttons.as_str() {
            "okCancel" => "{\"Cancel\", \"OK\"} default button \"OK\"",
            "yesNo" => "{\"No\", \"Yes\"} default button \"Yes\"",
            _ => "{\"OK\"} default button \"OK\"",
        };
        let icon = match options.kind.as_str() {
            "error" => "stop",
            "warning" => "caution",
            _ => "note",
        };
        let script = format!(
            "display dialog {} with title {} buttons {buttons} with icon {icon}",
            apple_string(&options.message),
            apple_string(&options.title)
        );
        let out = crate::native::output("osascript", &["-e", &script], None);
        Ok(out.is_some_and(|o| {
            let o = String::from_utf8_lossy(&o);
            o.contains(":OK") || o.contains(":Yes")
        }))
    }
    #[cfg(desk_unix)]
    return linux::message(options);
    #[cfg(any(no_desk, phone))]
    {
        let _ = options;
        Err("dialogs are not written for this platform".into())
    }
}

#[cfg(any(desk_unix, target_os = "macos"))]
fn lines(out: Vec<u8>) -> Vec<PathBuf> {
    String::from_utf8_lossy(&out).lines().map(str::trim_end).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

/// Tauri passes the options inside `options`; LwLaF takes them either way.
fn options<T: serde::de::DeserializeOwned + Default>(args: &Value) -> Result<T, String> {
    let value = args.get("options").unwrap_or(args);
    if value.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(value.clone()).map_err(|e| format!("the dialog options do not fit: {e}"))
}

/// `lwlaf:dialog.*`: open, save, message, ask, confirm.
pub fn call(app: &App, cmd: &str, args: &Value) -> Result<Value, String> {
    let path_value = |p: &PathBuf| Value::from(p.to_string_lossy().into_owned());
    match cmd {
        "open" => {
            let options: FileDialog = options(args)?;
            let Some(paths) = open(&options)? else { return Ok(Value::Null) };
            for path in &paths {
                app.grant_path(path, options.directory);
            }
            Ok(if options.multiple {
                Value::from(paths.iter().map(path_value).collect::<Vec<_>>())
            } else {
                paths.first().map(path_value).unwrap_or(Value::Null)
            })
        }
        "save" => {
            let options: FileDialog = options(args)?;
            let Some(path) = save(&options)? else { return Ok(Value::Null) };
            app.grant_path(&path, false);
            Ok(path_value(&path))
        }
        "message" | "ask" | "confirm" => {
            let mut options: MessageDialog = options(args)?;
            if let Some(text) = args.get("message").and_then(Value::as_str) {
                options.message = text.to_string();
            }
            if options.buttons.is_empty() {
                options.buttons = match cmd {
                    "ask" => "yesNo",
                    "confirm" => "okCancel",
                    _ => "ok",
                }
                .into();
            }
            message(&options).map(Value::from)
        }
        _ => Err(format!("there is no command `lwlaf:dialog.{cmd}`")),
    }
}

#[cfg(windows)]
mod win {
    use super::FileDialog;
    use crate::ffi::win::*;
    use std::path::PathBuf;

    fn filter(options: &FileDialog) -> Option<Vec<u16>> {
        if options.filters.is_empty() {
            return None;
        }
        let mut out = String::new();
        for f in &options.filters {
            let patterns: Vec<String> =
                f.extensions.iter().map(|e| format!("*.{}", e.trim_start_matches('.'))).collect();
            out += &format!("{}\0{}\0", f.name, patterns.join(";"));
        }
        Some(out.encode_utf16().chain([0, 0]).collect())
    }

    fn run(options: &FileDialog, save: bool) -> Option<Vec<PathBuf>> {
        unsafe { CoInitializeEx(std::ptr::null_mut(), 2) };
        let mut buffer = vec![0u16; 32768];
        let path = std::path::Path::new(&options.default_path);
        let initial = if path.is_dir() {
            Some(wide(&options.default_path))
        } else {
            path.parent().filter(|p| p.is_dir()).map(|p| wide(&p.to_string_lossy()))
        };
        if !path.is_dir()
            && let Some(name) = path.file_name()
        {
            for (slot, unit) in buffer.iter_mut().zip(name.to_string_lossy().encode_utf16().take(1024)) {
                *slot = unit;
            }
        }
        let (filter, title) = (filter(options), wide(&options.title));
        let mut ofn: OpenFileNameW = unsafe { std::mem::zeroed() };
        ofn.size = size_of::<OpenFileNameW>() as u32;
        ofn.filter = filter.as_ref().map_or(std::ptr::null(), |f| f.as_ptr());
        ofn.filter_index = 1;
        ofn.file = buffer.as_mut_ptr();
        ofn.max_file = buffer.len() as u32;
        ofn.initial_dir = initial.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
        ofn.title = if options.title.is_empty() { std::ptr::null() } else { title.as_ptr() };
        // OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST, then per kind.
        ofn.flags = 0x80000 | 0x8 | 0x800 | if save { 0x2 } else { 0x1000 | if options.multiple { 0x200 } else { 0 } };
        let ok = unsafe { if save { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) } } != 0;
        if !ok {
            return None;
        }
        // Several files come as the folder, then each name, each ended by NUL, the list by two.
        let parts: Vec<String> =
            buffer.split(|&u| u == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
        Some(match parts.as_slice() {
            [one] => vec![PathBuf::from(one)],
            [dir, names @ ..] => names.iter().map(|n| PathBuf::from(dir).join(n)).collect(),
            [] => return None,
        })
    }

    fn folder(options: &FileDialog) -> Option<Vec<PathBuf>> {
        unsafe { CoInitializeEx(std::ptr::null_mut(), 2) };
        let title = wide(&options.title);
        let mut name = vec![0u16; 260];
        let info = BrowseInfoW {
            owner: std::ptr::null_mut(),
            root: std::ptr::null_mut(),
            display_name: name.as_mut_ptr(),
            title: title.as_ptr(),
            flags: 0x1 | 0x40,
            callback: std::ptr::null_mut(),
            lparam: 0,
            image: 0,
        };
        let list = unsafe { SHBrowseForFolderW(&info) };
        if list.is_null() {
            return None;
        }
        let mut path = vec![0u16; 32768];
        let ok = unsafe { SHGetPathFromIDListW(list, path.as_mut_ptr()) } != 0;
        unsafe { CoTaskMemFree(list) };
        ok.then(|| vec![PathBuf::from(narrow(&path))])
    }

    pub fn open(options: &FileDialog) -> Result<Option<Vec<PathBuf>>, String> {
        Ok(if options.directory { folder(options) } else { run(options, false) })
    }

    pub fn save(options: &FileDialog) -> Result<Option<PathBuf>, String> {
        Ok(run(options, true).and_then(|p| p.into_iter().next()))
    }
}

#[cfg(desk_unix)]
mod linux {
    use super::{FileDialog, MessageDialog, lines};
    use crate::native::{has, output};
    use std::path::PathBuf;

    fn zenity(options: &FileDialog, save: bool) -> Option<Vec<PathBuf>> {
        let mut args = vec!["--file-selection".to_string(), "--separator=\n".to_string()];
        if !options.title.is_empty() {
            args.push(format!("--title={}", options.title));
        }
        if !options.default_path.is_empty() {
            args.push(format!("--filename={}", options.default_path));
        }
        if save {
            args.extend(["--save".into(), "--confirm-overwrite".into()]);
        } else if options.directory {
            args.push("--directory".into());
        } else if options.multiple {
            args.push("--multiple".into());
        }
        for f in &options.filters {
            let patterns: Vec<String> = f.extensions.iter().map(|e| format!("*.{e}")).collect();
            args.push(format!("--file-filter={} | {}", f.name, patterns.join(" ")));
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        output("zenity", &args, None).map(lines)
    }

    fn kdialog(options: &FileDialog, save: bool) -> Option<Vec<PathBuf>> {
        let start = if options.default_path.is_empty() { ".".to_string() } else { options.default_path.clone() };
        let filter: Vec<String> = options
            .filters
            .iter()
            .map(|f| {
                format!("{} ({})", f.name, f.extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(" "))
            })
            .collect();
        let filter = filter.join("|");
        let mut args = vec![
            if save {
                "--getsavefilename"
            } else if options.directory {
                "--getexistingdirectory"
            } else {
                "--getopenfilename"
            },
            &start,
        ];
        if !options.directory && !filter.is_empty() {
            args.push(&filter);
        }
        if options.multiple && !save && !options.directory {
            args.extend(["--multiple", "--separate-output"]);
        }
        if !options.title.is_empty() {
            args.extend(["--title", &options.title]);
        }
        output("kdialog", &args, None).map(lines)
    }

    fn pick(options: &FileDialog, save: bool) -> Option<Vec<PathBuf>> {
        if has("zenity") {
            zenity(options, save)
        } else if has("kdialog") {
            kdialog(options, save)
        } else {
            eprintln!("[lwlaf] file dialogs on Linux need zenity or kdialog installed");
            None
        }
    }

    pub fn open(options: &FileDialog) -> Option<Vec<PathBuf>> {
        pick(options, false)
    }

    pub fn save(options: &FileDialog) -> Option<PathBuf> {
        pick(options, true).and_then(|p| p.into_iter().next())
    }

    pub fn message(options: &MessageDialog) -> Result<bool, String> {
        let asks = options.buttons == "okCancel" || options.buttons == "yesNo";
        if has("zenity") {
            let kind = if asks {
                "--question"
            } else {
                match options.kind.as_str() {
                    "error" => "--error",
                    "warning" => "--warning",
                    _ => "--info",
                }
            };
            let (text, title) = (format!("--text={}", options.message), format!("--title={}", options.title));
            let mut args = vec![kind, &text, &title];
            if options.buttons == "okCancel" {
                args.extend(["--ok-label=OK", "--cancel-label=Cancel"]);
            }
            return Ok(output("zenity", &args, None).is_some());
        }
        if has("kdialog") {
            let kind = if asks {
                "--yesno"
            } else {
                match options.kind.as_str() {
                    "error" => "--error",
                    "warning" => "--sorry",
                    _ => "--msgbox",
                }
            };
            return Ok(output("kdialog", &[kind, &options.message, "--title", &options.title], None).is_some());
        }
        Err("message boxes on Linux need zenity or kdialog installed".into())
    }
}
