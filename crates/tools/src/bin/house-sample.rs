//! `cargo house-sample`: sample houses, flats and floors, checked (see `ll_tools::housesample`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::housesample::main_with(&args));
}
