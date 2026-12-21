//! The clipboard, text and images: the Win32 clipboard (CF_UNICODETEXT, CF_DIB), NSPasteboard on macOS, and
//! wl-clipboard, xclip or xsel on Linux. Images travel as RGBA with their size; PNG in between where the
//! system speaks PNG.

use serde_json::{Value, json};

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn read_text() -> Result<Option<String>, String> {
    #[cfg(windows)]
    return win::read_text();
    #[cfg(target_os = "macos")]
    return crate::native::on_main(|| mac::read(mac::TEXT).map(|b| String::from_utf8_lossy(&b).into_owned()));
    #[cfg(desk_unix)]
    return Ok(linux::read("text/plain").map(|b| String::from_utf8_lossy(&b).into_owned()));
    #[cfg(any(no_desk, phone))]
    Err("the clipboard is not written for this platform".into())
}

pub fn write_text(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    return win::write_text(text);
    #[cfg(target_os = "macos")]
    {
        let bytes = text.as_bytes().to_vec();
        return crate::native::on_main(move || mac::write(mac::TEXT, &bytes))?;
    }
    #[cfg(desk_unix)]
    return linux::write("text/plain", text.as_bytes());
    #[cfg(any(no_desk, phone))]
    {
        let _ = text;
        Err("the clipboard is not written for this platform".into())
    }
}

pub fn read_image() -> Result<Option<Image>, String> {
    #[cfg(windows)]
    return win::read_image();
    #[cfg(any(desk_unix, target_os = "macos"))]
    {
        #[cfg(target_os = "macos")]
        let png = crate::native::on_main(|| mac::read(mac::PNG))?;
        #[cfg(not(target_os = "macos"))]
        let png = linux::read("image/png");
        return Ok(png.and_then(|b| nrl::pixmap::png::decode(&b)).map(|(width, height, rgba)| Image {
            width,
            height,
            rgba,
        }));
    }
    #[cfg(any(no_desk, phone))]
    Err("the clipboard is not written for this platform".into())
}

pub fn write_image(image: &Image) -> Result<(), String> {
    if image.rgba.len() != image.width as usize * image.height as usize * 4 {
        return Err("the image's bytes do not match its size".into());
    }
    #[cfg(windows)]
    return win::write_image(image);
    #[cfg(any(desk_unix, target_os = "macos"))]
    {
        let png = nrl::pixmap::png::encode(image.width, image.height, &image.rgba);
        #[cfg(target_os = "macos")]
        return crate::native::on_main(move || mac::write(mac::PNG, &png))?;
        #[cfg(not(target_os = "macos"))]
        return linux::write("image/png", &png);
    }
    #[cfg(any(no_desk, phone))]
    Err("the clipboard is not written for this platform".into())
}

/// `lwlaf:clipboard.*`: readText, writeText {text}, readImage, writeImage {width, height, rgba} or {png}, clear.
pub fn call(cmd: &str, args: &Value) -> Result<Value, String> {
    use extras::encoding::{base64, base64_decode};
    match cmd {
        "readText" => read_text().map(|t| t.map(Value::from).unwrap_or(Value::Null)),
        "writeText" => {
            write_text(args.get("text").or(args.get("label")).and_then(Value::as_str).ok_or("`text` is missing")?)
                .map(|_| Value::Null)
        }
        "clear" => write_text("").map(|_| Value::Null),
        "readImage" => Ok(match read_image()? {
            Some(i) => json!({ "width": i.width, "height": i.height, "rgba": base64(&i.rgba) }),
            None => Value::Null,
        }),
        "writeImage" => {
            let decode =
                |key: &str| args.get(key).and_then(Value::as_str).map(|t| base64_decode(t).map_err(|e| e.to_string()));
            let image = if let Some(png) = decode("png") {
                let (width, height, rgba) = nrl::pixmap::png::decode(&png?).ok_or("the PNG cannot be read")?;
                Image { width, height, rgba }
            } else {
                let size = |key: &str| {
                    args.get(key).and_then(Value::as_u64).map(|v| v as u32).ok_or_else(|| format!("`{key}` is missing"))
                };
                Image {
                    width: size("width")?,
                    height: size("height")?,
                    rgba: decode("rgba").ok_or("`rgba` or `png` is missing")??.to_vec(),
                }
            };
            write_image(&image).map(|_| Value::Null)
        }
        _ => Err(format!("there is no command `lwlaf:clipboard.{cmd}`")),
    }
}

#[cfg(windows)]
mod win {
    use super::Image;
    use crate::ffi::win::*;

    /// Opens the clipboard, retrying while another program holds it.
    fn open() -> Result<(), String> {
        for _ in 0..20 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("another program holds the clipboard".into())
    }

    fn read(format: u32) -> Result<Option<Vec<u8>>, String> {
        if unsafe { IsClipboardFormatAvailable(format) } == 0 {
            return Ok(None);
        }
        open()?;
        let bytes = unsafe {
            let mem = GetClipboardData(format);
            let at = if mem.is_null() { std::ptr::null_mut() } else { GlobalLock(mem) };
            let bytes = (!at.is_null()).then(|| std::slice::from_raw_parts(at as *const u8, GlobalSize(mem)).to_vec());
            if !at.is_null() {
                GlobalUnlock(mem);
            }
            CloseClipboard();
            bytes
        };
        Ok(bytes)
    }

    fn write(format: u32, bytes: &[u8]) -> Result<(), String> {
        open()?;
        unsafe {
            EmptyClipboard();
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
            let ok = !mem.is_null() && {
                let at = GlobalLock(mem) as *mut u8;
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
                GlobalUnlock(mem);
                // The clipboard owns the memory once this succeeds.
                let set = !SetClipboardData(format, mem).is_null();
                if !set {
                    GlobalFree(mem);
                }
                set
            };
            CloseClipboard();
            if ok { Ok(()) } else { Err("the clipboard did not take the data".into()) }
        }
    }

    pub fn read_text() -> Result<Option<String>, String> {
        Ok(read(CF_UNICODETEXT)?.map(|bytes| {
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            narrow(&units)
        }))
    }

    pub fn write_text(text: &str) -> Result<(), String> {
        let bytes: Vec<u8> = wide(text).iter().flat_map(|u| u.to_le_bytes()).collect();
        write(CF_UNICODETEXT, &bytes)
    }

    /// A device-independent bitmap: 40-byte header, three masks for BI_BITFIELDS, then rows (bottom-up when the
    /// height is positive).
    pub fn read_image() -> Result<Option<Image>, String> {
        let Some(dib) = read(CF_DIB)? else { return Ok(None) };
        if dib.len() < 40 {
            return Ok(None);
        }
        let int = |at: usize| i32::from_le_bytes(dib[at..at + 4].try_into().expect("4 bytes"));
        let (header, width, height, bits, compression) =
            (int(0) as usize, int(4), int(8), u16::from_le_bytes([dib[14], dib[15]]), int(16));
        if width <= 0 || height == 0 || !(bits == 24 || bits == 32) || width > 1 << 15 || height.abs() > 1 << 15 {
            return Ok(None);
        }
        let (w, h) = (width as usize, height.unsigned_abs() as usize);
        let start = header + if compression == 3 && header == 40 { 12 } else { 0 };
        let stride = (w * bits as usize / 8).div_ceil(4) * 4;
        if dib.len() < start + stride * h {
            return Ok(None);
        }
        let mut rgba = vec![0u8; w * h * 4];
        let mut any_alpha = false;
        for y in 0..h {
            let row = if height > 0 { h - 1 - y } else { y };
            for x in 0..w {
                let at = start + row * stride + x * bits as usize / 8;
                let px = &dib[at..at + bits as usize / 8];
                let a = if bits == 32 { px[3] } else { 255 };
                any_alpha |= a != 0;
                rgba[(y * w + x) * 4..][..4].copy_from_slice(&[px[2], px[1], px[0], a]);
            }
        }
        // Many programs leave the fourth byte at zero; such images are opaque.
        if !any_alpha {
            rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        }
        Ok(Some(Image { width: w as u32, height: h as u32, rgba }))
    }

    pub fn write_image(image: &Image) -> Result<(), String> {
        let (w, h) = (image.width as usize, image.height as usize);
        let mut dib = Vec::with_capacity(40 + w * h * 4);
        for v in [40i32, w as i32, h as i32] {
            dib.extend_from_slice(&v.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&[0u8; 24]);
        for y in (0..h).rev() {
            for p in image.rgba[y * w * 4..(y + 1) * w * 4].as_chunks::<4>().0.iter() {
                dib.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        write(CF_DIB, &dib)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use crate::ffi::objc::*;
    use crate::send;

    pub const TEXT: &str = "public.utf8-plain-text";
    pub const PNG: &str = "public.png";

    /// wl-clipboard under Wayland, else xclip, else xsel (text only).
    pub fn read(kind: &str) -> Option<Vec<u8>> {
        let board = send!(class("NSPasteboard"), "generalPasteboard");
        let data = send!(board, "dataForType:", nsstring(kind));
        if data.is_null() {
            return None;
        }
        let length = send!(@ret usize; data, "length");
        let bytes = send!(@ret *const u8; data, "bytes");
        Some(if bytes.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(bytes, length) }.to_vec() })
    }

    pub fn write(kind: &str, bytes: &[u8]) -> Result<(), String> {
        let board = send!(class("NSPasteboard"), "generalPasteboard");
        send!(@ret isize; board, "clearContents");
        let data = send!(class("NSData"), "dataWithBytes:length:", bytes.as_ptr(), bytes.len());
        if send!(@ret bool; board, "setData:forType:", data, nsstring(kind)) {
            Ok(())
        } else {
            Err("the pasteboard did not take the data".into())
        }
    }
}

#[cfg(desk_unix)]
mod linux {
    use crate::native::{has, output};

    pub fn read(kind: &str) -> Option<Vec<u8>> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && has("wl-paste") {
            return output("wl-paste", &["--no-newline", "--type", kind], None);
        }
        if has("xclip") {
            return output(
                "xclip",
                &["-selection", "clipboard", "-o", "-t", if kind == "text/plain" { "UTF8_STRING" } else { kind }],
                None,
            );
        }
        (kind == "text/plain").then(|| output("xsel", &["--clipboard", "--output"], None)).flatten()
    }

    pub fn write(kind: &str, bytes: &[u8]) -> Result<(), String> {
        let done = if std::env::var_os("WAYLAND_DISPLAY").is_some() && has("wl-copy") {
            // wl-copy and xclip stay running to serve the clipboard, so they are left in the background.
            spawn("wl-copy", &["--type", kind], bytes)
        } else if has("xclip") {
            spawn(
                "xclip",
                &["-selection", "clipboard", "-i", "-t", if kind == "text/plain" { "UTF8_STRING" } else { kind }],
                bytes,
            )
        } else if kind == "text/plain" && has("xsel") {
            spawn("xsel", &["--clipboard", "--input"], bytes)
        } else {
            false
        };
        if done { Ok(()) } else { Err("the clipboard on Linux needs wl-clipboard, xclip or xsel installed".into()) }
    }

    fn spawn(program: &str, args: &[&str], bytes: &[u8]) -> bool {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let Ok(mut child) =
            Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        else {
            return false;
        };
        let wrote = child.stdin.take().is_some_and(|mut s| s.write_all(bytes).is_ok());
        std::thread::spawn(move || child.wait());
        wrote
    }
}
