#!/usr/bin/env bun
/**
 * The Rust client's world build pipeline (RUST-PLAN.md R-19) in Chromium's WebGPU: on `/rs/` with the village save,
 * a world the simulation sends for an opened door is patched into the lot on screen (no build), and the roaming
 * camera settling on another lot has that lot built in the first one's place (`?focus=any`: any lot opens). Reads
 * the lot's report in the title (bench build): `world.built`, `patched`, `patchedThings`, `focusSwitches`
 * ([ms until the lot was drawn, ms until its residents were in too]).
 *
 *   cargo assets && cargo client-loader --bench && bun tools/bench/rs-world.mjs
 *       [--switches 6] [--wait 60] [--thread main|worker] [--out <dir>] [--port 5398] [--headed] [--size 1600x900]
 *
 * `--wait`: seconds to wait for a thing to open (the residents open doors when they feel like it). The focus
 * switches go to the first neighbour found and back home, `--switches` times. Exits non-zero when a check fails.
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
const shots = flag('out', join(ROOT, 'bench-results/rs-world'));
mkdirSync(shots, { recursive: true });
const [width, height] = flag('size', '1600x900').split('x').map(Number);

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
const page = await browser.newPage({ viewport: { width, height } });
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const query = new URLSearchParams({
  opt: `http://localhost:${files.port}/`,
  bench: 'village',
  hour: '13',
  beta: '0.86',
  focus: 'any',
  ...(flag('thread', 'worker') === 'main' ? { thread: 'main' } : {}),
});
await page.goto(`${server.url}/rs/?${query}`);
const title = () => page.evaluate(() => { try { return JSON.parse(document.title); } catch { return null; } });
const until = async (test, ms) => {
  const end = Date.now() + ms;
  for (;;) {
    const t = await title();
    if (t && test(t)) return t;
    if (Date.now() > end) return null;
    await page.waitForTimeout(50);
  }
};
let t = await until((t) => t.lot?.frames > 0 && t.world?.built === 1 && !t.world.busy, 180_000);
check('the home lot is built once', !!t, [await title(), logs.slice(-10)]);
const home = t?.world.view;
console.log(`     home ${JSON.stringify(home)}; build ${t?.world.buildMs.map((m) => m.toFixed(1)).join(' / ')} ms (thread / longest stretch / GPU), ${t?.world.turns} turns`);
await page.waitForTimeout(600);
await page.screenshot({ path: join(shots, 'home.png') });

// A door opens: patched, not built.
const waited = Date.now();
t = await until((t) => t.world.patchedThings > 0, Number(flag('wait', '60')) * 1000);
const now = t ?? (await title());
check(`a thing opened or closed and was patched in place (after ${((Date.now() - waited) / 1000).toFixed(1)} s)`, !!t, now?.world);
check('no build for it', now?.world.built === 1 && now?.world.sims === 0, now?.world);
console.log(`     worlds patched ${now?.world.patched} (things ${now?.world.patchedThings}), built ${now?.world.built}, residents built again ${now?.world.sims}; light worked out ${now?.world.lights} times in ${now?.lot.frames} frames; watch ${JSON.stringify(now?.world.watch)} (${now?.world.chunks} chunks)`);

// The roaming camera settles on a neighbour's lot, and back: each a focus switch.
const [, , w, d] = home ?? [0, 0, 16, 16];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
let there = null;
for (const [tx, tz] of [[w / 2 + 8, 0], [-(w / 2 + 8), 0], [0, d / 2 + 8], [0, -(d / 2 + 8)], [w / 2 + 20, 0], [-(w / 2 + 20), 0], [0, d / 2 + 24], [0, -(d / 2 + 24)]]) {
  await page.evaluate(([tx, tz]) => window.__bench.pose({ tx, tz, beta: 0.86 }), [tx, tz]);
  const moved = await until((t) => !same(t.world.view, home), 1500);
  if (moved) {
    there = [tx, tz];
    break;
  }
}
check('a neighbour lot was found for the camera to settle on', !!there, await title());
const switches = Number(flag('switches', '6'));
if (there) {
  for (let k = 0; k < switches; k++) {
    const want = k + 1;
    if (k > 0) await page.evaluate(([tx, tz]) => window.__bench.pose({ tx, tz, beta: 0.86 }), k % 2 ? [0, 0] : there);
    t = await until((t) => t.world.focusSwitches.length >= want && !t.world.busy, 30_000);
    check(`focus switch ${want} (${k % 2 ? 'home' : 'the neighbour'}) is built`, !!t, (await title())?.world);
    if (!t) break;
    const [lot, whole] = t.world.focusSwitches[want - 1];
    console.log(`     ${lot.toFixed(0)} ms until the lot was drawn, ${whole.toFixed(0)} ms with its residents; build ${t.world.buildMs.map((m) => m.toFixed(1)).join(' / ')} ms (thread / longest stretch / GPU), ${t.world.turns} turns; view ${JSON.stringify(t.world.view)}; draws ${t.lot.draws}; GPU MB ${t.lot.bytes.map((b) => (b / 1048576).toFixed(1))}`);
    await page.waitForTimeout(600);
    await page.screenshot({ path: join(shots, `switch-${want}.png`) });
  }
  t = await title();
  const all = t.world.focusSwitches.map(([, whole]) => whole);
  console.log(`     focus switches (ms, residents in): ${all.map((m) => m.toFixed(0)).join(', ')}; superseded ${t.world.superseded}; built ${t.world.built}`);
  // (Measured 2026-12-07 on the M3 Pro, a `cargo client-loader --bench` release build, 3 runs of 6: 2513 to 2905 ms
  // before the land was kept across lots; after, 370 to 411 ms, and 538 to 552 ms for the first switch to the
  // neighbour, its model files read in the job workers: that lot's new templates, its street's chunks planned and its
  // new maps still take about 160 ms of this thread the first time. The TS client's was 468 ms.)
  check('every focus switch is under 600 ms', all.length === switches && all.every((m) => m <= 600), all);
}
await page.close();

// A view nobody touches, at the game's own clock: the light is worked out in steps of the clock (half a game minute),
// and frames are drawn for them and for what moves, not for every tick of the clock.
const idle = await browser.newPage({ viewport: { width, height } });
idle.on('console', (m) => logs.push(m.text()));
idle.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
await idle.goto(`${server.url}/rs/?${new URLSearchParams({ opt: `http://localhost:${files.port}/`, lot: '1', diag: 'nosims' })}`);
const read = () => idle.evaluate(() => { try { return JSON.parse(document.title); } catch { return null; } });
await idle.waitForFunction(() => { try { return JSON.parse(document.title).lot.frames > 0; } catch { return false; } }, null, { timeout: 180_000, polling: 100 });
await idle.waitForTimeout(3000);
const a = await read();
await idle.waitForTimeout(10_000);
const b = await read();
const [frames, lights] = [b.lot.frames - a.lot.frames, b.world.lights - a.world.lights];
console.log(`     idle for 10 s without residents: ${frames} frames drawn, the light worked out ${lights} times (minute ${a.lot.minute.toFixed(1)} to ${b.lot.minute.toFixed(1)}), worlds patched ${b.world.patched - a.world.patched}`);
check('the light is worked out in steps, not every frame', lights >= 1 && lights <= 25, [a.world, b.world]);
await idle.close();

const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|error|the lot:.*(lacks|no )/i.test(l) && !/\[client\] the lot: \d/.test(l));
check('no WebGPU message, panic or page error', errors.length === 0, errors.slice(0, 6));
await browser.close();
server.stop();
files.stop(true);
process.exit(failed ? 1 : 0);
