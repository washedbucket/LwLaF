//! LwLaF's updater is built in (`updater.endpoints` and `updater.pubkey` of the manifest); the plugin only makes it
//! the built-in one. Tauri's own interface is here too, over the same update files: `app.updater_builder()` with
//! a public key and endpoints, `check()`, `Update::download` and `Update::install`.
//!
//! Tauri's update JSON is read as it is (`version`, `notes`, `pub_date`, `platforms.<target>-<arch>.{url,signature}`,
//! 204 for none). The signature is LwLaF's: Ed25519 with a key `lwlaf keygen` made, not Tauri's minisign one, so an
//! update signed the Tauri way is refused. Current limit: the requests block a thread of the runtime while they run.

use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime, Url};

#[derive(Default)]
pub struct Builder;

impl Builder {
    pub fn new() -> Builder {
        Builder
    }

    pub fn build<R: Runtime>(self) -> TauriPlugin<R> {
        TauriPlugin::built_in()
    }
}

#[derive(Debug)]
pub struct Error(String);

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(e: String) -> Error {
        Error(e)
    }
}

/// What `updater_builder` and `updater` are called on: the app, its handle, a window.
pub trait UpdaterExt<R: Runtime> {
    fn updater_builder(&self) -> UpdaterBuilder;

    /// An updater with the manifest's key and endpoints.
    fn updater(&self) -> Result<Updater>;
}

impl<R: Runtime, T: Manager<R>> UpdaterExt<R> for T {
    fn updater_builder(&self) -> UpdaterBuilder {
        let app = self.app_handle().lwlaf().clone();
        let updater = &app.manifest().updater;
        UpdaterBuilder {
            pubkey: updater.pubkey.clone(),
            endpoints: updater.endpoints.iter().filter_map(|e| Url::parse(e).ok()).collect(),
            target: None,
            version: app.manifest().version.clone(),
            app,
        }
    }

    fn updater(&self) -> Result<Updater> {
        self.updater_builder().build()
    }
}

pub struct UpdaterBuilder {
    app: lwlaf::App,
    pubkey: String,
    endpoints: Vec<Url>,
    target: Option<String>,
    version: String,
}

impl UpdaterBuilder {
    pub fn pubkey(mut self, pubkey: impl Into<String>) -> Self {
        self.pubkey = pubkey.into();
        self
    }

    /// Endpoints may hold `{{current_version}}`, `{{target}}` and `{{arch}}`.
    pub fn endpoints(mut self, endpoints: Vec<Url>) -> Result<Self> {
        if let Some(bad) = endpoints.iter().find(|e| e.scheme() != "https" && !is_local(e)) {
            return Err(Error(format!("the update address {bad} has to use https")));
        }
        self.endpoints = endpoints;
        Ok(self)
    }

    pub fn target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    pub fn current_version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    pub fn build(self) -> Result<Updater> {
        if self.endpoints.is_empty() || self.pubkey.is_empty() {
            return Err(Error("the updater needs endpoints and a public key".into()));
        }
        Ok(Updater { inner: self })
    }
}

fn is_local(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

pub struct Updater {
    inner: UpdaterBuilder,
}

/// The largest update file taken.
const MAX_UPDATE: usize = 512 << 20;

impl Updater {
    /// Asks the endpoints for a newer version.
    pub async fn check(&self) -> Result<Option<Update>> {
        let this = &self.inner;
        let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        let target = this.target.clone().unwrap_or_else(|| lwlaf::update::target().to_string());
        let mut last = String::new();
        for endpoint in &this.endpoints {
            let url = endpoint
                .as_str()
                .replace("%7B%7Bcurrent_version%7D%7D", &this.version)
                .replace("%7B%7Btarget%7D%7D", &target)
                .replace("%7B%7Barch%7D%7D", arch)
                .replace("{{current_version}}", &this.version)
                .replace("{{target}}", &target)
                .replace("{{arch}}", arch);
            let body = match lwlaf::app::http("GET", &url, &[], None, 1 << 20) {
                Ok((200, _, body)) => body,
                Ok((204, _, _)) => return Ok(None),
                Ok((status, _, _)) => {
                    last = format!("{url} answered {status}");
                    continue;
                }
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let info: Value = serde_json::from_slice(&body).map_err(|e| Error(format!("{url}: {e}")))?;
            let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
            let version = text(&info, "version").unwrap_or_default().trim_start_matches('v').to_string();
            if !lwlaf::update::newer(&version, &this.version) {
                return Ok(None);
            }
            let file = info.get("platforms").and_then(|p| p.get(format!("{target}-{arch}"))).unwrap_or(&info);
            let (Some(download), Some(signature)) = (text(file, "url"), text(file, "signature")) else {
                return Err(Error(format!("{url} names no update file for {target}-{arch}")));
            };
            let download_url = Url::parse(&download).map_err(|e| Error(e.to_string()))?;
            return Ok(Some(Update {
                app: this.app.clone(),
                pubkey: this.pubkey.clone(),
                current_version: this.version.clone(),
                version,
                date: text(&info, "pub_date"),
                body: text(&info, "notes"),
                download_url,
                signature,
            }));
        }
        Err(Error(format!("no updater endpoint answered: {last}")))
    }
}

/// A newer version the endpoints named.
#[derive(Clone)]
pub struct Update {
    app: lwlaf::App,
    pubkey: String,
    pub current_version: String,
    pub version: String,
    /// When it was published, as the endpoint wrote it.
    pub date: Option<String>,
    pub body: Option<String>,
    pub download_url: Url,
    pub signature: String,
}

impl Update {
    /// Fetches the update file and checks its signature; `on_chunk` hears (bytes so far, total), `on_finish` the end.
    pub async fn download(
        &self,
        mut on_chunk: impl FnMut(usize, Option<u64>),
        on_finish: impl FnOnce(),
    ) -> Result<Vec<u8>> {
        let (status, _, bytes) = lwlaf::app::http("GET", self.download_url.as_str(), &[], None, MAX_UPDATE)?;
        if status != 200 {
            return Err(Error(format!("{} answered {status}", self.download_url)));
        }
        on_chunk(bytes.len(), Some(bytes.len() as u64));
        on_finish();
        if !lwlaf::update::verify(&self.pubkey, &bytes, &self.signature) {
            return Err(Error("the update's signature does not match the public key".into()));
        }
        Ok(bytes)
    }

    /// Keeps the downloaded file, which the app starts with next (the app restarts itself afterwards).
    pub fn install(&self, bytes: impl AsRef<[u8]>) -> Result<()> {
        lwlaf::update::keep_signed(&self.app, bytes.as_ref().to_vec(), &self.signature, &self.pubkey)
            .map(drop)
            .map_err(Error)
    }

    pub async fn download_and_install(
        &self,
        on_chunk: impl FnMut(usize, Option<u64>),
        on_finish: impl FnOnce(),
    ) -> Result<()> {
        let bytes = self.download(on_chunk, on_finish).await?;
        self.install(bytes)
    }
}
