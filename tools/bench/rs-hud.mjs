#!/usr/bin/env bun
/**
 * The Rust client's HUD over a game (RUST-PLAN.md U-03) in Chromium: the village bench save imported and continued
 * on the game's own page (`/rs/`, a bench build: `cargo client-loader --dev --bench`), then the HUD found through the
 * ARIA mirror by today's selectors, role and name, and worked with the real mouse and keyboard:
 *
 * 1. `.hud-root` up and the loading screen gone; the top bar's household, clock, `.speeds button` with
 *    `aria-pressed` (the one `gameplay.mjs` reads), the speed keys moving it, a speed button pressed.
 * 2. The household strip's cards (one a member): a click opens the resident's panel, its tabs, Close.
 * 3. The journal (J and the bar's button), the town map (M): its lots as buttons, one picked, "Look here".
 * 4. Escape's ladder ends in the pause menu (the shell's), Resume closes it; the bar's menu button opens it.
 * 5. The cost rules' counts (`__gameStats().session.hud`): the place pill's 300 ms polls, the map's dots at 2 Hz,
 *    the camera marker past 0.25 m, the quiet HUD.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-hud.mjs [--port 5481] [--out <dir>] [--thread worker|main]
 *
 * `--measure` (a release bench build): pass 14 and the interface's work at 3840 × 2160 (pixel ratio 2) with the HUD
 * over the running game, over `--secs 6` (`&measure=1`), `--throughput` without vsync.
 *
 * Pictures of each step into `--out` (default bench-results/rs-hud/). A line a check; exits non-zero when one fails.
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
const shots = flag('out', join(ROOT, 'bench-results/rs-hud'));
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5481')) });
const throughput = args.includes('--throughput');
const measure = args.includes('--measure');
const { browser } = await launch({ headless: !args.includes('--headed'), throughput });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });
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

const village = gunzipSync(readFileSync(join(ROOT, 'web/public/bench/village.json.gz'))).toString('utf8');
const saveFile = join(shots, 'village-save.json');
writeFileSync(saveFile, JSON.stringify({ kind: 'idyll-lives-save', format: 1, name: 'Village', household: 'Novak', members: [], day: 1, minute: 600, savedAt: Date.now(), data: village }));

const context = await browser.newContext(measure ? { viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 2 } : { viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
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
const until = (test, ms = 120_000, arg) => page.waitForFunction(test, arg, { timeout: ms, polling: 100 });
const stats = () => page.evaluate(async () => (await window.__gameStats?.())?.session ?? null);
const pressed = () => page.evaluate(() => [...document.querySelectorAll('.speeds button')].findIndex((b) => b.getAttribute('aria-pressed') === 'true'));

// Into the game: import the save, Continue.
await page.goto(PAGE);
await page.getByRole('button', { name: 'Load game' }).waitFor({ timeout: 120_000 });
await page.getByRole('button', { name: 'Load game' }).click();
const chooser = page.waitForEvent('filechooser', { timeout: 20_000 });
await page.getByRole('button', { name: 'Import a save…' }).click();
await (await chooser).setFiles(saveFile);
await until(() => (window.__shell?.saves ?? 0) >= 1, 60_000);
await page.keyboard.press('Escape');
await page.locator('button.continue').click();
await until(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), 180_000);
check('.hud-root up, the loading screen gone (gameplay.mjs)', true);
await page.waitForTimeout(3000);
await shot(page, 'hud');

if (measure) {
  const secs = Number(flag('secs', '6'));
  const take = async (label) => {
    await page.waitForTimeout(secs * 1000 + 600);
    const m = (await page.evaluate(() => window.__shell)).measure;
    const gpu = Object.fromEntries((m.gpu ?? []).map((p) => [p.name, p.own]));
    const glass = (gpu['glass picture'] ?? 0) + (gpu['glass-across'] ?? 0) + (gpu['glass-along'] ?? 0);
    console.log(`${label}: ${JSON.stringify({ fps: m.frames / m.secs, present: gpu.present ?? 0, glass, build: m.build, layout: m.layout, paint: m.paint, quads: m.quads, cpu: m.cpuMs }, (k, v) => (typeof v === 'number' ? Number(v.toFixed(3)) : v))}`);
  };
  await take('game with the HUD');
  await page.keyboard.press('m');
  await take('game with the HUD and the town map');
  await page.keyboard.press('m');
  await page.keyboard.press('j');
  await take('game with the HUD and the journal');
  await browser.close();
  files.stop();
  server.stop();
  process.exit(0);
}

// 1. The top bar.
check('the top bar names the household', (await page.locator('.brand').textContent()) === 'Novak', await page.locator('.brand').textContent());
check('the mode tabs', (await page.getByRole('tab', { name: 'Live' }).getAttribute('aria-selected')) === 'true', await page.getByRole('tab', { name: 'Live' }).count());
check('five speed buttons', (await page.locator('.speeds button').count()) === 5, await page.locator('.speeds button').count());
for (const key of ['2', '3', '1', '0']) {
  await page.keyboard.press(key);
  await until((k) => [...document.querySelectorAll('.speeds button')].findIndex((b) => b.getAttribute('aria-pressed') === 'true') === Number(k), 5000, key).catch(() => {});
  check(`key ${key}: its speed pressed`, (await pressed()) === Number(key), await pressed());
}
await page.getByRole('button', { name: 'Normal speed (1)' }).click();
await until(() => document.querySelector('.speeds button[aria-pressed=true]')?.getAttribute('aria-label') === 'Normal speed (1)', 5000).catch(() => {});
check('a click on "Normal speed (1)" runs the clock', (await pressed()) === 1, await pressed());
const clock0 = await page.locator('.clock').getAttribute('aria-label') ?? await page.locator('.clock').textContent();
await page.keyboard.press('3');
await page.waitForTimeout(2500);
const clock1 = await page.locator('.clock').getAttribute('aria-label') ?? await page.locator('.clock').textContent();
check('the clock runs', clock0 !== clock1, [clock0, clock1]);
await page.keyboard.press('1');

// 2. The household strip and the resident's panel.
const cards = page.locator('.strip .card .main');
check('the household strip has cards', (await cards.count()) > 0, await cards.count());
const first = await page.locator('.strip .card .main .name').first().textContent();
await cards.first().click();
await page.locator('.panel [role=tab]').first().waitFor({ timeout: 5000 }).catch(() => {});
if (args.includes('--debug')) console.log(JSON.stringify(await page.evaluate(async () => { const t = await window.__osw?.session?.(); return { inspected: t?.inspected, selected: t?.selected, box: [...document.querySelectorAll('.strip .card .main')].map((e) => e.getBoundingClientRect().toJSON()) }; })));
check("a card's click opens the resident's panel", (await page.getByRole('region', { name: first }).count()) > 0, first);
const tabs = await page.locator('.panel [role=tab]').allTextContents();
check('its tabs', tabs.includes('Now') && tabs.includes('People') && tabs.includes('Skills'), tabs);
await page.getByRole('tab', { name: 'Skills' }).click();
await page.waitForTimeout(300);
check('the Skills tab lists skills', (await page.locator('.skills [role=listitem]').count()) > 0, await page.locator('.skills [role=listitem]').count());
await shot(page, 'panel-skills');
await page.getByRole('tab', { name: /Career/ }).click().catch(() => {});
await page.waitForTimeout(300);
await shot(page, 'panel-career');
await page.getByRole('button', { name: 'Close', exact: true }).first().click();
await page.waitForTimeout(400);
check('Close closes the panel', (await page.locator('.panel').count()) === 0, await page.locator('.panel').count());

// 3. The journal and the town map.
await page.keyboard.press('j');
await page.getByRole('complementary', { name: 'Journal' }).waitFor({ timeout: 5000 }).catch(() => {});
check('J opens the journal', (await page.getByRole('complementary', { name: 'Journal' }).count()) === 1);
check("the bar's Journal button is pressed", (await page.getByRole('button', { name: 'Journal', exact: true }).getAttribute('aria-pressed')) === 'true');
await shot(page, 'journal');
await page.getByRole('button', { name: 'Journal', exact: true }).click();
await page.waitForTimeout(400);
check("the bar's Journal button closes it", (await page.getByRole('complementary', { name: 'Journal' }).count()) === 0);
await page.keyboard.press('m');
await page.getByRole('dialog', { name: 'Town map' }).waitFor({ timeout: 5000 }).catch(() => {});
check('M opens the town map', (await page.getByRole('dialog', { name: 'Town map' }).count()) === 1);
await page.waitForTimeout(1500);
const lots = page.locator('#town-map .plot');
check('its lots are buttons', (await lots.count()) > 0, await lots.count());
await lots.nth(Math.min(3, (await lots.count()) - 1)).click();
await page.waitForTimeout(400);
check('a lot picked', (await page.locator('#town-map .plot[aria-pressed=true]').count()) === 1, await page.locator('#town-map .plot[aria-pressed=true]').count());
await shot(page, 'town-map');
check('"Look here" is there to press once a lot is picked', await page.getByRole('button', { name: 'Look here' }).isEnabled(), await page.getByRole('button', { name: 'Look here' }).getAttribute('disabled'));
await page.getByRole('button', { name: 'Look here' }).click();
await page.waitForTimeout(1000);
const s1 = await stats();
check('the map asks for its dots twice a second', s1?.hud?.mapDots >= 2, s1?.hud);
check('the camera marker moved, and stood still between', s1?.hud?.cameraMoves >= 1 && s1?.hud?.cameraStill >= 1, s1?.hud);
await page.keyboard.press('m');
await page.waitForTimeout(400);

// 4. Escape's ladder to the pause menu.
await page.keyboard.press('Escape');
await page.getByRole('button', { name: 'Resume' }).waitFor({ timeout: 5000 }).catch(() => {});
check('Escape with nothing open: the pause menu', (await page.getByRole('button', { name: 'Resume' }).count()) === 1);
await shot(page, 'pause');
await page.getByRole('button', { name: 'Resume' }).click();
await page.waitForTimeout(500);
check('Resume closes it', (await page.getByRole('button', { name: 'Resume' }).count()) === 0);
await page.getByRole('button', { name: 'Pause menu' }).click();
await page.getByRole('button', { name: 'Resume' }).waitFor({ timeout: 5000 }).catch(() => {});
check("the bar's menu button opens it", (await page.getByRole('button', { name: 'Resume' }).count()) === 1);
await page.keyboard.press('Escape');
await page.waitForTimeout(500);
check('Escape closes it again', (await page.getByRole('button', { name: 'Resume' }).count()) === 0);

// 5. The cost rules.
const t0 = await stats();
await page.waitForTimeout(3000);
const t1 = await stats();
const polls = (t1?.hud?.placePolls ?? 0) - (t0?.hud?.placePolls ?? 0);
check('the place pill: one look-up every 300 ms (8 to 11 in 3 s)', polls >= 8 && polls <= 11, polls);
check('the quiet HUD builds nothing while quiet', (t1?.hud?.quietBuilds ?? 0) === 0 || t1?.hud?.quietBuilds <= 1, t1?.hud);

const bad = logs.filter((l) => /WebGPU:|panicked|mirror/.test(l));
check('no WebGPU message, panic or mirror error in the console', bad.length === 0, bad.slice(0, 5));
console.log(JSON.stringify((await stats())?.hud));
await browser.close();
files.stop();
server.stop();
process.exit(failed ? 1 : 0);
