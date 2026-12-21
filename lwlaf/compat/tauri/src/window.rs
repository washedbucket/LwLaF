//! Window events: a close that can be held back, a resize, a window gone.

use crate::{AppHandle, Manager, Window};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, Default)]
pub struct PhysicalSize<T> {
    pub width: T,
    pub height: T,
}

/// A colour as red, green, blue and alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

/// A window material (Mica, Acrylic, vibrancy). LwLaF's windows are drawn by the app and have no material behind
/// them, so these are accepted and do nothing.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Mica,
    MicaDark,
    MicaLight,
    Tabbed,
    TabbedDark,
    TabbedLight,
    Acrylic,
    Blur,
    Mica_,
}

#[derive(Debug, Clone, Default)]
pub struct Effects {
    pub effects: Vec<Effect>,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Default)]
pub struct EffectsBuilder(Effects);

impl EffectsBuilder {
    pub fn new() -> Self {
        EffectsBuilder::default()
    }

    pub fn effect(mut self, effect: Effect) -> Self {
        self.0.effects.push(effect);
        self
    }

    pub fn effects(mut self, effects: impl IntoIterator<Item = Effect>) -> Self {
        self.0.effects.extend(effects);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.0.color = Some(color);
        self
    }

    pub fn build(self) -> Effects {
        self.0
    }
}

#[derive(Debug, Clone, Default)]
pub struct CloseRequestApi(Arc<AtomicBool>);

impl CloseRequestApi {
    pub fn prevent_close(&self) {
        self.0.store(true, Ordering::SeqCst)
    }
}

#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum WindowEvent {
    CloseRequested { api: CloseRequestApi },
    Destroyed,
    Resized(PhysicalSize<u32>),
}

type Handler = Arc<dyn Fn(&Window, &WindowEvent) + Send + Sync>;

/// Handlers for every window (`None`) or one.
static WATCHED: Mutex<Vec<(Option<String>, Handler)>> = Mutex::new(Vec::new());

impl<R: crate::Runtime> crate::WebviewWindow<R> {
    /// Accepted and ignored: see [`Effect`].
    pub fn set_effects<E: Into<Option<Effects>>>(&self, _effects: E) -> crate::Result<()> {
        Ok(())
    }

    /// The page's background behind its own. A transparent colour is ignored: a window is transparent only when it
    /// was made so (`transparent(true)`).
    pub fn set_background_color(&self, color: Option<Color>) -> crate::Result<()> {
        match color {
            Some(Color(r, g, b, a)) if a > 0 => {
                self.op("setBackgroundColor", serde_json::json!({ "color": [r, g, b, a] })).map(drop)
            }
            _ => Ok(()),
        }
    }
}

pub(crate) fn watch(label: Option<String>, handler: Handler) {
    WATCHED.lock().unwrap_or_else(|e| e.into_inner()).push((label, handler));
}

fn tell(app: &AppHandle, label: &str, event: &WindowEvent) {
    let handlers: Vec<Handler> = WATCHED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(l, _)| l.as_deref().is_none_or(|l| l == label))
        .map(|(_, h)| h.clone())
        .collect();
    let window = app.window(label);
    for handler in handlers {
        handler(&window, event);
    }
}

pub(crate) fn close_requested(app: &lwlaf::App, label: &str) -> bool {
    let api = CloseRequestApi::default();
    tell(&AppHandle::new(app.clone()), label, &WindowEvent::CloseRequested { api: api.clone() });
    api.0.load(Ordering::SeqCst)
}

pub(crate) fn listen(app: &AppHandle) {
    for name in ["tauri://resize", "tauri://destroyed"] {
        let handle = app.app_handle().clone();
        app.app.listen(name, move |payload, _| {
            let Some(label) = payload.get("label").and_then(Value::as_str).map(str::to_string) else { return };
            let size = |key: &str| payload.get(key).and_then(Value::as_f64).unwrap_or(0.0) as u32;
            let event = if name == "tauri://resize" {
                WindowEvent::Resized(PhysicalSize { width: size("width"), height: size("height") })
            } else {
                WindowEvent::Destroyed
            };
            // These are raised on the window loop, which a handler may need to answer it.
            let handle = handle.clone();
            std::thread::spawn(move || tell(&handle, &label, &event));
        });
    }
}
