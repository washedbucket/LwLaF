//! The app's life around its windows: one running instance that later starts hand their arguments to, URL
//! schemes that open the app (deep links), window places kept between runs, and the app's own command line.

use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What a second start sends the first: its arguments and folder.
pub struct Forwarded {
    pub args: Vec<String>,
    pub cwd: String,
}

/// Becomes the app's one instance, or hands `args` to the running one. `Ok(None)` means the arguments went to
/// the instance already running and this process should end; `Ok(Some(listener))` means this is the instance,
/// and later starts arrive through `listener`.
///
/// The running instance listens on 127.0.0.1 and writes its port and a random token to `instance.lock` in the
/// app's data folder, which only the user can read; a start must show the token to be heard.
/// Current limit: two starts in the same few milliseconds can both become instances; take an OS lock (a named mutex,
/// flock) on the lock file if that matters.
pub fn claim(data: &Path, args: &[String]) -> Result<Option<(TcpListener, String)>, String> {
    let lock = data.join("instance.lock");
    if let Ok(text) = std::fs::read_to_string(&lock)
        && let Some((port, token)) = text.trim().split_once(' ')
        && let Ok(mut stream) = TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().map_err(|e| format!("{e}"))?,
            Duration::from_millis(500),
        )
    {
        let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let message = json!({ "token": token, "args": args, "cwd": cwd });
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        if writeln!(stream, "{message}").is_ok() {
            let mut answer = String::new();
            if BufReader::new(stream).read_line(&mut answer).is_ok() && answer.trim() == "ok" {
                return Ok(None);
            }
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut token = [0u8; 16];
    extras::random::fill(&mut token).map_err(|e| format!("{e:?}"))?;
    let token: String = token.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
    std::fs::write(&lock, format!("{port} {token}")).map_err(|e| e.to_string())?;
    Ok(Some((listener, token)))
}

/// Hands each later start to `on`, on a thread of its own.
pub fn listen(listener: TcpListener, token: String, on: impl Fn(Forwarded) + Send + 'static) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            if reader.read_line(&mut line).is_err() || line.len() > 1 << 20 {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if message.get("token").and_then(Value::as_str) != Some(token.as_str()) {
                continue;
            }
            let _ = (&stream).write_all(b"ok\n");
            let args = message
                .get("args")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            let cwd = message.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
            on(Forwarded { args, cwd });
        }
    });
}

/// Whether `scheme` is a valid URL scheme name.
fn valid_scheme(scheme: &str) -> bool {
    scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
}

/// The arguments that are URLs of one of `schemes`.
pub fn links(args: &[String], schemes: &[String]) -> Vec<String> {
    args.iter()
        .filter(|a| schemes.iter().any(|s| a.to_ascii_lowercase().starts_with(&format!("{}:", s.to_ascii_lowercase()))))
        .cloned()
        .collect()
}

/// Makes `scheme://...` open this executable for the user: the registry's classes on Windows and a desktop
/// entry with `xdg-mime` on Linux. On macOS the scheme goes in the bundle's Info.plist (`lwlaf bundle`), which
/// the system reads when the app is installed.
pub fn register_scheme(id: &str, name: &str, scheme: &str) -> Result<(), String> {
    if !valid_scheme(scheme) {
        return Err(format!("`{scheme}` is not a URL scheme"));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy();
    #[cfg(windows)]
    {
        let key = format!("HKCU\\Software\\Classes\\{scheme}");
        let command = format!("\"{exe}\" \"%1\"");
        let steps: [&[&str]; 3] = [
            &["add", &key, "/ve", "/d", &format!("URL:{name}"), "/f"],
            &["add", &key, "/v", "URL Protocol", "/d", "", "/f"],
            &["add", &format!("{key}\\shell\\open\\command"), "/ve", "/d", &command, "/f"],
        ];
        for step in steps {
            crate::native::output("reg", step, None).ok_or("reg.exe could not write the URL scheme")?;
        }
        let _ = id;
        Ok(())
    }
    #[cfg(desk_unix)]
    {
        let home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .ok_or("HOME is not set")?;
        let folder = home.join("applications");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let file =
            format!("{}-{scheme}-handler.desktop", id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "-"));
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{exe}\" %u\nNoDisplay=true\nTerminal=false\nMimeType=x-scheme-handler/{scheme};\n"
        );
        std::fs::write(folder.join(&file), entry).map_err(|e| e.to_string())?;
        crate::native::output("xdg-mime", &["default", &file, &format!("x-scheme-handler/{scheme}")], None)
            .map(|_| ())
            .ok_or_else(|| "xdg-mime could not register the scheme".into())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (id, name, exe);
        Ok(())
    }
    #[cfg(any(no_desk, phone))]
    {
        let _ = (id, name, exe);
        Err("URL schemes are not written for this platform".into())
    }
}

/// Places and sizes of windows kept between runs, in `window-state.json`.
pub mod state {
    use super::*;

    fn file(data: &Path) -> PathBuf {
        data.join("window-state.json")
    }

    pub fn load(data: &Path, label: &str) -> Option<Value> {
        let all: Value = serde_json::from_slice(&std::fs::read(file(data)).ok()?).ok()?;
        all.get(label).cloned()
    }

    pub fn save(data: &Path, label: &str, value: Value) {
        let mut all: Value =
            std::fs::read(file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
        if let Some(map) = all.as_object_mut() {
            map.insert(label.to_string(), value);
        }
        let _ = std::fs::create_dir_all(data);
        let _ = std::fs::write(file(data), all.to_string());
    }
}

/// Reads `words` against the manifest's `cli` description, in Tauri's shape: `{args: {name: {value,
/// occurrences}}, subcommand: {name, matches} | null}`. Flags without a value read as true; values that repeat
/// (`multiple`) come as a list.
pub fn matches(spec: &Value, words: &[String]) -> Result<Value, String> {
    let defs: Vec<&Value> = spec.get("args").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
    let name = |d: &Value| d.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let takes = |d: &Value| d.get("takesValue").and_then(Value::as_bool).unwrap_or(false) || d.get("index").is_some();
    let multiple = |d: &Value| d.get("multiple").and_then(Value::as_bool).unwrap_or(false);
    let mut found: Map<String, Value> = Map::new();
    let mut put = |d: &Value, value: Value| {
        let entry = found.entry(name(d)).or_insert_with(|| json!({ "value": Value::Null, "occurrences": 0 }));
        entry["occurrences"] = json!(entry["occurrences"].as_u64().unwrap_or(0) + 1);
        if multiple(d) {
            let mut list = entry["value"].as_array().cloned().unwrap_or_default();
            list.push(value);
            entry["value"] = Value::from(list);
        } else {
            entry["value"] = value;
        }
    };
    let mut positional: Vec<&Value> = defs.iter().copied().filter(|d| d.get("index").is_some()).collect();
    positional.sort_by_key(|d| d.get("index").and_then(Value::as_u64).unwrap_or(0));
    let mut next_positional = 0;
    let mut subcommand = Value::Null;
    let mut rest = words.iter().enumerate();
    let mut only_values = false;
    while let Some((i, word)) = rest.next() {
        let long = word.strip_prefix("--").filter(|_| !only_values);
        let short = word.strip_prefix('-').filter(|w| !only_values && !w.is_empty() && !w.starts_with('-'));
        if word == "--" && !only_values {
            only_values = true;
        } else if let Some(long) = long {
            let (key, inline) = match long.split_once('=') {
                Some((k, v)) => (k, Some(v.to_string())),
                None => (long, None),
            };
            let def = defs.iter().find(|d| name(d) == key).ok_or_else(|| format!("unknown option --{key}"))?;
            let value = if takes(def) {
                Value::from(
                    inline
                        .or_else(|| rest.next().map(|(_, w)| w.clone()))
                        .ok_or_else(|| format!("--{key} needs a value"))?,
                )
            } else {
                Value::from(true)
            };
            put(def, value);
        } else if let Some(short) = short {
            let chars: Vec<char> = short.chars().collect();
            for (n, c) in chars.iter().enumerate() {
                let def = defs
                    .iter()
                    .find(|d| d.get("short").and_then(Value::as_str).and_then(|s| s.chars().next()) == Some(*c))
                    .ok_or_else(|| format!("unknown option -{c}"))?;
                if takes(def) {
                    let tail: String = chars[n + 1..].iter().collect();
                    let value = if tail.is_empty() {
                        rest.next().map(|(_, w)| w.clone()).ok_or_else(|| format!("-{c} needs a value"))?
                    } else {
                        tail
                    };
                    put(def, Value::from(value));
                    break;
                }
                put(def, Value::from(true));
            }
        } else if let Some(sub) =
            spec.get("subcommands").and_then(|s| s.get(word.as_str())).filter(|_| subcommand.is_null() && !only_values)
        {
            subcommand = json!({ "name": word, "matches": matches(sub, &words[i + 1..])? });
            break;
        } else if let Some(def) = positional.get(next_positional) {
            put(def, Value::from(word.clone()));
            if !multiple(def) {
                next_positional += 1;
            }
        } else {
            return Err(format!("unexpected argument `{word}`"));
        }
    }
    for def in &defs {
        found.entry(name(def)).or_insert_with(
            || json!({ "value": if takes(def) { Value::Null } else { Value::from(false) }, "occurrences": 0 }),
        );
    }
    Ok(json!({ "args": found, "subcommand": subcommand }))
}
