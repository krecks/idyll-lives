//! `cargo simtick`: the simulation's speed as the game runs it (see `ll_tools::simtick`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::simtick::main_with(&args));
}
