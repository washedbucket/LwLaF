use crate::{Error, Result};
use std::borrow::Cow;

/// RGBA pixels.
#[derive(Debug, Clone)]
pub struct Image<'a> {
    rgba: Cow<'a, [u8]>,
    width: u32,
    height: u32,
}

impl<'a> Image<'a> {
    pub const fn new(rgba: &'a [u8], width: u32, height: u32) -> Image<'a> {
        Image { rgba: Cow::Borrowed(rgba), width, height }
    }

    pub fn new_owned(rgba: Vec<u8>, width: u32, height: u32) -> Image<'static> {
        Image { rgba: Cow::Owned(rgba), width, height }
    }

    /// Reads a PNG.
    pub fn from_bytes(bytes: &[u8]) -> Result<Image<'static>> {
        let (width, height, rgba) = nrl::pixmap::png::decode(bytes).ok_or_else(|| Error("not a PNG".into()))?;
        Ok(Image::new_owned(rgba, width, height))
    }

    pub fn from_path(path: impl AsRef<std::path::Path>) -> Result<Image<'static>> {
        Image::from_bytes(&std::fs::read(path)?)
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}
