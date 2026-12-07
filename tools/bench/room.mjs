#!/usr/bin/env bun
/**
 * The furnished living room from the play camera: the pictures a change to a room's look is judged by. The
 * `review-stage` state (README: States for checks) furnished as a living room (ROOM), shot from the play camera at
 * 9.5 m and at 6 m (as near as it goes), by day (11:00) and at dusk (19:30, the lamps on), on medium (the Rust
 * client's `/rs/?lot=1&state=…`, a `cargo client-loader --bench` build).
 *
 *   bun tools/bench/room.mjs --port 5490 --out <dir>
 *   --hours 11,19.5   --radii 9.5,6   --presets medium   --at <n> pages at once (default 3)
 *   --clip x,y,w,h    the part of the 1920 × 1080 picture kept (default 280,40,1480,940: the furniture, so that
 *                     three variants side by side are still the play camera's own pixels)
 *   --gpu <secs>      instead of pictures: the GPU's time per frame (`?gpustats`), the 9.5 m pose held for <secs>,
 *                     one page at a time, each preset and hour in turn and the round repeated `--runs` times (default 3);
 *                     medians to `<out>/gpu.json` and the console
 *   --floor <id>      the room's floor laid in a floor covering first (`wood.honey`, `tile.white`: content's `floorCoverings`)
 *   --nudge <m>       the camera's target moved this far along x and z (0.004: a quarter of a pixel at 9.5 m; the same
 *                     pictures taken so and `cargo shots steady <dirA> <dirB>` say what shimmers as the camera moves)
 *   --url <base>      a dev server already running (else its own `cargo serve` on --port)
 *
 * Needs what `render.mjs` needs (the client built, Playwright) and `debug-states/review-stage.json`.
 */

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { assetServer, benchContext, launch, ROOT, serve, WEB } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined && !args[i + 1].startsWith('--') ? args[i + 1] : fallback;
};

/**
 * The living room: what is bought, where (`[x, z, turn]`, the state's tiles; then centimetres off the tile's middle)
 * and in this order (a thing on a top after the top). The room is the state's, (4, 6) to (16, 18), its windows in the left wall.
 */
const ROOM = [
  ['rugLarge', [6, 14, 0]],
  ['sofa', [7, 17, 2]],
  ['lamp', [5, 17, 2]],
  ['sideTable', [9, 17, 2]],
  ['lampTableRound', [9, 17, 2]],
  ['bookshelf', [10, 17, 2]],
  ['plant', [11, 17, 2]],
  ['armchair', [4, 13, 1]],
  ['coffeeTable', [7, 15, 0]],
  ['mugs', [7, 15, 0], [30, 0]],
  ['tvStandLow', [10, 13, 3]],
];
/** The play camera over the room: from the front right, looking at the sofa's corner. */
const CAMERA = { alpha: -0.95, beta: 0.86, target: [8, 0, 15] };
const HOURS = { 11: 'day', 16: 'afternoon', 19.5: 'dusk', 22: 'night' };

const stamp = new Date().toISOString().replace(/\.\d+Z$/, '').replace(/[:T]/g, '-');
const out = flag('out', join(ROOT, 'bench-results', `room-${stamp}`));
const port = Number(flag('port', '5242'));
const hours = flag('hours', '11,19.5').split(',').map(Number);
const radii = flag('radii', '9.5,6').split(',').map(Number);
const presets = flag('presets', 'medium').split(',');
const clip = flag('clip', '280,40,1480,940').split(',').map(Number);
const gpuSecs = Number(flag('gpu', '0'));
const atOnce = gpuSecs ? 1 : Number(flag('at', '3'));
const nudge = Number(flag('nudge', '0'));
/** The floor covering to lay (`--floor`): its number in content's list, from 1. */
const floor = flag('floor', null);
const covering = floor ? JSON.parse(readFileSync(join(WEB, 'public/content/base.json'), 'utf8')).floorCoverings.findIndex((c) => c.id === floor) + 1 : 0;
if (floor && !covering) {
  console.error(`no floor covering ${floor}`);
  process.exit(2);
}

mkdirSync(out, { recursive: true });

// (Its own server, always: not one another tree may have left on the port.)
const { url: base, stop } = flag('url', null) ? { url: flag('url', null), stop: () => {} } : await serve({ port });

const { browser } = await launch();
// (The Rust client's compressed assets, `?opt=`: D-02B.)
const assets = assetServer();

/** The room's page in one preset and hour: furnished, paused, nobody in it. */
async function open(preset, hour, more = '') {
  const context = await benchContext(browser);
  try {
    await context.addInitScript(() => {
      const key = 'open-sims-wasm.settings';
      localStorage.setItem(key, JSON.stringify({ ...JSON.parse(localStorage.getItem(key) ?? '{}'), directorDelay: 0, autonomy: false }));
    });
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', (e) => errors.push(String(e)));
    const query = ['state=review-stage', 'debug', 'hud=0', `hour=${hour}`, `quality=${preset}`, 'res=1', more].filter(Boolean).join('&');
    await page.goto(`${base}/rs/?lot=1&${assets.opt}&${query}`, { timeout: 120_000 });
    // (Polled: Playwright takes an async test's Promise as true at once.)
    const until = async (test, ms = 120_000) => {
      for (const end = Date.now() + ms; Date.now() < end; await page.waitForTimeout(250)) {
        const got = await page.evaluate(test).catch(() => null);
        if (got) return got;
      }
      throw new Error(`timed out: ${test}`);
    };
    // The game in play: the session shown.
    await until(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true);
    // (The lot builds behind no loading screen: settled once its builds are done.)
    const settled = () => until(async () => (await window.__gameStats()).session?.busy === false);
    await settled();
    await page.waitForTimeout(1000);
    await page.evaluate(async () => {
      await window.__send({ type: 'setAutonomy', enabled: false, household: 0 });
      await window.__addFunds(1_000_000);
    });
    for (const [def, at, offset] of ROOM) {
      const before = await page.evaluate(async () => (await window.__world()).objects.map((o) => o.id));
      await page.evaluate(({ def, at, offset }) => window.__send({ type: 'buy', household: 0, object: def, at, ...(offset ? { offset } : {}) }), { def, at, offset });
      let id = null;
      for (const end = Date.now() + 10_000; id === null && Date.now() < end; await page.waitForTimeout(100)) {
        id = await page.evaluate(async ({ def, before }) => (await window.__world()).objects.find((o) => o.def === def && !before.includes(o.id))?.id ?? null, { def, before });
      }
      if (id === null) errors.push(`not bought: ${def} at ${at} (${await page.evaluate(() => [...document.querySelectorAll('.toast')].map((e) => e.textContent.trim()).join(' | '))})`);
    }
    if (covering) {
      // (The state's room: (4, 6) to (16, 18).)
      const tiles = [];
      for (let z = 6; z < 18; z++) for (let x = 4; x < 16; x++) tiles.push({ x, z, covering });
      await page.evaluate((tiles) => window.__send({ type: 'paintFloor', household: 0, tiles }), tiles);
    }
    // A moment of play (the lamps come on, the things settle), then the picture held still.
    await page.evaluate(() => window.__send({ type: 'setSpeed', speed: 1 }));
    await page.waitForTimeout(1500);
    await page.evaluate(() => window.__send({ type: 'setSpeed', speed: 0 }));
    const look = async (radius) => {
      await page.evaluate(async (pose) => {
        await window.__controls.follow(null);
        await window.__camera(pose);
      }, { ...CAMERA, target: [CAMERA.target[0] + nudge, CAMERA.target[1], CAMERA.target[2] + nudge], radius });
      await page.waitForTimeout(600);
      await settled();
      await page.waitForTimeout(2200);
    };
    return { page, look, errors, done: () => context.close() };
  } catch (err) {
    await context.close();
    throw err;
  }
}

const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  return (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2;
};

if (gpuSecs) {
  // GPU time: one page at a time, each in turn, the round repeated (interleaved: the machine's drift is every one's).
  const runs = Number(flag('runs', '3'));
  const rows = [];
  const times = new Map();
  for (let run = 0; run < runs; run++) {
    for (const preset of presets) {
      for (const hour of hours) {
        const key = `${preset} ${HOURS[hour] ?? hour}`;
        let opened = null;
        try {
          opened = await open(preset, hour, 'gpustats');
          const { page, look } = opened;
          await look(radii[0]);
          const samples = [];
          const until = Date.now() + gpuSecs * 1000;
          while (Date.now() < until) {
            await page.waitForTimeout(250);
            const ms = await page.evaluate(async () => (await window.__gameStats?.()).gpuMs ?? null);
            if (ms !== null) samples.push(ms);
          }
          const ms = samples.length ? median(samples) : null;
          times.set(key, [...(times.get(key) ?? []), ms]);
          console.log(`${key}: ${ms === null ? 'n/a' : ms.toFixed(2)} ms (${samples.length} samples)`);
        } catch (err) {
          console.log(`${key}: failed: ${err}`);
        } finally {
          await opened?.done();
        }
      }
    }
  }
  for (const [key, ms] of times) {
    const got = ms.filter((x) => x !== null);
    rows.push({ key, runs: ms, median: got.length ? median(got) : null });
  }
  writeFileSync(join(out, 'gpu.json'), JSON.stringify(rows, null, 1));
  console.log(rows.map((r) => `${r.key}: ${r.median === null ? 'n/a' : r.median.toFixed(2)} ms (${r.runs.map((x) => (x === null ? 'n/a' : x.toFixed(2))).join(', ')})`).join('\n'));
} else {
  const jobs = presets.flatMap((preset) => hours.map((hour) => ({ preset, hour })));
  let failed = 0;
  const work = async () => {
    for (let job = jobs.shift(); job; job = jobs.shift()) {
      const { preset, hour } = job;
      const what = `${preset} ${HOURS[hour] ?? hour}`;
      let opened = null;
      try {
        opened = await open(preset, hour);
        const { page, look, errors } = opened;
        for (const radius of radii) {
          await look(radius);
          await page.screenshot({ path: join(out, `${preset}-webgpu-room-${HOURS[hour] ?? hour}-${Math.round(radius * 100)}.png`), clip: { x: clip[0], y: clip[1], width: clip[2], height: clip[3] } });
        }
        console.log(`${what}: ok${errors.length ? ` (${errors.join('; ')})` : ''}`);
      } catch (err) {
        failed++;
        console.log(`${what}: failed: ${err}`);
      } finally {
        await opened?.done();
      }
    }
  };
  await Promise.all(Array.from({ length: atOnce }, work));
  if (failed) process.exitCode = 1;
}
await browser.close();
stop();
assets.stop();
process.exit(process.exitCode ?? 0);
