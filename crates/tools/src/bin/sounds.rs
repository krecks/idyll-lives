//! `cargo sounds`: every sound of the game rendered to a WAV with its numbers (see `ll_tools::sounds`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::sounds::main_with(&args));
}
