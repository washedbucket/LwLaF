//! This file has the raw bindings to the Objective-C runtime and to the network framework that the macOS backend needs. It declares the runtime calls, creates selectors and classes, and builds the objects for proxy settings. Everything here is unsafe and is only used by the macOS backend.
//!
//!
//! - `Id`, `Sel`, `Class`: pointer aliases for Objective-C objects, selectors and classes.
//! - `Rect`: a rectangle structure.
//! - Runtime declarations: `objc_getClass`, `sel_registerName`, `objc_msgSend`, `objc_allocateClassPair`, `class_addMethod`, `class_addIvar` and related functions.
//! - Network declarations: `nw_endpoint_create_host`, `nw_proxy_config_create_http_connect`, `nw_proxy_config_create_socksv5`.
//! - `sel`, `class`, `ns_string`, `responds`: helpers that wrap the calls.

use crate::Bounds;
use std::ffi::{CStr, CString, c_char, c_void};

pub type Id = *mut c_void;
pub type Sel = *mut c_void;
pub type Class = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[link(name = "objc")]
unsafe extern "C" {
    pub fn objc_getClass(name: *const c_char) -> Id;
    pub fn objc_getProtocol(name: *const c_char) -> Id;
    pub fn sel_registerName(name: *const c_char) -> Sel;
    pub fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    pub fn objc_msgSend_stret();
    pub fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    pub fn objc_registerClassPair(class: Class);
    pub fn class_addMethod(class: Class, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
    pub fn class_addIvar(class: Class, name: *const c_char, size: usize, align: u8, types: *const c_char) -> bool;
    pub fn class_addProtocol(class: Class, protocol: Id) -> bool;
    pub fn class_getInstanceVariable(class: Class, name: *const c_char) -> *mut c_void;
    pub fn ivar_getOffset(ivar: *mut c_void) -> isize;
    pub fn object_getClass(object: Id) -> Class;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {
    static _NSConcreteGlobalBlock: *const c_void;
}

#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "ios")]
#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    pub fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> Id;
    pub fn nw_proxy_config_create_http_connect(endpoint: Id, tls: Id) -> Id;
    pub fn nw_proxy_config_create_socksv5(endpoint: Id) -> Id;
}

pub fn sel(name: &str) -> Sel {
    let name = CString::new(name).unwrap_or_default();
    unsafe { sel_registerName(name.as_ptr()) }
}

pub fn class(name: &str) -> Id {
    let name = CString::new(name).unwrap_or_default();
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn message_pointer() -> unsafe extern "C" fn() {
    objc_msgSend
}

macro_rules! send {
    ($object:expr, $selector:expr $(, $arg:expr => $ty:ty)* ; $ret:ty) => {{
        #[allow(unused_unsafe)]
        unsafe {
            let function: unsafe extern "C" fn($crate::mac::objc::Id, $crate::mac::objc::Sel $(, $ty)*) -> $ret = std::mem::transmute($crate::mac::objc::message_pointer());
            function($object as $crate::mac::objc::Id, $crate::mac::objc::sel($selector) $(, $arg)*)
        }
    }};
}
pub(crate) use send;

pub unsafe fn responds(object: Id, selector: &str) -> bool {
    send!(object, "respondsToSelector:", sel(selector) => Sel; bool)
}

pub fn ns_string(text: &str) -> Id {
    let c = CString::new(text.replace('\0', "")).unwrap_or_default();
    send!(class("NSString"), "stringWithUTF8String:", c.as_ptr() => *const c_char; Id)
}

pub unsafe fn ns_to_string(string: Id) -> String {
    if string.is_null() {
        return String::new();
    }
    let raw = send!(string, "UTF8String"; *const c_char);
    if raw.is_null() { String::new() } else { unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned() }
}

pub fn ns_data(bytes: &[u8]) -> Id {
    send!(class("NSData"), "dataWithBytes:length:", bytes.as_ptr() => *const u8, bytes.len() => usize; Id)
}

pub unsafe fn ns_to_bytes(data: Id) -> Vec<u8> {
    if data.is_null() {
        return Vec::new();
    }
    let (pointer, length) = (send!(data, "bytes"; *const u8), send!(data, "length"; usize));
    if pointer.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec() }
}

pub fn ns_array(items: &[Id]) -> Id {
    send!(class("NSArray"), "arrayWithObjects:count:", items.as_ptr() => *const Id, items.len() => usize; Id)
}

pub unsafe fn ns_array_items(array: Id) -> Vec<Id> {
    if array.is_null() {
        return Vec::new();
    }
    let count = send!(array, "count"; usize);
    (0..count).map(|at| send!(array, "objectAtIndex:", at => usize; Id)).collect()
}

pub fn ns_dictionary(pairs: &[(String, String)]) -> Id {
    let keys: Vec<Id> = pairs.iter().map(|(k, _)| ns_string(k)).collect();
    let values: Vec<Id> = pairs.iter().map(|(_, v)| ns_string(v)).collect();
    send!(class("NSDictionary"), "dictionaryWithObjects:forKeys:count:", values.as_ptr() => *const Id, keys.as_ptr() => *const Id, pairs.len() => usize; Id)
}

pub fn ns_dictionary_keyed(pairs: &[(String, String)]) -> Id {
    let keys: Vec<Id> = pairs.iter().map(|(k, _)| ns_string(k)).collect();
    let values: Vec<Id> = pairs.iter().map(|(_, v)| ns_string(v)).collect();
    send!(class("NSDictionary"), "dictionaryWithObjects:forKeys:count:", values.as_ptr() => *const Id, keys.as_ptr() => *const Id, pairs.len() => usize; Id)
}

pub unsafe fn ns_dictionary_pairs(dictionary: Id) -> Vec<(String, String)> {
    if dictionary.is_null() {
        return Vec::new();
    }
    let keys = send!(dictionary, "allKeys"; Id);
    unsafe { ns_array_items(keys) }
        .into_iter()
        .map(|key| {
            (unsafe { ns_to_string(key) }, unsafe { ns_to_string(send!(dictionary, "objectForKey:", key => Id; Id)) })
        })
        .collect()
}

pub fn retain(object: Id) -> Id {
    send!(object, "retain"; Id)
}

pub fn release(object: Id) {
    send!(object, "release"; ())
}

pub unsafe fn allocate_class(name: &str) -> Class {
    let name = CString::new(name).unwrap_or_default();
    unsafe { objc_allocateClassPair(class("NSObject"), name.as_ptr(), 0) }
}

pub unsafe fn add_method(class: Class, selector: &str, imp: *const c_void, types: &str) {
    let types = CString::new(types).unwrap_or_default();
    unsafe { class_addMethod(class, sel(selector), imp, types.as_ptr()) };
}

pub unsafe fn add_state_ivar(class: Class) {
    unsafe { class_addIvar(class, c"lwlaf_state".as_ptr(), std::mem::size_of::<usize>(), 3, c"^v".as_ptr()) };
}

pub unsafe fn register_class(class: Class) {
    for name in
        ["WKScriptMessageHandler", "WKNavigationDelegate", "WKUIDelegate", "WKURLSchemeHandler", "WKDownloadDelegate"]
    {
        let name = CString::new(name).unwrap_or_default();
        let protocol = unsafe { objc_getProtocol(name.as_ptr()) };
        if !protocol.is_null() {
            unsafe { class_addProtocol(class, protocol) };
        }
    }
    unsafe { objc_registerClassPair(class) };
}

unsafe fn state_slot(object: Id) -> *mut *mut c_void {
    let class = unsafe { object_getClass(object) };
    let ivar = unsafe { class_getInstanceVariable(class, c"lwlaf_state".as_ptr()) };
    unsafe { (object as *mut u8).offset(ivar_getOffset(ivar)) as *mut *mut c_void }
}

pub unsafe fn set_state(object: Id, state: *mut c_void) {
    unsafe { *state_slot(object) = state };
}

pub unsafe fn get_state(object: Id) -> *mut c_void {
    unsafe { *state_slot(object) }
}

pub unsafe fn call_block_value(block: Id, value: isize) {
    let invoke: unsafe extern "C" fn(Id, isize) =
        unsafe { std::mem::transmute(*(block as *const *const c_void).add(2)) };
    unsafe { invoke(block, value) };
}

#[repr(C)]
struct BlockLiteral {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: *const c_void,
    descriptor: *const BlockDescriptor,
    state: *mut c_void,
}

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

static DESCRIPTOR: BlockDescriptor = BlockDescriptor { reserved: 0, size: std::mem::size_of::<BlockLiteral>() };

unsafe extern "C" fn block_invoke(block: *mut BlockLiteral, first: Id, second: Id) {
    let call = unsafe { &mut *((*block).state as *mut Box<dyn FnMut(Id, Id)>) };
    call(first, second);
}

pub fn block(call: impl FnMut(Id, Id) + 'static) -> Id {
    let state: Box<Box<dyn FnMut(Id, Id)>> = Box::new(Box::new(call));
    let literal = Box::new(BlockLiteral {
        isa: unsafe { _NSConcreteGlobalBlock },
        flags: 1 << 28,
        reserved: 0,
        invoke: block_invoke as *const c_void,
        descriptor: &DESCRIPTOR,
        state: Box::into_raw(state).cast(),
    });
    Box::into_raw(literal).cast()
}

pub fn rect_of(bounds: Bounds) -> Rect {
    Rect { x: bounds.x as f64, y: bounds.y as f64, w: bounds.width as f64, h: bounds.height as f64 }
}

#[cfg(target_os = "macos")]
pub unsafe fn bounds_of(view: Id) -> Rect {
    #[cfg(target_arch = "x86_64")]
    {
        let mut out = Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
        let function: unsafe extern "C" fn(*mut Rect, Id, Sel) =
            unsafe { std::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn()) };
        unsafe { function(&mut out, view, sel("bounds")) };
        out
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        send!(view, "bounds"; Rect)
    }
}

#[cfg(target_os = "macos")]
extern "C" fn is_flipped(_: Id, _: Sel) -> bool {
    true
}

#[cfg(target_os = "macos")]
pub fn flipped_class() -> Id {
    use std::sync::OnceLock;
    static CLASS: OnceLock<usize> = OnceLock::new();
    *CLASS.get_or_init(|| unsafe {
        let class = objc_allocateClassPair(class("NSView"), c"LwLaFFlippedView".as_ptr(), 0);
        class_addMethod(class, sel("isFlipped"), is_flipped as *const c_void, c"c@:".as_ptr());
        objc_registerClassPair(class);
        class as usize
    }) as Id
}
