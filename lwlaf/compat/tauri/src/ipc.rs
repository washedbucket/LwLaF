//! How a command gets its arguments and answers.

use crate::http::HeaderMap;
use crate::{AppHandle, Runtime, State, WebviewWindow};
use serde::{Deserialize, Serialize};
pub use serde_json::Value;
use std::cell::Cell;

pub use lwlaf::host::Response;

/// One call.
pub struct Invoke<'a> {
    args: &'a Value,
    app: &'a AppHandle,
}

impl<'a> Invoke<'a> {
    pub(crate) fn new(args: &'a Value, app: &'a AppHandle) -> Invoke<'a> {
        Invoke { args, app }
    }
}

pub type Command = for<'a> fn(&Invoke<'a>) -> Result<Value, String>;

/// What `generate_handler!` makes.
pub struct Handlers(pub Vec<(&'static str, Command)>);

/// A command parameter: taken from the frontend's arguments, or handed over by the app.
pub trait CommandArg<'a>: Sized {
    fn from_invoke(invoke: &Invoke<'a>, key: &str) -> Result<Self, String>;
}

impl<'a, D: Deserialize<'a>> CommandArg<'a> for D {
    fn from_invoke(invoke: &Invoke<'a>, key: &str) -> Result<D, String> {
        D::deserialize(invoke.args.get(key).cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("argument `{key}`: {e}"))
    }
}

impl<'a, 'r, T: Send + Sync + 'static> CommandArg<'a> for State<'r, T> {
    fn from_invoke(_: &Invoke<'a>, _: &str) -> Result<Self, String> {
        crate::kept().map(State).ok_or_else(|| format!("no managed state of type {}", std::any::type_name::<T>()))
    }
}

impl<'a, R: Runtime> CommandArg<'a> for AppHandle<R> {
    fn from_invoke(invoke: &Invoke<'a>, _: &str) -> Result<Self, String> {
        Ok(AppHandle::new(invoke.app.app.clone()))
    }
}

impl<'a, R: Runtime> CommandArg<'a> for WebviewWindow<R> {
    fn from_invoke(invoke: &Invoke<'a>, _: &str) -> Result<Self, String> {
        Ok(AppHandle::new(invoke.app.app.clone()).window(&lwlaf::host::caller()))
    }
}

/// What a command that takes the whole call is given: the bytes the page sent, or its arguments.
pub struct Request<'a> {
    body: InvokeBody,
    headers: HeaderMap,
    call: std::marker::PhantomData<&'a ()>,
}

#[derive(Debug)]
pub enum InvokeBody {
    Json(Value),
    Raw(Vec<u8>),
}

impl Request<'_> {
    pub fn body(&self) -> &InvokeBody {
        &self.body
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }
}

impl<'a, 'r> CommandArg<'a> for Request<'r> {
    fn from_invoke(invoke: &Invoke<'a>, _: &str) -> Result<Self, String> {
        let (body, headers) = if invoke.args.get("__raw").is_some() {
            let sent = lwlaf::host::request(invoke.args)?;
            let headers = HeaderMap::from_pairs(sent.headers().map(|(n, v)| (n.to_string(), v.to_string())));
            (InvokeBody::Raw(sent.body().to_vec()), headers)
        } else {
            (InvokeBody::Json(invoke.args.clone()), HeaderMap::default())
        };
        Ok(Request { body, headers, call: std::marker::PhantomData })
    }
}

/// A stream of messages back to the caller.
pub struct Channel<T = Value>(lwlaf::host::Channel<T>);

impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Channel(self.0.clone())
    }
}

impl<T: Serialize> Channel<T> {
    pub fn send(&self, message: T) -> crate::Result<()> {
        self.0.send(message).map_err(crate::Error::from)
    }
}

impl<'a, T> CommandArg<'a> for Channel<T> {
    fn from_invoke(invoke: &Invoke<'a>, key: &str) -> Result<Self, String> {
        lwlaf::host::channel(&invoke.app.app, invoke.args, key).map(Channel)
    }
}

/// A command may return a value or a `Result`, perhaps under an alias, so the type picks the trait: method lookup
/// finds `ViaResult` on `Reply<Result<..>>` before it takes another reference and finds `ViaValue`.
pub struct Reply<T>(Cell<Option<T>>);

impl<T> Reply<T> {
    pub fn new(value: T) -> Reply<T> {
        Reply(Cell::new(Some(value)))
    }

    fn take(&self) -> Result<T, String> {
        self.0.take().ok_or_else(|| "the answer was already taken".to_string())
    }
}

fn encode<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

pub trait ViaResult {
    fn reply(&self) -> Result<Value, String>;
}

impl<T: Serialize, E: Serialize> ViaResult for Reply<Result<T, E>> {
    fn reply(&self) -> Result<Value, String> {
        match self.take()? {
            Ok(value) => encode(value),
            // Current limit: LwLaF rejects with text, so a structured error reaches the page as its JSON.
            Err(error) => Err(match encode(error)? {
                Value::String(text) => text,
                other => other.to_string(),
            }),
        }
    }
}

pub trait ViaValue {
    fn reply(&self) -> Result<Value, String>;
}

impl<T: Serialize> ViaValue for &Reply<T> {
    fn reply(&self) -> Result<Value, String> {
        encode(self.take()?)
    }
}
