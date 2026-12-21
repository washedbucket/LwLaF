use super::abi::*;
use super::ffi::*;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::{NonNull, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

pub const S_OK: HRESULT = 0;
pub const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
pub const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;

const IID_IUNKNOWN: GUID = GUID { data1: 0, data2: 0, data3: 0, data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };

pub fn check(hr: HRESULT) -> Result<(), String> {
    if hr >= 0 { Ok(()) } else { Err(format!("0x{:08x}", hr as u32)) }
}

/// Safety:
/// `raw` points to a COM object whose first field is a table of type `T`.
pub unsafe fn table<'a, T>(raw: *mut c_void) -> &'a T {
    unsafe { &**(raw as *mut *const T) }
}

pub struct Ptr(NonNull<c_void>);

impl Ptr {
    /// Safety:
    /// `raw` is null or a COM object whose reference now belongs to the result.
    pub unsafe fn own(raw: *mut c_void) -> Option<Ptr> {
        NonNull::new(raw).map(Ptr)
    }

    pub fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    pub fn query(&self, iid: &GUID) -> Option<Ptr> {
        let mut out = null_mut();
        let hr = unsafe { (table::<IUnknownVtbl>(self.raw()).QueryInterface)(self.raw(), iid, &mut out) };
        if hr >= 0 { unsafe { Ptr::own(out) } } else { None }
    }
}

impl Clone for Ptr {
    fn clone(&self) -> Ptr {
        unsafe { (table::<IUnknownVtbl>(self.raw()).AddRef)(self.raw()) };
        Ptr(self.0)
    }
}

impl Drop for Ptr {
    fn drop(&mut self) {
        unsafe { (table::<IUnknownVtbl>(self.raw()).Release)(self.raw()) };
    }
}

#[repr(C)]
struct Obj<V: 'static, F> {
    table: &'static V,
    refs: AtomicU32,
    iid: GUID,
    f: F,
}

#[repr(C)]
pub struct PairTable {
    base: IUnknownVtbl,
    invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ResultTable {
    base: IUnknownVtbl,
    invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

unsafe extern "system" fn query<V: 'static, F>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let obj = unsafe { &*(this as *const Obj<V, F>) };
    if unsafe { *iid } == obj.iid || unsafe { *iid } == IID_IUNKNOWN {
        obj.refs.fetch_add(1, Ordering::Relaxed);
        unsafe { *out = this };
        S_OK
    } else {
        unsafe { *out = null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref<V: 'static, F>(this: *mut c_void) -> u32 {
    unsafe { &*(this as *const Obj<V, F>) }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release<V: 'static, F>(this: *mut c_void) -> u32 {
    let left = unsafe { &*(this as *const Obj<V, F>) }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this as *mut Obj<V, F>) });
    }
    left
}

unsafe extern "system" fn invoke_pair<F: FnMut(*mut c_void, *mut c_void) -> HRESULT>(
    this: *mut c_void,
    a: *mut c_void,
    b: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &mut *(this as *mut Obj<PairTable, F>) };
    (obj.f)(a, b)
}

unsafe extern "system" fn invoke_result<F: FnMut(HRESULT, *mut c_void) -> HRESULT>(
    this: *mut c_void,
    code: HRESULT,
    value: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &mut *(this as *mut Obj<ResultTable, F>) };
    (obj.f)(code, value)
}

struct Pair<F>(PhantomData<F>);

impl<F: FnMut(*mut c_void, *mut c_void) -> HRESULT + 'static> Pair<F> {
    const TABLE: PairTable = PairTable {
        base: IUnknownVtbl {
            QueryInterface: query::<PairTable, F>,
            AddRef: add_ref::<PairTable, F>,
            Release: release::<PairTable, F>,
        },
        invoke: invoke_pair::<F>,
    };
}

struct Outcome<F>(PhantomData<F>);

impl<F: FnMut(HRESULT, *mut c_void) -> HRESULT + 'static> Outcome<F> {
    const TABLE: ResultTable = ResultTable {
        base: IUnknownVtbl {
            QueryInterface: query::<ResultTable, F>,
            AddRef: add_ref::<ResultTable, F>,
            Release: release::<ResultTable, F>,
        },
        invoke: invoke_result::<F>,
    };
}

/// An event handler: `Invoke(sender, args)`.
pub fn pair<F: FnMut(*mut c_void, *mut c_void) -> HRESULT + 'static>(iid: GUID, f: F) -> Ptr {
    let obj = Box::new(Obj { table: &Pair::<F>::TABLE, refs: AtomicU32::new(1), iid, f });
    unsafe { Ptr::own(Box::into_raw(obj).cast()) }.expect("a new object is not null")
}

/// A completion handler: `Invoke(errorCode, result)`.
pub fn outcome<F: FnMut(HRESULT, *mut c_void) -> HRESULT + 'static>(iid: GUID, f: F) -> Ptr {
    let obj = Box::new(Obj { table: &Outcome::<F>::TABLE, refs: AtomicU32::new(1), iid, f });
    unsafe { Ptr::own(Box::into_raw(obj).cast()) }.expect("a new object is not null")
}

pub fn borrowed(raw: *mut c_void) -> Option<Ptr> {
    let ptr = unsafe { Ptr::own(raw) }?;
    let kept = ptr.clone();
    std::mem::forget(ptr);
    Some(kept)
}

#[repr(C)]
struct Scheme {
    table: &'static ICoreWebView2CustomSchemeRegistration_Vtbl,
    refs: AtomicU32,
    name: String,
}

unsafe extern "system" fn scheme_query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if unsafe { *iid } == IID_ICoreWebView2CustomSchemeRegistration || unsafe { *iid } == IID_IUNKNOWN {
        unsafe { scheme_add_ref(this) };
        unsafe { *out = this };
        S_OK
    } else {
        unsafe { *out = null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn scheme_add_ref(this: *mut c_void) -> u32 {
    unsafe { &*(this as *const Scheme) }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn scheme_release(this: *mut c_void) -> u32 {
    let left = unsafe { &*(this as *const Scheme) }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this as *mut Scheme) });
    }
    left
}

unsafe extern "system" fn scheme_name(this: *mut c_void, out: *mut PWSTR) -> HRESULT {
    unsafe { *out = co_wide(&(&*(this as *const Scheme)).name) };
    S_OK
}

unsafe extern "system" fn scheme_true(_: *mut c_void, out: *mut BOOL) -> HRESULT {
    unsafe { *out = 1 };
    S_OK
}

unsafe extern "system" fn scheme_set(_: *mut c_void, _: BOOL) -> HRESULT {
    S_OK
}

unsafe extern "system" fn scheme_origins(_: *mut c_void, count: *mut u32, out: *mut *mut PWSTR) -> HRESULT {
    unsafe {
        let list = CoTaskMemAlloc(std::mem::size_of::<PWSTR>()).cast::<PWSTR>();
        *list = co_wide("*");
        *count = 1;
        *out = list;
    }
    S_OK
}

unsafe extern "system" fn scheme_set_origins(_: *mut c_void, _: u32, _: *const PCWSTR) -> HRESULT {
    S_OK
}

static SCHEME_TABLE: ICoreWebView2CustomSchemeRegistration_Vtbl = ICoreWebView2CustomSchemeRegistration_Vtbl {
    base__: IUnknownVtbl { QueryInterface: scheme_query, AddRef: scheme_add_ref, Release: scheme_release },
    SchemeName: scheme_name,
    TreatAsSecure: scheme_true,
    SetTreatAsSecure: scheme_set,
    GetAllowedOrigins: scheme_origins,
    SetAllowedOrigins: scheme_set_origins,
    HasAuthorityComponent: scheme_true,
    SetHasAuthorityComponent: scheme_set,
};

fn scheme(name: &str) -> Ptr {
    let obj = Box::new(Scheme { table: &SCHEME_TABLE, refs: AtomicU32::new(1), name: name.to_string() });
    unsafe { Ptr::own(Box::into_raw(obj).cast()) }.expect("a new object is not null")
}

#[repr(C)]
struct Options {
    primary: &'static ICoreWebView2EnvironmentOptions_Vtbl,
    schemes: &'static ICoreWebView2EnvironmentOptions4_Vtbl,
    extensions: &'static ICoreWebView2EnvironmentOptions6_Vtbl,
    refs: AtomicU32,
    arguments: String,
    registrations: Vec<Ptr>,
    allow_extensions: bool,
}

const SLOT: usize = std::mem::size_of::<usize>();

unsafe fn options_of(this: *mut c_void, index: usize) -> *mut Options {
    unsafe { (this as *mut u8).sub(index * SLOT) as *mut Options }
}

unsafe fn options_query(this: *mut c_void, index: usize, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let obj = unsafe { options_of(this, index) };
    let found = unsafe { *iid };
    let slot = if found == IID_ICoreWebView2EnvironmentOptions || found == IID_IUNKNOWN {
        0
    } else if found == IID_ICoreWebView2EnvironmentOptions4 {
        1
    } else if found == IID_ICoreWebView2EnvironmentOptions6 {
        2
    } else {
        unsafe { *out = null_mut() };
        return E_NOINTERFACE;
    };
    unsafe { &*obj }.refs.fetch_add(1, Ordering::Relaxed);
    unsafe { *out = (obj as *mut u8).add(slot * SLOT) as *mut c_void };
    S_OK
}

unsafe fn options_add_ref(this: *mut c_void, index: usize) -> u32 {
    unsafe { &*options_of(this, index) }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe fn options_release(this: *mut c_void, index: usize) -> u32 {
    let obj = unsafe { options_of(this, index) };
    let left = unsafe { &*obj }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(obj) });
    }
    left
}

macro_rules! slot_functions {
    ($query:ident, $add_ref:ident, $release:ident, $index:expr) => {
        unsafe extern "system" fn $query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
            unsafe { options_query(this, $index, iid, out) }
        }

        unsafe extern "system" fn $add_ref(this: *mut c_void) -> u32 {
            unsafe { options_add_ref(this, $index) }
        }

        unsafe extern "system" fn $release(this: *mut c_void) -> u32 {
            unsafe { options_release(this, $index) }
        }
    };
}

slot_functions!(primary_query, primary_add_ref, primary_release, 0);
slot_functions!(secondary_query, secondary_add_ref, secondary_release, 1);
slot_functions!(third_query, third_add_ref, third_release, 2);

unsafe extern "system" fn arguments(this: *mut c_void, out: *mut PWSTR) -> HRESULT {
    unsafe { *out = co_wide(&(&*options_of(this, 0)).arguments) };
    S_OK
}

unsafe extern "system" fn set_text(_: *mut c_void, _: PCWSTR) -> HRESULT {
    S_OK
}

unsafe extern "system" fn empty_text(_: *mut c_void, out: *mut PWSTR) -> HRESULT {
    unsafe { *out = co_wide("") };
    S_OK
}

unsafe extern "system" fn compatible_version(_: *mut c_void, out: *mut PWSTR) -> HRESULT {
    unsafe { *out = co_wide("100.0.1185.29") };
    S_OK
}

unsafe extern "system" fn no_single_sign_on(_: *mut c_void, out: *mut BOOL) -> HRESULT {
    unsafe { *out = 0 };
    S_OK
}

unsafe extern "system" fn set_single_sign_on(_: *mut c_void, _: BOOL) -> HRESULT {
    S_OK
}

unsafe extern "system" fn get_registrations(this: *mut c_void, count: *mut u32, out: *mut *mut *mut c_void) -> HRESULT {
    let obj = unsafe { &*options_of(this, 1) };
    unsafe {
        let list =
            CoTaskMemAlloc(obj.registrations.len().max(1) * std::mem::size_of::<*mut c_void>()).cast::<*mut c_void>();
        for (at, registration) in obj.registrations.iter().enumerate() {
            let kept = registration.clone();
            *list.add(at) = kept.raw();
            std::mem::forget(kept);
        }
        *count = obj.registrations.len() as u32;
        *out = list;
    }
    S_OK
}

unsafe extern "system" fn set_registrations(_: *mut c_void, _: u32, _: *mut *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn extensions_enabled(this: *mut c_void, out: *mut BOOL) -> HRESULT {
    unsafe { *out = (&*options_of(this, 2)).allow_extensions as BOOL };
    S_OK
}

static PRIMARY_TABLE: ICoreWebView2EnvironmentOptions_Vtbl = ICoreWebView2EnvironmentOptions_Vtbl {
    base__: IUnknownVtbl { QueryInterface: primary_query, AddRef: primary_add_ref, Release: primary_release },
    AdditionalBrowserArguments: arguments,
    SetAdditionalBrowserArguments: set_text,
    Language: empty_text,
    SetLanguage: set_text,
    TargetCompatibleBrowserVersion: compatible_version,
    SetTargetCompatibleBrowserVersion: set_text,
    AllowSingleSignOnUsingOSPrimaryAccount: no_single_sign_on,
    SetAllowSingleSignOnUsingOSPrimaryAccount: set_single_sign_on,
};

static SECONDARY_TABLE: ICoreWebView2EnvironmentOptions4_Vtbl = ICoreWebView2EnvironmentOptions4_Vtbl {
    base__: IUnknownVtbl { QueryInterface: secondary_query, AddRef: secondary_add_ref, Release: secondary_release },
    GetCustomSchemeRegistrations: get_registrations,
    SetCustomSchemeRegistrations: set_registrations,
};

static THIRD_TABLE: ICoreWebView2EnvironmentOptions6_Vtbl = ICoreWebView2EnvironmentOptions6_Vtbl {
    base__: IUnknownVtbl { QueryInterface: third_query, AddRef: third_add_ref, Release: third_release },
    AreBrowserExtensionsEnabled: extensions_enabled,
    SetAreBrowserExtensionsEnabled: set_single_sign_on,
};

pub fn options(arguments: &str, schemes: &[String], extensions: bool) -> Ptr {
    let obj = Box::new(Options {
        primary: &PRIMARY_TABLE,
        schemes: &SECONDARY_TABLE,
        extensions: &THIRD_TABLE,
        refs: AtomicU32::new(1),
        arguments: arguments.to_string(),
        registrations: schemes.iter().map(|name| scheme(name)).collect(),
        allow_extensions: extensions,
    });
    unsafe { Ptr::own(Box::into_raw(obj).cast()) }.expect("a new object is not null")
}
