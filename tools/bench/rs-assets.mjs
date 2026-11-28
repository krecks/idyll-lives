#!/usr/bin/env bun
/**
 * The Rust client's loaders (RUST-PLAN.md R-04) on the real files in Chromium's WebGPU: the client's probe
 * (`?probe=assets`, a bench build: `crates/client/app/src/main_loop/assets_probe.rs`) fetches `cargo assets`' output,
 * reads the listed model files (meshopt decoded in Rust) into the mesh buffers and every texture's GPU-ready copy
 * (BC7, zstd) into its array, and says what loaded, how long each part took and what the GPU reported.
 *
 *   cargo assets && cargo client-loader --bench && bun tools/bench/rs-assets.mjs
 *       [--list crates/client/render/tests/m0-lot.json | all] [--thread main|worker] [--runs 3] [--port 5395] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one; serves web/.assets/out itself (another origin). Needs
 * Playwright like render.mjs (`PLAYWRIGHT`). Exits non-zero when a check fails.
 */

import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launchArgs, playwright, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = join(ROOT, 'web/.assets/out');
const list = flag('list', join(ROOT, 'crates/client/render/tests/m0-lot.json'));
const thread = flag('thread', 'worker');
const runs = Number(flag('runs', '1'));
if (!existsSync(join(out, 'optimized.json'))) throw new Error(`${out}: no optimized.json (cargo assets makes it)`);

// The copies and the list, served to the page (another origin: the dev server serves only the site).
const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
const files = Bun.serve({
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname);
    if (path === '/list.json') return new Response(Bun.file(list), { headers });
    if (path.includes('..')) return new Response('no', { status: 403 });
    const file = Bun.file(join(out, path));
    return file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
  },
});
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5395')) });
const { chromium } = await playwright();
const browser = await chromium.launch({
  headless: !args.includes('--headed'),
  ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
  args: launchArgs().filter((a) => a !== '--enable-unsafe-webgpu'),
});

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 800)}`}`);
};
const rows = [];
for (let run = 0; run < runs; run++) {
  const page = await browser.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const base = `http://localhost:${files.port}/`;
  const query = new URLSearchParams({ probe: 'assets', base, list: list === 'all' ? 'all' : `${base}list.json`, ...(thread === 'main' ? { thread: 'main' } : {}) });
  await page.goto(`${server.url}/rs/?${query}`);
  await page.waitForFunction(() => { try { return JSON.parse(document.title).ready; } catch { return false; } }, null, { timeout: 180_000, polling: 100 }).catch(() => {});
  const p = await page.evaluate(() => JSON.parse(document.title)).catch(() => null);
  await page.close();
  if (!p?.models) {
    check('the probe reports', false, [p, logs.slice(-8)]);
    continue;
  }
  rows.push(p);
  const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|error/i.test(l));
  check(`run ${run + 1}: every model file read (${p.models.read}/${p.models.files})`, p.models.read === p.models.files && p.failed.length === 0, p.failed);
  check(`run ${run + 1}: every texture uploaded (${p.textures.uploaded}/${p.textures.files})`, p.textures.uploaded === p.textures.files, p.textures);
  check(`run ${run + 1}: no GPU validation error, no WebGPU message or panic`, !p.gpuError && errors.length === 0, [p.gpuError, errors.slice(0, 4)]);
  check(`run ${run + 1}: texture-compression-bc granted`, /TEXTURE_COMPRESSION_BC/.test(p.features), p.features);
  const mb = (n) => (n / 1048576).toFixed(1);
  console.log(
    `     models: ${p.models.files} files (${mb(p.models.bytes)} MB), ${p.models.pieces} pieces, ${p.models.triangles} triangles; read ${p.models.readMs.toFixed(1)} ms, into the buffers ${p.models.uploadMs.toFixed(1)} ms; decoded ${mb(p.models.cpuBytes)} MB kept, ${mb(p.models.gpuBytes)} MB of buffers`,
  );
  console.log(
    `     textures: ${p.textures.files} files (${mb(p.textures.bytes)} MB), read ${p.textures.readMs.toFixed(1)} ms of ${p.textures.ms.toFixed(1)} ms with the uploads; arrays ${p.textures.arrays.join(', ')}, ${mb(p.textures.gpuBytes)} MB on the GPU; fetches ${p.fetchMs.toFixed(0)} ms`,
  );
}
await browser.close();
server.stop();
files.stop(true);
process.exit(failed ? 1 : 0);
