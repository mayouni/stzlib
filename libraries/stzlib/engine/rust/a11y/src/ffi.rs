//! What a11y.rs calls outside Rust, declared by hand: the Windows loader (kernel32), ShowWindow (user32), and the
//! AccessKit entry points it finds in accesskit.dll at run time, typed from the vendored `include/accesskit.h`
//! (accesskit-c 0.22.3). Nothing of AccessKit is linked: the DLL is loaded by path, as the Zig loads it.

use std::ffi::{c_char, c_int, c_void};

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LoadLibraryW(file_name: *const u16) -> *mut c_void;
    pub fn GetProcAddress(module: *mut c_void, proc_name: *const c_char) -> *mut c_void;
    pub fn FreeLibrary(module: *mut c_void) -> c_int;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn ShowWindow(hwnd: *mut c_void, cmd_show: c_int) -> c_int;
}

/// SW_HIDE and SW_SHOW (WinUser.h)
pub const SW_HIDE: c_int = 0;
pub const SW_SHOW: c_int = 5;

/// accesskit_rect (accesskit.h line 941)
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

// accesskit_role and accesskit_action are uint8_t (accesskit.h lines 149 and 485); the values are the enumerators'
// positions in `enum accesskit_role` (line 278) and `enum accesskit_action` (line 64).
pub const ROLE_TEXT_RUN: u8 = 1;
pub const ROLE_IMAGE: u8 = 4;
pub const ROLE_LINK: u8 = 5;
pub const ROLE_LIST_ITEM: u8 = 7;
pub const ROLE_PARAGRAPH: u8 = 13;
pub const ROLE_CHECK_BOX: u8 = 15;
pub const ROLE_RADIO_BUTTON: u8 = 16;
pub const ROLE_TEXT_INPUT: u8 = 17;
pub const ROLE_BUTTON: u8 = 18;
pub const ROLE_LIST: u8 = 24;
pub const ROLE_DIALOG: u8 = 66;
pub const ROLE_GROUP: u8 = 78;
pub const ROLE_HEADING: u8 = 80;
pub const ROLE_SPLITTER: u8 = 115;
pub const ROLE_STATUS: u8 = 116;
pub const ROLE_TAB: u8 = 120;
pub const ROLE_TAB_LIST: u8 = 121;
pub const ROLE_TOOLBAR: u8 = 127;
pub const ROLE_WINDOW: u8 = 133;
pub const ACTION_CLICK: u8 = 0;
pub const ACTION_FOCUS: u8 = 1;

pub type NodeNew = unsafe extern "C" fn(role: u8) -> *mut c_void;
pub type NodeFree = unsafe extern "C" fn(node: *mut c_void);
pub type NodeSetText = unsafe extern "C" fn(node: *mut c_void, value: *const c_char);
pub type NodeSetBounds = unsafe extern "C" fn(node: *mut c_void, value: Rect);
pub type NodePushChild = unsafe extern "C" fn(node: *mut c_void, child: u64);
pub type NodeAddAction = unsafe extern "C" fn(node: *mut c_void, action: u8);
pub type TreeNew = unsafe extern "C" fn(root: u64) -> *mut c_void;
pub type UpdateWithFocus = unsafe extern "C" fn(focus: u64) -> *mut c_void;
pub type UpdateWithCapacityAndFocus = unsafe extern "C" fn(capacity: usize, focus: u64) -> *mut c_void;
pub type UpdatePushNode = unsafe extern "C" fn(update: *mut c_void, id: u64, node: *mut c_void);
pub type UpdateSetTree = unsafe extern "C" fn(update: *mut c_void, tree: *mut c_void);
pub type UpdateFree = unsafe extern "C" fn(update: *mut c_void);
/// accesskit_activation_handler_callback and accesskit_tree_update_factory (lines 1110 and 1113)
pub type UpdateFactory = unsafe extern "C" fn(userdata: *mut c_void) -> *mut c_void;
/// accesskit_action_handler_callback (line 1120)
pub type ActionHandler = unsafe extern "C" fn(request: *mut c_void, userdata: *mut c_void);
pub type AdapterNew = unsafe extern "C" fn(
    hwnd: *mut c_void,
    activation_handler: Option<UpdateFactory>,
    activation_userdata: *mut c_void,
    action_handler: Option<ActionHandler>,
    action_userdata: *mut c_void,
) -> *mut c_void;
pub type AdapterFree = unsafe extern "C" fn(adapter: *mut c_void);
pub type AdapterUpdateIfActive =
    unsafe extern "C" fn(adapter: *mut c_void, factory: Option<UpdateFactory>, userdata: *mut c_void) -> *mut c_void;
pub type QueuedEventsRaise = unsafe extern "C" fn(events: *mut c_void);
