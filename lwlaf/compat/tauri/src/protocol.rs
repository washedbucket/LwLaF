//! The app's own URI schemes, answered from Rust.

use crate::{AppHandle, Runtime, Wry, http};
use std::borrow::Cow;

/// Which app and webview a request came from.
pub struct UriSchemeContext<'a, R: Runtime = Wry> {
    pub(crate) app: &'a AppHandle<R>,
    pub(crate) label: &'a str,
}

impl<'a, R: Runtime> UriSchemeContext<'a, R> {
    pub fn app_handle(&self) -> &'a AppHandle<R> {
        self.app
    }

    /// Empty for a request no window made (a worker), so a check against a label refuses it.
    pub fn webview_label(&self) -> &'a str {
        self.label
    }
}

/// Where an asynchronous handler sends its answer, from any thread.
pub struct UriSchemeResponder(pub(crate) lwlaf::Responder);

impl UriSchemeResponder {
    pub fn respond<T: Into<Cow<'static, [u8]>>>(self, response: http::Response<T>) {
        self.0.respond(response.into_lwlaf())
    }
}

pub(crate) type Handler = Box<dyn Fn(UriSchemeContext<'_>, http::Request<Vec<u8>>, UriSchemeResponder) + Send + Sync>;
