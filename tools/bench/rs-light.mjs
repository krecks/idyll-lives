#!/usr/bin/env bun
/**
 * The game's page lit the same on both clients (FIX-P3-E): the TS client writes a save, each client continues it
 * from its menu with a new player's settings (Shading Classic, Graphics Medium), and the same camera is pictured at
 * each hour, over the lot and close in on its rooms, without the interface (`hud=0`) and with time held.
 *
 *   bun tools/bench/rs-light.mjs --prod [--hours 8,12,18,22] [--poses outside,inside,basement,street] [--out <dir>] [--only ts|rs] [--thread main]
 *     [--ts 'k=v&k=v'] [--rs 'k=v&k=v'] [--headed]
 *
 * `--prod`: the TS client from the production bench build (`lib/build.mjs`, `--assets prod`: what players get, the
 * build `render-plan/reference.md` judges pictures against; made on a miss); without it from this tree's dev server
 * (its textures are the sources: its pictures are 1 to 2 of 255 off the build's). The Rust client either way as
 * `cargo client-loader [--dev] --bench` left it in web/.rs, behind the dev server, reading `cargo assets`' output
 * (web/.assets/out) from a server of this tool's (in the Vite build it finds no compiled assets: FIX-P3-E's notes).
 * Each origin's save is written by the TS client there, from the same bench save at its first moment.
 * `--ts`, `--rs`: more URL flags for one client (`look=soft`, `diag=nosims`).
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). The server is always this run's own, on a free port. The pictures
 * (`<client>/<pose>-<hour>.png`, 1600 × 900) go to `--out` (bench-results/rs-light); `cargo shots compare <out>/ts
 * <out>/rs` gives the differences and `cargo shots sheet` the pairs side by side. Exits non-zero when a client's
 * console has a WebGPU message or a panic.
 */
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { launch, ROOT, serve, SITE_STORAGE } from './lib/browser.mjs';
import { benchBuild } from './lib/build.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = flag('out', join(ROOT, 'bench-results/rs-light'));
const hours = flag('hours', '8,12,18,22').split(',').map(Number);
const only = flag('only', null);
const prod = args.includes('--prod');
const more = (name) => Object.fromEntries(new URLSearchParams(flag(name, '')));
/** The pictures: the storey in view (the village home: 1 upstairs, 0 the ground, -1 the basement: no rooms, the pit dug) and the player's camera (`__camera`; what a pose leaves out is as the game opened). */
const ALL_POSES = {
  outside: { storey: 1, camera: {} },
  inside: { storey: 0, camera: { radius: 9, beta: 0.55 } },
  basement: { storey: -1, camera: {} },
  // The neighbours' houses across the street, low and wide: at night only those with someone up glow (U-07O).
  street: { storey: 0, camera: { radius: 55, beta: 1.15 } },
};
const POSES = Object.fromEntries(flag('poses', 'outside,inside,basement').split(',').map((p) => [p, ALL_POSES[p]]));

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
const built = prod ? await serve({ mode: 'preview', outDir: (await benchBuild({ assets: 'prod' })).dir }) : dev;
const { browser } = await launch({ headless: !args.includes('--headed') });
const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });

for (const server of new Set([built, dev])) {
  await page.goto(`${server.url}/menu/still.jpg`);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
  await page.goto(`${server.url}/?bench=village&secs=0&warmup=0`);
  await page.waitForFunction(() => !!window.__benchReady && !!window.__osw, null, { timeout: 240_000, polling: 50 });
  if ((await page.evaluate(() => window.__osw.save('ts-slot'))) !== 'ts-slot') throw new Error('the TS client did not save');
}

const pages = {
  ts: `${built.url}/?${new URLSearchParams({ debug: '', hud: '0', ...more('ts') })}`,
  rs: `${dev.url}/rs/?${new URLSearchParams({ opt: `http://localhost:${files.port}/`, hud: '0', ...(flag('thread', 'worker') === 'main' ? { thread: 'main' } : {}), ...more('rs') })}`,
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
let failed = 0;
let opened = null;
for (const client of ['ts', 'rs'].filter((c) => !only || c === only)) {
  mkdirSync(join(out, client), { recursive: true });
  await page.goto(pages[client]);
  await page.locator('button.continue').waitFor({ timeout: 120_000 });
  await wait(800);
  await page.locator('button.continue').click();
  // (The Rust client has no HUD to wait for with `hud=0`: a bench build's title says once the lot is built.)
  if (client === 'ts') await page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading') && !!window.__bench, null, { timeout: 240_000, polling: 50 });
  else await page.waitForFunction(() => !document.querySelector('.loading') && document.title.startsWith('{') && JSON.parse(document.title).world?.built >= 1, null, { timeout: 240_000, polling: 50 });
  // (The camera the player's from the start: it would start watching on its own 2.5 s in. Time held at once.)
  const at = await hook('__camera', {});
  await hook('__bench.freeze', true);
  // What moves only for the eye by a clock of its own (the clouds' shadows, the wind in the grass and the hedges)
  // from 0 on both, as fixed steps start it, and held there: each client's had run since its page's start.
  await hook('__bench.step', 1);
  await wait(150);
  await hook('__bench.step', null);
  await wait(50);
  await hook('__bench.freeze', true);
  opened ??= at;
  console.log(`${client}: opens at alpha ${at.alpha.toFixed(4)}, beta ${at.beta.toFixed(3)}, radius ${at.radius.toFixed(2)}, target ${at.target.map((v) => v.toFixed(2))}`);
  for (const [name, pose] of Object.entries(POSES)) {
    for (const hour of hours) {
      await hook('__bench.hour', hour);
      // (Before every picture, and left and come back to: the view goes back to the selected resident's storey 8 s
      // after the player last chose one, `STOREY_STAY_MS`.)
      for (let i = 0, k = null, back = false; k !== pose.storey || !back; i++) {
        if (i === 40) throw new Error(`${client}: storey ${pose.storey} did not come into view`);
        k = await storeys[client]().catch(() => null);
        if (k === null) await wait(250);
        else if (k !== pose.storey || !back) {
          await page.keyboard.press(k < pose.storey || (k === pose.storey && k === 0) ? 'PageUp' : 'PageDown');
          back ||= k === pose.storey;
          k = null;
          await wait(250);
        }
      }
      // (The first client's opening camera for both: they open alike, `rs-storeys.mjs` checks that.)
      await hook('__camera', { alpha: opened.alpha, beta: opened.beta, radius: opened.radius, target: opened.target, ...pose.camera });
      const settled = await hook('__bench.settle', { limitMs: 30_000 }).catch((e) => String(e));
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      const file = join(out, client, `${name}-${String(hour).padStart(2, '0')}.png`);
      await page.screenshot({ path: file });
      console.log(`${file}${(await storeys[client]().catch(() => null)) === pose.storey ? '' : ' (another storey came into view)'}${typeof settled === 'string' ? ` (settle: ${settled})` : ''}`);
    }
  }
  const bad = logs.filter((l) => /WebGPU:|panicked|mirror:|pageerror/.test(l));
  if (bad.length) {
    failed++;
    console.log(`FAIL ${client}: ${bad.slice(0, 5).join(' | ')}`);
  }
  logs.length = 0;
}
await browser.close();
files.stop(true);
for (const server of new Set([built, dev])) server.stop();
process.exit(failed ? 1 : 0);
