#!/usr/bin/env bun
/**
 * P3 end to end on the Rust client (RUST-PLAN.md 8.1, milestone P3: "a saved game plays from Continue"), in one page
 * as a player goes, through the ARIA mirror with the real mouse and keyboard:
 *
 * 1. The TS client writes a save (its bench page's `__osw.save`). On `/rs/` the menu offers Continue for it; Continue
 *    goes through the loading screen to the game.
 * 2. Session and HUD: the clock runs, a speed key moves `.speeds button[aria-pressed]`, Space holds time; a card opens
 *    its resident's panel; P opens the planner over the game, a block put on the week reaches the simulation, Escape
 *    closes it (and nothing else).
 * 3. Build mode on the ground storey: a thing bought from the catalog where its ghost fits (the money goes), picked up
 *    and put down elsewhere, a wall run dragged, its faces painted; Undo takes the paint back.
 * 4. Saves: Save game writes a slot, Export downloads it, the file imports again, Load opens the slot and the game
 *    goes on with what was built.
 * 5. Settings over the game apply to the game being played: the 24-hour clock in the HUD, the master volume in the
 *    mixer, the voices switched on.
 * 6. Sound: the mixer runs, the world's sounds play.
 * 7. Voices: the speech loads; a resident on screen says a line: the clip on the voices' bus, their mouth through its
 *    shapes, the line in their speech bubble (the subtitle), gone when the line ends.
 * 8. And back (`--no-back` skips it): the TS client's Continue opens the Rust client's save and plays it.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-fit.mjs [--port 5560] [--url http://…] [--thread main] [--out <dir>] [--headed] [--no-back] [--no-voices] [--skip session,Build,saves,sound]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`), `cargo assets`' output (web/.assets/out) and, for step 7, the voice
 * model under web/public/voice. Prints a line a check; exits non-zero when one fails.
 */
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const thread = flag('thread', 'worker');
/** `--skip session,Build,saves,sound`: parts left out (a part's first word), for a quicker look at the others. */
const skip = flag('skip', '').split(',');
const shots = flag('out', join(ROOT, 'bench-results/rs-fit'));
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5560')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });
const PAGE = `${server.url}/rs/?${query}`;

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 700)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1, acceptDownloads: true });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const shot = async (name) => {
  const file = join(shots, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(`     ${file}`);
};
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });
const shell = () => page.evaluate(() => window.__shell ?? null);
const session = () => hook('__osw.session');
const stats = () => page.evaluate(async () => (await window.__gameStats()).session);
/** Until `test()` gives something (polled). */
async function until(test, ms = 10_000) {
  let v = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    v = await test().catch(() => null);
    if (v) return v;
    await wait(100);
  }
  return v;
}
/** A section of the run: what throws in it fails it, and the run goes on. */
async function part(name, run) {
  if (skip.includes(name.split(' ')[0])) return;
  try {
    await run();
  } catch (e) {
    check(`${name}: ran through`, false, [String(e).slice(0, 400), logs.slice(-6)]);
    await shot(`failed-${name.replaceAll(' ', '-')}`).catch(() => {});
  }
}
const dock = (name) => page.getByRole('region', { name });
const tab = (name) => page.getByRole('tab', { name, exact: true });
const radio = (group, name) => page.getByRole('radiogroup', { name: group, exact: true }).getByRole('radio', { name, exact: true });
/** Where a point of the world (x, z tiles; y m) is on the canvas. */
const at = (x, z, y = 0) => hook('__osw.project', x, y, z);
async function move(x, z, y = 0) {
  const p = await at(x, z, y);
  await page.mouse.move(p.x, p.y);
  await wait(150);
  return p;
}
async function click(x, z, y = 0) {
  await move(x, z, y);
  await page.mouse.down();
  await page.mouse.up();
  await wait(200);
}
/** Until the camera stands still (a dock that opens or folds moves the view: a point's place on the canvas with it). */
async function still() {
  let last = '';
  for (let i = 0; i < 40; i++) {
    const now = JSON.stringify(await hook('__camera'));
    if (now === last) return;
    last = now;
    await wait(250);
  }
}
const gameUp = (ms = 180_000) => page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: ms, polling: 100 });

await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}

// ---- 1. A save the TS client wrote, continued from the Rust client's menu ----
let opened = false;
let upAt = 0;
await part('continue', async () => {
  await page.goto(`${server.url}/?bench=village&secs=0&warmup=0`);
  await page.waitForFunction(() => !!window.__benchReady && !!window.__osw, null, { timeout: 240_000, polling: 250 });
  const slot = await page.evaluate(() => window.__osw.save('ts-slot'));
  check('the TS client saved a game', slot === 'ts-slot', slot);
  await page.goto(PAGE);
  await page.locator('button.continue').waitFor({ timeout: 120_000 });
  await wait(800);
  const menu = await shell();
  check("the Rust client's menu offers Continue for it", menu?.screen === 'Menu' && menu.saves === 1, menu);
  await shot('1-menu');
  const t0 = Date.now();
  await page.locator('button.continue').click();
  await until(async () => (await shell())?.screen === 'Loading', 10_000).then((ok) => check('Continue opens the loading screen', !!ok, null));
  await gameUp();
  upAt = Date.now();
  opened = true;
  check(`the game is up: \`.hud-root\`, the loading screen gone (${Date.now() - t0} ms from Continue)`, true);
  await wait(3000);
  await page.mouse.move(800, 420);
  await shot('1-game');
});
if (!opened) {
  console.log(logs.slice(-20).join('\n'));
  await browser.close();
  files.stop(true);
  server.stop();
  process.exit(1);
}

// ---- 2. Session and HUD ----
await part('session and HUD', async () => {
  const a = await session();
  await wait(1500);
  const b = await session();
  check('the clock runs', b.minute > a.minute && b.household === 'Novak', [a.minute, b.minute, b.household]);
  await page.keyboard.press('2');
  // (Both read together: a view the simulation sent before it had the key shows the speed before it for a moment, as
  // the TS's `game.speed = ui.speed` does; on the main thread under load that moment was once longer than 4 s.)
  const fast = await until(async () => (await page.locator('.speeds button[aria-pressed=true]').getAttribute('aria-label'))?.includes('(2)') && (await session()).speed === 2, 10_000);
  check('the speed key 2 moves `.speeds button[aria-pressed]`', !!fast, await session().then((s) => s.speed));
  await shot('2-speed');
  await page.keyboard.press(' ');
  await wait(600);
  const held = await session();
  await wait(1200);
  check('Space holds time', (await session()).minute === held.minute, held.minute);
  await page.keyboard.press('1');
  // A card: the resident's panel.
  const name = await page.locator('.strip .card .main .name').first().textContent();
  await page.locator('.strip .card .main').first().click();
  check(`a card opens ${name}'s panel`, !!(await until(async () => (await page.getByRole('region', { name }).count()) > 0, 5000)), name);
  await wait(500);
  await shot('2-panel');
  await page.keyboard.press('Escape');
  // The planner over the game.
  await page.getByRole('button', { name: 'Planner', exact: true }).click();
  const planner = page.getByRole('dialog', { name: 'Planner' });
  await planner.waitFor({ timeout: 5000 }).then(() => check("the bar's Planner button opens the planner over the game", true), () => check("the bar's Planner button opens the planner", false, null));
  const who = await page.evaluate(() => window.__osw.sims().then((all) => all.find((s) => s.name?.startsWith('Zoe'))?.id ?? 1));
  const before = (await hook('__osw.plan', who))?.routines?.length ?? 0;
  await planner.getByRole('button', { name: 'Zoe', exact: true }).click();
  await wait(300);
  await planner.getByRole('button', { name: 'Read & study' }).click();
  // (Sunday evening: nobody works then.)
  const cal = await page.locator('#mirror [aria-label=Calendar]').boundingBox();
  const view = await page.locator('#mirror [role=group][aria-label=Week]').boundingBox();
  await page.mouse.click(cal.x + (cal.width / 7) * 6.5, view.y + view.height - 70);
  await wait(400);
  await shot('2-planner');
  const sent = await until(async () => ((await hook('__osw.plan', who))?.routines?.length ?? 0) > before, 6000);
  check('a block put on the week reaches the simulation', !!sent, [before, (await hook('__osw.plan', who))?.routines]);
  await page.keyboard.press('Escape');
  await wait(500);
  const s = await session();
  check('Escape closes the planner, and nothing else opens', (await planner.count()) === 0 && s.plannerOpen === false && s.pauseMenu === false, s);
});

// ---- 3. Build mode: buy, move, walls, paint ----
let chair = null;
await part('Build mode', async () => {
  // The ground storey (the save opens on the storey its first resident is on).
  for (let i = 0; i < 3 && (await session()).storey > 0; i++) {
    await page.keyboard.press('PageDown');
    await wait(400);
  }
  check('PageDown: the ground storey in view', (await session()).storey === 0, (await session()).storey);
  // (The steps below were laid out from the default orbit's side; a continued game opens from the side the TS's does.)
  await hook('__camera', { alpha: -Math.PI * 0.62 });
  const home = await hook('__osw.home');
  await page.mouse.move(800, 300);
  await page.keyboard.press('b');
  await dock('Furnish').waitFor({ timeout: 10_000 });
  await wait(700);
  await page.getByRole('complementary', { name: 'Tip' }).getByRole('button', { name: 'Got it' }).click({ timeout: 3000 }).catch(() => {});
  await hook('__controls.lookAt', home.x + home.w / 2, home.z + 2.5);
  await wait(1000);
  await still();
  const funds0 = (await session()).funds;
  const count0 = (await hook('__osw.objects')).length;
  // Buy: a dining chair from the catalog, put down where its ghost fits in the garden.
  const search = page.getByRole('searchbox').first();
  await search.fill('dining chair');
  await wait(600);
  const tile = page.locator('[class="card"][aria-label^="Dining Chair"], [class="card"][aria-label^="Dining chair"]').first();
  const tileName = await tile.getAttribute('aria-label').catch(() => null);
  await tile.click();
  await dock('In hand').waitFor({ timeout: 5000 }).then(() => check(`a catalog tile puts it in hand (${tileName})`, true), () => check('a catalog tile puts it in hand', false, tileName));
  await page.mouse.move(800, 300);
  await still();
  let spot = null;
  for (let z = home.z + 1; z < home.z + 5 && !spot; z++) {
    for (let x = home.x + 1; x < home.x + home.w - 1 && !spot; x++) {
      await move(x + 0.5, z + 0.5);
      const p = await hook('__osw.buildPreview');
      if (p.ghost?.valid && p.ghost.x === x && p.ghost.z === z) spot = [x, z];
    }
  }
  check('its ghost follows the pointer and fits somewhere in the garden', !!spot, await hook('__osw.buildPreview'));
  await shot('3-ghost');
  await click(spot[0] + 0.5, spot[1] + 0.5);
  chair = await until(async () => (await hook('__osw.objects')).find((o) => o.x === spot[0] && o.z === spot[1] && /chair/i.test(o.def)));
  const funds1 = (await session()).funds;
  check(`a click buys it there; the money goes ($${funds0} → $${funds1})`, !!chair && funds1 < funds0 && (await hook('__osw.objects')).length === count0 + 1, [chair, funds0, funds1]);
  await page.keyboard.press('Escape');
  await wait(1500);
  // Move: picked up, put down two tiles on.
  await click(spot[0] + 0.5, spot[1] + 0.5, 0.4);
  const picked = await until(async () => ((await hook('__osw.build')).placing?.objectId === chair?.id ? true : null), 4000);
  check('a click on it picks it up', !!picked, (await hook('__osw.build')).placing);
  let to = null;
  for (const [dx, dz] of [[2, 0], [-2, 0], [0, 2], [2, 1], [1, 2], [3, 0]]) {
    await move(spot[0] + dx + 0.5, spot[1] + dz + 0.5);
    const p = await hook('__osw.buildPreview');
    if (p.ghost?.valid && p.ghost.x === spot[0] + dx && p.ghost.z === spot[1] + dz) {
      to = [spot[0] + dx, spot[1] + dz];
      break;
    }
  }
  await click(to[0] + 0.5, to[1] + 0.5);
  const moved = await until(async () => (await hook('__osw.objects')).find((o) => o.id === chair?.id && o.x === to[0] && o.z === to[1]));
  check('a click puts it down elsewhere', !!moved, (await hook('__osw.objects')).find((o) => o.id === chair?.id));
  chair = moved ?? chair;
  // What the simulation refuses is told: a chair sent onto the stairs.
  const household = (await hook('__world')).households?.find((h) => h.player)?.id ?? 0;
  const stairs = (await hook('__osw.objects')).find((o) => o.def === 'stairs' && o.x >= home.x && o.x < home.x + home.w && o.z >= home.z && o.z < home.z + home.d);
  await hook('__osw.send', { type: 'buy', household, object: 'diningChair', at: [stairs.x, stairs.z, 0] });
  const refused = await until(async () => (await session()).toasts?.[0] ?? null, 5000);
  const told = refused ? await page.getByText(refused, { exact: true }).first().waitFor({ timeout: 3000 }).then(() => true, () => false) : false;
  check(`what the simulation refuses is told in a toast ("${refused}")`, told, [refused, (await session()).toasts]);
  await page.keyboard.press('Escape');
  await wait(800);
  await shot('3-bought-moved');
  // Walls: the Construct tab's Wall tool, a run of three dragged along the garden's row.
  await tab('Construct').click();
  await dock('Construct').waitFor({ timeout: 5000 });
  // (The mirror follows the screens at 10 Hz: a press at once would land where the taller Furnish dock had its tip,
  // on the lawn, and a click there with the Wall tool starts a run.)
  await wait(700);
  await page.getByRole('complementary', { name: 'Tip' }).getByRole('button', { name: 'Got it' }).click({ timeout: 3000 }).catch(() => {});
  await wait(400);
  await radio('Build tool', 'Wall').click();
  await page.mouse.move(800, 300);
  await still();
  const row = to[1] === spot[1] ? spot[1] + 2 : spot[1] + 3;
  const walls0 = (await hook('__osw.lot')).walls.length;
  const run = [home.x + 2, home.x + 5];
  const pose = JSON.stringify(await hook('__camera'));
  await move(run[0], row);
  await page.mouse.down();
  for (let k = 1; k <= 6; k++) await move(run[0] + ((run[1] - run[0]) * k) / 6, row);
  const shown = await hook('__osw.buildPreview');
  await shot('3-wall-drag');
  await page.mouse.up();
  check('the camera stands still while the wall is drawn (the left button is the tool\'s)', JSON.stringify(await hook('__camera')) === pose, [pose, await hook('__camera')]);
  const walls = await until(async () => ((await hook('__osw.lot')).walls.length >= walls0 + 3 ? (await hook('__osw.lot')).walls : null));
  check(`a drag with the Wall tool previews a run (${shown.edges} edges) and the release builds it`, shown.edges === 3 && !!walls, [shown, walls0, (await hook('__osw.lot')).walls.length, logs.filter((l) => l.includes('sim:')).slice(-2)]);
  await wait(1200);
  // Paint: the Paint tool dragged along the new wall's face.
  await radio('Build tool', 'Paint').click();
  await wait(300);
  const covers = page.getByRole('radiogroup', { name: /Paint|Wall covering|Covering/ }).getByRole('radio');
  if ((await covers.count()) > 3) await covers.nth(3).click();
  await page.mouse.move(800, 300);
  await still();
  const looks0 = JSON.stringify(await hook('__osw.wallLooks'));
  const undo0 = (await session()).undoSteps;
  await move(run[0] + 0.5, row + 0.2);
  await page.mouse.down();
  for (let k = 1; k <= 6; k++) await move(run[0] + 0.5 + (2 * k) / 6, row + 0.2);
  const painting = await hook('__osw.buildPreview');
  await page.mouse.up();
  const painted = await until(async () => (JSON.stringify(await hook('__osw.wallLooks')) !== looks0 ? true : null));
  check(`the Paint tool dragged along it paints its faces (${painting.paint} previewed)`, painting.paint >= 1 && !!painted, [painting, logs.filter((l) => l.includes('sim:')).slice(-2)]);
  await wait(1200);
  await shot('3-wall-painted');
  // Undo takes the paint back.
  await page.getByRole('button', { name: 'Undo' }).click();
  const undone = await until(async () => (JSON.stringify(await hook('__osw.wallLooks')) === looks0 ? true : null));
  check('Undo takes the paint back', !!undone && undo0 >= 1, [undo0, (await session()).undoSteps]);
  await wait(800);
  await shot('3-undone');
  await page.keyboard.press('Escape');
  await tab('Live').click();
  const live = await until(async () => ((await session()).mode === 'live' ? true : null), 3000);
  check('back in Live, time runs again', !!live, [(await session()).mode, await page.getByRole('tab', { name: 'Live', exact: true }).getAttribute('aria-selected'), (await hook('__osw.build')).tool]);
});

// ---- 4. Saves: save, export, import, load ----
await part('saves', async () => {
  // The page left (hidden): the game autosaves, at most once a minute (so not before the game's first minute is over).
  await wait(Math.max(0, 62_000 - (Date.now() - upAt)));
  {
    const before = (await shell()).saves;
    await page.evaluate(() => {
      Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    const kept = await until(async () => {
      const metas = await page.evaluate(() => new Promise((resolve) => {
        const open = indexedDB.open('open-sims-wasm');
        open.onsuccess = () => {
          const all = open.result.transaction('meta').objectStore('meta').getAll();
          all.onsuccess = () => resolve(all.result.map((m) => ({ id: m.id, autosave: m.autosave, savedAt: m.savedAt })));
          all.onerror = () => resolve([]);
        };
        open.onerror = () => resolve([]);
      }));
      return metas.find((m) => m.autosave && String(m.id).startsWith('autosave:')) ?? null;
    }, 15_000);
    await page.evaluate(() => {
      delete document.hidden;
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await wait(800);
    check('the page hidden: the game autosaves as it is left', !!kept, [before, kept]);
  }
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 });
  await page.getByRole('button', { name: 'Save game' }).click();
  const name = page.getByRole('textbox', { name: 'Save name' });
  await name.waitFor();
  await name.fill('Fit check');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await page.getByText('Game saved').waitFor({ timeout: 30_000 }).then(() => check('Save game writes a slot', true), () => check('Save game writes a slot', false, null));
  await page.getByRole('button', { name: 'Load game' }).click();
  await page.getByRole('dialog', { name: 'Load game' }).waitFor();
  await wait(600);
  await shot('4-load-game');
  const download = page.waitForEvent('download', { timeout: 20_000 });
  await page.getByRole('button', { name: 'Export' }).first().click();
  const d = await download;
  const file = join(shots, d.suggestedFilename());
  await d.saveAs(file);
  const got = JSON.parse(readFileSync(file, 'utf8'));
  check(`Export downloads the save as a file (${d.suggestedFilename()})`, got.kind === 'idyll-lives-save' && got.name === 'Fit check' && got.data.length > 100_000, { name: got.name, kind: got.kind });
  // Its picture: the Rust client's own (the game's view as it was saved), not the one the TS client's save came with.
  const tsPicture = await page.evaluate(() => new Promise((resolve) => {
    const open = indexedDB.open('open-sims-wasm');
    open.onsuccess = () => {
      const get = open.result.transaction('meta').objectStore('meta').get('ts-slot');
      get.onsuccess = () => resolve(get.result?.thumbnail ?? null);
      get.onerror = () => resolve(null);
    };
    open.onerror = () => resolve(null);
  }));
  check('the save has a picture of its own (a JPEG of the game as it was saved)', /^data:image\/jpeg;base64,/.test(got.thumbnail ?? '') && got.thumbnail.length > 2000 && got.thumbnail !== tsPicture, [got.thumbnail?.slice(0, 40), got.thumbnail?.length, tsPicture?.length]);
  if (got.thumbnail) writeFileSync(join(shots, '4-save-picture.jpg'), Buffer.from(got.thumbnail.split(',')[1], 'base64'));
  const listed = (await shell()).saves;
  const chooser = page.waitForEvent('filechooser', { timeout: 20_000 });
  await page.getByRole('button', { name: 'Import a save…' }).click();
  await (await chooser).setFiles(file);
  const more = await until(async () => ((await shell()).saves > listed ? true : null), 60_000);
  check('the exported file imports again (checked by the simulation)', !!more, [listed, (await shell()).saves]);
  await shot('4-imported');
  // Load the saved slot: the game goes on with what was built.
  const rows = page.getByRole('dialog', { name: 'Load game' }).getByRole('button', { name: 'Load', exact: true });
  await wait(800);
  await rows.first().click();
  const loading = await until(async () => (await shell())?.screen === 'Loading', 10_000);
  check('Load in the pause menu opens the loading screen', !!loading, await shell());
  await until(async () => (await shell())?.screen === 'Game', 180_000);
  await gameUp();
  await wait(2500);
  const there = (await hook('__osw.objects')).find((o) => o.def === chair?.def && o.x === chair?.x && o.z === chair?.z);
  const walls = (await hook('__osw.lot')).walls.length;
  if (chair) check('Load opens it: the game goes on with the chair where it was put', !!there, [chair, walls]);
  const a = await session();
  await wait(1500);
  check('and it plays', (await session()).minute > a.minute, a.minute);
  await shot('4-loaded');
});

// ---- 5. Settings over the game, applied to the game being played ----
const voicesWanted = !args.includes('--no-voices');
await part('settings', async () => {
  const clock = () => page.locator('.clock').first().textContent();
  const was = await clock();
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 });
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('dialog', { name: 'Settings' }).waitFor();
  await page.getByRole('tab', { name: 'Interface' }).click();
  const before = await page.getByRole('switch', { name: '24-hour clock' }).getAttribute('aria-checked');
  await page.getByRole('switch', { name: '24-hour clock' }).click();
  await wait(300);
  const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('open-sims-wasm.settings') ?? '{}'));
  check('a setting changed over the game is stored', String((await stored()).clock24h) !== before, [(await stored()).clock24h, before]);
  // The master volume: by its slider's keys.
  await page.getByRole('tab', { name: 'Audio' }).click();
  const slider = page.getByRole('slider', { name: 'Master volume' });
  await slider.focus();
  for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
  await wait(300);
  const volume = (await stored()).masterVolume;
  if (voicesWanted) {
    await page.getByRole('tab', { name: 'Voices' }).click();
    const on = page.getByRole('switch', { name: 'Resident voices' });
    if ((await on.getAttribute('aria-checked')) !== 'true') await on.click();
    await wait(300);
    const subtitles = page.getByRole('switch', { name: 'Subtitles' });
    if ((await subtitles.getAttribute('aria-checked')) !== 'true') await subtitles.click();
    await wait(300);
    check('Resident voices and Subtitles switched on, stored', (await stored()).voices === true && (await stored()).subtitles === true, await stored());
  }
  await shot('5-settings');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Resume' }).click();
  await wait(800);
  const now = await clock();
  check(`the HUD's clock takes the 24-hour setting at once (${was} → ${now})`, /[ap]m/i.test(was ?? '') !== /[ap]m/i.test(now ?? ''), [was, now]);
  await page.mouse.click(800, 450);
  await wait(500);
  const master = await until(async () => {
    const m = (await stats()).sound?.master;
    return m !== undefined && Math.abs(m - volume) < 0.02 ? m : null;
  }, 8000);
  check(`the mixer takes the master volume (${volume})`, volume < 1 && master !== null, [volume, (await stats()).sound]);
});

// ---- 6. Sound ----
await part('sound', async () => {
  await page.keyboard.press('2');
  const sound = await until(async () => {
    const s = await stats();
    return s.sound?.running && s.sound.ctx === 'Running' && s.sound.records > 0 && s.sound.errors === 0 ? s.sound : null;
  }, 20_000);
  check('the mixer runs in the worklet, records sent, no bad record', !!sound, (await stats()).sound);
  const world = await until(async () => {
    const w = await hook('__osw.sound');
    return w && (Object.keys(w.loops ?? {}).length > 0 || (w.steps?.recent?.length ?? 0) > 0 || (w.outside?.driving ?? 0) > 0) ? w : null;
  }, 30_000);
  check(`the world's sounds play (loops ${Object.keys(world?.loops ?? {}).join(',') || 'none'}, ${world?.steps?.recent?.length ?? 0} steps, ${world?.outside?.driving ?? 0} cars driving)`, !!world, await hook('__osw.sound'));
  await page.keyboard.press('1');
});

// ---- 7. Voices: a line with lip-sync and its subtitle ----
if (voicesWanted) {
  await part('voices', async () => {
    const voices = () => page.evaluate(() => window.__voices.stats()).catch(() => null);
    const ready = await until(async () => ((await voices())?.services?.voice === 'Ready' ? voices() : null), 120_000);
    check('voices switched on in Settings: the speech loads in the ML worker', ready?.services?.voice === 'Ready', [await voices(), logs.slice(-6)]);
    // One of the household walked out onto the lawn (a player's "Walk here"), on the ground storey: their face is
    // drawn clear of the house (the save opens with the household upstairs).
    for (let i = 0; i < 3 && (await session()).storey > 0; i++) {
      await page.keyboard.press('PageDown');
      await wait(400);
    }
    const home = await hook('__osw.home');
    const sims = await page.evaluate(() => window.__osw.sims());
    const mine = sims.filter((s) => s.plot === home.id && s.away === null);
    const spot = [home.x + 3.5, home.z + 3.5];
    for (const s of mine) await hook('__controls.walkTo', s.id, spot[0], spot[1]);
    await page.keyboard.press('3');
    const near = (s) => s.pos && Math.hypot(s.pos[0] - spot[0], s.pos[1] - spot[1]) < 2.5;
    const who = await until(async () => (await page.evaluate(() => window.__osw.sims())).find((s) => mine.some((m) => m.id === s.id) && near(s)), 90_000);
    await page.keyboard.press('1');
    check(`"Walk here": one of the household comes out onto the lawn (${who?.name})`, !!who, (await page.evaluate(() => window.__osw.sims())).filter((s) => mine.some((m) => m.id === s.id)));
    let done = null;
    for (const s of who ? [who] : mine) {
      await hook('__controls.follow', s.id);
      await wait(900);
      for (let i = 0; i < 10; i++) {
        await page.mouse.move(800, 450);
        await page.mouse.wheel(0, -400);
        await wait(40);
      }
      await wait(1200);
      const text = `Oh look, ${s.name.split(' ')[0]}, the apples by the fence are ripe at last.`;
      await page.evaluate(([id, t]) => window.__voices.say(id, t), [s.id, text]);
      if (!(await until(async () => ((await voices())?.mouths?.includes(s.id) ? true : null), 15_000))) continue;
      const segs = new Set();
      let speaking = 0;
      let bubble = null;
      for (let i = 0; i < 25; i++) {
        const v = await voices();
        v?.mouths?.forEach((row, k) => row === s.id && segs.add(v.segments[k]));
        speaking = Math.max(speaking, (await hook('__osw.mix'))?.speaking ?? 0);
        const o = (await stats()).overlays;
        if (!bubble && o.bubbleTexts?.some((t) => text.startsWith(t)) && o.bubblesOnScreen > 0) {
          bubble = o;
          await wait(450);
          await shot('7-subtitle');
        }
        await wait(80);
      }
      const ended = await until(async () => ((await voices())?.speaking === 0 ? true : null), 20_000);
      await wait(2500);
      const after = (await stats()).overlays;
      if (!done || segs.size > done.segs) done = { name: s.name, segs: segs.size, speaking, bubble, ended, after };
      if (segs.size >= 3 && bubble) break;
    }
    await hook('__controls.follow', null);
    check(`a resident on screen says a line (${done?.name ?? 'nobody drawn'}): the clip on the voices' bus`, done?.speaking > 0, done);
    check(`lip-sync: their mouth goes through the line's shapes (${done?.segs})`, done?.segs >= 3, done);
    check('the subtitle: the line in their speech bubble while it plays', !!done?.bubble, done);
    check('the line ends, the bubble goes', !!done?.ended && !(done.after.bubbleTexts ?? []).length, done?.after);
  });
}

const bad = logs.filter((l) => /WebGPU:|panicked|mirror:|pageerror/.test(l));
check('no WebGPU message, panic or mirror error in the console', bad.length === 0, bad.slice(0, 5));

// ---- 8. And back: the TS client continues the Rust client's save ----
if (!args.includes('--no-back')) {
  await part('back', async () => {
    await page.getByRole('button', { name: 'Pause menu' }).click();
    await page.getByRole('dialog', { name: 'Pause menu' }).waitFor({ timeout: 10_000 });
    // (The menu comes in over 320 ms: a press while it moves is a hover, not a click.)
    await wait(700);
    await page.getByRole('button', { name: 'Quit to main menu' }).click();
    await page.getByRole('button', { name: 'Save and quit' }).click();
    await until(async () => (await shell())?.screen === 'Menu', 30_000);
    await page.goto(`${server.url}/`);
    await page.locator('button.continue').waitFor({ timeout: 120_000 });
    await page.locator('button.continue').click();
    await gameUp(240_000);
    await wait(2000);
    const there = await page.evaluate((c) => (window.__osw && c ? window.__osw.objects().some((o) => o.def === c.def && o.x === c.x && o.z === c.z) : null), chair);
    await shot('8-ts-continues');
    check("the TS client's Continue opens the Rust client's save: its HUD up", true);
    if (there !== null) check('with the chair the Rust client put down', there === true, chair);
  });
}

await browser.close();
files.stop(true);
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
