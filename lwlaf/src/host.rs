//! What a backend's commands lean on: the app's managed state, reading arguments by name, turning results into the
//! JSON the frontend gets, and the shared async runtime.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub(crate) type States = HashMap<TypeId, Arc<dyn Any + Send + Sync>>;

/// A borrow of a value handed to [`crate::Builder::manage`].
pub struct State<'a, T>(pub(crate) &'a T);

impl<T> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for State<'_, T> {}

impl<'a, T> State<'a, T> {
    pub fn inner(&self) -> &'a T {
        self.0
    }
}

impl<T> std::ops::Deref for State<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0
    }
}

/// One argument by name; a missing one reads as `null`, so `Option` arguments may be left out.
pub fn arg<T: DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null)).map_err(|e| format!("argument `{key}`: {e}"))
}

pub fn json<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

pub fn reply<T: Serialize, E: std::fmt::Display>(result: Result<T, E>) -> Result<Value, String> {
    result.map_err(|e| e.to_string()).and_then(json)
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the async runtime"))
}

/// Runs an async command to its end on the shared runtime; each call already has its own thread.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    runtime().block_on(future)
}

/// Runs blocking work off the async workers; callable from inside or outside the runtime.
pub fn spawn_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> tokio::task::JoinHandle<T> {
    runtime().spawn_blocking(work)
}

/// Starts a future on the shared runtime.
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(future)
}

pub use tokio::task::JoinHandle;

thread_local! {
    static CALLER: std::cell::RefCell<String> = std::cell::RefCell::new("main".into());
}

/// The label of the window whose call the running command answers; `main` outside a command.
pub fn caller() -> String {
    CALLER.with(|c| c.borrow().clone())
}

pub(crate) fn as_caller<R>(label: &str, run: impl FnOnce() -> R) -> R {
    let before = CALLER.with(|c| c.replace(label.to_string()));
    let result = run();
    CALLER.with(|c| c.replace(before));
    result
}

/// A stream of messages back to the one caller that made it with `new Channel()` in the frontend.
pub struct Channel<T> {
    app: crate::App,
    event: String,
    sends: std::marker::PhantomData<fn(T)>,
}

impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Channel { app: self.app.clone(), event: self.event.clone(), sends: self.sends }
    }
}

impl<T: Serialize> Channel<T> {
    pub fn send(&self, message: T) -> Result<(), String> {
        self.app.emit(&self.event, message);
        Ok(())
    }
}

/// The channel passed as argument `key`.
pub fn channel<T>(app: &crate::App, args: &Value, key: &str) -> Result<Channel<T>, String> {
    let id: String = arg(args, key)?;
    let id = id.strip_prefix("__CHANNEL__:").ok_or_else(|| format!("argument `{key}` is not a channel"))?;
    Ok(Channel { app: app.clone(), event: format!("lwlaf://channel/{id}"), sends: std::marker::PhantomData })
}

/// A call whose argument was bytes: the body and the headers sent with it.
pub struct Request {
    body: Vec<u8>,
    headers: serde_json::Map<String, Value>,
}

impl Request {
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Every header sent with the bytes.
    pub fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
        self.headers.iter().filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(Value::as_str)
    }
}

/// Current limit: bytes cross the JSON bridge as base64; give them a binary path when video frames make that the bottleneck.
pub fn request(args: &Value) -> Result<Request, String> {
    let text = args.get("__raw").and_then(Value::as_str).ok_or("expected binary data")?;
    let body = extras::encoding::base64_decode(text).map_err(|e| e.to_string())?;
    Ok(Request { body, headers: args.get("__headers").and_then(Value::as_object).cloned().unwrap_or_default() })
}

/// Bytes as a command's answer; the frontend gets an `ArrayBuffer`.
pub struct Response(Vec<u8>);

impl Response {
    pub fn new(body: Vec<u8>) -> Response {
        Response(body)
    }
}

impl Serialize for Response {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde_json::json!({ "__raw": extras::encoding::base64(&self.0) }).serialize(serializer)
    }
}
