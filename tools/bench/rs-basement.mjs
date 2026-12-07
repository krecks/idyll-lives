#!/usr/bin/env bun
/**
 * The basement in view on the Rust client (FIX-P3-F): it opens the state the simulation's generated-house test writes
 * (`DUMP_STATES=1`: `debug-states/generated-basement.json`, a generated house with a basement, a resident at its door;
 * `/rs/?lot=1&state=generated-basement`). Paused, the camera put at one pose, then:
 *
 * 1. The ground storey over the basement: a picture (the stairs down open onto a shaft).
 * 2. PageDown: the basement in view (`storeyDrawn` -1 within a few frames, no lot built), a picture (the house
 *    above gone, the ground dug away, the pit's earth walls, the light underground).
 * 3. The things down there picked at their own places; the floor under the pointer the basement's.
 * 4. PageUp: the ground storey drawn again.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-basement.mjs [--port 5581] [--thread main] [--out <dir>] [--headed]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`) and `cargo assets`' output (web/.assets/out). Prints a line a check;
 * exits non-zero when one fails. The pictures (`rs/*.png`, 1600 × 900) go to `--out` (bench-results/rs-basement).
 */
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const thread = flag('thread', 'worker');
const out = flag('out', join(ROOT, 'bench-results/rs-basement'));
mkdirSync(join(out, 'rs'), { recursive: true });
const assets = join(ROOT, 'web/.assets/out');
const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
const files = Bun.serve({
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname);
    const file = Bun.file(join(assets, path));
    return !path.includes('..') && file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
  },
});
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5581')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const state = flag('state', 'generated-basement');
// `--bench village`: the bench's save in place of the state (a big world: the land's tiles dug, no basement walls).
const bench = flag('bench', null);
const query = new URLSearchParams({ lot: '1', ...(bench ? { bench } : { state }), opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 700)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const shot = async (name) => {
  await page.mouse.move(800, 120);
  await wait(1500);
  await page.screenshot({ path: join(out, `${name}.png`) });
  console.log(`     ${join(out, `${name}.png`)}`);
};
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });
const session = () => hook('__osw.session');
async function until(test, ms = 10_000, every = 50) {
  let v = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    v = await test().catch(() => null);
    if (v) return v;
    await wait(every);
  }
  return v;
}
/** The game up: its session shown. */
const gameUp = async (ms = 240_000) => {
  const up = () => page.evaluate(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true);
  if (!(await until(up, ms, 250))) throw new Error('the game did not come up');
};

/** The home's middle, the pose the camera is put at (the default orbit's angle, nearer). */
async function pose() {
  const home = await hook('__osw.home');
  const target = [home.x + home.w / 2, 0, home.z + home.d / 2];
  await hook('__camera', { alpha: -1.948, beta: 0.86, radius: Math.max(home.w, home.d) * 1.25, target });
  // (Any input keeps the camera the player's.)
  await page.keyboard.press('Shift');
  return home;
}

/** The game up on `url`, paused. */
async function client(name, url) {
  await page.goto(url);
  await gameUp();
  await wait(2500);
  // (Paused: the clock and the residents held while the pictures are taken.)
  await page.keyboard.press('Space');
  const home = await pose();
  // (A game may open upstairs: down to the ground first.)
  const storey = async () => (await session()).storey;
  let stepped = false;
  for (let i = 0; i < 4; i++) {
    const k = await storey();
    if (k === 0) break;
    await page.keyboard.press(k < 0 ? 'PageUp' : 'PageDown');
    stepped = true;
    await wait(600);
  }
  if (stepped) await pose();
  await shot(`${name}/ground`);
  const from = Date.now();
  await page.keyboard.press('PageDown');
  const down = await until(async () => {
    const s = await session();
    return s.storey === -1 && s.storeyDrawn === -1 ? s : null;
  }, 4000, 5);
  const ms = Date.now() - from;
  await pose();
  await shot(`${name}/basement`);
  return { home, down: !!down, ms };
}

await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}

const built = () => page.evaluate(() => JSON.parse(document.title).world?.built).catch(() => null);
const rs = await client('rs', `${server.url}/rs/?${query}`);
check(`PageDown: the basement drawn (${rs.ms} ms)`, rs.down && rs.ms < 500, await session().then((s) => [s.storey, s.storeyDrawn]));
const lots = await built();
// The things down there are picked at their own places, the floor under the pointer is the basement's.
const world = await hook('__world');
const rows = world.storeyDepth ?? world.depth;
const home = rs.home;
const basementRow = world.basement * rows;
const below = (z) => z >= basementRow && z < basementRow + rows;
const objects = await hook('__osw.objects');
const onLot = (o) => o.x >= home.x && o.x < home.x + home.w;
// (The ceiling's lights hang over a ray aimed at the floor: left out.)
const things = objects.filter((o) => below(o.z) && onLot(o) && !/ceiling/i.test(o.def));
const picks = [];
for (const o of things) {
  const at = await hook('__osw.project', o.x + 0.5, -2.8 + 0.3, o.z - basementRow + 0.5);
  if (!at || at.x < 0 || at.y < 0 || at.x > 1600 || at.y > 900) continue;
  picks.push({ id: o.id, def: o.def, hit: await hook('__osw.pick', at.x, at.y) });
}
const own = picks.filter((p) => p.hit.objectId === p.id);
const downstairs = new Set(objects.filter((o) => below(o.z)).map((o) => o.id));
// (A ray meets the thing aimed at unless another down there stands before it: the stairs, a wardrobe.)
// (The village's home has no basement: nothing down there to pick.)
if (!bench) check(
  `the things down there are picked, nothing upstairs (${own.length} of ${picks.length} at their own places)`,
  picks.length > 0 && own.length >= picks.length / 2 && picks.every((p) => p.hit.objectId == null || downstairs.has(p.hit.objectId)),
  picks.map((p) => [p.def, p.id, p.hit.objectId]),
);
if (!bench) check('the floor under the pointer is the basement\'s', picks.length > 0 && picks.every((p) => p.hit.ground && below(p.hit.ground[1])), picks.map((p) => p.hit.ground));
const from = Date.now();
await page.keyboard.press('PageUp');
const up = await until(async () => {
  const s = await session();
  return s.storey === 0 && s.storeyDrawn === 0 ? s : null;
}, 4000, 5);
check(`PageUp: the ground storey drawn again (${Date.now() - from} ms)`, !!up, await session().then((s) => [s.storey, s.storeyDrawn]));
check('no lot was built for the storeys', (await built()) === lots && lots !== null, [lots, await built()]);
await pose();
await shot('rs/ground-again');

const bad = logs.filter((l) => /WebGPU:|panicked|pageerror/.test(l));
check('no WebGPU message or panic in the console', bad.length === 0, bad.slice(0, 4));
console.log(failed ? `${failed} failed` : 'all passed');
await browser.close();
files.stop(true);
server.stop();
process.exit(failed ? 1 : 0);
