//! What `tauri::http` gives a protocol handler: requests and responses shaped like the `http` crate's, as far as
//! handlers use them.

use std::borrow::Cow;

#[derive(Debug)]
pub struct Error(&'static str);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Error {}

macro_rules! text {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name(pub(crate) String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl<'a> PartialEq<&'a str> for $name {
            fn eq(&self, other: &&'a str) -> bool {
                self.0 == *other
            }
        }
    };
}

text!(Method);
text!(HeaderName);
text!(HeaderValue);
text!(PathAndQuery);

impl HeaderValue {
    pub fn to_str(&self) -> Result<&str, Error> {
        Ok(&self.0)
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// A line break would let a value add headers of its own.
fn clean(text: &str) -> bool {
    !text.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0))
}

#[derive(Debug, Clone, Default)]
pub struct HeaderMap(Vec<(HeaderName, HeaderValue)>);

impl HeaderMap {
    pub(crate) fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> HeaderMap {
        HeaderMap(pairs.into_iter().map(|(n, v)| (HeaderName(n.to_ascii_lowercase()), HeaderValue(v))).collect())
    }

    pub fn get(&self, name: impl AsRef<str>) -> Option<&HeaderValue> {
        self.0.iter().find(|(n, _)| n.0.eq_ignore_ascii_case(name.as_ref())).map(|(_, v)| v)
    }

    pub fn contains_key(&self, name: impl AsRef<str>) -> bool {
        self.get(name).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&HeaderName, &HeaderValue)> {
        self.0.iter().map(|(n, v)| (n, v))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusCode(u16);

impl StatusCode {
    pub const OK: StatusCode = StatusCode(200);
    pub const NO_CONTENT: StatusCode = StatusCode(204);
    pub const PARTIAL_CONTENT: StatusCode = StatusCode(206);
    pub const BAD_REQUEST: StatusCode = StatusCode(400);
    pub const FORBIDDEN: StatusCode = StatusCode(403);
    pub const NOT_FOUND: StatusCode = StatusCode(404);
    pub const METHOD_NOT_ALLOWED: StatusCode = StatusCode(405);
    pub const INTERNAL_SERVER_ERROR: StatusCode = StatusCode(500);

    pub fn as_u16(self) -> u16 {
        self.0
    }

    pub fn is_success(self) -> bool {
        (200..300).contains(&self.0)
    }
}

impl From<u16> for StatusCode {
    fn from(code: u16) -> StatusCode {
        StatusCode(code)
    }
}

/// An address, `scheme://host/path?query`.
#[derive(Debug, Clone)]
pub struct Uri {
    text: String,
    scheme: usize,
    host: std::ops::Range<usize>,
    rest: PathAndQuery,
}

impl Uri {
    pub(crate) fn new(text: String) -> Uri {
        let scheme = text.find("://").unwrap_or(0);
        let start = if scheme == 0 { 0 } else { scheme + 3 };
        let end = text[start..].find(['/', '?', '#']).map_or(text.len(), |i| start + i);
        let tail = text[end..].split('#').next().unwrap_or("");
        let rest = PathAndQuery(if tail.starts_with('/') { tail.to_string() } else { format!("/{tail}") });
        Uri { scheme, host: start..end, rest, text }
    }

    pub fn scheme_str(&self) -> Option<&str> {
        (self.scheme > 0).then(|| &self.text[..self.scheme])
    }

    pub fn host(&self) -> Option<&str> {
        Some(&self.text[self.host.clone()]).filter(|h| !h.is_empty())
    }

    pub fn path(&self) -> &str {
        self.rest.0.split('?').next().unwrap_or("/")
    }

    pub fn query(&self) -> Option<&str> {
        self.rest.0.split_once('?').map(|(_, q)| q)
    }

    pub fn path_and_query(&self) -> Option<&PathAndQuery> {
        Some(&self.rest)
    }
}

impl std::fmt::Display for Uri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

pub mod request {
    pub struct Parts {
        pub method: super::Method,
        pub uri: super::Uri,
        pub headers: super::HeaderMap,
    }
}

pub struct Request<T> {
    parts: request::Parts,
    body: T,
}

impl<T> Request<T> {
    pub(crate) fn new(method: String, uri: String, headers: Vec<(String, String)>, body: T) -> Request<T> {
        Request {
            parts: request::Parts {
                method: Method(method),
                uri: Uri::new(uri),
                headers: HeaderMap::from_pairs(headers),
            },
            body,
        }
    }

    pub fn method(&self) -> &Method {
        &self.parts.method
    }

    pub fn uri(&self) -> &Uri {
        &self.parts.uri
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.parts.headers
    }

    pub fn body(&self) -> &T {
        &self.body
    }

    pub fn into_body(self) -> T {
        self.body
    }

    pub fn into_parts(self) -> (request::Parts, T) {
        (self.parts, self.body)
    }
}

pub struct Response<T> {
    status: StatusCode,
    headers: HeaderMap,
    body: T,
}

impl<T: Default> Default for Response<T> {
    fn default() -> Self {
        Response::new(T::default())
    }
}

impl Response<()> {
    pub fn builder() -> response::Builder {
        response::Builder::default()
    }
}

impl<T> Response<T> {
    pub fn new(body: T) -> Response<T> {
        Response { status: StatusCode::OK, headers: HeaderMap::default(), body }
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn body(&self) -> &T {
        &self.body
    }

    pub fn into_body(self) -> T {
        self.body
    }
}

impl<T: Into<Cow<'static, [u8]>>> Response<T> {
    pub(crate) fn into_lwlaf(self) -> lwlaf::Response {
        let headers = self.headers.0.into_iter().map(|(n, v)| (n.0, v.0)).collect();
        lwlaf::Response { status: self.status.0, headers, body: self.body.into().into_owned() }
    }
}

pub mod response {
    use super::{Error, HeaderMap, HeaderName, HeaderValue, Response, StatusCode, clean};

    #[derive(Default)]
    pub struct Builder {
        status: Option<StatusCode>,
        headers: HeaderMap,
        refused: bool,
    }

    impl Builder {
        pub fn status(mut self, status: impl Into<StatusCode>) -> Builder {
            self.status = Some(status.into());
            self
        }

        pub fn header(mut self, name: impl AsRef<str>, value: impl AsRef<str>) -> Builder {
            let (name, value) = (name.as_ref(), value.as_ref());
            if name.is_empty() || !clean(name) || !clean(value) {
                self.refused = true;
            } else {
                self.headers.0.push((HeaderName(name.to_ascii_lowercase()), HeaderValue(value.to_string())));
            }
            self
        }

        pub fn body<T>(self, body: T) -> Result<Response<T>, Error> {
            if self.refused {
                return Err(Error("a header is not valid"));
            }
            Ok(Response { status: self.status.unwrap_or(StatusCode::OK), headers: self.headers, body })
        }
    }
}
