//! `cargo fetch-llm`: see `ll_dev::llmfetch`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ll_dev::llmfetch::main_with(&args));
}
