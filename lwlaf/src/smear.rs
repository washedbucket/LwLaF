//! This file is the Smear host of the `lwlaf` crate. A Smear host opens a page in a window, serves local folders under a custom scheme, sets the background colour, and passes input events between the window and the page. It builds on the `sysview` crate for the web view.
//!
//!
//! - `SmearHost`: a builder with `new`, `root`, `scheme` and `background` methods. Each method returns the host so that calls can be chained.
//! - `overlay(host, previous)`: combines a host with the settings of an earlier one.
//! - `host_payload(text)`: reads a message sent from the page.
//! - `Screen`: the window and its web view, with its size and scale.
//! - `bits`, `dom_key`, `code_of`: convert mouse buttons and keys to the values the page expects.
//! - `start`, `tell`, `logical`: start the screen, send a message to the page, and get the size in logical pixels.

use crate::app::{App, Overlay};
use crate::native::Window as Native;
use nrl::font::Font;
use nrl::retained::Tree;
use nrl::ui::{Event, Key, MouseButton};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct SmearHost {
    pub page: PathBuf,
    pub roots: Vec<(String, PathBuf)>,
    pub scheme: String,
    pub background: u32,
}

impl SmearHost {
    pub fn new(page: impl Into<PathBuf>) -> SmearHost {
        SmearHost { page: page.into(), roots: Vec::new(), scheme: "dark".to_string(), background: 0x0d0d0fff }
    }

    pub fn root(mut self, prefix: &str, folder: impl Into<PathBuf>) -> SmearHost {
        self.roots.push((prefix.trim_matches('/').to_string(), folder.into()));
        self
    }

    pub fn scheme(mut self, scheme: &str) -> SmearHost {
        self.scheme = scheme.to_string();
        self
    }

    pub fn background(mut self, rgba: u32) -> SmearHost {
        self.background = rgba;
        self
    }
}

pub(crate) fn overlay(host: SmearHost, previous: Option<Overlay>) -> Overlay {
    Arc::new(move |path, bundled| {
        let bundled = match &previous {
            Some(previous) => previous(path, bundled),
            None => bundled,
        };
        if bundled.is_some() {
            return bundled;
        }
        let path = path.trim_start_matches('/');
        if path == "host.html" {
            return std::fs::read(&host.page).ok();
        }
        for (prefix, folder) in &host.roots {
            let Some(rest) = path.strip_prefix(prefix.as_str()).and_then(|rest| rest.strip_prefix('/')) else {
                continue;
            };
            let relative = Path::new(rest);
            if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
                return None;
            }
            return std::fs::read(folder.join(relative)).ok();
        }
        None
    })
}

pub(crate) fn host_payload(text: &str) -> Option<Value> {
    if !text.contains("smear://host") {
        return None;
    }
    let message: Value = serde_json::from_str(text).ok()?;
    if message.get("event").and_then(Value::as_str) != Some("smear://host") {
        return None;
    }
    message.get("payload").cloned()
}

pub(crate) struct Screen {
    app: App,
    tree: Tree,
    font: Option<Font>,
    ids: HashSet<u64>,
    sent: HashMap<u64, [f32; 6]>,
    dirty: bool,
    client: (u32, u32),
    scale: f32,
    background: u32,
    scheme: String,
    storage_file: PathBuf,
    storage: HashMap<String, String>,
    started: Instant,
    loaded: Option<Instant>,
    initialized: bool,
    ready: bool,
    buttons: u32,
    modifiers: u32,
    listening: Arc<Mutex<HashMap<String, u32>>>,
    buffer: Vec<u8>,
}

fn bits(button: &MouseButton) -> (u32, u32) {
    match button {
        MouseButton::Left => (0, 1),
        MouseButton::Middle => (1, 4),
        MouseButton::Right => (2, 2),
    }
}

fn dom_key(key: &Key) -> Option<(String, String)> {
    let named = |name: &str| Some((name.to_string(), name.to_string()));
    match key {
        Key::Backspace => named("Backspace"),
        Key::Delete => named("Delete"),
        Key::Enter => named("Enter"),
        Key::Left => named("ArrowLeft"),
        Key::Right => named("ArrowRight"),
        Key::Up => named("ArrowUp"),
        Key::Down => named("ArrowDown"),
        Key::Home => named("Home"),
        Key::End => named("End"),
        Key::Tab => named("Tab"),
        Key::Escape => named("Escape"),
        Key::PageUp => named("PageUp"),
        Key::PageDown => named("PageDown"),
        Key::Char(_) => None,
    }
}

fn code_of(text: &str) -> String {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => format!("Key{}", c.to_ascii_uppercase()),
        (Some(c), None) if c.is_ascii_digit() => format!("Digit{c}"),
        (Some(' '), None) => "Space".to_string(),
        _ => String::new(),
    }
}

impl Screen {
    pub(crate) fn new(host: &SmearHost, app: &App, scale: f32, client: (u32, u32)) -> Screen {
        let storage_file = app.data_dir().join("smear-storage.json");
        let storage = std::fs::read_to_string(&storage_file)
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
            .unwrap_or_default();
        let font = nrl::theme::font().map(|font| font.with_system_fallbacks());
        Screen {
            app: app.clone(),
            tree: Tree::new(),
            font,
            ids: HashSet::new(),
            sent: HashMap::new(),
            dirty: true,
            client,
            scale,
            background: host.background,
            scheme: host.scheme.clone(),
            storage_file,
            storage,
            started: Instant::now(),
            loaded: None,
            initialized: false,
            ready: false,
            buttons: 0,
            modifiers: 0,
            listening: Arc::default(),
            buffer: Vec::new(),
        }
    }

    fn logical(&self) -> (f32, f32) {
        (self.client.0 as f32 / self.scale, self.client.1 as f32 / self.scale)
    }

    fn tell(&self, message: Value) {
        self.app.emit_to("main", "smear://native", message);
    }

    pub(crate) fn page_loaded(&mut self) {
        if self.loaded.is_none() {
            self.loaded = Some(Instant::now());
        }
    }

    pub(crate) fn resized(&mut self, width: u32, height: u32, scale: f32) {
        self.client = (width, height);
        self.scale = scale;
        self.dirty = true;
        if self.initialized {
            let (w, h) = self.logical();
            self.tell(json!({ "t": "viewport", "width": w, "height": h, "scheme": self.scheme }));
        }
    }

    fn start(&mut self) {
        if self.initialized || self.client.0 == 0 {
            return;
        }
        self.initialized = true;
        let (w, h) = self.logical();
        self.tell(json!({ "t": "init", "viewport": { "width": w, "height": h }, "scheme": self.scheme, "storage": self.storage }));
    }

    pub(crate) fn message(&mut self, payload: &Value) {
        let Some(kind) = payload.get("t").and_then(Value::as_str) else { return };
        if kind != "ready" && !self.initialized {
            self.initialized = true;
        }
        match kind {
            "ready" => {
                self.ready = true;
                self.start();
            }
            "ops" => {
                let Some(ops) = payload.get("ops").and_then(Value::as_array) else { return };
                for op in ops {
                    match (op.get(0).and_then(Value::as_str), op.get(1).and_then(Value::as_u64)) {
                        (Some("c"), Some(id)) => {
                            self.ids.insert(id);
                        }
                        (Some("r"), Some(id)) => {
                            self.ids.remove(&id);
                            self.sent.remove(&id);
                        }
                        _ => {}
                    }
                }
                if let Ok(text) = serde_json::to_string(ops)
                    && let Err(e) = self.tree.apply_json(&text)
                {
                    eprintln!("[lwlaf] smear: {e}");
                }
                self.dirty = true;
            }
            "invoke" => {
                let (Some(id), Some(cmd)) =
                    (payload.get("id").and_then(Value::as_u64), payload.get("cmd").and_then(Value::as_str))
                else {
                    return;
                };
                let args = payload.get("args").cloned().unwrap_or(Value::Null);
                let (app, cmd) = (self.app.clone(), cmd.to_string());
                std::thread::spawn(move || {
                    let (ok, value) = match app.call_as(Some("main"), &cmd, args) {
                        Ok(value) => (true, value),
                        Err(error) => (false, Value::from(error)),
                    };
                    app.emit_to("main", "smear://native", json!({ "t": "result", "id": id, "ok": ok, "value": value }));
                });
            }
            "listen" => {
                let Some(event) = payload.get("event").and_then(Value::as_str) else { return };
                let mut listening = self.listening.lock().unwrap_or_else(|e| e.into_inner());
                if !listening.contains_key(event) {
                    let name = event.to_string();
                    let id = self.app.listen(event, move |payload, app| {
                        app.emit_to(
                            "main",
                            "smear://native",
                            json!({ "t": "emit", "event": name, "payload": payload }),
                        );
                    });
                    listening.insert(event.to_string(), id);
                }
            }
            "unlisten" => {
                let Some(event) = payload.get("event").and_then(Value::as_str) else { return };
                if let Some(id) = self.listening.lock().unwrap_or_else(|e| e.into_inner()).remove(event) {
                    self.app.unlisten(id);
                }
            }
            "emit" => {
                let Some(event) = payload.get("event").and_then(Value::as_str) else { return };
                self.app.emit(event, payload.get("payload").cloned().unwrap_or(Value::Null));
            }
            "storage" => {
                let Some(key) = payload.get("key").and_then(Value::as_str) else { return };
                match payload.get("value").and_then(Value::as_str) {
                    Some(value) => {
                        self.storage.insert(key.to_string(), value.to_string());
                    }
                    None => {
                        self.storage.remove(key);
                    }
                }
                if let Ok(text) = serde_json::to_string(&self.storage) {
                    let _ = std::fs::write(&self.storage_file, text);
                }
            }
            "error" => eprintln!("[smear] {}", payload.get("message").and_then(Value::as_str).unwrap_or("")),
            _ => {}
        }
    }

    pub(crate) fn input(&mut self, event: &Event) {
        let scale = self.scale;
        let now = self.started.elapsed().as_secs_f64();
        let at = |p: &nrl::geometry::Point| (p.x / scale, p.y / scale);
        match event {
            Event::MouseMove(p) => {
                let (x, y) = at(p);
                self.tree.pointer("move", x, y, 0, self.buttons, now);
            }
            Event::MouseDown(p) => {
                let (x, y) = at(p);
                self.buttons |= 1;
                self.tree.pointer("down", x, y, 0, self.buttons, now);
            }
            Event::MouseUp(p) => {
                let (x, y) = at(p);
                self.buttons &= !1;
                self.tree.pointer("up", x, y, 0, self.buttons, now);
            }
            Event::Button(button, down, p) => {
                let (x, y) = at(p);
                let (index, mask) = bits(button);
                if *down {
                    self.buttons |= mask;
                    self.tree.pointer("down", x, y, index, self.buttons, now);
                } else {
                    self.buttons &= !mask;
                    self.tree.pointer("up", x, y, index, self.buttons, now);
                }
            }
            Event::Scroll(p, lines) => {
                let (x, y) = at(p);
                self.tree.wheel(0.0, lines * 40.0, x, y);
            }
            Event::Modifiers(m) => {
                self.modifiers =
                    (m.shift as u32) | ((m.ctrl as u32) << 1) | ((m.alt as u32) << 2) | ((m.meta as u32) << 3);
                self.tree.set_modifiers(self.modifiers);
            }
            Event::Text(text) => {
                let code = code_of(text);
                self.tree.key(text, &code, false, self.modifiers);
                self.tree.key(text, &code, true, self.modifiers);
            }
            Event::Key(key) => {
                if let Some((name, code)) = dom_key(key) {
                    self.tree.key(&name, &code, false, self.modifiers);
                    self.tree.key(&name, &code, true, self.modifiers);
                }
            }
            _ => return,
        }
        self.dirty = true;
    }

    pub(crate) fn frame(&mut self, native: &mut Native) -> bool {
        let mut worked = false;
        if !self.initialized && (self.ready || self.loaded.is_some_and(|at| at.elapsed() > Duration::from_millis(1500)))
        {
            self.start();
        }
        while let Some(text) = self.tree.next_event() {
            worked = true;
            self.tree.pop_event();
            if let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(&text)
                && let [node, name, args] = &parts[..]
            {
                self.tell(json!({ "t": "event", "node": node, "name": name, "args": args }));
            }
        }
        if !self.dirty || self.client.0 == 0 || self.client.1 == 0 {
            return worked;
        }
        let Some(font) = self.font.clone() else { return worked };
        self.dirty = false;
        let Some(pixmap) = self.tree.render(font, self.logical(), self.scale, Tree::rgba(self.background)) else {
            return worked;
        };
        pixmap.bgra_into(&mut self.buffer);
        let (width, height) = (pixmap.width, pixmap.height);
        native.present_rect(&mut self.buffer, width, height, (0, 0, width, height));
        let mut rects = Vec::new();
        for id in &self.ids {
            if let Some(frame) = self.tree.frame(*id) {
                let scroll = self.tree.scroll(*id).unwrap_or([0.0, 0.0, frame[3], frame[2]]);
                let now = [frame[0], frame[1], frame[2], frame[3], scroll[0], scroll[2].max(frame[3])];
                if self.sent.get(id) != Some(&now) {
                    self.sent.insert(*id, now);
                    rects.push(json!([id, now[0], now[1], now[2], now[3], now[4], now[5]]));
                }
            }
        }
        if !rects.is_empty() {
            self.tell(json!({ "t": "layout", "rects": rects }));
        }
        true
    }
}
