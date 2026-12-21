//! Listening in Rust to what pages and the backend emit.

use crate::{Manager, Runtime};
use std::sync::{Arc, Mutex};

pub type EventId = u32;

pub struct Event {
    id: EventId,
    payload: String,
}

impl Event {
    pub fn id(&self) -> EventId {
        self.id
    }

    /// The payload as JSON text.
    pub fn payload(&self) -> &str {
        &self.payload
    }
}

pub trait Listener<R: Runtime = crate::Wry>: Manager<R> {
    /// Current limit: one handler runs one event at a time, so it must not emit the event it listens to.
    fn listen(&self, event: impl Into<String>, handler: impl Fn(Event) + Send + 'static) -> EventId {
        let handler = Mutex::new(handler);
        let id = Arc::new(std::sync::OnceLock::new());
        let known = id.clone();
        let registered = self.app_handle().app.listen(&event.into(), move |payload, _| {
            let id = known.get().copied().unwrap_or(0);
            (handler.lock().unwrap_or_else(|e| e.into_inner()))(Event { id, payload: payload.to_string() })
        });
        let _ = id.set(registered);
        registered
    }

    fn listen_any(&self, event: impl Into<String>, handler: impl Fn(Event) + Send + 'static) -> EventId {
        self.listen(event, handler)
    }

    fn once(&self, event: impl Into<String>, handler: impl FnOnce(Event) + Send + 'static) -> EventId {
        let handler = Mutex::new(Some(handler));
        let app = self.app_handle().app.clone();
        self.listen(event, move |event| {
            if let Some(handler) = handler.lock().unwrap_or_else(|e| e.into_inner()).take() {
                app.unlisten(event.id());
                handler(event)
            }
        })
    }

    fn unlisten(&self, id: EventId) {
        self.app_handle().app.unlisten(id)
    }
}

impl<R: Runtime, T: Manager<R>> Listener<R> for T {}
