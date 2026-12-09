//! `cargo licenses`: see `ll_dev::licenses`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_dev::licenses::main_with(&args));
}
