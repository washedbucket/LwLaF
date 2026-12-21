//! Programs and the system's opener: `open` hands a URL or file to the user's default program; `spawn` and
//! `execute` run a sidecar (a program shipped with the app, named in the manifest's `sidecars`) or a program
//! the window's `shell` scope names (`{name, cmd, args}`). A spawned program's output reaches the app as the
//! `lwlaf://process` event: `{pid, kind: "stdout" | "stderr" | "exit", data | code}`.

use crate::App;
use crate::acl::Scope;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

static CHILDREN: Mutex<Option<HashMap<u32, Child>>> = Mutex::new(None);

/// Opens `target` with the system's default program: a URL (http, https, mailto, tel) or a file path.
pub fn open(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use crate::ffi::win::*;
        let (verb, file) = (wide("open"), wide(target));
        let result = unsafe {
            ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1)
        };
        // ShellExecuteW answers a number above 32 on success.
        if result as usize > 32 { Ok(()) } else { Err(format!("nothing opened {target}")) }
    }
    #[cfg(any(desk_unix, target_os = "macos"))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        Command::new(opener)
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("{opener}: {e}"))
    }
    #[cfg(any(no_desk, phone))]
    Err(format!("opening {target} is not written for this platform"))
}

fn is_link(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    ["https://", "http://", "mailto:", "tel:"].iter().any(|p| lower.starts_with(p))
}

/// A sidecar's program: beside the executable (with or without `.exe`), else unpacked from the app's files
/// into the data folder.
pub fn sidecar(app: &App, name: &str) -> Result<PathBuf, String> {
    if !app.manifest().sidecars.iter().any(|s| s == name) {
        return Err(format!("`{name}` is not one of the app's sidecars"));
    }
    let clean = crate::pack::normalize(name).ok_or("the sidecar's name leaves the app")?;
    let folder = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default();
    let base = clean.rsplit('/').next().unwrap_or(&clean).to_string();
    for candidate in [folder.join(&clean), folder.join(&base), folder.join(format!("{base}.exe"))] {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let bytes = app
        .asset(&clean)
        .or_else(|| app.asset(&format!("{clean}.exe")))
        .ok_or_else(|| format!("the sidecar `{name}` is neither beside the app nor in it"))?;
    let out = app.data_dir().join("sidecars").join(if cfg!(windows) && !base.ends_with(".exe") {
        format!("{base}.exe")
    } else {
        base
    });
    if std::fs::read(&out).ok().as_deref() != Some(&bytes[..]) {
        std::fs::create_dir_all(out.parent().unwrap_or(&out)).map_err(|e| e.to_string())?;
        std::fs::write(&out, &bytes).map_err(|e| e.to_string())?;
        #[cfg(any(desk_unix, target_os = "macos"))]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

/// The program and arguments a call may run: a sidecar, or a program the scope names whose arguments it allows
/// (`args: true` for any, a list for exactly those).
fn program(app: &App, scope: Option<&Scope>, args: &Value) -> Result<(PathBuf, Vec<String>), String> {
    let name = args.get("program").or(args.get("name")).and_then(Value::as_str).ok_or("`program` is missing")?;
    let words: Vec<String> = args
        .get("args")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    if args.get("sidecar").and_then(Value::as_bool).unwrap_or(false)
        || app.manifest().sidecars.iter().any(|s| s == name)
    {
        return Ok((sidecar(app, name)?, words));
    }
    // The backend's own calls (no scope) may run anything.
    let Some(scope) = scope else { return Ok((PathBuf::from(name), words)) };
    let entry = scope.named(name).ok_or_else(|| format!("the shell scope does not name `{name}`"))?;
    let allowed = match entry.get("args") {
        Some(Value::Bool(true)) => true,
        Some(Value::Array(list)) => list.iter().map(Value::as_str).eq(words.iter().map(|w| Some(w.as_str()))),
        _ => words.is_empty(),
    };
    if !allowed {
        return Err(format!("the shell scope does not allow these arguments for `{name}`"));
    }
    Ok((PathBuf::from(entry.get("cmd").and_then(Value::as_str).unwrap_or(name)), words))
}

pub fn spawn(program: PathBuf, words: &[String], cwd: Option<&str>) -> Result<u32, String> {
    let mut command = Command::new(&program);
    command.args(words).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = command.spawn().map_err(|e| format!("{}: {e}", program.display()))?;
    let pid = child.id();
    for (kind, stream) in [
        ("stdout", child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)),
        ("stderr", child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)),
    ] {
        let Some(stream) = stream else { continue };
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stream).lines().map_while(Result::ok) {
                crate::native::emit("lwlaf://process", json!({ "pid": pid, "kind": kind, "data": line }));
            }
        });
    }
    CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(pid, child);
    // The child is polled rather than waited on, so `kill` can still reach it.
    std::thread::spawn(move || {
        loop {
            let status = CHILDREN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
                .and_then(|c| c.get_mut(&pid))
                .map(|c| c.try_wait());
            match status {
                Some(Ok(None)) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Some(Ok(Some(status))) => {
                    CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|c| c.remove(&pid));
                    crate::native::emit(
                        "lwlaf://process",
                        json!({ "pid": pid, "kind": "exit", "code": status.code() }),
                    );
                    break;
                }
                _ => break,
            }
        }
    });
    Ok(pid)
}

/// `lwlaf:shell.*`: open {path}, spawn {program, args, sidecar, cwd}, execute {...}, write {pid, data}, kill {pid}.
pub fn call(app: &App, label: Option<&str>, scope: Option<&Scope>, cmd: &str, args: &Value) -> Result<Value, String> {
    let pid = || args.get("pid").and_then(Value::as_u64).map(|p| p as u32).ok_or("`pid` is missing");
    match cmd {
        "open" => {
            let target = args.get("path").or(args.get("url")).and_then(Value::as_str).ok_or("`path` is missing")?;
            // Links open freely; files only inside the window's file scope.
            if !is_link(target) && label.is_some_and(|l| !app.fs_allowed(l, std::path::Path::new(target))) {
                return Err(format!("{target} is outside the app's file scope"));
            }
            open(target).map(|_| Value::Null)
        }
        "spawn" => {
            let (program, words) = program(app, scope, args)?;
            spawn(program, &words, args.get("cwd").and_then(Value::as_str)).map(Value::from)
        }
        "execute" => {
            let (program, words) = program(app, scope, args)?;
            let mut command = Command::new(&program);
            command.args(&words).stdin(Stdio::null());
            if let Some(cwd) = args.get("cwd").and_then(Value::as_str) {
                command.current_dir(cwd);
            }
            let out = command.output().map_err(|e| format!("{}: {e}", program.display()))?;
            Ok(
                json!({ "code": out.status.code(), "stdout": String::from_utf8_lossy(&out.stdout), "stderr": String::from_utf8_lossy(&out.stderr) }),
            )
        }
        "write" => {
            let pid = pid()?;
            let data = args.get("data").and_then(Value::as_str).ok_or("`data` is missing")?;
            let mut children = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
            let stdin = children
                .as_mut()
                .and_then(|c| c.get_mut(&pid))
                .and_then(|c| c.stdin.as_mut())
                .ok_or("no such running program")?;
            stdin.write_all(data.as_bytes()).map(|_| Value::Null).map_err(|e| e.to_string())
        }
        "kill" => {
            let pid = pid()?;
            let mut children = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
            children
                .as_mut()
                .and_then(|c| c.get_mut(&pid))
                .ok_or("no such running program")?
                .kill()
                .map(|_| Value::Null)
                .map_err(|e| e.to_string())
        }
        _ => Err(format!("there is no command `lwlaf:shell.{cmd}`")),
    }
}

/// Starts this executable again with the same arguments; the caller then exits.
pub fn relaunch() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe).args(std::env::args().skip(1)).spawn().map(|_| ()).map_err(|e| e.to_string())
}
