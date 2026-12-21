//! Packs: an app's files and manifest in one compressed file, layered with mods and appended to a runtime.
//!
//! ```text
//!   base pack (embedded in the executable)  <- mods/10-fix.lwmod  <- mods/20-theme.lwmod
//! ```
//!
//! A pack is `"LWPK" | u8 version | u32 manifest length | manifest JSON | compressed files`. Embedded in an
//! executable it is followed by `u64 pack length | "LWEMBED1"`. Files are compressed with `extras::lz` and
//! checked by SHA-256. Paths are kept relative and without `..`, so a pack cannot name a file outside itself.

use extras::sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

pub const MAGIC: &[u8; 4] = b"LWPK";
pub const FORMAT_VERSION: u8 = 1;
pub const EMBED_MAGIC: &[u8; 8] = b"LWEMBED1";
/// The largest file a pack may hold uncompressed, so a hostile pack cannot claim gigabytes.
pub const MAX_FILE: usize = 1 << 30;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Format(String),
    Version { needed: String, found: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Format(m) => write!(f, "not a valid pack: {m}"),
            Error::Version { needed, found } => write!(f, "the mod needs base version {needed}, found {found}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Base,
    Mod,
}

/// The window lives in the pack, so it can change without a rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub resizable: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub maximized: bool,
    /// Keeps each window's place and size between runs.
    pub remember_state: bool,
}

impl Default for Window {
    fn default() -> Self {
        Window {
            title: "LwLaF".into(),
            width: 1024,
            height: 720,
            min_width: 200,
            min_height: 150,
            resizable: true,
            decorations: true,
            transparent: false,
            maximized: false,
            remember_state: false,
        }
    }
}

/// Where signed updates come from: `endpoints` answer JSON naming the newest version, `pubkey` is the base64
/// Ed25519 key update files are signed with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Updater {
    pub endpoints: Vec<String>,
    pub pubkey: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub offset: u64,
    /// Compressed length.
    pub len: u64,
    pub raw_len: u64,
    /// SHA-256 of the uncompressed bytes, hex.
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    /// The page the window opens; empty for headless apps.
    pub entry: String,
    /// What runs without a window (`--headless`, or when there is no entry).
    pub headless_entry: String,
    /// For mods: the base version they apply to. `*` matches any; `1.2.*` matches a prefix.
    pub base_version: String,
    pub window: Window,
    /// The `Content-Security-Policy` every page of the app is served with; none when empty.
    pub csp: String,
    /// Built-in commands the app may use (`fs`, `env`); nothing is allowed unless listed. The older, flat form of
    /// `capabilities`: each name grants that plugin's default set to every window.
    pub permissions: Vec<String>,
    /// Tauri-style capabilities: `{identifier, windows, permissions}`, where a permission is a name such as
    /// `fs:allow-read-text` or `{identifier, allow, deny}` with scopes ([`crate::acl`]).
    pub capabilities: Vec<serde_json::Value>,
    /// More windows opened at start: `{label, url, title, width, height, x, y}`.
    pub windows: Vec<serde_json::Value>,
    /// A second start hands its arguments to the running app instead.
    pub single_instance: bool,
    /// URL schemes (`myapp` for `myapp://...`) that open the app.
    pub deep_links: Vec<String>,
    /// The app's own command line: `{args: [{name, short, takesValue, multiple, index}], subcommands: {...}}`.
    pub cli: serde_json::Value,
    /// Programs shipped beside the runtime or in the pack that the frontend may start.
    pub sidecars: Vec<String>,
    pub updater: Updater,
    pub files: BTreeMap<String, Entry>,
    /// Files a mod removes from the layers below it.
    pub deleted: Vec<String>,
    /// Free-form settings readable from the frontend and the backend.
    pub config: serde_json::Value,
}

/// `path` relative, with `/` separators, without `.` and `..`; `None` when it would leave the pack.
pub fn normalize(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part if part.contains(':') || part.contains('\0') => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Builds a pack from files in memory or on disk.
#[derive(Debug, Default)]
pub struct Builder {
    pub manifest: Manifest,
    files: BTreeMap<String, Vec<u8>>,
}

impl Builder {
    pub fn new(manifest: Manifest) -> Self {
        Builder { manifest, files: BTreeMap::new() }
    }

    pub fn add(&mut self, path: &str, bytes: Vec<u8>) -> Result<()> {
        let path = normalize(path).ok_or_else(|| Error::Format(format!("the path {path} leaves the pack")))?;
        self.files.insert(path, bytes);
        Ok(())
    }

    pub fn delete(&mut self, path: &str) -> Result<()> {
        let path = normalize(path).ok_or_else(|| Error::Format(format!("the path {path} leaves the pack")))?;
        self.manifest.deleted.push(path);
        Ok(())
    }

    /// Adds every file under `root`, named by its path below `root`. Symbolic links are not followed.
    pub fn add_dir(&mut self, root: &Path, output: &Path) -> Result<()> {
        // The packer's own output may lie inside `root` (`"web": "."`); earlier packages must not go into the next.
        let output = fs::canonicalize(output).ok();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let path = entry.path();
                if kind.is_dir() {
                    if output.is_none() || fs::canonicalize(&path).ok() != output {
                        stack.push(path);
                    }
                } else if kind.is_file() {
                    let relative = path.strip_prefix(root).map_err(|e| Error::Format(e.to_string()))?;
                    self.add(&relative.to_string_lossy(), fs::read(&path)?)?;
                }
            }
        }
        Ok(())
    }

    pub fn build(mut self) -> Vec<u8> {
        let mut blob = Vec::new();
        self.manifest.files.clear();
        for (path, raw) in &self.files {
            let compressed = extras::lz::compress(raw);
            self.manifest.files.insert(
                path.clone(),
                Entry {
                    offset: blob.len() as u64,
                    len: compressed.len() as u64,
                    raw_len: raw.len() as u64,
                    hash: hash(raw),
                },
            );
            blob.extend_from_slice(&compressed);
        }
        let manifest = serde_json::to_vec(&self.manifest).expect("a manifest always serializes");
        let mut out = Vec::with_capacity(9 + manifest.len() + blob.len());
        out.extend_from_slice(MAGIC);
        out.push(FORMAT_VERSION);
        out.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        out.extend_from_slice(&manifest);
        out.extend_from_slice(&blob);
        out
    }
}

/// A read pack. Files are decompressed when asked for and checked against their hash.
#[derive(Debug, Clone)]
pub struct Pack {
    pub manifest: Manifest,
    data: Vec<u8>,
    blob_start: usize,
}

impl Pack {
    pub fn from_bytes(data: Vec<u8>) -> Result<Pack> {
        if data.len() < 9 || &data[..4] != MAGIC {
            return Err(Error::Format("it does not start with LWPK".into()));
        }
        if data[4] != FORMAT_VERSION {
            return Err(Error::Format(format!("format version {} is not supported", data[4])));
        }
        let length = u32::from_le_bytes(data[5..9].try_into().expect("4 bytes")) as usize;
        let end = 9usize
            .checked_add(length)
            .filter(|&e| e <= data.len())
            .ok_or_else(|| Error::Format("the manifest is cut off".into()))?;
        let manifest: Manifest = serde_json::from_slice(&data[9..end]).map_err(|e| Error::Format(e.to_string()))?;
        let blob = data.len() - end;
        for (path, entry) in &manifest.files {
            if normalize(path).as_deref() != Some(path)
                || entry.raw_len as usize > MAX_FILE
                || entry.offset.checked_add(entry.len).is_none_or(|e| e as usize > blob)
            {
                return Err(Error::Format(format!("the entry {path} is not valid")));
            }
        }
        if manifest.deleted.iter().any(|path| normalize(path).as_deref() != Some(path)) {
            return Err(Error::Format("a deleted path is not valid".into()));
        }
        Ok(Pack { manifest, data, blob_start: end })
    }

    pub fn open(path: &Path) -> Result<Pack> {
        Pack::from_bytes(fs::read(path)?)
    }

    pub fn contains(&self, path: &str) -> bool {
        normalize(path).is_some_and(|p| self.manifest.files.contains_key(&p))
    }

    /// A file's bytes; `None` when it is missing or does not match its hash.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let entry = self.manifest.files.get(&normalize(path)?)?;
        let start = self.blob_start + entry.offset as usize;
        let raw = extras::lz::decompress(&self.data[start..start + entry.len as usize], entry.raw_len as usize)?;
        (raw.len() as u64 == entry.raw_len && hash(&raw) == entry.hash).then_some(raw)
    }

    /// Checks every file, for packs from elsewhere.
    pub fn verify(&self) -> Result<()> {
        for path in self.manifest.files.keys() {
            self.read(path).ok_or_else(|| Error::Format(format!("{path} is damaged")))?;
        }
        Ok(())
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.manifest.files.keys()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }
}

/// A stack of packs: the base at the bottom, mods on top.
#[derive(Debug, Clone, Default)]
pub struct Layers {
    layers: Vec<Pack>,
}

pub fn version_matches(pattern: &str, version: &str) -> bool {
    match pattern {
        "" | "*" => true,
        p if p.ends_with('*') => version.starts_with(&p[..p.len() - 1]),
        p => p == version,
    }
}

fn merge(into: &mut serde_json::Value, from: &serde_json::Value) {
    match (into, from) {
        (serde_json::Value::Object(into), serde_json::Value::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key.clone()).or_insert(serde_json::Value::Null), value);
            }
        }
        (into, from) => *into = from.clone(),
    }
}

impl Layers {
    pub fn new(base: Pack) -> Self {
        Layers { layers: vec![base] }
    }

    /// The manifest as the layers add up: each value from the topmost layer that sets it. Permissions come from
    /// the base only, so a mod cannot widen what the app may do.
    pub fn manifest(&self) -> Manifest {
        let mut out = self.layers.first().map(|p| p.manifest.clone()).unwrap_or_default();
        for layer in self.layers.iter().skip(1) {
            let m = &layer.manifest;
            if !m.version.is_empty() {
                out.version = m.version.clone();
            }
            if !m.entry.is_empty() {
                out.entry = m.entry.clone();
            }
            if !m.headless_entry.is_empty() {
                out.headless_entry = m.headless_entry.clone();
            }
            if m.window != Window::default() {
                out.window = m.window.clone();
            }
            if !m.config.is_null() {
                merge(&mut out.config, &m.config);
            }
        }
        out
    }

    pub fn version(&self) -> String {
        self.manifest().version
    }

    /// Puts a mod on top; its `base_version` must match the version so far, and its app id the base's.
    pub fn push(&mut self, layer: Pack) -> Result<()> {
        let current = self.manifest();
        if !layer.manifest.id.is_empty() && layer.manifest.id != current.id {
            return Err(Error::Format(format!("the mod is for {}, not {}", layer.manifest.id, current.id)));
        }
        if !version_matches(&layer.manifest.base_version, &current.version) {
            return Err(Error::Version { needed: layer.manifest.base_version.clone(), found: current.version });
        }
        self.layers.push(layer);
        Ok(())
    }

    /// Puts every `*.lwmod` in `dir` on top, in file name order; returns how each went.
    pub fn push_dir(&mut self, dir: &Path) -> Vec<(String, Result<()>)> {
        let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
        let mut files: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "lwmod"))
            .collect();
        files.sort();
        files
            .into_iter()
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                (name, Pack::open(&path).and_then(|layer| self.push(layer)))
            })
            .collect()
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let path = normalize(path)?;
        for layer in self.layers.iter().rev() {
            if layer.manifest.files.contains_key(&path) {
                return layer.read(&path);
            }
            if layer.manifest.deleted.contains(&path) {
                return None;
            }
        }
        None
    }

    pub fn paths(&self) -> Vec<String> {
        let mut all = BTreeSet::new();
        for layer in &self.layers {
            for gone in &layer.manifest.deleted {
                all.remove(gone);
            }
            all.extend(layer.paths().cloned());
        }
        all.into_iter().collect()
    }

    pub fn count(&self) -> usize {
        self.layers.len()
    }

    /// Flattens the layers into one base pack.
    pub fn bake(&self) -> Vec<u8> {
        let mut manifest = self.manifest();
        manifest.kind = Kind::Base;
        manifest.base_version.clear();
        manifest.deleted.clear();
        let mut builder = Builder::new(manifest);
        for path in self.paths() {
            if let Some(bytes) = self.read(&path) {
                builder.files.insert(path, bytes);
            }
        }
        builder.build()
    }
}

/// A mod that turns `old` into `new`: changed and added files, and the deletions.
pub fn diff(old: &Pack, new: &Pack) -> Vec<u8> {
    let mut manifest = new.manifest.clone();
    manifest.kind = Kind::Mod;
    manifest.base_version = old.manifest.version.clone();
    manifest.deleted = old.paths().filter(|p| !new.manifest.files.contains_key(*p)).cloned().collect();
    if manifest.window == old.manifest.window {
        manifest.window = Window::default();
    }
    let mut builder = Builder::new(manifest);
    for (path, entry) in &new.manifest.files {
        let same = old.manifest.files.get(path).is_some_and(|o| o.hash == entry.hash);
        if let (false, Some(bytes)) = (same, new.read(path)) {
            builder.files.insert(path.clone(), bytes);
        }
    }
    builder.build()
}

/// The runtime with `pack` appended (an older appended pack is replaced).
pub fn embed(executable: &[u8], pack: &[u8]) -> Vec<u8> {
    let executable = strip(executable);
    let mut out = Vec::with_capacity(executable.len() + pack.len() + 16);
    out.extend_from_slice(executable);
    out.extend_from_slice(pack);
    out.extend_from_slice(&(pack.len() as u64).to_le_bytes());
    out.extend_from_slice(EMBED_MAGIC);
    out
}

fn embedded_range(executable: &[u8]) -> Option<(usize, usize)> {
    let n = executable.len();
    if n < 16 || &executable[n - 8..] != EMBED_MAGIC {
        return None;
    }
    let length = u64::from_le_bytes(executable[n - 16..n - 8].try_into().ok()?) as usize;
    Some(((n - 16).checked_sub(length)?, n - 16))
}

/// The executable without an appended pack.
pub fn strip(executable: &[u8]) -> &[u8] {
    embedded_range(executable).map_or(executable, |(start, _)| &executable[..start])
}

/// The pack appended to an executable file, reading only the pack.
pub fn read_embedded(path: &Path) -> Result<Option<Pack>> {
    let mut file = fs::File::open(path)?;
    let size = file.seek(SeekFrom::End(0))?;
    if size < 16 {
        return Ok(None);
    }
    let mut trailer = [0u8; 16];
    file.seek(SeekFrom::End(-16))?;
    file.read_exact(&mut trailer)?;
    if &trailer[8..] != EMBED_MAGIC {
        return Ok(None);
    }
    let length = u64::from_le_bytes(trailer[..8].try_into().expect("8 bytes"));
    if length > size - 16 || length > MAX_FILE as u64 {
        return Err(Error::Format("the appended pack's length is out of range".into()));
    }
    file.seek(SeekFrom::Start(size - 16 - length))?;
    let mut data = vec![0; length as usize];
    file.read_exact(&mut data)?;
    Pack::from_bytes(data).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(version: &str, files: &[(&str, &str)]) -> Pack {
        let mut builder = Builder::new(Manifest {
            id: "test.app".into(),
            version: version.into(),
            entry: "index.html".into(),
            ..Default::default()
        });
        for (path, text) in files {
            builder.add(path, text.as_bytes().to_vec()).unwrap();
        }
        Pack::from_bytes(builder.build()).unwrap()
    }

    #[test]
    fn files_round_trip_and_paths_stay_inside() {
        let p = pack("1.0.0", &[("index.html", "<p>hi</p>"), ("./js/app.js", "1+1")]);
        assert_eq!(p.read("js/app.js").unwrap(), b"1+1");
        assert!(p.verify().is_ok() && p.read("missing").is_none() && p.read("../index.html").is_none());
        assert_eq!(normalize("a\\b/./c"), Some("a/b/c".into()));
        for bad in ["../x", "a/../../x", "C:/x", ""] {
            assert!(normalize(bad).is_none(), "{bad}");
        }
        assert!(Builder::default().add("../etc/passwd", vec![]).is_err());
        // A changed byte in a file is caught by its hash.
        let mut damaged = p.as_bytes().to_vec();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert!(Pack::from_bytes(damaged).unwrap().verify().is_err());
    }

    #[test]
    fn mods_layer_and_bake() {
        let v1 = pack("1.0.0", &[("index.html", "v1"), ("a.css", "a"), ("old.js", "x")]);
        let v2 = pack("1.1.0", &[("index.html", "v2"), ("a.css", "a"), ("new.js", "y")]);
        let update = Pack::from_bytes(diff(&v1, &v2)).unwrap();
        assert_eq!(update.manifest.kind, Kind::Mod);
        assert_eq!(update.paths().cloned().collect::<Vec<_>>(), vec!["index.html", "new.js"]);
        assert_eq!(update.manifest.deleted, vec!["old.js"]);
        let mut layers = Layers::new(v1.clone());
        layers.push(update.clone()).unwrap();
        assert_eq!(layers.version(), "1.1.0");
        assert_eq!(layers.read("index.html").unwrap(), b"v2");
        assert!(layers.read("old.js").is_none());
        // The same mod twice: the base version moved on.
        assert!(layers.push(update).is_err());
        // A mod for another app is refused.
        let mut other = Builder::new(Manifest { id: "other.app".into(), kind: Kind::Mod, ..Default::default() });
        other.add("x", vec![1]).unwrap();
        assert!(layers.push(Pack::from_bytes(other.build()).unwrap()).is_err());
        let baked = Pack::from_bytes(layers.bake()).unwrap();
        assert_eq!(baked.paths().count(), 3);
        assert_eq!(baked.manifest.kind, Kind::Base);
    }

    #[test]
    fn packs_ride_on_executables() {
        let p = pack("1", &[("index.html", "x")]);
        let runtime = b"\x7fELF runtime".to_vec();
        let out = embed(&runtime, p.as_bytes());
        assert_eq!(strip(&out), &runtime[..]);
        assert_eq!(embed(&out, p.as_bytes()).len(), out.len(), "embedding again replaces the old pack");
        let dir = extras::tmp::tempdir().unwrap();
        let file = dir.path().join("app");
        fs::write(&file, &out).unwrap();
        assert_eq!(read_embedded(&file).unwrap().unwrap().read("index.html").unwrap(), b"x");
        fs::write(&file, &runtime).unwrap();
        assert!(read_embedded(&file).unwrap().is_none());
    }
}
