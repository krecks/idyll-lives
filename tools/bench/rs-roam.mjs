#!/usr/bin/env bun
/**
 * The Rust client's street streaming on the roam camera (RUST-PLAN.md R-17): `/rs/?bench=village&cam=roam` (the
 * village is a big world: its street streams round the camera; `?focus=any` also opens the lots it stops over), the
 * page's title sampled every 100 ms for `--secs` (default 40): the street's chunks, groups, far groups, swaps, uploads
 * (bytes of the last frame that uploaded, the most a frame took), the planning's longest chunk, the focus switches,
 * the frames drawn, and the ms each lot built took to take the street over (`[client] the street: … attached in`). A bench build (`cargo client-loader --bench`) and `cargo assets`' output served as `--opt`
 * (default http://localhost:5399/). `--throughput` (no vsync), `--cam` (default roam), `--extra <query>`, `--port`, `--url`, `--headed`.
 *
 *   PLAYWRIGHT=… bun tools/bench/rs-roam.mjs --secs 40 --extra focus=any
 */
import { devServer, launchArgs, playwright } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const secs = Number(flag('secs', '40'));
const extra = Object.fromEntries(new URLSearchParams(flag('extra', '')));
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5398')) });
const { chromium } = await playwright();
const browser = await chromium.launch({
  headless: !args.includes('--headed'),
  ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
  args: launchArgs({ throughput: args.includes('--throughput') }).filter((a) => a !== '--enable-unsafe-webgpu'),
});
const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
const errors = [];
const attached = [];
page.on('console', (m) => {
  if (/WebGPU:|panicked|error/i.test(m.text())) errors.push(m.text());
  const a = /attached in ([\d.]+) ms/.exec(m.text());
  if (a) attached.push(Number(a[1]));
});
page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
const query = new URLSearchParams({ bench: 'village', cam: flag('cam', 'roam'), hour: '13', quality: 'medium', opt: flag('opt', 'http://localhost:5399/'), ...extra });
await page.goto(`${server.url}/rs/?${query}`);
const title = () => page.evaluate(() => { try { return JSON.parse(document.title); } catch { return null; } });
await page.waitForFunction(() => { try { return JSON.parse(document.title).lot.frames > 0; } catch { return false; } }, null, { timeout: 180_000, polling: 100 });
const t0 = Date.now();
let last = '';
let first = null;
let t = null;
while (Date.now() - t0 < secs * 1000) {
  t = await title();
  first ??= t;
  const s = t?.street;
  const line = s && `chunks ${s.chunks}, groups ${s.groups}, far ${s.far}, swaps ${s.swaps}, planned ${s.planned} (longest ${s.planMs} ms), upload last ${(s.uploadLast / 1048576).toFixed(1)} MB, most ${(s.uploadMost / 1048576).toFixed(1)} MB, data ${s.dataMB.toFixed(0)} MB, the street's frame share at most ${s.frameMs.toFixed(1)} ms (${s.framesOver8} frames over 8 ms), side core generation ${s.side?.[0]}, ${((s.side?.[1]?.[0] ?? 0) / 1048576).toFixed(0)} MB geometry; at most ${s.uploadMs?.toFixed(1)} ms a group's upload, ${s.farMs?.toFixed(1)} the far LOD, ${s.shareMs?.toFixed(1)} the lot's share; the side core's uploads and a view's draws at most ${JSON.stringify(s.sideMs?.map((x) => +x.toFixed(1)))} ms; focus switches ${t.world.focusSwitches.length}`;
  if (line && line !== last) {
    console.log(`${((Date.now() - t0) / 1000).toFixed(1)} s: ${line}`);
    last = line;
  }
  await page.waitForTimeout(100);
}
console.log(`world: built ${t.world.built}, patched ${t.world.patched}, sims ${t.world.sims}, build ms ${JSON.stringify(t.world.buildMs)}`);
console.log(`frames ${first.lot.frames} → ${t.lot.frames} in ${secs} s; focus switches (ms drawn, ms whole): ${JSON.stringify(t.world.focusSwitches.map((f) => f.map(Math.round)))}`);
console.log(`street attached to each lot built in (ms): ${attached.join(', ')}`);
console.log(errors.length ? `errors: ${errors.slice(0, 5).join(' | ')}` : 'no WebGPU message, panic or page error');
await browser.close();
server.stop();
