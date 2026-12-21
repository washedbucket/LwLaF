//! This file is the fallback web view backend. It is used on platforms that have no supported backend. It has the same types and functions as the real backends, but each call reports that the web view is not available.
//!
//!
//! - `extensions_supported()`: returns false.
//! - `Webview`: an empty type whose methods all return an error or an empty value.
//! - `missing()`: builds the error that the methods return.

use crate::{Bounds, Config, Cookie, Done, Handlers};

pub fn extensions_supported() -> bool {
    false
}

pub struct Webview;

fn missing<T>() -> Result<T, String> {
    Err("the system webview is not available on this platform yet".to_string())
}

impl Webview {
    pub fn create(_: usize, _: Bounds, _: Config, _: Handlers, ready: Done<Webview>) {
        ready(missing())
    }

    pub fn navigate(&self, _: &str) -> Result<(), String> {
        missing()
    }

    pub fn load_html(&self, _: &str) -> Result<(), String> {
        missing()
    }

    pub fn eval(&self, _: &str, done: Done<String>) {
        done(missing())
    }

    pub fn init_script(&self, _: &str) -> Result<(), String> {
        missing()
    }

    pub fn init_scripts(&self, _: Vec<String>, done: Done<()>) {
        done(missing())
    }

    pub fn post_message(&self, _: &str) -> Result<(), String> {
        missing()
    }

    pub fn set_bounds(&self, _: Bounds) -> Result<(), String> {
        missing()
    }

    pub fn set_visible(&self, _: bool) -> Result<(), String> {
        missing()
    }

    pub fn focus(&self) -> Result<(), String> {
        missing()
    }

    pub fn reload(&self) -> Result<(), String> {
        missing()
    }

    pub fn stop(&self) -> Result<(), String> {
        missing()
    }

    pub fn go_back(&self) -> Result<(), String> {
        missing()
    }

    pub fn go_forward(&self) -> Result<(), String> {
        missing()
    }

    pub fn url(&self) -> String {
        String::new()
    }

    pub fn set_zoom(&self, _: f64) -> Result<(), String> {
        missing()
    }

    pub fn zoom(&self) -> f64 {
        1.0
    }

    pub fn set_user_agent(&self, _: &str) -> Result<(), String> {
        missing()
    }

    pub fn set_background(&self, _: [u8; 4]) -> Result<(), String> {
        missing()
    }

    pub fn cookies(&self, _: Option<&str>, done: Done<Vec<Cookie>>) {
        done(missing())
    }

    pub fn set_cookie(&self, _: &Cookie) -> Result<(), String> {
        missing()
    }

    pub fn delete_cookie(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        missing()
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        missing()
    }

    pub fn print_pdf(&self, done: Done<Vec<u8>>) {
        done(missing())
    }

    pub fn open_devtools(&self) -> Result<(), String> {
        missing()
    }

    pub fn close(&self) {}
}
