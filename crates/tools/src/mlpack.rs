//! The model files our own runtime reads (`crates/client/ml`, RUST-PLAN.md 5): a shipped ONNX graph's weights pulled
//! out by name into one flat file, every tensor on a 256-byte boundary so it goes to a GPU buffer as it is (or in
//! chunks, streamed). No graph: the runtime is hand-written for the one architecture. Used by `cargo ml-pack`.
//!
//! The file: `b"LLPK"`, a u32 version, a u32 header length, the header (UTF-8 JSON: `{"tensors": [{name, dtype, dims,
//! offset, bytes}], "meta": {...}}`), then the data, each tensor at `offset` from the file's start. Little-endian.

use crate::fp16::{fields, varint};
use std::collections::HashMap;

pub const MAGIC: &[u8; 4] = b"LLPK";
pub const VERSION: u32 = 1;
/// Every tensor starts on a multiple of this (a storage buffer binding's offset alignment).
pub const ALIGN: usize = 256;

/// A graph node: op, inputs, outputs, its integer attributes.
#[derive(Debug, Clone)]
pub struct Node {
    pub op: String,
    pub name: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub ints: HashMap<String, Vec<i64>>,
    pub floats: HashMap<String, f32>,
    /// Tensor attributes (a `Constant`'s `value`).
    pub tensors: HashMap<String, Init>,
    /// String attributes (a `Pad`'s `mode`).
    pub strings: HashMap<String, String>,
}

/// An initializer: type (ONNX `TensorProto.DataType`), dims and its bytes.
#[derive(Debug, Clone)]
pub struct Init {
    pub ty: u64,
    pub dims: Vec<u64>,
    pub bytes: Vec<u8>,
}

pub struct Onnx {
    pub nodes: Vec<Node>,
    pub inits: HashMap<String, Init>,
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn read_node(buf: &[u8]) -> Result<Node, String> {
    let mut n = Node {
        op: String::new(),
        name: String::new(),
        inputs: vec![],
        outputs: vec![],
        ints: HashMap::new(),
        floats: HashMap::new(),
        tensors: HashMap::new(),
        strings: HashMap::new(),
    };
    for f in fields(buf)? {
        match f.number {
            1 => n.inputs.push(text(f.payload)),
            2 => n.outputs.push(text(f.payload)),
            3 => n.name = text(f.payload),
            4 => n.op = text(f.payload),
            5 => {
                let (mut name, mut ints, mut float, mut tensor) =
                    (String::new(), vec![], None, None);
                for a in fields(f.payload)? {
                    match (a.number, a.wire) {
                        (1, _) => name = text(a.payload),
                        (5, 2) => tensor = Some(read_init(a.payload, &[])?.1),
                        (4, 2) => {
                            n.strings.insert(String::new(), text(a.payload));
                        }
                        (2, 5) => float = Some(f32::from_le_bytes(a.payload.try_into().unwrap())),
                        (3, 0) | (8, 0) => ints.push(a.varint as i64),
                        (8, 2) => {
                            let mut at = 0;
                            while at < a.payload.len() {
                                ints.push(varint(a.payload, &mut at)? as i64);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(v) = float {
                    n.floats.insert(name.clone(), v);
                }
                if let Some(v) = n.strings.remove("") {
                    n.strings.insert(name.clone(), v);
                }
                if let Some(t) = tensor {
                    n.tensors.insert(name.clone(), t);
                }
                if !ints.is_empty() {
                    n.ints.insert(name, ints);
                }
            }
            _ => {}
        }
    }
    Ok(n)
}

fn read_init(buf: &[u8], data: &[u8]) -> Result<(String, Init), String> {
    let (mut name, mut ty, mut dims, mut raw) = (String::new(), 0, vec![], None);
    let (mut offset, mut length, mut external) = (0usize, None, false);
    let mut floats: Vec<u8> = vec![];
    for f in fields(buf)? {
        match (f.number, f.wire) {
            (1, 0) => dims.push(f.varint),
            (1, 2) => {
                let mut at = 0;
                while at < f.payload.len() {
                    dims.push(varint(f.payload, &mut at)?);
                }
            }
            (2, _) => ty = f.varint,
            (4, 2) => floats.extend_from_slice(f.payload),
            (4, 5) => floats.extend_from_slice(f.payload),
            (8, _) => name = text(f.payload),
            (9, _) => raw = Some(f.payload),
            (13, 2) => {
                let (mut key, mut value) = (String::new(), String::new());
                for e in fields(f.payload)? {
                    match e.number {
                        1 => key = text(e.payload),
                        2 => value = text(e.payload),
                        _ => {}
                    }
                }
                let number = || {
                    value
                        .parse::<usize>()
                        .map_err(|e| format!("ONNX: {key}: {e}"))
                };
                match key.as_str() {
                    "offset" => offset = number()?,
                    "length" => length = Some(number()?),
                    _ => {}
                }
            }
            (14, 0) => external = f.varint == 1,
            _ => {}
        }
    }
    let bytes = if external {
        let len = length.ok_or_else(|| format!("ONNX: {name}: external data without a length"))?;
        data.get(offset..offset + len)
            .ok_or_else(|| format!("ONNX: {name} lies past the weights file"))?
            .to_vec()
    } else {
        raw.map(<[u8]>::to_vec).unwrap_or(floats)
    };
    Ok((name, Init { ty, dims, bytes }))
}

/// A model's nodes and initializers (`data`: its external weights file, unpacked, or empty).
pub fn read(model: &[u8], data: &[u8]) -> Result<Onnx, String> {
    let top = fields(model)?;
    let graph = top.iter().find(|f| f.number == 7).ok_or("ONNX: no graph")?;
    let mut out = Onnx {
        nodes: vec![],
        inits: HashMap::new(),
    };
    for f in fields(graph.payload)? {
        match f.number {
            1 => out.nodes.push(read_node(f.payload)?),
            5 => {
                let (name, init) = read_init(f.payload, data)?;
                out.inits.insert(name, init);
            }
            _ => {}
        }
    }
    Ok(out)
}

/// A tensor to pack: name, dtype (`f32`, `f16`, `u8`, `u32`), dims and its bytes.
pub struct Packed {
    pub name: String,
    pub dtype: &'static str,
    pub dims: Vec<u64>,
    pub bytes: Vec<u8>,
}

/// The pack file of these tensors and this meta (a JSON object's text).
pub fn write(tensors: &[Packed], meta: &str) -> Vec<u8> {
    let entry = |t: &Packed, offset: usize| {
        let dims: Vec<String> = t.dims.iter().map(u64::to_string).collect();
        format!(
            r#"{{"name":"{}","dtype":"{}","dims":[{}],"offset":{offset},"bytes":{}}}"#,
            t.name,
            t.dtype,
            dims.join(","),
            t.bytes.len()
        )
    };
    // The header's length moves the offsets; two passes settle it (offsets only grow, alignment absorbs it).
    let mut start = 0usize;
    let header = loop {
        let mut at = start;
        let mut entries = vec![];
        for t in tensors {
            at = at.next_multiple_of(ALIGN);
            entries.push(entry(t, at));
            at += t.bytes.len();
        }
        let header = format!(r#"{{"tensors":[{}],"meta":{meta}}}"#, entries.join(","));
        let need = (12 + header.len()).next_multiple_of(ALIGN);
        if need == start {
            break header;
        }
        start = need;
    };
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    for t in tensors {
        out.resize(out.len().next_multiple_of(ALIGN), 0);
        out.extend_from_slice(&t.bytes);
    }
    out
}

/// One line per node and initializer (`cargo ml-pack list`).
pub fn list(m: &Onnx) -> String {
    let mut s = String::new();
    for n in &m.nodes {
        s += &format!(
            "{} {} {:?} -> {:?} {:?} {:?}",
            n.op, n.name, n.inputs, n.outputs, n.ints, n.floats
        );
        if !n.strings.is_empty() {
            s += &format!(" {:?}", n.strings);
        }
        // A constant's first values: ints (7) as i64, floats (1) as f32.
        for t in n.tensors.values() {
            s += &format!(" = {:?} [{}]", t.dims, values(t));
        }
        s += "\n";
    }
    let mut names: Vec<_> = m.inits.keys().collect();
    names.sort();
    for k in names {
        let i = &m.inits[k];
        s += &format!(
            "init {k} ty {} dims {:?} bytes {}",
            i.ty,
            i.dims,
            i.bytes.len()
        );
        if i.bytes.len() <= 64 {
            s += &format!(" = [{}]", values(i));
        }
        s += "\n";
    }
    s
}

/// A tensor's first 8 values: int64 (7), int32 (6) and float32 (1); other types by number.
fn values(t: &Init) -> String {
    let v: Vec<String> = match t.ty {
        7 => t
            .bytes
            .as_chunks::<8>()
            .0
            .iter()
            .take(8)
            .map(|c| i64::from_le_bytes(*c).to_string())
            .collect(),
        6 => t
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .take(8)
            .map(|c| i32::from_le_bytes(*c).to_string())
            .collect(),
        1 => t
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .take(8)
            .map(|c| f32::from_le_bytes(*c).to_string())
            .collect(),
        _ => vec![format!("ty {}", t.ty)],
    };
    v.join(",")
}

pub(crate) fn take<'a>(m: &'a Onnx, name: &str) -> Result<&'a Init, String> {
    m.inits
        .get(name)
        .ok_or_else(|| format!("ONNX: no initializer {name}"))
}

/// A 4-bit `MatMulNBits` weight under `to`: `.q` (`[N][K/2]`, low nibble first), `.s` (f32 `[N][K/32]`), `.z`
/// (`[N][ceil(K/64)]` bytes, two 4-bit zero points each). `from`: the export's prefix (`…_MatMul_weight`); several
/// prefixes are stacked row after row (q, k and v as one matrix).
fn nbits4(m: &Onnx, to: &str, from: &[String], out: &mut Vec<Packed>) -> Result<(), String> {
    let (mut q, mut s, mut z, mut rows, mut k) = (vec![], vec![], vec![], 0u64, 0u64);
    for f in from {
        let wq = take(m, &format!("{f}_quant"))?;
        let [n, blocks, 16] = wq.dims[..] else {
            return Err(format!("{f}: not 4-bit blocks of 32 ({:?})", wq.dims));
        };
        if k != 0 && k != blocks * 32 {
            return Err(format!("{f}: stacked with another K"));
        }
        (k, rows) = (blocks * 32, rows + n);
        q.extend_from_slice(&wq.bytes);
        s.extend_from_slice(&take(m, &format!("{f}_scales"))?.bytes);
        z.extend_from_slice(&take(m, &format!("{f}_zp"))?.bytes);
    }
    let zrow = k.div_ceil(64);
    if z.len() as u64 != rows * zrow || s.len() as u64 != rows * (k / 32) * 4 {
        return Err(format!("{to}: scales or zero points of the wrong size"));
    }
    for (suffix, dtype, dims, bytes) in [
        ("q", "u8", vec![rows, k / 2], q),
        ("s", "f32", vec![rows, k / 32], s),
        ("z", "u8", vec![rows, zrow], z),
    ] {
        out.push(Packed {
            name: format!("{to}.{suffix}"),
            dtype,
            dims,
            bytes,
        });
    }
    Ok(())
}

fn float(m: &Onnx, to: &str, from: &str, out: &mut Vec<Packed>) -> Result<(), String> {
    let t = take(m, from)?;
    if t.ty != 1 {
        return Err(format!("{from}: not float32"));
    }
    out.push(Packed {
        name: to.into(),
        dtype: "f32",
        dims: t.dims.clone(),
        bytes: t.bytes.clone(),
    });
    Ok(())
}

/// GPT-2's byte-level alphabet backwards: the char a byte is written as → the byte.
fn byte_level() -> HashMap<char, u8> {
    let mut printable: Vec<u32> = (33..=126).chain(161..=172).chain(174..=255).collect();
    let mut chars: Vec<u32> = printable.clone();
    let mut extra = 0;
    for b in 0..256u32 {
        if !printable.contains(&b) {
            printable.push(b);
            chars.push(256 + extra);
            extra += 1;
        }
    }
    printable
        .iter()
        .zip(&chars)
        .map(|(&b, &c)| (char::from_u32(c).unwrap(), b as u8))
        .collect()
}

/// The vocabulary as bytes (`vocab`, every token's bytes one after another, and `vocab_at`, `n + 1` u32 starts):
/// enough to show the spike's text (ML-03 brings the tokenizer). Added tokens are kept as their text.
pub fn vocab(tokenizer_json: &str, n: usize) -> Result<Vec<Packed>, String> {
    let j: serde_json::Value =
        serde_json::from_str(tokenizer_json).map_err(|e| format!("tokenizer.json: {e}"))?;
    let mut tokens: Vec<Vec<u8>> = vec![vec![]; n];
    let back = byte_level();
    for (t, id) in j["model"]["vocab"]
        .as_object()
        .ok_or("tokenizer.json: no model.vocab")?
    {
        let id = id
            .as_u64()
            .ok_or("tokenizer.json: an id that is not a number")? as usize;
        if id < n {
            tokens[id] = t
                .chars()
                .map(|c| back.get(&c).copied().unwrap_or(b'?'))
                .collect();
        }
    }
    for a in j["added_tokens"].as_array().into_iter().flatten() {
        if let (Some(id), Some(t)) = (a["id"].as_u64(), a["content"].as_str())
            && (id as usize) < n
        {
            tokens[id as usize] = t.as_bytes().to_vec();
        }
    }
    let mut at = vec![0u32];
    for t in &tokens {
        at.push(at.last().unwrap() + t.len() as u32);
    }
    Ok(vec![
        Packed {
            name: "vocab".into(),
            dtype: "u8",
            dims: vec![at[n] as u64],
            bytes: tokens.concat(),
        },
        Packed {
            name: "vocab_at".into(),
            dtype: "u32",
            dims: vec![n as u64 + 1],
            bytes: at.iter().flat_map(|v| v.to_le_bytes()).collect(),
        },
    ])
}

/// The tokenizer's binary rank table (`client_ml::llm::tokenizer` reads it; RUST-PLAN.md 5: parsing the 3.3 MB
/// `tokenizer.json` at run time costs time and memory). Little-endian: `b"LLTK"`, u32 version, u32 ids (at most
/// 65,536); 256 × u16 the byte-level ids of the bytes; u32 merges, each u16 left, u16 right, u16 merged (the rank is
/// the index);
/// u32 tokens whose bytes the merges do not give in order, each u32 id, u32 length, the bytes; u32 added tokens,
/// each u32 id, u8 special, u32 length, the text; then `\p{L}` and `\p{N}` as u32 counts of (u32 first, u32 last)
/// code point ranges (the pre-tokenizer's classes, so the wasm carries no Unicode tables).
pub fn tokenizer(tokenizer_json: &str) -> Result<Vec<u8>, String> {
    let j: serde_json::Value =
        serde_json::from_str(tokenizer_json).map_err(|e| format!("tokenizer.json: {e}"))?;
    let m = &j["model"];
    if m["type"] != "BPE" || m["byte_fallback"].as_bool() == Some(true) {
        return Err("tokenizer.json: not a byte-level BPE".into());
    }
    let vocab = m["vocab"]
        .as_object()
        .ok_or("tokenizer.json: no model.vocab")?;
    let id_of = |t: &str| -> Result<u32, String> {
        vocab
            .get(t)
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .ok_or_else(|| format!("tokenizer.json: {t:?} not in the vocabulary"))
    };
    let back = byte_level();
    let bytes_of = |t: &str| -> Vec<u8> { t.chars().map(|c| back[&c]).collect() };
    let added = j["added_tokens"].as_array().cloned().unwrap_or_default();
    let ids = vocab
        .values()
        .filter_map(|v| v.as_u64())
        .chain(added.iter().filter_map(|a| a["id"].as_u64()))
        .max()
        .ok_or("tokenizer.json: empty")? as u32
        + 1;
    if ids > 1 << 16 {
        return Err(format!("tokenizer.json: {ids} ids, the table holds 65,536"));
    }
    let mut out = b"LLTK".to_vec();
    let u32s = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    u32s(&mut out, 1);
    u32s(&mut out, ids);
    let mut known = vec![false; ids as usize];
    let mut byte_ids = HashMap::new();
    for (c, b) in &back {
        byte_ids.insert(*b, id_of(&c.to_string())?);
    }
    for b in 0..=255u8 {
        let id = byte_ids[&b];
        known[id as usize] = true;
        out.extend((id as u16).to_le_bytes());
    }
    let merges = m["merges"].as_array().ok_or("tokenizer.json: no merges")?;
    u32s(&mut out, merges.len() as u32);
    for pair in merges {
        // `["a", "b"]`, or the older `"a b"`.
        let (a, b) = match pair {
            serde_json::Value::Array(p) if p.len() == 2 => (
                p[0].as_str().unwrap_or_default().to_string(),
                p[1].as_str().unwrap_or_default().to_string(),
            ),
            serde_json::Value::String(s) => {
                let (a, b) = s
                    .split_once(' ')
                    .ok_or("tokenizer.json: a merge without a space")?;
                (a.to_string(), b.to_string())
            }
            _ => return Err("tokenizer.json: a merge that is not a pair".into()),
        };
        let (l, r, n) = (id_of(&a)?, id_of(&b)?, id_of(&format!("{a}{b}"))?);
        if known[l as usize] && known[r as usize] {
            known[n as usize] = true;
        }
        for v in [l, r, n] {
            out.extend((v as u16).to_le_bytes());
        }
    }
    let extra: Vec<(&String, u32)> = vocab
        .iter()
        .filter_map(|(t, v)| Some((t, v.as_u64()? as u32)))
        .filter(|&(_, id)| !known[id as usize])
        .collect();
    u32s(&mut out, extra.len() as u32);
    for (t, id) in extra {
        let b = bytes_of(t);
        u32s(&mut out, id);
        u32s(&mut out, b.len() as u32);
        out.extend(b);
    }
    u32s(&mut out, added.len() as u32);
    for a in &added {
        let (Some(id), Some(t)) = (a["id"].as_u64(), a["content"].as_str()) else {
            return Err("tokenizer.json: an added token without id or content".into());
        };
        u32s(&mut out, id as u32);
        out.push(a["special"].as_bool().unwrap_or(false) as u8);
        u32s(&mut out, t.len() as u32);
        out.extend(t.as_bytes());
    }
    for class in [r"\p{L}", r"\p{N}"] {
        let re = regex::Regex::new(&format!("^{class}$")).map_err(|e| e.to_string())?;
        let mut ranges: Vec<(u32, u32)> = vec![];
        let mut buf = [0u8; 4];
        for c in (0..=0x10ffffu32).filter_map(char::from_u32) {
            if !re.is_match(c.encode_utf8(&mut buf)) {
                continue;
            }
            let c = c as u32;
            match ranges.last_mut() {
                Some(r) if r.1 + 1 == c => r.1 = c,
                _ => ranges.push((c, c)),
            }
        }
        u32s(&mut out, ranges.len() as u32);
        for (a, b) in ranges {
            u32s(&mut out, a);
            u32s(&mut out, b);
        }
    }
    Ok(out)
}

/// LFM2.5 350M's pack: the export's 4-bit weights as they are (the embedding once: the output layer reads the same
/// bytes), norms, convolution taps and rotary tables in float32. Layers are `c` (short convolution) or `a`
/// (attention), in `meta.layers`.
pub fn llm(model: &[u8], data: &[u8], tokenizer_json: &str) -> Result<Vec<u8>, String> {
    let m = read(model, data)?;
    let mut out = vec![];
    let e = "model_embed_tokens_weight";
    if take(&m, &format!("{e}_quant"))?.bytes != take(&m, &format!("{e}_quant_matmul"))?.bytes {
        return Err("the embedding and the output layer differ: not tied".into());
    }
    let emb = take(&m, &format!("{e}_quant"))?;
    let [vocab_rows, half] = emb.dims[..] else {
        return Err("embedding: not a matrix".into());
    };
    for (suffix, name, dtype) in [
        ("q", "_quant", "u8"),
        ("s", "_scales", "f32"),
        ("z", "_zp", "u8"),
    ] {
        let t = take(&m, &format!("{e}{name}"))?;
        out.push(Packed {
            name: format!("embed.{suffix}"),
            dtype,
            dims: t.dims.clone(),
            bytes: t.bytes.clone(),
        });
    }
    let hidden = half * 2;
    let mut kinds = String::new();
    for l in 0.. {
        let p = format!("model.layers.{l}");
        if !m
            .inits
            .contains_key(&format!("{p}.operator_layernorm.weight"))
        {
            break;
        }
        let w = |s: &str| format!("model_layers_{l}_{s}_MatMul_weight");
        float(
            &m,
            &format!("L{l}.norm_op"),
            &format!("{p}.operator_layernorm.weight"),
            &mut out,
        )?;
        float(
            &m,
            &format!("L{l}.norm_ffn"),
            &format!("{p}.ffn_layernorm.weight"),
            &mut out,
        )?;
        if m.inits.contains_key(&format!("{p}.conv.conv.weight")) {
            kinds.push('c');
            nbits4(&m, &format!("L{l}.in"), &[w("conv_in_proj")], &mut out)?;
            nbits4(&m, &format!("L{l}.out"), &[w("conv_out_proj")], &mut out)?;
            float(
                &m,
                &format!("L{l}.conv"),
                &format!("{p}.conv.conv.weight"),
                &mut out,
            )?;
        } else {
            kinds.push('a');
            nbits4(
                &m,
                &format!("L{l}.qkv"),
                &[w("attn_q_proj"), w("attn_k_proj"), w("attn_v_proj")],
                &mut out,
            )?;
            nbits4(&m, &format!("L{l}.o"), &[w("attn_o_proj")], &mut out)?;
            float(
                &m,
                &format!("L{l}.qn"),
                &format!("{p}.attn.q_norm.layernorm.weight"),
                &mut out,
            )?;
            float(
                &m,
                &format!("L{l}.kn"),
                &format!("{p}.attn.k_norm.layernorm.weight"),
                &mut out,
            )?;
        }
        nbits4(
            &m,
            &format!("L{l}.gu"),
            &[w("mlp_gate_proj"), w("mlp_up_proj")],
            &mut out,
        )?;
        nbits4(&m, &format!("L{l}.down"), &[w("mlp_down_proj")], &mut out)?;
    }
    let last = kinds.len();
    float(
        &m,
        "final_norm",
        &format!("model.layers.{last}.final_norm_layernorm.weight"),
        &mut out,
    )?;
    float(&m, "cos", "cos_cache", &mut out)?;
    float(&m, "sin", "sin_cache", &mut out)?;
    let ffn = out
        .iter()
        .find(|t| t.name == "L0.down.q")
        .map(|t| t.dims[1] * 2)
        .unwrap_or(0);
    let positions = take(&m, "cos_cache")?.dims[0];
    out.extend(vocab(tokenizer_json, vocab_rows as usize)?);
    // The rest of the shape is the export's: GroupQueryAttention 16 heads over 8, head 64, scale 1/8, rotary halves
    // not interleaved, norms at 1e-5 (checked by the spike's test against today's runtime).
    let meta = format!(
        r#"{{"kind":"lfm2","hidden":{hidden},"ffn":{ffn},"vocab":{vocab_rows},"layers":"{kinds}","heads":16,"kv_heads":8,"head_dim":64,"positions":{positions},"eps":1e-5}}"#
    );
    Ok(write(&out, &meta))
}

pub(crate) fn half_to_f32(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, ((h >> 10) & 31) as i32, (h & 1023) as u32);
    let v = match e {
        0 => m as f32 * 2f32.powi(-24),
        31 => {
            if m == 0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => f32::from_bits(((e - 15 + 127) as u32) << 23 | m << 13),
    };
    if s == 1 { -v } else { v }
}

/// A float tensor as f32 bytes, from float32, float16 (`__fp16`) or per-channel int8 (`__q8` times `__q8s`).
pub(crate) fn floats(m: &Onnx, name: &str) -> Result<(Vec<u64>, Vec<f32>), String> {
    if let Some(t) = m.inits.get(name).filter(|t| t.ty == 1) {
        return Ok((
            t.dims.clone(),
            t.bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect(),
        ));
    }
    if let Some(t) = m.inits.get(&format!("{name}__fp16")) {
        return Ok((
            t.dims.clone(),
            t.bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| half_to_f32(u16::from_le_bytes(*c)))
                .collect(),
        ));
    }
    let q = take(m, &format!("{name}__q8"))?;
    let (_, s) = floats(m, &format!("{name}__q8s"))?;
    let per = q.bytes.len() / s.len();
    Ok((
        q.dims.clone(),
        q.bytes
            .iter()
            .enumerate()
            .map(|(i, &b)| b as i8 as f32 * s[i / per])
            .collect(),
    ))
}

pub(crate) fn f32s(name: &str, dims: Vec<u64>, v: &[f32]) -> Packed {
    Packed {
        name: name.into(),
        dtype: "f32",
        dims,
        bytes: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
    }
}

/// Multiply-adds a frame (a time step) of every weight-reading op of a graph: `MatMulNBits` N·K, `Conv` and `Gemm`
/// by their weight's size; its stored weight bytes; and its matrix ops (MatMulNBits, MatMul, Conv, Gemm: a
/// hand-written graph has at least a dispatch each). The spike's estimate of a whole line (gate-3.md) scales its
/// measured block by these.
pub fn cost(m: &Onnx) -> (u64, u64, u64) {
    let size = |n: &str| -> u64 {
        [n.to_string(), format!("{n}__q8"), format!("{n}__fp16")]
            .iter()
            .find_map(|k| m.inits.get(k))
            .map(|t| t.dims.iter().product())
            .unwrap_or(0)
    };
    let mut macs = 0;
    let ops = m
        .nodes
        .iter()
        .filter(|n| matches!(n.op.as_str(), "MatMulNBits" | "Conv" | "Gemm" | "MatMul"))
        .count() as u64;
    for n in &m.nodes {
        macs += match n.op.as_str() {
            "MatMulNBits" => {
                (n.ints.get("N").map_or(0, |v| v[0]) * n.ints.get("K").map_or(0, |v| v[0])) as u64
            }
            "Conv" | "Gemm" => n.inputs.get(1).map_or(0, |w| size(w)),
            _ => 0,
        };
    }
    (
        macs,
        m.inits.values().map(|t| t.bytes.len() as u64).sum(),
        ops,
    )
}

/// One Supertonic ConvNeXt block (the vector estimator's `main_blocks.0.convnext.0`: depthwise conv k5, LayerNorm,
/// 512 → 2048 → 512 8-bit pointwise, GELU, gamma, residual) as the spike runs it, and the four graphs' costs in meta.
/// The 8-bit weights stay as shipped (`[N][K/32][32]` bytes, zero 128, an f16 scale a block, here as f32).
pub fn voice(graphs: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut costs = vec![];
    let mut out = vec![];
    for (name, bytes) in graphs {
        let m = read(bytes, &[])?;
        let (macs, stored, ops) = cost(&m);
        costs.push(format!(
            r#""{name}":{{"macs":{macs},"bytes":{stored},"ops":{ops}}}"#
        ));
        if *name != "vector_estimator" {
            continue;
        }
        let p = "vector_estimator.tts.ttl.vector_field.main_blocks.0.convnext.0";
        let (dims, w) = floats(&m, &format!("{p}.dwconv.weight"))?;
        out.push(f32s("dw.w", dims, &w));
        for (to, from) in [
            ("dw.b", "dwconv.bias"),
            ("ln.w", "norm.norm.weight"),
            ("ln.b", "norm.norm.bias"),
            ("pw1.b", "pwconv1.bias"),
            ("pw2.b", "pwconv2.bias"),
            ("gamma", "gamma"),
        ] {
            let (dims, v) = floats(&m, &format!("{p}.{from}"))?;
            out.push(f32s(to, dims, &v));
        }
        for (pw, to) in [("pwconv1", "pw1"), ("pwconv2", "pw2")] {
            let q = take(&m, &format!("{p}.{pw}.weight__nb8"))?;
            out.push(Packed {
                name: format!("{to}.q"),
                dtype: "u8",
                dims: q.dims.clone(),
                bytes: q.bytes.clone(),
            });
            let (dims, s) = floats(&m, &format!("{p}.{pw}.weight__nb8s"))?;
            out.push(f32s(&format!("{to}.s"), dims, &s));
        }
        let pads = take(
            &m,
            "/vector_estimator/vector_field/main_blocks.0/convnext.0/dwconv/Pad",
        )
        .or_else(|_| {
            take(
                &m,
                "/vector_estimator/vector_field/main_blocks.0/convnext.0/dwconv/Cast_output_0",
            )
        })?;
        let pads: Vec<i64> = pads
            .bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| i64::from_le_bytes(*c))
            .collect();
        costs.push(format!(
            r#""pads":[{}]"#,
            pads.iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    Ok(write(
        &out,
        &format!(
            "{{\"kind\":\"supertonic-block\",\"channels\":512,\"hidden\":2048,\"kernel\":5,\"dilation\":1,\"eps\":1e-6,{}}}",
            costs.join(",")
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_aligns_every_tensor_and_its_header_reads() {
        let t = |name: &str, n: usize| Packed {
            name: name.into(),
            dtype: "u8",
            dims: vec![n as u64],
            bytes: vec![7; n],
        };
        let file = write(&[t("a", 3), t("b", 300), t("c", 1)], r#"{"x":1}"#);
        assert_eq!(&file[..4], MAGIC);
        let len = u32::from_le_bytes(file[8..12].try_into().unwrap()) as usize;
        let header: serde_json::Value = serde_json::from_slice(&file[12..12 + len]).unwrap();
        for e in header["tensors"].as_array().unwrap() {
            let (o, b) = (
                e["offset"].as_u64().unwrap() as usize,
                e["bytes"].as_u64().unwrap() as usize,
            );
            assert_eq!(o % ALIGN, 0);
            assert!(o >= 12 + len);
            assert!(file[o..o + b].iter().all(|&x| x == 7));
        }
        assert_eq!(header["meta"]["x"], 1);
    }

    #[test]
    fn byte_level_covers_every_byte() {
        let b = byte_level();
        assert_eq!(b.len(), 256);
        assert_eq!(b[&'Ġ'], b' ');
        assert_eq!(b[&'a'], b'a');
    }
}
