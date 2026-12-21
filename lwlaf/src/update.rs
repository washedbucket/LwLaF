//! Signed updates. The manifest's `updater.endpoints` answer JSON naming the newest version:
//!
//! ```json
//! { "version": "1.2.0", "notes": "...", "url": "https://.../app-1.1.0-to-1.2.0.lwmod", "signature": "<base64>" }
//! ```
//!
//! or, as Tauri's static files do, `{"version", "platforms": {"windows-x86_64": {"url", "signature"}}}`. The file
//! is a `.lwmod` (what changed) or a whole `.lwpak`; its signature is Ed25519 over the file's bytes with the key
//! `lwlaf keygen` made, checked against `updater.pubkey` before anything is kept. Installed mods go to the data
//! folder's `mods/` with their `.sig`, a whole pack becomes `update.lwpak`; both apply at the next start, where
//! the signature is checked again ([`crate::assets`]).
//!
//! Endpoints may hold `{{current_version}}`, `{{target}}` (`windows`, `linux`, `darwin`, `freebsd`, `openbsd`, `netbsd`, `dragonfly`) and `{{arch}}`.

use crate::App;
use crate::pack::{Kind, Pack};
use extras::encoding::{base64, base64_decode};
use serde_json::{Value, json};

/// The largest update file taken.
const MAX_UPDATE: usize = 512 << 20;

pub fn target() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(any(target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")) {
        std::env::consts::OS
    } else {
        "linux"
    }
}

/// True when `a` is newer than `b`, comparing the numbers of dotted versions.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| {
        v.trim_start_matches('v').split(['.', '-', '+']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>()
    };
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// Whether `signature` (base64) is `pubkey`'s (base64) Ed25519 signature of `bytes`.
pub fn verify(pubkey: &str, bytes: &[u8], signature: &str) -> bool {
    match (base64_decode(pubkey.trim()), base64_decode(signature.trim())) {
        (Ok(key), Ok(sig)) => key.len() == 32 && sig.len() == 64 && extras::ed25519::verify(&key, bytes, &sig),
        _ => false,
    }
}

/// A new key pair as (secret seed, public key), both base64.
pub fn keygen() -> Result<(String, String), String> {
    let mut seed = [0u8; 32];
    extras::random::fill(&mut seed).map_err(|e| format!("{e:?}"))?;
    Ok((base64(&seed), base64(&extras::ed25519::public_key(&seed))))
}

/// The base64 signature of `bytes` with a secret from [`keygen`].
pub fn sign(secret: &str, bytes: &[u8]) -> Result<String, String> {
    let seed: [u8; 32] = base64_decode(secret.trim())
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "the secret key is not 32 bytes".to_string())?;
    Ok(base64(&extras::ed25519::sign(&seed, bytes)))
}

/// Asks the endpoints for the newest version: `{available, version, notes, url, signature}`.
pub fn check(app: &App) -> Result<Value, String> {
    let manifest = app.manifest();
    let updater = &manifest.updater;
    if updater.endpoints.is_empty() || updater.pubkey.is_empty() {
        return Err("the manifest names no updater endpoints and key".into());
    }
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let mut last = String::new();
    for endpoint in &updater.endpoints {
        let url = endpoint
            .replace("{{current_version}}", &manifest.version)
            .replace("{{target}}", target())
            .replace("{{arch}}", arch);
        let answer = match crate::app::http("GET", &url, &[], None, 1 << 20) {
            Ok((200, _, body)) => body,
            Ok((204, _, _)) => return Ok(json!({ "available": false })),
            Ok((status, _, _)) => {
                last = format!("{url} answered {status}");
                continue;
            }
            Err(e) => {
                last = e;
                continue;
            }
        };
        let info: Value = serde_json::from_slice(&answer).map_err(|e| format!("{url}: {e}"))?;
        let version = info.get("version").and_then(Value::as_str).unwrap_or("").to_string();
        let file = info.get("platforms").and_then(|p| p.get(format!("{}-{arch}", target()))).unwrap_or(&info);
        let (url, signature) = (file.get("url").and_then(Value::as_str), file.get("signature").and_then(Value::as_str));
        return Ok(match (url, signature) {
            (Some(url), Some(signature)) if newer(&version, &manifest.version) => {
                json!({ "available": true, "version": version, "currentVersion": manifest.version, "notes": info.get("notes"), "url": url, "signature": signature })
            }
            _ => json!({ "available": false, "version": version, "currentVersion": manifest.version }),
        });
    }
    Err(format!("no updater endpoint answered: {last}"))
}

/// Downloads, checks and keeps the update [`check`] found; it applies at the next start.
pub fn install(app: &App, found: &Value) -> Result<Value, String> {
    let url = found.get("url").and_then(Value::as_str).ok_or("`url` is missing (run check first)")?;
    let signature = found.get("signature").and_then(Value::as_str).ok_or("`signature` is missing")?;
    let (status, _, bytes) = crate::app::http("GET", url, &[], None, MAX_UPDATE)?;
    if status != 200 {
        return Err(format!("{url} answered {status}"));
    }
    keep_signed(app, bytes, signature, &app.manifest().updater.pubkey)
}

/// Checks `bytes` against `signature` and `pubkey` and keeps them as [`install`] does; a Tauri-style updater that
/// downloaded the file itself ends here.
pub fn keep_signed(app: &App, bytes: Vec<u8>, signature: &str, pubkey: &str) -> Result<Value, String> {
    if !verify(pubkey, &bytes, signature) {
        return Err("the update's signature does not match the app's key; nothing was kept".into());
    }
    let pack = Pack::from_bytes(bytes.clone()).map_err(|e| e.to_string())?;
    if pack.manifest.id != app.manifest().id {
        return Err(format!("the update is for {}, not {}", pack.manifest.id, app.manifest().id));
    }
    let data = app.data_dir();
    let file = match pack.manifest.kind {
        Kind::Mod => data.join("mods").join(format!(
            "{:020}-{}.lwmod",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            pack.manifest.version.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "_")
        )),
        Kind::Base => data.join("update.lwpak"),
    };
    std::fs::create_dir_all(file.parent().unwrap_or(data)).map_err(|e| e.to_string())?;
    std::fs::write(&file, &bytes).map_err(|e| e.to_string())?;
    std::fs::write(signature_path(&file), signature).map_err(|e| e.to_string())?;
    Ok(json!({ "installed": file.to_string_lossy(), "version": pack.manifest.version, "restart": true }))
}

/// Where a file's signature is kept: beside it, with `.sig` added.
pub fn signature_path(file: &std::path::Path) -> std::path::PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".sig");
    name.into()
}

/// Whether the file at `path` carries a valid signature of `pubkey` beside it.
pub fn signed(path: &std::path::Path, bytes: &[u8], pubkey: &str) -> bool {
    std::fs::read_to_string(signature_path(path)).is_ok_and(|sig| verify(pubkey, bytes, &sig))
}

/// `lwlaf:updater.*`: check, install {url, signature} (what check answered), downloadAndInstall.
pub fn call(app: &App, cmd: &str, args: &Value) -> Result<Value, String> {
    match cmd {
        "check" => check(app),
        "install" => install(app, args),
        "downloadAndInstall" => {
            let found = check(app)?;
            if found["available"] != Value::Bool(true) {
                return Ok(found);
            }
            install(app, &found)
        }
        _ => Err(format!("there is no command `lwlaf:updater.{cmd}`")),
    }
}
