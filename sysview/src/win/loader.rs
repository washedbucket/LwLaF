//! Finds the installed WebView2 Runtime and asks it for an environment. It does the job of Microsoft's
//! `WebView2Loader.dll`, so no Microsoft binary ships with the program.
//!
//! Where the runtime is found:
//!
//! 1. `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`, when set and not empty, names a fixed version folder (the one holding
//!    `msedgewebview2.exe`). If it holds no runtime, this is an error and the registry is not tried.
//! 2. Otherwise the Evergreen Runtime registered by Microsoft Edge Update under
//!    `SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}`: first the machine-wide install
//!    (`HKLM`, 32-bit view), then the per-user one (`HKCU`). The value `location` is the application folder and `pv` the
//!    version folder inside it.
//!
//! In both cases the file loaded is `EBWebView\<arch>\EmbeddedBrowserWebView.dll`, where `<arch>` is `x64`, `arm64` or
//! `x86`, matching the program. A path that is not absolute is refused, so the library search order is never used.
//!
//!
//! - `CreateInternal`: the signature of the runtime's export `CreateWebViewEnvironmentWithOptionsInternal`. It takes
//!   "reuse a running browser" (always true), the runtime kind (`INSTALLED` or `FIXED`), the user data folder, the
//!   environment options and the completion handler. Microsoft does not document this export; its loader calls it.
//! - `Runtime`: the export's address and the runtime kind.
//! - `registry_text`: reads one string value.
//! - `dll`: the library path inside a version folder.
//! - `locate`: the search above.
//! - `load`: loads the library and finds the export. The library stays loaded until the program ends.
//! - `create_environment`: loads once per process, then calls the export.
//!
//! Not covered:
//!
//! The Beta, Dev and Canary channels and the registry policies that Microsoft's loader also reads are not looked at.
//! The crate uses no other function of that loader.

use super::abi::{HRESULT, PCWSTR};
use super::ffi::*;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::OnceLock;

type CreateInternal = unsafe extern "system" fn(u8, i32, PCWSTR, *mut c_void, *mut c_void) -> HRESULT;

const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else if cfg!(target_arch = "x86") {
    "x86"
} else {
    "x64"
};
const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const INSTALLED: i32 = 0;
const FIXED: i32 = 1;

struct Runtime {
    create: usize,
    kind: i32,
}

fn registry_text(root: HKEY, key: &[u16], name: &str) -> Option<String> {
    let name = wide(name);
    let mut data = [0u16; 1024];
    let mut size = std::mem::size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (status == 0).then(|| unsafe { from_wide(data.as_ptr()) })
}

fn dll(folder: &Path) -> PathBuf {
    folder.join("EBWebView").join(ARCH).join("EmbeddedBrowserWebView.dll")
}

fn locate() -> Result<(PathBuf, i32), String> {
    if let Some(folder) = std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").filter(|folder| !folder.is_empty()) {
        let path = dll(Path::new(&folder));
        if !path.is_absolute() || !path.is_file() {
            return Err(format!(
                "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER has no WebView2 runtime: {}",
                Path::new(&folder).display()
            ));
        }
        return Ok((path, FIXED));
    }
    let key = wide(&format!(r"SOFTWARE\{CLIENT}"));
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let (Some(version), Some(location)) = (registry_text(root, &key, "pv"), registry_text(root, &key, "location"))
        else {
            continue;
        };
        let path = dll(&Path::new(&location).join(version));
        if path.is_absolute() && path.is_file() {
            return Ok((path, INSTALLED));
        }
    }
    Err("the Microsoft Edge WebView2 Runtime is not installed".to_string())
}

fn load() -> Result<Runtime, String> {
    let (path, kind) = locate()?;
    let module = unsafe { LoadLibraryExW(wide(&path.to_string_lossy()).as_ptr(), 0, LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module == 0 {
        return Err(format!("{} did not load", path.display()));
    }
    let create = unsafe { GetProcAddress(module, c"CreateWebViewEnvironmentWithOptionsInternal".as_ptr().cast()) };
    if create.is_null() {
        return Err(format!("{} has no CreateWebViewEnvironmentWithOptionsInternal", path.display()));
    }
    Ok(Runtime { create: create as usize, kind })
}

pub unsafe fn create_environment(
    user_data: &str,
    options: *mut c_void,
    handler: *mut c_void,
) -> Result<HRESULT, String> {
    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    let runtime = RUNTIME.get_or_init(load).as_ref().map_err(Clone::clone)?;
    let user_data = wide(user_data);
    let create = unsafe { std::mem::transmute::<usize, CreateInternal>(runtime.create) };
    Ok(unsafe { create(1, runtime.kind, user_data.as_ptr(), options, handler) })
}
