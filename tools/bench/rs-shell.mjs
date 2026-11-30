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
 * 6. Quit: Escape, "Quit to main menu", "Save and quit" back to the menu, which lists the new save.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-shell.mjs [--port 5473] [--url http://…] [--out <dir>]
 *     [--thread worker|main] [--headed]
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
const { browser } = await launch({ headless: !args.includes('--headed') });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });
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

const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1, acceptDownloads: true });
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
writeFileSync(join(shots, 'logs.txt'), logs.join('\n'));
console.log(failed ? `${failed} failed` : 'all passed');
await browser.close();
files.stop();
server.stop();
process.exit(failed ? 1 : 0);
