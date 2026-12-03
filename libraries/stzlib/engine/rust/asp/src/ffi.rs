//! The clingo C API functions asp.rs calls, declared by hand from vendor/clingo/libclingo/clingo.h (clingo 5.8.3), with
//! the constants read from the same header. Every call is in asp.rs, each with its SAFETY comment.

use std::ffi::{c_char, c_int, c_uint, c_void};

/// clingo_control_t, clingo_model_t, clingo_solve_handle_t: opaque to the caller.
#[repr(C)]
pub struct Control {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Model {
    _private: [u8; 0],
}
#[repr(C)]
pub struct SolveHandle {
    _private: [u8; 0],
}

/// clingo_symbol_t
pub type Symbol = u64;

/// clingo_part_t
#[repr(C)]
pub struct Part {
    pub name: *const c_char,
    pub params: *const Symbol,
    pub size: usize,
}

/// clingo_logger_t: (clingo_warning_t code, char const *message, void *data)
pub type Logger = unsafe extern "C" fn(code: c_int, message: *const c_char, data: *mut c_void);

/// clingo_show_type_shown
pub const SHOW_SHOWN: c_uint = 2;
/// clingo_solve_mode_yield
pub const MODE_YIELD: c_uint = 2;
/// clingo_solve_result_unsatisfiable
pub const RESULT_UNSAT: c_uint = 2;
/// clingo_solve_result_exhausted
pub const RESULT_EXHAUSTED: c_uint = 4;
/// clingo_solve_result_interrupted
pub const RESULT_INTERRUPTED: c_uint = 8;

unsafe extern "C" {
    pub fn clingo_control_new(
        arguments: *const *const c_char,
        arguments_size: usize,
        logger: Option<Logger>,
        logger_data: *mut c_void,
        message_limit: c_uint,
        control: *mut *mut Control,
    ) -> bool;
    pub fn clingo_control_free(control: *mut Control);
    pub fn clingo_control_add(
        control: *mut Control,
        name: *const c_char,
        parameters: *const *const c_char,
        parameters_size: usize,
        program: *const c_char,
    ) -> bool;
    pub fn clingo_control_ground(
        control: *mut Control,
        parts: *const Part,
        parts_size: usize,
        ground_callback: *const c_void,
        ground_callback_data: *mut c_void,
    ) -> bool;
    pub fn clingo_control_solve(
        control: *mut Control,
        mode: c_uint,
        assumptions: *const i32,
        assumptions_size: usize,
        notify: *const c_void,
        data: *mut c_void,
        handle: *mut *mut SolveHandle,
    ) -> bool;
    pub fn clingo_control_interrupt(control: *mut Control);
    pub fn clingo_solve_handle_resume(handle: *mut SolveHandle) -> bool;
    pub fn clingo_solve_handle_model(handle: *mut SolveHandle, model: *mut *const Model) -> bool;
    pub fn clingo_solve_handle_get(handle: *mut SolveHandle, result: *mut c_uint) -> bool;
    pub fn clingo_solve_handle_close(handle: *mut SolveHandle) -> bool;
    pub fn clingo_model_symbols_size(model: *const Model, show: c_uint, size: *mut usize) -> bool;
    pub fn clingo_model_symbols(model: *const Model, show: c_uint, symbols: *mut Symbol, size: usize) -> bool;
    pub fn clingo_symbol_to_string_size(symbol: Symbol, size: *mut usize) -> bool;
    pub fn clingo_symbol_to_string(symbol: Symbol, string: *mut c_char, size: usize) -> bool;
    pub fn clingo_error_message() -> *const c_char;
}
