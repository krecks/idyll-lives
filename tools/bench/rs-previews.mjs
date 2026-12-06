#!/usr/bin/env bun
/**
 * The Rust client's previews (RUST-PLAN.md R-20) in Chromium's WebGPU: the village's lot drawn as the game draws it,
 * and meanwhile, on the same device in the same frames, `--portraits` portraits of varied looks (default 118), the
 * catalog pictures of `--items` and a save picture (`--thumb 320x180`, JPEG at 0.8). Waits for the title's
 * `previews` (a bench build: `crates/client/app/src/main_loop/lot_view/previews.rs`), prints the time until the
 * last portrait was in, the job's most thread time in a frame, the longest step between two frames meanwhile
 * (`longestStep`: a game frame held by a picture shows here), and screenshots the atlases over a square page into
 * `--out` (default `bench-results/rs-previews`). `--base` runs the same page without previews (the longest step
 * without them). Fails on a WebGPU message, a panic or a page error.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-previews.mjs [--port 5398] [--thread main] [--headed]
 *
 * Needs `cargo assets`' output (web/.assets/out), served on another origin as `?opt=`, as rs-lot.mjs.
 */

import { existsSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launchArgs, playwright, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = join(ROOT, 'web/.assets/out');
if (!existsSync(join(out, 'optimized.json'))) throw new Error(`${out}: no optimized.json (cargo assets makes it)`);
const shots = flag('out', join(ROOT, 'bench-results/rs-previews'));
mkdirSync(shots, { recursive: true });
const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
const files = Bun.serve({
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname);
    if (path.includes('..')) return new Response('no', { status: 403 });
    const file = Bun.file(join(out, path));
    return file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
  },
});
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5398')) });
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
const items = flag('items', 'sofa,fridge,armchair,bed,floorLampSimple,hangingPlant,bookshelf,dresser');
const portraits = flag('portraits', '118');
// (The asks wait this long after the first frame: the steps between frames are those of a settled scene.)
const delay = flag('delay', '8000');
const runs = [
  ...(args.includes('--base') ? [['base', { previews: '0', delay }]] : []),
  ['portraits', { previews: portraits, items, thumb: flag('thumb', '320x180'), show: 'portraits', delay }],
  ['items', { previews: '0', items, show: 'items', delay }],
];
const only = flag('only', null)?.split(',');
for (const [name, ask] of runs.filter(([n]) => !only || only.includes(n))) {
  const page = await browser.newPage({ viewport: { width: 960, height: 960 } });
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, bench: 'village', ...ask, ...(flag('thread', null) ? { thread: flag('thread') } : {}) });
  await page.goto(`${server.url}/rs/?${query}`);
  const title = () => page.evaluate(() => { try { return JSON.parse(document.title); } catch { return null; } });
  const want = Number(ask.previews);
  const nItems = name === 'base' ? 0 : items.split(',').length;
  await page
    .waitForFunction(
      ([want, nItems]) => {
        try {
          const p = JSON.parse(document.title).previews;
          return p && p.asked === want && p.ms !== null && p.items[1] >= nItems && (p.jpeg || !want) && p.studio;
        } catch {
          return false;
        }
      },
      [want, nItems],
      { timeout: 240_000, polling: 100 },
    )
    .catch(() => {});
  // (The steps between frames are measured over the 4 s from the first ask.)
  await page.waitForTimeout(4500);
  const t = await title();
  const p = t?.previews;
  const file = join(shots, `${name}.png`);
  await page.screenshot({ path: file });
  const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|error/i.test(l));
  check(`${name}: answered (${JSON.stringify(p)})`, !!p && p.answered >= want && p.items[1] >= nItems, logs.slice(-10));
  check(`${name}: no WebGPU message, panic or page error`, errors.length === 0, errors.slice(0, 6));
  console.log(`     ${file}`);
  await page.close();
}
await browser.close();
server.stop();
files.stop(true);
process.exit(failed ? 1 : 0);
