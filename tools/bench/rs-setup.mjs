/**
 * New game's five steps on the Rust client (U-07; `/rs/`, a bench build: `cargo client-loader --dev --bench`; `cargo
 * assets`' output in web/.assets/out), by the selectors `create.mjs` and `land.mjs` use: the menu's New game, step 1
 * (the place grid's arrow keys, the land made), "Lay out the streets →" (step 2), "Build the town →" (step 3) and
 * "Build again", "Choose a household →" (step 4: the cards, every face drawn, "Show others", a card looked at), a card's
 * "Play →" (step 5: the homes to choose from, a house for sale chosen) and Move in, into the game: the household played
 * is the one chosen, in the home chosen. Steps 3 to 5 draw the town on the stage (U-07B). Times each stretch.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-setup.mjs [--port 5917] [--thread main] [--out <dir>] [--headed]
 *
 * Prints a line a check and a JSON line of the times; exits non-zero when one fails.
 */
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const thread = flag('thread', 'worker');
const out = flag('out', join(ROOT, 'bench-results/rs-setup'));
mkdirSync(out, { recursive: true });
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5917')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 500)}`}`);
};
const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const shot = (name) => page.screenshot({ path: join(out, `${name}.png`) });
/** A button whose words match `re` can be pressed (as `create.mjs` waits for the way on). */
const enabled = (re, ms = 120_000) =>
  page
    .waitForFunction((src) => [...document.querySelectorAll('button')].some((b) => new RegExp(src).test(b.textContent ?? '') && !b.disabled), re.source, { timeout: ms, polling: 100 })
    .then(() => true, () => false);
const eyebrow = () => page.evaluate(() => document.querySelector('.side .head .eyebrow')?.textContent ?? '');
const setup = () => page.evaluate(() => window.__shell?.setup ?? null);
const times = {};
/** The page's log lines from Move in on (said when a check fails). */
let movedIn = 0;
let t = Date.now();
const lap = (name) => {
  times[name] = Date.now() - t;
  t = Date.now();
};

try {
  await page.goto(`${server.url}/rs/?${query}`);
  await page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
  await page.waitForTimeout(800);
  t = Date.now();
  await page.getByText('New game', { exact: true }).click();
  check('step 1: the land made, its way on open', await enabled(/Lay out the streets/), await setup());
  lap('land');
  check('step 1 says its step', (await eyebrow()) === 'Step 1 of 5 · Land', await eyebrow());
  const places = await page.locator('.places [role="radio"]').count();
  check('nine places', places === 9, places);
  const figures = await page.evaluate(() => document.querySelector('.view .stats')?.textContent ?? '');
  check('the land in figures', /× .*water.*woods/.test(figures), figures);
  await shot('1-land');
  // An arrow key down the place grid: the place a row down, its land made (the making panel meanwhile).
  await page.locator('.places [role="radio"][aria-checked="true"]').focus();
  const making = page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 20 }).then(() => true, () => false);
  await page.keyboard.press('ArrowDown');
  await page.waitForTimeout(300);
  const chosen = await page.evaluate(() => [...document.querySelectorAll('.places [role="radio"]')].findIndex((b) => b.getAttribute('aria-checked') === 'true'));
  const focused = await page.evaluate(() => [...document.querySelectorAll('.places [role="radio"]')].indexOf(document.activeElement));
  check('ArrowDown chose the place a row down and moved the focus there', chosen === 3 && focused === 3, { chosen, focused });
  check('the making panel while its land is made', await making);
  check('its land made', await enabled(/Lay out the streets/));
  t = Date.now();
  await page.getByRole('button', { name: /Lay out the streets/ }).click();
  check('step 2: the layout proposed', await enabled(/Build the town/), await setup());
  lap('layout');
  check('step 2 says its step', (await eyebrow()) === 'Step 2 of 5 · Streets & zones', await eyebrow());
  await shot('2-layout');
  await page.getByRole('button', { name: /Build the town/ }).click();
  check('step 3: the town built', await enabled(/Choose a household/), await setup());
  lap('town');
  check('step 3 says its step', (await eyebrow()) === 'Step 3 of 5 · Build', await eyebrow());
  // (Step 3's own making panel gone first: the mirror tells a box's removal at its 10 Hz, the way on's `disabled` at
  // once, so the panel is still in the page up to 100 ms after the way on opened; seen then, it was taken for Build
  // again's and the lap read 14–41 ms: U-08E.)
  await page.waitForFunction(() => !document.querySelector('.making'), null, { timeout: 10_000, polling: 20 });
  const again = page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 20 }).then(() => true, () => false);
  t = Date.now();
  await page.getByRole('button', { name: /Build again/ }).click();
  check('Build again asks nothing with nothing tweaked', (await page.locator('[role="alertdialog"]').count()) === 0);
  check('the making panel while it is built again', await again);
  check('built again', await enabled(/Choose a household/));
  lap('buildAgain');
  await shot('3-town');
  await page.getByRole('button', { name: /Choose a household/ }).click();
  await page.waitForFunction(() => document.querySelectorAll('.offer .card[data-home]').length > 0, null, { timeout: 60_000, polling: 50 });
  lap('cards');
  const drawn = await page
    .waitForFunction(() => [...document.querySelectorAll('.offer .face')].every((f) => f.querySelector('img')), null, { timeout: 120_000, polling: 100 })
    .then(() => true, () => false);
  lap('faces');
  const offer = await page.evaluate(() => ({
    step: document.querySelector('.side .head .eyebrow')?.textContent ?? '',
    cards: [...document.querySelectorAll('.offer .card[data-home]')].map((c) => c.getAttribute('data-home')),
    faces: document.querySelectorAll('.offer .face').length,
    households: Number(/(\d+) households/.exec(document.querySelector('.view .stats')?.textContent ?? '')?.[1] ?? NaN),
  }));
  check('step 4 says its step', offer.step === 'Step 4 of 5 · Household', offer.step);
  check(`10 to 30 households offered (${offer.cards.length} of ${offer.households})`, offer.cards.length >= Math.min(10, offer.households) && offer.cards.length <= 30, offer);
  check(`every face drawn (${offer.faces})`, drawn && offer.faces > 0, offer.faces);
  await shot('4-households');
  await page.locator('.offer .card[data-home] .pick').nth(2).click();
  await page.waitForTimeout(600);
  const way = await page.evaluate(() => document.querySelector('.view .actions .btn.primary')?.textContent?.trim() ?? '');
  check('a card looked at names its household on the way on', /^Play the .+s →$/.test(way), way);
  await page.getByRole('button', { name: /Show others/ }).click();
  await page.waitForTimeout(600);
  const others = await page.evaluate(() => [...document.querySelectorAll('.offer .card[data-home]')].map((c) => c.getAttribute('data-home')));
  check('Show others offers others', others.length > 0 && !others.some((k) => offer.cards.includes(k)), others);
  // Step 5: the first card's Play, then Move in.
  const name = await page.locator('.offer .card[data-home] .go').first().getAttribute('aria-label');
  await page.locator('.offer .card[data-home] .go').first().click();
  await page.waitForFunction(() => !!document.querySelector('.btn.move-in:not(:disabled)'), null, { timeout: 30_000, polling: 100 });
  check('step 5 says its step', (await eyebrow()) === 'Step 5 of 5 · Home', await eyebrow());
  const move = await page.locator('.btn.move-in').textContent();
  check('Move in names the household', move === `${name} →`, [move, name]);
  await shot('5-home');
  // Step 5's homes to choose from (U-07B): their own first and chosen; a house for sale within their savings chosen.
  const rows = () =>
    page.evaluate(() =>
      [...document.querySelectorAll('.homes [role="option"]')].map((o) => {
        const r = o.getBoundingClientRect();
        // (In view: the panel scrolls on the canvas, not in the page.)
        return { key: o.getAttribute('data-home'), on: o.getAttribute('aria-selected'), cls: o.className, seen: r.height > 0 && r.bottom <= innerHeight && r.top >= 0 };
      }),
    );
  // (Closed beside the world, as the TS's: its header opens it.)
  const closed = page.locator('.list .toggle[aria-expanded="false"]');
  if (await closed.count()) {
    // (Last in the side panel: brought into its view by the wheel over it, the mirror giving a clipped element no size.)
    const panel = await page.locator('.side').first().boundingBox();
    for (let k = 0; k < 12 && !(await closed.boundingBox())?.height; k++) {
      if (panel) await page.mouse.move(panel.x + panel.width / 2, panel.y + panel.height / 2);
      await page.mouse.wheel(0, 300);
      await page.waitForTimeout(150);
    }
    await closed.click();
    await page.waitForFunction(() => document.querySelectorAll('.homes [role="option"]').length > 0, null, { timeout: 10_000, polling: 50 });
  }
  let listed = await rows();
  // (Opened at the panel's end: wheeled on till a home for sale is in view.)
  const side = await page.locator('.side').first().boundingBox();
  for (let k = 0; k < 12 && !listed.some((r) => r.seen && !/\b(own|dear)\b/.test(r.cls)); k++) {
    if (side) await page.mouse.move(side.x + side.width / 2, side.y + side.height / 2);
    await page.mouse.wheel(0, 300);
    await page.waitForTimeout(150);
    listed = await rows();
  }
  check(`step 5 lists the homes to choose from (${listed.length}), their own first and chosen`, listed.length > 1 && listed[0].on === 'true' && /\bown\b/.test(listed[0].cls), listed.slice(0, 3));
  // (A house if one is in view, else a flat.)
  const free = listed.filter((r) => r.seen && !/\b(own|dear)\b/.test(r.cls));
  const moveTo = args.includes('--stay') ? undefined : (free.find((r) => !r.key.includes(':')) ?? free[0]);
  if (moveTo) {
    await page.locator(`.homes [data-home="${moveTo.key}"]`).click();
    await page.waitForTimeout(600);
    const after = await rows();
    check('a home for sale chosen from the list', after.find((r) => r.key === moveTo.key)?.on === 'true', after.slice(0, 3));
    const said = await page.evaluate(() => document.querySelector('.side .hint')?.textContent ?? '');
    await shot('5-home-chosen');
    console.log(`step 5: moving to home ${moveTo.key} (${said.slice(0, 80)})`);
  }
  t = Date.now();
  movedIn = logs.length;
  await page.locator('.btn.move-in').click();
  const up = await page
    .waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 100 })
    .then(() => true, () => false);
  lap('moveIn');
  check('Move in: in the game', up);
  const session = await page.evaluate(() => window.__osw?.session?.()).catch(() => null);
  check('the household played is the one chosen', !!session && `Play the ${session.household}s` === name, [session?.household, name]);
  if (moveTo) {
    const home = await page.evaluate(() => window.__osw?.home?.()).catch(() => null);
    // (A house's plot is its lot; a flat's is its own, on the building's lot: its storey said.)
    const flat = moveTo.key.includes(':');
    check('they live in the home chosen in step 5', home && (flat ? home.storey !== undefined && home.id !== undefined : String(home.id) === moveTo.key), [home?.id, home?.storey, moveTo.key]);
  }
  await page.waitForTimeout(1500);
  await shot('6-game');
} finally {
  const bad = logs.filter((l) => /validation|uncaptured|panicked|pageerror/i.test(l));
  check('no WebGPU message, panic or page error', bad.length === 0, bad.slice(0, 5));
  if (failed || process.env.LOGS) console.log(logs.slice(movedIn).slice(-40).join('\n'));
  console.log(JSON.stringify({ thread, times }));
  await browser.close();
  server.stop?.();
  files.stop();
}
process.exitCode = failed ? 1 : 0;
