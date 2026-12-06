#!/usr/bin/env bun
/**
 * Checks the Rust client's Build mode (RUST-PLAN.md G-11) in Chromium on the village save (`/rs/?lot=1`), driven by
 * real pointer moves, presses and clicks on the picture (the tools and things in hand chosen through `__controls`,
 * as the catalog and the tool panel will): a thing bought where its ghost stands, one picked up and moved, walls
 * dragged, a room, a door and a window, the window widened by its arrow, a wall face painted, floor tiles laid, a
 * staircase in hand and the house's own picked up, a garage built and taken down, the porch taken down and built
 * again, the eyedropper, undo. Each checked in what the simulation sent back (`__osw`, `__world`); the previews
 * in `__osw.buildPreview` and in pictures (`--out`). WebGPU validation errors fail it.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-buildmode.mjs [--port 5611] [--url http://…] [--out <dir>] [--headed]
 *   --gpu   instead: the GPU's time per pass (`?gpustats`) over 3 s each in Live, in Build mode with a chair in hand, and
 *           with a wall run held mid-drag (its real geometry on the lot), the camera still
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). Exits non-zero when a check fails.
 */

import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = flag('out', null);
if (out) mkdirSync(out, { recursive: true });
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5611')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const ok = (name, pass, got) => {
  if (!pass) failed++;
  console.log(`${pass ? 'ok  ' : 'FAIL'} ${name}${pass ? '' : `: ${JSON.stringify(got)?.slice(0, 700)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const shot = (name) => (out ? page.screenshot({ path: join(out, `${name}.png`) }) : null);
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });
const build = () => hook('__osw.build');
const preview = () => hook('__osw.buildPreview');
const lot = () => hook('__osw.lot');
const objects = () => hook('__osw.objects');
/** Until `test()` holds (polled). */
async function until(test, ms = 8000) {
  let v = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    v = await test().catch(() => null);
    if (v) return v;
    await wait(100);
  }
  return v;
}
/** Where a point of the lot (x, z tiles; y m) is on the canvas. */
const at = (x, z, y = 0) => hook('__osw.project', x, y, z);
async function move(x, z, y = 0) {
  const p = await at(x, z, y);
  await page.mouse.move(p.x, p.y);
  await wait(120);
  return p;
}
async function click(x, z, y = 0) {
  await move(x, z, y);
  await page.mouse.down();
  await page.mouse.up();
  await wait(150);
}
/** A press at one point, a drag to the other in steps, the release there. */
async function drag([x0, z0, y0 = 0], [x1, z1, y1 = 0], picture) {
  await move(x0, z0, y0);
  await page.mouse.down();
  for (let k = 1; k <= 6; k++) await move(x0 + ((x1 - x0) * k) / 6, z0 + ((z1 - z0) * k) / 6, y0 + ((y1 - y0) * k) / 6);
  if (picture) await shot(picture);
  const shown = await preview();
  await page.mouse.up();
  await wait(150);
  return shown;
}

await page.goto(`${server.url}/menu/still.jpg`);
const cdp = await context.newCDPSession(page);
await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
await cdp.detach();
const gpu = args.includes('--gpu');
await page.goto(`${server.url}/rs/?lot=1&state=review-stage${gpu ? '&gpustats' : ''}`);
const opened = await until(() => page.evaluate(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true), 120_000);
ok('the review stage opens', !!opened, logs.slice(-12).map((l) => l.slice(0, 160)));
if (!opened) process.exit(1);
await wait(1500);
// The review stage (README: States for checks): an empty 32 × 32 home lot, a room (4, 6) to (16, 18) with a door at
// x 5 in its front wall, a garden behind it and beside it (x 18 to 31). Build mode's Furnish tab, the ground storey.
await hook('__controls.setSpeed', 0);
await hook('__controls.setMode', 'build');
await hook('__controls.setStorey', 0);
await hook('__controls.setWallMode', 'down');
const look = async (x, z) => {
  await hook('__controls.lookAt', x, z);
  await wait(1800);
};
await look(10, 12);
if (gpu) {
  /** Each pass's mean GPU time over `ms` (from the running sums `__gameStats().gpuPasses` keeps). */
  const sums = async () => Object.fromEntries((await page.evaluate(async () => (await window.__gameStats()).gpuPasses)).map((p) => [p.name, [p.ms * p.count * p.frames, p.count * p.frames, p.frames]]));
  const window_ = async (what, ms = 3000) => {
    const a = await sums();
    await wait(ms);
    const z = await sums();
    const rows = Object.keys(z).map((k) => {
      const [s0, n0, f0] = a[k] ?? [0, 0, 0];
      const [s1, n1, f1] = z[k];
      return [k, n1 > n0 ? (s1 - s0) / (n1 - n0) : null, f1 - f0];
    });
    const total = rows.reduce((t, r) => t + (r[1] ?? 0), 0);
    console.log(`${what}: ${total.toFixed(3)} ms a frame; ${rows.filter((r) => r[1] !== null).map((r) => `${r[0]} ${r[1].toFixed(3)}`).join(', ')}`);
  };
  await hook('__controls.setMode', 'live');
  await hook('__controls.setSpeed', 1);
  await window_('Live');
  await hook('__controls.setMode', 'build');
  await hook('__controls.startPlacing', 'diningChair');
  await move(10.5, 12.5);
  await window_('Build, a chair in hand');
  await hook('__controls.setBuildTool', 'wall');
  await move(6, 14);
  await page.mouse.down();
  await move(9, 14);
  await window_('Build, a wall run held');
  await page.mouse.up();
  await browser.close();
  server.stop();
  process.exit(0);
}
let b = await build();
ok('Build mode opens on the home, its grid shown', b.mode === 'build' && b.tab === 'furnish' && (await preview()).grid, b);
const funds = async () => (await hook('__osw.structure')).funds;
const funds0 = await funds();
const home = (await hook('__osw.home')).plot ?? 0;

// ---- Buy: a chair where its ghost stands ----
await hook('__controls.startPlacing', 'diningChair');
await move(10.5, 12.5);
let p = await until(async () => ((await preview()).ghost ? preview() : null));
ok('a chair in hand: its ghost under the pointer, where it fits', p?.ghost?.valid === true && p.ghost.x === 10 && p.ghost.z === 12, p);
await shot('buy-ghost');
await click(10.5, 12.5);
const chair = await until(async () => (await objects()).find((o) => o.def === 'diningChair' && o.x === 10 && o.z === 12));
ok('a click buys it there; the money goes', !!chair && (await funds()) < funds0, chair);
await page.keyboard.press('Escape');
await wait(1500);
await shot('bought');

// ---- Move: the chair picked up and put down elsewhere ----
await click(10.5, 12.5, 0.4);
b = await build();
ok('a click on the chair picks it up (hidden where it stood)', b.placing?.objectId === chair?.id && (await hook('__osw.held')) === chair?.id, b.placing);
await move(12.5, 13.5);
p = await preview();
ok('its ghost follows the pointer', p.ghost?.model?.includes('diningChair') && p.ghost.valid, p);
await shot('move-ghost');
await click(12.5, 13.5);
const moved = await until(async () => (await objects()).find((o) => o.id === chair?.id && o.x === 12 && o.z === 13));
ok('a click puts it down there', !!moved, (await objects()).find((o) => o.id === chair?.id));
await page.keyboard.press('Escape');

// ---- The garage beside the room: built, then taken down ----
await look(24, 25);
await hook('__controls.setBuildTool', 'garage');
await move(24.5, 25.5);
p = await until(async () => ((await preview()).garage !== null ? preview() : null));
await shot('garage-preview');
ok('the Garage tool shows one under the pointer, where it fits', p?.garage === true, [p, await build()]);
await click(24.5, 25.5);
const garage = await until(async () => ((await lot()).garages ?? []).find((g) => g.plot === home));
ok('a click builds it', !!garage, (await lot()).garages);
await wait(1500);
await shot('garage');
await click(24.5, 25.5);
const gone = await until(async () => !((await lot()).garages ?? []).some((g) => g.plot === home));
ok('a click on it takes it down', !!gone, (await lot()).garages);

// ---- Walls: a run dragged in the garden, a room beside the house, a door and a window in it ----
await look(12, 22);
await hook('__controls.setBuildTool', 'wall');
let shown = await drag([6, 22], [9, 22], 'wall-drag');
ok('a drag previews the run (3 edges, it can go)', shown.edges === 3 && shown.edgesValid && shown.leftDrag === false, shown);
let walls = await until(async () => {
  const w = (await lot()).walls;
  return ['h:6:22', 'h:7:22', 'h:8:22'].every((k) => w.includes(k)) ? w : null;
});
ok('the release builds the wall', !!walls, logs.filter((l) => l.includes('sim:')).slice(-2));
ok('the camera turns with the left button again', (await preview()).leftDrag === true);
await wait(1500);
await shot('wall');
await look(21, 10);
await hook('__controls.setBuildTool', 'room');
shown = await drag([19, 8], [22, 11.2], 'room-drag');
ok('the Room tool previews its walls', shown.edges === 12, shown);
walls = await until(async () => {
  const w = (await lot()).walls;
  return ['h:19:8', 'h:21:11', 'v:19:8', 'v:22:10'].every((k) => w.includes(k)) ? w : null;
});
ok('and builds them', !!walls, logs.filter((l) => l.includes('sim:')).slice(-2));
await hook('__controls.setBuildTool', 'door');
await move(20.5, 8.05);
p = await preview();
ok('the Door tool previews a door in the wall', p.edges === 1 && p.edgesValid, p);
await click(20.5, 8.05);
const door = await until(async () => (await hook('__osw.openings')).find((o) => o.kind === 'door' && o.axis === 'h' && o.x === 20 && o.z === 8));
ok('a click puts it in', !!door, logs.filter((l) => l.includes('sim:')).slice(-2));
await hook('__controls.setBuildTool', 'window');
await click(19.5, 11.05);
const win = await until(async () => (await hook('__osw.openings')).find((o) => o.kind === 'window' && o.axis === 'h' && o.x === 19 && o.z === 11));
ok('the Window tool puts a window in', !!win, logs.filter((l) => l.includes('sim:')).slice(-2));
await wait(1500);
await shot('door-window');

// ---- Resize: the window picked, widened by its arrow ----
await click(19.5, 11.05);
p = await until(async () => ((await preview()).handles ? preview() : null));
ok('a press on the window picks it: its arrows', p?.handles?.length === 4, p);
await shot('window-handles');
const plus = p?.handles?.find((h) => h.id === 'a+');
if (plus) {
  shown = await drag([plus.x, plus.z, plus.y], [plus.x + 0.9, plus.z, plus.y], 'window-resize');
  ok('dragging its end arrow previews it wider', shown.edges === 2, shown);
  const wide = await until(async () => (await hook('__osw.openings')).find((o) => o.kind === 'window' && o.x === 20 && o.z === 11));
  ok('the release makes it two tiles wide', !!wide, logs.filter((l) => l.includes('sim:')).slice(-2));
}

// ---- Paint and floors in the review room ----
await look(9, 14);
await hook('__controls.setBuildTool', 'paint');
await hook('__osw.setBuildLook', { cover: 10 });
shown = await drag([6.5, 17.8], [9.5, 17.8], 'paint-drag');
ok('a drag along the back wall previews its faces', shown.paint >= 3, shown);
const painted = await until(async () => (await hook('__osw.wallLooks')).find((w) => w.x === 7 && w.z === 18 && w.faces?.[0] === 10));
ok('the release paints them', !!painted, await hook('__osw.wallLooks'));
await hook('__controls.setBuildTool', 'floor');
await hook('__osw.setBuildLook', { floor: 3 });
shown = await drag([6.5, 8.5], [7.5, 9.5], 'floor-drag');
ok('a drag in the room previews 4 tiles', shown.floor === 4, shown);
const floors = await until(async () => {
  const f = await hook('__osw.floors');
  return f.filter(([x, z, c]) => x >= 6 && x <= 7 && z >= 8 && z <= 9 && c === 3).length === 4 ? f : null;
});
ok('the release lays them', !!floors);
await wait(1500);
await shot('painted');

// ---- Stairs: a staircase built, then picked up and put back with Escape ----
await hook('__controls.setBuildTool', 'stairs');
await click(6.5, 12.5);
b = await build();
ok('the Stairs tool takes a staircase in hand', b.placing?.def && b.placing.objectId === null && (await preview()).ghost, b.placing);
await move(6.5, 12.5);
await click(6.5, 12.5);
const stairs = await until(async () => (await objects()).find((o) => o.def === b.placing?.def));
ok('a click builds it', !!stairs, logs.filter((l) => l.includes('sim:')).slice(-2));
await page.keyboard.press('Escape');
if (stairs) {
  await wait(1500);
  await click(stairs.x + 0.5, stairs.z + 1, 0.5);
  b = await build();
  ok('a click on the stairs picks them up', b.placing?.objectId === stairs.id, b.placing);
  await page.keyboard.press('Escape');
}

// ---- Porch over the front door, then taken down ----
await look(6, 5);
await hook('__controls.setBuildTool', 'porch');
await hook('__controls.setPorchMode', 'door');
await move(5.5, 5.95);
p = await preview();
ok('over the front door the Porch tool shows a porch', p.porch === true, [p, await build()]);
await shot('porch-preview');
await click(5.5, 5.95);
const porch = await until(async () => ((await lot()).porches ?? []).find((q) => q.plot === home));
ok('a click builds it', !!porch, logs.filter((l) => l.includes('sim:')).slice(-2));
await wait(1500);
await shot('porch');
await click(5.5, 4.5);
const porchGone = await until(async () => !((await lot()).porches ?? []).some((q) => q.plot === home));
ok('a click on it takes it down', !!porchGone, (await lot()).porches);

// ---- The eyedropper; undo ----
await look(9, 14);
await hook('__controls.setBuildTool', 'wall');
await page.keyboard.press('e');
await move(7.5, 17.85);
b = await build();
ok(`the eyedropper says what it would pick up (${b.hint})`, b.eyedropper && !!b.hint, b);
await click(7.5, 17.85);
b = await build();
ok('a click picks the painted wall\'s covering', b.look.cover === 10 && !b.eyedropper, b);
const steps = await hook('__osw.steps');
await hook('__controls.undo');
const undone = await until(async () => (await hook('__osw.steps')).undo < steps.undo && ((await lot()).porches ?? []).some((q) => q.plot === home));
ok('undo takes the last edit back (the porch is there again)', !!undone, await hook('__osw.steps'));

console.log('sim said:', logs.filter((l) => l.includes('sim:')).slice(0, 12).join(' | '));
console.log('storey at the end:', (await hook('__osw.session')).storey);
const gpuErrors = logs.filter((l) => /validation|GPUValidationError|wgpu error|pageerror/i.test(l));
ok('no WebGPU validation error, no page error', gpuErrors.length === 0, gpuErrors.slice(0, 5));
const stats = await page.evaluate(async () => (await window.__gameStats()).session);
console.log(`session frame: mean ${stats.frameMs.mean.toFixed(4)} ms, most ${stats.frameMs.most.toFixed(2)} ms; previews put on the lot ${stats.buildShows.count} times, mean ${stats.buildShows.mean.toFixed(3)} ms, most ${stats.buildShows.most.toFixed(2)} ms`);
await browser.close();
server.stop();
process.exit(failed ? 1 : 0);
