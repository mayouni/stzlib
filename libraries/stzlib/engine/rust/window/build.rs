// stz_window: GLFW 3.4 from the engine's vendor folder, built by stz_cbuild as build.zig's addGlfw builds it for
// Windows -- the platform-independent core and the null backend, the eight win32 files, -D_GLFW_WIN32 -- and linked
// with the same Windows libraries (gdi32, user32, shell32); then the seam generated from seam.decl.
//
// stz_cbuild puts `dir` (vendor/glfw/src) on the include path; GLFW's own files reach its public header as
// "../include/GLFW/glfw3.h", so build.zig's second include folder is not needed here.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "glfw",
        dir: "../../vendor/glfw/src",
        files: &[
            "context.c",
            "init.c",
            "input.c",
            "monitor.c",
            "platform.c",
            "vulkan.c",
            "window.c",
            "egl_context.c",
            "osmesa_context.c",
            "null_init.c",
            "null_monitor.c",
            "null_window.c",
            "null_joystick.c",
            "win32_init.c",
            "win32_joystick.c",
            "win32_module.c",
            "win32_monitor.c",
            "win32_thread.c",
            "win32_time.c",
            "win32_window.c",
            "wgl_context.c",
        ],
        defines: &["_GLFW_WIN32"],
    });
    for l in ["gdi32", "user32", "shell32"] {
        println!("cargo::rustc-link-lib={l}");
    }
    stz_bridgegen::generate("seam.decl");
}
