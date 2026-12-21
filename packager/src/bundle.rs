//! Installers for `lwlaf bundle`, beside the plain exe, tar and deb the tool writes itself. Each one stages the
//! files and hands them to the platform's own packager, as Tauri does: NSIS (`makensis`) and WiX (`wix`) on
//! Windows, `hdiutil` for the DMG on macOS (the `.app` itself is written here), `appimagetool` and `rpmbuild` on
//! Linux. Code signing runs when the project's `bundle` names it: `signtool` with a certificate thumbprint,
//! `codesign` with an identity, or any `signCommand` (`%1` is the file).

use crate::pack::Manifest;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// `bundle` in `lwlaf.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// The macOS bundle identifier; the app id when empty.
    pub identifier: String,
    pub publisher: String,
    /// A PNG in the project folder, 256 pixels square or more.
    pub icon: String,
    /// Run on each executable and installer made; `%1` is the file's path.
    pub sign_command: String,
    /// The installed program's name (Tauri's `mainBinaryName`); the id's last part when empty.
    pub main_binary_name: String,
    /// Files shipped beside the program, where the app's resource folder is.
    pub resources: Vec<Resource>,
    /// File types the installed app opens (NSIS, `.app`; Linux packages for those with a `mimeType`).
    pub file_associations: Vec<FileAssociation>,
    pub windows: WindowsConfig,
    pub macos: MacConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowsConfig {
    pub certificate_thumbprint: String,
    pub timestamp_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MacConfig {
    pub signing_identity: String,
    pub entitlements: String,
}

/// `from` is a file or folder in the project (`folder/*` for a folder's contents); `to` is its place beside the program.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Resource {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileAssociation {
    pub ext: Vec<String>,
    pub name: String,
    pub description: String,
    pub mime_type: String,
}

impl Config {
    /// Whether an installer carries files besides the program itself.
    pub fn has_files(&self) -> bool {
        !self.resources.is_empty()
    }

    /// The extensions, without dots; one with other characters is refused, as it goes into registry keys and XML.
    fn extensions(&self) -> Result<Vec<(String, &FileAssociation)>, String> {
        let mut found = Vec::new();
        for association in &self.file_associations {
            for ext in &association.ext {
                let ext = ext.trim_start_matches('.');
                if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric() || "-_+".contains(c)) {
                    return Err(format!("`{ext}` is not a file extension"));
                }
                found.push((ext.to_string(), association));
            }
        }
        Ok(found)
    }
}

/// The `MimeType=` of a desktop entry: the app's URL schemes and the file types it opens; empty when it has neither.
pub fn desktop_mime(manifest: &Manifest, config: &Config) -> String {
    let schemes = manifest.deep_links.iter().map(|s| format!("x-scheme-handler/{s};"));
    let files = config
        .file_associations
        .iter()
        .filter(|a| !a.mime_type.is_empty())
        .map(|a| format!("{};", a.mime_type.replace(['\n', '\r', ';'], "")));
    let all: String = schemes.chain(files).collect();
    if all.is_empty() { all } else { format!("MimeType={all}\n") }
}

/// What every installer needs.
pub struct Input<'a> {
    pub name: &'a str,
    pub manifest: &'a Manifest,
    pub executable: &'a [u8],
    pub config: &'a Config,
    /// The project folder (icons are relative to it).
    pub root: &'a Path,
    pub dist: &'a Path,
    pub arch: &'a str,
}

impl Input<'_> {
    fn title(&self) -> &str {
        if self.manifest.name.is_empty() { self.name } else { &self.manifest.name }
    }

    fn out(&self, extension: &str) -> PathBuf {
        self.dist.join(format!("{}-{}.{extension}", self.name, self.manifest.version))
    }

    fn stage(&self, kind: &str) -> Result<PathBuf, String> {
        let dir = self.dist.join(".stage").join(kind);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    /// The files that go beside the program as (path there, path on disk): the extra folder's and the resources.
    fn host_files(&self) -> Result<Vec<(String, PathBuf)>, String> {
        let mut files = Vec::new();
        for resource in &self.config.resources {
            for (name, from) in self.resource(resource)? {
                // A resource must stay inside the install folder and must not replace the program or the host.
                let inside = !name.is_empty()
                    && !name.contains(':')
                    && name.split('/').all(|part| !matches!(part, "" | "." | ".."));
                if !inside
                    || name == self.name
                    || name == format!("{}.exe", self.name)
                    || files.iter().any(|(n, _)| *n == name)
                {
                    return Err(format!("the resource {} cannot be placed at `{name}`", resource.from));
                }
                files.push((name, from));
            }
        }
        files.sort();
        Ok(files)
    }

    fn resource(&self, resource: &Resource) -> Result<Vec<(String, PathBuf)>, String> {
        // Current limit: the only patterns are a folder's whole contents (`dir/*`, `dir/**/*`); add matching when needed.
        let from = resource.from.trim_end_matches("/**/*").trim_end_matches("/**").trim_end_matches("/*");
        if from.contains('*') {
            return Err(format!("the resource pattern {} is not understood; name a file or a folder", resource.from));
        }
        let path = self.root.join(from);
        let to = resource.to.replace('\\', "/");
        if path.is_dir() {
            let to = to.trim_end_matches('/');
            return Ok(walk(&path)?
                .into_iter()
                .map(|(name, from)| (if to.is_empty() { name } else { format!("{to}/{name}") }, from))
                .collect());
        }
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !path.is_file() {
            return Err(format!("there is no resource {}", path.display()));
        }
        let name = if to.is_empty() || to.ends_with('/') { format!("{to}{file}") } else { to };
        Ok(vec![(name, path)])
    }

    /// The extra files as (path, bytes, Unix mode), for the archives written here.
    pub fn host_contents(&self) -> Result<Vec<(String, Vec<u8>, u32)>, String> {
        self.host_files()?
            .into_iter()
            .map(|(name, path)| {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                #[cfg(unix)]
                let program = {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::metadata(&path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                };
                // Windows keeps no mode bits; Linux programs and libraries are the files without an extension or `.so`.
                #[cfg(not(unix))]
                let program = path.extension().is_none_or(|x| x == "so");
                Ok((name, bytes, if program { 0o755 } else { 0o644 }))
            })
            .collect()
    }

    /// Copies the extra files into `folder`, keeping their permissions.
    fn add_host(&self, folder: &Path) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        for (name, from) in self.host_files()? {
            let to = folder.join(&name);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
            names.push(name);
        }
        Ok(names)
    }

    /// The icon as PNG bytes: the project's, or a plain square so packagers that insist on one are content.
    fn icon(&self) -> Result<Vec<u8>, String> {
        if self.config.icon.is_empty() {
            return Ok(nrl::pixmap::png::encode(256, 256, &[0x3b, 0x6e, 0xf0, 0xff].repeat(256 * 256)));
        }
        let path = self.root.join(&self.config.icon);
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Every file under `root` as (path under it, path on disk).
fn walk(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(relative) = path.strip_prefix(root) {
                files.push((relative.to_string_lossy().replace('\\', "/"), path.clone()));
            }
        }
    }
    files.sort();
    Ok(files)
}

fn run(program: &str, args: &[&str], dir: Option<&Path>) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let out = command.output().map_err(|e| format!("{program} could not start ({e}); is it installed and on PATH?"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn executable_bit(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let _ = path;
    Ok(())
}

/// Signs `file` as the project's `bundle` says; nothing when it names no signing.
pub fn sign(file: &Path, config: &Config) -> Result<(), String> {
    let path = file.to_string_lossy();
    if !config.sign_command.is_empty() {
        let line = config.sign_command.replace("%1", &format!("\"{path}\""));
        return if cfg!(windows) { run("cmd", &["/C", &line], None) } else { run("sh", &["-c", &line], None) };
    }
    let lower = path.to_ascii_lowercase();
    let windows_file = [".exe", ".msi", ".dll"].iter().any(|x| lower.ends_with(x));
    if windows_file && !config.windows.certificate_thumbprint.is_empty() {
        let stamp = if config.windows.timestamp_url.is_empty() {
            "http://timestamp.digicert.com"
        } else {
            &config.windows.timestamp_url
        };
        return run(
            "signtool",
            &[
                "sign",
                "/sha1",
                &config.windows.certificate_thumbprint,
                "/fd",
                "sha256",
                "/td",
                "sha256",
                "/tr",
                stamp,
                &path,
            ],
            None,
        );
    }
    let mac_file = lower.ends_with(".app") || lower.ends_with(".dmg") || !lower.contains('.');
    if mac_file && !config.macos.signing_identity.is_empty() && cfg!(target_os = "macos") {
        let mut args = vec!["--force", "--options", "runtime", "--timestamp", "--sign", &config.macos.signing_identity];
        if !config.macos.entitlements.is_empty() {
            args.extend(["--entitlements", &config.macos.entitlements]);
        }
        args.push(&path);
        return run("codesign", &args, None);
    }
    Ok(())
}

/// A stable GUID from text, for WiX's upgrade code.
fn guid(text: &str) -> String {
    use extras::sha2::{Digest, Sha256};
    let h = Sha256::digest(text.as_bytes());
    let hex: String = h.iter().take(16).map(|b| format!("{b:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A per-user NSIS installer: the app in `%LOCALAPPDATA%\Programs`, a Start menu shortcut and an uninstaller.
pub fn nsis(input: &Input) -> Result<PathBuf, String> {
    let stage = input.stage("nsis")?;
    let exe = format!("{}.exe", input.name);
    write(&stage.join(&exe), input.executable)?;
    sign(&stage.join(&exe), input.config)?;
    let host = input.add_host(&stage.join("host"))?;
    let (mut install_host, mut remove_host) = (String::new(), String::new());
    let mut folders = std::collections::BTreeSet::new();
    for name in &host {
        let name = name.replace('/', "\\");
        let (folder, _) = name.rsplit_once('\\').unwrap_or(("", &name));
        let target = if folder.is_empty() { "$INSTDIR".to_string() } else { format!("$INSTDIR\\{folder}") };
        install_host.push_str(&format!("  SetOutPath \"{target}\"\n  File \"host\\{name}\"\n"));
        remove_host.push_str(&format!("  Delete \"$INSTDIR\\{name}\"\n"));
        if !folder.is_empty() {
            folders.insert(folder.to_string());
        }
    }
    // Deepest first, and only when empty.
    for folder in folders.iter().rev() {
        remove_host.push_str(&format!("  RMDir \"$INSTDIR\\{folder}\"\n"));
    }
    let (mut associate, mut forget) = (String::new(), String::new());
    for (ext, association) in input.config.extensions()? {
        let id = format!("{}.{ext}", input.manifest.id);
        let about = if association.description.is_empty() { &association.name } else { &association.description }
            .replace(['"', '$', '\n', '\r'], "'");
        associate.push_str(&format!("  WriteRegStr HKCU \"Software\\Classes\\.{ext}\" \"\" \"{id}\"\n  WriteRegStr HKCU \"Software\\Classes\\{id}\" \"\" \"{about}\"\n  WriteRegStr HKCU \"Software\\Classes\\{id}\\shell\\open\\command\" \"\" \"$\\\"$INSTDIR\\{exe}$\\\" $\\\"%1$\\\"\"\n"));
        forget.push_str(&format!("  DeleteRegKey HKCU \"Software\\Classes\\{id}\"\n"));
    }
    let out = input.out("setup.exe");
    let (title, version, publisher) =
        (input.title().replace('"', "'"), &input.manifest.version, input.config.publisher.replace('"', "'"));
    let key = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}", input.manifest.id);
    // The uninstall entry of a copy installed by Tauri; the same name as ours only when the id is the title.
    let tauri = if title == input.manifest.id {
        String::from("Software\\Cascade\\NoSuchKey")
    } else {
        format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{title}")
    };
    let script = format!(
        r#"Unicode true
Name "{title}"
OutFile "{out}"
InstallDir "$LOCALAPPDATA\Programs\{title}"
RequestExecutionLevel user
!include "LogicLib.nsh"
!include "FileFunc.nsh"
Var Relaunch
Page directory
Page instfiles
Function .onInit
  ; An update goes where the app already is; copies installed by Tauri recorded their folder under the app's title.
  ReadRegStr $0 HKCU "{key}" "InstallLocation"
  ${{If}} $0 == ""
    ReadRegStr $0 HKCU "{tauri}" "InstallLocation"
  ${{EndIf}}
  ${{If}} $0 != ""
    StrCpy $1 $0 1
    ${{If}} $1 == '"'
      StrCpy $0 $0 -1 1
    ${{EndIf}}
    StrCpy $INSTDIR $0
  ${{EndIf}}
  ; Tauri's updater switches: /P installs without asking, /R starts the app afterwards.
  ${{GetParameters}} $1
  ClearErrors
  ${{GetOptions}} $1 "/P" $2
  ${{IfNot}} ${{Errors}}
    SetSilent silent
    ; The app that started the update is still closing.
    Sleep 2000
  ${{EndIf}}
  ClearErrors
  ${{GetOptions}} $1 "/R" $2
  ${{IfNot}} ${{Errors}}
    StrCpy $Relaunch 1
  ${{EndIf}}
FunctionEnd
Function .onInstSuccess
  ${{If}} $Relaunch == 1
    Exec '"$INSTDIR\{exe}"'
  ${{EndIf}}
FunctionEnd
Section
  SetOutPath "$INSTDIR"
  File "{exe}"
{install_host}  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\{title}.lnk" "$INSTDIR\{exe}"
  WriteRegStr HKCU "{key}" "DisplayName" "{title}"
  WriteRegStr HKCU "{key}" "DisplayVersion" "{version}"
  WriteRegStr HKCU "{key}" "Publisher" "{publisher}"
  WriteRegStr HKCU "{key}" "DisplayIcon" "$INSTDIR\{exe}"
  WriteRegStr HKCU "{key}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "{key}" "InstallLocation" "$INSTDIR"
{associate}  DeleteRegKey HKCU "{tauri}"
SectionEnd
Section "Uninstall"
  Delete "$INSTDIR\{exe}"
{remove_host}  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\{title}.lnk"
{forget}  DeleteRegKey HKCU "{key}"
SectionEnd
"#,
        out = std::path::absolute(&out).map_err(|e| e.to_string())?.display()
    );
    write(&stage.join("installer.nsi"), script.as_bytes())?;
    std::fs::create_dir_all(input.dist).map_err(|e| e.to_string())?;
    run("makensis", &["/V2", "installer.nsi"], Some(&stage))?;
    sign(&out, input.config)?;
    Ok(out)
}

/// A per-user MSI through WiX 4 (`wix build`).
pub fn msi(input: &Input) -> Result<PathBuf, String> {
    if !input.config.file_associations.is_empty() {
        eprintln!("warning: the MSI registers no file associations; the NSIS installer does");
    }
    let stage = input.stage("msi")?;
    let exe = format!("{}.exe", input.name);
    write(&stage.join(&exe), input.executable)?;
    sign(&stage.join(&exe), input.config)?;
    let host: String = input
        .add_host(&stage.join("host"))?
        .iter()
        .map(|name| {
            let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
            let sub = if folder.is_empty() { String::new() } else { format!(" Subdirectory=\"{}\"", xml(&folder.replace('/', "\\"))) };
            let id = guid(&format!("{}:host:{name}", input.manifest.id));
            let key = id.replace(['{', '}', '-'], "");
            format!("          <Component Id=\"H{key}\" Guid=\"{id}\"{sub}><File Id=\"F{key}\" Source=\"host\\{}\" Name=\"{}\" KeyPath=\"yes\" /></Component>\n", xml(&name.replace('/', "\\")), xml(file))
        })
        .collect();
    // MSI versions are three numbers below 256.255.65536.
    let numbers: Vec<u32> =
        input.manifest.version.split(['.', '-', '+']).filter_map(|p| p.parse().ok()).take(3).collect();
    let version =
        format!("{}.{}.{}", numbers.first().unwrap_or(&0), numbers.get(1).unwrap_or(&0), numbers.get(2).unwrap_or(&0));
    let publisher =
        if input.config.publisher.is_empty() { input.title().to_string() } else { input.config.publisher.clone() };
    let wxs = format!(
        r#"<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="{title}" Manufacturer="{publisher}" Version="{version}" UpgradeCode="{upgrade}" Scope="perUser">
    <MajorUpgrade DowngradeErrorMessage="A newer version of {title} is installed." />
    <MediaTemplate EmbedCab="yes" />
    <StandardDirectory Id="LocalAppDataFolder">
      <Directory Id="Programs" Name="Programs">
        <Directory Id="INSTALLFOLDER" Name="{title}">
          <Component Id="App" Guid="{component}">
            <File Id="AppExe" Source="{exe}" KeyPath="yes" />
          </Component>
{host}        </Directory>
      </Directory>
    </StandardDirectory>
    <StandardDirectory Id="ProgramMenuFolder">
      <Component Id="Shortcut" Guid="{shortcut}">
        <Shortcut Id="StartMenu" Name="{title}" Target="[INSTALLFOLDER]{exe}" WorkingDirectory="INSTALLFOLDER" />
        <RegistryValue Root="HKCU" Key="Software\{id}" Name="installed" Type="integer" Value="1" KeyPath="yes" />
      </Component>
    </StandardDirectory>
    <Feature Id="Main">
      <ComponentRef Id="App" />
      <ComponentRef Id="Shortcut" />
{refs}    </Feature>
  </Package>
</Wix>
"#,
        title = xml(input.title()),
        publisher = xml(&publisher),
        upgrade = guid(&format!("{}:upgrade", input.manifest.id)),
        component = guid(&format!("{}:app", input.manifest.id)),
        shortcut = guid(&format!("{}:shortcut", input.manifest.id)),
        id = xml(&input.manifest.id),
        refs = host
            .split("<Component Id=\"")
            .skip(1)
            .filter_map(|c| c.split('"').next())
            .map(|id| format!("      <ComponentRef Id=\"{id}\" />\n"))
            .collect::<String>(),
    );
    write(&stage.join("app.wxs"), wxs.as_bytes())?;
    let out = std::path::absolute(input.out("msi")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(input.dist).map_err(|e| e.to_string())?;
    run(
        "wix",
        &[
            "build",
            "-arch",
            if input.arch == "arm64" { "arm64" } else { "x64" },
            "-o",
            &out.to_string_lossy(),
            "app.wxs",
        ],
        Some(&stage),
    )?;
    sign(&out, input.config)?;
    Ok(out)
}

/// `<Name>.app` in `dir`: the executable, Info.plist (with the deep-link URL schemes) and the icon.
pub fn app_bundle(input: &Input, dir: &Path) -> Result<PathBuf, String> {
    let app = dir.join(format!("{}.app", input.title()));
    let contents = app.join("Contents");
    let exe = contents.join("MacOS").join(input.name);
    write(&exe, input.executable)?;
    executable_bit(&exe)?;
    input.add_host(&contents.join("MacOS"))?;
    write(&contents.join("Resources").join("icon.png"), &input.icon()?)?;
    let identifier = if input.config.identifier.is_empty() { &input.manifest.id } else { &input.config.identifier };
    let schemes: String = input.manifest.deep_links.iter().map(|s| format!("<string>{}</string>", xml(s))).collect();
    let urls = if schemes.is_empty() {
        String::new()
    } else {
        format!(
            "<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLName</key><string>{}</string><key>CFBundleURLSchemes</key><array>{schemes}</array></dict></array>",
            xml(identifier)
        )
    };
    let types: String = input
        .config
        .extensions()?
        .iter()
        .map(|(ext, a)| format!("<dict><key>CFBundleTypeName</key><string>{}</string><key>CFBundleTypeRole</key><string>Viewer</string><key>CFBundleTypeExtensions</key><array><string>{ext}</string></array></dict>", xml(if a.name.is_empty() { ext } else { &a.name })))
        .collect();
    let documents =
        if types.is_empty() { types } else { format!("<key>CFBundleDocumentTypes</key><array>{types}</array>") };
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{title}</string>
<key>CFBundleDisplayName</key><string>{title}</string>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundleExecutable</key><string>{exe}</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
<key>CFBundleVersion</key><string>{version}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSMinimumSystemVersion</key><string>10.13</string>
<key>NSHighResolutionCapable</key><true/>
{urls}
{documents}
</dict></plist>
"#,
        title = xml(input.title()),
        identifier = xml(identifier),
        exe = xml(input.name),
        version = xml(&input.manifest.version),
    );
    write(&contents.join("Info.plist"), plist.as_bytes())?;
    sign(&app, input.config)?;
    Ok(app)
}

/// The `.app` in dist/.
pub fn app(input: &Input) -> Result<PathBuf, String> {
    let app = input.dist.join(format!("{}.app", input.title()));
    let _ = std::fs::remove_dir_all(&app);
    app_bundle(input, input.dist)
}

/// A disk image holding the `.app` and a link to /Applications (macOS only: `hdiutil`).
pub fn dmg(input: &Input) -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err("a DMG is made on macOS (hdiutil); use --format app elsewhere".into());
    }
    let stage = input.stage("dmg")?;
    app_bundle(input, &stage)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", stage.join("Applications")).map_err(|e| e.to_string())?;
    let out = input.out("dmg");
    std::fs::create_dir_all(input.dist).map_err(|e| e.to_string())?;
    run(
        "hdiutil",
        &[
            "create",
            "-volname",
            input.title(),
            "-srcfolder",
            &stage.to_string_lossy(),
            "-ov",
            "-format",
            "UDZO",
            &out.to_string_lossy(),
        ],
        None,
    )?;
    sign(&out, input.config)?;
    Ok(out)
}

/// An AppImage through `appimagetool`.
pub fn appimage(input: &Input) -> Result<PathBuf, String> {
    let stage = input.stage("appimage")?;
    let dir = stage.join("AppDir");
    let bin = dir.join("usr/bin").join(input.name);
    write(&bin, input.executable)?;
    executable_bit(&bin)?;
    input.add_host(&dir.join("usr/bin"))?;
    let run_script =
        format!("#!/bin/sh\nexec \"$(dirname \"$(readlink -f \"$0\")\")/usr/bin/{}\" \"$@\"\n", input.name);
    write(&dir.join("AppRun"), run_script.as_bytes())?;
    executable_bit(&dir.join("AppRun"))?;
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={} %u\nIcon={}\nCategories=Utility;\n{}",
        input.title(),
        input.name,
        input.name,
        desktop_mime(input.manifest, input.config)
    );
    write(&dir.join(format!("{}.desktop", input.name)), desktop.as_bytes())?;
    write(&dir.join(format!("{}.png", input.name)), &input.icon()?)?;
    let out = std::path::absolute(input.out("AppImage")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(input.dist).map_err(|e| e.to_string())?;
    let arch = if input.arch == "arm64" { "aarch64" } else { "x86_64" };
    let status = Command::new("appimagetool")
        .env("ARCH", arch)
        .arg(&dir)
        .arg(&out)
        .output()
        .map_err(|e| format!("appimagetool could not start ({e}); is it installed and on PATH?"))?;
    if !status.status.success() {
        return Err(format!("appimagetool failed:\n{}", String::from_utf8_lossy(&status.stderr)));
    }
    Ok(out)
}

/// /usr/bin/<name> for packages that keep the app beside extra files.
pub fn launcher(name: &str) -> String {
    format!("#!/bin/sh\nexec /usr/lib/{name}/{name} \"$@\"\n")
}

/// An RPM through `rpmbuild`: the app as /usr/bin/<name> with a desktop entry; with extra files, both in /usr/lib/<name>.
pub fn rpm(input: &Input) -> Result<PathBuf, String> {
    let stage = std::path::absolute(input.stage("rpm")?).map_err(|e| e.to_string())?;
    let arch = if input.arch == "arm64" { "aarch64" } else { "x86_64" };
    write(&stage.join("SOURCES").join(input.name), input.executable)?;
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=/usr/bin/{} %u\nCategories=Utility;\n{}",
        input.title(),
        input.name,
        desktop_mime(input.manifest, input.config)
    );
    write(&stage.join("SOURCES").join(format!("{}.desktop", input.name)), desktop.as_bytes())?;
    let version = input.manifest.version.replace('-', "~");
    let name = input.name;
    let (install, files) = if !input.config.has_files() {
        (format!("install -D -m 0755 %{{_sourcedir}}/{name} %{{buildroot}}/usr/bin/{name}"), format!("/usr/bin/{name}"))
    } else {
        input.add_host(&stage.join("SOURCES/host"))?;
        write(&stage.join("SOURCES/launcher"), launcher(name).as_bytes())?;
        (
            format!(
                "mkdir -p %{{buildroot}}/usr/lib/{name}\ncp -a %{{_sourcedir}}/host/. %{{buildroot}}/usr/lib/{name}/\ninstall -m 0755 %{{_sourcedir}}/{name} %{{buildroot}}/usr/lib/{name}/{name}\ninstall -D -m 0755 %{{_sourcedir}}/launcher %{{buildroot}}/usr/bin/{name}"
            ),
            format!("/usr/bin/{name}\n/usr/lib/{name}"),
        )
    };
    let spec = format!(
        "Name: {name}\nVersion: {version}\nRelease: 1\nSummary: {title}\nLicense: Proprietary\nBuildArch: {arch}\nAutoReqProv: no\n\n%description\n{title}\n\n%install\n{install}\ninstall -D -m 0644 %{{_sourcedir}}/{name}.desktop %{{buildroot}}/usr/share/applications/{name}.desktop\n\n%files\n{files}\n/usr/share/applications/{name}.desktop\n",
        name = input.name,
        title = input.title(),
    );
    write(&stage.join("SPECS/app.spec"), spec.as_bytes())?;
    let top = format!("_topdir {}", stage.display());
    run(
        "rpmbuild",
        &[
            "-bb",
            "--define",
            &top,
            "--define",
            "debug_package %{nil}",
            "--target",
            arch,
            &stage.join("SPECS/app.spec").to_string_lossy(),
        ],
        None,
    )?;
    let built = std::fs::read_dir(stage.join("RPMS").join(arch))
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "rpm"))
        .ok_or("rpmbuild made no package")?;
    let out = input.out("rpm");
    std::fs::create_dir_all(input.dist).map_err(|e| e.to_string())?;
    std::fs::copy(&built, &out).map_err(|e| e.to_string())?;
    Ok(out)
}
