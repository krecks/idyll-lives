#!/usr/bin/env bun
/**
 * The Rust client's M0 scene (RUST-PLAN.md R-05) in Chromium's WebGPU: `/rs/` starts the village save in the sim
 * worker, builds its home lot (the sim's floors and walls, the things from their model files, one sun map) and
 * draws it lit by the game's clock in the Soft look. Waits for the lot's report in the title (bench build), takes
 * a screenshot of each pose and checks there was no WebGPU message, panic or page error.
 *
 *   cargo assets && cargo client-loader [--dev] --bench && bun tools/bench/rs-lot.mjs
 *       [--poses orbit,wide,day,diag] [--thread main|worker] [--out <dir>] [--port 5398] [--headed]
 *       [--extra 'quality=low&diag=noao'] [--size 1920x1080]
 *
 * `--scene <name>`: the bench save the posed views open (default `village`; `village-night`: `scene.mjs --name
 * village-night --hour 21 --seed 7`, its lamps on). `--client ts` (`--down 1`: a storey down first): the same poses on
 * the TypeScript client (`/?bench=village&…&hud=0`, settled by `__bench.settle`), for a picture to put beside the Rust
 * client's (the night poses are render.mjs' `play-night`, `close-night` and `garden-night`).
 *
 * The dev server serves sources only: `cargo assets`' output (web/.assets/out) is served here on another origin and
 * named by `?opt=`. Needs Playwright like render.mjs (`PLAYWRIGHT`). Exits non-zero when a check fails.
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
const shots = flag('out', join(ROOT, 'bench-results/rs-lot'));
mkdirSync(shots, { recursive: true });
const thread = flag('thread', 'worker');
// A pose: the page's query past `opt` (the bench's held camera and hour, or the player's own orbit).
const POSES = {
  // The game's own camera at the save's clock (about 9:55).
  play: {},
  // The bench's orbit path at its start, held at 10 hours, and from the other side.
  orbit: { bench: 'village', hold: '1', freeze: '1', hour: '10', secs: '600', warmup: '0' },
  far: { bench: 'village', hold: '1', freeze: '1', hour: '10', at: '20', secs: '600', warmup: '0' },
  // render.mjs's `orbit-day-0` (13 hours): the TS client's picture at the same pose.
  day: { bench: 'village', hold: '1', freeze: '1', hour: '13', secs: '600', warmup: '0' },
  // The wide pose at 15 hours.
  wide: { bench: 'village', cam: 'wide', hold: '1', hour: '15', secs: '600', warmup: '0' },
  // The wall modes (H-03) at render.mjs's `play-day`, `play-day-b`, `up-day` and `down-day`: cut away from both
  // sides, up, down.
  cutaway: { bench: 'village', hold: '1', freeze: '1', hour: '13', at: '0', beta: '0.86', secs: '600', warmup: '0' },
  'cutaway-b': { bench: 'village', hold: '1', freeze: '1', hour: '13', at: '20', beta: '0.86', secs: '600', warmup: '0' },
  up: { bench: 'village', hold: '1', freeze: '1', hour: '13', at: '0', beta: '0.86', walls: 'up', secs: '600', warmup: '0' },
  down: { bench: 'village', hold: '1', freeze: '1', hour: '13', at: '0', beta: '0.86', walls: 'down', secs: '600', warmup: '0' },
  // render.mjs's mirror poses (R-12) in `mirror-scene.mjs`'s scene: the home lot's mirror from 4.4 m, the walls up,
  // held in the swing's middle by day and by night, and swung to one side (render.mjs's `mirror-day-0`, `mirror-night-0`,
  // `mirror-day-15`; with `--extra diag=freeze` the pose holds still).
  ...Object.fromEntries(
    [['mirror-day-0', '13', '0'], ['mirror-night-0', '21', '0'], ['mirror-day-15', '13', '15']].map(([n, hour, at]) => [
      n,
      { bench: 'mirror', cam: 'mirror', hold: '1', freeze: '1', hour, at, secs: '600', warmup: '0' },
    ]),
  ),
  // What the surfaces give: the base colour and the normals.
  albedo: { diag: 'albedo' },
  normals: { diag: 'normals' },
  // render.mjs's play set by day, at dusk and by night (the same `cam=orbit&hour=…&at=0&beta=0.86`), held still.
  ...Object.fromEntries(
    [['play-day', '13'], ['play-dusk', '19'], ['play-night', '21']].map(([n, hour]) => [
      n,
      { bench: 'village', hold: '1', freeze: '1', hour, at: '0', beta: '0.86', secs: '600', warmup: '0' },
    ]),
  ),
  // By night (R-07): render.mjs' `close-night`, `garden-night`, and the play pose without the lamps.
  night: { bench: 'village', hold: '1', freeze: '1', hour: '21', at: '0', beta: '0.86', secs: '600', warmup: '0' },
  'close-night': { bench: 'village', hold: '1', freeze: '1', hour: '21', at: '0', beta: '0.86', radius: '6', tx: '4', tz: '2', secs: '600', warmup: '0' },
  'garden-night': { bench: 'village', hold: '1', freeze: '1', hour: '21', at: '0', beta: '0.86', radius: '14', tz: '5', secs: '600', warmup: '0' },
  'night-nolamps': { bench: 'village', hold: '1', freeze: '1', hour: '21', at: '0', beta: '0.86', secs: '600', warmup: '0', diag: 'nolamps' },
};
// More of the query on every pose (`quality=low`, `diag=noao`), and the page's size.
const extra = Object.fromEntries(new URLSearchParams(flag('extra', '')));
const [width, height] = flag('size', '1600x900').split('x').map(Number);
const client = flag('client', 'rs');
const poses = flag('poses', 'play,orbit,far,wide,albedo').split(',');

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
for (const name of poses) {
  if (!POSES[name]) throw new Error(`no pose ${name}: ${Object.keys(POSES).join(', ')}`);
  // (`--scene <name>`: another bench save for the poses that take one.)
  const pose = { ...POSES[name], ...(flag('scene', null) && POSES[name].bench ? { bench: flag('scene', null) } : {}) };
  const page = await browser.newPage({ viewport: { width, height } });
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...pose, ...extra, ...(thread === 'main' ? { thread: 'main' } : {}) });
  const started = Date.now();
  if (client === 'ts') {
    // The TypeScript client at the same pose: its bench page settled, the interface hidden.
    const ts = new URLSearchParams({ ...pose, ...extra, hud: '0' });
    await page.goto(`${server.url}/?${ts}`);
    await page.waitForFunction(() => window.__benchReady === true, null, { timeout: 180_000, polling: 200 });
    await page.evaluate(() => window.__bench.settle({ limitMs: 20_000 }));
    // (The ground storey in view, as the Rust client draws it: the game opens on the storey its people are on, a
    // storey up in `village-night`: `--down <storeys>`.)
    for (let k = 0; k < Number(flag('down', '0')); k++) await page.keyboard.press('PageDown');
    await page.evaluate(() => window.__bench.settle({ limitMs: 20_000 }));
    await page.waitForTimeout(1000);
    const file = join(shots, `ts-${name}.png`);
    await page.screenshot({ path: file });
    console.log(`     ${file}`);
    await page.close();
    continue;
  }
  await page.goto(`${server.url}/rs/?${query}`);
  const lot = () => page.evaluate(() => { try { return JSON.parse(document.title).lot ?? null; } catch { return null; } });
  await page.waitForFunction(() => { try { return JSON.parse(document.title).lot.frames > 0; } catch { return false; } }, null, { timeout: 180_000, polling: 100 }).catch(() => {});
  const shownMs = Date.now() - started;
  // (A few frames more: the first one may be the lot's first.)
  await page.waitForTimeout(1500);
  const p = await lot();
  const file = join(shots, `${name}.png`);
  await page.screenshot({ path: file });
  const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|error|the lot:.*(lacks|no )/i.test(l) && !/\[client\] the lot: \d/.test(l));
  check(`${name}: the lot is drawn (${shownMs} ms to its first picture)`, !!p && p.draws[0] > 0 && p.draws[1] > 0, [p, logs.slice(-10)]);
  check(`${name}: no WebGPU message, panic or page error`, errors.length === 0, errors.slice(0, 6));
  if (p?.mirrors) console.log(`     mirrors: ${JSON.stringify(p.mirrors)}; eye ${JSON.stringify(p.eye)}; frames ${p.frames}`);
  if (p) console.log(`     ${file}: lamps lit ${p.lamps?.[0]}, crossing rooms ${p.lamps?.[1]}, casting shadows ${p.lampShadows?.[0] ?? '-'} (layers drawn ${p.lampShadows?.[1] ?? '-'}, ${p.lampShadows?.[2] ?? '-'} draws the last time); draws main ${p.draws[0]}, sun ${p.draws[1]} (redrawn ${p.sun?.[0]} times with the still casters, ${p.sun?.[1]} without); GPU MB geometry ${(p.bytes[0] / 1048576).toFixed(1)}, maps ${(p.bytes[1] / 1048576).toFixed(1)}, rest ${(p.bytes[2] / 1048576).toFixed(1)}; minute ${p.minute.toFixed(0)}; maps missing ${p.missing.length}`);
  for (const l of logs.filter((l) => /\[client\] the (lot|street)|maps drawn white/.test(l))) console.log(`     ${l.slice(0, 300)}`);
  await page.close();
}
await browser.close();
server.stop();
files.stop(true);
process.exit(failed ? 1 : 0);
