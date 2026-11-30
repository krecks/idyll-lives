fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::ExitCode::from(ll_tools::blendanalysis::main_with(&args) as u8)
}
