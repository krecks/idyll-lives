#!/usr/bin/env bun
/**
 * A room without windows lit alike on both clients (U-07N; `PlayCanvasRenderer.findDarkRooms`, `lamps.ts` `setDimmed`):
 * by day its fill is on while someone awake is in it and out when no one is (everyone asleep, or no one there); by
 * night it goes out as everyone in it falls asleep.
 *
 * The bench village's home (8 Poplar Avenue) has no windowless room upstairs, so the TS client makes one before it
 * saves: Clara's bedroom's windows walled up and its ceiling light sold (a room lit by its fill alone), autonomy off.
 * `awake`: Clara's sleep cancelled, standing awake beside her bed; `asleep`: Clara asleep there (as saved). Each
 * client continues that save (as `rs-light.mjs`: a new player's settings, `hud=0`, the game frozen at once, the eye's
 * clocks from 0) and the bedroom is pictured from above, storey 1 in view, at each hour.
 *
 *   bun tools/bench/rs-dark-room.mjs [--hours 12,22] [--states awake,asleep] [--out <dir>] [--only ts|rs] [--thread main]
 *     [--headed]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). The Rust client as `cargo client-loader [--dev] --bench` left it in
 * web/.rs, behind this tool's own dev server, reading `cargo assets`' output (web/.assets/out). Pictures
 * (`<client>/<state>-<hour>.png`, 1600 × 900) to `--out` (bench-results/rs-dark-room): `cargo shots compare <out>/ts
 * <out>/rs`. Exits non-zero when the room is not windowless on the TS, a resident is not where the state wants them,
 * or a client's console has a WebGPU message or a panic. (Finn, told to walk in beside her asleep, stops at its door.)
 */
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { launch, ROOT, serve, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = flag('out', join(ROOT, 'bench-results/rs-dark-room'));
const hours = flag('hours', '12,22').split(',').map(Number);
const states = flag('states', 'awake,asleep').split(',');
const only = flag('only', null);
/** The bedroom (a tile of it, lot rows: storey 1), its middle on the ground's rows, and the home's household. */
const BED_TILE = [609, 1507];
const ROOM_MIDDLE = [609.5, 547.5];
const HOUSEHOLD = 0;
const CLARA = 2;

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
const dev = await serve({});
const { browser } = await launch({ headless: !args.includes('--headed') });
const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });
let failed = 0;
const fail = (why) => {
  failed++;
  console.log(`FAIL ${why}`);
};

/** The TS client's save of `state`: the bedroom made windowless, and who is in it. */
async function prepare(state) {
  await page.goto(`${dev.url}/menu/still.jpg`);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(dev.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
  await page.goto(`${dev.url}/?bench=village&secs=0&warmup=0&debug`);
  await page.waitForFunction(() => !!window.__benchReady && !!window.__osw && !!window.__renderer?.lastWorld && !!window.__sims, null, { timeout: 240_000, polling: 50 });
  const before = await page.evaluate(
    ({ tile, household }) => {
      const w = window.__renderer.lastWorld;
      const at = (x, z) => w.rooms[z * w.width + x];
      const room = at(...tile);
      const sides = (o) => (o.axis === 'h' ? [at(o.x, o.z - 1), at(o.x, o.z)] : [at(o.x - 1, o.z), at(o.x, o.z)]);
      const edits = window.__osw
        .openings()
        .filter((o) => o.kind === 'window' && sides(o).includes(room))
        .map((o) => ({ axis: o.axis, x: o.x, z: o.z, kind: 'wall' }));
      const lights = w.objects.filter((o) => at(Math.floor(o.x), Math.floor(o.z)) === room && /ceilingLight|lamp/i.test(o.def));
      window.__osw.send({ type: 'setAutonomy', enabled: false, household });
      window.__osw.send({ type: 'build', household, edits });
      for (const o of lights) window.__osw.send({ type: 'sell', household, object: o.id });
      return { room, windows: edits.length, lights: lights.map((o) => o.def) };
    },
    { tile: BED_TILE, household: HOUSEHOLD },
  );
  const windowless = await page
    .waitForFunction((tile) => {
      const r = window.__renderer;
      const w = r.lastWorld;
      const room = w.rooms[tile[1] * w.width + tile[0]];
      return r.windowless?.rooms?.has(room) ? room : false;
    }, BED_TILE, { timeout: 30_000, polling: 100 })
    .then((h) => h.jsonValue())
    .catch(() => null);
  if (!windowless) fail(`${state}: the bedroom (room ${before.room}, ${before.windows} windows walled up) is not windowless on the TS`);
  if (state === 'awake') {
    // (Her sleep cancelled: she stands up beside her bed, and with autonomy off stays there awake.)
    await hook('__osw.send', { type: 'cancel', sim: CLARA, index: 0 });
    await hook('__osw.send', { type: 'setSpeed', speed: 1 });
    await page
      .waitForFunction((id) => window.__sims().find((x) => x.id === id)?.pose === 'stand', CLARA, { timeout: 30_000, polling: 100 })
      .catch(() => fail('awake: Clara did not get up'));
    await hook('__osw.send', { type: 'setSpeed', speed: 0 });
    await wait(500);
  }
  const who = await page.evaluate(
    ({ tile, ids }) => {
      const w = window.__renderer.lastWorld;
      const at = (x, z) => w.rooms[Math.floor(z) * w.width + Math.floor(x)];
      return window
        .__sims()
        .filter((s) => ids.includes(s.id))
        .map((s) => ({ id: s.id, name: s.name, inRoom: at(s.x, s.z) === at(...tile), pose: s.pose, def: s.def, interaction: s.interaction }));
    },
    { tile: BED_TILE, ids: [CLARA] },
  );
  const clara = who[0];
  const pose = state === 'awake' ? 'stand' : 'lie';
  if (!clara?.inRoom || clara.pose !== pose) fail(`${state}: Clara is not ${state} in the bedroom (${JSON.stringify(clara)})`);
  console.log(`${state}: room ${windowless} (${before.windows} windows walled up, ${before.lights.join(', ') || 'no lights'} sold); ${who.map((s) => `${s.name} ${s.inRoom ? 'in it' : 'out'} ${s.pose}${s.interaction ? ` (${s.interaction})` : ''}`).join(', ')}`);
  if ((await page.evaluate(() => window.__osw.save('ts-slot'))) !== 'ts-slot') throw new Error('the TS client did not save');
}

const pages = {
  ts: `${dev.url}/?${new URLSearchParams({ debug: '', hud: '0' })}`,
  rs: `${dev.url}/rs/?${new URLSearchParams({ opt: `http://localhost:${files.port}/`, hud: '0', ...(flag('thread', 'worker') === 'main' ? { thread: 'main' } : {}) })}`,
};
/** The storey in view: the TS's top bar names it (hidden, still in the page), the Rust client's session says it. */
const storeys = {
  ts: async () => {
    const name = (await page.locator('.hud-root').evaluate((e) => e.textContent)).match(/Floor (\d)|Ground|Basement/);
    return !name ? null : name[1] ? Number(name[1]) : name[0] === 'Ground' ? 0 : -1;
  },
  rs: async () => {
    const s = await hook('__osw.session');
    return s.storeyDrawn === s.storey ? s.storey : null;
  },
};

for (const state of states) {
  await prepare(state);
  let opened = null;
  for (const client of ['ts', 'rs'].filter((c) => !only || c === only)) {
    mkdirSync(join(out, client), { recursive: true });
    await page.goto(pages[client]);
    await page.locator('button.continue').waitFor({ timeout: 120_000 });
    await wait(800);
    await page.locator('button.continue').click();
    if (client === 'ts') await page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading') && !!window.__bench, null, { timeout: 240_000, polling: 50 });
    else await page.waitForFunction(() => !document.querySelector('.loading') && document.title.startsWith('{') && JSON.parse(document.title).world?.built >= 1, null, { timeout: 240_000, polling: 50 });
    const at = await hook('__camera', {});
    await hook('__bench.freeze', true);
    await hook('__bench.step', 1);
    await wait(150);
    await hook('__bench.step', null);
    await wait(50);
    await hook('__bench.freeze', true);
    opened ??= at;
    for (const hour of hours) {
      await hook('__bench.hour', hour);
      for (let i = 0, k = null, back = false; k !== 1 || !back; i++) {
        if (i === 40) throw new Error(`${client}: storey 1 did not come into view`);
        k = await storeys[client]().catch(() => null);
        if (k === null) await wait(250);
        else if (k !== 1 || !back) {
          await page.keyboard.press(k < 1 ? 'PageUp' : 'PageDown');
          back ||= k === 1;
          k = null;
          await wait(250);
        }
      }
      // (From above the bedroom: the cutaway shows it from there; the storey's height is the view's own.)
      await hook('__camera', { alpha: opened.alpha, beta: 0.45, radius: 12, target: [ROOM_MIDDLE[0], opened.target[1], ROOM_MIDDLE[1]] });
      // (The fades run on the TS's frame clock, which the freeze holds: let go long enough for a fill to fade in or
      // out, `LIGHTS_OUT_FADE` 1.2 s, then held again.)
      await hook('__bench.freeze', false);
      await wait(2500);
      await hook('__bench.freeze', true);
      const settled = await hook('__bench.settle', { limitMs: 30_000 }).catch((e) => String(e));
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      const file = join(out, client, `${state}-${String(hour).padStart(2, '0')}.png`);
      await page.screenshot({ path: file });
      console.log(`${file}${typeof settled === 'string' ? ` (settle: ${settled})` : ''}`);
    }
    const bad = logs.filter((l) => /WebGPU:|panicked|mirror:|pageerror/.test(l));
    if (bad.length) fail(`${client}: ${bad.slice(0, 5).join(' | ')}`);
    logs.length = 0;
  }
}
await browser.close();
files.stop(true);
dev.stop();
process.exit(failed ? 1 : 0);
