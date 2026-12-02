/**
 * Debug reports off the game on the Rust client (D-02C; `/rs/`, a bench build: `cargo client-loader --dev --bench`; `cargo
 * assets`' output in web/.assets/out; a server with the `/__debug/*` endpoints: `cargo serve`): F8 on the main menu (the
 * TS's `basicReport`: no save, no `newgame.json`), F8 on each of New game's five steps (`newgame.json` with that step),
 * each step's report reopened with `?debugReport=<name>` (step 1 at step 1 with its land, the others at step 2 with
 * the land and layout they had, nothing made again), a game's report (F8 in the game) reopened into its game, and the
 * crash screen's "Save a debug report" with no client left (the client's log in it). The reports' files are read in
 * this checkout's `debug-reports/` and removed after.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-reports.mjs --url http://localhost:5791 [--thread main] [--headed] [--keep]
 *
 * Both clients write one form (the TS's `pack` graph, U-08E): the Rust client's step 1 and 2 reports are opened in the TS
 * client (`/`, the same dev server) and a TS report of each in the Rust client.
 *
 * A line a check; exits non-zero when one fails.
 */
import { existsSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5791')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const opt = `opt=${encodeURIComponent(`http://localhost:${files.port}/`)}${flag('thread', 'worker') === 'main' ? '&thread=main' : ''}`;

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 600)}`}`);
};
const reports = join(ROOT, 'debug-reports');
const listed = () => new Set(existsSync(reports) ? readdirSync(reports) : []);
const made = [];
const FIELDS = ['note', 'version', 'commit', 'createdAt', 'url', 'userAgent', 'screen', 'gpu', 'renderer', 'threads', 'settings', 'camera', 'ui', 'log', 'saveMeta'];

const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
const logs = [];
/** The page's log lines up to the crash on purpose (its trap is no failure). */
let crashAt = Infinity;
let page;
const open = async (query) => {
  await page?.close();
  page = await context.newPage();
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  await page.goto(`${server.url}/rs/?${opt}${query ? `&${query}` : ''}`);
};
/** F8 pressed; the new report's folder, its report and its `newgame.json` (null: none) once its toast says where. */
const report = async (press = () => page.keyboard.press('F8')) => {
  // (The dev server names a report by its second: two in one second would be one folder.)
  await page.waitForTimeout(1100);
  const had = listed();
  await press();
  for (let i = 0; i < 200; i++) {
    const dir = [...listed()].find((n) => !had.has(n) && existsSync(join(reports, n, 'report.json')));
    if (dir) {
      await page.waitForTimeout(300);
      made.push(dir);
      const at = join(reports, dir);
      const ng = join(at, 'newgame.json');
      return {
        dir,
        report: JSON.parse(readFileSync(join(at, 'report.json'), 'utf8')),
        newGame: existsSync(ng) ? JSON.parse(readFileSync(ng, 'utf8')) : null,
        save: existsSync(join(at, 'save.txt')),
        shot: existsSync(join(at, 'screenshot.jpg')),
      };
    }
    await page.waitForTimeout(100);
  }
  return null;
};
const toast = () => page.evaluate(() => [...document.querySelectorAll('[role="status"], .toast, .error')].map((e) => e.textContent).join(' | '));
const enabled = (re, ms = 120_000) =>
  page
    .waitForFunction((src) => [...document.querySelectorAll('button')].some((b) => new RegExp(src).test(b.textContent ?? '') && !b.disabled), re.source, { timeout: ms, polling: 100 })
    .then(() => true, () => false);
const eyebrow = () => page.evaluate(() => document.querySelector('.side .head .eyebrow')?.textContent ?? '');
const menu = () => page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
const STEPS = ['land', 'streets', 'town', 'household', 'home'];
const WORDS = { land: 'Step 1 of 5 · Land', streets: 'Step 2 of 5 · Streets & zones' };

try {
  await open('');
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
  await open('');
  await menu();
  await page.waitForTimeout(800);

  // The main menu: the TS's `basicReport`.
  const m = await report();
  check('F8 on the menu keeps a report with the TS\'s fields', m && FIELDS.every((k) => k in m.report) && m.report.ui.screen === 'menu' && m.report.camera === null && m.report.saveMeta.id === 'debug', m && { keys: Object.keys(m.report), ui: m.report.ui });
  check('… without a save or a new game part', m && !m.save && m.newGame === null, m && { save: m.save, newGame: m.newGame });
  check('… and says where it went', /Debug report saved: debug-reports\//.test(await toast()), await toast());

  // New game's five steps, a report on each.
  const step = {};
  await page.getByText('New game', { exact: true }).click();
  check('step 1: the land made', await enabled(/Lay out the streets/));
  step.land = await report();
  await page.getByRole('button', { name: /Lay out the streets/ }).click();
  check('step 2: the layout proposed', await enabled(/Build the town/));
  step.streets = await report();
  await page.getByRole('button', { name: /Build the town/ }).click();
  check('step 3: the town built', await enabled(/Choose a household/));
  step.town = await report();
  await page.getByRole('button', { name: /Choose a household/ }).click();
  await page.waitForFunction(() => document.querySelectorAll('.offer .card[data-home]').length > 0, null, { timeout: 60_000, polling: 50 });
  step.household = await report();
  await page.locator('.offer .card[data-home] .go').first().click();
  await page.waitForFunction(() => !!document.querySelector('.btn.move-in:not(:disabled)'), null, { timeout: 30_000, polling: 100 });
  step.home = await report();
  for (const s of STEPS) {
    const r = step[s];
    const ng = r?.newGame;
    check(`F8 on step ${s}: report.json and newgame.json (step ${s}, the code, the land${s === 'land' ? '' : ' and the layout'})`, ng && ng.v === 1 && ng.step === s && /^[a-z]+-/.test(ng.code) && ng.chosen && ng.state?.root?.land?.key && (s === 'land' || ng.state.root.layout?.key) && r.report.ui.screen === s && !r.save, ng ? { step: ng.step, code: ng.code, land: !!ng.state?.root?.land, layout: !!ng.state?.root?.layout, ui: r.report.ui } : r);
  }
  check('steps 3 to 5\'s reports have a picture of the stage', ['town', 'household', 'home'].every((s) => step[s]?.shot), STEPS.map((s) => step[s]?.shot));
  // (Step 1's land, and the lands the layout's drafts were laid on: each block once, the plan's shared by the proposal.)
  check('each land is written once, as the town file codes it', STEPS.every((s) => { const b = step[s]?.newGame?.state?.blobs ?? []; return b.length >= 1 && b.length <= 4 && new Set(b.map((x) => JSON.stringify(x))).size === b.length; }), STEPS.map((s) => step[s]?.newGame?.state?.blobs?.length));

  // Each step's report reopened: step 1's at step 1, the others at step 2, their world as it was (nothing made again).
  for (const s of STEPS) {
    const r = step[s];
    if (!r) continue;
    await open(`debugReport=${encodeURIComponent(r.dir)}`);
    const at = s === 'land' ? 'land' : 'streets';
    const opened = await page.waitForFunction((w) => document.querySelector('.side .head .eyebrow')?.textContent === w, WORDS[at], { timeout: 120_000, polling: 100 }).then(() => true, () => false);
    const ready = await enabled(at === 'land' ? /Lay out the streets/ : /Build the town/, 60_000);
    const heard = await page.evaluate(() => window.__shell?.setup ?? null);
    const code = await page.evaluate(() => document.querySelector('.code input, input.code')?.value ?? null).catch(() => null);
    check(`?debugReport= of step ${s} opens New game at ${at}, its world there without making it again`, opened && ready && heard?.making == null, { opened, ready, eyebrow: await eyebrow(), heard });
    const again = await report();
    check(`… and F8 there writes the same state (${s})`, again?.newGame && again.newGame.code === r.newGame.code && again.newGame.state.root.land.key === r.newGame.state.root.land.key && (at === 'land' || again.newGame.state.root.layout.key === r.newGame.state.root.layout.key), { was: r.newGame.code, now: again?.newGame?.code, code });
  }

  // One form for both clients (U-08E): the Rust client's step 1 and 2 reports open in the TS client, and the TS's in
  // the Rust client, at their step with their world, nothing made again.
  const ts = async (query) => {
    await page?.close();
    page = await context.newPage();
    page.on('console', (m) => logs.push(m.text()));
    page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
    await page.goto(`${server.url}/${query ? `?${query}` : ''}`);
  };
  const atStep = async (at) => {
    const opened = await page.waitForFunction((w) => document.querySelector('.side .head .eyebrow')?.textContent === w, WORDS[at], { timeout: 120_000, polling: 100 }).then(() => true, () => false);
    const ready = await enabled(at === 'land' ? /Lay out the streets/ : /Build the town/, 60_000);
    // (Nothing made again: no making panel once it is there.)
    const making = await page.evaluate(() => !!document.querySelector('.making'));
    return { opened, ready, making, eyebrow: await eyebrow() };
  };
  for (const s of ['land', 'streets']) {
    if (!step[s]) continue;
    await ts(`debugReport=${encodeURIComponent(step[s].dir)}`);
    const got = await atStep(s);
    check(`the Rust client's step ${s} report opens in the TS client at ${s}`, got.opened && got.ready && !got.making, got);
  }
  await ts('');
  await menu();
  await page.waitForTimeout(800);
  await page.getByText('New game', { exact: true }).click();
  const tsSteps = {};
  if (await enabled(/Lay out the streets/)) tsSteps.land = await report();
  await page.getByRole('button', { name: /Lay out the streets/ }).click();
  if (await enabled(/Build the town/)) tsSteps.streets = await report();
  for (const s of ['land', 'streets']) {
    const r = tsSteps[s];
    // (The TS's step 1 has its land as on screen, `shown`, until it is taken on.)
    const landKey = (ng) => (ng?.state?.root?.land ?? ng?.state?.root?.shown)?.key;
    check(`the TS client's step ${s} report in the shared form`, landKey(r?.newGame), r?.newGame && Object.keys(r.newGame.state ?? {}));
    if (!r) continue;
    await open(`debugReport=${encodeURIComponent(r.dir)}`);
    const got = await atStep(s);
    check(`… opens in the Rust client at ${s}`, got.opened && got.ready && !got.making, got);
    const again = await report();
    check(`… and F8 there writes the TS's keys again (${s})`, again?.newGame && again.newGame.code === r.newGame.code && landKey(again.newGame) === landKey(r.newGame) && (s === 'land' || again.newGame.state.root.layout?.key === r.newGame.state.root.layout?.key), { was: r.newGame.code, now: again?.newGame?.code, keys: [landKey(again?.newGame), landKey(r.newGame)] });
  }

  // A game's report (F8 in the game) reopened into its game.
  await open('');
  await menu();
  await page.getByText('New game', { exact: true }).click();
  for (const re of [/Lay out the streets/, /Build the town/, /Choose a household/]) {
    await enabled(re);
    await page.getByRole('button', { name: re }).click();
  }
  await page.waitForFunction(() => document.querySelectorAll('.offer .card[data-home]').length > 0, null, { timeout: 60_000, polling: 50 });
  await page.locator('.offer .card[data-home] .go').first().click();
  await page.waitForFunction(() => !!document.querySelector('.btn.move-in:not(:disabled)'), null, { timeout: 30_000, polling: 100 });
  await page.locator('.btn.move-in').click();
  const up = () => page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 100 }).then(() => true, () => false);
  check('Move in: in the game', await up());
  await page.waitForTimeout(1500);
  // (The camera at rest first: on the main thread its glide home still eases 1.5 s in.)
  for (let i = 0, was = ''; i < 40; i++) {
    const now = JSON.stringify(await page.evaluate(async () => await window.__camera?.()).catch(() => null));
    if (now === was) break;
    was = now;
    await page.waitForTimeout(300);
  }
  const g = await report();
  check('F8 in the game: its report with its save', g && g.save && g.newGame === null && g.report.camera?.radius > 0, g && { save: g.save, camera: g.report.camera });
  const household = await page.evaluate(() => window.__osw?.session?.().household).catch(() => null);
  await open(`debugReport=${encodeURIComponent(g.dir)}`);
  check('?debugReport= of a game\'s report opens its game', await up());
  await page.waitForTimeout(1500);
  const back = await page.evaluate(() => ({ household: window.__osw?.session?.().household, camera: window.__camera?.() })).then(async (v) => ({ household: v.household, camera: await v.camera }), () => null);
  const cam = await page.evaluate(() => window.__camera()).catch(() => null);
  // (Within 1 cm / 0.01 rad: the camera may still be easing by a millimetre when F8 is pressed.)
  const near = (a, b) => Math.abs(a - b) < 1e-2;
  check('… the same household, the report\'s camera', back?.household === household && cam && near(cam.alpha, g.report.camera.alpha) && near(cam.radius, g.report.camera.radius), { back, cam, was: g.report.camera, household });

  // The crash screen, the client gone: its own report.
  crashAt = logs.length;
  await page.evaluate(() => window.__crash?.('render')).catch(() => {});
  const crashed = await page.waitForSelector('.crash', { timeout: 30_000 }).then(() => true, () => false);
  check('the crash screen is up', crashed);
  const c = await report(() => page.getByRole('button', { name: 'Save a debug report' }).click());
  check('the crash screen\'s "Save a debug report": the TS\'s fields, the client\'s log with its last words', c && FIELDS.every((k) => k in c.report) && c.report.ui.crash?.detail && c.report.log.some((e) => e.level === 'fatal') && !c.save, c && { keys: Object.keys(c.report), ui: c.report.ui, log: c.report.log.slice(-3) });
  check('… and says where it went', /Debug report saved: debug-reports\//.test(await page.locator('.crash .error').textContent()), await page.locator('.crash .error').textContent());
  // (The report was made as the client stopped: F8 keeps the same one, into the same folder, its name being its time.)
  await page.evaluate(() => (document.querySelector('.crash .error').textContent = ''));
  await page.keyboard.press('F8');
  const said = await page
    .waitForFunction(() => /Debug report saved: debug-reports\//.test(document.querySelector('.crash .error')?.textContent ?? ''), null, { timeout: 20_000, polling: 100 })
    .then(() => page.locator('.crash .error').textContent(), () => null);
  check('F8 on the crash screen keeps it too', said?.endsWith(c?.dir ?? '?'), said);
} finally {
  const bad = logs.slice(0, crashAt).filter((l) => /validation|uncaptured|pageerror|panicked/i.test(l));
  check('no WebGPU message or page error', bad.length === 0, bad.slice(0, 5));
  if (failed || process.env.LOGS) console.log(logs.slice(-40).join('\n'));
  if (!args.includes('--keep')) for (const d of made) rmSync(join(reports, d), { recursive: true, force: true });
  await browser.close();
  server.stop?.();
  files.stop();
}
process.exitCode = failed ? 1 : 0;
