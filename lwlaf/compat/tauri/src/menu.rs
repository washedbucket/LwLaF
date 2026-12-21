//! Menus built in Rust. They are put up as they are: changing an item means setting the menu again.

use crate::{AppHandle, Manager, Result, Runtime, Wry};
use serde_json::Value;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MenuId(pub String);

impl AsRef<str> for MenuId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for MenuId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for MenuId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

#[derive(Debug, Clone)]
pub struct MenuEvent {
    pub id: MenuId,
}

impl MenuEvent {
    pub fn id(&self) -> &MenuId {
        &self.id
    }
}

pub(crate) type Handler<R> = Arc<dyn Fn(&AppHandle<R>, MenuEvent) + Send + Sync>;

/// Menu clicks, from the window's menu and the tray's alike, as Tauri reports both.
pub(crate) fn listen<R: Runtime>(app: &AppHandle<R>, handler: Handler<R>) {
    for name in ["lwlaf://menu", "lwlaf://tray"] {
        let (handler, handle) = (handler.clone(), app.clone());
        app.app.listen(name, move |payload, _| {
            if name == "lwlaf://tray" && payload["kind"] != "menu" {
                return;
            }
            let Some(id) = payload.get("id").and_then(Value::as_str) else { return };
            let (handler, handle, event) = (handler.clone(), handle.clone(), MenuEvent { id: MenuId(id.to_string()) });
            // Raised on a system thread that the handler's own window calls may need.
            std::thread::spawn(move || handler(&handle, event));
        });
    }
}

pub trait IsMenuItem<R: Runtime = Wry> {
    fn entry(&self) -> lwlaf::MenuItem;
}

fn fresh() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("tauri-item-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

macro_rules! item {
    ($name:ident) => {
        pub struct $name<R: Runtime = Wry> {
            entry: lwlaf::MenuItem,
            runtime: PhantomData<fn() -> R>,
        }

        impl<R: Runtime> $name<R> {
            fn from(entry: lwlaf::MenuItem) -> Self {
                $name { entry, runtime: PhantomData }
            }

            pub fn id(&self) -> MenuId {
                MenuId(self.entry.id.clone())
            }
        }

        impl<R: Runtime> IsMenuItem<R> for $name<R> {
            fn entry(&self) -> lwlaf::MenuItem {
                self.entry.clone()
            }
        }
    };
}

item!(MenuItem);
item!(CheckMenuItem);
item!(PredefinedMenuItem);
item!(Submenu);

fn plain(id: String, text: &str, enabled: bool, accelerator: Option<&str>) -> lwlaf::MenuItem {
    lwlaf::MenuItem {
        enabled: Some(enabled),
        accelerator: accelerator.unwrap_or("").to_string(),
        ..lwlaf::MenuItem::new(&id, text)
    }
}

impl<R: Runtime> MenuItem<R> {
    pub fn new<M: Manager<R>>(
        _: &M,
        text: impl AsRef<str>,
        enabled: bool,
        accelerator: Option<impl AsRef<str>>,
    ) -> Result<Self> {
        Ok(Self::from(plain(fresh(), text.as_ref(), enabled, accelerator.as_ref().map(|a| a.as_ref()))))
    }

    pub fn with_id<M: Manager<R>>(
        _: &M,
        id: impl Into<String>,
        text: impl AsRef<str>,
        enabled: bool,
        accelerator: Option<impl AsRef<str>>,
    ) -> Result<Self> {
        Ok(Self::from(plain(id.into(), text.as_ref(), enabled, accelerator.as_ref().map(|a| a.as_ref()))))
    }
}

impl<R: Runtime> CheckMenuItem<R> {
    pub fn with_id<M: Manager<R>>(
        _: &M,
        id: impl Into<String>,
        text: impl AsRef<str>,
        enabled: bool,
        checked: bool,
        accelerator: Option<impl AsRef<str>>,
    ) -> Result<Self> {
        let entry = plain(id.into(), text.as_ref(), enabled, accelerator.as_ref().map(|a| a.as_ref()));
        Ok(Self::from(lwlaf::MenuItem { checked: Some(checked), ..entry }))
    }
}

impl<R: Runtime> PredefinedMenuItem<R> {
    pub fn separator<M: Manager<R>>(_: &M) -> Result<Self> {
        Ok(Self::from(lwlaf::MenuItem::separator()))
    }

    pub fn quit<M: Manager<R>>(_: &M, text: Option<&str>) -> Result<Self> {
        Ok(Self::from(lwlaf::MenuItem {
            role: "quit".into(),
            ..lwlaf::MenuItem::new(&fresh(), text.unwrap_or("Quit"))
        }))
    }
}

impl<R: Runtime> Submenu<R> {
    pub fn with_items<M: Manager<R>>(
        _: &M,
        text: impl AsRef<str>,
        enabled: bool,
        items: &[&dyn IsMenuItem<R>],
    ) -> Result<Self> {
        let entry = lwlaf::MenuItem::submenu(text.as_ref(), items.iter().map(|i| i.entry()).collect());
        Ok(Self::from(lwlaf::MenuItem { id: fresh(), enabled: Some(enabled), ..entry }))
    }
}

pub struct Menu<R: Runtime = Wry> {
    pub(crate) items: Vec<lwlaf::MenuItem>,
    runtime: PhantomData<fn() -> R>,
}

impl<R: Runtime> Clone for Menu<R> {
    fn clone(&self) -> Self {
        Menu { items: self.items.clone(), runtime: PhantomData }
    }
}

impl<R: Runtime> Menu<R> {
    pub fn new<M: Manager<R>>(app: &M) -> Result<Self> {
        Self::with_items(app, &[])
    }

    pub fn with_items<M: Manager<R>>(_: &M, items: &[&dyn IsMenuItem<R>]) -> Result<Self> {
        Ok(Menu { items: items.iter().map(|i| i.entry()).collect(), runtime: PhantomData })
    }

    pub fn append(&mut self, item: &dyn IsMenuItem<R>) -> Result<()> {
        self.items.push(item.entry());
        Ok(())
    }
}
