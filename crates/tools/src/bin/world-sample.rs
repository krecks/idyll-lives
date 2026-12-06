//! `cargo world-sample`: sample worlds of every place, checked (see `ll_tools::worldsample`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::worldsample::main_with(&args));
}
