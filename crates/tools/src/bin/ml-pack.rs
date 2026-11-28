//! `cargo ml-pack`: see `ll_tools::mlpack`.
//!
//!   cargo ml-pack list <model.onnx> [<weights, gzipped or not>]   every node and initializer
//!   cargo ml-pack llm [<out>]     LFM2.5's pack (default web/public/llm/lfm2.5-350m/model.llpk)
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let run = || -> Result<(), String> {
        let read = |p: &str| -> Result<Vec<u8>, String> {
            let b = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
            if p.ends_with('z') { ll_tools::download::gunzip(&b) } else { Ok(b) }
        };
        match args.first().map(String::as_str) {
            Some("list") => {
                let model = read(args.get(1).ok_or("list: a model")?)?;
                let data = match args.get(2) { Some(p) => read(p)?, None => vec![] };
                print!("{}", ll_tools::mlpack::list(&ll_tools::mlpack::read(&model, &data)?));
                Ok(())
            }
            Some("llm") => {
                let root = ll_tools::repo_root().join("web/public/llm/lfm2.5-350m");
                let to = args.get(1).map(std::path::PathBuf::from).unwrap_or_else(|| root.join("model.llpk"));
                let model = read(root.join("model_q4.onnx").to_str().unwrap())?;
                let data = read(root.join("model_q4.onnx_dataz").to_str().unwrap())?;
                let tok = std::fs::read_to_string(root.join("tokenizer.json")).map_err(|e| e.to_string())?;
                let pack = ll_tools::mlpack::llm(&model, &data, &tok)?;
                std::fs::write(&to, &pack).map_err(|e| format!("{}: {e}", to.display()))?;
                println!("ml-pack: {} ({} bytes)", to.display(), pack.len());
                Ok(())
            }
            _ => Err("usage: cargo ml-pack list <model> [<weights>] | llm [<out>]".into()),
        }
    };
    if let Err(e) = run() {
        eprintln!("ml-pack: {e}");
        std::process::exit(1);
    }
}
