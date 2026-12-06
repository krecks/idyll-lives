//! `cargo ml-pack`: see `ll_tools::mlpack`.
//!
//!   cargo ml-pack list <model.onnx> [<weights, gzipped or not>]   every node and initializer
//!   cargo ml-pack llm [<out>]     LFM2.5's pack (default web/public/llm/lfm2.5-350m/model.llpk)
//!   cargo ml-pack tts [<out>]     Supertonic 3's whole pack for the speech runtime (default web/public/voice/supertonic-3/tts.llpk)
//!   cargo ml-pack tokenizer [<out>]   the tokenizer's rank table (default web/public/llm/lfm2.5-350m/tokenizer.lltk)
//!   cargo ml-pack voice [<out>]   one Supertonic block and the four graphs' costs (default web/public/voice/supertonic-3/block.llpk)
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let run = || -> Result<(), String> {
        let read = |p: &str| -> Result<Vec<u8>, String> {
            let b = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
            if p.ends_with('z') {
                ll_tools::download::gunzip(&b)
            } else {
                Ok(b)
            }
        };
        match args.first().map(String::as_str) {
            Some("list") => {
                let model = read(args.get(1).ok_or("list: a model")?)?;
                let data = match args.get(2) {
                    Some(p) => read(p)?,
                    None => vec![],
                };
                print!(
                    "{}",
                    ll_tools::mlpack::list(&ll_tools::mlpack::read(&model, &data)?)
                );
                Ok(())
            }
            Some("llm") => {
                let root = ll_tools::repo_root().join("web/public/llm/lfm2.5-350m");
                let to = args
                    .get(1)
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| root.join("model.llpk"));
                let model = read(root.join("model_q4.onnx").to_str().unwrap())?;
                let data = read(root.join("model_q4.onnx_dataz").to_str().unwrap())?;
                let tok = std::fs::read_to_string(root.join("tokenizer.json"))
                    .map_err(|e| e.to_string())?;
                let pack = ll_tools::mlpack::llm(&model, &data, &tok)?;
                std::fs::write(&to, &pack).map_err(|e| format!("{}: {e}", to.display()))?;
                // The download: gzipped, unpacked by the browser's DecompressionStream as it streams to the GPU.
                let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
                std::io::Write::write_all(&mut gz, &pack).map_err(|e| e.to_string())?;
                let gz = gz.finish().map_err(|e| e.to_string())?;
                let to_gz = to.with_extension("llpkz");
                std::fs::write(&to_gz, &gz).map_err(|e| format!("{}: {e}", to_gz.display()))?;
                println!(
                    "ml-pack: {} ({} bytes), {} ({} bytes), SHA-256 {}",
                    to.display(),
                    pack.len(),
                    to_gz.display(),
                    gz.len(),
                    ll_tools::download::sha256_hex(&pack)
                );
                Ok(())
            }
            Some("tokenizer") => {
                let root = ll_tools::repo_root().join("web/public/llm/lfm2.5-350m");
                let to = args
                    .get(1)
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| root.join("tokenizer.lltk"));
                let tok = std::fs::read_to_string(root.join("tokenizer.json"))
                    .map_err(|e| e.to_string())?;
                let table = ll_tools::mlpack::tokenizer(&tok)?;
                std::fs::write(&to, &table).map_err(|e| format!("{}: {e}", to.display()))?;
                println!(
                    "ml-pack: {} ({} bytes), SHA-256 {}",
                    to.display(),
                    table.len(),
                    ll_tools::download::sha256_hex(&table)
                );
                Ok(())
            }
            Some("voice") => {
                let root = ll_tools::repo_root().join("web/public/voice/supertonic-3");
                let to = args
                    .get(1)
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| root.join("block.llpk"));
                let names = [
                    "duration_predictor",
                    "text_encoder",
                    "vector_estimator",
                    "vocoder",
                ];
                let graphs: Vec<Vec<u8>> = names
                    .iter()
                    .map(|n| read(root.join(format!("{n}.onnxz")).to_str().unwrap()))
                    .collect::<Result<_, _>>()?;
                let list: Vec<(&str, &[u8])> = names
                    .iter()
                    .zip(&graphs)
                    .map(|(n, g)| (*n, g.as_slice()))
                    .collect();
                let pack = ll_tools::mlpack::voice(&list)?;
                std::fs::write(&to, &pack).map_err(|e| format!("{}: {e}", to.display()))?;
                println!("ml-pack: {} ({} bytes)", to.display(), pack.len());
                Ok(())
            }
            Some("tts") => {
                let root = ll_tools::repo_root().join("web/public/voice/supertonic-3");
                let to = args
                    .get(1)
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| root.join("tts.llpk"));
                let text = |p: std::path::PathBuf| {
                    std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
                };
                let graphs: Vec<(&str, Vec<u8>)> = ll_tools::mltts::GRAPHS
                    .iter()
                    .map(|(prefix, n)| Ok((*prefix, read(root.join(format!("{n}.onnxz")).to_str().unwrap())?)))
                    .collect::<Result<_, String>>()?;
                let list: Vec<(&str, &[u8])> = graphs.iter().map(|(p, g)| (*p, g.as_slice())).collect();
                let styles: Vec<(String, String)> = ["F1", "F2", "F3", "F4", "F5", "M1", "M2", "M3", "M4", "M5"]
                    .iter()
                    .map(|id| Ok((id.to_string(), text(root.join(format!("{id}.json")))?)))
                    .collect::<Result<_, String>>()?;
                let nfkd_path = ll_tools::repo_root().join("crates/client/ml/src/tts/nfkd.bin");
                let nfkd = std::fs::read(&nfkd_path).map_err(|e| format!("{}: {e}", nfkd_path.display()))?;
                let pack = ll_tools::mltts::tts(
                    &list,
                    &text(root.join("tts.json"))?,
                    &styles,
                    &text(root.join("unicode_indexer.json"))?,
                    &nfkd,
                )?;
                std::fs::write(&to, &pack).map_err(|e| format!("{}: {e}", to.display()))?;
                let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
                std::io::Write::write_all(&mut gz, &pack).map_err(|e| e.to_string())?;
                let gz = gz.finish().map_err(|e| e.to_string())?;
                let to_gz = to.with_extension("llpkz");
                std::fs::write(&to_gz, &gz).map_err(|e| format!("{}: {e}", to_gz.display()))?;
                println!(
                    "ml-pack: {} ({} bytes), {} ({} bytes), SHA-256 {}",
                    to.display(),
                    pack.len(),
                    to_gz.display(),
                    gz.len(),
                    ll_tools::download::sha256_hex(&pack)
                );
                Ok(())
            }
            _ => Err("usage: cargo ml-pack list <model> [<weights>] | llm [<out>] | tokenizer [<out>] | tts [<out>] | voice [<out>]".into()),
        }
    };
    if let Err(e) = run() {
        eprintln!("ml-pack: {e}");
        std::process::exit(1);
    }
}
