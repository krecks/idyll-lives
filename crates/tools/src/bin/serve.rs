//! `cargo serve`: the dev server (see `ll_tools::serve`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::serve::main_with(&args));
}
