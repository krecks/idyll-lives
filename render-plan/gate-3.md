# GATE-3: how far is our model runtime from its targets?

ML-01's spike (`crates/client/ml/src/spike/`), measured 2026-11-28 on the M3 Pro (18-core GPU, macOS 27.2), Chromium
1248 through Playwright 1.64.1 with WebGPU (Metal), headed, both clients served by the same Vite dev server of the
`m0/ml` worktree. "Today" was measured in the same session with today's tools on the TS client (`bun
tools/llm/bench.mjs`, `bun tools/voice/bench.mjs`); "Rust" is the spike's page through the same tool (`bun
tools/llm/bench.mjs --url http://localhost:<port>/rs`) or through `spike/drive.mjs` where today's tool has no switch
for it. Release wasm (fat LTO, wasm-opt), never the dev profile.

## The table (RUST-PLAN.md section 5)

| Measure | Today (onnxruntime-web, WebGPU) | Rust spike | Target | Holds? |
|---|---|---|---|---|
| Language model decode | 206.4 / 206.5 tok/s median (cold / warm page), 199.6 to 207.7 | **398.1 / 400.8 tok/s** median, 396.7 to 401.8 (an earlier run: 378 to 408) | ≥ 205 | **Yes, 1.9x** (measured) |
| A written line (the bench's five game asks, greedy) | 242 to 344 ms a line; prefill 178 ms uncached, 31 ms cached | first line (nothing cached, 466 tokens) 954 to 959 ms; next lines 176 to 217 ms; prefill 930 to 937 ms uncached, 153 to 159 ms cached | within 3.5 s | **Yes** (measured; see "Lines" below for what differs) |
| Speech | 26.8x real time over the 8 lines (3.3 to 3.7 s lines: vector field 88 to 94 ms, vocoder 32 to 34 ms) | **about 36x** for a 3 s line in Chrome (83 ms: text 1.8, vector field 65, vocoder 16.4), about 22x natively (Metal through wgpu-core) | ≥ 20x | **Likely** (an estimate from one measured block, see below) |
| Voice GPU memory loaded | 130.8 MB (peak 345 MB) | about 110 MB: the four graphs' weights as shipped, 8-bit, 106.6 MB, plus activations | ≤ 131 MB | **Likely** (estimate: no full voice runtime yet) |
| Frames while speaking | the director's 50 ms rule holds | proxy only: frames on a page drawing a 4 to 5 ms GPU pass at 1920x1080 stayed at p50 8.33 / p95 9.5 ms (idle 9.7 to 9.9), max 10.2 ms while decoding, 16.7 ms (one late frame) while writing lines; while the block bench ran p95 9.1 ms | no worse, both clients at 120 Hz | **Not measured as asked**: no Rust renderer exists yet, and the TS client was not run beside the ML worker |

Beside the table (section 7 and 1.6 rows the spike can answer):

| Measure | Today | Rust spike | Target |
|---|---|---|---|
| ML worker memory | about 221 MB (voice worker) | 11.1 MB wasm memory with the model on the GPU; 10.0 to 10.9 MB for the voice bench | ≤ 40 MB + KV cache |
| `client-ml.wasm` | ORT wasm 28.7 MB | 385 KB raw, **156 KB gzip** (+ glue 75 KB raw, 13.6 KB gzip) | ≤ 700 KB gzip |
| Model load (from the dev server) | 1.1 to 1.5 s (Cache API) | 1.3 s cold and warm: 196 MB gzip streamed through `DecompressionStream`, 8 MB staging, `writeBuffer` a tensor at a time, SHA-256 checked on the way (matches the pack) | - |
| First generate (kernels ready) | 103 to 111 ms | 31 to 35 ms (13 pipelines through `createComputePipelineAsync`, made at load) | - |
| LLM GPU memory | not counted by today's tool | 254 MB: weights 229 MB as exported (4-bit, f32 scales) + KV cache 25 MB (1024 positions, f32) + scratch | - |
| One CPU thread, language model (OD-19) | 2.4 tok/s (ORT wasm 4-bit, inventory 4.3, 2026-11-19) | **7.9 tok/s** (wasm simd128, one worker thread; prefill 103 ms a token) | - |
| One CPU thread, speech (OD-19) | 2.1 to 2.5x (ORT wasm, 2 threads) | **1.3 to 1.4x real time** (estimate from the block at 10.3 to 11.6 GMAC/s) | - |

## How each number was taken

**Language model.** The whole LFM2.5 350M decode in our own WGSL: 4-bit block-32 GEMV (input normed in workgroup
memory, 8 lanes a row), the short convolution with its two-column state, q/k RMS norm and rotary halves into an f32 KV
cache, softmax attention over it, SiLU-gated MLP with gate and up as one matrix, the last norm and the 65,536-row
output layer, and the sampler on the GPU (repetition penalty, greedy or top-k by a 4-pass radix select, top-p,
mulberry32). 88 dispatches a prompt token, 90 a written one, one compute pass; **8 written tokens a submit**, the
sampler writing the id where the next step's embed reads it; one 32-byte readback a chain. Greedy output equals
today's runtime's 24 ids on the oracle prompt (`cargo test -p client-ml --release spike`, GPU and the CPU reference
both). Decode tok/s counts the tokens after the first chain over the time after its readback (the first chain is in
the prefill time), as today's tool counts tokens over decode time.

**Lines.** The bench's five game asks (`web/src/llm/bench.ts` `gameAsks`), tokenized by today's tokenizer into
`fixtures.json` (`spike/oracle.mjs`; our tokenizer is ML-03's), three parts each, the state after the shared and
persona parts kept (conv state copied, KV rows kept): lines 2 to 5 read only the moment, as today. Differences that
make the Rust lines shorter than today's: no sentence-count rule, no barred first tokens, no `PLAIN` set (ML-03); the
reply ends at the closing quote or a stop token, checked on the host after each chain (13 to 20 tokens a line against
today's 14 to 42). The cold prefill is slow because the prompt is read as decode steps, one token a step (no batched
GEMM): 2 ms a prompt token against today's 0.4.

**Speech.** One Supertonic ConvNeXt block (the vector estimator's `main_blocks.0.convnext.0`: depthwise conv k5,
LayerNorm, 512 to 2048 to 512 8-bit block-32 pointwise layers as shipped, GELU by erf, gamma, residual), 3 dispatches,
checked against the CPU reference (worst relative difference 1.4e-6), timed at 15, 43, 129 and 258 frames (median of
5 runs of 40). The vocoder's ten blocks are the same shape. A line's estimate: each graph's multiply-adds a frame
(`cargo ml-pack voice` counts them from the shipped graphs: duration 0.33 M, text encoder 6.8 M, vector field 63.8 M,
vocoder 25.3 M) times its frames (14.36 latent frames a second, 6 steps; 86.13 vocoder frames a second; 15 characters
a second), at the block's measured rate for the nearest frame count (Chrome: 202 to 404 GMAC/s, native 152 to 222),
plus a dispatch floor (6.2 to 6.4 us in Chrome, 9.2 natively, measured as lone one-workgroup dispatches) once for
each matrix op of each graph each pass. Not counted: attention's activation-by-activation products, the
non-matrix ops' own cost beyond the block's, `Line.finish` (today 9 to 10 ms a line on the CPU, unchanged). ML-02
measures the real thing.

**Voice GPU memory.** The four graphs' stored weight bytes (8-bit pointwise, int8 per channel, f16 scales, what our
kernels read as they are; today ORT folds the int8 and f16 to f32 at load) plus the block's activations at 258
frames. Not a measure of a loaded voice runtime.

**Frames.** The bench page draws, every animation frame, a full-screen pass on its own WebGPU device into a
1920x1080 canvas (a stand-in for the renderer: 300 loops a pixel, about 4 to 5 ms of GPU; 600 loops already misses
120 Hz with nothing else running) while the ML worker, on its own device, writes the lines and the decode runs; the
page notes its frames' intervals in the windows the worker marks. Under that load decode falls to 188 / 192 / 199 /
205 tok/s at 1 / 2 / 8 / 16 tokens a submit, cached lines take 340 to 460 ms and the uncached first 1.9 s: Chrome
shares the GPU between the two devices and the frames keep their pace, the model takes what is left. The chain length
barely changes the frames (p95 9.5 to 9.8 ms at every length).

## What it means for ML-01b

- The language model already beats its target by 1.9x without `subgroups`, `dot4I8Packed` or f16: token chaining
  and the fused normed GEMV were the levers (8 lanes a row instead of 32 took native decode from 292 to 368 tok/s).
  Its weak point is **prefill** (5x slower than today uncached): a tiled 4-bit GEMM for prompts is the first kernel
  work, before anything in the decode path. It matters for the first line of a resident (today 344 ms, Rust 954 ms)
  and doubly under render load (1.9 s).
- Speech is estimated at about 36x in Chrome, on a naive 8-bit GEMM (one frame-strip of 8 a thread, the input read
  from global memory, 176 to 404 GMAC/s, a fraction of the GPU): the GEMM is ML-01b's first speech item, then the
  dispatch count of the hand-written graphs (ML-02 measures it).
- Native Metal through wgpu-core runs the same WGSL 1.6x slower than Chrome for the block and at about 0.9x for the
  decode: native numbers are for checks, gate numbers come from the browser.
- OD-19: one thread is under 2x real time for speech (1.3 to 1.4x), so sharded CPU workers would be needed if the
  step-down is in use (how often it fires today was not measured here); one thread writes 7.9 tok/s, 3x today's CPU
  path, too slow for a line within 3.5 s (a 20-token line plus a 60-token moment is about 8.7 s).
