//! The engine's memory is fixed at start (RUST-PLAN.md 1.1): initial = maximum, so it never grows on the audio
//! thread (a grow there glitches and detaches the worklet's views of it).

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        let bytes = 64 << 20;
        println!("cargo:rustc-cdylib-link-arg=--initial-memory={bytes}");
        println!("cargo:rustc-cdylib-link-arg=--max-memory={bytes}");
    }
}
