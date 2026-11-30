#!/usr/bin/env bun
/**
 * The Rust client's shell screens (RUST-PLAN.md U-06) in Chromium: the game's own page (`/rs/`, a bench build:
 * `cargo client-loader --dev --bench`) from a first visit to a saved game and back, as a player goes, found through
 * the ARIA mirror by role and name:
 *
 * 1. The menu: the page's loading screen gone, the main menu drawn over its backdrop, no Continue without a save.
 * 2. Import: Load game → "Import a save…" takes a save file (the village bench save as an exported file); the sim
 *    checks it in a worker of its own; it is listed. A file that is not a save says so.
 * 3. Continue: the loading screen's bar, then the game (the lot drawn, the interface over it). Escape pauses (the
 *    sim's clock stands still), Settings opens over it and a change is written, Save game writes a new slot.
 * 4. Export: Load game → Export downloads the save as a file, which imports again (a second slot, the same data).
 * 5. Save and reload: in the game, the client worker is stopped (an error thrown in it after `close()`): the shell's
 *    crash screen says so; "Save and reload" has the sim worker give its save, the shell writes it into the game's
 *    autosave slot and reloads; Continue then opens that save (the household, the clock as it was).
 * 6. Quit: Escape, "Quit to main menu", "Save and quit" back to the menu, which lists the new save; Continue again in
 *    the same page, and Load game from the pause menu replacing the game.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-shell.mjs [--port 5473] [--url http://…] [--out <dir>]
 *     [--thread worker|main] [--headed]
 *
 * `--measure` (a release bench build, `cargo client-loader --bench`): instead of the checks, the costs at 3840 × 2160
 * (pixel ratio 2) of the game with nothing over it, with the performance overlay (F3), paused with the overlay
 * (interface-only frames), paused without it (nothing to draw), and on the menu: frames drawn and held, the GPU's
 * passes (pass 14 is `present`; the glass' copy `glass picture`, `glass-across`, `glass-along`) and the interface's
 * build, layout and paint, each over `--secs 6` (`&measure=1`: `__shell.measure`). GPU times are each pass' own time
 * averaged over the timed frames (`--raw`: every pass as the client sums it). `--throughput`: no vsync and no frame cap
 * (at vsync a light frame leaves Apple's GPU at a low clock: interface-only frames read 2 to 3 times slower).
 *
 * Pictures of each step into `--out` (default bench-results/rs-shell/). A line a check; exits non-zero when one fails.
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
const thread = flag('thread', 'worker');
const shots = flag('out', join(ROOT, 'bench-results/rs-shell'));
mkdirSync(shots, { recursive: true });
const out = join(ROOT, 'web/.assets/out');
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5473')) });
const throughput = args.includes('--throughput');
const { browser } = await launch({ headless: !args.includes('--headed'), throughput });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });
const measure = args.includes('--measure');
if (measure) query.set('measure', '1');
const PAGE = `${server.url}/rs/?${query}`;

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 600)}`}`);
};
const shot = async (page, name) => {
  const file = join(shots, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(`     ${file}`);
};

// The village bench save as a player's exported file.
const village = gunzipSync(readFileSync(join(ROOT, 'web/public/bench/village.json.gz'))).toString('utf8');
const saveFile = join(shots, 'village-save.json');
writeFileSync(saveFile, JSON.stringify({ kind: 'idyll-lives-save', format: 1, name: 'Village', household: 'Novak', members: [], day: 1, minute: 600, savedAt: Date.now(), data: village }));
const notSave = join(shots, 'not-a-save.json');
writeFileSync(notSave, '{"hello":1}');

const context = await browser.newContext(measure ? { viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 2 } : { viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1, acceptDownloads: true });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}
const state = () => page.evaluate(() => window.__shell ?? null);
const until = (test, ms = 120_000) => page.waitForFunction(test, null, { timeout: ms, polling: 100 });

if (measure) {
  // (`--throughput`: no vsync and the game's frame cap off, so the GPU keeps its full clock.)
  if (throughput) await page.evaluate(() => localStorage.setItem('open-sims-wasm.settings', JSON.stringify({ fpsCap: 0 })));
  const secs = Number(flag('secs', '6'));
  const rows = [];
  /** The measure of what shows now, over `secs`. */
  const take = async (label) => {
    await page.waitForTimeout(secs * 1000 + 600);
    const m = (await state()).measure;
    // (A pass' own time a timed frame: its stamps overlap the pass before it on a tiling GPU.)
    const gpu = Object.fromEntries((m.gpu ?? []).map((p) => [p.name, p.own]));
    const glass = (gpu['glass picture'] ?? 0) + (gpu['glass-across'] ?? 0) + (gpu['glass-along'] ?? 0);
    const scene = Object.entries(gpu).filter(([n]) => !['present', 'glass picture', 'glass-across', 'glass-along'].includes(n)).reduce((a, [, ms]) => a + ms, 0);
    rows.push({ label, fps: m.frames / m.secs, held: m.held / m.secs, present: gpu.present ?? 0, glass, scene, build: m.build, layout: m.layout, paint: m.paint, quads: m.quads, cpu: m.cpuMs });
    if (args.includes("--raw")) console.log(JSON.stringify(m.gpu));
    console.log(`${label}: ${JSON.stringify(rows.at(-1), (k, v) => (typeof v === 'number' ? Number(v.toFixed(3)) : v))}`);
  };
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Load game' }).waitFor({ timeout: 120_000 });
  await take('menu (still)');
  await page.getByRole('button', { name: 'Load game' }).click();
  const chooser = page.waitForEvent('filechooser', { timeout: 20_000 });
  await page.getByRole('button', { name: 'Import a save…' }).click();
  await (await chooser).setFiles(saveFile);
  await until(() => (window.__shell?.saves ?? 0) >= 1, 60_000);
  await page.keyboard.press('Escape');
  await page.locator('button.continue').click();
  await until(() => window.__shell?.screen === 'Game', 180_000);
  await page.waitForTimeout(4000);
  await take('game, nothing over it');
  await page.keyboard.press('F3');
  await take('game, the performance overlay');
  await page.keyboard.press('Escape');
  await take('paused, the overlay (interface-only frames)');
  await page.keyboard.press('F3');
  await take('paused, nothing changing');
  await page.getByRole('button', { name: 'Settings' }).click();
  await take('Settings over the paused game');
  console.log('\n| What | frames/s | held/s | pass 14 (present) ms | glass copy ms | the rest ms | build | layout | paint (ms) | quads |');
  console.log('|---|---|---|---|---|---|---|---|---|---|');
  for (const r of rows) console.log(`| ${r.label} | ${r.fps.toFixed(1)} | ${r.held.toFixed(1)} | ${r.present.toFixed(3)} | ${r.glass.toFixed(3)} | ${r.scene.toFixed(3)} | ${r.build.toFixed(3)} | ${r.layout.toFixed(3)} | ${r.paint.toFixed(3)} | ${r.quads} |`);
  await browser.close();
  files.stop();
  server.stop();
  process.exit(0);
}

// 1. The menu.
await page.goto(PAGE);
await page.getByRole('button', { name: 'Load game' }).waitFor({ timeout: 120_000 });
await page.waitForTimeout(1200);
check('the page\'s own loading screen is gone', (await page.locator('#boot').count()) === 0, null);
check('one status at most (no #boot beside the interface\'s)', (await page.getByRole('status').count()) <= 1, await page.getByRole('status').count());
check('the menu is up', (await state())?.screen === 'Menu', await state());
check('no Continue without a save', (await page.locator('button.continue').count()) === 0, null);
await shot(page, '1-menu');
// 2. Import: a file that is no save, then the village's.
const pick = async (path) => {
  const chooser = page.waitForEvent('filechooser', { timeout: 20_000 });
  await page.getByRole('button', { name: 'Import a save…' }).click();
  await (await chooser).setFiles(path);
};
await page.getByRole('button', { name: 'Load game' }).click();
await page.getByRole('dialog', { name: 'Load game' }).waitFor();
check('Load game says there are no saves', await page.getByText(/^No saved games yet/).isVisible().catch(() => false), null);
await pick(notSave);
await page.getByText("That file isn't an Idyll Lives save.").waitFor({ timeout: 20_000 }).then(() => check('a file that is no save is refused', true), (e) => check('a file that is no save is refused', false, String(e)));
let t0 = Date.now();
await pick(saveFile);
await until(() => (window.__shell?.saves ?? 0) >= 1, 60_000).then(() => check(`the village save imports (checked by the sim, ${Date.now() - t0} ms)`, true), (e) => check('the village save imports', false, String(e)));
await page.getByText('Imported “Village”').waitFor({ timeout: 5000 }).then(() => check('the import says so', true), () => check('the import says so', false, null));
await page.waitForTimeout(600);
await shot(page, '2-load-game');
await page.keyboard.press('Escape');
await until(() => window.__shell?.overlay === null);
check('Escape closes Load game; Continue is offered', (await page.locator('button.continue').count()) === 1, await state());
await page.waitForTimeout(600);
await shot(page, '2-menu-continue');

// 3. Continue: the loading screen, then the game.
t0 = Date.now();
await page.locator('button.continue').click();
await until(() => window.__shell?.screen === 'Loading', 10_000).then(() => check('Continue opens the loading screen', true), (e) => check('Continue opens the loading screen', false, String(e)));
await page.waitForTimeout(400);
await shot(page, '3-loading');
await until(() => window.__shell?.screen === 'Game', 180_000).then(() => check(`the game is up (${Date.now() - t0} ms from Continue)`, true), async (e) => check('the game is up', false, [String(e), await state()]));
await page.waitForTimeout(3000);
await shot(page, '3-game');
const before = await state();
await page.waitForTimeout(2000);
const playing = await state();
check('the clock runs in the game', playing.minute !== before.minute || playing.day !== before.day, [before, playing]);
check('the game knows its autosave slot', /^autosave:/.test(playing.slot ?? ''), playing);
await page.keyboard.press('Escape');
await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 }).then(() => check('Escape pauses', true), () => check('Escape pauses', false, null));
await page.waitForTimeout(800);
const held = await state();
await page.waitForTimeout(2000);
check('the pause menu holds the clock', (await state()).minute === held.minute, [held, await state()]);
await shot(page, '3-pause');
// Settings over the game: a change written to the stored settings at once.
await page.getByRole('button', { name: 'Settings' }).click();
await page.getByRole('dialog', { name: 'Settings' }).waitFor();
await page.getByRole('tab', { name: 'Interface' }).click();
const clock24 = await page.getByRole('switch', { name: '24-hour clock' }).getAttribute('aria-checked');
await page.getByRole('switch', { name: '24-hour clock' }).click();
await page.waitForTimeout(300);
const stored = await page.evaluate(() => JSON.parse(localStorage.getItem('open-sims-wasm.settings') ?? '{}'));
check('a setting changed over the game is stored', String(stored.clock24h) !== clock24 && stored.settingsVersion !== undefined, { stored: stored.clock24h, was: clock24 });
await shot(page, '3-settings');
await page.keyboard.press('Escape');
await until(() => window.__shell?.overlay === null);
// Save game: a name, then a new slot.
await page.getByRole('button', { name: 'Save game' }).click();
const name = page.getByRole('textbox', { name: 'Save name' });
await name.waitFor();
await name.fill('Shell check');
await page.getByRole('button', { name: 'Save', exact: true }).click();
await page.getByText('Game saved').waitFor({ timeout: 30_000 }).then(() => check('Save game writes a slot', true), () => check('Save game writes a slot', false, null));
await until(() => (window.__shell?.saves ?? 0) >= 2, 10_000).catch(() => {});
check('two saves listed', (await state()).saves === 2, await state());

// 4. Export, and the file imported again.
await page.getByRole('button', { name: 'Load game' }).click();
await page.getByRole('dialog', { name: 'Load game' }).waitFor();
await page.waitForTimeout(500);
await shot(page, '4-load-in-game');
const download = page.waitForEvent('download', { timeout: 20_000 });
await page.getByRole('button', { name: 'Export' }).first().click();
const file = join(shots, 'exported.json');
try {
  const d = await download;
  await d.saveAs(file);
  const got = JSON.parse(readFileSync(file, 'utf8'));
  check(`Export downloads the newest save as a file (${d.suggestedFilename()})`, got.kind === 'idyll-lives-save' && got.name === 'Shell check' && got.data.length > 100_000, { name: got.name, kind: got.kind });
} catch (e) {
  check('Export downloads the save', false, String(e));
}
await pick(file);
await until(() => (window.__shell?.saves ?? 0) >= 3, 60_000).then(() => check('the exported file imports again', true), (e) => check('the exported file imports again', false, String(e)));
await page.keyboard.press('Escape');
await until(() => window.__shell?.overlay === null);
await page.getByRole('button', { name: 'Resume' }).click();
await until(() => window.__shell?.pause === null);
await page.waitForTimeout(2000);

// 5. The client worker stopped: the shell's crash screen, Save and reload, Continue.
const killed = await state();
if (thread === 'worker') {
  const client = page.workers().find((w) => w.url().includes('client-worker'));
  await client.evaluate(() => setTimeout(() => { close(); throw new Error('client worker killed by rs-shell.mjs'); }));
  const alert = page.getByRole('alertdialog');
  await alert.waitFor({ timeout: 10_000 }).then(() => check('the crash screen shows', true), () => check('the crash screen shows', false, null));
  await page.waitForTimeout(500);
  await shot(page, '5-crash');
  const reload = page.waitForEvent('load', { timeout: 60_000 });
  await page.getByRole('button', { name: 'Save and reload' }).click();
  await reload.then(() => check('Save and reload saves, then reloads', true), (e) => check('Save and reload saves, then reloads', false, String(e)));
  await page.locator('button.continue').waitFor({ timeout: 120_000 });
  await until(() => window.__shell?.latest != null);
  const after = await state();
  check('Continue offers the crash save (the game\'s autosave slot)', after.latest === killed.slot, { latest: after.latest, slot: killed.slot });
  await page.waitForTimeout(600);
  await shot(page, '5-menu-after');
  await page.locator('button.continue').click();
  await until(() => window.__shell?.screen === 'Game', 180_000).then(() => check('the crash save plays', true), (e) => check('the crash save plays', false, String(e)));
  const back = await state();
  const minutes = (s) => s.day * 1440 + s.minute;
  check(`it goes on where the game was (${killed.day}:${killed.minute.toFixed(0)} then, ${back.day}:${back.minute.toFixed(0)} now)`, back.household === killed.household && minutes(back) >= minutes(killed) && minutes(back) - minutes(killed) < 120, { killed, back });
  await page.waitForTimeout(2000);
  await shot(page, '5-game-again');
}

// 6. Save and quit.
await page.keyboard.press('Escape');
await page.getByRole('button', { name: 'Quit to main menu' }).click();
await page.getByRole('button', { name: 'Save and quit' }).click();
await until(() => window.__shell?.screen === 'Menu', 30_000).then(() => check('Save and quit goes back to the menu', true), (e) => check('Save and quit goes back to the menu', false, String(e)));
await page.waitForTimeout(800);
await shot(page, '6-menu');
// A second game in the same page (the sim worker is the page's: its view counted again for the new game).
await page.locator('button.continue').click();
await until(() => window.__shell?.screen === 'Game', 120_000).then(() => check('Continue again in the same page plays', true), async (e) => check('Continue again in the same page plays', false, [String(e), await state()]));
await page.keyboard.press('Escape');
await page.getByRole('button', { name: 'Load game' }).click();
await page.getByRole('dialog', { name: 'Load game' }).waitFor();
await page.getByRole('button', { name: 'Load', exact: true }).last().click();
await until(() => window.__shell?.screen === 'Game', 120_000).then(() => check('Load from the pause menu replaces the game', true), async (e) => check('Load from the pause menu replaces the game', false, [String(e), await state()]));
writeFileSync(join(shots, 'logs.txt'), logs.join('\n'));
console.log(failed ? `${failed} failed` : 'all passed');
await browser.close();
files.stop();
server.stop();
process.exit(failed ? 1 : 0);
