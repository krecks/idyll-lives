//! Supertonic 3's pack for our own speech runtime (`crates/client/ml/src/tts`, ML-02; `cargo ml-pack tts`): every
//! weight of the four shipped graphs under its module's name, in the forms the hand-written layers read, then what
//! only the CPU side reads (character tables, the duration head, the time encoder, the voice styles, the text
//! indexer, the NFKD table). No graph: the layers are written by hand for this one architecture.
//!
//! Forms: an 8-bit matrix as shipped (`MatMulNBits`, block 32, zero 128) is `<m>.q` (u8 `[N][K/32·32]`) and `<m>.s`
//! (f32 `[N][K/32]`, the f16 scales widened); a per-channel int8 dense convolution becomes the same form with its
//! taps outermost (`[N][tap][Cin]`, the value plus 128, the channel's scale on every block: the same numbers); every
//! other float (f32, f16, per-channel or per-tensor int8) is f32 as ONNX Runtime computes it. The q, k and v
//! projections of a self-attention are stacked into one matrix, a cross-attention's k and v likewise. Names are
//! `<graph>:<module>` (`dp`, `te`, `ve`, `voc`).

use crate::mlpack::{Node, Onnx, Packed, f32s, floats, half_to_f32, read, write};

/// The graphs, their files and name prefixes.
pub const GRAPHS: [(&str, &str); 4] = [
    ("dp", "duration_predictor"),
    ("te", "text_encoder"),
    ("ve", "vector_estimator"),
    ("voc", "vocoder"),
];

fn strip(name: &str) -> &str {
    for p in [
        "vector_estimator.tts.ttl.",
        "tts.ttl.",
        "tts.dp.",
        "tts.ae.",
    ] {
        if let Some(s) = name.strip_prefix(p) {
            return s;
        }
    }
    name
}

/// The first node reading `name`, and at which input.
fn consumer<'a>(m: &'a Onnx, name: &str) -> Option<(&'a Node, usize)> {
    m.nodes
        .iter()
        .find_map(|n| n.inputs.iter().position(|i| i == name).map(|i| (n, i)))
}

/// A node's module path from its output's name (`/vector_estimator/vector_field/main_blocks.3/attn/W_key/linear/
/// MatMul_output_0` → `vector_field.main_blocks.3.attn.W_key.linear`).
fn module(n: &Node, graph: &str) -> String {
    let out = n.outputs[0].trim_start_matches('/');
    let mut parts: Vec<&str> = out.split('/').collect();
    parts.pop();
    if parts.first() == Some(&graph) {
        parts.remove(0);
    }
    parts.join(".")
}

fn u8s(name: String, dims: Vec<u64>, bytes: Vec<u8>) -> Packed {
    Packed {
        name,
        dtype: "u8",
        dims,
        bytes,
    }
}

/// The f32 scales of an 8-bit matrix (`__nb8s__fp16` or `__nb8s`).
fn nb8_scales(m: &Onnx, base: &str) -> Result<Vec<f32>, String> {
    if let Some(t) = m.inits.get(&format!("{base}__nb8s__fp16")) {
        return Ok(t
            .bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| half_to_f32(u16::from_le_bytes(*c)))
            .collect());
    }
    Ok(floats(m, &format!("{base}__nb8s"))?.1)
}

/// One graph's tensors: (GPU, CPU).
fn graph(prefix: &str, graph: &str, m: &Onnx) -> Result<(Vec<Packed>, Vec<Packed>), String> {
    let (mut gpu, mut cpu) = (vec![], vec![]);
    let mut names: Vec<&String> = m.inits.keys().collect();
    names.sort();
    for raw in names {
        let t = &m.inits[raw];
        if let Some(base) = raw.strip_suffix("__nb8") {
            let (node, _) = consumer(m, raw).ok_or(format!("{raw}: unused"))?;
            let name = if base.starts_with("onnx::") {
                module(node, graph)
            } else {
                strip(base).trim_end_matches(".weight").to_string()
            };
            let s = nb8_scales(m, base)?;
            let n = t.dims[0];
            gpu.push(u8s(
                format!("{prefix}:{name}.q"),
                t.dims.clone(),
                t.bytes.clone(),
            ));
            gpu.push(f32s(&format!("{prefix}:{name}.s"), vec![n, t.dims[1]], &s));
            continue;
        }
        if raw.contains("__nb8s") || raw.ends_with("__q8s") || raw.contains("webgpu") {
            continue;
        }
        let base = raw
            .strip_suffix("__q8")
            .or_else(|| raw.strip_suffix("__fp16"))
            .unwrap_or(raw);
        if base.starts_with('/') {
            // Folded constants: the ones the layers need, by name.
            let to = match base {
                "/vector_estimator/Expand_output_0" => "style_key",
                "/vector_estimator/vector_field/time_encoder/sinusoidal/Constant_2_output_0" => {
                    "time.scale"
                }
                "/vector_estimator/vector_field/time_encoder/sinusoidal/Constant_3_output_0" => {
                    "time.freqs"
                }
                _ => continue,
            };
            let (dims, v) = floats(m, base)?;
            let p = f32s(&format!("{prefix}:{to}"), dims, &v);
            if to.starts_with("time") {
                cpu.push(p)
            } else {
                gpu.push(p)
            }
            continue;
        }
        // Integer shape constants are the graph's plumbing; the one integer table the layers read is the positions.
        if t.ty == 7 && !base.ends_with("increments") {
            continue;
        }
        let Some((node, input)) = consumer(m, base) else {
            continue;
        };
        let name = if base.starts_with("onnx::") {
            let m = module(node, graph);
            format!("{m}.{}", if input == 1 { "weight" } else { "bias" })
        } else {
            strip(base).to_string()
        };
        let full = format!("{prefix}:{name}");
        if node.op == "Gather" && input == 0 {
            // A character table: the CPU gathers its rows, so it stays as shipped (int8 rows and a scale a row, or f16).
            if raw.ends_with("__q8") {
                cpu.push(u8s(format!("{full}.q"), t.dims.clone(), t.bytes.clone()));
                let (dims, s) = floats(m, &format!("{base}__q8s"))?;
                cpu.push(f32s(&format!("{full}.s"), dims, &s));
            } else if raw.ends_with("__fp16") {
                cpu.push(Packed {
                    name: format!("{full}.h"),
                    dtype: "f16",
                    dims: t.dims.clone(),
                    bytes: t.bytes.clone(),
                });
            } else {
                return Err(format!("{raw}: a table in an unknown form"));
            }
            continue;
        }
        let ks = node.ints.get("kernel_shape").map_or(1, |k| k[0]);
        if node.op == "Conv"
            && input == 1
            && node.ints.get("group").is_none_or(|g| g[0] == 1)
            && ks > 1
        {
            // A dense convolution (int8 a channel): the 8-bit matrix form, taps outermost.
            if !raw.ends_with("__q8") {
                return Err(format!("{raw}: a dense convolution not in int8"));
            }
            let (n, cin, k) = (t.dims[0] as usize, t.dims[1] as usize, t.dims[2] as usize);
            let (_, sc) = floats(m, &format!("{base}__q8s"))?;
            let kk = cin * k;
            let kp = kk.next_multiple_of(32);
            let mut q = vec![128u8; n * kp];
            for r in 0..n {
                for c in 0..cin {
                    for j in 0..k {
                        q[r * kp + j * cin + c] =
                            (t.bytes[(r * cin + c) * k + j] as i8 as i16 + 128) as u8;
                    }
                }
            }
            let mname = name.trim_end_matches(".weight");
            gpu.push(u8s(
                format!("{prefix}:{mname}.q"),
                vec![n as u64, (kp / 32) as u64, 32],
                q,
            ));
            let s: Vec<f32> = (0..n * kp / 32).map(|i| sc[i / (kp / 32)]).collect();
            gpu.push(f32s(
                &format!("{prefix}:{mname}.s"),
                vec![n as u64, (kp / 32) as u64],
                &s,
            ));
            continue;
        }
        let (dims, v) = if t.ty == 7 {
            let v: Vec<f32> = t
                .bytes
                .as_chunks::<8>()
                .0
                .iter()
                .map(|c| i64::from_le_bytes(*c) as f32)
                .collect();
            (t.dims.clone(), v)
        } else {
            floats(m, base)?
        };
        let p = f32s(&full, dims, &v);
        let on_cpu = name.starts_with("predictor.")
            || name.starts_with("sentence_encoder.proj_out")
            || name.contains("time_encoder")
            || (prefix == "ve" && name.contains(".linear.linear."));
        if on_cpu { cpu.push(p) } else { gpu.push(p) }
    }
    // The time blocks' 8-bit matrices go to the CPU with their biases (computed once at load).
    let (time, rest): (Vec<Packed>, Vec<Packed>) = gpu
        .into_iter()
        .partition(|p| prefix == "ve" && p.name.contains(".linear.linear."));
    cpu.extend(time);
    Ok((rest, cpu))
}

/// Stacks `parts`' rows into `to` (`.q`, `.s`, `.weight`, `.bias`, whichever they all have).
fn stack(ts: &mut Vec<Packed>, to: &str, parts: &[String]) -> Result<(), String> {
    for suffix in [".q", ".s", ".weight", ".bias"] {
        let names: Vec<String> = parts.iter().map(|p| format!("{p}{suffix}")).collect();
        if !names.iter().all(|n| ts.iter().any(|t| &t.name == n)) {
            continue;
        }
        let mut dims = vec![];
        let mut bytes = vec![];
        let mut dtype = "f32";
        for n in &names {
            let at = ts.iter().position(|t| &t.name == n).unwrap();
            let t = ts.remove(at);
            if dims.is_empty() {
                dims = t.dims.clone();
            } else {
                dims[0] += t.dims[0];
            }
            dtype = t.dtype;
            bytes.extend(t.bytes);
        }
        ts.push(Packed {
            name: format!("{to}{suffix}"),
            dtype,
            dims,
            bytes,
        });
    }
    if !ts.iter().any(|t| t.name.starts_with(to)) {
        return Err(format!("stack: none of {parts:?}"));
    }
    Ok(())
}

/// The pack: `graphs` (each graph's prefix and its unpacked ONNX file), `config` (`tts.json`), the voice styles
/// (id, file text), `indexer` (`unicode_indexer.json`) and `nfkd` (the NFKD table `tts/oracle.mjs` writes).
pub fn tts(
    graphs: &[(&str, &[u8])],
    config: &str,
    styles: &[(String, String)],
    indexer: &str,
    nfkd: &[u8],
) -> Result<Vec<u8>, String> {
    let (mut gpu, mut cpu) = (vec![], vec![]);
    let mut costs = vec![];
    for (prefix, bytes) in graphs {
        let name = GRAPHS
            .iter()
            .find(|g| g.0 == *prefix)
            .ok_or(format!("graph {prefix}?"))?
            .1;
        let m = read(bytes, &[])?;
        let (macs, stored, ops) = crate::mlpack::cost(&m);
        costs.push(format!(
            r#""{name}":{{"macs":{macs},"bytes":{stored},"ops":{ops}}}"#
        ));
        let (g, c) = graph(prefix, name, &m)?;
        gpu.extend(g);
        cpu.extend(c);
    }
    for l in 0..4 {
        let p = format!("te:text_encoder.attn_encoder.attn_layers.{l}");
        let parts: Vec<String> = ["q", "k", "v"]
            .iter()
            .map(|x| format!("{p}.conv_{x}"))
            .collect();
        stack(&mut gpu, &format!("{p}.qkv"), &parts)?;
    }
    for l in 0..2 {
        let p = format!("dp:sentence_encoder.attn_encoder.attn_layers.{l}");
        let parts: Vec<String> = ["q", "k", "v"]
            .iter()
            .map(|x| format!("{p}.conv_{x}"))
            .collect();
        stack(&mut gpu, &format!("{p}.qkv"), &parts)?;
    }
    for b in [3, 9, 15, 21] {
        let p = format!("ve:vector_field.main_blocks.{b}.attn");
        let parts = vec![format!("{p}.W_key.linear"), format!("{p}.W_value.linear")];
        stack(&mut gpu, &format!("{p}.W_kv.linear"), &parts)?;
    }
    let config: serde_json::Value =
        serde_json::from_str(config).map_err(|e| format!("tts.json: {e}"))?;
    let num = |path: &[&str]| -> Result<f64, String> {
        let mut v = &config;
        for p in path {
            v = &v[p];
        }
        v.as_f64().ok_or(format!("tts.json: no {}", path.join(".")))
    };
    for (id, text) in styles {
        let s: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("{id}.json: {e}"))?;
        for (key, to) in [("style_ttl", "ttl"), ("style_dp", "dp")] {
            let dims: Vec<u64> = s[key]["dims"]
                .as_array()
                .ok_or(format!("{id}: {key} dims"))?
                .iter()
                .map(|d| d.as_u64().unwrap_or(0))
                .collect();
            let mut v = vec![];
            fn flat(x: &serde_json::Value, out: &mut Vec<f32>) {
                match x {
                    serde_json::Value::Array(a) => a.iter().for_each(|y| flat(y, out)),
                    serde_json::Value::Number(n) => out.push(n.as_f64().unwrap_or(0.0) as f32),
                    _ => {}
                }
            }
            flat(&s[key]["data"], &mut v);
            if v.len() as u64 != dims.iter().product::<u64>() {
                return Err(format!("{id}: {key} holds {} values for {dims:?}", v.len()));
            }
            cpu.push(f32s(&format!("style:{id}.{to}"), dims, &v));
        }
    }
    let idx: Vec<i64> =
        serde_json::from_str(indexer).map_err(|e| format!("unicode_indexer.json: {e}"))?;
    cpu.push(Packed {
        name: "indexer".into(),
        dtype: "i32",
        dims: vec![idx.len() as u64],
        bytes: idx.iter().flat_map(|&v| (v as i32).to_le_bytes()).collect(),
    });
    cpu.push(Packed {
        name: "nfkd".into(),
        dtype: "u32",
        dims: vec![(nfkd.len() / 4) as u64],
        bytes: nfkd.to_vec(),
    });
    gpu.sort_by(|a, b| a.name.cmp(&b.name));
    let gpu_bytes: usize = gpu
        .iter()
        .map(|t| t.bytes.len().next_multiple_of(crate::mlpack::ALIGN))
        .sum();
    let ids: Vec<String> = styles.iter().map(|(id, _)| format!("\"{id}\"")).collect();
    let meta = format!(
        "{{\"kind\":\"supertonic-3\",\"sample_rate\":{},\"base_chunk_size\":{},\"chunk_compress_factor\":{},\"latent_dim\":{},\"gpu_tensors\":{},\"gpu_bytes\":{gpu_bytes},\"styles\":[{}],{}}}",
        num(&["ae", "sample_rate"])?,
        num(&["ae", "base_chunk_size"])?,
        num(&["ttl", "chunk_compress_factor"])?,
        num(&["ttl", "latent_dim"])?,
        gpu.len(),
        ids.join(","),
        costs.join(",")
    );
    let mut all = gpu;
    all.extend(cpu);
    // Names in the header are plain (no quotes or backslashes), as the client's reader expects.
    if let Some(t) = all.iter().find(|t| t.name.contains(['"', '\\'])) {
        return Err(format!("a tensor name the header cannot hold: {}", t.name));
    }
    Ok(write(&all, &meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_joins_rows_of_every_form() {
        let t = |n: &str, rows: u64| f32s(n, vec![rows, 2], &vec![rows as f32; rows as usize * 2]);
        let mut ts = vec![
            t("a.weight", 1),
            t("b.weight", 2),
            t("a.bias", 1),
            t("b.bias", 2),
        ];
        stack(&mut ts, "ab", &["a".into(), "b".into()]).unwrap();
        assert_eq!(ts.len(), 2);
        let w = ts.iter().find(|t| t.name == "ab.weight").unwrap();
        assert_eq!(w.dims, vec![3, 2]);
        assert_eq!(w.bytes.len(), 3 * 2 * 4);
    }

    #[test]
    fn module_names_come_from_the_node_output() {
        let n = Node {
            op: "MatMulNBits".into(),
            name: String::new(),
            inputs: vec![],
            outputs: vec![
                "/vector_estimator/vector_field/main_blocks.3/attn/W_key/linear/MatMul_output_0"
                    .into(),
            ],
            ints: Default::default(),
            floats: Default::default(),
            tensors: Default::default(),
            strings: Default::default(),
        };
        assert_eq!(
            module(&n, "vector_estimator"),
            "vector_field.main_blocks.3.attn.W_key.linear"
        );
    }
}
