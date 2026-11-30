#!/usr/bin/env bun
/**
 * Checks G-12 in Chromium on the Rust client (RUST-PLAN.md 8.3): the director, walk mode, the bubbles and Build
 * mode's room tags over the village save.
 *
 * 1. `/rs/?lot=1` (the game at once): left alone, the director takes the camera (a shot); any key gives it back.
 *    Walk mode as the first of the household: W held steers them (they move), a drag looks round (the picture
 *    turns), Escape leaves it. Build mode's Home tab tints the rooms' floors and tags them. Time runs on until a
 *    resident has a bubble over them.
 * 2. `/rs/` (the menu, U-06's screens): the village save imported and continued; the bubbles drawn by the interface
 *    over the game, and the room tags in Build mode's Home tab (pictures with `--out`).
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-overlays.mjs [--port 5633] [--url http://…] [--out <dir>] [--headed]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). Prints a line a check and the counts (`__gameStats().session`);
 * exits non-zero when a check fails.
 */

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = flag('out', join(ROOT, 'bench-results', `rs-overlays-${Date.now()}`));
mkdirSync(out, { recursive: true });
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5633')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const ok = (name, pass, got) => {
  if (!pass) failed++;
  console.log(`${pass ? 'ok  ' : 'FAIL'} ${name}${pass ? '' : `: ${JSON.stringify(got)?.slice(0, 700)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
let page = await context.newPage();
const logs = [];
const listen = () => {
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
};
listen();
const shot = async (name) => {
  const file = join(out, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(`     ${file}`);
  return readFileSync(file);
};
const stats = () => page.evaluate(async () => (await window.__gameStats()).session);
const session = () => page.evaluate(() => window.__osw.session());
const call = (name, ...a) => page.evaluate(([name, a]) => window.__controls[name](...a), [name, a]);
/** Until `test(stats)` holds (polled). */
async function until(test, ms = 20_000) {
  let s = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    s = await stats().catch(() => null);
    if (s && test(s)) return s;
    await wait(100);
  }
  return s;
}
const differ = (a, b) => a.length !== b.length || !a.equals(b);

await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}

// ---- 1. The game at once ----
await page.goto(`${server.url}/rs/?lot=1`);
let s = await until((s) => s?.revealed === true, 120_000);
ok('the village save is shown', s?.revealed === true, logs.slice(-10));
// Left alone (no input since the reveal), the director takes the camera.
s = await until((s) => s.watching && s.shots > 0, 15_000);
ok(`left alone, the director watches (${s.shots} shots)`, s.watching && s.shots > 0, s);
await wait(2500);
await shot('1-director');
await page.keyboard.press('Shift');
s = await until((s) => !s.watching, 5000);
ok('a key gives the camera back', !s.watching, s);

// Walk mode, as one of the household who is drawn (the lot view draws the ground storey: S-01, R-21): time runs
// until one is.
let me = null;
await call('setSpeed', 3);
for (const end = Date.now() + 120_000; me === null && Date.now() < end; await wait(250)) {
  for (const r of await page.evaluate(() => window.__osw.sims())) {
    if (r.away || !(await page.evaluate((id) => window.__osw.simScreen(id), r.id))) continue;
    await call('enterWalk', r.id);
    if ((await stats()).walking === r.id) {
      me = r.id;
      break;
    }
  }
}
const pos = async () => (await page.evaluate(() => window.__osw.sims())).find((r) => r.id === me)?.pos;
s = await until((s) => s.walking === me && s.walkViews === 1);
ok(`walk mode as resident ${me}: the camera in their head`, me !== null && s.walking === me && s.walkViews === 1, s);
await wait(800);
const eyes = await shot('2-walk');
const from = await pos();
const steers0 = s.steers;
await page.keyboard.down('w');
await wait(1500);
await page.keyboard.up('w');
await wait(500);
s = await stats();
const to = await pos();
ok(`W held steers them ahead (${s.steers - steers0} steers, ${JSON.stringify(from)} → ${JSON.stringify(to)})`, s.steers - steers0 >= 3 && JSON.stringify(from) !== JSON.stringify(to), [s.steers, from, to]);
await page.mouse.move(640, 400);
await page.mouse.down();
await page.mouse.move(840, 380, { steps: 8 });
await page.mouse.up();
await wait(600);
const turned = await shot('2-walk-turned');
ok('a drag looks round (the picture turns)', differ(eyes, turned), null);
await page.keyboard.press('Escape');
s = await until((s) => s.walking === null && s.walkViews === 2);
ok('Escape leaves walk mode', s.walking === null && s.walkViews === 2, s);

// Build mode's Home tab: the rooms tinted and tagged.
await call('setMode', 'build');
await call('setBuildTab', 'home');
s = await until((s) => s.overlays.roomTiles > 0 && s.overlays.roomTags > 0);
ok(`the Home tab tints ${s.overlays.roomTiles} floor tiles and tags ${s.overlays.roomTags} rooms (${s.overlays.roomTagsShown} on screen)`, s.overlays.roomTiles > 0 && s.overlays.roomTags > 0, s.overlays);
await wait(800);
await shot('3-rooms');
await call('setMode', 'live');
s = await until((s) => s.overlays.roomTiles === 0);
ok('back in Live the tint and the tags go', s.overlays.roomTiles === 0 && s.overlays.roomTags === 0, s.overlays);

// Time runs on until a bubble shows.
await call('setSpeed', 3);
s = await until((s) => s.overlays.bubbles > 0, 90_000);
ok(`a bubble shows over a resident (${JSON.stringify(s.overlays.bubbleKeys)})`, s.overlays.bubbles > 0, s.overlays);
const fr = s.frameMs;
console.log(`     the session's share of a frame (with the director, walk mode and the overlays): ${fr.mean.toFixed(4)} ms mean, ${fr.most.toFixed(3)} ms at most`);

// ---- 2. Drawn by the interface, over the game from the menu's Continue ----
const village = gunzipSync(readFileSync(join(ROOT, 'web/public/bench/village.json.gz'))).toString('utf8');
const saveFile = join(out, 'village-save.json');
writeFileSync(saveFile, JSON.stringify({ kind: 'idyll-lives-save', format: 1, name: 'Village', household: 'Novak', members: [], day: 1, minute: 600, savedAt: Date.now(), data: village }));
await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}
// (At 2160p, as GATE-2's pass 14 budget is: 1920 × 1080 CSS px at a ratio of 2; `measure=1` keeps the passes' times.)
await context.close();
context = await browser.newContext({ viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 2 });
page = await context.newPage();
listen();
await page.goto(`${server.url}/rs/?measure=1`);
await page.getByRole('button', { name: 'Load game' }).waitFor({ timeout: 120_000 });
await page.getByRole('button', { name: 'Load game' }).click();
const chooser = page.waitForEvent('filechooser', { timeout: 20_000 });
await page.getByRole('button', { name: 'Import a save…' }).click();
await (await chooser).setFiles(saveFile);
await page.waitForFunction(() => (window.__shell?.saves ?? 0) >= 1, null, { timeout: 60_000, polling: 100 });
await page.keyboard.press('Escape');
await page.locator('button.continue').click();
await page.waitForFunction(() => window.__shell?.screen === 'Game', null, { timeout: 180_000, polling: 100 });
s = await until((s) => s?.revealed === true, 30_000);
await call('setSpeed', 3);
s = await until((s) => s.overlays.bubblesOnScreen > 0, 120_000);
await call('setSpeed', 0);
await wait(1200);
ok(`over the continued game a bubble shows on screen (${JSON.stringify(s.overlays.bubbleKeys)})`, s.overlays.bubblesOnScreen > 0, s.overlays);
await shot('4-bubbles');
{
  const [x, y] = s.overlays.bubbleAt;
  const clip = { x: Math.max(0, x - 150), y: Math.max(0, y - 120), width: 300, height: 200 };
  const file = join(out, '4-bubble-close.png');
  await page.screenshot({ path: file, clip });
  console.log(`     ${file}`);
}
await call('setMode', 'build');
await call('setBuildTab', 'home');
s = await until((s) => s.overlays.roomTagsShown > 0);
await wait(1200);
ok(`and the room tags in the Home tab (${s.overlays.roomTagsShown} on screen)`, s.overlays.roomTagsShown > 0, s.overlays);
await shot('4-room-tags');
// Pass 14's cost with the tags (and any bubbles) over the game, and without them (Live, paused): each over six
// seconds from a fresh measure (F3 twice starts one).
const measure = async (label) => {
  await page.keyboard.press('F3');
  await wait(300);
  await page.keyboard.press('F3');
  await wait(6600);
  const m = await page.evaluate(() => window.__shell?.measure ?? null);
  const gpu = Object.fromEntries((m?.gpu ?? []).map((p) => [p.name, p.own]));
  const o = (await stats()).overlays;
  console.log(`     ${label}: pass 14 (present) ${(gpu.present ?? NaN).toFixed(3)} ms, ${m?.quads} quads, build ${m?.build?.toFixed(3)} layout ${m?.layout?.toFixed(3)} paint ${m?.paint?.toFixed(3)} ms a build, ${m?.built} builds in ${m?.secs?.toFixed(1)} s (${o.roomTagsShown} tags, ${o.bubblesOnScreen} bubbles on screen)`);
};
await measure('the room tags over the game');
await call('setMode', 'live');
await call('setSpeed', 0);
await measure('without them');

const errors = logs.filter((l) => /pageerror|panicked|validation/i.test(l));
ok('no errors', errors.length === 0, errors.slice(0, 5));
await browser.close();
server.stop();
process.exit(failed ? 1 : 0);
