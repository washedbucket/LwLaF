//! This file holds the raw type definitions for the Windows WebView2 COM interface. It declares the basic Windows types, the structures and enumerations that WebView2 uses, and the interface layouts needed to call it. The file allows names that do not follow Rust style because they must match the Windows headers.
//!
//!
//! - Basic aliases: `HRESULT`, `BOOL`, `HWND`, `PCWSTR`, `PWSTR`.
//! - `GUID`, `POINT`, `RECT`, `VARIANT`: Windows structures.
//! - `COREWEBVIEW2_*` types: enumerations for downloads, cookies, permissions, process failures, resource contexts, colours and other WebView2 values.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, dead_code, clippy::upper_case_acronyms)]

use std::ffi::c_void;

pub type HRESULT = i32;
pub type BOOL = i32;
pub type HWND = isize;
pub type PCWSTR = *const u16;
pub type PWSTR = *mut u16;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct VARIANT(pub [u64; 3]);

pub type COREWEBVIEW2_BROWSING_DATA_KINDS = i32;
pub type COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT = i32;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct COREWEBVIEW2_COLOR {
    pub A: u8,
    pub R: u8,
    pub G: u8,
    pub B: u8,
}
pub type COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND = i32;
pub type COREWEBVIEW2_COOKIE_SAME_SITE_KIND = i32;
pub type COREWEBVIEW2_DEFAULT_DOWNLOAD_DIALOG_CORNER_ALIGNMENT = i32;
pub type COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON = i32;
pub type COREWEBVIEW2_DOWNLOAD_STATE = i32;
pub type COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND = i32;
pub type COREWEBVIEW2_MOVE_FOCUS_REASON = i32;
pub type COREWEBVIEW2_PREFERRED_COLOR_SCHEME = i32;
pub type COREWEBVIEW2_PROCESS_FAILED_KIND = i32;
pub type COREWEBVIEW2_WEB_ERROR_STATUS = i32;
pub type COREWEBVIEW2_WEB_RESOURCE_CONTEXT = i32;
pub type COREWEBVIEW2_PERMISSION_KIND = i32;
pub type COREWEBVIEW2_PERMISSION_STATE = i32;
pub type COREWEBVIEW2_TRACKING_PREVENTION_LEVEL = i32;

#[repr(C)]
pub struct IUnknownVtbl {
    pub QueryInterface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
pub struct ICoreWebView2Environment_Vtbl {
    pub base__: IUnknownVtbl,
    pub CreateCoreWebView2Controller: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> HRESULT,
    pub CreateWebResourceResponse:
        unsafe extern "system" fn(*mut c_void, *mut c_void, i32, PCWSTR, PCWSTR, *mut *mut c_void) -> HRESULT,
    pub BrowserVersionString: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub add_NewBrowserVersionAvailable: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_NewBrowserVersionAvailable: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment2_Vtbl {
    pub base__: ICoreWebView2Environment_Vtbl,
    pub CreateWebResourceRequest:
        unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, *mut c_void, PCWSTR, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment3_Vtbl {
    pub base__: ICoreWebView2Environment2_Vtbl,
    pub CreateCoreWebView2CompositionController: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> HRESULT,
    pub CreateCoreWebView2PointerInfo: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment4_Vtbl {
    pub base__: ICoreWebView2Environment3_Vtbl,
    pub GetAutomationProviderForWindow: unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment5_Vtbl {
    pub base__: ICoreWebView2Environment4_Vtbl,
    pub add_BrowserProcessExited: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_BrowserProcessExited: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment6_Vtbl {
    pub base__: ICoreWebView2Environment5_Vtbl,
    pub CreatePrintSettings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment7_Vtbl {
    pub base__: ICoreWebView2Environment6_Vtbl,
    pub UserDataFolder: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment8_Vtbl {
    pub base__: ICoreWebView2Environment7_Vtbl,
    pub add_ProcessInfosChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ProcessInfosChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub GetProcessInfos: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment9_Vtbl {
    pub base__: ICoreWebView2Environment8_Vtbl,
    pub CreateContextMenuItem: unsafe extern "system" fn(
        *mut c_void,
        PCWSTR,
        *mut c_void,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND,
        *mut *mut c_void,
    ) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Environment10_Vtbl {
    pub base__: ICoreWebView2Environment9_Vtbl,
    pub CreateCoreWebView2ControllerOptions: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub CreateCoreWebView2ControllerWithOptions:
        unsafe extern "system" fn(*mut c_void, HWND, *mut c_void, *mut c_void) -> HRESULT,
    pub CreateCoreWebView2CompositionControllerWithOptions:
        unsafe extern "system" fn(*mut c_void, HWND, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2ControllerOptions_Vtbl {
    pub base__: IUnknownVtbl,
    pub ProfileName: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetProfileName: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub IsInPrivateModeEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsInPrivateModeEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Controller_Vtbl {
    pub base__: IUnknownVtbl,
    pub IsVisible: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsVisible: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub Bounds: unsafe extern "system" fn(*mut c_void, *mut RECT) -> HRESULT,
    pub SetBounds: unsafe extern "system" fn(*mut c_void, RECT) -> HRESULT,
    pub ZoomFactor: unsafe extern "system" fn(*mut c_void, *mut f64) -> HRESULT,
    pub SetZoomFactor: unsafe extern "system" fn(*mut c_void, f64) -> HRESULT,
    pub add_ZoomFactorChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ZoomFactorChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub SetBoundsAndZoomFactor: unsafe extern "system" fn(*mut c_void, RECT, f64) -> HRESULT,
    pub MoveFocus: unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_MOVE_FOCUS_REASON) -> HRESULT,
    pub add_MoveFocusRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_MoveFocusRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_GotFocus: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_GotFocus: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_LostFocus: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_LostFocus: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_AcceleratorKeyPressed: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_AcceleratorKeyPressed: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub ParentWindow: unsafe extern "system" fn(*mut c_void, *mut HWND) -> HRESULT,
    pub SetParentWindow: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
    pub NotifyParentWindowPositionChanged: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub Close: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub CoreWebView2: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Controller2_Vtbl {
    pub base__: ICoreWebView2Controller_Vtbl,
    pub DefaultBackgroundColor: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_COLOR) -> HRESULT,
    pub SetDefaultBackgroundColor: unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_COLOR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_Vtbl {
    pub base__: IUnknownVtbl,
    pub Settings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub Source: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub Navigate: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub NavigateToString: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub add_NavigationStarting: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_NavigationStarting: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_ContentLoading: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ContentLoading: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_SourceChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_SourceChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_HistoryChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_HistoryChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_NavigationCompleted: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_NavigationCompleted: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_FrameNavigationStarting: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_FrameNavigationStarting: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_FrameNavigationCompleted: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_FrameNavigationCompleted: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_ScriptDialogOpening: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ScriptDialogOpening: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_PermissionRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_PermissionRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_ProcessFailed: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ProcessFailed: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub AddScriptToExecuteOnDocumentCreated: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    pub RemoveScriptToExecuteOnDocumentCreated: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub ExecuteScript: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    pub CapturePreview: unsafe extern "system" fn(
        *mut c_void,
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT,
        *mut c_void,
        *mut c_void,
    ) -> HRESULT,
    pub Reload: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub PostWebMessageAsJson: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub PostWebMessageAsString: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub add_WebMessageReceived: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_WebMessageReceived: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub CallDevToolsProtocolMethod: unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, *mut c_void) -> HRESULT,
    pub BrowserProcessId: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    pub CanGoBack: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub CanGoForward: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub GoBack: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub GoForward: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub GetDevToolsProtocolEventReceiver: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut *mut c_void) -> HRESULT,
    pub Stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub add_NewWindowRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_NewWindowRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_DocumentTitleChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_DocumentTitleChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub DocumentTitle: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub AddHostObjectToScript: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut VARIANT) -> HRESULT,
    pub RemoveHostObjectFromScript: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub OpenDevToolsWindow: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub add_ContainsFullScreenElementChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ContainsFullScreenElementChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub ContainsFullScreenElement: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub add_WebResourceRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_WebResourceRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub AddWebResourceRequestedFilter:
        unsafe extern "system" fn(*mut c_void, PCWSTR, COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> HRESULT,
    pub RemoveWebResourceRequestedFilter:
        unsafe extern "system" fn(*mut c_void, PCWSTR, COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> HRESULT,
    pub add_WindowCloseRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_WindowCloseRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_2_Vtbl {
    pub base__: ICoreWebView2_Vtbl,
    pub add_WebResourceResponseReceived: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_WebResourceResponseReceived: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub NavigateWithWebResourceRequest: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub add_DOMContentLoaded: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_DOMContentLoaded: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub CookieManager: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub Environment: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_3_Vtbl {
    pub base__: ICoreWebView2_2_Vtbl,
    pub TrySuspend: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub Resume: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub IsSuspended: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetVirtualHostNameToFolderMapping:
        unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND) -> HRESULT,
    pub ClearVirtualHostNameToFolderMapping: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_4_Vtbl {
    pub base__: ICoreWebView2_3_Vtbl,
    pub add_FrameCreated: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_FrameCreated: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_DownloadStarting: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_DownloadStarting: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_5_Vtbl {
    pub base__: ICoreWebView2_4_Vtbl,
    pub add_ClientCertificateRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ClientCertificateRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_6_Vtbl {
    pub base__: ICoreWebView2_5_Vtbl,
    pub OpenTaskManagerWindow: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_7_Vtbl {
    pub base__: ICoreWebView2_6_Vtbl,
    pub PrintToPdf: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_8_Vtbl {
    pub base__: ICoreWebView2_7_Vtbl,
    pub add_IsMutedChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_IsMutedChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub IsMuted: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsMuted: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub add_IsDocumentPlayingAudioChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_IsDocumentPlayingAudioChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub IsDocumentPlayingAudio: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_9_Vtbl {
    pub base__: ICoreWebView2_8_Vtbl,
    pub add_IsDefaultDownloadDialogOpenChanged:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_IsDefaultDownloadDialogOpenChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub IsDefaultDownloadDialogOpen: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub OpenDefaultDownloadDialog: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub CloseDefaultDownloadDialog: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub DefaultDownloadDialogCornerAlignment:
        unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_DEFAULT_DOWNLOAD_DIALOG_CORNER_ALIGNMENT) -> HRESULT,
    pub SetDefaultDownloadDialogCornerAlignment:
        unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_DEFAULT_DOWNLOAD_DIALOG_CORNER_ALIGNMENT) -> HRESULT,
    pub DefaultDownloadDialogMargin: unsafe extern "system" fn(*mut c_void, *mut POINT) -> HRESULT,
    pub SetDefaultDownloadDialogMargin: unsafe extern "system" fn(*mut c_void, POINT) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_10_Vtbl {
    pub base__: ICoreWebView2_9_Vtbl,
    pub add_BasicAuthenticationRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_BasicAuthenticationRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_11_Vtbl {
    pub base__: ICoreWebView2_10_Vtbl,
    pub CallDevToolsProtocolMethodForSession:
        unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, PCWSTR, *mut c_void) -> HRESULT,
    pub add_ContextMenuRequested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_ContextMenuRequested: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_12_Vtbl {
    pub base__: ICoreWebView2_11_Vtbl,
    pub add_StatusBarTextChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_StatusBarTextChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub StatusBarText: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2_13_Vtbl {
    pub base__: ICoreWebView2_12_Vtbl,
    pub Profile: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Settings_Vtbl {
    pub base__: IUnknownVtbl,
    pub IsScriptEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsScriptEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub IsWebMessageEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsWebMessageEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub AreDefaultScriptDialogsEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetAreDefaultScriptDialogsEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub IsStatusBarEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsStatusBarEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub AreDevToolsEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetAreDevToolsEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub AreDefaultContextMenusEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetAreDefaultContextMenusEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub AreHostObjectsAllowed: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetAreHostObjectsAllowed: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub IsZoomControlEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsZoomControlEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub IsBuiltInErrorPageEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsBuiltInErrorPageEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Settings2_Vtbl {
    pub base__: ICoreWebView2Settings_Vtbl,
    pub UserAgent: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetUserAgent: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile_Vtbl {
    pub base__: IUnknownVtbl,
    pub ProfileName: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub IsInPrivateModeEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub ProfilePath: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub DefaultDownloadFolderPath: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetDefaultDownloadFolderPath: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub PreferredColorScheme:
        unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_PREFERRED_COLOR_SCHEME) -> HRESULT,
    pub SetPreferredColorScheme: unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_PREFERRED_COLOR_SCHEME) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile2_Vtbl {
    pub base__: ICoreWebView2Profile_Vtbl,
    pub ClearBrowsingData:
        unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_BROWSING_DATA_KINDS, *mut c_void) -> HRESULT,
    pub ClearBrowsingDataInTimeRange:
        unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_BROWSING_DATA_KINDS, f64, f64, *mut c_void) -> HRESULT,
    pub ClearBrowsingDataAll: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2CookieManager_Vtbl {
    pub base__: IUnknownVtbl,
    pub CreateCookie:
        unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, PCWSTR, PCWSTR, *mut *mut c_void) -> HRESULT,
    pub CopyCookie: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT,
    pub GetCookies: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    pub AddOrUpdateCookie: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub DeleteCookie: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub DeleteCookies: unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR) -> HRESULT,
    pub DeleteCookiesWithDomainAndPath: unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, PCWSTR) -> HRESULT,
    pub DeleteAllCookies: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Cookie_Vtbl {
    pub base__: IUnknownVtbl,
    pub Name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub Value: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetValue: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub Domain: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub Path: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub Expires: unsafe extern "system" fn(*mut c_void, *mut f64) -> HRESULT,
    pub SetExpires: unsafe extern "system" fn(*mut c_void, f64) -> HRESULT,
    pub IsHttpOnly: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsHttpOnly: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub SameSite: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_COOKIE_SAME_SITE_KIND) -> HRESULT,
    pub SetSameSite: unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_COOKIE_SAME_SITE_KIND) -> HRESULT,
    pub IsSecure: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsSecure: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub IsSession: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2CookieList_Vtbl {
    pub base__: IUnknownVtbl,
    pub Count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    pub GetValueAtIndex: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2EnvironmentOptions_Vtbl {
    pub base__: IUnknownVtbl,
    pub AdditionalBrowserArguments: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetAdditionalBrowserArguments: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub Language: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetLanguage: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub TargetCompatibleBrowserVersion: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetTargetCompatibleBrowserVersion: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub AllowSingleSignOnUsingOSPrimaryAccount: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetAllowSingleSignOnUsingOSPrimaryAccount: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2EnvironmentOptions4_Vtbl {
    pub base__: IUnknownVtbl,
    pub GetCustomSchemeRegistrations:
        unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut *mut c_void) -> HRESULT,
    pub SetCustomSchemeRegistrations: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2CustomSchemeRegistration_Vtbl {
    pub base__: IUnknownVtbl,
    pub SchemeName: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub TreatAsSecure: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetTreatAsSecure: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub GetAllowedOrigins: unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut PWSTR) -> HRESULT,
    pub SetAllowedOrigins: unsafe extern "system" fn(*mut c_void, u32, *const PCWSTR) -> HRESULT,
    pub HasAuthorityComponent: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetHasAuthorityComponent: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2StringCollection_Vtbl {
    pub base__: IUnknownVtbl,
    pub Count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    pub GetValueAtIndex: unsafe extern "system" fn(*mut c_void, u32, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2NavigationStartingEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub Uri: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub IsUserInitiated: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub IsRedirected: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub RequestHeaders: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub Cancel: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetCancel: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub NavigationId: unsafe extern "system" fn(*mut c_void, *mut u64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2NavigationCompletedEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub IsSuccess: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub WebErrorStatus: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_WEB_ERROR_STATUS) -> HRESULT,
    pub NavigationId: unsafe extern "system" fn(*mut c_void, *mut u64) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2NewWindowRequestedEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub Uri: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetNewWindow: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub NewWindow: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub SetHandled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub Handled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub IsUserInitiated: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub GetDeferral: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub WindowFeatures: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2WebMessageReceivedEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub Source: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub WebMessageAsJson: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub TryGetWebMessageAsString: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2ProcessFailedEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub ProcessFailedKind: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_PROCESS_FAILED_KIND) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2WebResourceRequestedEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub Request: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub Response: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub SetResponse: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub GetDeferral: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub ResourceContext: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2WebResourceRequest_Vtbl {
    pub base__: IUnknownVtbl,
    pub Uri: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetUri: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub Method: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetMethod: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub Content: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub SetContent: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub Headers: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2WebResourceResponse_Vtbl {
    pub base__: IUnknownVtbl,
    pub Content: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub SetContent: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub Headers: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub StatusCode: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
    pub SetStatusCode: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    pub ReasonPhrase: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetReasonPhrase: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2HttpRequestHeaders_Vtbl {
    pub base__: IUnknownVtbl,
    pub GetHeader: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut PWSTR) -> HRESULT,
    pub GetHeaders: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut *mut c_void) -> HRESULT,
    pub Contains: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut BOOL) -> HRESULT,
    pub SetHeader: unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR) -> HRESULT,
    pub RemoveHeader: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub GetIterator: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2HttpResponseHeaders_Vtbl {
    pub base__: IUnknownVtbl,
    pub AppendHeader: unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR) -> HRESULT,
    pub Contains: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut BOOL) -> HRESULT,
    pub GetHeader: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut PWSTR) -> HRESULT,
    pub GetHeaders: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut *mut c_void) -> HRESULT,
    pub GetIterator: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2HttpHeadersCollectionIterator_Vtbl {
    pub base__: IUnknownVtbl,
    pub GetCurrentHeader: unsafe extern "system" fn(*mut c_void, *mut PWSTR, *mut PWSTR) -> HRESULT,
    pub HasCurrentHeader: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub MoveNext: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Deferral_Vtbl {
    pub base__: IUnknownVtbl,
    pub Complete: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2DownloadStartingEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub DownloadOperation: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    pub Cancel: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetCancel: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub ResultFilePath: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub SetResultFilePath: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub Handled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetHandled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub GetDeferral: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2DownloadOperation_Vtbl {
    pub base__: IUnknownVtbl,
    pub add_BytesReceivedChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_BytesReceivedChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_EstimatedEndTimeChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_EstimatedEndTimeChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub add_StateChanged: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    pub remove_StateChanged: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
    pub Uri: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub ContentDisposition: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub MimeType: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub TotalBytesToReceive: unsafe extern "system" fn(*mut c_void, *mut i64) -> HRESULT,
    pub BytesReceived: unsafe extern "system" fn(*mut c_void, *mut i64) -> HRESULT,
    pub EstimatedEndTime: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub ResultFilePath: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub State: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_DOWNLOAD_STATE) -> HRESULT,
    pub InterruptReason: unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> HRESULT,
    pub Cancel: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub Pause: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub Resume: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub CanResume: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2NavigationStartingEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2NavigationCompletedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2NewWindowRequestedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2DocumentTitleChangedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2WebMessageReceivedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2ProcessFailedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2WebResourceRequestedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2DownloadStartingEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2SourceChangedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2StateChangedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2BytesReceivedChangedEventHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2CreateCoreWebView2ControllerCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2ExecuteScriptCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, PCWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, PCWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2GetCookiesCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2PrintToPdfCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2CallDevToolsProtocolMethodCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, PCWSTR) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2SourceChangedEventArgs_Vtbl {
    pub base__: IUnknownVtbl,
    pub IsNewDocument: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
}

pub const IID_ICoreWebView2Environment: GUID =
    GUID { data1: 0xb96d755e, data2: 0x0319, data3: 0x4e92, data4: [0xa2, 0x96, 0x23, 0x43, 0x6f, 0x46, 0xa1, 0xfc] };
pub const IID_ICoreWebView2Environment2: GUID =
    GUID { data1: 0x41f3632b, data2: 0x5ef4, data3: 0x404f, data4: [0xad, 0x82, 0x2d, 0x60, 0x6c, 0x5a, 0x9a, 0x21] };
pub const IID_ICoreWebView2Environment3: GUID =
    GUID { data1: 0x80a22ae3, data2: 0xbe7c, data3: 0x4ce2, data4: [0xaf, 0xe1, 0x5a, 0x50, 0x05, 0x6c, 0xde, 0xeb] };
pub const IID_ICoreWebView2Environment4: GUID =
    GUID { data1: 0x20944379, data2: 0x6dcf, data3: 0x41d6, data4: [0xa0, 0xa0, 0xab, 0xc0, 0xfc, 0x50, 0xde, 0x0d] };
pub const IID_ICoreWebView2Environment5: GUID =
    GUID { data1: 0x319e423d, data2: 0xe0d7, data3: 0x4b8d, data4: [0x92, 0x54, 0xae, 0x94, 0x75, 0xde, 0x9b, 0x17] };
pub const IID_ICoreWebView2Environment6: GUID =
    GUID { data1: 0xe59ee362, data2: 0xacbd, data3: 0x4857, data4: [0x9a, 0x8e, 0xd3, 0x64, 0x4d, 0x94, 0x59, 0xa9] };
pub const IID_ICoreWebView2Environment7: GUID =
    GUID { data1: 0x43c22296, data2: 0x3bbd, data3: 0x43a4, data4: [0x9c, 0x00, 0x5c, 0x0d, 0xf6, 0xdd, 0x29, 0xa2] };
pub const IID_ICoreWebView2Environment8: GUID =
    GUID { data1: 0xd6eb91dd, data2: 0xc3d2, data3: 0x45e5, data4: [0xbd, 0x29, 0x6d, 0xc2, 0xbc, 0x4d, 0xe9, 0xcf] };
pub const IID_ICoreWebView2Environment9: GUID =
    GUID { data1: 0xf06f41bf, data2: 0x4b5a, data3: 0x49d8, data4: [0xb9, 0xf6, 0xfa, 0x16, 0xcd, 0x29, 0xf2, 0x74] };
pub const IID_ICoreWebView2Environment10: GUID =
    GUID { data1: 0xee0eb9df, data2: 0x6f12, data3: 0x46ce, data4: [0xb5, 0x3f, 0x3f, 0x47, 0xb9, 0xc9, 0x28, 0xe0] };
pub const IID_ICoreWebView2ControllerOptions: GUID =
    GUID { data1: 0x12aae616, data2: 0x8ccb, data3: 0x44ec, data4: [0xbc, 0xb3, 0xeb, 0x18, 0x31, 0x88, 0x16, 0x35] };
pub const IID_ICoreWebView2Controller: GUID =
    GUID { data1: 0x4d00c0d1, data2: 0x9434, data3: 0x4eb6, data4: [0x80, 0x78, 0x86, 0x97, 0xa5, 0x60, 0x33, 0x4f] };
pub const IID_ICoreWebView2Controller2: GUID =
    GUID { data1: 0xc979903e, data2: 0xd4ca, data3: 0x4228, data4: [0x92, 0xeb, 0x47, 0xee, 0x3f, 0xa9, 0x6e, 0xab] };
pub const IID_ICoreWebView2: GUID =
    GUID { data1: 0x76eceacb, data2: 0x0462, data3: 0x4d94, data4: [0xac, 0x83, 0x42, 0x3a, 0x67, 0x93, 0x77, 0x5e] };
pub const IID_ICoreWebView2_2: GUID =
    GUID { data1: 0x9e8f0cf8, data2: 0xe670, data3: 0x4b5e, data4: [0xb2, 0xbc, 0x73, 0xe0, 0x61, 0xe3, 0x18, 0x4c] };
pub const IID_ICoreWebView2_3: GUID =
    GUID { data1: 0xa0d6df20, data2: 0x3b92, data3: 0x416d, data4: [0xaa, 0x0c, 0x43, 0x7a, 0x9c, 0x72, 0x78, 0x57] };
pub const IID_ICoreWebView2_4: GUID =
    GUID { data1: 0x20d02d59, data2: 0x6df2, data3: 0x42dc, data4: [0xbd, 0x06, 0xf9, 0x8a, 0x69, 0x4b, 0x13, 0x02] };
pub const IID_ICoreWebView2_5: GUID =
    GUID { data1: 0xbedb11b8, data2: 0xd63c, data3: 0x11eb, data4: [0xb8, 0xbc, 0x02, 0x42, 0xac, 0x13, 0x00, 0x03] };
pub const IID_ICoreWebView2_6: GUID =
    GUID { data1: 0x499aadac, data2: 0xd92c, data3: 0x4589, data4: [0x8a, 0x75, 0x11, 0x1b, 0xfc, 0x16, 0x77, 0x95] };
pub const IID_ICoreWebView2_7: GUID =
    GUID { data1: 0x79c24d83, data2: 0x09a3, data3: 0x45ae, data4: [0x94, 0x18, 0x48, 0x7f, 0x32, 0xa5, 0x87, 0x40] };
pub const IID_ICoreWebView2_8: GUID =
    GUID { data1: 0xe9632730, data2: 0x6e1e, data3: 0x43ab, data4: [0xb7, 0xb8, 0x7b, 0x2c, 0x9e, 0x62, 0xe0, 0x94] };
pub const IID_ICoreWebView2_9: GUID =
    GUID { data1: 0x4d7b2eab, data2: 0x9fdc, data3: 0x468d, data4: [0xb9, 0x98, 0xa9, 0x26, 0x0b, 0x5e, 0xd6, 0x51] };
pub const IID_ICoreWebView2_10: GUID =
    GUID { data1: 0xb1690564, data2: 0x6f5a, data3: 0x4983, data4: [0x8e, 0x48, 0x31, 0xd1, 0x14, 0x3f, 0xec, 0xdb] };
pub const IID_ICoreWebView2_11: GUID =
    GUID { data1: 0x0be78e56, data2: 0xc193, data3: 0x4051, data4: [0xb9, 0x43, 0x23, 0xb4, 0x60, 0xc0, 0x8b, 0xdb] };
pub const IID_ICoreWebView2_12: GUID =
    GUID { data1: 0x35d69927, data2: 0xbcfa, data3: 0x4566, data4: [0x93, 0x49, 0x6b, 0x3e, 0x0d, 0x15, 0x4c, 0xac] };
pub const IID_ICoreWebView2_13: GUID =
    GUID { data1: 0xf75f09a8, data2: 0x667e, data3: 0x4983, data4: [0x88, 0xd6, 0xc8, 0x77, 0x3f, 0x31, 0x5e, 0x84] };
pub const IID_ICoreWebView2Settings: GUID =
    GUID { data1: 0xe562e4f0, data2: 0xd7fa, data3: 0x43ac, data4: [0x8d, 0x71, 0xc0, 0x51, 0x50, 0x49, 0x9f, 0x00] };
pub const IID_ICoreWebView2Settings2: GUID =
    GUID { data1: 0xee9a0f68, data2: 0xf46c, data3: 0x4e32, data4: [0xac, 0x23, 0xef, 0x8c, 0xac, 0x22, 0x4d, 0x2a] };
pub const IID_ICoreWebView2Profile: GUID =
    GUID { data1: 0x79110ad3, data2: 0xcd5d, data3: 0x4373, data4: [0x8b, 0xc3, 0xc6, 0x06, 0x58, 0xf1, 0x7a, 0x5f] };
pub const IID_ICoreWebView2Profile2: GUID =
    GUID { data1: 0xfa740d4b, data2: 0x5eae, data3: 0x4344, data4: [0xa8, 0xad, 0x74, 0xbe, 0x31, 0x92, 0x53, 0x97] };
pub const IID_ICoreWebView2CookieManager: GUID =
    GUID { data1: 0x177cd9e7, data2: 0xb6f5, data3: 0x451a, data4: [0x94, 0xa0, 0x5d, 0x7a, 0x3a, 0x4c, 0x41, 0x41] };
pub const IID_ICoreWebView2Cookie: GUID =
    GUID { data1: 0xad26d6be, data2: 0x1486, data3: 0x43e6, data4: [0xbf, 0x87, 0xa2, 0x03, 0x40, 0x06, 0xca, 0x21] };
pub const IID_ICoreWebView2CookieList: GUID =
    GUID { data1: 0xf7f6f714, data2: 0x5d2a, data3: 0x43c6, data4: [0x95, 0x03, 0x34, 0x6e, 0xce, 0x02, 0xd1, 0x86] };
pub const IID_ICoreWebView2EnvironmentOptions: GUID =
    GUID { data1: 0x2fde08a8, data2: 0x1e9a, data3: 0x4766, data4: [0x8c, 0x05, 0x95, 0xa9, 0xce, 0xb9, 0xd1, 0xc5] };
pub const IID_ICoreWebView2EnvironmentOptions4: GUID =
    GUID { data1: 0xac52d13f, data2: 0x0d38, data3: 0x475a, data4: [0x9d, 0xca, 0x87, 0x65, 0x80, 0xd6, 0x79, 0x3e] };
pub const IID_ICoreWebView2CustomSchemeRegistration: GUID =
    GUID { data1: 0xd60ac92c, data2: 0x37a6, data3: 0x4b26, data4: [0xa3, 0x9e, 0x95, 0xcf, 0xe5, 0x90, 0x47, 0xbb] };
pub const IID_ICoreWebView2StringCollection: GUID =
    GUID { data1: 0xf41f3f8a, data2: 0xbcc3, data3: 0x11eb, data4: [0x85, 0x29, 0x02, 0x42, 0xac, 0x13, 0x00, 0x03] };
pub const IID_ICoreWebView2NavigationStartingEventArgs: GUID =
    GUID { data1: 0x5b495469, data2: 0xe119, data3: 0x438a, data4: [0x9b, 0x18, 0x76, 0x04, 0xf2, 0x5f, 0x2e, 0x49] };
pub const IID_ICoreWebView2NavigationCompletedEventArgs: GUID =
    GUID { data1: 0x30d68b7d, data2: 0x20d9, data3: 0x4752, data4: [0xa9, 0xca, 0xec, 0x84, 0x48, 0xfb, 0xb5, 0xc1] };
pub const IID_ICoreWebView2NewWindowRequestedEventArgs: GUID =
    GUID { data1: 0x34acb11c, data2: 0xfc37, data3: 0x4418, data4: [0x91, 0x32, 0xf9, 0xc2, 0x1d, 0x1e, 0xaf, 0xb9] };
pub const IID_ICoreWebView2WebMessageReceivedEventArgs: GUID =
    GUID { data1: 0x0f99a40c, data2: 0xe962, data3: 0x4207, data4: [0x9e, 0x92, 0xe3, 0xd5, 0x42, 0xef, 0xf8, 0x49] };
pub const IID_ICoreWebView2ProcessFailedEventArgs: GUID =
    GUID { data1: 0x8155a9a4, data2: 0x1474, data3: 0x4a86, data4: [0x8c, 0xae, 0x15, 0x1b, 0x0f, 0xa6, 0xb8, 0xca] };
pub const IID_ICoreWebView2WebResourceRequestedEventArgs: GUID =
    GUID { data1: 0x453e667f, data2: 0x12c7, data3: 0x49d4, data4: [0xbe, 0x6d, 0xdd, 0xbe, 0x79, 0x56, 0xf5, 0x7a] };
pub const IID_ICoreWebView2WebResourceRequest: GUID =
    GUID { data1: 0x97055cd4, data2: 0x512c, data3: 0x4264, data4: [0x8b, 0x5f, 0xe3, 0xf4, 0x46, 0xce, 0xa6, 0xa5] };
pub const IID_ICoreWebView2WebResourceResponse: GUID =
    GUID { data1: 0xaafcc94f, data2: 0xfa27, data3: 0x48fd, data4: [0x97, 0xdf, 0x83, 0x0e, 0xf7, 0x5a, 0xae, 0xc9] };
pub const IID_ICoreWebView2HttpRequestHeaders: GUID =
    GUID { data1: 0xe86cac0e, data2: 0x5523, data3: 0x465c, data4: [0xb5, 0x36, 0x8f, 0xb9, 0xfc, 0x8c, 0x8c, 0x60] };
pub const IID_ICoreWebView2HttpResponseHeaders: GUID =
    GUID { data1: 0x03c5ff5a, data2: 0x9b45, data3: 0x4a88, data4: [0x88, 0x1c, 0x89, 0xa9, 0xf3, 0x28, 0x61, 0x9c] };
pub const IID_ICoreWebView2HttpHeadersCollectionIterator: GUID =
    GUID { data1: 0x0702fc30, data2: 0xf43b, data3: 0x47bb, data4: [0xab, 0x52, 0xa4, 0x2c, 0xb5, 0x52, 0xad, 0x9f] };
pub const IID_ICoreWebView2Deferral: GUID =
    GUID { data1: 0xc10e7f7b, data2: 0xb585, data3: 0x46f0, data4: [0xa6, 0x23, 0x8b, 0xef, 0xbf, 0x3e, 0x4e, 0xe0] };
pub const IID_ICoreWebView2DownloadStartingEventArgs: GUID =
    GUID { data1: 0xe99bbe21, data2: 0x43e9, data3: 0x4544, data4: [0xa7, 0x32, 0x28, 0x27, 0x64, 0xea, 0xfa, 0x60] };
pub const IID_ICoreWebView2DownloadOperation: GUID =
    GUID { data1: 0x3d6b6cf2, data2: 0xafe1, data3: 0x44c7, data4: [0xa9, 0x95, 0xc6, 0x51, 0x17, 0x71, 0x43, 0x36] };
pub const IID_ICoreWebView2NavigationStartingEventHandler: GUID =
    GUID { data1: 0x9adbe429, data2: 0xf36d, data3: 0x432b, data4: [0x9d, 0xdc, 0xf8, 0x88, 0x1f, 0xbd, 0x76, 0xe3] };
pub const IID_ICoreWebView2NavigationCompletedEventHandler: GUID =
    GUID { data1: 0xd33a35bf, data2: 0x1c49, data3: 0x4f98, data4: [0x93, 0xab, 0x00, 0x6e, 0x05, 0x33, 0xfe, 0x1c] };
pub const IID_ICoreWebView2NewWindowRequestedEventHandler: GUID =
    GUID { data1: 0xd4c185fe, data2: 0xc81c, data3: 0x4989, data4: [0x97, 0xaf, 0x2d, 0x3f, 0xa7, 0xab, 0x56, 0x51] };
pub const IID_ICoreWebView2DocumentTitleChangedEventHandler: GUID =
    GUID { data1: 0xf5f2b923, data2: 0x953e, data3: 0x4042, data4: [0x9f, 0x95, 0xf3, 0xa1, 0x18, 0xe1, 0xaf, 0xd4] };
pub const IID_ICoreWebView2WebMessageReceivedEventHandler: GUID =
    GUID { data1: 0x57213f19, data2: 0x00e6, data3: 0x49fa, data4: [0x8e, 0x07, 0x89, 0x8e, 0xa0, 0x1e, 0xcb, 0xd2] };
pub const IID_ICoreWebView2ProcessFailedEventHandler: GUID =
    GUID { data1: 0x79e0aea4, data2: 0x990b, data3: 0x42d9, data4: [0xaa, 0x1d, 0x0f, 0xcc, 0x2e, 0x5b, 0xc7, 0xf1] };
pub const IID_ICoreWebView2WebResourceRequestedEventHandler: GUID =
    GUID { data1: 0xab00b74c, data2: 0x15f1, data3: 0x4646, data4: [0x80, 0xe8, 0xe7, 0x63, 0x41, 0xd2, 0x5d, 0x71] };
pub const IID_ICoreWebView2DownloadStartingEventHandler: GUID =
    GUID { data1: 0xefedc989, data2: 0xc396, data3: 0x41ca, data4: [0x83, 0xf7, 0x07, 0xf8, 0x45, 0xa5, 0x57, 0x24] };
pub const IID_ICoreWebView2SourceChangedEventHandler: GUID =
    GUID { data1: 0x3c067f9f, data2: 0x5388, data3: 0x4772, data4: [0x8b, 0x48, 0x79, 0xf7, 0xef, 0x1a, 0xb3, 0x7c] };
pub const IID_ICoreWebView2StateChangedEventHandler: GUID =
    GUID { data1: 0x81336594, data2: 0x7ede, data3: 0x4ba9, data4: [0xbf, 0x71, 0xac, 0xf0, 0xa9, 0x5b, 0x58, 0xdd] };
pub const IID_ICoreWebView2BytesReceivedChangedEventHandler: GUID =
    GUID { data1: 0x828e8ab6, data2: 0xd94c, data3: 0x4264, data4: [0x9c, 0xef, 0x52, 0x17, 0x17, 0x0d, 0x62, 0x51] };
pub const IID_ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler: GUID =
    GUID { data1: 0x4e8a3389, data2: 0xc9d8, data3: 0x4bd2, data4: [0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d] };
pub const IID_ICoreWebView2CreateCoreWebView2ControllerCompletedHandler: GUID =
    GUID { data1: 0x6c4819f3, data2: 0xc9b7, data3: 0x4260, data4: [0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c] };
pub const IID_ICoreWebView2ExecuteScriptCompletedHandler: GUID =
    GUID { data1: 0x49511172, data2: 0xcc67, data3: 0x4bca, data4: [0x99, 0x23, 0x13, 0x71, 0x12, 0xf4, 0xc4, 0xcc] };
pub const IID_ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler: GUID =
    GUID { data1: 0xb99369f3, data2: 0x9b11, data3: 0x47b5, data4: [0xbc, 0x6f, 0x8e, 0x78, 0x95, 0xfc, 0xea, 0x17] };
pub const IID_ICoreWebView2GetCookiesCompletedHandler: GUID =
    GUID { data1: 0x5a4f5069, data2: 0x5c15, data3: 0x47c3, data4: [0x86, 0x46, 0xf4, 0xde, 0x1c, 0x11, 0x66, 0x70] };
pub const IID_ICoreWebView2PrintToPdfCompletedHandler: GUID =
    GUID { data1: 0xccf1ef04, data2: 0xfd8e, data3: 0x4d5f, data4: [0xb2, 0xde, 0x09, 0x83, 0xe4, 0x1b, 0x8c, 0x36] };
pub const IID_ICoreWebView2CallDevToolsProtocolMethodCompletedHandler: GUID =
    GUID { data1: 0x5c4889f0, data2: 0x5ef6, data3: 0x4c5a, data4: [0x95, 0x2c, 0xd8, 0xf1, 0xb9, 0x2d, 0x05, 0x74] };
pub const IID_ICoreWebView2SourceChangedEventArgs: GUID =
    GUID { data1: 0x31e0e545, data2: 0x1dba, data3: 0x4266, data4: [0x89, 0x14, 0xf6, 0x38, 0x48, 0xa1, 0xf7, 0xd7] };

#[repr(C)]
pub struct ICoreWebView2EnvironmentOptions6_Vtbl {
    pub base__: IUnknownVtbl,
    pub AreBrowserExtensionsEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetAreBrowserExtensionsEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile3_Vtbl {
    pub base__: ICoreWebView2Profile2_Vtbl,
    pub PreferredTrackingPreventionLevel:
        unsafe extern "system" fn(*mut c_void, *mut COREWEBVIEW2_TRACKING_PREVENTION_LEVEL) -> HRESULT,
    pub SetPreferredTrackingPreventionLevel:
        unsafe extern "system" fn(*mut c_void, COREWEBVIEW2_TRACKING_PREVENTION_LEVEL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile4_Vtbl {
    pub base__: ICoreWebView2Profile3_Vtbl,
    pub SetPermissionState: unsafe extern "system" fn(
        *mut c_void,
        COREWEBVIEW2_PERMISSION_KIND,
        PCWSTR,
        COREWEBVIEW2_PERMISSION_STATE,
        *mut c_void,
    ) -> HRESULT,
    pub GetNonDefaultPermissionSettings: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile5_Vtbl {
    pub base__: ICoreWebView2Profile4_Vtbl,
    pub CookieManager: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile6_Vtbl {
    pub base__: ICoreWebView2Profile5_Vtbl,
    pub IsPasswordAutosaveEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsPasswordAutosaveEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    pub IsGeneralAutofillEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub SetIsGeneralAutofillEnabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2Profile7_Vtbl {
    pub base__: ICoreWebView2Profile6_Vtbl,
    pub AddBrowserExtension: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    pub GetBrowserExtensions: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2BrowserExtension_Vtbl {
    pub base__: IUnknownVtbl,
    pub Id: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub Name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub Remove: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub IsEnabled: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub Enable: unsafe extern "system" fn(*mut c_void, BOOL, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2ProfileAddBrowserExtensionCompletedHandler_Vtbl {
    pub base__: IUnknownVtbl,
    pub Invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

pub const IID_ICoreWebView2EnvironmentOptions6: GUID =
    GUID { data1: 0x57d29cc3, data2: 0xc84f, data3: 0x42a0, data4: [0xb0, 0xe2, 0xef, 0xfb, 0xd5, 0xe1, 0x79, 0xde] };
pub const IID_ICoreWebView2Profile3: GUID =
    GUID { data1: 0xb188e659, data2: 0x5685, data3: 0x4e05, data4: [0xbd, 0xba, 0xfc, 0x64, 0x0e, 0x0f, 0x19, 0x92] };
pub const IID_ICoreWebView2Profile4: GUID =
    GUID { data1: 0x8f4ae680, data2: 0x192e, data3: 0x4ec8, data4: [0x83, 0x3a, 0x21, 0xcf, 0xad, 0xae, 0xf6, 0x28] };
pub const IID_ICoreWebView2Profile5: GUID =
    GUID { data1: 0x2ee5b76e, data2: 0x6e80, data3: 0x4df2, data4: [0xbc, 0xd3, 0xd4, 0xec, 0x33, 0x40, 0xa0, 0x1b] };
pub const IID_ICoreWebView2Profile6: GUID =
    GUID { data1: 0xbd82fa6a, data2: 0x1d65, data3: 0x4c33, data4: [0xb2, 0xb4, 0x03, 0x93, 0x02, 0x0c, 0xc6, 0x1b] };
pub const IID_ICoreWebView2Profile7: GUID =
    GUID { data1: 0x7b4c7906, data2: 0xa1aa, data3: 0x4cb4, data4: [0xb7, 0x23, 0xdb, 0x09, 0xf8, 0x13, 0xd5, 0x41] };
pub const IID_ICoreWebView2BrowserExtension: GUID =
    GUID { data1: 0x7ef7ffa0, data2: 0xfac5, data3: 0x462c, data4: [0xb1, 0x89, 0x3d, 0x9e, 0xdb, 0xe5, 0x75, 0xda] };
pub const IID_ICoreWebView2ProfileAddBrowserExtensionCompletedHandler: GUID =
    GUID { data1: 0xdf1aab27, data2: 0x82b9, data3: 0x4ab6, data4: [0xaa, 0xe8, 0x01, 0x7a, 0x49, 0x39, 0x8c, 0x14] };

#[repr(C)]
pub struct ICoreWebView2WebMessageReceivedEventArgs2_Vtbl {
    pub base__: ICoreWebView2WebMessageReceivedEventArgs_Vtbl,
    pub AdditionalObjects: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2ObjectCollectionView_Vtbl {
    pub base__: IUnknownVtbl,
    pub Count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    pub GetValueAtIndex: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ICoreWebView2File_Vtbl {
    pub base__: IUnknownVtbl,
    pub Path: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
}

pub const IID_ICoreWebView2WebMessageReceivedEventArgs2: GUID =
    GUID { data1: 0x06fc7ab7, data2: 0xc90c, data3: 0x4297, data4: [0x93, 0x89, 0x33, 0xca, 0x01, 0xcf, 0x6d, 0x5e] };
pub const IID_ICoreWebView2ObjectCollectionView: GUID =
    GUID { data1: 0x0f36fd87, data2: 0x4f69, data3: 0x4415, data4: [0x98, 0xda, 0x88, 0x8f, 0x89, 0xfb, 0x9a, 0x33] };
pub const IID_ICoreWebView2File: GUID =
    GUID { data1: 0xf2c19559, data2: 0x6bc1, data3: 0x4583, data4: [0xa7, 0x57, 0x90, 0x02, 0x1b, 0xe9, 0xaf, 0xec] };
