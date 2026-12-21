//! Plugins: a crate bundles commands, event listeners, permission sets and JavaScript, and an app takes it with
//! [`crate::Builder::plugin`]. The frontend calls a plugin's commands as `plugin:<name>|<command>`, the Tauri 2
//! form, and each call needs `<name>:allow-<command>`, `<name>:default` or one of the plugin's sets in the
//! window's capabilities.
//!
//! ```no_run
//! let greeter = lwlaf::Plugin::new("greeter")
//!     .command("hello", |args, _| Ok(lwlaf::json!(format!("Hello, {}!", args["name"].as_str().unwrap_or("you")))))
//!     .permission("default", &["hello"])
//!     .js("window.greeter = { hello: (name) => lwlaf.invoke('plugin:greeter|hello', { name }) };");
//! lwlaf::Builder::new().plugin(greeter).run();
//! ```

use crate::App;
use crate::app::{Command, Listener};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct Plugin {
    pub(crate) name: String,
    pub(crate) commands: HashMap<String, Command>,
    pub(crate) listeners: Vec<(String, Listener)>,
    pub(crate) scripts: Vec<String>,
    pub(crate) sets: HashMap<String, Vec<String>>,
    pub(crate) setup: Option<Box<dyn FnOnce(&App) + Send>>,
}

impl Plugin {
    pub fn new(name: &str) -> Plugin {
        Plugin { name: name.to_string(), ..Default::default() }
    }

    /// A command the frontend calls as `plugin:<name>|<command>`.
    pub fn command(
        mut self,
        name: &str,
        command: impl Fn(Value, &App) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        self.commands.insert(name.to_string(), Arc::new(command));
        self
    }

    pub fn typed_command<A: serde::de::DeserializeOwned, R: serde::Serialize>(
        self,
        name: &str,
        command: impl Fn(A, &App) -> Result<R, String> + Send + Sync + 'static,
    ) -> Self {
        self.command(name, move |value, app| {
            let args = serde_json::from_value(value).map_err(|e| format!("the arguments do not fit: {e}"))?;
            serde_json::to_value(command(args, app)?).map_err(|e| e.to_string())
        })
    }

    /// Hears an event, from the frontend or a native one such as `lwlaf://menu`.
    pub fn on(mut self, event: &str, listener: impl Fn(Value, &App) + Send + Sync + 'static) -> Self {
        self.listeners.push((event.to_string(), Arc::new(listener)));
        self
    }

    /// JavaScript every page runs, after the bridge.
    pub fn js(mut self, script: &str) -> Self {
        self.scripts.push(script.to_string());
        self
    }

    /// A permission set capabilities can name as `<plugin>:<set>`; `default` replaces "every command".
    pub fn permission(mut self, set: &str, commands: &[&str]) -> Self {
        self.sets.insert(set.to_string(), commands.iter().map(|c| c.to_string()).collect());
        self
    }

    /// Runs once the app is ready, before the app's own setup.
    pub fn setup(mut self, setup: impl FnOnce(&App) + Send + 'static) -> Self {
        self.setup = Some(Box::new(setup));
        self
    }
}
