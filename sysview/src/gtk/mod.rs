//! This file is the Linux web view backend of the `sysview` crate. It creates a WebKitGTK web view inside a parent window and gives it the same operations as the other backends: navigate, load HTML, run script, set bounds and visibility, handle custom scheme requests, and read and write cookies.
//!
//!
//! - `Shell` and `Inner`: the GTK objects for one web view.
//! - `extensions_supported` and `pump`: report whether the backend works and run the GTK event loop.
//! - `connect`: attaches a signal handler to a GTK object.
//! - `finish_scheme`: sends a response to a custom scheme request.
//! - `data_manager`: builds the data storage for the web view.
//! - `Webview::create` and its methods (`navigate`, `load_html`, `eval`, `init_script`, `init_scripts`, `post_message`, `set_bounds`, `set_visible`).

mod api;

use crate::{Action, Bounds, Config, Cookie, Done, Handlers, Request, Response};
use api::{Api, init};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulong, c_void};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::rc::Rc;

type Callback<T> = Box<dyn Fn(T)>;

struct Shell {
    plug: *mut c_void,
    fixed: *mut c_void,
}

thread_local! {
    static SHELLS: RefCell<HashMap<usize, Rc<Shell>>> = RefCell::new(HashMap::new());
}

pub fn extensions_supported() -> bool {
    false
}

pub fn pump() {
    if let Some(api) = api::loaded() {
        unsafe {
            while (api.gtk_events_pending)() != 0 {
                (api.gtk_main_iteration_do)(0);
            }
        }
    }
}

fn shell(api: &Api, parent: usize) -> Rc<Shell> {
    SHELLS.with(|all| {
        all.borrow_mut()
            .entry(parent)
            .or_insert_with(|| unsafe {
                let plug = (api.gtk_plug_new)(parent as c_ulong);
                let fixed = (api.gtk_fixed_new)();
                (api.gtk_container_add)(plug, fixed);
                (api.gtk_widget_show_all)(plug);
                Rc::new(Shell { plug, fixed })
            })
            .clone()
    })
}

fn cstring(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

unsafe fn text_of(pointer: *const c_char) -> String {
    if pointer.is_null() { String::new() } else { unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned() }
}

fn leak<T: 'static>(value: T) -> *mut c_void {
    Box::into_raw(Box::new(value)).cast()
}

unsafe fn connect(api: &Api, instance: *mut c_void, signal: &str, handler: *const c_void, data: *mut c_void) {
    let name = cstring(signal);
    unsafe { (api.g_signal_connect_data)(instance, name.as_ptr(), handler, data, null(), 0) };
}

unsafe extern "C" fn on_load(_: *mut c_void, event: c_int, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<c_int>) };
    call(event);
}

unsafe extern "C" fn on_notify(_: *mut c_void, _: *mut c_void, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<()>) };
    call(());
}

unsafe extern "C" fn on_terminated(_: *mut c_void, reason: c_int, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<c_int>) };
    call(reason);
}

unsafe extern "C" fn on_policy(_: *mut c_void, decision: *mut c_void, kind: c_int, data: *mut c_void) -> c_int {
    let call = unsafe { &*(data as *const Box<dyn Fn(*mut c_void, c_int) -> bool>) };
    call(decision, kind) as c_int
}

unsafe extern "C" fn on_message(_: *mut c_void, value: *mut c_void, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<*mut c_void>) };
    call(value);
}

unsafe extern "C" fn on_download(_: *mut c_void, download: *mut c_void, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<*mut c_void>) };
    call(download);
}

unsafe extern "C" fn on_destination(_: *mut c_void, name: *const c_char, data: *mut c_void) -> c_int {
    let call = unsafe { &*(data as *const Box<dyn Fn(String) -> bool>) };
    call(unsafe { text_of(name) }) as c_int
}

unsafe extern "C" fn on_finished(_: *mut c_void, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<bool>) };
    call(true);
}

unsafe extern "C" fn on_failed(_: *mut c_void, _: *mut c_void, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<bool>) };
    call(false);
}

unsafe extern "C" fn on_scheme(request: *mut c_void, data: *mut c_void) {
    let call = unsafe { &*(data as *const Callback<*mut c_void>) };
    call(request);
}

struct Async<T>(Box<dyn FnOnce(*mut c_void, *mut c_void) -> T>);

unsafe extern "C" fn on_ready(source: *mut c_void, result: *mut c_void, data: *mut c_void) {
    let call = unsafe { Box::from_raw(data as *mut Async<()>) };
    (call.0)(source, result);
}

fn finish_scheme(api: &'static Api, request: *mut c_void, response: Response) {
    unsafe {
        let body = response.body;
        let length = body.len();
        let copy = (api.g_malloc)(length.max(1));
        std::ptr::copy_nonoverlapping(body.as_ptr(), copy.cast::<u8>(), length);
        let stream = (api.g_memory_input_stream_new_from_data)(copy, length as isize, Some(api.g_free));
        let kind = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let kind = cstring(&kind);
        let modern = (
            &api.extra.webkit_uri_scheme_response_new,
            &api.extra.webkit_uri_scheme_response_set_status,
            &api.extra.webkit_uri_scheme_response_set_content_type,
            &api.extra.webkit_uri_scheme_response_set_http_headers,
            &api.extra.webkit_uri_scheme_request_finish_with_response,
        );
        if let (Some(new), Some(status), Some(content_type), Some(set_headers), Some(finish)) = modern {
            let reply = new(stream, length as i64);
            let reason = cstring(if response.status == 0 || response.status == 200 { "OK" } else { "Status" });
            status(reply, if response.status == 0 { 200 } else { response.status as c_uint }, reason.as_ptr());
            content_type(reply, kind.as_ptr());
            let headers = (api.soup_message_headers_new)(1);
            for (name, value) in &response.headers {
                if name.eq_ignore_ascii_case("content-type") || name.eq_ignore_ascii_case("content-length") {
                    continue;
                }
                let (name, value) = (cstring(name), cstring(value));
                (api.soup_message_headers_append)(headers, name.as_ptr(), value.as_ptr());
            }
            set_headers(reply, headers);
            finish(request, reply);
            (api.g_object_unref)(reply);
        } else {
            (api.webkit_uri_scheme_request_finish)(request, stream, length as i64, kind.as_ptr());
        }
        (api.g_object_unref)(stream);
        (api.g_object_unref)(request);
    }
}

fn data_manager(api: &'static Api, config: &Config) -> *mut c_void {
    unsafe {
        let manager = if config.incognito {
            (api.webkit_website_data_manager_new_ephemeral)()
        } else {
            let base: PathBuf = match (&config.folder, &config.profile) {
                (Some(folder), Some(profile)) => folder.join("profiles").join(profile),
                (Some(folder), None) => folder.clone(),
                (None, _) => std::env::temp_dir().join("lwlaf-webkit"),
            };
            let _ = std::fs::create_dir_all(&base);
            let (data, cache) =
                (cstring(&base.join("data").to_string_lossy()), cstring(&base.join("cache").to_string_lossy()));
            (api.webkit_website_data_manager_new)(
                c"base-data-directory".as_ptr(),
                data.as_ptr(),
                c"base-cache-directory".as_ptr(),
                cache.as_ptr(),
                null::<c_char>(),
            )
        };
        if let Some(proxy) = &config.proxy {
            let uri = cstring(proxy);
            let settings = (api.webkit_network_proxy_settings_new)(uri.as_ptr(), null());
            (api.webkit_website_data_manager_set_network_proxy_settings)(manager, 2, settings);
        }
        manager
    }
}

pub struct Webview {
    inner: Rc<Inner>,
}

struct Inner {
    api: &'static Api,
    view: *mut c_void,
    shell: Rc<Shell>,
    manager: *mut c_void,
    zoom: Cell<f64>,
}

impl Webview {
    pub fn create(parent: usize, bounds: Bounds, config: Config, handlers: Handlers, ready: Done<Webview>) {
        let api = match init() {
            Ok(api) => api,
            Err(e) => return ready(Err(e)),
        };
        if parent == 0 {
            return ready(Err("WebKitGTK needs the window's X11 id; Wayland-only windows cannot host it".to_string()));
        }
        unsafe {
            let manager = data_manager(api, &config);
            let context = (api.webkit_web_context_new_with_website_data_manager)(manager);
            let security = (api.webkit_web_context_get_security_manager)(context);
            for scheme in &config.schemes {
                let name = cstring(scheme);
                (api.webkit_security_manager_register_uri_scheme_as_secure)(security, name.as_ptr());
                (api.webkit_security_manager_register_uri_scheme_as_cors_enabled)(security, name.as_ptr());
                let h = handlers.clone();
                let post = config.post.clone();
                let call: Callback<*mut c_void> = Box::new(move |request| {
                    (api.g_object_ref)(request);
                    let url = text_of((api.webkit_uri_scheme_request_get_uri)(request));
                    let method = text_of((api.webkit_uri_scheme_request_get_http_method)(request));
                    let asked = Request {
                        method,
                        url,
                        headers: Vec::new(),
                        body: Vec::new(),
                        top_level: false,
                        destination: "",
                    };
                    let handle = request as usize;
                    let post = post.clone();
                    let reply: crate::Reply = Box::new(move |response| {
                        let job = move || finish_scheme(api, handle as *mut c_void, response);
                        match post {
                            Some(post) => post(Box::new(job)),
                            None => job(),
                        }
                    });
                    match (h.request)(asked, reply) {
                        Action::Respond(response) => finish_scheme(api, request, response),
                        Action::Block => finish_scheme(api, request, Response { status: 403, ..Default::default() }),
                        Action::Pass => finish_scheme(api, request, Response { status: 404, ..Default::default() }),
                        Action::Later => {}
                    }
                });
                (api.webkit_web_context_register_uri_scheme)(
                    context,
                    name.as_ptr(),
                    on_scheme as *const c_void,
                    leak(call),
                    null(),
                );
            }
            let download_handlers = handlers.clone();
            let started: Callback<*mut c_void> = Box::new(move |download| {
                let url = text_of((api.webkit_uri_request_get_uri)((api.webkit_download_get_request)(download)));
                let h = download_handlers.clone();
                let location = Rc::new(RefCell::new(PathBuf::new()));
                let chosen = location.clone();
                let reported = Rc::new(Cell::new(false));
                let ended: Rc<dyn Fn(bool)> = {
                    let (h, url, location, reported) = (h.clone(), url.clone(), location.clone(), reported.clone());
                    Rc::new(move |success| {
                        if !reported.replace(true) {
                            let path = location.borrow().clone();
                            (h.downloaded)(&url, success.then_some(path), success);
                        }
                    })
                };
                let destination: Box<dyn Fn(String) -> bool> = Box::new(move |suggested| {
                    let mut path = std::env::temp_dir().join(if suggested.is_empty() {
                        "download".to_string()
                    } else {
                        suggested
                    });
                    if !(h.download)(&url, &mut path) {
                        (api.webkit_download_cancel)(download);
                        return true;
                    }
                    let uri = cstring(&format!("file://{}", path.to_string_lossy()));
                    (api.webkit_download_set_destination)(download, uri.as_ptr());
                    *chosen.borrow_mut() = path;
                    true
                });
                let failed: Callback<bool> = {
                    let ended = ended.clone();
                    Box::new(move |_| ended(false))
                };
                let finished: Callback<bool> = Box::new(move |_| ended(true));
                connect(api, download, "decide-destination", on_destination as *const c_void, leak(destination));
                connect(api, download, "failed", on_failed as *const c_void, leak(failed));
                connect(api, download, "finished", on_finished as *const c_void, leak(finished));
            });
            connect(api, context, "download-started", on_download as *const c_void, leak(started));
            let view = (api.webkit_web_view_new_with_context)(context);
            let content = (api.webkit_web_view_get_user_content_manager)(view);
            let settings = (api.webkit_web_view_get_settings)(view);
            (api.webkit_settings_set_enable_developer_extras)(settings, config.devtools as c_int);
            if let Some(agent) = &config.user_agent {
                let agent = cstring(agent);
                (api.webkit_settings_set_user_agent)(settings, agent.as_ptr());
            }
            if let Some([r, g, b, a]) = config.background {
                let color = [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, a as f64 / 255.0];
                (api.webkit_web_view_set_background_color)(view, color.as_ptr().cast());
            }
            (api.webkit_user_content_manager_register_script_message_handler)(content, c"ipc".as_ptr(), null());
            let modern = (api.webkit_get_minor_version)() >= 40;
            let h = handlers.clone();
            let message: Callback<*mut c_void> = Box::new(move |value| {
                let value = if modern { value } else { (api.webkit_javascript_result_get_js_value)(value) };
                let text = (api.jsc_value_to_string)(value);
                let out = text_of(text);
                (api.g_free)(text.cast());
                (h.message)(out);
            });
            connect(api, content, "script-message-received::ipc", on_message as *const c_void, leak(message));
            let (h, view_for_load) = (handlers.clone(), view as usize);
            let load: Callback<c_int> = Box::new(move |event| {
                if event == 3 {
                    let url = text_of((api.webkit_web_view_get_uri)(view_for_load as *mut c_void));
                    (h.loaded)(&url, true);
                }
            });
            connect(api, view, "load-changed", on_load as *const c_void, leak(load));
            let (h, view_for_title) = (handlers.clone(), view as usize);
            let title: Callback<()> =
                Box::new(move |_| (h.title)(&text_of((api.webkit_web_view_get_title)(view_for_title as *mut c_void))));
            connect(api, view, "notify::title", on_notify as *const c_void, leak(title));
            let h = handlers.clone();
            let crashed: Callback<c_int> = Box::new(move |reason| {
                (h.crashed)(if reason == 0 {
                    "the page's process crashed"
                } else {
                    "the page's process ran out of memory"
                })
            });
            connect(api, view, "web-process-terminated", on_terminated as *const c_void, leak(crashed));
            let h = handlers.clone();
            let policy: Box<dyn Fn(*mut c_void, c_int) -> bool> = Box::new(move |decision, kind| match kind {
                0 | 1 => {
                    let action = (api.webkit_navigation_policy_decision_get_navigation_action)(decision);
                    let url =
                        text_of((api.webkit_uri_request_get_uri)((api.webkit_navigation_action_get_request)(action)));
                    if kind == 1 {
                        (api.webkit_policy_decision_ignore)(decision);
                        (h.new_window)(&url);
                    } else if (h.navigating)(&url, (api.webkit_navigation_action_is_user_gesture)(action) != 0) {
                        (api.webkit_policy_decision_use)(decision);
                    } else {
                        (api.webkit_policy_decision_ignore)(decision);
                    }
                    true
                }
                2 => {
                    if (api.webkit_response_policy_decision_is_mime_type_supported)(decision) == 0 {
                        (api.webkit_policy_decision_download)(decision);
                        return true;
                    }
                    false
                }
                _ => false,
            });
            connect(api, view, "decide-policy", on_policy as *const c_void, leak(policy));
            let shell = shell(api, parent);
            (api.gtk_fixed_put)(shell.fixed, view, bounds.x, bounds.y);
            (api.gtk_widget_set_size_request)(view, bounds.width as c_int, bounds.height as c_int);
            (api.gtk_widget_show_all)(view);
            let webview = Webview { inner: Rc::new(Inner { api, view, shell, manager, zoom: Cell::new(1.0) }) };
            let _ = webview.set_bounds(bounds);
            ready(Ok(webview));
        }
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        let url = cstring(url);
        unsafe { (self.inner.api.webkit_web_view_load_uri)(self.inner.view, url.as_ptr()) };
        Ok(())
    }

    pub fn load_html(&self, html: &str) -> Result<(), String> {
        let html = cstring(html);
        unsafe { (self.inner.api.webkit_web_view_load_html)(self.inner.view, html.as_ptr(), null()) };
        Ok(())
    }

    pub fn eval(&self, script: &str, done: Done<String>) {
        let api = self.inner.api;
        let view = self.inner.view as usize;
        let script = cstring(script);
        let call = Box::new(Async(Box::new(move |_, result| {
            let mut error = null_mut();
            let value = unsafe { (api.webkit_web_view_run_javascript_finish)(view as *mut c_void, result, &mut error) };
            if value.is_null() {
                done(Err("the script did not run".to_string()));
                return;
            }
            let json = unsafe { (api.jsc_value_to_json)((api.webkit_javascript_result_get_js_value)(value), 0) };
            let text = if json.is_null() { "null".to_string() } else { unsafe { text_of(json) } };
            unsafe {
                if !json.is_null() {
                    (api.g_free)(json.cast());
                }
                (api.webkit_javascript_result_unref)(value);
            }
            done(Ok(text));
        })));
        unsafe {
            (api.webkit_web_view_run_javascript)(
                self.inner.view,
                script.as_ptr(),
                null_mut(),
                on_ready as *const c_void,
                Box::into_raw(call).cast(),
            )
        };
    }

    pub fn init_script(&self, script: &str) -> Result<(), String> {
        let api = self.inner.api;
        let script = cstring(script);
        unsafe {
            let content = (api.webkit_web_view_get_user_content_manager)(self.inner.view);
            let made = (api.webkit_user_script_new)(script.as_ptr(), 0, 0, null(), null());
            (api.webkit_user_content_manager_add_script)(content, made);
        }
        Ok(())
    }

    pub fn init_scripts(&self, scripts: Vec<String>, done: Done<()>) {
        for script in &scripts {
            if let Err(e) = self.init_script(script) {
                return done(Err(e));
            }
        }
        done(Ok(()))
    }

    pub fn post_message(&self, message: &str) -> Result<(), String> {
        let literal = format!("window.__lwlaf_receive && window.__lwlaf_receive({:?});", message);
        self.eval(&literal, Box::new(|_| {}));
        Ok(())
    }

    pub fn set_bounds(&self, bounds: Bounds) -> Result<(), String> {
        let api = self.inner.api;
        unsafe {
            (api.gtk_fixed_move)(self.inner.shell.fixed, self.inner.view, bounds.x, bounds.y);
            (api.gtk_widget_set_size_request)(self.inner.view, bounds.width as c_int, bounds.height as c_int);
            if bounds.x == 0 && bounds.y == 0 {
                (api.gtk_widget_set_size_request)(
                    self.inner.shell.fixed,
                    bounds.width as c_int,
                    bounds.height as c_int,
                );
                (api.gtk_window_resize)(self.inner.shell.plug, bounds.width as c_int, bounds.height as c_int);
            }
        }
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        let api = self.inner.api;
        unsafe { if visible { (api.gtk_widget_show)(self.inner.view) } else { (api.gtk_widget_hide)(self.inner.view) } }
        Ok(())
    }

    pub fn focus(&self) -> Result<(), String> {
        unsafe { (self.inner.api.gtk_widget_grab_focus)(self.inner.view) };
        Ok(())
    }

    pub fn reload(&self) -> Result<(), String> {
        unsafe { (self.inner.api.webkit_web_view_reload)(self.inner.view) };
        Ok(())
    }

    pub fn stop(&self) -> Result<(), String> {
        unsafe { (self.inner.api.webkit_web_view_stop_loading)(self.inner.view) };
        Ok(())
    }

    pub fn go_back(&self) -> Result<(), String> {
        unsafe { (self.inner.api.webkit_web_view_go_back)(self.inner.view) };
        Ok(())
    }

    pub fn go_forward(&self) -> Result<(), String> {
        unsafe { (self.inner.api.webkit_web_view_go_forward)(self.inner.view) };
        Ok(())
    }

    pub fn url(&self) -> String {
        unsafe { text_of((self.inner.api.webkit_web_view_get_uri)(self.inner.view)) }
    }

    pub fn set_zoom(&self, factor: f64) -> Result<(), String> {
        self.inner.zoom.set(factor);
        unsafe { (self.inner.api.webkit_web_view_set_zoom_level)(self.inner.view, factor) };
        Ok(())
    }

    pub fn zoom(&self) -> f64 {
        self.inner.zoom.get()
    }

    pub fn set_user_agent(&self, agent: &str) -> Result<(), String> {
        let api = self.inner.api;
        let agent = cstring(agent);
        unsafe {
            (api.webkit_settings_set_user_agent)((api.webkit_web_view_get_settings)(self.inner.view), agent.as_ptr())
        };
        Ok(())
    }

    pub fn set_background(&self, color: [u8; 4]) -> Result<(), String> {
        let rgba = [color[0] as f64 / 255.0, color[1] as f64 / 255.0, color[2] as f64 / 255.0, color[3] as f64 / 255.0];
        unsafe { (self.inner.api.webkit_web_view_set_background_color)(self.inner.view, rgba.as_ptr().cast()) };
        Ok(())
    }

    fn cookie_manager(&self) -> *mut c_void {
        unsafe { (self.inner.api.webkit_website_data_manager_get_cookie_manager)(self.inner.manager) }
    }

    pub fn cookies(&self, url: Option<&str>, done: Done<Vec<Cookie>>) {
        let api = self.inner.api;
        let uri = cstring(&url.map(str::to_string).unwrap_or_else(|| self.url()));
        let manager = self.cookie_manager() as usize;
        let call = Box::new(Async(Box::new(move |_, result| {
            let mut error = null_mut();
            let mut list =
                unsafe { (api.webkit_cookie_manager_get_cookies_finish)(manager as *mut c_void, result, &mut error) };
            let mut out = Vec::new();
            unsafe {
                while !list.is_null() {
                    let node = &*(list as *const [*mut c_void; 3]);
                    let cookie = node[0];
                    let stamp = (api.soup_cookie_get_expires)(cookie);
                    let converter =
                        if api.soup3 { api.extra.g_date_time_to_unix } else { api.extra.soup_date_to_time_t };
                    let expires = match (stamp.is_null(), converter) {
                        (false, Some(convert)) => convert(stamp),
                        _ => 0,
                    };
                    let same_site = api.extra.soup_cookie_get_same_site_policy.map_or(1, |policy| policy(cookie)) as u8;
                    out.push(Cookie {
                        name: text_of((api.soup_cookie_get_name)(cookie)),
                        value: text_of((api.soup_cookie_get_value)(cookie)),
                        domain: text_of((api.soup_cookie_get_domain)(cookie)),
                        path: text_of((api.soup_cookie_get_path)(cookie)),
                        expires: (expires > 0).then_some(expires as f64),
                        http_only: (api.soup_cookie_get_http_only)(cookie) != 0,
                        secure: (api.soup_cookie_get_secure)(cookie) != 0,
                        same_site,
                    });
                    list = node[1];
                }
            }
            done(Ok(out));
        })));
        unsafe {
            (api.webkit_cookie_manager_get_cookies)(
                manager as *mut c_void,
                uri.as_ptr(),
                null_mut(),
                on_ready as *const c_void,
                Box::into_raw(call).cast(),
            )
        };
    }

    pub fn set_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        let api = self.inner.api;
        let (name, value, domain, path) =
            (cstring(&cookie.name), cstring(&cookie.value), cstring(&cookie.domain), cstring(&cookie.path));
        unsafe {
            let made = (api.soup_cookie_new)(name.as_ptr(), value.as_ptr(), domain.as_ptr(), path.as_ptr(), -1);
            (api.soup_cookie_set_http_only)(made, cookie.http_only as c_int);
            (api.soup_cookie_set_secure)(made, cookie.secure as c_int);
            (api.webkit_cookie_manager_add_cookie)(self.cookie_manager(), made, null_mut(), null(), null_mut());
        }
        Ok(())
    }

    pub fn delete_cookie(&self, name: &str, domain: &str, path: &str) -> Result<(), String> {
        let api = self.inner.api;
        let (name, domain, path) = (cstring(name), cstring(domain), cstring(path));
        unsafe {
            let made = (api.soup_cookie_new)(name.as_ptr(), c"".as_ptr(), domain.as_ptr(), path.as_ptr(), -1);
            (api.webkit_cookie_manager_delete_cookie)(self.cookie_manager(), made, null_mut(), null(), null_mut());
        }
        Ok(())
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        unsafe {
            (self.inner.api.webkit_website_data_manager_clear)(
                self.inner.manager,
                0x1fff,
                0,
                null_mut(),
                null(),
                null_mut(),
            )
        };
        Ok(())
    }

    pub fn print_pdf(&self, done: Done<Vec<u8>>) {
        let api = self.inner.api;
        let (
            Some(new),
            Some(set_settings),
            Some(print),
            Some(settings_new),
            Some(settings_set),
            Some(settings_printer),
        ) = (
            api.extra.webkit_print_operation_new,
            api.extra.webkit_print_operation_set_print_settings,
            api.extra.webkit_print_operation_print,
            api.extra.gtk_print_settings_new,
            api.extra.gtk_print_settings_set,
            api.extra.gtk_print_settings_set_printer,
        )
        else {
            return done(Err("this WebKitGTK cannot print to PDF".to_string()));
        };
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let file = std::env::temp_dir().join(format!(
            "lwlaf-print-{}-{}.pdf",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let pending = Rc::new(RefCell::new(Some(done)));
        let ended: Rc<dyn Fn(Result<(), String>)> = {
            let (pending, file) = (pending.clone(), file.clone());
            Rc::new(move |result| {
                if let Some(done) = pending.borrow_mut().take() {
                    done(result.and_then(|_| std::fs::read(&file).map_err(|e| e.to_string())));
                    let _ = std::fs::remove_file(&file);
                }
            })
        };
        unsafe {
            let settings = settings_new();
            let uri = cstring(&format!("file://{}", file.to_string_lossy()));
            settings_printer(settings, c"Print to File".as_ptr());
            settings_set(settings, c"output-file-format".as_ptr(), c"pdf".as_ptr());
            settings_set(settings, c"output-uri".as_ptr(), uri.as_ptr());
            let operation = new(self.inner.view);
            set_settings(operation, settings);
            let finished: Callback<bool> = {
                let ended = ended.clone();
                Box::new(move |_| ended(Ok(())))
            };
            let failed: Callback<bool> = Box::new(move |_| ended(Err("the page could not be printed".to_string())));
            connect(api, operation, "finished", on_finished as *const c_void, leak(finished));
            connect(api, operation, "failed", on_failed as *const c_void, leak(failed));
            print(operation);
        }
    }

    pub fn open_devtools(&self) -> Result<(), String> {
        let api = self.inner.api;
        unsafe { (api.webkit_web_inspector_show)((api.webkit_web_view_get_inspector)(self.inner.view)) };
        Ok(())
    }

    pub fn close(&self) {
        let api = self.inner.api;
        unsafe { (api.gtk_widget_destroy)(self.inner.view) };
    }
}
