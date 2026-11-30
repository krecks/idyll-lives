#!/usr/bin/env bun
/**
 * The Graphics and Shading settings on the Rust client without a reload (FIX-P3-B), as the TS applies them: Shading at
 * once over the game, Graphics (`RESTART_KEYS`) the next time a game is loaded, in the same page.
 *
 * 1. A save the TS client wrote, continued on `/rs/` (Medium, the default).
 * 2. A baseline Load of the same preset: the time from Load to the game up, the client's long frames in it.
 * 3. Shading changed over the game: the picture changes at once (time held, against two shots with nothing changed).
 * 4. Graphics Low (`--to high`: High) over the game: the notice, nothing changed in the game (`__gameStats().preset`);
 *    Load: the game up on it, the new pipeline set's times (the client's log), the time to the game up and the long
 *    frames, as in 2.
 * 5. Back to Medium by the main menu's Settings and Continue: on Medium again.
 * 6. That preset again, the page reloaded and continued: at the switched page's pose, time held, the same draws and
 *    the same picture (but for the minutes between).
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-graphics.mjs [--to low|high] [--port 5587] [--thread main] [--out <dir>] [--headed]
 *
 * Needs Playwright (`PLAYWRIGHT`) and `cargo assets`' output (web/.assets/out), as rs-fit.mjs. Exits non-zero when a
 * check fails.
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const thread = flag('thread', 'worker');
/** The preset switched to: `--to low` (the default) or `--to high`. */
const to = flag('to', 'low');
const To = to[0].toUpperCase() + to.slice(1);
const shots = flag('out', join(ROOT, 'bench-results/rs-graphics'));
mkdirSync(shots, { recursive: true });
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5587')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });
const PAGE = `${server.url}/rs/?${query}`;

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
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });
const shell = () => page.evaluate(() => window.__shell ?? null);
const session = () => hook('__osw.session');
const preset = async () => (await page.evaluate(() => window.__gameStats())).preset;
const longFrames = async () => (await hook('__perfReport')).longTasks.map((t) => Math.round(t.ms));
const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('open-sims-wasm.settings') ?? '{}'));
async function until(test, ms = 10_000) {
  let v = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    v = await test().catch(() => null);
    if (v) return v;
    await wait(100);
  }
  return v;
}
const gameUp = (ms = 180_000) => page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: ms, polling: 50 });
const radio = (group, name) => page.getByRole('radiogroup', { name: group, exact: true }).getByRole('radio', { name, exact: true });
/** The canvas' pixels as a screenshot has them (RGBA). */
async function pixels(name) {
  const png = await page.screenshot({ path: join(shots, `${name}.png`) });
  return page.evaluate(async (b64) => {
    const img = await createImageBitmap(await (await fetch(`data:image/png;base64,${b64}`)).blob());
    const c = new OffscreenCanvas(img.width, img.height);
    const g = c.getContext('2d');
    g.drawImage(img, 0, 0);
    return Array.from(g.getImageData(0, 0, img.width, img.height).data);
  }, png.toString('base64'));
}
/** Mean difference (of 255) and the share of pixels over 8, of the picture's middle (the HUD left out). */
function diff(a, b) {
  const [w, h] = [1600, 900];
  let sum = 0;
  let over = 0;
  let n = 0;
  for (let y = 150; y < h - 150; y++) {
    for (let x = 300; x < w - 300; x++) {
      const i = (y * w + x) * 4;
      const d = Math.max(Math.abs(a[i] - b[i]), Math.abs(a[i + 1] - b[i + 1]), Math.abs(a[i + 2] - b[i + 2]));
      sum += d;
      over += d > 8 ? 1 : 0;
      n++;
    }
  }
  return { mean: +(sum / n).toFixed(2), over8: +((100 * over) / n).toFixed(2) };
}
/** Until the camera stands still (a glide after a load, the camera's watching). */
async function still() {
  let last = '';
  for (let i = 0; i < 40; i++) {
    const now = JSON.stringify(await hook('__camera'));
    if (now === last) return;
    last = now;
    await wait(300);
  }
}
/** Time held (Space), the camera at `pose`: the picture and the median draws of a few frames (`__bench.counts`). */
async function heldLook(name, pose) {
  await page.keyboard.press(' ');
  await still();
  await hook('__camera', pose);
  await still();
  await wait(500);
  const px = await pixels(name);
  const look = { draws: (await hook('__bench.counts', 5)).medianDraws, minute: (await session()).minute };
  await page.keyboard.press(' ');
  return { px, look };
}
async function pause() {
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 });
  // (Its opening's motion: a click lands where it stands at the end.)
  await wait(600);
}
async function resume() {
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Resume' }).click();
  await wait(800);
}
/** Load game from the pause menu (the newest slot): ms from the click to the game up, the client's long frames in it. */
async function load() {
  await pause();
  await page.getByRole('button', { name: 'Load game' }).click();
  await page.getByRole('dialog', { name: 'Load game' }).waitFor();
  await wait(800);
  const long0 = (await longFrames()).length;
  const mark = logs.length;
  const t0 = Date.now();
  await page.getByRole('dialog', { name: 'Load game' }).getByRole('button', { name: 'Load', exact: true }).first().click();
  const loading = await until(async () => (await shell())?.screen === 'Loading', 10_000);
  await until(async () => (await shell())?.screen === 'Game', 180_000);
  await gameUp();
  const ms = Date.now() - t0;
  check('Load opens the loading screen', !!loading, await shell());
  await wait(2500);
  return { ms, long: (await longFrames()).slice(long0), log: logs.slice(mark).filter((l) => l.includes('graphics')) };
}

await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}
const result = { thread };
try {
  // ---- 1. Continue ----
  await page.goto(`${server.url}/?bench=village&secs=0&warmup=0`);
  await page.waitForFunction(() => !!window.__benchReady && !!window.__osw, null, { timeout: 240_000, polling: 250 });
  await page.evaluate(() => window.__osw.save('ts-slot'));
  await page.goto(PAGE);
  await page.locator('button.continue').waitFor({ timeout: 120_000 });
  await wait(800);
  await page.locator('button.continue').click();
  await gameUp();
  await wait(3000);
  check('the game is up on Medium (the default)', (await preset()) === 'medium', await preset());

  // ---- 2. Baseline: a Load on the same preset ----
  result.same = await load();
  check(`a Load on the same preset: up in ${result.same.ms} ms, no new pipeline set`, result.same.log.length === 0 && (await preset()) === 'medium', result.same);

  // ---- 3. Shading over the game ----
  await page.keyboard.press(' ');
  await wait(1500);
  // (The camera held where it was: a menu's Escape and the camera's watching may move it.)
  await still();
  const pose = await hook('__camera');
  const hold = async () => {
    await hook('__camera', pose);
    await still();
  };
  await hold();
  const a = await pixels('3-classic-a');
  await hold();
  const a2 = await pixels('3-classic-b');
  const rest = diff(a, a2);
  await pause();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('dialog', { name: 'Settings' }).waitFor();
  await radio('Shading', 'Soft').click();
  await wait(300);
  check('Shading Soft stored', (await stored()).shading === 'soft', await stored());
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Resume' }).click();
  await hold();
  const b = await pixels('3-soft');
  const shaded = diff(a, b);
  result.shading = { rest, shaded };
  check(`Shading applies at once: the picture changes (mean ${shaded.mean}, ${shaded.over8} % over 8; held still ${rest.mean}, ${rest.over8} %)`, shaded.mean > 4 * rest.mean + 1, result.shading);
  await page.keyboard.press(' ');

  // ---- 4. Graphics Low (or High) over the game: at the next Load ----
  await pause();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('dialog', { name: 'Settings' }).waitFor();
  await radio('Graphics', To).click();
  await wait(300);
  const notice = await page.getByRole('status').filter({ hasText: 'Some changes apply the next time you start or load a game.' }).count();
  check(`Graphics ${To} stored, the notice says it applies at the next load`, (await stored()).graphics === to && notice > 0, [await stored(), notice]);
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Resume' }).click();
  await wait(1500);
  check('the game being played stays on Medium (as the TS)', (await preset()) === 'medium', await preset());
  result.switch = await load();
  check(`Load: the game up on ${To} in the same page, in ${result.switch.ms} ms (same preset: ${result.same.ms} ms)`, (await preset()) === to, [await preset(), result.switch]);
  // (Medium and High draw with one pipeline set: their samples and passes are the same.)
  if (to === 'low') check('a new pipeline set made in the background', result.switch.log.some((l) => /pipelines, issued/.test(l)), result.switch.log);
  else check("Medium's pipeline set kept (the same key)", result.switch.log.length === 0, result.switch.log);
  await page.mouse.move(800, 420);
  const pose2 = await hook('__camera');
  const switched = await heldLook(`4-${to}`, pose2);
  result.switch.look = switched.look;
  const s = await shell();
  check('and it plays (the screen is the game)', s?.screen === 'Game', s);

  // ---- 5. Back to Medium from the main menu, then Continue ----
  await pause();
  await page.getByRole('button', { name: 'Quit to main menu' }).click();
  await page.getByRole('button', { name: 'Quit without saving' }).click();
  await page.locator('button.continue').waitFor({ timeout: 60_000 });
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('dialog', { name: 'Settings' }).waitFor();
  await radio('Graphics', 'Medium').click();
  await wait(300);
  await page.keyboard.press('Escape');
  await wait(500);
  const mark = logs.length;
  const t0 = Date.now();
  await page.locator('button.continue').click();
  await until(async () => (await shell())?.screen === 'Game', 180_000);
  await gameUp();
  result.back = { ms: Date.now() - t0 };
  await wait(2000);
  result.back.log = logs.slice(mark).filter((l) => l.includes('graphics'));
  check(`Settings in the main menu, Continue: on Medium again (${result.back.ms} ms)`, (await preset()) === 'medium', [await preset(), result.back]);

  // ---- 6. A new page started on that preset: what the switch built is what a start on it builds ----
  await pause();
  await page.getByRole('button', { name: 'Quit to main menu' }).click();
  await page.getByRole('button', { name: 'Quit without saving' }).click();
  await page.locator('button.continue').waitFor({ timeout: 60_000 });
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('dialog', { name: 'Settings' }).waitFor();
  await radio('Graphics', To).click();
  await wait(300);
  await page.reload();
  await page.locator('button.continue').waitFor({ timeout: 120_000 });
  await wait(800);
  await page.locator('button.continue').click();
  await until(async () => (await shell())?.screen === 'Game', 180_000);
  await gameUp();
  await page.mouse.move(800, 420);
  const fresh = await heldLook(`6-${to}-fresh`, pose2);
  result.fresh = { look: fresh.look, diff: diff(switched.px, fresh.px) };
  const [sw, fr] = [switched.look, fresh.look];
  check(`switched to ${To}, drawn as a page started on ${To}: draws ${sw.draws}/${fr.draws} at one pose; picture mean ${result.fresh.diff.mean}, ${result.fresh.diff.over8} % over 8 (minute ${sw.minute}/${fr.minute})`, (await preset()) === to && Math.abs(sw.draws - fr.draws) <= 0.02 * fr.draws, result.fresh);
} catch (e) {
  check('ran through', false, [String(e).slice(0, 400), logs.slice(-8)]);
  await page.screenshot({ path: join(shots, 'failed.png') }).catch(() => {});
}
const errors = logs.filter((l) => /pageerror|WebGPU:|Validation|panicked/i.test(l));
check('no WebGPU validation error, no page error', errors.length === 0, errors.slice(0, 5));
writeFileSync(join(shots, `result-${to}-${thread}.json`), JSON.stringify(result, null, 2));
console.log(JSON.stringify(result));
console.log(failed ? `${failed} failed` : 'all passed');
await browser.close();
files.stop(true);
server.stop();
process.exit(failed ? 1 : 0);
