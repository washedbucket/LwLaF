//! A Tauri 2 project read as it is: `tauri.conf.json` and `capabilities/` become the value `lwlaf.json` would
//! hold, so an app moves over without rewriting its configuration.
//! Current limit: JSON only; `Tauri.toml`, JSON5 and TOML capabilities are not read, add them when a project needs one.

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub struct Project {
    /// The manifest's fields plus `web` and `bundle`, paths relative to the folder given to [`read`].
    pub value: Value,
    /// `build.beforeBuildCommand`: it fills the frontend folder; `lwlaf cargo build` runs it.
    pub before_build: String,
    /// What the project asks for that was not carried over.
    pub notes: Vec<String>,
}

/// A JSON merge patch: objects merge key by key, `null` removes, anything else replaces.
pub fn merge(into: &mut Value, patch: Value) {
    let Value::Object(patch) = patch else {
        *into = patch;
        return;
    };
    if !into.is_object() {
        *into = Value::Object(Map::new());
    }
    let Some(into) = into.as_object_mut() else { return };
    for (key, value) in patch {
        if value.is_null() {
            into.remove(&key);
        } else {
            merge(into.entry(key).or_insert(Value::Null), value);
        }
    }
}

fn load(file: &Path) -> Result<Value, String> {
    let text = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))
}

fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// The Tauri project in `root` (or its `src-tauri`), as built for this platform; `None` when there is none.
pub fn read(root: &Path) -> Option<Result<Project, String>> {
    let prefix = ["src-tauri/", ""].into_iter().find(|p| root.join(p).join("tauri.conf.json").is_file())?;
    Some(convert(root, prefix))
}

fn convert(root: &Path, prefix: &str) -> Result<Project, String> {
    let folder = root.join(prefix);
    let mut config = load(&folder.join("tauri.conf.json"))?;
    let platform = folder.join(format!("tauri.{}.conf.json", std::env::consts::OS));
    if platform.is_file() {
        merge(&mut config, load(&platform)?);
    }
    let mut notes = Vec::new();

    let dist = text(&config, "/build/frontendDist");
    if dist.is_empty() || dist.contains("://") {
        return Err("`build.frontendDist` has to name a folder of built files".into());
    }
    let web = format!("{prefix}{dist}");

    let mut windows: Vec<Value> = config.pointer("/app/windows").and_then(Value::as_array).cloned().unwrap_or_default();
    windows.retain(|w| w.get("create").and_then(Value::as_bool) != Some(false));
    // Current limit: the main window is always labelled `main` here; a first window with another label is renamed, so a
    // capability naming that label needs `main` added.
    let main = windows.iter().position(|w| matches!(text(w, "/label"), "" | "main")).unwrap_or(0);
    let main = if windows.is_empty() { json!({}) } else { windows.remove(main) };
    if !matches!(text(&main, "/label"), "" | "main") {
        notes.push(format!("the window `{}` is the main window and is labelled `main`", text(&main, "/label")));
    }
    let or = |key: &str, default: Value| main.get(key).cloned().unwrap_or(default);
    let window = json!({
        "title": or("title", json!("Tauri App")),
        "width": whole(&or("width", json!(800))),
        "height": whole(&or("height", json!(600))),
        "min_width": whole(&or("minWidth", json!(0))),
        "min_height": whole(&or("minHeight", json!(0))),
        "resizable": or("resizable", json!(true)),
        "decorations": or("decorations", json!(true)),
        "transparent": or("transparent", json!(false)),
        "maximized": or("maximized", json!(false)),
    });
    if main.get("fullscreen").and_then(Value::as_bool) == Some(true) {
        notes.push("the main window does not start in fullscreen".into());
    }
    let url = text(&main, "/url");
    let entry = if url.is_empty() || url.contains("://") {
        "index.html"
    } else {
        url.split(['?', '#']).next().unwrap_or("index.html").trim_start_matches('/')
    };

    let csp = match config.pointer("/app/security/csp") {
        Some(Value::String(csp)) => csp.clone(),
        Some(Value::Object(directives)) => directives
            .iter()
            .map(|(name, sources)| match sources {
                Value::Array(list) => {
                    format!("{name} {}", list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
                }
                other => format!("{name} {}", other.as_str().unwrap_or("")),
            })
            .collect::<Vec<_>>()
            .join("; "),
        _ => String::new(),
    };

    let icon = config
        .pointer("/bundle/icon")
        .and_then(Value::as_array)
        .and_then(|icons| {
            icons
                .iter()
                .filter_map(Value::as_str)
                .filter(|i| i.ends_with(".png"))
                .max_by_key(|i| std::fs::metadata(folder.join(i)).map(|m| m.len()).unwrap_or(0))
        })
        .map(|icon| format!("{prefix}{icon}"))
        .unwrap_or_default();
    let beside = |pointer: &str| {
        Some(text(&config, pointer)).filter(|p| !p.is_empty()).map(|p| format!("{prefix}{p}")).unwrap_or_default()
    };
    let resources: Vec<Value> = match config.pointer("/bundle/resources") {
        Some(Value::Array(list)) => {
            list.iter().filter_map(Value::as_str).map(|from| resource(prefix, from, None)).collect()
        }
        Some(Value::Object(map)) => map.iter().map(|(from, to)| resource(prefix, from, to.as_str())).collect(),
        _ => Vec::new(),
    };
    let bundle = json!({
        "resources": resources,
        "fileAssociations": config.pointer("/bundle/fileAssociations").cloned().unwrap_or_else(|| json!([])),
        "identifier": text(&config, "/identifier"),
        "publisher": text(&config, "/bundle/publisher"),
        "icon": icon,
        "mainBinaryName": text(&config, "/mainBinaryName"),
        "signCommand": text(&config, "/bundle/windows/signCommand"),
        "windows": {
            "certificateThumbprint": text(&config, "/bundle/windows/certificateThumbprint"),
            "timestampUrl": text(&config, "/bundle/windows/timestampUrl"),
        },
        "macos": {
            "signingIdentity": text(&config, "/bundle/macOS/signingIdentity"),
            "entitlements": beside("/bundle/macOS/entitlements"),
        },
    });

    let schemes =
        |entry: &Value| -> Vec<Value> { entry.get("schemes").and_then(Value::as_array).cloned().unwrap_or_default() };
    let deep_links: Vec<Value> = match config.pointer("/plugins/deep-link/desktop") {
        Some(Value::Array(list)) => list.iter().flat_map(schemes).collect(),
        Some(one) => schemes(one),
        None => Vec::new(),
    };

    {
        let (pointer, what) = (
            "/plugins/updater/pubkey",
            "the updater: Tauri's key and update format differ; make a key with `lwlaf keygen`",
        );
        let set = match config.pointer(pointer) {
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Array(a)) => !a.is_empty(),
            Some(Value::Object(o)) => !o.is_empty(),
            _ => false,
        };
        if set {
            notes.push(format!("not carried over: {what}"));
        }
    }

    let value = json!({
        "id": text(&config, "/identifier"),
        "name": text(&config, "/productName"),
        "version": version(&folder, &config),
        "entry": entry,
        "window": window,
        "windows": windows,
        "csp": csp,
        "capabilities": capabilities(&folder, &config)?,
        "deep_links": deep_links,
        "sidecars": config.pointer("/bundle/externalBin").cloned().unwrap_or_else(|| json!([])),
        "web": web,
        "bundle": bundle,
    });
    let before = config.pointer("/build/beforeBuildCommand");
    let before_build = before.and_then(|b| b.as_str().or_else(|| b.get("script")?.as_str())).unwrap_or("").to_string();
    Ok(Project { value, before_build, notes })
}

/// One of `bundle.resources`. Listed alone it keeps its path, with `..` spelled `_up_` as Tauri does.
fn resource(prefix: &str, from: &str, to: Option<&str>) -> Value {
    let to = match to {
        Some(to) => to.to_string(),
        None => from
            .trim_end_matches("/**/*")
            .trim_end_matches("/**")
            .trim_end_matches("/*")
            .split('/')
            .filter(|p| !matches!(*p, "" | "."))
            .map(|p| if p == ".." { "_up_" } else { p })
            .collect::<Vec<_>>()
            .join("/"),
    };
    json!({ "from": format!("{prefix}{from}"), "to": to })
}

/// Tauri allows fractional sizes; the manifest holds whole ones.
fn whole(value: &Value) -> u32 {
    value.as_f64().unwrap_or(0.0).round() as u32
}

/// `version` may be missing (the Cargo package's is used) or name a `package.json`.
fn version(folder: &Path, config: &Value) -> String {
    let given = text(config, "/version");
    if given.ends_with(".json") {
        return load(&folder.join(given)).map(|v| text(&v, "/version").to_string()).unwrap_or_default();
    }
    if !given.is_empty() {
        return given.into();
    }
    let cargo = std::fs::read_to_string(folder.join("Cargo.toml")).unwrap_or_default();
    cargo
        .lines()
        .skip_while(|l| l.trim() != "[package]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter_map(|l| l.split_once('='))
        .find(|(key, _)| key.trim() == "version")
        .map(|(_, v)| v.trim().trim_matches('"').to_string())
        .unwrap_or_else(|| "0.1.0".into())
}

/// The files in `capabilities/`, narrowed to `app.security.capabilities` when it lists any, and to this platform.
fn capabilities(folder: &Path, config: &Value) -> Result<Vec<Value>, String> {
    let mut found = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder.join("capabilities"))
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect())
        .unwrap_or_default();
    files.sort();
    for file in files {
        match load(&file)? {
            Value::Array(list) => found.extend(list),
            mut one => match one.get_mut("capabilities").map(Value::take) {
                Some(Value::Array(list)) => found.extend(list),
                _ => found.push(one),
            },
        }
    }
    if let Some(listed) =
        config.pointer("/app/security/capabilities").and_then(Value::as_array).filter(|l| !l.is_empty())
    {
        found.retain(|c| listed.iter().any(|name| name.as_str() == Some(text(c, "/identifier"))));
        found.extend(listed.iter().filter(|c| c.is_object()).cloned());
    }
    let os = if std::env::consts::OS == "macos" { "macOS" } else { std::env::consts::OS };
    found.retain(|c| {
        c.get("platforms").and_then(Value::as_array).is_none_or(|list| list.iter().any(|p| p.as_str() == Some(os)))
    });
    Ok(found)
}
