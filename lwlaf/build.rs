//! Names the platform families the desktop modules are written for, so a `cfg` says what it means.
//!
//! - `desk_unix`: Linux and the BSDs, which use X11 and the freedesktop tools.
//! - `no_desk`: systems that are neither Unix nor Windows; those modules answer with an error.
//! - `phone`: iOS and Android, a Unix with one app screen and no desktop shell; the desktop modules that shell out answer with an error.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(desk_unix)");
    println!("cargo::rustc-check-cfg=cfg(no_desk)");
    println!("cargo::rustc-check-cfg=cfg(phone)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
    let unix = family.split(',').any(|f| f == "unix");
    let windows = family.split(',').any(|f| f == "windows");
    let phone = os == "ios" || os == "android";
    if unix && os != "macos" && !phone {
        println!("cargo::rustc-cfg=desk_unix");
    }
    if !unix && !windows {
        println!("cargo::rustc-cfg=no_desk");
    }
    if phone {
        println!("cargo::rustc-cfg=phone");
    }
}
