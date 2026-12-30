//! Small, fixed WebView2 Win32 ABI surface. Offsets follow WebView2.h
//! (stable SDK 1.0.2903.40, x64). QueryInterface checks every version.
//! Skipped slots are opaque, never called. Keep SDK order, including bases.
use windows_core::{HRESULT, IUnknown_Vtbl, imp::define_interface};
use windows_sys::Win32::Foundation::{HWND, RECT};

pub(super) type Raw = *mut std::ffi::c_void;
pub(super) type Text = *const u16;
pub(super) type Load = unsafe extern "system" fn(Text, Text, Raw, Raw) -> HRESULT;
pub(super) type Version = unsafe extern "system" fn(Text, *mut *mut u16) -> HRESULT;
pub(super) type Get = unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT;
pub(super) type Read = unsafe extern "system" fn(Raw, *mut *mut u16) -> HRESULT;
pub(super) type Listen = unsafe extern "system" fn(Raw, Raw, *mut i64) -> HRESULT;
type Put = unsafe extern "system" fn(Raw, i32) -> HRESULT;

define_interface!(
    Environment3,
    EnvironmentTable,
    0x80a22ae3_be7c_4ce2_afe1_5a50056cdeeb
);
#[repr(C)]
pub struct EnvironmentTable {
    unknown: IUnknown_Vtbl,
    environment_and_environment2: [usize; 6],
    pub create_composition: unsafe extern "system" fn(Raw, HWND, Raw) -> HRESULT,
}

define_interface!(
    Composition,
    CompositionTable,
    0x3df9b733_b9ae_4a15_86b4_eb9ee9826469
);
#[repr(C)]
pub struct CompositionTable {
    unknown: IUnknown_Vtbl,
    get_root: usize,
    pub put_root: unsafe extern "system" fn(Raw, Raw) -> HRESULT,
}

define_interface!(
    Controller2,
    ControllerTable,
    0xc979903e_d4ca_4228_92eb_47ee3fa96eab
);
#[repr(C)]
pub struct ControllerTable {
    unknown: IUnknown_Vtbl,
    get_visible: usize,
    pub put_visible: Put,
    get_bounds: usize,
    pub put_bounds: unsafe extern "system" fn(Raw, RECT) -> HRESULT,
    zoom_to_parent: [usize; 16],
    pub moved: unsafe extern "system" fn(Raw) -> HRESULT,
    pub close: unsafe extern "system" fn(Raw) -> HRESULT,
    pub get_webview: Get,
    // Controller2. COREWEBVIEW2_COLOR is a four-byte value. ARGB=0 is transparent.
    get_background: usize,
    pub put_background: unsafe extern "system" fn(Raw, u32) -> HRESULT,
}

define_interface!(
    Browser,
    BrowserTable,
    0x76eceacb_0462_4d94_ac83_423a6793775e
);
#[repr(C)]
pub struct BrowserTable {
    unknown: IUnknown_Vtbl,
    pub get_settings: Get,
    get_source: usize,
    pub navigate: unsafe extern "system" fn(Raw, Text) -> HRESULT,
    navigate_string: usize,
    pub navigation_starting: Listen,
    until_failure: [usize; 17],
    pub process_failed: Listen,
    until_post: [usize; 6],
    pub post_json: unsafe extern "system" fn(Raw, Text) -> HRESULT,
    post_string: usize,
    pub web_message: Listen,
    until_popup: [usize; 9],
    pub new_window: Listen,
}

define_interface!(Browser8, AudioTable, 0xe9632730_6e1e_43ab_b7b8_7b2c9e62e094);
#[repr(C)]
pub struct AudioTable {
    unknown: IUnknown_Vtbl,
    webview_through_7: [usize; 58 + 7 + 5 + 4 + 2 + 1 + 1],
    muted_event_and_getter: [usize; 3],
    pub put_muted: Put,
}

define_interface!(
    Preferences,
    PreferenceTable,
    0xe562e4f0_d7fa_43ac_8d71_c05150499f00
);
#[repr(C)]
pub struct PreferenceTable {
    unknown: IUnknown_Vtbl,
    script_and_web_message: [usize; 5],
    pub dialogs: Put,
    get_status: usize,
    pub status: Put,
    get_dev_tools: usize,
    pub dev_tools: Put,
    get_context: usize,
    pub context: Put,
    get_objects: usize,
    pub host_objects: Put,
    get_zoom: usize,
    pub zoom: Put,
    get_errors: usize,
    pub error_page: Put,
}

define_interface!(
    Message,
    MessageTable,
    0x0f99a40c_e962_4207_9e92_e3d542eff849
);
#[repr(C)]
pub struct MessageTable {
    unknown: IUnknown_Vtbl,
    pub source: Read,
    get_json: usize,
    pub string: Read,
}

define_interface!(
    Navigation,
    NavigationTable,
    0x5b495469_e119_438a_9b18_7604f25f2e49
);
#[repr(C)]
pub struct NavigationTable {
    unknown: IUnknown_Vtbl,
    pub uri: Read,
    flags_headers_and_cancel: [usize; 4],
    pub cancel: Put,
}

define_interface!(Popup, PopupTable, 0x34acb11c_fc37_4418_9132_f9c21d1eafb9);
#[repr(C)]
pub struct PopupTable {
    unknown: IUnknown_Vtbl,
    uri_and_window: [usize; 3],
    pub handled: Put,
}
