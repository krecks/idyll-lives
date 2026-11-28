//! ML-01, the model spike (GATE-3, `render-plan/gate-3.md`): LFM2.5's decode on our own WGSL kernels (4-bit GEMV,
//! attention over a KV cache, short convolutions, chained on-GPU sampling, 8 tokens a submit), its weights streamed
//! to the GPU, one Supertonic ConvNeXt block, and the same on one CPU thread; the `llm-bench` and `voice-bench`
//! pages with today's hooks (`__llmPerf`, `__voicePerf`). ML-02 to ML-04 take what holds into `llm`, `tts`,
//! `kernels`; the rest goes with this folder.

pub mod cpu;
pub mod gpu;
pub mod pack;

#[cfg(test)]
mod tests;

/// Token ids as text, through the pack's vocabulary (enough to read the spike's lines; ML-03 brings the tokenizer).
pub fn text(p: &pack::Pack, ids: &[u32]) -> String {
    let (Ok(v), Ok(at)) = (p.u8("vocab"), p.u8("vocab_at")) else { return String::new() };
    let at = |i: usize| u32::from_le_bytes(at[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
    let bytes: Vec<u8> = ids.iter().flat_map(|&i| v[at(i as usize)..at(i as usize + 1)].to_vec()).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
