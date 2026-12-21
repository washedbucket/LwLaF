//! Plugins written against Tauri's builder run as LwLaF plugins: the page calls `plugin:<name>|<command>`, and a
//! capability grants `<name>:default` or `<name>:allow-<command>`.

use crate::{AppHandle, Runtime, Value, Wry, ipc};
use std::marker::PhantomData;

type Held<'a, C> = &'a dyn Fn(ipc::Command) -> C;
type Setup<R> = Box<dyn FnOnce(&AppHandle<R>, PluginApi<R>) -> Result<(), Box<dyn std::error::Error>> + Send>;
type Configure = Box<dyn FnOnce(lwlaf::Builder) -> lwlaf::Builder>;

/// What a plugin's `setup` is given besides the app.
pub struct PluginApi<R: Runtime>(PhantomData<fn() -> R>);

pub struct Builder<R: Runtime = Wry> {
    name: &'static str,
    commands: Vec<(&'static str, ipc::Command)>,
    scripts: Vec<String>,
    setup: Option<Setup<R>>,
}

impl<R: Runtime> Builder<R> {
    pub fn new(name: &'static str) -> Self {
        Builder { name, commands: Vec::new(), scripts: Vec::new(), setup: None }
    }

    pub fn invoke_handler(mut self, handlers: ipc::Handlers) -> Self {
        self.commands = handlers.0;
        self
    }

    pub fn js_init_script(mut self, script: impl Into<String>) -> Self {
        self.scripts.push(script.into());
        self
    }

    pub fn setup(
        mut self,
        setup: impl FnOnce(&AppHandle<R>, PluginApi<R>) -> Result<(), Box<dyn std::error::Error>> + Send + 'static,
    ) -> Self {
        self.setup = Some(Box::new(setup));
        self
    }

    pub fn build(self) -> TauriPlugin<R> {
        TauriPlugin { parts: Some(self), configure: None }
    }
}

pub struct TauriPlugin<R: Runtime = Wry> {
    parts: Option<Builder<R>>,
    configure: Option<Configure>,
}

impl<R: Runtime> TauriPlugin<R> {
    /// A plugin LwLaF already has built in.
    #[doc(hidden)]
    pub fn built_in() -> Self {
        TauriPlugin { parts: None, configure: None }
    }

    /// A built-in feature the plugin switches on.
    #[doc(hidden)]
    pub fn configure(configure: impl FnOnce(lwlaf::Builder) -> lwlaf::Builder + 'static) -> Self {
        TauriPlugin { parts: None, configure: Some(Box::new(configure)) }
    }

    pub(crate) fn install<C>(self, mut builder: lwlaf::Builder, held: Held<'_, C>) -> lwlaf::Builder
    where
        C: Fn(Value, &lwlaf::App) -> Result<Value, String> + Send + Sync + 'static,
    {
        if let Some(configure) = self.configure {
            builder = configure(builder);
        }
        let Some(parts) = self.parts else { return builder };
        let mut plugin = lwlaf::Plugin::new(parts.name);
        for (name, command) in parts.commands {
            plugin = plugin.command(name, held(command));
        }
        for script in parts.scripts {
            plugin = plugin.js(&script);
        }
        if let Some(setup) = parts.setup {
            plugin = plugin.setup(move |app| {
                if let Err(e) = setup(&AppHandle::new(app.clone()), PluginApi(PhantomData)) {
                    eprintln!("a plugin's setup failed: {e}");
                    std::process::exit(1);
                }
            });
        }
        builder.plugin(plugin)
    }
}
