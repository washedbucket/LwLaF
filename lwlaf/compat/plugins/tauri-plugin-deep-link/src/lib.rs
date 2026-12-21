//! LwLaF has deep links built in, with the schemes from `tauri.conf.json`; Rust reaches them through [`DeepLinkExt`].

use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime, Url};

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}

pub struct DeepLink {
    app: lwlaf::App,
}

pub struct OpenUrlEvent(Vec<Url>);

impl OpenUrlEvent {
    pub fn urls(&self) -> Vec<Url> {
        self.0.clone()
    }
}

fn parse<'a>(links: impl Iterator<Item = &'a str>) -> Vec<Url> {
    links.filter_map(|link| Url::parse(link).ok()).collect()
}

impl DeepLink {
    /// Registers every scheme of the configuration with the system for this user.
    pub fn register_all(&self) -> tauri::Result<()> {
        let manifest = self.app.manifest();
        for scheme in &manifest.deep_links {
            lwlaf::lifecycle::register_scheme(&manifest.id, &manifest.name, scheme).map_err(tauri::Error::from)?;
        }
        Ok(())
    }

    /// The links this run was started with.
    pub fn get_current(&self) -> tauri::Result<Option<Vec<Url>>> {
        let links = lwlaf::lifecycle::links(self.app.args(), &self.app.manifest().deep_links);
        Ok(Some(parse(links.iter().map(String::as_str))).filter(|l| !l.is_empty()))
    }

    pub fn on_open_url(&self, handler: impl Fn(OpenUrlEvent) + Send + Sync + 'static) {
        let handler = std::sync::Arc::new(handler);
        self.app.listen("deep-link://new-url", move |links, _| {
            let event = OpenUrlEvent(parse(links.as_array().into_iter().flatten().filter_map(|l| l.as_str())));
            let handler = handler.clone();
            std::thread::spawn(move || handler(event));
        });
    }
}

pub trait DeepLinkExt<R: Runtime> {
    fn deep_link(&self) -> DeepLink;
}

impl<R: Runtime, M: Manager<R>> DeepLinkExt<R> for M {
    fn deep_link(&self) -> DeepLink {
        DeepLink { app: self.app_handle().lwlaf().clone() }
    }
}
