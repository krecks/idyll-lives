#!/usr/bin/env bun
/**
 * The land brushes as a player uses them, by script (`window.__land`, `?debug`): step 1's land made,
 * "Shape the land" chosen, then a mound flattened on top (a plateau), a pond on its top, a river from the hill down to the sea (or
 * the nearest water), woods painted and half cleared, and a peak, each a stroke a point a frame; the
 * frames' times during each stroke, and pictures before and after. Then "Lay out the streets" (step 2's
 * layout proposed on the land as shaped), "Build the town" (step 3), "Choose a household", a household
 * played (step 4, with the game's mode chosen there) and step 5's Move in: the step-1 pond is water to the simulation (where the town left it), someone is sent across it, and the
 * camera looks at it; then Build mode's Land tab: a mound by the home (paid in Living, free in
 * Creative; undo pays back, redo pays again) and a pond, a raise across the road by the home and a lower under the
 * home (built land), water across a country road (a bridge, undone and redone) and a raise by it, the terrain not drawn
 * over the raised roads' edges (`roadCovered`), the street on the landscape's surface after Move in, the first stroke and
 * the raise across the road (`streetOnLand`), a range dragged by hand (its ghost); saved, continued from the menu, and the
 * land and the water are still there. In step 1 too, the ends of the size range: 120 m raise, smooth
 * and lake strokes timed, a 1 m point stroke (one sample changed at each point it crosses), the
 * palette at 1 m and at 120 m, and the 1 m cursor close up.
 *
 *   bun tools/bench/land.mjs [options]
 *     --renderers webgpu,webgl     the page's renderer (`?renderer=webgl`)
 *     --size 2380x1546             the window (CSS px)
 *     --seed 7                     the page's Math.random seed (the same world every run)
 *     --world country --options …  step 1's place and options (`?world=`, `?options=`)
 *     --code river-mhs-k2x9q       the world's code instead (`?code=`): the same world on either client
 *     --client rs                  the Rust client (`/rs/`, a bench build: `cargo client-loader --dev --bench`; its models
 *                                  from `cargo assets`' output, web/.assets/out); WebGPU only; its New game's dice from
 *                                  `?random=` (the TS's land seed is its page's 2,854th draw: use `--code` for the same world)
 *     --thread main                `--client rs`: the client on the page's main thread (default its worker)
 *     --diag <a,b>                 diagnostics for the page (`?diag=`, `DIAGS`)
 *     --no-play                    step 1 only
 *     --plain                      no shaping in step 1: the game's world has no land of its own until its first stroke
 *     --mode living|creative       the game's mode (step 4's choice)
 *     --wind 12 --hour 9           the wind's clock held (`?wind=`) and the light in play held at the hour (`__bench.hour`),
 *                                  and the game camera's yaw the same on both clients: TS and RS shots pair
 *     --headed                     in a window
 *     --port 5186 | --url <u>      a dev server on the port (started if none answers), or one already running
 *     --out <dir>                  default bench-results/land-<time>/
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT=<path to playwright/index.mjs>`).
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { benchContext, CLIENT, devServer, launch, ROOT, seeded } from './lib/browser.mjs';
import { worldFlags } from './worldFlags.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined && !args[i + 1].startsWith('--') ? args[i + 1] : fallback;
};
const has = (name) => args.includes(`--${name}`);

const [width, height] = flag('size', '2380x1546').split('x').map(Number);
const rs = CLIENT === 'rs';
// (The Rust client is WebGPU only.)
const renderers = flag('renderers', rs ? 'webgpu' : 'webgpu,webgl').split(',');
const seed = Number(flag('seed', '7'));
const mode = flag('mode', 'living');
/** Step 1 left as generated: the game's first stroke is the land's first (its header and every tile sent with it). */
const plain = has('plain');
const made = worldFlags(flag, null);
const code = flag('code', null);
// (The wind's clock held on either client, `?wind=`: the grass's gusts in the same places on both clients' shots.)
const wind = flag('wind', '12');
const worldQuery = [made.world ? `world=${made.world}` : '', made.query ? `options=${made.query}` : '', code ? `code=${encodeURIComponent(code)}` : '', `wind=${Number(wind)}`];
/** The game's light held at this hour in play (`__bench.hour`): the TS's and RS's shots lit alike whatever their clocks say. */
const HOUR = Number(flag('hour', '9'));
const port = Number(flag('port', '5186'));
const stamp = new Date().toISOString().replace(/\.\d+Z$/, '').replace(/[:T]/g, '-');
const out = flag('out', join(ROOT, 'bench-results', `land-${stamp}`));
mkdirSync(out, { recursive: true });

const { url: base, stop } = await devServer({ url: flag('url', null), port });
/** `--client rs`: the models from `cargo assets`' output, as `create.mjs` serves them. */
const files = rs
  ? Bun.serve({
      port: 0,
      fetch(request) {
        const path = decodeURIComponent(new URL(request.url).pathname);
        const file = Bun.file(join(ROOT, 'web/.assets/out', path));
        const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
        return !path.includes('..') && file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
      },
    })
  : null;

/** Frame times (ms): median, 95th percentile, worst. */
function spread(xs) {
  if (!xs.length) return { n: 0 };
  const s = [...xs].sort((a, b) => a - b);
  const at = (q) => s[Math.min(s.length - 1, Math.floor(q * s.length))];
  return { n: s.length, median: +at(0.5).toFixed(1), p95: +at(0.95).toFixed(1), max: +s[s.length - 1].toFixed(1) };
}

const { browser } = await launch({ headless: !has('headed') });

const report = {};
let faults = 0;
const fault = (line) => {
  faults++;
  console.warn(`land: ${line}`);
};

/**
 * Points the step-1 camera at town point (`x`, `z`) and zooms by `zoom`: the ground under the view's
 * middle panned there (a few times, as the camera eases), with the town camera's own pan and zoom.
 */
async function lookAt(page, x, z, zoom = 1) {
  await page.evaluate(async ([x, z, zoom]) => {
    const view = document.querySelector('.view').getBoundingClientRect();
    if (zoom !== 1) await window.__land.zoom(zoom);
    for (let k = 0; k < 4; k++) {
      await new Promise((r) => setTimeout(r, 700));
      const c = await window.__land.pick(view.left + view.width / 2, view.top + view.height / 2);
      if (c) await window.__land.pan(x - c.x, z - c.z);
    }
    await new Promise((r) => setTimeout(r, 1200));
  }, [x, z, zoom]);
}

/** Waits for the renderer's land work (shading, grass, woods) to be done. */
const settled = (page) => page.evaluate(() => window.__landDebug?.settled?.()).then(() => page.waitForTimeout(600));

/** A circle of `n` points round (x, z), `r` m across, closed. */
const ring = (x, z, r, n) => Array.from({ length: n + 1 }, (_, k) => [x + Math.cos((k / n) * Math.PI * 2) * r, z + Math.sin((k / n) * Math.PI * 2) * r]);
/** Points every `step` m along a line. */
const line = (a, b, step = 2) => {
  const n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / step));
  return Array.from({ length: n + 1 }, (_, k) => [a[0] + ((b[0] - a[0]) * k) / n, a[1] + ((b[1] - a[1]) * k) / n]);
};

/** In the game, its loading screen gone. */
const inGame = (page) => page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 100 });

/** Build mode's Land tab up (G), its land surveyed. */
async function landTab(page) {
  await page.keyboard.press('g');
  await page.waitForFunction(async () => {
    try {
      return !!(await window.__land?.stats());
    } catch {
      return false;
    }
  }, null, { timeout: 30_000, polling: 100 });
  await page.waitForTimeout(2500);
}

const funds = (page) => page.evaluate(async () => (await window.__osw.structure()).funds);

/** Waits (up to 8 s, at least 1) until the game camera stands still: a flight or the arrival's glide over. */
async function cameraStill(page) {
  let was = '';
  for (let k = 0; k < 32; k++) {
    await page.waitForTimeout(250);
    const now = JSON.stringify(await page.evaluate(() => window.__camera()));
    if (k >= 4 && now === was) return;
    was = now;
  }
}

/** The game camera's yaw in every `aim`: the game's opening one (`DEFAULT_ORBIT`), so the TS's and RS's shots pair. */
const AIM_ALPHA = -Math.PI * 0.62;

/** The game camera on town point `at`, `radius` m off, looking down at it (`__camera`), and the town round it streamed in. */
async function aim(page, at, radius) {
  await page.evaluate(
    async ([[x, z], radius, alpha]) => {
      await window.__controls.lookAt(x, z);
    },
    [at, radius, AIM_ALPHA],
  );
  // (The flight over first: one still going sets its own radius when it lands, over the pose.)
  await cameraStill(page);
  await page.evaluate(([[x, z], radius, alpha]) => window.__camera({ target: [x, 0, z], radius, beta: 0.95, alpha }), [at, radius, AIM_ALPHA]);
  await page.waitForTimeout(3500);
}

/**
 * How far the ground is drawn over a road's surface along its edges, `span` m either side of town point `at` (the road
 * nearest it, every metre): the terrain just inside each edge and the grass's ground there, above the road's height
 * (`__groundDrawn`), the most (m) of each and where. The terrain over the road shows as a notch in its edges; the
 * grass's is told only (a patch reaching over a kerb grows no blades on the road, its ground there a plane's).
 */
async function roadCovered(page, at, span, kind) {
  return page.evaluate(
    async ([[x, z], span, kind]) => {
      const first = await window.__land.nearestRoad(x, z, kind);
      if (!first) return null;
      const points = [];
      for (let k = -span; k <= span; k++) {
        const r = await window.__land.nearestRoad(x + first.along[0] * k, z + first.along[1] * k, kind);
        if (!r || r.road !== first.road) continue;
        for (const o of [-1, 1]) {
          const d = o * (r.width / 2 - 0.25);
          points.push([r.at[0] - r.along[1] * d, r.at[1] + r.along[0] * d]);
        }
      }
      const drawn = await window.__groundDrawn(points);
      const worst = { terrain: { over: -Infinity, at: null }, grass: { over: -Infinity, at: null } };
      drawn.forEach((g, i) => {
        if (g.built === null) return;
        for (const by of ['terrain', 'grass']) if (g[by] !== null && g[by] - g.built > worst[by].over) worst[by] = { over: g[by] - g.built, at: points[i].map(Math.round) };
      });
      for (const w of Object.values(worst)) w.over = Number.isFinite(w.over) ? +w.over.toFixed(3) : null;
      return { points: points.length, ...worst };
    },
    [at, span, kind],
  );
}
/** The most (m) the terrain may be drawn over a road's edge (`roadCovered`): under a road it lies `ROAD_SINK` (6 cm) below it. */
const COVER_MOST = 0.03;
/** The most (m) the street may stand off the landscape's surface it stands on (`streetOnLand`). */
const GAP_MOST = 0.005;

/**
 * Whether the game's street stands on its landscape's surface (`__streetBridges`'s `onLand`: one surface for the land
 * and what stands on it) and how far its heights stand off that surface (m, the most) over 400 m round the home
 * (`__streetGap`). `roadCovered` measures the terrain against the surface; this, the street against it.
 */
async function streetOnLand(page) {
  return page.evaluate(async () => {
    const h = await window.__osw.home();
    const [cx, cz] = h ? [h.x + h.w / 2, h.z + h.d / 2] : [0, 0];
    const points = [];
    for (let a = -20; a <= 20; a++) for (let b = -20; b <= 20; b++) points.push([cx + a * 10, cz + b * 10]);
    const gap = await window.__streetGap?.(points);
    return { onLand: !!(await window.__streetBridges?.()).onLand, gap: gap == null ? null : +gap.toFixed(3) };
  });
}

/**
 * How far the grass's ground stands off the terrain as drawn, round town point `at` out to `r` m (every metre, where a
 * patch grows grass): the most (m) and where. Told, not a fault: a patch's ground is a plane over 2 m, so at a pad's or a
 * road's edge it stands off the land on either client (the TS's -0.87 m by the raised road); pair it with the TS's run.
 */
async function grassOnLand(page, [x, z], r) {
  const points = [];
  for (let a = -r; a <= r; a++) for (let b = -r; b <= r; b++) if (a * a + b * b <= r * r) points.push([x + a, z + b]);
  const drawn = await page.evaluate((p) => window.__groundDrawn(p), points);
  let worst = { off: 0, at: null, n: 0 };
  drawn.forEach((g, k) => {
    if (g.grass == null || g.terrain == null) return;
    worst.n++;
    if (Math.abs(g.grass - g.terrain) > Math.abs(worst.off)) worst = { ...worst, off: +(g.grass - g.terrain).toFixed(3), at: points[k].map(Math.round) };
  });
  return worst;
}

/** A fault unless the street stands on the landscape's surface (`streetOnLand`), `when` saying when. */
function streetFault(renderer, when, s) {
  if (!s.onLand || s.gap === null || s.gap > GAP_MOST) fault(`${renderer} the street ${when} isn't on the landscape's surface: ${JSON.stringify(s)}`);
}

/**
 * In play: the pond made in step 1 is water the residents walk round (someone sent across it, the
 * camera on it); then the Land tab: a mound by the home (paid in Living, free in Creative; undo pays
 * back, redo pays again) and a pond; saved, continued from the menu, and the land and water still there.
 */
async function play(page, renderer, pond, shot) {
  const r = {};
  if (pond) await stepOnePond(page, renderer, pond, shot, r);
  return { ...r, ...(await landTabInPlay(page, renderer, pond, shot)) };
}

/** The pond made in step 1 in play: water to the simulation, someone sent across it, the camera on it. */
async function stepOnePond(page, renderer, pond, shot, r) {
  r.stepOnePond = await page.evaluate(async ([x, z]) => {
    await window.__controls.setMode('build');
    await window.__controls.setBuildTab('land');
    for (let k = 0; k < 100 && !(await (async () => { try { return await window.__land.stats(); } catch { return null; } })()); k++) await new Promise((res) => setTimeout(res, 100));
    return window.__land.simWet(x, z);
  }, pond);
  if (!r.stepOnePond) fault(`${renderer} the pond made in step 1 isn't water in the game`);
  // Someone sent across the pond: the camera on them as they go round it.
  await page.evaluate(async ([x, z]) => {
    await window.__controls.setMode('live');
    const sim = (await window.__osw.sims())[0];
    await window.__controls.walkTo(sim.id, x + 14, z + 2);
    await window.__controls.follow(sim.id);
  }, pond);
  await page.waitForTimeout(9000);
  await shot('12-walking-to-the-pond');
  await page.evaluate(() => window.__controls.follow(null));
  await aim(page, pond, 70);
  await shot('13-pond-in-play');
}

/**
 * Build mode's Land tab in play: a mound by the home (paid in Living, free in Creative; undo pays
 * back, redo pays again) and a pond; saved, continued from the menu, and the land and the water
 * still there, the land away from the strokes too (the whole land went with the first stroke).
 */
async function landTabInPlay(page, renderer, stepOne, shot) {
  const r = {};

  // The Land tab by the home.
  await page.evaluate(() => window.__controls.setMode('live'));
  await landTab(page);
  await shot('14-land-tab');
  const home = await page.evaluate(async () => {
    const h = await window.__osw.home();
    return h ? [h.x + h.w / 2, h.z + h.d / 2] : null;
  });
  const spot = await page.evaluate(([x, z]) => window.__land.findFree(14, [x, z]), home);
  if (!spot) {
    fault(`${renderer} no free land by the home`);
    return r;
  }
  // The land round about, away from the strokes: as it is after the game comes back.
  const grid = await page.evaluate(async ([sx, sz]) => {
    const { cols, rows } = await window.__land.stats();
    const out = [];
    for (let a = 1; a < 6; a++) for (let b = 1; b < 6; b++) {
      const [x, z] = [(a / 6) * cols * 2, (b / 6) * rows * 2];
      if (Math.hypot(x - sx, z - sz) > 80) out.push([x, z, (await window.__land.heightAt(x, z)), (await window.__land.wet(x, z))]);
    }
    return out;
  }, spot);
  await aim(page, spot, 75);
  const before = await funds(page);
  const h0 = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), spot);
  const raised = await page.evaluate(([x, z]) => window.__land.stroke('raise', Array.from({ length: 40 }, (_, k) => [x + Math.cos(k / 6) * 3, z + Math.sin(k / 6) * 3]), 10, 0.8, undefined, 1 / 60), spot);
  await page.waitForTimeout(800);
  const paid = await funds(page);
  const h1 = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), spot);
  await page.evaluate(() => window.__land.undo());
  await page.waitForTimeout(800);
  const refunded = await funds(page);
  await page.evaluate(() => window.__land.redo());
  await page.waitForTimeout(800);
  const again = await funds(page);
  r.money = { mode, before, paid, refunded, again, rose: +(h1 - h0).toFixed(2), refused: raised.refused, frames: spread(raised.frames.slice(1)) };
  console.log(`land: ${renderer} in play: ${JSON.stringify(r.money)}`);
  // (The first stroke in play done: the street on the land as the landscape solved it.)
  await settled(page);
  await page.waitForTimeout(1500);
  r.streetAfterStroke = await streetOnLand(page);
  console.log(`land: ${renderer} the street after the first stroke in play: ${JSON.stringify(r.streetAfterStroke)}`);
  streetFault(renderer, 'after the first stroke in play', r.streetAfterStroke);
  if (raised.refused) fault(`${renderer} the mound was refused: ${raised.refused}`);
  if (mode === 'creative' ? paid !== before : !(paid < before)) fault(`${renderer} funds ${before} → ${paid} after the mound (${mode})`);
  if (refunded !== before) fault(`${renderer} undo gave back ${refunded - paid}, not ${before - paid}`);
  if (again !== paid) fault(`${renderer} redo: funds ${again}, not ${paid}`);
  // A pond beside it.
  const pondAt = await page.evaluate(([x, z]) => window.__land.findFree(10, [x + 30, z]), spot);
  const pond = pondAt && (await page.evaluate(([x, z]) => window.__land.stroke('lake', [[x, z], [x + 2, z], [x + 4, z]], 7, 0.5, undefined, 1 / 60), pondAt));
  r.pond = pondAt && { at: pondAt, refused: pond.refused, sim: await page.evaluate(([x, z]) => window.__land.simWet(x, z), pondAt) };
  if (pondAt && !r.pond.sim) fault(`${renderer} the pond in play isn't water to the simulation (${pond.refused ?? 'not refused'})`);
  await aim(page, [spot[0] + 15, spot[1]], 75);
  await shot('15-land-tab-strokes');

  // By hand, in Living: a stroke dragged with the pointer while the funds run low stops short of them, and is paid.
  if (mode === 'living') r.short = await fundsRunOut(page, renderer, spot, shot);

  // Built land: a raise across the street in front of the home and a lower under the home itself (the shots say what
  // the land, the road and the lot do; the earth tools keep off built land in the game for now).
  r.built = await builtStrokes(page, renderer, home, shot);
  r.ghost = await rangeGhostInPlay(page, renderer, spot, shot);

  // Saved, continued from the menu: the land and the water as they were. (The mound as it is when saved: a stroke on
  // built land after it settles the land round what it moved, which may reach it.)
  const saved = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), spot);
  await page.evaluate(() => window.__osw.save('land-check'));
  await page.waitForTimeout(1000);
  await page.reload();
  await page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
  await page.waitForTimeout(1500);
  await page.locator('button.continue').click();
  await inGame(page);
  await page.waitForTimeout(3000);
  await page.evaluate(() => window.__controls.setMode('live'));
  await landTab(page);
  const kept = await page.evaluate(
    async ([[x, z], pond, stepOne]) => ({
      height: (await window.__land.heightAt(x, z)),
      pond: pond ? await window.__land.simWet(pond[0], pond[1]) : null,
      pondDrawn: pond ? (await window.__land.wet(pond[0], pond[1])) : null,
      stepOnePond: stepOne ? await window.__land.simWet(stepOne[0], stepOne[1]) : null,
    }),
    [spot, pondAt, stepOne],
  );
  const away = await page.evaluate((grid) => (async () => {
    let n = 0;
    for (const [x, z, h, wet] of grid) if (Math.abs((await window.__land.heightAt(x, z)) - h) > 0.02 || (await window.__land.wet(x, z)) !== wet) n++;
    return n;
  })(), grid);
  kept.awayChanged = away;
  if (away) fault(`${renderer} after continuing, ${away} of ${grid.length} points away from the strokes differ`);
  r.reloaded = kept;
  console.log(`land: ${renderer} after save and continue: ${JSON.stringify(kept)} (the mound was ${h1.toFixed(2)} m, ${saved.toFixed(2)} m when saved)`);
  if (Math.abs(kept.height - saved) > 0.05) fault(`${renderer} the mound came back at ${kept.height.toFixed(2)} m, not ${saved.toFixed(2)}`);
  if (pondAt && !(kept.pond && kept.pondDrawn)) fault(`${renderer} the pond didn't come back (sim ${kept.pond}, drawn ${kept.pondDrawn})`);
  await aim(page, [spot[0] + 15, spot[1]], 75);
  await shot('16-continued');
  return r;
}

/**
 * `--client rs`: the home's pad as drawn (`__groundDrawn`'s built land at the home, drawn the datum lower) at the
 * lot's 0, where its house, floors and porch stand: the datum follows the pad (`applyDatum`). (The TS's reads game
 * heights: not read there.)
 */
async function onPad(page, renderer, home, when) {
  if (!rs) return null;
  const [d] = await page.evaluate((p) => window.__groundDrawn([p]), home);
  const off = d?.built == null ? null : +d.built.toFixed(3);
  console.log(`land: ${renderer} the home's pad as drawn ${when}: ${off} m off the lot's 0`);
  if (off !== null && Math.abs(off) > 0.02) fault(`${renderer} the home's pad is drawn ${off} m off its house ${when}`);
  return off;
}

/**
 * A range dragged out with the pointer in the Land tab (`LandTools`' `svg.ghost path` while dragging, its lines over
 * the land: `15b-…`), let go and undone. Says how long the ghost's path was.
 */
async function rangeGhostInPlay(page, renderer, spot, shot) {
  await aim(page, spot, 75);
  const undo = async () => (await page.evaluate(async () => (await window.__land.stats()).undo));
  const [w, h] = await page.evaluate(() => [innerWidth, innerHeight]);
  await page.getByRole('radio', { name: 'Range' }).click();
  await page.mouse.move(w * 0.35, h * 0.45);
  await page.waitForTimeout(400);
  const before = await undo();
  // (The page's frames meanwhile: with the client on the page's thread, `--thread main`, its own.)
  await page.evaluate(() => {
    window.__ghostFrames = [];
    let last = performance.now();
    const tick = (t) => {
      if (!window.__ghostFrames) return;
      window.__ghostFrames.push(t - last);
      last = t;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  await page.mouse.down();
  for (let k = 1; k <= 30; k++) {
    await page.mouse.move(w * 0.35 + k * w * 0.008, h * 0.45 - k * h * 0.004);
    await page.waitForTimeout(16);
  }
  await page.waitForTimeout(300);
  const frames = spread(await page.evaluate(() => {
    const f = window.__ghostFrames.slice(1);
    window.__ghostFrames = null;
    return f;
  }));
  const ghost = await page.evaluate(() => document.querySelector('svg.ghost path')?.getAttribute('d')?.length ?? 0);
  await shot('15b-range-ghost-in-play');
  await page.mouse.up();
  await settled(page);
  await page.waitForTimeout(1200);
  const gone = await page.evaluate(() => !document.querySelector('svg.ghost path'));
  console.log(`land: ${renderer} a range dragged in play: ghost ${ghost} chars, gone after: ${gone}, page frames ${JSON.stringify(frames)}`);
  if (!ghost) fault(`${renderer} no ghost while dragging a range in play`);
  if (!gone) fault(`${renderer} the range's ghost stayed after it was let go in play`);
  if ((await undo()) === before + 1) await page.evaluate(() => window.__land.undo());
  await page.getByRole('radio', { name: 'Raise' }).click();
  return { ghost, gone, frames };
}

/** How long a scripted stroke's brush was held (s): its frames after the first, each at most 0.1 s (`landHook.ts`). */
const heldFor = (res) => +res.frames.slice(0, -1).reduce((t, f) => t + Math.min(0.1, f / 1000), 0).toFixed(3);

/**
 * Strokes on built land in play: a 12 m raise across the road nearest the home, then a lower under the home's lot.
 * Each is sent and taken (not refused); the heights at the road and the home before and after are told, and the
 * shots show the road and the lot on the land after (`17-…`, `18-…`).
 */
async function builtStrokes(page, renderer, home, shot) {
  const out = {};
  const road = await page.evaluate(([x, z]) => window.__land.nearestRoad(x, z), home);
  if (!road) return out;
  const [rx, rz] = road.at;
  const [ux, uz] = road.along;
  await page.evaluate(() => window.__addFunds(200000));
  await aim(page, [rx, rz], 60);
  await shot('17a-road-before');
  const h0 = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), [rx, rz]);
  // (Across the road: from one side to the other, back and forth.)
  const across = [];
  for (let k = 0; k < 6; k++) for (const s of k % 2 ? [-12, 12] : [12, -12]) across.push([rx - uz * s + ux * k, rz + ux * s + uz * k]);
  const raised = await page.evaluate((pts) => window.__land.stroke('raise', pts, 12, 0.7, undefined, 1 / 60), across);
  await settled(page);
  await page.waitForTimeout(2500);
  const h1 = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), [rx, rz]);
  // (`end`: the frame the stroke ended in, ms: its settling under the town and the surface solved again.)
  // (`held`: the stroke's frames, s, each at most 0.1: a brush works by the time it is held, so a client drawing longer
  // frames raises more with the same points; compare `rose` per `held`.)
  out.road = { at: [Math.round(rx), Math.round(rz)], rose: +(h1 - h0).toFixed(2), held: heldFor(raised), refused: raised.refused, stamps: spread(raised.stamps), end: Math.round(raised.frames.at(-1)) };
  out.road.covered = await roadCovered(page, [rx, rz], 20);
  out.road.street = await streetOnLand(page);
  console.log(`land: ${renderer} a raise across the road: ${JSON.stringify(out.road)}`);
  streetFault(renderer, 'after a raise across the road', out.road.street);
  if (raised.refused) fault(`${renderer} the raise across the road was refused: ${raised.refused}`);
  if ((out.road.covered?.terrain.over ?? 0) > COVER_MOST) fault(`${renderer} the terrain is drawn over the raised road's edge: ${JSON.stringify(out.road.covered)}`);
  out.road.home = await onPad(page, renderer, home, 'after a raise across the road');
  await shot('17b-road-raised');
  // Under the home.
  const g0 = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), home);
  const under = await page.evaluate(([x, z]) => window.__land.stroke('lower', Array.from({ length: 30 }, (_, k) => [x + Math.cos(k / 4) * 3, z + Math.sin(k / 4) * 3]), 10, 0.5, undefined, 1 / 60), home);
  await settled(page);
  await page.waitForTimeout(2500);
  const g1 = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), home);
  out.home = { fell: +(g0 - g1).toFixed(2), held: heldFor(under), refused: under.refused, end: Math.round(under.frames.at(-1)) };
  console.log(`land: ${renderer} a lower under the home: ${JSON.stringify(out.home)}`);
  if (under.refused) fault(`${renderer} the lower under the home was refused: ${under.refused}`);
  out.home.onPad = await onPad(page, renderer, home, 'after a lower under the home');
  // (Each stroke's end as the page's spans have it, before the game is left: the settle, the stroke drawn and whether
  // the settler's surface was taken on or the ground solved again.)
  const entries = await page.evaluate(async () => (await window.__perfReport?.())?.entries ?? []).catch(() => []);
  out.spans = entries.filter((e) => /^land: (settle|stroke drawn)$/.test(e.name)).map((e) => ({ name: e.name, ms: +e.ms.toFixed(1), detail: e.detail ?? null }));
  console.log(`land: ${renderer} stroke ends (${entries.length} spans): ${JSON.stringify(out.spans)}`);
  // (The grass on the land the two strokes moved.)
  out.road.grass = await grassOnLand(page, [rx, rz], 14);
  out.home.grass = await grassOnLand(page, home, 14);
  console.log(`land: ${renderer} the grass on the land after the strokes: by the road ${JSON.stringify(out.road.grass)}, by the home ${JSON.stringify(out.home.grass)}`);
  await aim(page, home, 45);
  await shot('18-home-lowered');
  // Water across a country road away from the town: the road bridged there (its deck kept dry for walkers), or the
  // stroke refused with why; then undone (the bridge goes) and redone (it comes back).
  // (On a straight stretch: the road runs the same way 25 m either side, as a bridge must.)
  let crossing = null;
  for (const d of [140, 220, 320, 420]) {
    for (const [ax, az] of [[1, 0], [0, 1], [-1, 0], [0, -1], [0.7, 0.7], [-0.7, 0.7], [0.7, -0.7], [-0.7, -0.7]]) {
      if (crossing) break;
      const c = await page.evaluate(([x, z]) => window.__land.nearestRoad(x, z, 'country'), [home[0] + ax * d, home[1] + az * d]);
      if (!c || c.dist > 60 || c.s < 40) continue;
      const straight = await page.evaluate(
        ([c]) =>
          (async () => {
            for (const k of [-25, -12, 12, 25]) {
              const o = await window.__land.nearestRoad(c.at[0] + c.along[0] * k, c.at[1] + c.along[1] * k, 'country');
              if (!(o && o.road === c.road && o.dist < 0.6 && Math.abs(o.along[0] * c.along[0] + o.along[1] * c.along[1]) > 0.995)) return false;
            }
            return true;
          })(),
        [c],
      );
      if (straight) crossing = c;
    }
  }
  if (crossing) {
    const [cx, cz] = crossing.at;
    const [vx, vz] = crossing.along;
    await aim(page, [cx, cz], 70);
    await shot('19a-before-river');
    const before = crossing.bridges.length;
    const base = (await page.evaluate(() => window.__streetBridges?.()))?.decks ?? 0;
    // (A pond dug across it: on flat land a river with nowhere to run down to stands as a pond does.)
    const river = await page.evaluate((pts) => window.__land.stroke('lake', pts, 6, 0.6, undefined, 1 / 60), Array.from({ length: 11 }, (_, k) => [cx - vz * (k * 2 - 10), cz + vx * (k * 2 - 10)]));
    await settled(page);
    await page.waitForTimeout(4000);
    const after = (await page.evaluate(([x, z]) => window.__land.nearestRoad(x, z, 'country'), [cx, cz]))?.bridges ?? [];
    const walk = await page.evaluate(([x, z]) => window.__land.simWet(x, z), [cx, cz]);
    out.bridge = { at: [Math.round(cx), Math.round(cz)], refused: river.refused, bridges: after, deckWalkable: !walk };
    console.log(`land: ${renderer} water across a country road: ${JSON.stringify(out.bridge)}`);
    if (!river.refused && after.length <= before) fault(`${renderer} the water across the road made no bridge`);
    if (!river.refused && walk) fault(`${renderer} the bridge's deck is water to the simulation`);
    await shot('19b-bridge');
    // (The decks the street draws, waited for: the world comes back from the simulation, the street laid out again.)
    const decksBecome = async (n) => {
      const t0 = Date.now();
      for (;;) {
        const s = await page.evaluate(() => window.__streetBridges?.());
        if ((s?.decks ?? -1) === n || Date.now() - t0 > 20_000) return { ...s, ms: Date.now() - t0 };
        await page.waitForTimeout(250);
      }
    };
    if (!river.refused) {
      const drawn = await decksBecome(base + after.length - before);
      await page.evaluate(() => window.__land.undo());
      const gone = await decksBecome(base);
      await settled(page);
      await page.waitForTimeout(3000);
      await shot('19c-bridge-undone');
      const undone = (await page.evaluate(([x, z]) => window.__land.nearestRoad(x, z, 'country'), [cx, cz]))?.bridges ?? [];
      await page.evaluate(() => window.__land.redo());
      const back = await decksBecome(base + after.length - before);
      await settled(page);
      await page.waitForTimeout(3000);
      await shot('19d-bridge-redone');
      // (Once the world has come back: the street on the landscape's surface again, not a copy of its own.)
      const settledBack = await page.evaluate(() => window.__streetBridges?.());
      const redone = (await page.evaluate(([x, z]) => window.__land.nearestRoad(x, z, 'country'), [cx, cz]))?.bridges ?? [];
      out.bridge.undo = { undone: undone.length, redone: redone.length, drawn, gone, back, settled: settledBack?.onLand };
      if (!settledBack?.onLand) fault(`${renderer} the street after the bridge's redo isn't on the landscape's surface`);
      if (undone.length !== before || redone.length !== after.length) fault(`${renderer} undo/redo of the bridge: ${JSON.stringify(out.bridge.undo)}`);
      if (drawn.decks !== base + after.length - before || gone.decks !== base || back.decks !== base + after.length - before) fault(`${renderer} the street's decks (bridged, undone, redone): ${drawn.decks}, ${gone.decks}, ${back.decks}, not ${base + 1}, ${base}, ${base + 1}`);
      // An earth stroke by the bridge after it: the street still on the landscape's surface, the road raised drawn on it.
      const [ex, ez] = [cx + vx * 40, cz + vz * 40];
      await aim(page, [ex, ez], 70);
      const raised = await page.evaluate((pts) => window.__land.stroke('raise', pts, 10, 0.7, undefined, 1 / 60), Array.from({ length: 11 }, (_, k) => [ex - vz * (k * 2 - 10), ez + vx * (k * 2 - 10)]));
      await settled(page);
      await page.waitForTimeout(3000);
      const after2 = await page.evaluate(() => window.__streetBridges?.());
      const covered = await roadCovered(page, [ex, ez], 20, 'country');
      // (How the stroke's end was drawn: on the settler's surface, laid on the town as it is with its bridge, or solved
      // again: the settler made on an older town.)
      const drawnAs = await page.evaluate(async () => ((await window.__perfReport?.())?.entries ?? []).filter((e) => e.name === 'land: stroke drawn').at(-1)?.detail ?? null).catch(() => null);
      out.bridge.thenRaised = { refused: raised.refused, onLand: after2?.onLand, decks: after2?.decks, drawnAs, covered };
      if ((covered?.terrain.over ?? 0) > COVER_MOST) fault(`${renderer} the terrain is drawn over the road's edge by the bridge: ${JSON.stringify(covered)}`);
      if (raised.refused || !after2?.onLand) fault(`${renderer} a raise by the bridge: ${JSON.stringify(out.bridge.thenRaised)}`);
      await shot('19e-raised-by-bridge');
    }
    console.log(`land: ${renderer} the bridge's undo and redo: ${JSON.stringify(out.bridge.undo ?? null)} · then a raise: ${JSON.stringify(out.bridge.thenRaised ?? null)}`);
  } else console.log(`land: ${renderer} no country road near the town for water to cross`);
  return out;
}

/**
 * The funds cut to $300, then a wide Raise held down with the pointer for two seconds beside `spot`:
 * the stroke stops before it costs more than the household has (the hint says so), it is sent and
 * paid, the funds don't go below nothing; then the funds given back.
 */
async function fundsRunOut(page, renderer, spot, shot) {
  const at = await page.evaluate(([x, z]) => window.__land.findFree(20, [x - 40, z]), spot);
  if (!at) return null;
  await aim(page, at, 90);
  const start = await funds(page);
  await page.evaluate((amount) => window.__addFunds(amount), 300 - start);
  await page.waitForTimeout(600);
  await page.getByRole('radio', { name: 'Raise' }).click();
  const xy = await page.evaluate(async ([x, z]) => window.__osw.project(x, (await window.__land.heightAt(x, z)), z), at);
  const undo = await page.evaluate(async () => (await window.__land.stats()).undo);
  await page.mouse.move(xy.x, xy.y);
  await page.mouse.down();
  for (let k = 0; k < 40; k++) {
    await page.mouse.move(xy.x + Math.cos(k / 4) * 20, xy.y + Math.sin(k / 4) * 12);
    await page.waitForTimeout(50);
  }
  await shot('15a-funds-running-out');
  await page.mouse.up();
  await page.waitForTimeout(1200);
  const left = await funds(page);
  const hint = await page.evaluate(() => document.querySelector('.palette .hint')?.textContent?.trim() ?? '');
  const strokes = (await page.evaluate(async () => (await window.__land.stats()).undo)) - undo;
  await page.evaluate((amount) => window.__addFunds(amount), start - left);
  await page.waitForTimeout(600);
  const out = { left, hint, strokes, refused: await page.evaluate(() => window.__land.refusal()) };
  console.log(`land: ${renderer} with $300: ${JSON.stringify(out)}`);
  if (!(left >= 0 && left < 300 && strokes === 1 && /Out of money/.test(hint))) fault(`${renderer} the stroke at the funds' end: ${JSON.stringify(out)}`);
  return out;
}

/**
 * The ends of the brush's size range in step 1: 120 m raise, smooth and lake strokes on free land
 * (their frames timed: the stamp budget is 8 ms), a 1 m raise dragged across (each sample it
 * crosses changed, nothing else), the palette at 1 m ("one point") and at 120 m set with the
 * slider's Home and End keys, and the 1 m cursor close up, a 2 m ring on its sample.
 */
async function sizeEnds(page, renderer, mound, shot, stroke) {
  const r = {};
  const wide = await page.evaluate(([x, z]) => window.__land.findFree(70, [x + 40, z - 160]), mound);
  if (wide) {
    await lookAt(page, wide[0], wide[1], 0.8);
    r.wide = {};
    for (const [tool, strength] of [['raise', 0.5], ['smooth', 1], ['lake', 0.5]]) {
      const res = await stroke(`${tool} 120 m`, tool, line([wide[0] - 30, wide[1] - 10], [wide[0] + 30, wide[1] + 10], 1.5), 60, strength);
      r.wide[tool] = { frames: spread(res.frames.slice(1)), stamps: spread(res.stamps) };
      // (Noted, not a fault: the time is mostly the land drawn again, and was over before the range changed.)
      if (r.wide[tool].stamps.p95 > 8) console.log(`land: ${renderer} a 120 m ${tool} stamps and redraws at ${r.wide[tool].stamps.p95} ms (p95), over the 8 ms budget`);
    }
    await settled(page);
    await shot('9e-120m-strokes');
  } else console.log(`land: ${renderer} no free land 140 m across for the 120 m strokes`);

  // A 1 m raise dragged 40 m on the slant: one sample at each grid point it crosses, side to side.
  const spot = await page.evaluate(([x, z]) => window.__land.findFree(24, [x + 60, z + 60]), mound);
  if (!spot) {
    fault(`${renderer} no free land for the 1 m stroke`);
    return r;
  }
  const [a, b] = [[spot[0] - 20.3, spot[1] - 10.6], [spot[0] + 19.7, spot[1] + 9.4]];
  const grid = (p) => [Math.round(p[0] / 2), Math.round(p[1] / 2)];
  const heights = (p) =>
    page.evaluate(async ([[i0, j0]]) => {
      const out = [];
      for (let j = j0 - 14; j <= j0 + 14; j++) for (let i = i0 - 24; i <= i0 + 24; i++) out.push((await window.__land.heightAt(i * 2, j * 2)));
      return out;
    }, [p]);
  const centre = grid(spot);
  const before = await heights(centre);
  const res = await stroke('raise 1 m', 'raise', line(a, b, 0.7), 0.5, 1);
  const after = await heights(centre);
  const changed = after.filter((h, k) => h !== before[k]).length;
  const [ga, gb] = [grid(a), grid(b)];
  const crossed = Math.abs(gb[0] - ga[0]) + Math.abs(gb[1] - ga[1]) + 1;
  r.point = { frames: spread(res.frames.slice(1)), stamps: spread(res.stamps), changed, crossed };
  console.log(`land: ${renderer} a 1 m raise across ${crossed} grid points changed ${changed} samples`);
  if (changed !== crossed) fault(`${renderer} a 1 m raise across ${crossed} grid points changed ${changed} samples`);

  // The palette at both ends of the shape slider, set from the keyboard.
  await page.getByRole('radio', { name: 'Raise' }).click();
  const slider = page.locator('.palette .slider input[type=range]').first();
  const palette = page.locator('.palette').first();
  const ends = {};
  for (const [key, name] of [['End', '120m'], ['Home', '1m']]) {
    await slider.focus();
    await page.keyboard.press(key);
    await page.waitForTimeout(200);
    ends[name] = await page.evaluate(() => document.querySelector('.palette .slider .value')?.textContent?.trim());
    const file = join(out, `${renderer}-palette-${name}.png`);
    const box = await palette.boundingBox();
    await page.screenshot({ path: file, clip: { x: box.x - 8, y: box.y - 8, width: box.width + 16, height: box.height + 16 } });
    console.log(`land: ${file}`);
  }
  r.palette = ends;
  if (ends['120m'] !== '120 m' || ends['1m'] !== 'one point') fault(`${renderer} the palette says ${JSON.stringify(ends)}`);

  // The 1 m cursor close up, beside the stroke, on the pointer off its sample.
  await lookAt(page, spot[0] + 0.7, spot[1] - 6.6, 30);
  const v = await page.evaluate(() => {
    const r = document.querySelector('.view').getBoundingClientRect();
    return { x: r.left + r.width * 0.5, y: r.top + r.height * 0.5 };
  });
  await page.mouse.move(v.x - 3, v.y + 2);
  await page.waitForTimeout(600);
  await shot('9f-cursor-1m');
  const file = join(out, `${renderer}-9g-cursor-1m-close.png`);
  await page.screenshot({ path: file, clip: { x: v.x - 360, y: v.y - 220, width: 720, height: 440 } });
  console.log(`land: ${file}`);
  return r;
}

/** A step's way on (`label`, a pattern) enabled: its world made and built. */
const enabled = (page, label) => page.waitForFunction((src) => [...document.querySelectorAll('button')].some((b) => new RegExp(src).test(b.textContent ?? '') && !b.disabled), label.source, { timeout: 120_000, polling: 100 });

try {
  for (const renderer of renderers) {
    const context = await benchContext(browser, { viewport: { width, height }, deviceScaleFactor: 1 });
    await context.addInitScript(seeded, seed);
    const page = await context.newPage();
    page.on('pageerror', (e) => fault(`${renderer} page error: ${e.message}`));
    page.on('console', (m) => m.type() === 'error' && console.warn(`  console: ${m.text().slice(0, 300)}`));
    const query = ['debug', flag('diag', null) ? `diag=${flag('diag', null)}` : '', renderer === 'webgl' ? 'renderer=webgl' : '', ...worldQuery].filter(Boolean).join('&');
    const thread = rs && flag('thread', 'worker') === 'main' ? 'thread=main' : '';
    await page.goto(rs ? `${base}/rs/?${[query, thread, `random=${seed}`, `opt=${encodeURIComponent(`http://localhost:${files.port}/`)}`].filter(Boolean).join('&')}` : `${base}/?${query}`);
    await page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
    await page.waitForTimeout(1500);
    await page.getByText('New game', { exact: true }).click();
    await enabled(page, /Lay out the streets/);
    await page.waitForTimeout(1500);
    const shot = async (name) => {
      const file = join(out, `${renderer}-${name}.png`);
      await page.screenshot({ path: file });
      // (The game camera's pose with it, in play: what a TS/RS pair is taken at.)
      const pose = await page.evaluate(() => (document.querySelector('.hud-root') ? window.__camera?.() : null)).catch(() => null);
      const at = pose?.target ? ` · alpha ${pose.alpha.toFixed(3)} beta ${pose.beta.toFixed(3)} radius ${pose.radius.toFixed(1)} target ${pose.target.map((v) => v.toFixed(1))}` : '';
      console.log(`land: ${file}${at}`);
    };
    await shot('1-world');
    const r = { strokes: {} };
    report[renderer] = r;
    let mound = null;
    let pond = null;

    if (!plain) {
    // Shape the land: surveyed behind a spinner, then drawn from the field.
    const t0 = Date.now();
    await page.getByRole('radio', { name: 'Shape the land' }).click();
    await page.waitForFunction(async () => {
      try {
        return !!(await window.__land?.stats());
      } catch {
        return false;
      }
    }, null, { timeout: 30_000, polling: 50 });
    const surveyed = Date.now() - t0;
    await settled(page);
    await page.waitForTimeout(2500);
    await shot('2-shape');
    r.surveyMs = surveyed;

    const stroke = async (name, ...a) => {
      // (The brush held 1/60 s between points on both clients, whatever their frames: the same land from the same strokes.)
      const res = await page.evaluate(([tool, points, radius, strength, height]) => window.__land.stroke(tool, points, radius, strength, height, 1 / 60), a);
      r.strokes[name] = { frames: spread(res.frames.slice(1)), stamps: spread(res.stamps), changed: res.changed, hint: res.hint, refused: res.refused };
      console.log(`land: ${renderer} ${name}: frames ${JSON.stringify(r.strokes[name].frames)} stamps ${JSON.stringify(r.strokes[name].stamps)}${res.hint ? ` · ${res.hint}` : ''}${res.refused ? ` · refused: ${res.refused}` : ''}`);
      if (!res.changed) fault(`${renderer} ${name} changed nothing`);
      return res;
    };

    // A mound on free land near the middle of the town's view: raised, then its top flattened (a plateau, the pond's
    // ground: on a dome the pond cut into its side).
    const view = await page.evaluate(() => {
      const v = document.querySelector('.view').getBoundingClientRect();
      return window.__land.pick(v.left + v.width * 0.5, v.top + v.height * 0.55);
    });
    mound = await page.evaluate(([x, z]) => window.__land.findFree(38, [x, z]), [view?.x ?? 0, view?.z ?? 0]);
    if (!mound) throw new Error('no free land for the mound');
    await lookAt(page, mound[0], mound[1], 2.2);
    await shot('3-before');
    const before = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), mound);
    // (The middle's height after each stroke: where the two clients part, if they do.)
    const steps = [];
    const middle = () => page.evaluate(([x, z]) => window.__land.heightAt(x, z), mound).then((h) => steps.push(+(h - before).toFixed(3)));
    for (let k = 0; k < 3; k++) {
      await stroke(`mound ${k + 1}`, 'raise', ring(mound[0], mound[1], 4, 40), 14, 0.3);
      await middle();
    }
    // (Flattened to the height at its middle, the stroke's first point: the land round the top brought up to it.)
    for (let k = 0; k < 2; k++) {
      await stroke(`plateau ${k + 1}`, 'flatten', [mound, ...ring(mound[0], mound[1], 5, 40)], 12, 1);
      await middle();
    }
    const top = await page.evaluate(([x, z]) => window.__land.heightAt(x, z), mound);
    // (How flat its top is: the spread of the heights 6 m out round it.)
    const rim = await page.evaluate(([x, z]) => Promise.all(Array.from({ length: 12 }, (_, k) => window.__land.heightAt(x + Math.cos((k / 12) * Math.PI * 2) * 6, z + Math.sin((k / 12) * Math.PI * 2) * 6))), mound);
    r.mound = { at: mound, before: +before.toFixed(3), steps, rose: +(top - before).toFixed(2), rim: +(Math.max(...rim) - Math.min(...rim)).toFixed(2), rimBelow: +(top - Math.min(...rim)).toFixed(2) };
    console.log(`land: ${renderer} the plateau: ${JSON.stringify(r.mound)}`);
    console.log(`land: ${renderer} the mound rose ${(top - before).toFixed(1)} m`);
    if (top - before < 2) fault(`${renderer} the mound rose only ${(top - before).toFixed(1)} m`);
    await settled(page);
    await shot('4-mound');

    // A pond on its top, at its own level, inside the plateau.
    pond = [...mound];
    await stroke('pond', 'lake', ring(pond[0], pond[1], 2, 12), 6, 0.4);
    const wet = await page.evaluate(([x, z]) => window.__land.wet(x, z), pond);
    if (!wet) fault(`${renderer} no pond on the mound`);
    await settled(page);
    await shot('5-pond');

    // A river down to the nearest water: from as far up the land towards the mound as a river can
    // start and still run down to it (no more than a few metres over the water, never rising on the way).
    const water = await page.evaluate(([x, z]) => window.__land.findWater([x, z]), pond);
    if (water) {
      // (The longest straight run in to some shore over free land that only falls on the way, from
      // the shores nearest the mound first.)
      const run = await page.evaluate(
        async ([mx, mz]) => {
          const L = window.__land;
          // (Points read many at once where the hook can, `__land.sample` on the Rust client, whose hooks answer from
          // its worker; else one by one: [height, wet, free] each.)
          const sample = (points) => (L.sample ? L.sample(points) : Promise.all(points.map(async ([x, z]) => [await L.heightAt(x, z), await L.wet(x, z), await L.free(x, z)])));
          const { cols, rows } = await L.stats();
          const grid = [];
          for (let z = 4; z < rows * 2; z += 12) for (let x = 4; x < cols * 2; x += 12) grid.push([x, z]);
          const seen = new Map((await sample(grid)).map((s, k) => [`${grid[k][0]},${grid[k][1]}`, s[1]]));
          const wet = (x, z) => seen.get(`${x},${z}`) ?? false;
          const shores = grid.filter(([x, z]) => wet(x, z) && [[12, 0], [-12, 0], [0, 12], [0, -12]].some(([dx, dz]) => !wet(x + dx, z + dz)));
          shores.sort((a, b) => Math.hypot(a[0] - mx, a[1] - mz) - Math.hypot(b[0] - mx, b[1] - mz));
          for (const [wx, wz] of shores.slice(0, 60)) {
            const low = await L.heightAt(wx, wz);
            const rays = [];
            for (let a = 0; a < 24; a++) for (let s = 4; s <= 160; s += 4) rays.push([wx + Math.cos((a / 24) * Math.PI * 2) * s, wz + Math.sin((a / 24) * Math.PI * 2) * s]);
            const at = await sample(rays);
            let best = null;
            let longest = 0;
            for (let a = 0; a < 24; a++) {
              let last = null;
              let top = -Infinity;
              for (let s = 4, k = a * 40; s <= 160; s += 4, k++) {
                const [x, z] = rays[k];
                const [h, isWet, free] = at[k];
                if (isWet) continue;
                // (Out from the water the land only rises: in to it, the river only falls.)
                if (free < 0.6 || h - low > 5 || h < top - 0.3) break;
                top = Math.max(top, h);
                last = [x, z, s];
              }
              if (last && last[2] > longest) [best, longest] = [[last[0], last[1]], last[2]];
            }
            if (longest >= 40) return { from: best, to: [wx, wz] };
          }
          return null;
        },
        pond,
      );
      const from = run?.from;
      if (run) water.splice(0, 2, ...run.to);
      if (from) {
        await lookAt(page, (from[0] + water[0]) / 2, (from[1] + water[1]) / 2, 1);
        await shot('6-before-river');
        const res = await stroke('river', 'river', line(from, water, 3), 7, 0.5);
        r.river = { from, to: water, length: Math.round(Math.hypot(water[0] - from[0], water[1] - from[1])), hint: res.hint };
        await settled(page);
        await shot('6-river');
      } else console.log(`land: ${renderer} no way down to the water for a river`);
    } else console.log(`land: ${renderer} no water to run a river to`);

    // Woods painted on open land near the mound, then a strip cleared through them.
    const woods = await page.evaluate(([x, z]) => window.__land.findFree(30, [x + 80, z + 20]), mound);
    if (woods) {
      await lookAt(page, woods[0], woods[1], 1);
      await stroke('woods', 'woods', line([woods[0] - 22, woods[1]], [woods[0] + 22, woods[1]], 2), 24, 1);
      await settled(page);
      await page.waitForTimeout(1500);
      await shot('7-woods');
      await stroke('clear', 'clear', line([woods[0], woods[1] - 26], [woods[0], woods[1] + 26], 2), 12, 1);
      await settled(page);
      await page.waitForTimeout(1500);
      await shot('8-cleared');
    }

    // A peak away from the town.
    const peak = await page.evaluate(([x, z]) => window.__land.findFree(80, [x - 160, z - 120]), mound);
    if (peak) {
      await lookAt(page, peak[0], peak[1], 0.6);
      await stroke('peak', 'peak', [peak, [peak[0] + 1, peak[1]]], 80, 0.5, 45);
      await settled(page);
      await page.waitForTimeout(1500);
      await shot('9-peak');
    }

    // By hand: the cursor over the land, then a range dragged out with the pointer (its ghost
    // while dragging), let go, and taken back with the palette's Undo.
    await lookAt(page, mound[0], mound[1], 1);
    const v = await page.evaluate(() => {
      const r = document.querySelector('.view').getBoundingClientRect();
      return { x: r.left + r.width * 0.5, y: r.top + r.height * 0.5, w: r.width, h: r.height };
    });
    await page.getByRole('radio', { name: 'Range' }).click();
    await page.mouse.move(v.x - v.w * 0.2, v.y + v.h * 0.1);
    await page.waitForTimeout(500);
    await shot('9a-cursor');
    const undoBefore = await page.evaluate(async () => (await window.__land.stats()).undo);
    await page.mouse.down();
    for (let k = 1; k <= 30; k++) {
      await page.mouse.move(v.x - v.w * 0.2 + k * v.w * 0.012, v.y + v.h * 0.1 - k * v.h * 0.006);
      await page.waitForTimeout(16);
    }
    await page.waitForTimeout(300);
    const ghost = await page.evaluate(() => document.querySelector('svg.ghost path')?.getAttribute('d')?.length ?? 0);
    await shot('9b-range-ghost');
    if (!ghost) fault(`${renderer} no ghost while dragging a range`);
    await page.mouse.up();
    await settled(page);
    await page.waitForTimeout(1200);
    await shot('9c-range');
    const undoAfter = await page.evaluate(async () => (await window.__land.stats()).undo);
    if (undoAfter !== undoBefore + 1) fault(`${renderer} the dragged range made ${undoAfter - undoBefore} strokes`);
    await page.getByRole('button', { name: 'Undo' }).click();
    await settled(page);
    if ((await page.evaluate(async () => (await window.__land.stats()).undo)) !== undoBefore) fault(`${renderer} Undo didn't take the range back`);
    // The camera by hand: a right-drag turns it, a middle-drag pans it.
    const pick = () => page.evaluate(([x, y]) => window.__land.pick(x, y), [v.x, v.y]);
    const p0 = await pick();
    await page.mouse.move(v.x, v.y);
    await page.mouse.down({ button: 'middle' });
    await page.mouse.move(v.x + 200, v.y + 60, { steps: 10 });
    await page.mouse.up({ button: 'middle' });
    await page.waitForTimeout(1500);
    const p1 = await pick();
    r.panned = p0 && p1 ? Math.round(Math.hypot(p1.x - p0.x, p1.z - p0.z)) : null;
    if (!r.panned) fault(`${renderer} a middle-drag didn't pan (${JSON.stringify([p0, p1])})`);
    await page.mouse.down({ button: 'right' });
    await page.mouse.move(v.x + 300, v.y + 60, { steps: 10 });
    await page.mouse.up({ button: 'right' });
    await page.waitForTimeout(1500);
    await shot('9d-turned');

    // The ends of the size range (last in step 1: it leaves the camera close in).
    r.sizes = await sizeEnds(page, renderer, mound, shot, stroke);
    const stats = await page.evaluate(() => window.__land.stats());
    r.stats = stats;
    console.log(`land: ${renderer} stats ${JSON.stringify(stats)} · panned ${r.panned} m`);
    }

    if (!has('no-play')) {
      await page.getByRole('button', { name: /Lay out the streets/ }).click();
      await enabled(page, /Build the town/);
      await page.waitForTimeout(1500);
      await shot('10-step2');
      await page.getByRole('button', { name: /Build the town/ }).click();
      await enabled(page, /Choose a household/);
      await page.waitForTimeout(1500);
      await shot('11-step3');
      await page.getByRole('button', { name: /Choose a household/ }).click();
      // Step 4's cards (their portraits drawn), a household's Play, then step 5's Move in (as gameplay.mjs goes).
      await page.waitForFunction(() => {
        const faces = [...document.querySelectorAll('.offer .face')];
        return faces.length > 0 && faces.every((f) => f.querySelector('img'));
      }, null, { timeout: 180_000, polling: 100 });
      if (mode === 'creative') await page.getByRole('radio', { name: 'Creative' }).click();
      await page.waitForTimeout(1500);
      await shot('10-step3');
      await page.locator('.offer .card[data-home] .go').first().click();
      await page.waitForFunction(() => !!document.querySelector('.btn.move-in:not(:disabled)'), null, { timeout: 180_000, polling: 100 });
      await page.waitForTimeout(500);
      await page.locator('.btn.move-in').click();
      const asked = () => [...document.querySelectorAll('button')].some((b) => b.textContent?.trim() === 'Move in anyway');
      await page.waitForFunction(`(${asked})() || (!!document.querySelector('.hud-root') && !document.querySelector('.loading'))`, null, { timeout: 180_000, polling: 100 });
      if (await page.evaluate(asked)) await page.getByRole('button', { name: 'Move in anyway' }).click();
      await inGame(page);
      await page.evaluate((h) => window.__bench?.hour(h), HOUR);
      await page.waitForTimeout(4000);
      // (Arrived, then held at the same yaw on both clients: the camera watching on its own turns it by the clock.)
      await cameraStill(page);
      await page.evaluate((alpha) => window.__camera({ alpha }), AIM_ALPHA);
      await page.waitForTimeout(1500);
      await shot('11-play');
      // (Moved in: the game's street on the landscape's surface, the one the menus' town was drawn on taken on.)
      r.streetMovedIn = await streetOnLand(page);
      console.log(`land: ${renderer} the street after Move in: ${JSON.stringify(r.streetMovedIn)}`);
      streetFault(renderer, 'after Move in', r.streetMovedIn);
      r.play = await play(page, renderer, pond, shot);
    }
    await context.close();
  }
} finally {
  writeFileSync(join(out, 'land.json'), JSON.stringify(report, null, 2));
  await browser.close();
  stop();
  files?.stop();
}
console.log(`land: ${faults ? `${faults} faults` : 'no faults'} · ${out}`);
process.exit(faults ? 1 : 0);
