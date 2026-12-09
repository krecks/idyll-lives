//! `cargo serve`: the dev server (see `ll_dev::serve`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_dev::serve::main_with(&args));
}
