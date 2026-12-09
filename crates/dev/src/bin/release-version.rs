//! `cargo release-version`: see `ll_dev::version`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_dev::version::main_with(&args));
}
