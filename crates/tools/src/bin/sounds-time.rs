//! `cargo sounds-time`: how long each sound takes to make (see `ll_tools::sounds`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::sounds::time_with(&args));
}
