//! This file is the window of LwLaF on iOS and Android. A phone has one screen, so the "window" is the whole app view that the app's Nrl or UIKit/NativeActivity glue hands over with [`set_surface`]: the web view is added inside it and fills it. The type has the methods the window loop uses on a desktop `nrl::platform::Native`, and the ones a phone cannot do (frames, moving, resizing, dragging) do nothing.
//!
//! - `set_surface(parent, width, height, scale)`: the app view (a `UIView` on iOS, the `ANativeActivity` on Android), its size in pixels and the screen scale. Call it before `run`, and again when the screen turns.
//! - `parent()`: the app view, used as the window's native handle.
//! - `Window`: `open`, `events`, `scale` and the no-op window methods.

use nrl::ui::Event;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Copy, Default)]
struct Surface {
    parent: usize,
    width: u32,
    height: u32,
    scale: f32,
}

static SURFACE: Mutex<Surface> = Mutex::new(Surface { parent: 0, width: 0, height: 0, scale: 1.0 });

pub fn set_surface(parent: usize, width: u32, height: u32, scale: f32) {
    *SURFACE.lock().unwrap_or_else(|e| e.into_inner()) = Surface { parent, width, height, scale: scale.max(0.5) };
}

pub fn parent() -> usize {
    SURFACE.lock().unwrap_or_else(|e| e.into_inner()).parent
}

pub fn size() -> (u32, u32) {
    let s = *SURFACE.lock().unwrap_or_else(|e| e.into_inner());
    (s.width.max(1), s.height.max(1))
}

pub struct Window {
    sent: (u32, u32),
}

impl Window {
    pub fn open(_title: &str, _width: u32, _height: u32) -> Result<Window, String> {
        if parent() == 0 {
            return Err("the app view is not set; call lwlaf::mobile::set_surface first".to_string());
        }
        Ok(Window { sent: (0, 0) })
    }

    /// Reports the surface size when it changes, and waits a frame otherwise.
    pub fn events(&mut self, _block: bool) -> Option<Vec<Event>> {
        let now = size();
        if now != self.sent {
            self.sent = now;
            return Some(vec![Event::Resize(now.0 as f32, now.1 as f32)]);
        }
        std::thread::sleep(Duration::from_millis(8));
        Some(Vec::new())
    }

    pub fn scale(&mut self) -> f32 {
        SURFACE.lock().unwrap_or_else(|e| e.into_inner()).scale
    }

    pub fn present_rect(&mut self, _bgra: &mut [u8], _width: u32, _height: u32, _rect: (u32, u32, u32, u32)) {}

    pub fn set_title(&mut self, _title: &str) {}

    pub fn set_decorations(&mut self, _on: bool) {}

    pub fn set_fullscreen(&mut self, _on: bool) {}

    pub fn set_min_size(&mut self, _min: Option<(u32, u32)>) -> bool {
        false
    }

    pub fn set_resizable(&mut self, _on: bool) -> bool {
        false
    }

    pub fn set_transparent(&mut self, _on: bool) -> bool {
        false
    }

    pub fn start_drag(&mut self) {}
}
