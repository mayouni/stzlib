// stz_wasm: for wasm32, the link build.zig gives stz.wasm -- no entry (a library of exports, `wasm.entry = .disabled`),
// the linear memory imported from JavaScript (`import_memory`: the stz.js bridge owns it), and a stack of 1 MiB
// (`stack_size = 1 << 20`, MU6: the instruments keep delay lines on the stack). For any other target (a workspace
// build for windows-gnu) nothing is added: the crate builds there as a plain library whose heap answers "no room".
//
// Build it for the browser:
//   CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C target-cpu=generic"
//   cargo build --release -p stz_wasm --target wasm32-unknown-unknown [--no-default-features --features solver,...]
// The variable replaces, for this target only, the x86-64-v2 CPU .cargo/config.toml names for every build.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        for arg in ["--no-entry", "--import-memory", "-zstack-size=1048576"] {
            println!("cargo::rustc-cdylib-link-arg={arg}");
        }
    }
}
