#!/usr/bin/env bun
/**
 * Measures the Rust client's GPU-driven core (RUST-PLAN.md R-02) on a real mesh set in Chromium: the scene
 * `rs-gpu-capture.mjs` took out of the old TS client (a kept `.meshset`: that tool is gone) is drawn by the client's
 * probe (`?probe=gpu`, a bench build:
 * `crates/client/app/src/main_loop.rs`, `crates/client/render/src/gpu/measure.rs`) in the ten views a frame can
 * have, once a mode: templates merged or not, indexed batches or cluster pulling (64 or 128 triangles) in all views
 * or in some. A mode's row has the draw commands a view, the GPU's time for the frame and for each pass (timestamps),
 * the client thread's time, the glue calls a frame (every call the client's wasm makes into JavaScript, counted by
 * wrapping its imports), and whether the cull's lists and counts equal the CPU's.
 *
 *   cargo client-loader --bench && bun tools/bench/rs-gpu.mjs [--set bench-results/rs-gpu/village.meshset]
 *       [--modes indexed,merged,…] [--cameras 1,0] [--thread main|worker] [--secs 5] [--runs 1] [--port 5395] [--headed]
 *       [--throughput] [--still] [--out bench-results/rs-gpu]
 *
 * Chromium runs without `--enable-unsafe-webgpu` (players do not have it), and the device's features are checked
 * to hold nothing experimental. Uses the dev server answering on `--port`, or starts one. Needs Playwright like
 * render.mjs (`PLAYWRIGHT`). Exits non-zero when a check fails.
 */

import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launchArgs, playwright, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const set = flag('set', join(ROOT, 'bench-results/rs-gpu/village.meshset'));
const out = flag('out', join(ROOT, 'bench-results/rs-gpu'));
const secs = Number(flag('secs', '5'));
/** Times each mode is run: the table has the medians of the times. */
const runs = Number(flag('runs', '1'));
const thread = flag('thread', 'main');
/** No vsync and no frame cap: the frames a second are what the whole pipeline (client, GPU process, GPU) can do. */
const throughput = args.includes('--throughput');
/** The main camera stands, and every mode's picture is kept (`rs-<mode>.png`): to compare the paths' pictures. */
const still = args.includes('--still');
if (!existsSync(set)) throw new Error(`${set}: no mesh set (one kept from the old TS client's rs-gpu-capture.mjs; nothing makes one now)`);

/** The views, as `gpu/measure.rs` has them, and the bit masks of some. */
const VIEWS = ['main', 'sun still', 'sun movers', 'lamp 0', 'lamp 1', 'lamp 2', 'lamp 3', 'mirror 0', 'mirror 1', 'thumbnail'];
const ALL = (1 << VIEWS.length) - 1;
const NOT_MAIN = ALL & ~1;
/** The modes: the probe's URL flags. `drawn`: the views drawn a frame (all ten is the worst frame there can be). */
const MODES = {
  // One batch a (region, pipeline, mesh), as the old TS client's draws were.
  indexed: { merged: 0 },
  // A template's meshes merged.
  merged: { merged: 1 },
  'merged-128m': { merged: 1, region: 128 },
  'merged-256m': { merged: 1, region: 256 },
  // Every view by cluster pulling.
  'pulled-64': { merged: 1, tris: 64, pulled: ALL },
  'pulled-128': { merged: 1, tris: 128, pulled: ALL },
  'pulled-256': { merged: 1, tris: 256, pulled: ALL },
  // Only the meshes of at least so many triangles have clusters: the small ones stay indexed batches.
  'pulled-128-min256': { merged: 1, tris: 128, pulled: ALL, min: 256 },
  'pulled-128-min1024': { merged: 1, tris: 128, pulled: ALL, min: 1024 },
  'pulled-128-min4096': { merged: 1, tris: 128, pulled: ALL, min: 4096 },
  'pulled-128-min2048': { merged: 1, tris: 128, pulled: ALL, min: 2048 },
  'main-pulled-128-min256': { merged: 1, tris: 128, pulled: ALL, min: 256, drawn: 1 },
  'main-pulled-128-min1024': { merged: 1, tris: 128, pulled: ALL, min: 1024, drawn: 1 },
  'main-pulled-128-min2048': { merged: 1, tris: 128, pulled: ALL, min: 2048, drawn: 1 },
  'main-pulled-128-min4096': { merged: 1, tris: 128, pulled: ALL, min: 4096, drawn: 1 },
  'day-pulled-128-min1024': { merged: 1, tris: 128, pulled: ALL, min: 1024, drawn: 3 },
  'day-pulled-128-min2048': { merged: 1, tris: 128, pulled: ALL, min: 2048, drawn: 3 },
  'day-pulled-128-min4096': { merged: 1, tris: 128, pulled: ALL, min: 4096, drawn: 3 },
  'day-pulled-128-min2048-untimed': { merged: 1, tris: 128, pulled: ALL, min: 2048, drawn: 3, gputime: 0 },
  'pulled-128-min2048-untimed': { merged: 1, tris: 128, pulled: ALL, min: 2048, gputime: 0 },
  // The main view by indexed batches, the others by cluster pulling.
  'split-64': { merged: 1, tris: 64, pulled: NOT_MAIN },
  'split-128': { merged: 1, tris: 128, pulled: NOT_MAIN },
  // One view at a time, each way: what a view costs (passes overlap on Apple GPUs, so by the frame's time).
  'main-indexed': { merged: 1, drawn: 1 },
  'main-pulled-64': { merged: 1, tris: 64, pulled: ALL, drawn: 1 },
  'main-pulled-128': { merged: 1, tris: 128, pulled: ALL, drawn: 1 },
  'main-pulled-256': { merged: 1, tris: 256, pulled: ALL, drawn: 1 },
  'sun-indexed': { merged: 1, drawn: 2 },
  'sun-pulled-64': { merged: 1, tris: 64, pulled: ALL, drawn: 2 },
  'sun-pulled-128': { merged: 1, tris: 128, pulled: ALL, drawn: 2 },
  // A day frame as the budgeter lets it be: the main view and one heavy extra (the sun's still map).
  'day-indexed': { merged: 1, drawn: 3 },
  'day-split-128': { merged: 1, tris: 128, pulled: NOT_MAIN, drawn: 3 },
  'day-pulled-128': { merged: 1, tris: 128, pulled: ALL, drawn: 3 },
  // Without `indirect-first-instance`: the uniform at a dynamic offset.
  'split-128-nofirst': { merged: 1, tris: 128, pulled: NOT_MAIN, first: 0 },
  // As a player has the frame: no GPU timing (its timestamp writes are glue calls too).
  'merged-untimed': { merged: 1, gputime: 0 },
  'pulled-128-untimed': { merged: 1, tris: 128, pulled: ALL, gputime: 0 },
  'split-128-untimed': { merged: 1, tris: 128, pulled: NOT_MAIN, gputime: 0 },
  'day-indexed-untimed': { merged: 1, drawn: 3, gputime: 0 },
  'day-pulled-128-untimed': { merged: 1, tris: 128, pulled: ALL, drawn: 3, gputime: 0 },
};
const modes = flag('modes', Object.keys(MODES).join(',')).split(',');
/** The capture's cameras: 0 wide, 1 orbit. */
const cameras = flag('cameras', '1').split(',').map(Number);

// The mesh set, served to the page (another origin: the dev server serves only the site).
const files = Bun.serve({
  port: 0,
  fetch: () => new Response(Bun.file(set), { headers: { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin', 'content-type': 'application/octet-stream' } }),
});
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5395')) });
const { chromium } = await playwright();
const browser = await chromium.launch({
  headless: !args.includes('--headed'),
  ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
  // (No unsafe WebGPU: no experimental feature can be granted. The developer features keep full-precision timestamps.)
  args: launchArgs({ throughput }).filter((a) => a !== '--enable-unsafe-webgpu'),
});

/**
 * In the client's thread, before its module starts: every import of every wasm module counted by name
 * (`self.__glue`), and the features each device was asked for kept (`self.__asked`).
 */
function count() {
  const glue = (self.__glue = { calls: 0, names: new Map() });
  const wrap = (imports) => {
    for (const module of Object.values(imports ?? {})) {
      for (const [name, f] of Object.entries(module)) {
        if (typeof f !== 'function') continue;
        // (wasm-bindgen's names: `__wbg_<method>_<hash>`.)
        const short = name.replace(/^__wbg_/, '').replace(/_[0-9a-f]{16}$/, '');
        module[name] = function (...a) {
          glue.calls++;
          glue.names.set(short, (glue.names.get(short) ?? 0) + 1);
          return f.apply(this, a);
        };
      }
    }
    return imports;
  };
  for (const name of ['instantiate', 'instantiateStreaming']) {
    const was = WebAssembly[name];
    WebAssembly[name] = (source, imports) => was.call(WebAssembly, source, wrap(imports));
  }
  self.__asked = [];
  if (self.GPUAdapter) {
    const request = GPUAdapter.prototype.requestDevice;
    GPUAdapter.prototype.requestDevice = function (descriptor) {
      self.__asked.push([...(descriptor?.requiredFeatures ?? [])]);
      return request.call(this, descriptor);
    };
  }
}

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const probe = (page) => page.evaluate(() => JSON.parse(document.title)).catch(() => null);
async function until(page, test, timeout) {
  const met = (src) => {
    try {
      return Boolean(new Function('p', `return ${src}`)(JSON.parse(document.title)));
    } catch {
      return false;
    }
  };
  await page.waitForFunction(met, test, { timeout, polling: 50 }).catch(() => {});
  return probe(page);
}

let failed = 0;
const check = (label, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${label.padEnd(22)} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 600)}`}`);
};

mkdirSync(out, { recursive: true });
const rows = [];
for (const camera of cameras) {
  for (const mode of Array.from({ length: runs }, () => modes).flat()) {
    const label = `${mode}${cameras.length > 1 ? `@${camera}` : ''}`;
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 1 });
    if (thread === 'main') await context.addInitScript(count);
    const page = await context.newPage();
    const logs = [];
    page.on('console', (m) => logs.push(m.text()));
    page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
    const query = new URLSearchParams({ probe: 'gpu', set: `http://localhost:${files.port}/set`, camera, ...MODES[mode], ...(still ? { round: 0 } : {}), ...(thread === 'main' ? { thread: 'main' } : {}) });
    await page.goto(`${server.url}/rs/?${query}`);
    // (The scene's download, its meshes into the core, the pipelines; then frames to warm up on.)
    let p = await until(page, 'p.ready && p.frames >= 120 || p.failed', 180_000);
    if (!p?.ready) {
      check(label, 'the scene loads and draws', false, [p, logs.slice(-8)]);
      await context.close();
      continue;
    }
    if (still || mode === modes[0]) await page.screenshot({ path: join(out, `rs-${label}.png`) });
    // The averages from here on.
    await wait(1500);
    await page.keyboard.press('KeyZ');
    await wait(100);
    // (The frames drawn, the time and the glue calls so far, read together.)
    const reading = () => page.evaluate(() => ({ frames: JSON.parse(document.title).frames, at: performance.now(), calls: self.__glue?.calls ?? 0, names: [...(self.__glue?.names ?? [])] }));
    const from = await reading();
    await wait(secs * 1000);
    const to = await reading();
    p = await probe(page);
    // The cull against the CPU's.
    await page.keyboard.press('KeyK');
    const checked = (await until(page, 'p.checked', 120_000))?.checked;
    const asked = thread === 'main' ? await page.evaluate(() => self.__asked) : null;
    await context.close();

    const row = { ...p, mode, camera, thread, checked };
    const n = Math.max(1, to.frames - from.frames);
    row.fps = (n * 1000) / (to.at - from.at);
    if (thread === 'main') {
      const before = new Map(from.names);
      row.glue = (to.calls - from.calls) / n;
      row.glueNames = to.names
        .map(([name, calls]) => [name, (calls - (before.get(name) ?? 0)) / n])
        .filter(([, perFrame]) => perFrame >= 0.5)
        .sort((a, b) => b[1] - a[1]);
      row.asked = asked;
    }
    rows.push(row);
    const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|error/i.test(l));
    check(label, 'no WebGPU error, no panic', errors.length === 0, errors.slice(0, 4));
    check(label, 'counts and order equal the CPU cull', checked?.equal === true, checked?.differs ?? checked);
    // (The target is a frame as a player has it. All ten views at once with the bench's GPU timing on, 44 calls of
    // its own, is only recorded.)
    const played = MODES[mode].gputime === 0 || MODES[mode].drawn !== undefined;
    if (row.glue !== undefined && played) check(label, `glue calls a frame ≤ 300 (${row.glue.toFixed(0)})`, row.glue <= 300, row.glueNames?.slice(0, 12));
    if (asked) check(label, 'no experimental feature asked for', asked.length > 0 && asked.flat().every((f) => !/experimental/i.test(f)), asked);
    if (MODES[mode].gputime !== 0) check(label, 'GPU times by timestamps at full precision', p.timing === 'Passes' && p.coarse === false, [p.timing, p.coarse]);
    const total = p.views.reduce((sum, v) => sum + v.draws, 0);
    console.log(`     ${label.padEnd(22)} draws ${total} (main ${p.views[0].draws}), GPU ${p.gpuMs?.toFixed(2)} ms, CPU ${p.cpuMs.toFixed(2)} ms, ${row.fps.toFixed(1)} fps, glue ${row.glue?.toFixed(0) ?? '-'}, ${p.built.batches} batches, ${p.built.slots} slots`);
  }
}
await browser.close();
server.stop();
files.stop(true);

// The results: everything as JSON, and the table the notes quote.
const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
writeFileSync(join(out, `${stamp}.json`), JSON.stringify(rows, null, 1));
const f = (x, digits = 2) => (x === null || x === undefined ? '-' : x.toFixed(digits));
// A mode's runs as one row: the medians of what is timed, the rest as the first run has it.
const median = (list) => {
  const sorted = list.filter((x) => x !== null && x !== undefined).sort((a, b) => a - b);
  return sorted.length ? sorted[Math.floor((sorted.length - 1) / 2)] : null;
};
const table = [];
for (const r of rows) {
  if (table.some((t) => t.mode === r.mode && t.camera === r.camera)) continue;
  const same = rows.filter((x) => x.mode === r.mode && x.camera === r.camera);
  table.push({
    ...r,
    fps: median(same.map((x) => x.fps)),
    gpuMs: median(same.map((x) => x.gpuMs)),
    cpuMs: median(same.map((x) => x.cpuMs)),
    computeMs: median(same.map((x) => x.computeMs)),
    glue: median(same.map((x) => x.glue)),
    views: r.views.map((v, i) => ({ ...v, ms: median(same.map((x) => x.views[i].ms)) })),
  });
}
const lines = [
  `Mesh set \`${set.replace(ROOT, '')}\`, 1920×1080, client on the ${thread} thread, ${secs} s a mode${runs > 1 ? `, the median of ${runs} runs` : ''}${throughput ? ', no vsync' : ''}.`,
  '',
  '| mode | camera | batches | slots | draw commands: all views (main / sun still / a lamp / a mirror / thumbnail) | drawn with a count (main) | triangles M (main) | vertex runs M (main) | frames/s | GPU ms a frame | passes ms: compute / main / sun still / lamps / mirrors / thumbnail | CPU ms | glue calls | uploads | core MB (geometry + other) | equals the CPU cull |',
  '|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|',
];
for (const r of table) {
  const v = r.views;
  const c = r.checked?.views;
  const sum = (from, to) => v.slice(from, to).reduce((s, x) => s + (x.ms ?? 0), 0);
  lines.push(
    `| ${r.mode} | ${r.camera} | ${r.built.batches} | ${r.built.slots} | ${v.reduce((s, x) => s + x.draws, 0)} (${v[0].draws} / ${v[1].draws} / ${v[3].draws} / ${v[7].draws} / ${v[9].draws}) | ${c ? c[0].live : '-'} | ${c ? f(c[0].triangles / 1e6) : '-'} | ${c ? f(c[0].vertexRuns / 1e6) : '-'} | ${f(r.fps, 1)} | ${f(r.gpuMs)} | ${f(r.computeMs)} / ${f(v[0].ms)} / ${f(v[1].ms)} / ${f(sum(3, 7))} / ${f(sum(7, 9))} / ${f(v[9].ms)} | ${f(r.cpuMs)} | ${f(r.glue, 0)} | ${r.last.writes} | ${f(r.built.geometry / 1e6, 0)} + ${f(r.built.other / 1e6, 0)} | ${r.checked?.equal ? `yes (${r.checked.unsure} near an edge, ${r.checked.turned} turned)` : 'NO'} |`,
  );
}
writeFileSync(join(out, `${stamp}.md`), lines.join('\n') + '\n');
console.log(`\n${lines.join('\n')}\n\n${join(out, stamp)}.{json,md}`);
process.exit(failed ? 1 : 0);
