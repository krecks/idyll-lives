#!/usr/bin/env bun
/**
 * GATE-4 (RUST-PLAN.md 8.2, AU-01): the Rust mixer in the audio worklet, measured in Chromium with WebGPU flags and
 * a real audio device (headed by default: macOS's CoreAudio, not a fake sink).
 *
 *   bun tools/bench/audio.mjs [--minutes 10] [--voices 64] [--master 0.05] [--busy] [--no-clock] [--headless]
 *                             [--port <p>] [--out <file.json>]
 *
 * Needs the Rust client's site with the dev feature (the spike's exports in the client module):
 *   LL_RS_PROFILE=client-dev LL_RS_FEATURES=dev tools/wasm-cache.sh client && tools/wasm-cache.sh shell &&
 *   tools/wasm-cache.sh audio && tools/wasm-cache.sh simworker && tools/wasm-cache.sh ml && cargo client-loader --no-build
 *
 * Steps: the offline check (one second through the worklet, sample by sample against the sums made in Rust); the
 * latency of today's graph (`new AudioContext()`, buffer → gain → biquad → panner → compressor, as the TS client);
 * then `--voices` loops + 3 rooms for `--minutes`, the page ticking the mixer at 60 Hz (pan, cutoff, gain of every
 * voice, a blip every 0.5 s). The processor times each quantum on a clock worker's SharedArrayBuffer (the worklet
 * scope has no `performance`); `--no-clock` leaves that worker out. `--busy`: the page's thread blocked 200 ms of
 * every 500 (the producer starves; the worklet must not). Underruns: Chrome's `AudioContext.playbackStats`.
 */

import { readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { launchArgs, playwright, serve, WEB } from './lib/browser.mjs';

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};
const flag = (name) => process.argv.includes(`--${name}`);
const minutes = Number(arg('minutes', 10));
const voices = Number(arg('voices', 64));
const master = Number(arg('master', 0.05));

const assets = readdirSync(join(WEB, '.rs/assets'));
const pick = (re) => {
  const found = assets.filter((f) => re.test(f));
  if (found.length !== 1) throw new Error(`web/.rs/assets: ${found.length} files match ${re} (build the site: see the header)`);
  return `/assets/${found[0]}`;
};
const files = {
  glue: pick(/^client-[0-9a-f]{8}\.js$/),
  wasm: pick(/^client-[0-9a-f]{8}\.wasm$/),
  engine: pick(/^audio-engine-[0-9a-f]{8}\.wasm$/),
  worklet: pick(/^audio-worklet-[0-9a-f]{8}\.js$/),
};

const { url, stop } = await serve({ port: arg('port') ? Number(arg('port')) : undefined });
const { chromium } = await playwright();
const browser = await chromium.launch({
  channel: 'chromium',
  headless: flag('headless'),
  args: [...launchArgs(), '--autoplay-policy=no-user-gesture-required'],
});
const page = await browser.newPage();
page.on('console', (m) => /error|panic/i.test(m.text()) && console.log('[page]', m.text()));
page.on('pageerror', (e) => console.log('[page error]', e.message));
await page.goto(`${url}/rs/`);
await page.waitForFunction(() => window.crossOriginIsolated, null, { timeout: 60_000 });

await page.evaluate(async (f) => {
  const m = await import(f.glue);
  await m.default({ module_or_path: f.wasm });
  window.__spike = m;
}, files);

const offline = await page.evaluate((f) => window.__spike.audio_spike_offline(f.worklet, f.engine), files);
console.log('offline check', JSON.stringify(offline));

const today = await page.evaluate(async () => {
  const ctx = new AudioContext();
  const buf = ctx.createBuffer(2, ctx.sampleRate, ctx.sampleRate);
  for (let c = 0; c < 2; c++) buf.getChannelData(c).forEach((_, i, d) => (d[i] = Math.random() * 0.01 - 0.005));
  const src = ctx.createBufferSource();
  src.buffer = buf;
  src.loop = true;
  const gain = ctx.createGain();
  const filter = ctx.createBiquadFilter();
  const pan = ctx.createStereoPanner();
  const limit = ctx.createDynamicsCompressor();
  src.connect(gain).connect(filter).connect(pan).connect(limit).connect(ctx.destination);
  src.start();
  await new Promise((r) => setTimeout(r, 3000));
  const p = ctx.playbackStats;
  const said = { baseLatency: ctx.baseLatency, outputLatency: ctx.outputLatency, averageLatency: p?.averageLatency, maximumLatency: p?.maximumLatency, underrunEvents: p?.underrunEvents };
  await ctx.close();
  return said;
});
console.log("today's graph", JSON.stringify(today));

const started = await page.evaluate(
  async ({ f, voices, master, clock, busy }) => {
    let shared;
    if (clock) {
      shared = new SharedArrayBuffer(8);
      const src = 'onmessage = (e) => { const c = new Float64Array(e.data); for (;;) c[0] = performance.now(); };';
      window.__clock = new Worker(URL.createObjectURL(new Blob([src], { type: 'text/javascript' })));
      window.__clock.postMessage(shared);
    }
    const said = await window.__spike.audio_spike_start(f.worklet, f.engine, voices, master, shared);
    window.__ticks = 0;
    window.__tick = setInterval(() => {
      window.__spike.audio_spike_tick(performance.now());
      window.__ticks++;
    }, 16);
    if (busy) {
      window.__busy = setInterval(() => {
        const t = performance.now();
        while (performance.now() - t < 200);
      }, 500);
    }
    return said;
  },
  { f: files, voices, master, clock: !flag('no-clock'), busy: flag('busy') },
);
console.log('started', JSON.stringify(started));

const S = { playing: 2, commands: 3, errors: 4, spentMax: 6, spentMean: 7, timed: 8, over: 9, budget: 10, peak: 11, bufsReady: 12, partsReady: 13, started: 15, speaking: 16, duck: 17, limit: 18, hist: 24 };
const HIST_US = 25;
const read = () => page.evaluate(() => ({ ...window.__spike.audio_spike_stats(), ticks: window.__ticks }));
const summary = (s) => {
  const st = Array.from(s.stats);
  const hist = st.slice(S.hist);
  const total = hist.reduce((a, b) => a + b, 0);
  const pct = (q) => {
    let seen = 0;
    for (let i = 0; i < hist.length; i++) if ((seen += hist[i]) >= q * total) return i === hist.length - 1 ? `>${i * HIST_US}` : (i + 1) * HIST_US;
    return null;
  };
  return {
    seconds: +(s.frames / started.rate).toFixed(1),
    contextTime: +s.time.toFixed(1),
    playing: st[S.playing],
    errors: st[S.errors],
    commands: st[S.commands],
    voicesStarted: st[S.started],
    blips: s.blips,
    ticks: s.ticks,
    partitionsReady: st[S.partsReady],
    timedQuanta: st[S.timed],
    meanUs: st[S.spentMean] / 10,
    maxUs: st[S.spentMax] / 10,
    p50Us: pct(0.5),
    p99Us: pct(0.99),
    p999Us: pct(0.999),
    budgetUs: st[S.budget] / 10,
    overBudget: st[S.over],
    peak: st[S.peak] / 1e6,
    speaking: st[S.speaking],
    duck: st[S.duck] / 1e6,
    limiterDb: st[S.limit] / 100,
    baseLatency: s.baseLatency,
    outputLatency: s.outputLatency,
    playback: s.playback,
    hist,
  };
};

/** The quanta after `warm` (a summary taken after the first seconds: compile tier-up, rooms transformed): their
 * percentiles, most and over-budget count from the histograms' difference (to its 25 µs buckets). */
const since = (warm, s) => {
  const hist = s.hist.map((n, i) => n - warm.hist[i]);
  const total = hist.reduce((a, b) => a + b, 0);
  const edge = (i) => (i === hist.length - 1 ? `>${i * HIST_US}` : (i + 1) * HIST_US);
  const pct = (q) => {
    let seen = 0;
    for (let i = 0; i < hist.length; i++) if ((seen += hist[i]) >= q * total) return edge(i);
    return null;
  };
  const top = hist.findLastIndex((n) => n > 0);
  const over = hist.reduce((a, n, i) => a + (i * HIST_US >= s.budgetUs ? n : 0), 0);
  return { quanta: total, p50Us: pct(0.5), p99Us: pct(0.99), p999Us: pct(0.999), p9999Us: pct(0.9999), maxUs: top < 0 ? null : edge(top), overBudget: over };
};

await new Promise((r) => setTimeout(r, 5000));
const warm = summary(await read());
const end = Date.now() + minutes * 60_000;
const samples = [];
while (Date.now() < end) {
  await new Promise((r) => setTimeout(r, Math.min(30_000, Math.max(0, end - Date.now()))));
  const s = summary(await read());
  samples.push({ ...s, hist: undefined });
  console.log(
    `${s.seconds}s: mean ${s.meanUs} µs, p99 ≤${s.p99Us} µs, max ${s.maxUs} µs (budget ${s.budgetUs}); over ${s.overBudget}; underruns ${s.playback?.underrunEvents} (${s.playback?.underrunDuration} s); playing ${s.playing}; errors ${s.errors}`,
  );
}
const last = summary(await read());
last.afterWarmUp = since(warm, last);
await page.evaluate(() => window.__spike.audio_spike_stop());
await browser.close();
stop();
const result = { when: new Date().toISOString(), minutes, voices, master, busy: flag('busy'), clock: !flag('no-clock'), headless: flag('headless'), offline, today, started, last, samples };
console.log(JSON.stringify({ ...last, hist: undefined }));
if (arg('out')) writeFileSync(arg('out'), JSON.stringify(result, null, 1));
process.exit(0);
