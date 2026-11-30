#!/usr/bin/env bun
/**
 * Today's speech runtime as the oracle for ours (dev only, never shipped). From web/:
 *
 *   bun ../crates/client/ml/src/tts/oracle.mjs nfkd       writes tts/nfkd.bin (the browser's NFKD, for the pack)
 *   bun ../crates/client/ml/src/tts/oracle.mjs fixtures   writes tts/fixtures/*.bin + index.json from ONNX Runtime
 *
 * nfkd.bin: u32 count, then count × (code point, start, length) sorted by code point, then the u32 code points
 * (Hangul syllables are left out: the runtime decomposes them by the Unicode formula).
 *
 * The fixtures: for each case, each graph run alone by ONNX Runtime (CPU, its WASM build, as `tools/voice/engine.mjs`)
 * on inputs our runtime is given too: the text ids, the duration, the text encoding, one flow step (from the seeded
 * noise) and the six-step latent, and the vocoder's samples from it.
 */

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { gunzipSync } from 'node:zlib';

const here = new URL('./', import.meta.url);
const web = new URL('../../../../../web/', import.meta.url);
const mode = process.argv[2];

if (mode === 'nfkd') {
  const entries = [];
  const chars = [];
  for (let c = 0; c < 0x110000; c++) {
    if (c >= 0xd800 && c < 0xe000) continue;
    if (c >= 0xac00 && c <= 0xd7a3) continue;
    const s = String.fromCodePoint(c);
    const d = [...s.normalize('NFKD')].map((x) => x.codePointAt(0));
    if (d.length === 1 && d[0] === c) continue;
    entries.push([c, chars.length, d.length]);
    chars.push(...d);
  }
  const out = new Uint32Array(1 + entries.length * 3 + chars.length);
  out[0] = entries.length;
  entries.forEach((e, i) => out.set(e, 1 + i * 3));
  out.set(chars, 1 + entries.length * 3);
  writeFileSync(new URL('nfkd.bin', here), out);
  console.log(`nfkd.bin: ${entries.length} entries, ${chars.length} code points`);
  process.exit(0);
}

if (mode !== 'fixtures') {
  console.error('usage: oracle.mjs nfkd | fixtures');
  process.exit(1);
}

const require = createRequire(new URL('package.json', web));
const ort = require('onnxruntime-web');
ort.env.wasm.numThreads = 4;
ort.env.logLevel = 'error';
const { prepareText, parseStyle, STEPS } = await import(new URL('src/voice/supertonic.ts', web).href);
const dir = new URL('public/voice/supertonic-3/', web);
const file = (n) => readFileSync(new URL(n, dir));
const json = (n) => JSON.parse(file(n).toString());
const indexer = json('unicode_indexer.json');
const config = json('tts.json');
const sessions = {};
for (const [k, n] of Object.entries({ duration: 'duration_predictor', text: 'text_encoder', vector: 'vector_estimator', vocoder: 'vocoder' })) {
  sessions[k] = await ort.InferenceSession.create(gunzipSync(file(`${n}.onnxz`)), { executionProviders: ['wasm'], graphOptimizationLevel: 'all' });
}

/** The seeded noise (`supertonic.ts`, private there): standard normal by Box–Muller on a hashed stream. */
function uniform(seed, i) {
  let h = (Math.imul(seed ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul(i + 1, 0x27d4eb2f)) >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x7feb352d);
  h = Math.imul(h ^ (h >>> 15), 0x846ca68b);
  h ^= h >>> 16;
  return ((h >>> 0) + 0.5) / 4294967296;
}
function hashString(s) {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193);
  return h >>> 0;
}
function noise(seed, n) {
  const out = new Float32Array(n);
  for (let i = 0; i < n; i++) out[i] = Math.sqrt(-2 * Math.log(uniform(seed, 2 * i))) * Math.cos(2 * Math.PI * uniform(seed, 2 * i + 1));
  return out;
}

const CASES = [
  { text: 'Hello there!', style: 'M1', speed: 1 },
  { text: "Café — “naïve” idea… isn't it?", style: 'F3', speed: 1.1 },
];
const out = new URL('fixtures/', here);
mkdirSync(out, { recursive: true });
const index = [];
const put = (name, data) => {
  writeFileSync(new URL(name, out), Buffer.from(data.buffer, data.byteOffset, data.byteLength));
  return name;
};
for (const [ci, c] of CASES.entries()) {
  const style = parseStyle(json(`${c.style}.json`));
  const prepared = prepareText(c.text);
  const ids = [...prepared].map((ch) => {
    const k = ch.codePointAt(0);
    return k < indexer.length ? indexer[k] : -1;
  });
  const n = ids.length;
  const textIds = new ort.Tensor('int64', BigInt64Array.from(ids.map(BigInt)), [1, n]);
  const textMask = new ort.Tensor('float32', new Float32Array(n).fill(1), [1, 1, n]);
  const styleTtl = new ort.Tensor('float32', style.ttl.data, style.ttl.dims);
  const styleDp = new ort.Tensor('float32', style.dp.data, style.dp.dims);
  const duration = (await sessions.duration.run({ text_ids: textIds, style_dp: styleDp, text_mask: textMask })).duration.data[0];
  const textEmb = (await sessions.text.run({ text_ids: textIds, style_ttl: styleTtl, text_mask: textMask })).text_emb;
  const speed = 1.05 * c.speed;
  const seconds = duration / speed;
  const rate = config.ae.sample_rate;
  const chunk = config.ae.base_chunk_size * config.ttl.chunk_compress_factor;
  const dim = config.ttl.latent_dim * config.ttl.chunk_compress_factor;
  const frames = Math.max(1, Math.ceil(Math.floor(seconds * rate) / chunk));
  const z = noise(hashString(`${c.style}|${speed.toFixed(3)}|${c.text}`), dim * frames);
  let latent = new ort.Tensor('float32', z, [1, dim, frames]);
  const latentMask = new ort.Tensor('float32', new Float32Array(frames).fill(1), [1, 1, frames]);
  const total = new ort.Tensor('float32', Float32Array.of(STEPS), [1]);
  let step0;
  for (let step = 0; step < STEPS; step++) {
    latent = (
      await sessions.vector.run({
        noisy_latent: latent,
        text_emb: textEmb,
        style_ttl: styleTtl,
        latent_mask: latentMask,
        text_mask: textMask,
        current_step: new ort.Tensor('float32', Float32Array.of(step), [1]),
        total_step: total,
      })
    ).denoised_latent;
    if (step === 0) step0 = latent.data;
  }
  const wav = (await sessions.vocoder.run({ latent })).wav_tts.data;
  index.push({
    text: c.text,
    style: c.style,
    speed: c.speed,
    prepared,
    ids,
    duration,
    frames,
    textEmb: put(`${ci}.text_emb.bin`, textEmb.data),
    noise: put(`${ci}.noise.bin`, z),
    step0: put(`${ci}.step0.bin`, step0),
    latent: put(`${ci}.latent.bin`, latent.data),
    wav: put(`${ci}.wav.bin`, wav),
  });
  console.log(`case ${ci}: ${n} ids, duration ${duration.toFixed(4)} s, ${frames} frames, ${wav.length} samples`);
}
writeFileSync(new URL('index.json', out), `${JSON.stringify(index, null, 1)}\n`);
