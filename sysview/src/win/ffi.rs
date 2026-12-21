#![allow(clippy::upper_case_acronyms)]
use std::ffi::c_void;

pub type HMODULE = isize;
pub type HKEY = isize;

pub const HKEY_CURRENT_USER: HKEY = 0x8000_0001_u32 as i32 as isize;
pub const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002_u32 as i32 as isize;
pub const RRF_RT_REG_SZ: u32 = 0x0000_0002;
pub const RRF_SUBKEY_WOW6432KEY: u32 = 0x0002_0000;
pub const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> HMODULE;
    pub fn GetProcAddress(module: HMODULE, name: *const u8) -> *mut c_void;
}

#[repr(C)]
pub struct Msg {
    pub hwnd: isize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub x: i32,
    pub y: i32,
    pub private: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *mut c_void,
    ) -> isize;
    pub fn DestroyWindow(hwnd: isize) -> i32;
    pub fn PeekMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32, remove: u32) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegGetValueW(
        key: HKEY,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    pub fn CoTaskMemAlloc(size: usize) -> *mut c_void;
    pub fn CoTaskMemFree(memory: *mut c_void);
}

#[link(name = "shlwapi")]
unsafe extern "system" {
    pub fn SHCreateMemStream(data: *const u8, len: u32) -> *mut c_void;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Safety:
/// `text` is null or ends with a zero.
pub unsafe fn from_wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut len = 0;
    unsafe {
        while *text.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    }
}

/// Safety:
/// `text` came from COM and is freed here.
pub unsafe fn take_wide(text: *mut u16) -> String {
    let out = unsafe { from_wide(text) };
    if !text.is_null() {
        unsafe { CoTaskMemFree(text.cast()) };
    }
    out
}

pub fn co_wide(text: &str) -> *mut u16 {
    let data = wide(text);
    let memory = unsafe { CoTaskMemAlloc(data.len() * 2) }.cast::<u16>();
    if !memory.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), memory, data.len()) };
    }
    memory
}
