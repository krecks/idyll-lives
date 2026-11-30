//! `cargo client-loader [--dev] [--bench] [--no-build]`: the Rust client's files in `web/.rs/` (see
//! `ll_tools::site::loader`; `cargo site` builds the whole site with them).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_tools::site::client_loader_main(&args));
}
