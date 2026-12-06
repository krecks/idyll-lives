//! The bench's numbers in the shapes the tools read (`web/src/debug/bench.ts`, `benchTime.ts`, `perf.ts`,
//! `gameplayStats.ts`): plain functions over what the client measured, so they test natively.

use client_render::frame::Renderer;
use serde_json::{Value, json};

/// `stats(values)` of `bench.ts`: the mean, the 50th, 95th and 99th percentiles (the value at ⌊q·n⌋ of the sorted
/// list) and the longest; null for none.
pub fn stats(values: &[f64]) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = |q: f64| sorted[((q * sorted.len() as f64) as usize).min(sorted.len() - 1)];
    json!({
        "avg": values.iter().sum::<f64>() / values.len() as f64,
        "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": sorted[sorted.len() - 1],
    })
}

/// `fingerprint` of `benchTime.ts`: FNV-1a over whole numbers (each as JS's `n | 0`), as 8 hex digits.
pub fn fingerprint(lists: &[&[f64]]) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for list in lists {
        for n in *list {
            h ^= *n as i64 as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
    }
    format!("{h:08x}")
}

/// `RenderStats` (`render/types.ts`) as the tools read it.
pub fn render_stats(renderer: &Renderer) -> Value {
    let s = renderer.stats();
    json!({
        "backend": s.backend, "preset": s.preset, "fps": s.fps, "frameMs": s.frame_ms, "cpuMs": s.cpu_ms,
        "drawCalls": s.draw_calls, "holdStillFrames": s.hold_still_frames, "renderWidth": s.render_width,
        "renderHeight": s.render_height, "renderScale": s.render_scale, "refreshHz": s.refresh_hz,
        "refreshDivisor": s.refresh_divisor, "gpuMs": s.gpu_ms, "residentsMs": s.residents_ms,
        "vram": s.vram.map(|v| json!({ "tex": v.tex, "geom": v.geom, "total": v.total })),
    })
}

/// `gpuPasses()`: per pass name since the measure began (`Timing::restart`), over the frames timed since: `ms` the
/// mean stamp of one pass, `count` how many a frame it was in, `frames` the timed frames it was in, `share` of all
/// timed frames, `own` the mean a timed frame of the part of the frame that ended with it (`timing.rs`: own times add
/// up to the frame's busy time; on Apple GPUs a stamp holds the passes before it too).
pub fn gpu_passes(renderer: &Renderer) -> Value {
    let (sums, timed) = renderer.timing.sums();
    let per = |n: f64, d: u32| if d > 0 { n / f64::from(d) } else { 0.0 };
    sums.iter()
        .map(|s| {
            json!({ "name": s.name, "ms": per(s.ms, s.passes), "frames": s.frames,
                "count": per(f64::from(s.passes), s.frames), "share": per(f64::from(s.frames), timed),
                "own": per(s.own, timed) })
        })
        .collect()
}

/// `benchInfo().passes` (`RenderPassInfo`): the passes the GPU timing named, at the scene's size.
/// shortcut: every pass is taken at the render size with the canvas' colour format and no depth; upgrade when the
/// renderer lists its targets (R-02 on).
pub fn passes(renderer: &Renderer) -> Vec<Value> {
    let (width, height, _) = renderer.render_size();
    let color = renderer.gpu.format.block_copy_size(None).unwrap_or(4);
    renderer
        .timing
        .passes()
        .iter()
        .map(|(name, _)| {
            json!({ "name": name, "width": width, "height": height, "samples": 1, "colorBytes": color,
                "depthBytes": 0 })
        })
        .collect()
}

/// `MemoryCensus` (`render/types.ts`) from what the renderer counts, and the client's own wasm memory
/// (RUST-PLAN.md 1.6: each worker's `WebAssembly.Memory`).
pub fn census(renderer: &Renderer, wasm_bytes: f64) -> Value {
    let v = &renderer.stats.vram;
    let kind = |gpu: f64| json!({ "count": 0, "bytes": 0, "released": 0, "gpuBytes": gpu });
    json!({
        "storage": { "geometry": kind(v.geometry), "other": kind(v.other) },
        "textureLevels": 0,
        "texturesWithLevels": 0,
        "textureGpuBytes": v.textures,
        "modelFiles": { "files": 0, "pieceBytes": 0, "clipBytes": 0 },
        "owners": {},
        "wasm": { "client": wasm_bytes },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_match_the_benchs() {
        // (The values bench.ts gives for the same list.)
        let s = stats(&[5.0, 1.0, 4.0, 2.0, 3.0, 9.0, 8.0, 7.0, 6.0, 10.0]);
        assert_eq!(
            s,
            json!({ "avg": 5.5, "p50": 6.0, "p95": 10.0, "p99": 10.0, "max": 10.0 })
        );
        assert_eq!(stats(&[]), Value::Null);
    }

    #[test]
    fn the_fingerprint_is_benchtimes() {
        // (benchTime.ts's `fingerprint` on the same lists, run in bun.)
        assert_eq!(fingerprint(&[&[0.0; 3], &[0.0; 3], &[0.0; 3]]), "c8e581ff");
        assert_eq!(
            fingerprint(&[&[12.0, 7.0, -3.0], &[1.0], &[4_000_000_000.0]]),
            "89a5458a"
        );
        assert_eq!(fingerprint(&[]), "811c9dc5");
    }
}
