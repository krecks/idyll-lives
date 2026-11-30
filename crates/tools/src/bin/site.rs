//! `cargo site`: the Rust client's site without Vite (see `ll_tools::site`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::site::main_with(&args));
}
