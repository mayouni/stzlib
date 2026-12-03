//! The part of GLFW 3.4's C interface window.rs uses, declared by hand from the vendored `include/GLFW/glfw3.h` and
//! `glfw3native.h`; the library is the static one build.rs compiles. No binding generator.

use std::ffi::{c_char, c_double, c_int, c_void};

#[repr(C)]
pub struct GlfwWindow {
    _opaque: [u8; 0],
}

/// GLFWerrorfun (glfw3.h line 1590)
pub type ErrorFun = Option<unsafe extern "C" fn(error_code: c_int, description: *const c_char)>;

// glfw3.h lines 312, 338, 876, 1031, 1140
pub const GLFW_TRUE: c_int = 1;
pub const GLFW_PRESS: c_int = 1;
pub const GLFW_VISIBLE: c_int = 0x0002_0004;
pub const GLFW_CLIENT_API: c_int = 0x0002_2001;
pub const GLFW_NO_API: c_int = 0;

unsafe extern "C" {
    pub fn glfwInit() -> c_int;
    pub fn glfwTerminate();
    pub fn glfwSetErrorCallback(callback: ErrorFun) -> ErrorFun;
    pub fn glfwWindowHint(hint: c_int, value: c_int);
    pub fn glfwCreateWindow(
        width: c_int,
        height: c_int,
        title: *const c_char,
        monitor: *mut c_void,
        share: *mut GlfwWindow,
    ) -> *mut GlfwWindow;
    pub fn glfwDestroyWindow(window: *mut GlfwWindow);
    pub fn glfwWindowShouldClose(window: *mut GlfwWindow) -> c_int;
    pub fn glfwSetWindowShouldClose(window: *mut GlfwWindow, value: c_int);
    pub fn glfwPollEvents();
    pub fn glfwGetKey(window: *mut GlfwWindow, key: c_int) -> c_int;
    pub fn glfwGetMouseButton(window: *mut GlfwWindow, button: c_int) -> c_int;
    pub fn glfwGetCursorPos(window: *mut GlfwWindow, xpos: *mut c_double, ypos: *mut c_double);
    pub fn glfwGetFramebufferSize(window: *mut GlfwWindow, width: *mut c_int, height: *mut c_int);
    pub fn glfwGetTime() -> c_double;
    pub fn glfwSetWindowSize(window: *mut GlfwWindow, width: c_int, height: c_int);
    pub fn glfwSetWindowTitle(window: *mut GlfwWindow, title: *const c_char);
    /// glfw3native.h line 225 (an HWND)
    pub fn glfwGetWin32Window(window: *mut GlfwWindow) -> *mut c_void;
}
