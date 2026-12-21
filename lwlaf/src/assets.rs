//! Where an app's files come from: the pack appended to the executable (with mods on top), a pack file, or a
//! folder during development. The frontend reads them as `app://localhost/<path>` inside the process, so no
//! port is opened and no other program can read them.

use crate::pack::{Layers, Manifest, Pack, normalize};
use std::path::{Path, PathBuf};

pub enum Assets {
    Packed(Layers),
    Dir { root: PathBuf, manifest: Manifest },
}

impl Assets {
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let path = normalize(path)?;
        match self {
            Assets::Packed(layers) => layers.read(&path),
            Assets::Dir { root, .. } => {
                // A link inside the folder must not lead out of it either.
                let file = root.join(&path).canonicalize().ok()?;
                file.starts_with(root.canonicalize().ok()?).then(|| std::fs::read(file).ok()).flatten()
            }
        }
    }

    pub fn manifest(&self) -> Manifest {
        match self {
            Assets::Packed(layers) => layers.manifest(),
            Assets::Dir { manifest, .. } => manifest.clone(),
        }
    }

    /// The app to run: `source` (a folder or a pack) when given, else the pack appended to this executable, else
    /// `app.lwpak` beside it. Also returns the executable's folder, where installed mods live.
    pub fn locate(source: Option<&Path>) -> Result<(Assets, Option<PathBuf>), String> {
        if let Some(source) = source {
            if source.is_dir() {
                // A Tauri project runs from its configuration: the files are its `frontendDist`.
                if !source.join("lwlaf.json").is_file()
                    && let Some(found) = lwlaf_packager::tauri::read(source)
                {
                    let value = found?.value;
                    let web = source.join(value["web"].as_str().unwrap_or_default());
                    let manifest = serde_json::from_value(value).map_err(|e| format!("tauri.conf.json: {e}"))?;
                    return Ok((Assets::Dir { root: web, manifest }, None));
                }
                let manifest = std::fs::read(source.join("lwlaf.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
                return Ok((Assets::Dir { root: source.to_path_buf(), manifest }, None));
            }
            let pack = Pack::open(source).map_err(|e| format!("{}: {e}", source.display()))?;
            return Ok((Assets::Packed(Layers::new(pack)), None));
        }
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        let folder = executable.parent().map(Path::to_path_buf).unwrap_or_default();
        let base = match crate::pack::read_embedded(&executable).map_err(|e| e.to_string())? {
            Some(pack) => pack,
            None => Pack::open(&folder.join("app.lwpak")).map_err(|_| "no app: nothing is appended to this runtime and there is no app.lwpak beside it (use --pack or --dir)".to_string())?,
        };
        Ok((Assets::Packed(Layers::new(base)), Some(folder)))
    }

    /// Puts the mods installed beside the executable and in the user's data folder on top, logging each. When the
    /// manifest names an updater key, a signed `update.lwpak` in the data folder replaces the base and only mods
    /// with a valid `.sig` beside them apply.
    pub fn with_mods(self, install: Option<&Path>, data: &Path, log: &dyn Fn(&str)) -> Assets {
        let Assets::Packed(mut layers) = self else { return self };
        let pubkey = layers.manifest().updater.pubkey;
        let update = data.join("update.lwpak");
        if let (false, Ok(bytes)) = (pubkey.is_empty(), std::fs::read(&update)) {
            match Pack::from_bytes(bytes.clone()) {
                Ok(pack)
                    if crate::update::signed(&update, &bytes, &pubkey)
                        && pack.manifest.id == layers.manifest().id
                        && crate::update::newer(&pack.manifest.version, &layers.version()) =>
                {
                    log(&format!("update {} applied", pack.manifest.version));
                    layers = Layers::new(pack);
                }
                _ => log("update.lwpak skipped: not signed with the app's key, or not newer"),
            }
        }
        for dir in install.map(|d| d.join("mods")).into_iter().chain([data.join("mods")]) {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let mut files: Vec<_> =
                entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "lwmod")).collect();
            files.sort();
            for path in files {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let result = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| {
                    if !pubkey.is_empty() && !crate::update::signed(&path, &bytes, &pubkey) {
                        return Err("no valid signature beside it".into());
                    }
                    layers.push(Pack::from_bytes(bytes).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
                });
                match result {
                    Ok(()) => log(&format!("mod {name} applied")),
                    Err(e) => log(&format!("mod {name} skipped: {e}")),
                }
            }
        }
        Assets::Packed(layers)
    }
}

/// The app's own folder for settings and data: `<data folder>/<app id>`.
pub fn data_dir(id: &str) -> PathBuf {
    let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '_' }).collect();
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    base.join(if id.is_empty() { "lwlaf-app".into() } else { id })
}

/// The content type for a file name, for the webview.
pub fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" | "md" => "text/plain; charset=utf-8",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// The pack path an `app://localhost/...` address names (query and fragment dropped), or `None` for other
/// addresses.
pub fn app_path(url: &str) -> Option<String> {
    let rest = url.strip_prefix("app://localhost/")?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    normalize(&percent_decode(rest)?)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_addresses_stay_in_the_app() {
        assert_eq!(app_path("app://localhost/js/app.js?v=2#x").as_deref(), Some("js/app.js"));
        assert_eq!(app_path("app://localhost/a%20b.png").as_deref(), Some("a b.png"));
        assert!(app_path("app://localhost/../secret").is_none() && app_path("app://localhost/%2e%2e/x").is_none());
        assert!(app_path("https://example.com/x").is_none());
        assert_eq!(mime("Index.HTML"), "text/html; charset=utf-8");
    }

    #[test]
    fn folders_are_read_without_leaving_them() {
        let dir = extras::tmp::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("app")).unwrap();
        std::fs::write(dir.path().join("app/index.html"), "hi").unwrap();
        std::fs::write(dir.path().join("secret"), "no").unwrap();
        let (assets, _) = Assets::locate(Some(&dir.path().join("app"))).unwrap();
        assert_eq!(assets.read("index.html").unwrap(), b"hi");
        assert!(assets.read("../secret").is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("secret"), dir.path().join("app/link")).unwrap();
            assert!(assets.read("link").is_none());
        }
    }
}
