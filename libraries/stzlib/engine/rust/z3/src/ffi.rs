//! The Z3 C API functions z3.rs calls, declared by hand from vendor/z3/src/api/z3_api.h (Z3 5.3.3). Z3_API is the C
//! calling convention on this target (z3_macros.h: a visibility attribute, or nothing). Z3_config and Z3_context are
//! opaque pointers (DEFINE_TYPE); Z3_error_code is an enum whose first value, Z3_OK, is 0; Z3_error_handler is
//! `void (Z3_context c, Z3_error_code e)` (Z3_DECLARE_CLOSURE). Every call is in z3.rs, each with its SAFETY comment.

use std::ffi::{c_char, c_int, c_uint};

#[repr(C)]
pub struct Config {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Context {
    _private: [u8; 0],
}

/// Z3_OK
pub const OK: c_int = 0;

pub type ErrorHandler = unsafe extern "C" fn(c: *mut Context, e: c_int);

unsafe extern "C" {
    pub fn Z3_mk_config() -> *mut Config;
    pub fn Z3_del_config(c: *mut Config);
    pub fn Z3_set_param_value(c: *mut Config, param_id: *const c_char, param_value: *const c_char);
    pub fn Z3_mk_context(c: *mut Config) -> *mut Context;
    pub fn Z3_del_context(c: *mut Context);
    pub fn Z3_set_error_handler(c: *mut Context, h: Option<ErrorHandler>);
    pub fn Z3_eval_smtlib2_string(c: *mut Context, str: *const c_char) -> *const c_char;
    pub fn Z3_get_error_code(c: *mut Context) -> c_int;
    pub fn Z3_get_error_msg(c: *mut Context, err: c_int) -> *const c_char;
    pub fn Z3_interrupt(c: *mut Context);
    pub fn Z3_global_param_set(param_id: *const c_char, param_value: *const c_char);
    pub fn Z3_get_version(major: *mut c_uint, minor: *mut c_uint, build_number: *mut c_uint, revision_number: *mut c_uint);
}
