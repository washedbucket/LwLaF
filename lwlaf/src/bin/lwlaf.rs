//! `lwlaf`, the build tool: makes projects, packs, update mods and installers. Nothing here compiles the runtime:
//! an app ships as a runtime built once per platform with the pack appended.

use lwlaf::pack::{self, Builder, Kind, Layers, Manifest, Pack};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const HELP: &str = "lwlaf new <name>                         a new project
lwlaf build [--version V] [-o file]       dist/<id>-<version>.lwpak from the project
lwlaf release --version V [--from pack]   a new pack and a .lwmod holding what changed since the last one
lwlaf patch <old> <new> [-o file]         a .lwmod that turns one pack into the other
lwlaf bake <base> <mods...> -o <file>     one pack from a base and its mods
lwlaf inspect <pack or executable>        the manifest and files
lwlaf bundle --runtime <exe> [--format exe,tar,deb,nsis,msi,app,dmg,appimage,rpm] [--arch amd64] [--config <json or file>]
                                          installers in dist/: the runtime with the pack appended; nsis, msi,
                                          dmg, appimage and rpm need makensis, wix, hdiutil, appimagetool, rpmbuild
lwlaf keygen                              an update signing key pair (keep the secret; the public key goes in
                                          the manifest's updater.pubkey)
lwlaf sign <file> --key <secret or file>  <file>.sig beside a .lwpak or .lwmod, for signed updates
A Tauri project needs no lwlaf.json: tauri.conf.json (here or in src-tauri/) and capabilities/ are read, and
packages go to lwlaf-dist/.
lwlaf cargo <cargo arguments>             cargo on an unchanged Tauri app, with LwLaF standing in for tauri,
                                          tauri-build and the common plugins; rewrites the app's Cargo.lock
lwlaf mcp                                 these as a Model Context Protocol server on standard input and output";

/// `lwlaf.json`: the manifest's fields, and the folder the frontend is in.
#[derive(Serialize, Deserialize)]
struct Project {
    #[serde(flatten)]
    manifest: Manifest,
    #[serde(default = "web")]
    web: String,
    /// Installer details and code signing.
    #[serde(default, skip_serializing_if = "is_default")]
    bundle: lwlaf::bundle::Config,
}

fn is_default(config: &lwlaf::bundle::Config) -> bool {
    serde_json::to_value(config).ok() == serde_json::to_value(lwlaf::bundle::Config::default()).ok()
}

fn web() -> String {
    "web".into()
}

type Result<T> = std::result::Result<T, String>;

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&words) {
        eprintln!("lwlaf: {e}");
        std::process::exit(1);
    }
}

/// The value after `flag`, if given.
fn flag(words: &[String], flag: &str) -> Option<String> {
    words.iter().position(|w| w == flag).and_then(|i| words.get(i + 1)).cloned()
}

/// The words that are neither flags nor flag values.
fn plain(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for word in words {
        if skip {
            skip = false;
        } else if word.starts_with('-') {
            skip = true;
        } else {
            out.push(word.clone());
        }
    }
    out
}

fn run(words: &[String]) -> Result<()> {
    let (command, rest) = words.split_first().ok_or(HELP)?;
    let here = Path::new(".");
    match command.as_str() {
        "new" => new(Path::new(plain(rest).first().ok_or("lwlaf new <name>")?)),
        "build" => {
            let (bytes, manifest) = build(here, flag(rest, "--version").as_deref())?;
            let out = flag(rest, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| dist(here).join(format!("{}-{}.lwpak", manifest.id, manifest.version)));
            write(&out, &bytes)
        }
        "release" => release(
            here,
            &flag(rest, "--version").ok_or("--version is needed")?,
            flag(rest, "--from").map(PathBuf::from),
        ),
        "patch" => {
            let files = plain(rest);
            let [old, new] = files.as_slice() else { return Err("lwlaf patch <old> <new> [-o file]".into()) };
            let (old, new) = (Pack::open(Path::new(old)).map_err(fail)?, Pack::open(Path::new(new)).map_err(fail)?);
            let out = flag(rest, "-o").map(PathBuf::from).unwrap_or_else(|| {
                PathBuf::from(format!("{}-{}-to-{}.lwmod", new.manifest.id, old.manifest.version, new.manifest.version))
            });
            write(&out, &pack::diff(&old, &new))
        }
        "bake" => {
            let files = plain(rest);
            let (base, mods) = files.split_first().ok_or("lwlaf bake <base> <mods...> -o <file>")?;
            let mut layers = Layers::new(Pack::open(Path::new(base)).map_err(fail)?);
            for m in mods {
                layers.push(Pack::open(Path::new(m)).map_err(fail)?).map_err(fail)?;
            }
            write(Path::new(&flag(rest, "-o").ok_or("-o is needed")?), &layers.bake())
        }
        "cargo" => cargo(rest),
        "mcp" => mcp(),
        "inspect" => inspect(Path::new(plain(rest).first().ok_or("lwlaf inspect <file>")?)),
        "bundle" => bundle(
            here,
            Path::new(&flag(rest, "--runtime").ok_or("--runtime <exe> is needed")?),
            &flag(rest, "--format").unwrap_or_else(|| "exe".into()),
            &flag(rest, "--arch").unwrap_or_else(|| "amd64".into()),
            flag(rest, "--config").as_deref(),
        ),
        "keygen" => {
            let (secret, public) = lwlaf::update::keygen()?;
            println!(
                "secret key (keep it out of the project): {secret}
public key (updater.pubkey):         {public}"
            );
            Ok(())
        }
        "sign" => {
            let file = PathBuf::from(plain(rest).first().ok_or("lwlaf sign <file> --key <secret or file>")?);
            let key = flag(rest, "--key")
                .or_else(|| std::env::var("LWLAF_SIGNING_KEY").ok())
                .ok_or("--key or LWLAF_SIGNING_KEY is needed")?;
            let key = if Path::new(&key).is_file() { std::fs::read_to_string(&key).map_err(fail)? } else { key };
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            write(&lwlaf::update::signature_path(&file), lwlaf::update::sign(&key, &bytes)?.as_bytes())
        }
        _ => Err(HELP.into()),
    }
}

/// Cargo with the crates in `lwlaf/compat` patched over the ones a Tauri app names, so its files stay as they are.
/// Current limit: the folder is where this tool was built from; set LWLAF_COMPAT when the tool is shipped on its own.
fn cargo(words: &[String]) -> Result<()> {
    let compat = std::env::var_os("LWLAF_COMPAT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("compat"));
    let folder = if Path::new("src-tauri/Cargo.toml").is_file() { "src-tauri" } else { "." };
    let manifest =
        std::fs::read_to_string(Path::new(folder).join("Cargo.toml")).map_err(|e| format!("Cargo.toml: {e}"))?;
    let mut crates: Vec<(String, PathBuf)> =
        ["tauri", "tauri-build", "tauri-plugin"].iter().map(|name| (name.to_string(), compat.join(name))).collect();
    for entry in std::fs::read_dir(compat.join("plugins")).map_err(|e| format!("{}: {e}", compat.display()))?.flatten()
    {
        crates.push((entry.file_name().to_string_lossy().into_owned(), entry.path()));
    }
    // A lock file that pins the real crates would leave the patches unused.
    let lock = std::fs::read_to_string(Path::new(folder).join("Cargo.lock")).unwrap_or_default().replace("\r\n", "\n");
    // Only what the app or its dependencies name: cargo warns about every patch it does not use.
    crates.retain(|(name, _)| manifest.contains(name.as_str()) || lock.contains(&format!("name = \"{name}\"\n")));
    // As `tauri build` does, the frontend is built first.
    if matches!(words.first().map(String::as_str), Some("build" | "b" | "run" | "r")) {
        let root = Path::new(if folder == "src-tauri" { "." } else { ".." });
        if let Some(script) =
            lwlaf::tauri::read(root).and_then(std::result::Result::ok).map(|p| p.before_build).filter(|s| !s.is_empty())
        {
            println!("lwlaf: {script}");
            shell(&script, root)?;
        }
    }
    let patches: Vec<String> = crates
        .iter()
        .flat_map(|(name, path)| {
            [
                "--config".to_string(),
                format!("patch.crates-io.{name}.path='{}'", path.display().to_string().replace('\\', "/")),
            ]
        })
        .collect();
    let run = |args: &[String]| {
        std::process::Command::new("cargo")
            .current_dir(folder)
            .args(&patches)
            .args(args)
            .status()
            .map_err(|e| format!("cargo: {e}"))
    };
    let pinned: Vec<String> = crates
        .iter()
        .filter(|(name, _)| {
            lock.contains(&format!("name = \"{name}\"\nversion"))
                && !lock.contains(&format!("name = \"{name}\"\nversion = \"2.99.0\""))
        })
        .flat_map(|(name, _)| ["-p".to_string(), name.clone()])
        .collect();
    if !pinned.is_empty() {
        let mut args = vec!["update".to_string()];
        args.extend(pinned);
        run(&args)?;
    }
    let status = run(words)?;
    if status.success() { Ok(()) } else { Err(format!("cargo ended with {status}")) }
}

/// Runs a command line from the project's own configuration through the system's shell.
fn shell(script: &str, folder: &Path) -> Result<()> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("cmd");
        // `/S` keeps the script's own quotes as they are written.
        command.raw_arg(format!("/S /C \"{script}\""));
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", script]);
        command
    };
    let status = command.current_dir(folder).status().map_err(|e| format!("{script}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("`{script}` ended with {status}")) }
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

/// A Tauri project's `dist` is usually its frontend, so its packages go elsewhere.
fn dist(root: &Path) -> PathBuf {
    root.join(if !root.join("lwlaf.json").is_file() && lwlaf::tauri::read(root).is_some() {
        "lwlaf-dist"
    } else {
        "dist"
    })
}

/// `lwlaf.json`, with `--config` (JSON, or a file holding it) merged over it as `tauri build --config` does.
fn project(root: &Path, over: Option<&str>) -> Result<Project> {
    let mut file = root.join("lwlaf.json");
    let mut value: serde_json::Value = match lwlaf::tauri::read(root).filter(|_| !file.is_file()) {
        Some(found) => {
            file = root.join("tauri.conf.json");
            let found = found?;
            if !root.join(found.value["web"].as_str().unwrap_or_default()).is_dir() && !found.before_build.is_empty() {
                return Err(format!("the frontend is not built; run `{}` first", found.before_build));
            }
            found.value
        }
        None => {
            let text =
                std::fs::read(&file).map_err(|e| format!("{}: {e} (run this in a project folder)", file.display()))?;
            serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))?
        }
    };
    if let Some(over) = over {
        let text = if over.trim_start().starts_with('{') {
            over.to_string()
        } else {
            std::fs::read_to_string(root.join(over)).map_err(|e| format!("{over}: {e}"))?
        };
        lwlaf::tauri::merge(&mut value, serde_json::from_str(&text).map_err(|e| format!("--config: {e}"))?);
    }
    serde_json::from_value(value).map_err(|e| format!("{}: {e}", file.display()))
}

fn new(folder: &Path) -> Result<()> {
    if folder.exists() {
        return Err(format!("{} already exists", folder.display()));
    }
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "app".into());
    let id: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let manifest = Manifest {
        id: format!("com.example.{id}"),
        name: name.clone(),
        version: "0.1.0".into(),
        entry: "index.html".into(),
        window: pack::Window { title: name.clone(), ..Default::default() },
        ..Default::default()
    };
    let project =
        serde_json::to_string_pretty(&Project { manifest, web: web(), bundle: Default::default() }).map_err(fail)?;
    std::fs::create_dir_all(folder.join("web")).map_err(fail)?;
    std::fs::write(folder.join("lwlaf.json"), project + "\n").map_err(fail)?;
    std::fs::write(folder.join("web/index.html"), format!("<!doctype html>\n<html>\n<head><meta charset=\"utf-8\"><title>{name}</title></head>\n<body>\n<h1 id=\"title\">{name}</h1>\n<script src=\"app.js\"></script>\n</body>\n</html>\n")).map_err(fail)?;
    std::fs::write(folder.join("web/app.js"), "lwlaf.invoke(\"lwlaf:app.info\").then((info) => {\n  document.getElementById(\"title\").textContent = `${info.name} ${info.version}`;\n});\n").map_err(fail)?;
    println!("{}: lwlaf.json and web/ made", folder.display());
    Ok(())
}

fn build(root: &Path, version: Option<&str>) -> Result<(Vec<u8>, Manifest)> {
    pack_project(root, version, project(root, None)?)
}

fn pack_project(root: &Path, version: Option<&str>, mut project: Project) -> Result<(Vec<u8>, Manifest)> {
    if !root.join("lwlaf.json").is_file() {
        for note in lwlaf::tauri::read(root).and_then(Result::ok).into_iter().flat_map(|p| p.notes) {
            eprintln!("lwlaf: tauri.conf.json: {note}");
        }
    }
    if let Some(version) = version {
        project.manifest.version = version.to_string();
    }
    project.manifest.kind = Kind::Base;
    let manifest = project.manifest.clone();
    let mut builder = Builder::new(project.manifest);
    builder.add_dir(&root.join(&project.web), &dist(root)).map_err(|e| format!("{}: {e}", project.web))?;
    if !manifest.entry.is_empty() && !root.join(&project.web).join(&manifest.entry).is_file() {
        return Err(format!("the entry {} is not in {}", manifest.entry, project.web));
    }
    Ok((builder.build(), manifest))
}

fn release(root: &Path, version: &str, from: Option<PathBuf>) -> Result<()> {
    let (bytes, manifest) = build(root, Some(version))?;
    let from = match from {
        Some(from) => Some(from),
        None => newest(&dist(root), &manifest.id, version)?,
    };
    write(&dist(root).join(format!("{}-{version}.lwpak", manifest.id)), &bytes)?;
    if let Some(from) = from {
        let old = Pack::open(&from).map_err(fail)?;
        let new = Pack::from_bytes(bytes).map_err(fail)?;
        write(
            &dist(root).join(format!("{}-{}-to-{version}.lwmod", manifest.id, old.manifest.version)),
            &pack::diff(&old, &new),
        )?;
    }
    Ok(())
}

/// The most recently written pack of this app in `dist`, other than `version`'s.
fn newest(dist: &Path, id: &str, version: &str) -> Result<Option<PathBuf>> {
    let Ok(entries) = std::fs::read_dir(dist) else { return Ok(None) };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|x| x == "lwpak")
                && p.file_name().is_some_and(|n| {
                    n.to_string_lossy().starts_with(&format!("{id}-"))
                        && n.to_string_lossy() != format!("{id}-{version}.lwpak")
                })
        })
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    found.sort();
    Ok(found.pop().map(|(_, p)| p))
}

fn inspect(file: &Path) -> Result<()> {
    let pack = match pack::read_embedded(file).map_err(fail)? {
        Some(pack) => pack,
        None => Pack::open(file).map_err(fail)?,
    };
    let m = &pack.manifest;
    println!("{} {} ({}), {:?}", m.name, m.version, m.id, m.kind);
    if !m.base_version.is_empty() {
        println!("applies to: {}", m.base_version);
    }
    println!("entry: {}  headless: {}  permissions: {:?}", m.entry, m.headless_entry, m.permissions);
    for (path, entry) in &m.files {
        println!("  {path}  {} -> {} bytes", entry.raw_len, entry.len);
    }
    for path in &m.deleted {
        println!("  - {path}");
    }
    pack.verify().map_err(fail)
}

fn bundle(root: &Path, runtime: &Path, formats: &str, arch: &str, over: Option<&str>) -> Result<()> {
    let config = project(root, over)?.bundle;
    let (bytes, manifest) = pack_project(root, None, project(root, over)?)?;
    let runtime = std::fs::read(runtime).map_err(|e| format!("{}: {e}", runtime.display()))?;
    let executable = pack::embed(&runtime, &bytes);
    let name = if config.main_binary_name.is_empty() {
        manifest.id.rsplit('.').next().unwrap_or("app").to_string()
    } else {
        config.main_binary_name.clone()
    };
    if config.has_files() && formats.split(',').any(|f| f.trim() == "exe") {
        return Err("resources do not fit in a single `exe`; pick an installer or `tar`".into());
    }
    for format in formats.split(',').map(str::trim) {
        let out = |extension: &str| dist(root).join(format!("{name}-{}.{extension}", manifest.version));
        match format {
            "exe" => {
                let path = out(if runtime.starts_with(b"MZ") { "exe" } else { "bin" });
                write(&path, &executable)?;
                executable_bit(&path)?;
                lwlaf::bundle::sign(&path, &config)?;
            }
            "tar" | "deb" => {
                let dist = dist(root);
                let input = lwlaf::bundle::Input {
                    name: &name,
                    manifest: &manifest,
                    executable: &executable,
                    config: &config,
                    root,
                    dist: &dist,
                    arch,
                };
                let host = if config.has_files() { input.host_contents()? } else { Vec::new() };
                if format == "tar" {
                    let mut files = vec![(format!("{name}/{name}"), executable.clone(), 0o755)];
                    files.extend(host.into_iter().map(|(file, bytes, mode)| (format!("{name}/{file}"), bytes, mode)));
                    write(&out("tar"), &archive::tar(&files))?;
                } else {
                    write(
                        &out("deb"),
                        &archive::deb(
                            &name,
                            &manifest,
                            arch,
                            &executable,
                            host,
                            &lwlaf::bundle::desktop_mime(&manifest, &config),
                        ),
                    )?;
                }
            }
            "nsis" | "msi" | "app" | "dmg" | "appimage" | "rpm" => {
                let dist = dist(root);
                let input = lwlaf::bundle::Input {
                    name: &name,
                    manifest: &manifest,
                    executable: &executable,
                    config: &config,
                    root,
                    dist: &dist,
                    arch,
                };
                let path = match format {
                    "nsis" => lwlaf::bundle::nsis(&input),
                    "msi" => lwlaf::bundle::msi(&input),
                    "app" => lwlaf::bundle::app(&input),
                    "dmg" => lwlaf::bundle::dmg(&input),
                    "appimage" => lwlaf::bundle::appimage(&input),
                    _ => lwlaf::bundle::rpm(&input),
                }?;
                println!("{}", path.display());
            }
            other => {
                return Err(format!(
                    "the format {other} is not one of exe, tar, deb, nsis, msi, app, dmg, appimage, rpm"
                ));
            }
        }
    }
    Ok(())
}

fn executable_bit(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let _ = path;
    Ok(())
}

/// The tar and Debian package writers, uncompressed (dpkg reads plain `data.tar` and `control.tar`).
mod archive {
    use lwlaf::pack::Manifest;

    /// A ustar archive of (path, bytes, mode).
    pub fn tar(files: &[(String, Vec<u8>, u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut folders: Vec<String> = Vec::new();
        for (path, _, _) in files {
            let mut at = String::new();
            for part in
                path.split('/').collect::<Vec<_>>().split_last().map(|(_, dirs)| dirs.to_vec()).unwrap_or_default()
            {
                at = if at.is_empty() { part.to_string() } else { format!("{at}/{part}") };
                if !folders.contains(&at) {
                    folders.push(at.clone());
                    header(&mut out, &format!("{at}/"), 0, 0o755, b'5');
                }
            }
        }
        for (path, bytes, mode) in files {
            header(&mut out, path, bytes.len(), *mode, b'0');
            out.extend_from_slice(bytes);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    fn header(out: &mut Vec<u8>, path: &str, size: usize, mode: u32, kind: u8) {
        let mut h = [0u8; 512];
        let name = path.as_bytes();
        // Long paths go in the prefix field, split at a slash.
        let (prefix, name) = if name.len() > 100 {
            let cut = path[..155.min(path.len())].rfind('/').unwrap_or(0);
            (&name[..cut], &name[cut + 1..])
        } else {
            (&b""[..], name)
        };
        h[..name.len().min(100)].copy_from_slice(&name[..name.len().min(100)]);
        let octal = |h: &mut [u8; 512], at: usize, width: usize, value: u64| {
            let text = format!("{value:0w$o}", w = width - 1);
            h[at..at + width - 1].copy_from_slice(text.as_bytes());
        };
        octal(&mut h, 100, 8, mode as u64);
        octal(&mut h, 108, 8, 0);
        octal(&mut h, 116, 8, 0);
        octal(&mut h, 124, 12, size as u64);
        octal(&mut h, 136, 12, 0);
        h[156] = kind;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[345..345 + prefix.len().min(155)].copy_from_slice(&prefix[..prefix.len().min(155)]);
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|b| *b as u32).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        out.extend_from_slice(&h);
    }

    /// A Debian package installing the app as /usr/bin/<name> with a desktop entry; with a webview host, the app and
    /// the host live together in /usr/lib/<name> and /usr/bin/<name> starts it.
    pub fn deb(
        name: &str,
        manifest: &Manifest,
        arch: &str,
        executable: &[u8],
        host: Vec<(String, Vec<u8>, u32)>,
        mime: &str,
    ) -> Vec<u8> {
        let control = format!(
            "Package: {name}\nVersion: {}\nArchitecture: {arch}\nMaintainer: {}\nDescription: {}\n",
            manifest.version,
            "unknown <unknown@localhost>",
            if manifest.name.is_empty() { name } else { &manifest.name }
        );
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec=/usr/bin/{name} %u\nCategories=Utility;\n{mime}",
            if manifest.name.is_empty() { name } else { &manifest.name }
        );
        let control = tar(&[("./control".into(), control.into_bytes(), 0o644)]);
        let mut files = vec![(format!("./usr/share/applications/{name}.desktop"), desktop.into_bytes(), 0o644)];
        if host.is_empty() {
            files.push((format!("./usr/bin/{name}"), executable.to_vec(), 0o755));
        } else {
            files.push((format!("./usr/bin/{name}"), lwlaf::bundle::launcher(name).into_bytes(), 0o755));
            files.push((format!("./usr/lib/{name}/{name}"), executable.to_vec(), 0o755));
            files.extend(host.into_iter().map(|(file, bytes, mode)| (format!("./usr/lib/{name}/{file}"), bytes, mode)));
        }
        let data = tar(&files);
        let mut out = b"!<arch>\n".to_vec();
        for (member, bytes) in [("debian-binary", b"2.0\n".to_vec()), ("control.tar", control), ("data.tar", data)] {
            out.extend_from_slice(
                format!("{member:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, "100644", bytes.len()).as_bytes(),
            );
            out.extend_from_slice(&bytes);
            if bytes.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }
}

/// `lwlaf mcp`: the commands above for an agent, each run in a child `lwlaf` so its output is captured. Paths
/// must stay inside the folder the server runs in.
fn mcp() -> Result<()> {
    use extras::mcp::{Tool, capped, inside, serve_stdio};
    use serde_json::{Value, json};
    let folder = std::env::current_dir().map_err(fail)?;
    let tools = [Tool {
        name: "lwlaf",
        description: "Run one lwlaf command and get its output. args is the command line after `lwlaf`, such as \
[\"new\", \"hello\"], [\"build\", \"--version\", \"1.0.0\"], [\"release\", \"--version\", \"1.1.0\"], [\"patch\", \"old.lwpak\", \"new.lwpak\"], \
[\"bake\", \"base.lwpak\", \"a.lwmod\", \"-o\", \"out.lwpak\"], [\"inspect\", \"dist/app-1.0.0.lwpak\"], [\"bundle\", \"--runtime\", \"lwlaf-runtime\", \"--format\", \"tar\"], [\"sign\", \"dist/app.lwmod\"] (the key comes from LWLAF_SIGNING_KEY).",
        schema: json!({ "type": "object", "properties": { "args": { "type": "array", "items": { "type": "string" } }, "folder": { "type": "string", "description": "A project folder inside the server's folder to run in." } }, "required": ["args"] }),
    }];
    serve_stdio("lwlaf", env!("CARGO_PKG_VERSION"), &tools, |_, arguments: &Value| {
        let args: Vec<&str> = arguments
            .get("args")
            .and_then(Value::as_array)
            .ok_or("args must be a list")?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        if !matches!(
            args.first(),
            Some(&("new" | "build" | "release" | "patch" | "bake" | "inspect" | "bundle" | "sign"))
        ) {
            return Err("the command must be one of new, build, release, patch, bake, inspect, bundle, sign".into());
        }
        for word in args.iter().skip(1).filter(|w| !w.starts_with('-')) {
            inside(&folder, word)?;
        }
        let dir = match arguments.get("folder").and_then(Value::as_str) {
            Some(f) => inside(&folder, f)?,
            None => folder.clone(),
        };
        let output = std::process::Command::new(std::env::current_exe().map_err(fail)?)
            .args(&args)
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(fail)?;
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        if output.status.success() { Ok(capped(text, 64 << 10)) } else { Err(capped(text, 64 << 10)) }
    })
    .map_err(fail)
}
