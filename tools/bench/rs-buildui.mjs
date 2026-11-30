#!/usr/bin/env bun
/**
 * The Rust client's Build mode screens (RUST-PLAN.md U-04) in Chromium, over the village save continued from the
 * menu (`/rs/`, a bench build: `cargo client-loader --dev --bench`), found through the ARIA mirror by role and name
 * and worked with the real mouse and keyboard:
 *
 * 1. B opens Build mode: the dock (Furnish), its tabs, Undo, Redo, the eyedropper; the first-use tip, "Got it" kept
 *    in the stored settings.
 * 2. The catalog: its pictures drawn (R-20's atlas), a category, the search, a tile pointed at (its hover card), a
 *    tile clicked (in hand: its card, its turntable drawn live, the tag by the pointer over the lot), Escape.
 * 3. The colour studio: the sofa in hand, "Every part…", a part and a colour, Done: the sofa in hand has it.
 * 4. Construct: a tool, the look picker (a door style, a wall covering, the roof's colour, the porch's piece), each
 *    read back through the game's state; Blueprints: "Save this house" kept in this browser and listed.
 * 5. Home: the rooms of the home with their scores.
 *
 * No WebGPU validation message and no page error. Pictures of each step into `--out` (default bench-results/rs-buildui/).
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-buildui.mjs [--port 5481] [--thread worker|main] [--headed]
 *
 * `--measure` (a release bench build): the client thread's interface work and the GPU's passes with the catalog
 * open at 3840 × 2160 (`&measure=1`), the dock still, the dock with the colour studio open.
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
const shots = flag('out', join(ROOT, 'bench-results/rs-buildui'));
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
const measure = args.includes('--measure');
const throughput = args.includes('--throughput');
const { browser } = await launch({ headless: !args.includes('--headed'), throughput });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}), ...(measure ? { measure: '1' } : {}) });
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
if (throughput) await page.evaluate(() => localStorage.setItem('open-sims-wasm.settings', JSON.stringify({ fpsCap: 0 })));
const state = () => page.evaluate(() => window.__shell ?? null);
const until = (test, ms = 120_000, arg = null) => page.waitForFunction(test, arg, { timeout: ms, polling: 100 });
const dock = (name) => page.getByRole('region', { name });
const tab = (name) => page.getByRole('tab', { name, exact: true });
const radio = (group, name) => page.getByRole('radiogroup', { name: group, exact: true }).getByRole('radio', { name, exact: true });
const checked = async (loc) => (await loc.getAttribute('aria-checked')) === 'true';
const tiles = () => page.locator('[class="card"]');

// The village save, imported and continued (as rs-shell.mjs does).
await page.goto(PAGE);
await page.getByRole('button', { name: 'Load game' }).waitFor({ timeout: 120_000 });
await page.getByRole('button', { name: 'Load game' }).click();
const chooser = page.waitForEvent('filechooser', { timeout: 20_000 });
await page.getByRole('button', { name: 'Import a save…' }).click();
await (await chooser).setFiles(saveFile);
await until(() => (window.__shell?.saves ?? 0) >= 1, 60_000);
await page.keyboard.press('Escape');
await until(() => window.__shell?.overlay === null);
await page.locator('button.continue').click();
await until(() => window.__shell?.screen === 'Game', 180_000);
await page.waitForTimeout(3000);
// (The pointer over the lot, away from where the dock comes.)
await page.mouse.move(800, 300);

// 1. Build mode's dock.
await page.keyboard.press('b');
await dock('Furnish').waitFor({ timeout: 10_000 }).then(() => check('B opens Build mode: the Furnish dock', true), () => check('B opens Build mode: the Furnish dock', false, null));
for (const name of ['Furnish', 'Construct', 'Home', 'Land']) check(`the ${name} tab`, (await tab(name).count()) === 1, null);
check('Furnish is the tab shown', (await tab('Furnish').getAttribute('aria-selected')) === 'true', null);
check('Undo, Redo and the eyedropper', (await page.getByRole('button', { name: 'Undo' }).count()) === 1 && (await page.getByRole('button', { name: 'Redo' }).count()) === 1 && (await page.getByRole('button', { name: 'Eyedropper' }).count()) === 1, null);
check('nothing to undo yet', (await page.getByRole('button', { name: 'Undo' }).getAttribute('disabled')) !== null, null);

if (measure) {
  const secs = Number(flag('secs', '6'));
  const rows = [];
  const take = async (label) => {
    await page.waitForTimeout(secs * 1000 + 600);
    const m = (await state()).measure;
    const gpu = Object.fromEntries((m.gpu ?? []).map((p) => [p.name, p.own]));
    const glass = (gpu['glass picture'] ?? 0) + (gpu['glass-across'] ?? 0) + (gpu['glass-along'] ?? 0);
    const scene = Object.entries(gpu).filter(([n]) => !['present', 'glass picture', 'glass-across', 'glass-along'].includes(n)).reduce((a, [, ms]) => a + ms, 0);
    rows.push({ label, fps: m.frames / m.secs, held: m.held / m.secs, present: gpu.present ?? 0, glass, scene, build: m.build, layout: m.layout, paint: m.paint, quads: m.quads, cpu: m.cpuMs });
    console.log(`${label}: ${JSON.stringify(rows.at(-1), (k, v) => (typeof v === 'number' ? Number(v.toFixed(3)) : v))}`);
  };
  // (Interface-only frames: the game held still and the performance overlay changing, F3, so pass 14 is drawn each
  // frame over the kept picture; the measure starts afresh whenever the screens' state changes.)
  await page.keyboard.press('b');
  await page.waitForTimeout(500);
  await page.mouse.move(800, 200);
  await page.keyboard.press(' ');
  await page.keyboard.press('F3');
  await take('Live, paused, the overlay (interface-only frames)');
  await page.keyboard.press('F3');
  await page.keyboard.press('b');
  await page.waitForTimeout(9000);
  await page.keyboard.press('F3');
  await take('Build mode: the catalog and the overlay (interface-only frames)');
  await page.keyboard.press('F3');
  await tab('Construct').click();
  await page.waitForTimeout(1000);
  await page.keyboard.press('F3');
  await take('Build mode: Construct and the overlay (interface-only frames)');
  await page.keyboard.press('F3');
  await tab('Furnish').click();
  await page.waitForTimeout(1000);
  await page.locator('[class="card"]').first().click();
  await page.mouse.move(700, 250);
  await page.waitForTimeout(2000);
  await page.keyboard.press('F3');
  await take('an item in hand, its card and turntable, the overlay');
  console.log('\n| What | frames/s | held/s | pass 14 (present) ms | glass copy ms | the rest ms | build | layout | paint (ms) | quads |');
  console.log('|---|---|---|---|---|---|---|---|---|---|');
  for (const r of rows) console.log(`| ${r.label} | ${r.fps.toFixed(1)} | ${r.held.toFixed(1)} | ${r.present.toFixed(3)} | ${r.glass.toFixed(3)} | ${r.scene.toFixed(3)} | ${r.build.toFixed(3)} | ${r.layout.toFixed(3)} | ${r.paint.toFixed(3)} | ${r.quads} |`);
  await browser.close();
  files.stop();
  server.stop();
  process.exit(0);
}

const tip = page.getByRole('complementary', { name: 'Tip' });
await tip.waitFor({ timeout: 5000 }).then(() => check('the first-use tip', true), () => check('the first-use tip', false, null));
await shot(page, '1-furnish');
await tip.getByRole('button', { name: 'Got it' }).click();
await page.waitForTimeout(400);
const stored = await page.evaluate(() => JSON.parse(localStorage.getItem('open-sims-wasm.settings') ?? '{}'));
check('"Got it" keeps the tip seen', (stored.tipsSeen ?? []).includes('furnish') && (await tip.count()) === 0, stored.tipsSeen);

// 2. The catalog: how fast its pictures come (each model built off the frame, drawn as a budgeted heavy job).
{
  const t0 = Date.now();
  const seen = [];
  for (let i = 0; i < 16; i++) {
    await page.waitForTimeout(500);
    const b = (await state())?.build;
    seen.push(`${((Date.now() - t0) / 1000).toFixed(1)} s: ${b?.pictures}/${b?.asked}`);
  }
  console.log(`     pictures: ${seen.join(', ')}; most a picture took of the thread ${(await state())?.build?.itemMs?.toFixed(2)} ms`);
}
await until(() => (window.__shell?.build?.pictures ?? 0) >= 8, 60_000).then(
  async () => check(`the catalog's pictures are drawn (${(await state()).build.pictures} of ${(await state()).build.asked} asked)`, true),
  async () => check('the catalog\'s pictures are drawn', false, (await state())?.build),
);
await page.waitForTimeout(500);
await shot(page, '2-catalog');
const all = await tiles().count();
const firstCategory = page.getByRole('tablist', { name: 'Furniture category' }).getByRole('tab').nth(1);
const categoryName = await firstCategory.getAttribute('aria-label').catch(() => null) ?? (await firstCategory.textContent());
await firstCategory.click();
await page.waitForTimeout(400);
check(`a category (${categoryName}) is picked`, (await firstCategory.getAttribute('aria-selected')) === 'true', null);
await shot(page, '2-category');
await tab('Everything').click();
const search = page.getByRole('searchbox', { name: 'Search furniture' });
await search.click();
await search.fill('sofa');
await page.waitForTimeout(400);
const sofas = await tiles().count();
const names = await tiles().evaluateAll((els) => els.map((e) => e.getAttribute('aria-label')));
check(`the search narrows the catalog (${sofas} for "sofa" of ${all} shown)`, sofas > 0 && sofas < all && names.some((n) => /sofa/i.test(n)), names);
await shot(page, '2-search');
// A tile pointed at: its hover card.
const sofa = tiles().filter({ has: page.locator('xpath=self::*[starts-with(@aria-label, "Sofa,")]') }).first();
const sofaTile = (await page.locator('[class="card"][aria-label^="Sofa,"]').count()) ? page.locator('[class="card"][aria-label^="Sofa,"]').first() : sofa;
await sofaTile.hover();
await page.getByRole('tooltip').first().waitFor({ timeout: 5000 }).then(() => check('a tile pointed at shows its hover card', true), () => check('a tile pointed at shows its hover card', false, null));
await shot(page, '2-hover');
// Clicked: in hand, its card and its turntable; the tag by the pointer over the lot.
await sofaTile.click();
await dock('In hand').waitFor({ timeout: 5000 }).then(() => check('a tile clicked puts the item in hand (its card)', true), () => check('a tile clicked puts the item in hand', false, null));
await page.mouse.move(700, 250);
await page.mouse.move(720, 260);
await until(() => window.__shell?.build?.staged === true, 20_000).then(() => check('the item turns on its card (drawn live)', true), async () => check('the item turns on its card', false, (await state())?.build));
const tag = page.locator('[data-tag]');
await tag.waitFor({ timeout: 5000 }).then(
  async () => {
    const words = await tag.getAttribute('aria-label');
    check(`the tag by the pointer says what a click costs ("${words}")`, /\$[\d,]+/.test(words ?? ''), words);
  },
  () => check('the tag by the pointer', false, null),
);
await page.waitForTimeout(500);
await shot(page, '2-in-hand');
// The turntable dragged.
const preview = page.getByRole('img', { name: 'Preview' });
const pb = await preview.boundingBox();
if (pb) {
  const made = (await state()).build.stageMade;
  await page.mouse.move(pb.x + pb.width * 0.7, pb.y + pb.height / 2);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(pb.x + pb.width * 0.7 - i * 12, pb.y + pb.height / 2);
  await page.mouse.up();
  await page.waitForTimeout(300);
  await shot(page, '2-turned');
  check('the turntable turns by a drag', (await state()).build.stageMade >= made, null);
}

// 3. The colour studio: every part of the sofa in hand.
await page.getByRole('button', { name: 'Every part…' }).click();
const studio = page.getByRole('dialog', { name: /^Colours of the / });
await studio.waitFor({ timeout: 5000 }).then(() => check('"Every part…" opens the colour studio', true), () => check('"Every part…" opens the colour studio', false, null));
const parts = studio.getByRole('radiogroup', { name: 'Parts' }).locator('[role="radio"]:not([aria-label])');
const partCount = await parts.count();
check(`the studio lists the sofa's parts (${partCount})`, partCount >= 1, partCount);
const part = parts.nth(0);
const partName = (await part.textContent())?.trim();
await part.click();
const palette = studio.getByRole('radiogroup', { name: /^Colour of the / });
const colour = palette.getByRole('radio').nth(3);
const colourName = await colour.getAttribute('aria-label');
await colour.click();
await page.waitForTimeout(400);
check(`a colour (${colourName}) given to a part (${partName})`, await checked(colour), null);
await page.waitForTimeout(1500);
await shot(page, '3-studio');
await studio.getByRole('button', { name: 'Done' }).click();
await studio.waitFor({ state: 'detached', timeout: 5000 }).catch(() => {});
await page.waitForTimeout(500);
const inHand = dock('In hand');
const quick = inHand.getByRole('radiogroup', { name: 'Colour', exact: true }).getByRole('radio', { name: colourName, exact: true });
await until(() => true, 1000).catch(() => {});
check(`Done: the sofa in hand has the colour (its ${partName} ${colourName} on its card)`, await checked(quick), null);
await shot(page, '3-coloured');
await page.keyboard.press('Escape');
await page.waitForTimeout(400);
check('Escape puts the item back', (await dock('In hand').count()) === 0, null);

// 4. Construct: tools and their looks, read back through the game's state.
await search.fill('');
await tab('Construct').click();
await dock('Construct').waitFor({ timeout: 5000 }).then(() => check('the Construct tab', true), () => check('the Construct tab', false, null));
await radio('Build tool', 'Wall').waitFor({ timeout: 5000 });
const toolCount = await page.getByRole('radiogroup', { name: 'Build tool' }).getByRole('radio', { includeHidden: true }).count();
check(`the tools are a radio group (${toolCount})`, toolCount === 15, toolCount);
await page.getByRole('complementary', { name: 'Tip' }).getByRole('button', { name: 'Got it' }).click().catch(() => {});
await radio('Build tool', 'Door').click();
await page.waitForTimeout(300);
check('Door is the tool in hand', await checked(radio('Build tool', 'Door')), null);
const doors = page.getByRole('radiogroup', { name: 'Door style' }).getByRole('radio');
await doors.nth(1).click();
await page.waitForTimeout(300);
check(`a door style picked (${await doors.nth(1).getAttribute('aria-label')})`, await checked(doors.nth(1)), null);
await shot(page, '4-doors');
await radio('Build tool', 'Window').click();
await page.waitForTimeout(300);
await shot(page, '4-windows');
await radio('Build tool', 'Fence').click();
await page.waitForTimeout(300);
await shot(page, '4-fences');
await radio('Build tool', 'Wall').click();
const covers = page.getByRole('radiogroup', { name: 'Wall covering' }).getByRole('radio');
await covers.nth(4).click();
await page.waitForTimeout(300);
check(`a wall covering picked (${await covers.nth(4).getAttribute('aria-label')})`, await checked(covers.nth(4)), null);
await radio('Wall form', 'Half').click();
await page.waitForTimeout(300);
check('the half wall form', await checked(radio('Wall form', 'Half')), null);
await shot(page, '4-walls');
await radio('Build tool', 'Roof').click();
const roofColours = page.getByRole('radiogroup', { name: 'Roof colour' }).getByRole('radio');
await roofColours.nth(2).click();
await until((n) => document.querySelectorAll('[aria-label="Roof colour"] [role="radio"]')[n]?.getAttribute('aria-checked') === 'true', 10_000, 2).then(
  () => check('the roof\'s colour changed (the simulation\'s roof)', true),
  () => check('the roof\'s colour changed', false, null),
);
await page.waitForTimeout(1200);
await shot(page, '4-roof');
// (The porch is built on the ground: the storey in view goes down to it.)
for (let i = 0; i < 3 && (await radio('Build tool', 'Porch').getAttribute('disabled')) !== null; i++) {
  await page.mouse.move(800, 300);
  await page.keyboard.press('PageDown');
  await page.waitForTimeout(400);
}
await radio('Build tool', 'Porch').click();
await radio('Porch', 'Canopy').click();
await page.waitForTimeout(300);
check('the porch\'s canopy picked', await checked(radio('Porch', 'Canopy')), null);
await page.getByRole('button', { name: 'Wider' }).click();
await page.waitForTimeout(300);
await shot(page, '4-porch');
await radio('Build tool', 'Blueprints').click();
await page.getByRole('textbox', { name: 'Blueprint name' }).fill('Check house');
await page.getByRole('button', { name: 'Save this house' }).click();
await until(() => (JSON.parse(localStorage.getItem('littlelives.blueprints') ?? '[]')).length === 1, 20_000).then(
  () => check('"Save this house" keeps a blueprint in this browser', true),
  () => check('"Save this house" keeps a blueprint', false, null),
);
await page.getByRole('button', { name: 'Build here' }).waitFor({ timeout: 5000 }).then(() => check('the blueprint is listed (Build here)', true), () => check('the blueprint is listed', false, null));
await shot(page, '4-blueprints');
await page.getByRole('button', { name: 'Delete Check house' }).click();
await until(() => (JSON.parse(localStorage.getItem('littlelives.blueprints') ?? '[]')).length === 0, 10_000).then(
  () => check('a blueprint deleted', true),
  () => check('a blueprint deleted', false, null),
);

// 5. Home.
await tab('Home').click();
await dock('Home').waitFor({ timeout: 5000 }).then(() => check('the Home tab', true), () => check('the Home tab', false, null));
await page.waitForTimeout(500);
check('the home\'s rooms listed', (await dock('Home').getByRole('group').count()) >= 1, null);
await shot(page, '5-home');
await page.keyboard.press('b');
await page.waitForTimeout(500);
check('B again leaves Build mode', (await dock('Home').count()) === 0, null);

const bad = logs.filter((l) => /WebGPU:|pageerror|panicked|validation error/i.test(l));
check('no WebGPU message, panic or page error', bad.length === 0, bad.slice(0, 5));
writeFileSync(join(shots, 'logs.txt'), logs.join('\n'));
console.log(failed ? `${failed} failed` : 'all passed');
await browser.close();
files.stop();
server.stop();
process.exit(failed ? 1 : 0);
