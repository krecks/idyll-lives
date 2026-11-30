//! `cargo state`: a game state without a browser (see `ll_tools::state`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::state::main_with(&args));
}
