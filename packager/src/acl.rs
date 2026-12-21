//! Capabilities and scoped permissions, as in Tauri 2. A capability grants permissions to the windows whose
//! labels match its `windows` patterns:
//!
//! ```json
//! { "identifier": "main", "windows": ["main", "settings-*"],
//!   "permissions": ["core:default", "dialog:default", "fs:allow-read-text",
//!                   { "identifier": "fs:default", "allow": [{ "path": "$DOCUMENT/**" }], "deny": [{ "path": "$DOCUMENT/secret/**" }] }] }
//! ```
//!
//! A permission is `<plugin>:default` (the plugin's default set: every command of a built-in plugin),
//! `<plugin>:allow-<command>`, `<plugin>:deny-<command>` (deny wins), or a set a plugin names
//! ([`crate::plugin::Plugin::permission`]). `core:default` covers the core plugins (app, window, event, menu,
//! tray, asset, and the safe part of webview). Scope entries (`allow`, `deny`) apply to the plugin they are given with; `fs` reads `{path}`
//! globs where `$APPDATA`, `$HOME`, `$DOCUMENT`, `$DOWNLOAD`, `$DESKTOP`, `$PICTURE`, `$TEMP`, `$RESOURCE`...
//! stand for those folders, `*` for a name and `**` for any depth.
//!
//! Manifests from before capabilities keep working: their flat `permissions` (`fs`, `net`, `env`, `dialog`...)
//! become one capability for every window, with `fs` scoped to the app's data folder as before.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Plugins `core:default` covers.
pub const CORE: [&str; 7] = ["app", "window", "event", "menu", "tray", "asset", "webview"];

/// Webview commands `core:default` leaves out: they run script in, load pages into or read cookies of other
/// windows, so a capability names them (`webview:allow-eval`).
pub fn restricted(plugin: &str, kebab_command: &str) -> bool {
    plugin == "webview"
        && [
            "eval",
            "load-url",
            "load-html",
            "set-user-agent",
            "cookies",
            "set-cookie",
            "delete-cookie",
            "clear-browsing-data",
            "open-devtools",
            "create-webview",
            "create",
        ]
        .contains(&kebab_command)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Entry {
    Name(String),
    Scoped {
        identifier: String,
        #[serde(default)]
        allow: Vec<Value>,
        #[serde(default)]
        deny: Vec<Value>,
    },
}

#[derive(Debug, Clone, Deserialize)]
struct Capability {
    #[serde(default = "every")]
    windows: Vec<String>,
    #[serde(default)]
    permissions: Vec<Entry>,
}

fn every() -> Vec<String> {
    vec!["*".into()]
}

/// What a granted permission carries: the scope entries of its plugin.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scope {
    pub allow: Vec<Value>,
    pub deny: Vec<Value>,
}

#[derive(Debug, Clone, Default)]
pub struct Acl {
    capabilities: Vec<Capability>,
    /// Named sets plugins define: plugin -> set -> commands.
    sets: HashMap<String, HashMap<String, Vec<String>>>,
}

/// `readText` and `read_text` both read as `read-text`.
pub fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            if !out.is_empty() {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(if c == '_' { '-' } else { c });
        }
    }
    out
}

/// `*` matches within one part (between `/`), `**` across parts; elsewhere characters match themselves.
pub fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match p {
            [] => t.is_empty(),
            [b'*', b'*', rest @ ..] => {
                let rest = rest.strip_prefix(b"/").unwrap_or(rest);
                (0..=t.len()).any(|i| go(rest, &t[i..]))
            }
            [b'*', rest @ ..] => (0..=t.len()).take_while(|&i| i == 0 || t[i - 1] != b'/').any(|i| go(rest, &t[i..])),
            [c, rest @ ..] => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    go(pattern.as_bytes(), text.as_bytes())
}

impl Acl {
    pub fn new(capabilities: &[Value], legacy: &[String]) -> Result<Acl, String> {
        let mut parsed = Vec::new();
        for value in capabilities {
            parsed.push(
                serde_json::from_value::<Capability>(value.clone())
                    .map_err(|e| format!("a capability does not fit: {e}"))?,
            );
        }
        if capabilities.is_empty() || !legacy.is_empty() {
            let mut permissions =
                if capabilities.is_empty() { vec![Entry::Name("core:default".into())] } else { Vec::new() };
            for name in legacy {
                permissions.push(match name.as_str() {
                    "fs" => Entry::Scoped {
                        identifier: "fs:default".into(),
                        allow: vec![json!({ "path": "$APPDATA/**" })],
                        deny: Vec::new(),
                    },
                    // Turns on the user's browser extensions in the window; checked by name only.
                    "extensions" => Entry::Name("extensions:default".into()),
                    name if name.contains(':') => Entry::Name(name.into()),
                    name => Entry::Name(format!("{name}:default")),
                });
            }
            parsed.push(Capability { windows: every(), permissions });
        }
        Ok(Acl { capabilities: parsed, sets: HashMap::new() })
    }

    pub fn add_sets(&mut self, plugin: &str, sets: HashMap<String, Vec<String>>) {
        self.sets.entry(plugin.to_string()).or_default().extend(sets);
    }

    /// Whether window `label` may run `command` of `plugin`; the plugin's scope when it may.
    pub fn check(&self, label: &str, plugin: &str, command: &str) -> Result<Scope, String> {
        let wanted = kebab(command);
        let (granted, denied, scope) = self.walk(label, plugin, &wanted);
        if denied {
            return Err(format!("the window `{label}` is denied the permission `{plugin}:deny-{wanted}`"));
        }
        if granted {
            Ok(scope)
        } else {
            Err(format!(
                "the app does not have the `{plugin}` permission (`{plugin}:allow-{wanted}`) for the window `{label}`"
            ))
        }
    }

    /// Whether window `label` may call the app's own commands: some capability names it, or the app declares none.
    /// A window opened on someone else's page is left out of them so that page cannot reach the backend.
    pub fn covers(&self, label: &str) -> bool {
        self.capabilities.is_empty() || self.capabilities.iter().any(|c| c.windows.iter().any(|w| glob(w, label)))
    }

    /// The scope window `label` has for `plugin`, whatever commands it may run.
    pub fn scope(&self, label: &str, plugin: &str) -> Scope {
        self.walk(label, plugin, "").2
    }

    fn walk(&self, label: &str, plugin: &str, wanted: &str) -> (bool, bool, Scope) {
        let (mut granted, mut denied, mut scope) = (false, false, Scope::default());
        for capability in self.capabilities.iter().filter(|c| c.windows.iter().any(|w| glob(w, label))) {
            for entry in &capability.permissions {
                let (identifier, allow, deny) = match entry {
                    Entry::Name(id) => (id.as_str(), &[][..], &[][..]),
                    Entry::Scoped { identifier, allow, deny } => (identifier.as_str(), &allow[..], &deny[..]),
                };
                let identifier =
                    identifier.strip_prefix("core:").filter(|rest| rest.contains(':')).unwrap_or(identifier);
                if identifier == "core:default" {
                    granted |= CORE.contains(&plugin) && !restricted(plugin, wanted);
                    continue;
                }
                let Some((owner, name)) = identifier.split_once(':') else { continue };
                // The opener plugin's calls are answered by `shell.open`.
                if owner == "opener" && plugin == "shell" {
                    granted |= wanted == "open" && matches!(name, "default" | "allow-open-url" | "allow-open-path");
                    continue;
                }
                if owner != plugin {
                    continue;
                }
                scope.allow.extend(allow.iter().cloned());
                scope.deny.extend(deny.iter().cloned());
                let set = self.sets.get(plugin).and_then(|s| s.get(name));
                match (name, set) {
                    (_, Some(commands)) => granted |= commands.iter().any(|c| kebab(c) == wanted),
                    ("default", None) => granted = true,
                    (name, None) if name.strip_prefix("allow-") == Some(wanted) => granted = true,
                    (name, None) if name.strip_prefix("deny-") == Some(wanted) => denied = true,
                    _ => {}
                }
            }
        }
        (granted, denied, scope)
    }

    /// Whether any capability names `name` (such as `extensions:default`) for window `label`.
    pub fn names(&self, label: &str, name: &str) -> bool {
        self.capabilities.iter().filter(|c| c.windows.iter().any(|w| glob(w, label))).flat_map(|c| &c.permissions).any(
            |e| match e {
                Entry::Name(id) | Entry::Scoped { identifier: id, .. } => id == name,
            },
        )
    }
}

/// The folders scope variables stand for.
pub fn variable(name: &str, data: &Path) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let user = |sub: &str, xdg: &str| -> Option<PathBuf> {
        std::env::var_os(xdg).map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(sub)))
    };
    Some(match name {
        "APPDATA" | "APPCONFIG" | "APPLOCALDATA" | "APPCACHE" | "APPLOG" => data.to_path_buf(),
        "HOME" => home?,
        "DESKTOP" => user("Desktop", "XDG_DESKTOP_DIR")?,
        "DOCUMENT" => user("Documents", "XDG_DOCUMENTS_DIR")?,
        "DOWNLOAD" => user("Downloads", "XDG_DOWNLOAD_DIR")?,
        "PICTURE" => user("Pictures", "XDG_PICTURES_DIR")?,
        "AUDIO" => user("Music", "XDG_MUSIC_DIR")?,
        "VIDEO" => user("Videos", "XDG_VIDEOS_DIR")?,
        "TEMP" => std::env::temp_dir(),
        "RESOURCE" | "EXE" => std::env::current_exe().ok()?.parent()?.to_path_buf(),
        _ => return None,
    })
}

/// A scope pattern with its `$VARIABLE` expanded, `/` separated.
fn expand(pattern: &str, data: &Path) -> Option<String> {
    let pattern = pattern.replace('\\', "/");
    let Some(rest) = pattern.strip_prefix('$') else { return Some(pattern) };
    let end = rest.find('/').unwrap_or(rest.len());
    let base = variable(&rest[..end], data)?;
    Some(format!("{}{}", base.to_string_lossy().replace('\\', "/").trim_end_matches('/'), &rest[end..]))
}

fn pattern(entry: &Value) -> Option<&str> {
    entry.as_str().or_else(|| entry.get("path").and_then(Value::as_str))
}

impl Scope {
    /// Whether `path` (absolute, with no `..`) is inside the allowed paths and outside the denied ones.
    pub fn allows_path(&self, path: &Path, data: &Path) -> bool {
        let text = path.to_string_lossy().replace('\\', "/");
        let hit = |entries: &[Value]| {
            entries.iter().filter_map(pattern).filter_map(|p| expand(p, data)).any(|p| {
                // A folder's pattern also covers the folder itself.
                glob(&p, &text) || p.strip_suffix("/**").is_some_and(|folder| glob(folder, &text))
            })
        };
        !hit(&self.deny) && hit(&self.allow)
    }

    /// Entries with a `name` field (the shell's programs, for one): the entry named `name`.
    pub fn named(&self, name: &str) -> Option<&Value> {
        let has = |e: &&Value| e.get("name").and_then(Value::as_str) == Some(name);
        (!self.deny.iter().any(|e| has(&e))).then(|| self.allow.iter().find(has)).flatten()
    }
}
