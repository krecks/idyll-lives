/**
 * New game on the Rust client (G-14; `/rs/?newgame=<seed>`, a bench build: `cargo client-loader --dev --bench`;
 * `cargo assets`' output in web/.assets/out): from the menu's New game, as its five steps open (U-07's screens are not in
 * yet: the world step 1 opens with for the seed, its first household offered staying in its home), through the loading
 * screen into the game; the clock runs and the household is the one moved in; Save and quit; the menu shows the new
 * town's picture (taken behind the loading screen) and offers that save, prepares it behind itself, and Continue shows
 * it at once. Then New game again from the menu, over the prepared game.
 * Times each stretch.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-newgame.mjs [--port 5793] [--seed 2026] [--thread main] [--out <dir>] [--headed]
 *
 * Prints a line a check and a JSON line of the times; exits non-zero when one fails.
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
const seed = flag('seed', '2026');
const shots = flag('out', join(ROOT, 'bench-results/rs-newgame'));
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5793')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const query = new URLSearchParams({ newgame: seed, opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });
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
const shot = async (name) => {
  const file = join(shots, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(`     ${file}`);
};
const shell = () => page.evaluate(() => window.__shell ?? null);
const session = () => page.evaluate(() => window.__osw.session());
async function until(test, ms = 10_000) {
  let v = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    v = await test().catch(() => null);
    if (v) return v;
    await wait(100);
  }
  return v;
}
const gameUp = (ms = 180_000) => page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: ms, polling: 100 });
const times = {};

await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}

try {
  // ---- 1. Menu -> New game -> play ----
  await page.goto(PAGE);
  const newGame = page.getByRole('button', { name: 'New game' });
  await newGame.waitFor({ timeout: 120_000 });
  await wait(800);
  check('the menu offers New game, to be picked', !(await newGame.isDisabled()), null);
  await shot('1-menu');
  let t0 = Date.now();
  await newGame.click();
  check('New game opens the loading screen', !!(await until(async () => (await shell())?.screen === 'Loading', 10_000)), await shell());
  await gameUp();
  times.newGameUpMs = Date.now() - t0;
  check(`the game is up: \`.hud-root\`, the loading screen gone (${times.newGameUpMs} ms from New game)`, true);
  const a = await session();
  await wait(2000);
  const b = await session();
  check('the clock runs in the new game', b.minute > a.minute || b.day > a.day, [a, b]);
  check('a household of the town is played', typeof b.household === 'string' && b.household.length > 0, b.household);
  const household = b.household;
  times.residents = await page.evaluate(() => window.__osw.sims().then((all) => all.length));
  check(`the town is lived in (${times.residents} residents)`, times.residents > 50, times.residents);
  await page.mouse.move(800, 420);
  await shot('1-game');

  // ---- 2. Save and quit; the save prepared behind the menu; Continue ----
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 });
  // (The menu comes in over 320 ms: a press while it moves is a hover, not a click.)
  await wait(700);
  await page.getByRole('button', { name: 'Quit to main menu' }).click();
  await page.getByRole('button', { name: 'Save and quit' }).click();
  t0 = Date.now();
  await page.locator('button.continue').waitFor({ timeout: 60_000 });
  times.backMs = Date.now() - t0;
  const menu = await until(async () => {
    const s = await shell();
    return s?.screen === 'Menu' && s.saves >= 1 ? s : null;
  }, 20_000);
  check(`the menu offers the new game's save (${times.backMs} ms to the menu)`, !!menu, await shell());
  // (The TS's `keepStill(false)`: the town pictured behind the loading screen, kept for the menu.)
  check(`the menu shows the new town's picture ("${menu?.still}")`, !!menu?.still && menu.still !== 'Elmview', menu?.still);
  // (The TS's `loading.mjs --back` waits for the prepare likewise: the menu settles, then the save is opened behind it.)
  await wait(15_000);
  await shot('2-menu');
  t0 = Date.now();
  await page.locator('button.continue').click();
  await gameUp(60_000);
  times.continueMs = Date.now() - t0;
  check(`Continue shows the prepared game (${times.continueMs} ms)`, times.continueMs < 2000, times.continueMs);
  const c = await session();
  check('it is the same household', c.household === household, [c.household, household]);

  // ---- 3. Back to the menu, and New game again over the game prepared there ----
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 });
  // (The menu comes in over 320 ms: a press while it moves is a hover, not a click.)
  await wait(700);
  await page.getByRole('button', { name: 'Quit to main menu' }).click();
  await page.getByRole('button', { name: 'Quit without saving' }).click();
  await newGame.waitFor({ timeout: 60_000 });
  await wait(3000);
  t0 = Date.now();
  await newGame.click();
  await gameUp();
  times.newGameAgainMs = Date.now() - t0;
  const d = await session();
  check(`New game again starts a new game (${times.newGameAgainMs} ms)`, d.household === household, d.household);
  await shot('3-game');
} catch (e) {
  check('ran through', false, [String(e).slice(0, 400), logs.slice(-8)]);
  await shot('failed').catch(() => {});
}
const bad = logs.filter((l) => /GPUValidation|validation|panicked|pageerror|WebGPU error/i.test(l));
check('no WebGPU message, panic or page error', bad.length === 0, bad.slice(0, 6));
for (const l of logs.filter((l) => l.startsWith('[host] new game'))) console.log(`     ${l}`);
console.log(JSON.stringify({ thread, seed, ...times }));
await browser.close();
files.stop(true);
server.stop();
process.exit(failed ? 1 : 0);
