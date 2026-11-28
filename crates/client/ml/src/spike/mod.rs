//! ML-01, the model spike (GATE-3, `render-plan/gate-3.md`): LFM2.5's decode on our own WGSL kernels (4-bit GEMV,
//! attention over a KV cache, short convolutions, chained on-GPU sampling, 8 tokens a submit), its weights streamed
//! to the GPU, one Supertonic ConvNeXt block, and the same on one CPU thread; the `llm-bench` and `voice-bench`
//! pages with today's hooks (`__llmPerf`, `__voicePerf`). ML-02 to ML-04 take what holds into `llm`, `tts`,
//! `kernels`; the rest goes with this folder.

pub mod cpu;
pub mod gpu;
pub mod pack;
pub mod voice;

#[cfg(test)]
mod tests;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// What the spike is checked and timed with: written by `oracle.mjs` from today's runtime and tokenizer.
pub(crate) const FIXTURES: &str = include_str!("fixtures.json");

/// `"key":[1,2,3]` out of the fixtures (the first such key).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn fixture_ids(key: &str) -> Vec<usize> {
    fixture_ids_in(FIXTURES, key)
}

pub(crate) fn fixture_ids_in(json: &str, key: &str) -> Vec<usize> {
    let at = json.find(&format!("\"{key}\":[")).unwrap() + key.len() + 4;
    let end = at + json[at..].find(']').unwrap();
    json[at..end]
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| s.trim().parse().unwrap())
        .collect()
}

/// The bench's five game asks (`fixtures.json` `lines`): each ask's parts as ids.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn fixture_lines() -> Vec<Vec<Vec<u32>>> {
    let at = FIXTURES.find("\"lines\":[").unwrap();
    let mut out = vec![];
    for chunk in FIXTURES[at..].split("\"parts\":").skip(1) {
        let end = chunk.find("]]").unwrap();
        let parts = chunk[1..end]
            .split("],[")
            .map(|p| {
                p.trim_matches(['[', ']'])
                    .split(',')
                    .map(|x| x.parse().unwrap())
                    .collect()
            })
            .collect();
        out.push(parts);
    }
    out
}

/// Token ids as text, through the pack's vocabulary (enough to read the spike's lines; ML-03 brings the tokenizer).
pub fn text(p: &pack::Pack, ids: &[u32]) -> String {
    let (Ok(v), Ok(at)) = (p.u8("vocab"), p.u8("vocab_at")) else {
        return String::new();
    };
    let at = |i: usize| u32::from_le_bytes(at[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
    let bytes: Vec<u8> = ids
        .iter()
        .flat_map(|&i| v[at(i as usize)..at(i as usize + 1)].to_vec())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
