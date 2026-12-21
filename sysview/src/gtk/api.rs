//! This file loads the GTK and WebKitGTK libraries at run time, instead of linking to them at build time. It finds the library files, looks up each function by name, and keeps the result so that the loading happens once.
//!
//!
//! - `open_first(names)`: opens the first library that exists from a list.
//! - `Libraries::find(name)`: finds a function in the loaded libraries.
//! - Type aliases `P`, `S` and `Free`: pointer, string and free-function types used by the calls.
//! - `Api`: the struct that holds the loaded function pointers.
//! - `LOADED`, `loaded()` and `init()`: store the result of the loading and return it.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::OnceLock;

unsafe extern "C" {
    fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

struct Libraries(Vec<usize>);

fn open_first(names: &[&str]) -> Option<usize> {
    for name in names {
        let path = std::ffi::CString::new(*name).ok()?;
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
        if !handle.is_null() {
            return Some(handle as usize);
        }
    }
    None
}

impl Libraries {
    fn find(&self, name: &str) -> Result<*mut c_void, String> {
        let symbol = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
        for handle in &self.0 {
            let found = unsafe { dlsym(*handle as *mut c_void, symbol.as_ptr()) };
            if !found.is_null() {
                return Ok(found);
            }
        }
        Err(format!("the system libraries have no `{name}`"))
    }
}

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?),* $(,)?) => {
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            pub webkit_website_data_manager_new: unsafe extern "C" fn(S, ...) -> P,
            pub soup3: bool,
            pub extra: Extra,
        }

        impl Api {
            fn load(libraries: &Libraries, soup3: bool) -> Result<Api, String> {
                let extra = Extra::load(libraries);
                Ok(Api {
                    $($name: unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(libraries.find(stringify!($name))?) },)*
                    webkit_website_data_manager_new: unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn(S, ...) -> P>(libraries.find("webkit_website_data_manager_new")?) },
                    soup3,
                    extra,
                })
            }
        }
    };
}

macro_rules! optional {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?),* $(,)?) => {
        pub struct Extra {
            $(pub $name: Option<unsafe extern "C" fn($($arg),*) $(-> $ret)?>,)*
        }

        impl Extra {
            fn load(libraries: &Libraries) -> Extra {
                Extra {
                    $($name: libraries.find(stringify!($name)).ok().map(|found| unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(found) }),)*
                }
            }
        }
    };
}

type P = *mut c_void;
type S = *const c_char;
type Free = Option<unsafe extern "C" fn(*mut c_void)>;

api! {
    gtk_init_check: fn(*mut c_int, P) -> c_int,
    gtk_events_pending: fn() -> c_int,
    gtk_main_iteration_do: fn(c_int) -> c_int,
    gtk_plug_new: fn(c_ulong) -> P,
    gtk_fixed_new: fn() -> P,
    gtk_container_add: fn(P, P),
    gtk_widget_show_all: fn(P),
    gtk_widget_show: fn(P),
    gtk_widget_hide: fn(P),
    gtk_widget_destroy: fn(P),
    gtk_widget_grab_focus: fn(P),
    gtk_widget_set_size_request: fn(P, c_int, c_int),
    gtk_fixed_put: fn(P, P, c_int, c_int),
    gtk_fixed_move: fn(P, P, c_int, c_int),
    gtk_window_resize: fn(P, c_int, c_int),
    g_signal_connect_data: fn(P, S, *const c_void, P, *const c_void, c_int) -> c_ulong,
    g_object_ref: fn(P) -> P,
    g_object_unref: fn(P),
    g_free: fn(P),
    g_malloc: fn(usize) -> P,
    g_memory_input_stream_new_from_data: fn(*const c_void, isize, Free) -> P,
    webkit_get_minor_version: fn() -> c_uint,
    webkit_web_context_new_with_website_data_manager: fn(P) -> P,
    webkit_web_context_get_security_manager: fn(P) -> P,
    webkit_web_context_register_uri_scheme: fn(P, S, *const c_void, P, *const c_void),
    webkit_security_manager_register_uri_scheme_as_secure: fn(P, S),
    webkit_security_manager_register_uri_scheme_as_cors_enabled: fn(P, S),
    webkit_website_data_manager_new_ephemeral: fn() -> P,
    webkit_website_data_manager_get_cookie_manager: fn(P) -> P,
    webkit_website_data_manager_clear: fn(P, c_uint, i64, P, *const c_void, P),
    webkit_website_data_manager_set_network_proxy_settings: fn(P, c_int, P),
    webkit_network_proxy_settings_new: fn(S, *const S) -> P,
    webkit_cookie_manager_get_cookies: fn(P, S, P, *const c_void, P),
    webkit_cookie_manager_get_cookies_finish: fn(P, P, *mut P) -> P,
    webkit_cookie_manager_add_cookie: fn(P, P, P, *const c_void, P),
    webkit_cookie_manager_delete_cookie: fn(P, P, P, *const c_void, P),
    webkit_web_view_new_with_context: fn(P) -> P,
    webkit_web_view_get_user_content_manager: fn(P) -> P,
    webkit_web_view_get_settings: fn(P) -> P,
    webkit_web_view_get_inspector: fn(P) -> P,
    webkit_web_view_load_uri: fn(P, S),
    webkit_web_view_load_html: fn(P, S, S),
    webkit_web_view_reload: fn(P),
    webkit_web_view_stop_loading: fn(P),
    webkit_web_view_go_back: fn(P),
    webkit_web_view_go_forward: fn(P),
    webkit_web_view_get_uri: fn(P) -> S,
    webkit_web_view_get_title: fn(P) -> S,
    webkit_web_view_set_zoom_level: fn(P, f64),
    webkit_web_view_set_background_color: fn(P, *const c_void),
    webkit_web_view_run_javascript: fn(P, S, P, *const c_void, P),
    webkit_web_view_run_javascript_finish: fn(P, P, *mut P) -> P,
    webkit_javascript_result_get_js_value: fn(P) -> P,
    webkit_javascript_result_unref: fn(P),
    webkit_web_inspector_show: fn(P),
    webkit_settings_set_enable_developer_extras: fn(P, c_int),
    webkit_settings_set_user_agent: fn(P, S),
    webkit_user_content_manager_register_script_message_handler: fn(P, S, S) -> c_int,
    webkit_user_script_new: fn(S, c_int, c_int, *const S, *const S) -> P,
    webkit_user_content_manager_add_script: fn(P, P),
    webkit_navigation_policy_decision_get_navigation_action: fn(P) -> P,
    webkit_navigation_action_get_request: fn(P) -> P,
    webkit_navigation_action_is_user_gesture: fn(P) -> c_int,
    webkit_uri_request_get_uri: fn(P) -> S,
    webkit_policy_decision_ignore: fn(P),
    webkit_policy_decision_use: fn(P),
    webkit_policy_decision_download: fn(P),
    webkit_response_policy_decision_is_mime_type_supported: fn(P) -> c_int,
    webkit_download_get_request: fn(P) -> P,
    webkit_download_set_destination: fn(P, S),
    webkit_download_cancel: fn(P),
    webkit_uri_scheme_request_get_uri: fn(P) -> S,
    webkit_uri_scheme_request_get_http_method: fn(P) -> S,
    webkit_uri_scheme_request_finish: fn(P, P, i64, S),
    jsc_value_to_json: fn(P, c_uint) -> *mut c_char,
    jsc_value_to_string: fn(P) -> *mut c_char,
    soup_message_headers_new: fn(c_int) -> P,
    soup_message_headers_append: fn(P, S, S),
    soup_cookie_new: fn(S, S, S, S, c_int) -> P,
    soup_cookie_get_name: fn(P) -> S,
    soup_cookie_get_value: fn(P) -> S,
    soup_cookie_get_domain: fn(P) -> S,
    soup_cookie_get_path: fn(P) -> S,
    soup_cookie_get_expires: fn(P) -> P,
    soup_cookie_get_http_only: fn(P) -> c_int,
    soup_cookie_get_secure: fn(P) -> c_int,
    soup_cookie_set_http_only: fn(P, c_int),
    soup_cookie_set_secure: fn(P, c_int),
}

optional! {
    g_date_time_to_unix: fn(P) -> i64,
    soup_date_to_time_t: fn(P) -> i64,
    soup_cookie_get_same_site_policy: fn(P) -> c_int,
    webkit_uri_scheme_request_finish_with_response: fn(P, P),
    webkit_uri_scheme_response_new: fn(P, i64) -> P,
    webkit_uri_scheme_response_set_status: fn(P, c_uint, S),
    webkit_uri_scheme_response_set_content_type: fn(P, S),
    webkit_uri_scheme_response_set_http_headers: fn(P, P),
    webkit_print_operation_new: fn(P) -> P,
    webkit_print_operation_set_print_settings: fn(P, P),
    webkit_print_operation_print: fn(P),
    gtk_print_settings_new: fn() -> P,
    gtk_print_settings_set: fn(P, S, S),
    gtk_print_settings_set_printer: fn(P, S),
}

static LOADED: OnceLock<Result<Api, String>> = OnceLock::new();

pub fn loaded() -> Option<&'static Api> {
    LOADED.get().and_then(|result| result.as_ref().ok())
}

pub fn init() -> Result<&'static Api, String> {
    let result = LOADED.get_or_init(|| {
        let gtk = open_first(&["libgtk-3.so.0"]).ok_or("GTK 3 is not installed")?;
        let gobject = open_first(&["libgobject-2.0.so.0"]).ok_or("GObject is not installed")?;
        let glib = open_first(&["libglib-2.0.so.0"]).ok_or("GLib is not installed")?;
        let gio = open_first(&["libgio-2.0.so.0"]).ok_or("GIO is not installed")?;
        let webkit =
            open_first(&["libwebkit2gtk-4.1.so.0", "libwebkit2gtk-4.0.so.37"]).ok_or("WebKitGTK is not installed")?;
        let jsc = open_first(&["libjavascriptcoregtk-4.1.so.0", "libjavascriptcoregtk-4.0.so.18"])
            .ok_or("JavaScriptCoreGTK is not installed")?;
        let (soup, soup3) = match open_first(&["libsoup-3.0.so.0"]) {
            Some(soup) => (soup, true),
            None => (open_first(&["libsoup-2.4.so.1"]).ok_or("libsoup is not installed")?, false),
        };
        let api = Api::load(&Libraries(vec![gtk, gobject, glib, gio, webkit, jsc, soup]), soup3)?;
        unsafe { setenv(c"GDK_BACKEND".as_ptr(), c"x11".as_ptr(), 1) };
        let mut argc = 0;
        if unsafe { (api.gtk_init_check)(&mut argc, std::ptr::null_mut()) } == 0 {
            return Err("GTK could not open a display".to_string());
        }
        Ok(api)
    });
    result.as_ref().map_err(|e| e.clone())
}
