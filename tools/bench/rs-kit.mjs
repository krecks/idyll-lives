#!/usr/bin/env bun
/**
 * The Rust client's kit page (RUST-PLAN.md U-02) in Chromium: every widget of `client_ui::kit` drawn on the canvas
 * (`?probe=kit`, a bench build: `crates/client/app/src/main_loop/kit_page.rs`), each found the way a screen reader
 * and the tools find it (Playwright's `getByRole` on the ARIA mirror) and worked by the pointer and by the keyboard.
 * The page says what it knows as JSON in its title.
 *
 * - Checks, with the client in its worker and on the main thread: role and name of every widget; its click; its
 *   keyboard path (Tab, Enter, Space, arrow keys, Home, End, Escape); a dialog's focus (in, kept in, back); popups
 *   closed from outside; a virtual list's rows; a list reordered by its grips; the interface's scale.
 * - Pictures of the page (`<out>/kit-<thread>.png`, `kit-dialog-…`, `kit-open-…`, `kit-2x.png`), to look at.
 *
 *   cargo client-loader --bench && bun tools/bench/rs-kit.mjs [--port 5396] [--url http://…] [--threads worker,main]
 *     [--out render-plan/notes/U-02] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`). Prints a
 * line a check; exits non-zero when one fails.
 */

import { mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { ROOT, devServer, launch } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker,main').split(',');
const out = resolve(ROOT, flag('out', 'render-plan/notes/U-02'));
mkdirSync(out, { recursive: true });
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5396')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** The page's report, or null. */
const probe = (page) => page.evaluate(() => JSON.parse(document.title)).catch(() => null);
/** Waits until the report `p` (its `kitState` as `k`) meets `test` (an expression); the report at the end. */
async function until(page, test, timeout = 4000) {
  const met = (src) => {
    try {
      const p = JSON.parse(document.title);
      return Boolean(new Function('p', 'k', `return ${src}`)(p, p.kitState));
    } catch {
      return false;
    }
  };
  await page.waitForFunction(met, test, { timeout, polling: 20 }).catch(() => {});
  return probe(page);
}

async function open({ width = 1600, height = 1000, ratio = 1, query = '' }) {
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: ratio });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  await page.goto(`${server.url}/rs/?probe=kit${query}`);
  const p = await until(page, 'p.kit && p.frames >= 1 && p.canvas[0] > 300 && k.icons > 0', 60_000);
  await wait(600);
  return { context, page, logs, p };
}

/** The focused element's role and name, as the mirror has them. */
const focused = (page) =>
  page.evaluate(() => {
    const e = document.activeElement;
    if (!e || !e.closest('#mirror')) return null;
    return { role: e.getAttribute('role') ?? e.tagName.toLowerCase(), name: e.getAttribute('aria-label') ?? e.firstChild?.textContent ?? '' };
  });

for (const thread of threads) {
  const ok = (name, pass, got) => check(thread, name, pass, got);
  const { context, page, logs, p: first } = await open({ query: thread === 'main' ? '&thread=main' : '' });
  if (!first?.kit) {
    ok('the kit page starts and draws', false, logs);
    await context.close();
    continue;
  }
  let p = await probe(page);
  const role = (r, name, exact = true) => page.getByRole(r, { name, exact });
  ok('the kit page starts and draws', p.frames >= 1 && p.quads > 500 && p.kitState.icons === 24, [p.quads, p.kitState.icons]);
  await page.screenshot({ path: join(out, `kit-${thread}.png`) });

  // ---- Every widget has its element, role and name ----
  const expected = [
    ['button', 'Save'], ['button', 'Apply'], ['button', 'Cancel'], ['button', 'Delete'], ['button', 'Remove'],
    ['button', 'Locked'], ['button', 'Saving'], ['button', 'With an icon'], ['button', 'Walls'], ['button', 'Build the town'],
    ['button', 'Continue'], ['button', 'New game'], ['button', 'Load'], ['button', 'Credits'], ['button', 'Quit'],
    ['switch', 'One-way'], ['checkbox', 'Autosave'], ['radiogroup', 'Speed'], ['radio', 'Pause'], ['radio', 'Fast'],
    ['tablist', 'Pages'], ['tab', 'Skills'], ['tablist', 'Settings pages'], ['tab', 'Audio'],
    ['slider', 'Brush size'], ['progressbar', 'Hunger'], ['progressbar', 'Building the town'], ['progressbar', 'Looking for a way'],
    ['textbox', 'Sim name'], ['searchbox', 'Search items'], ['spinbutton', 'Seed'], ['combobox', 'Look'],
    ['list', 'Jobs'], ['list', 'Goals'], ['button', 'Move Read a book'], ['img', 'A map'],
    ['group', 'Buttons'], ['group', 'Interface spike'], ['textbox', 'Street name'], ['slider', 'Volume'],
  ];
  const missing = [];
  for (const [r, name] of expected) if ((await role(r, name).count()) !== 1) missing.push(`${r} ${name}: ${await role(r, name).count()}`);
  ok(`every widget is found by role and name (${expected.length})`, missing.length === 0, missing);
  ok('a status says how far the work got', (await page.getByRole('status').filter({ hasText: 'Pressed 0 times' }).count()) === 1 && (await page.locator('#mirror [role=status] [role=progressbar]').count()) === 2, null);
  ok('icons have names', (await page.locator('#mirror [role=img]').count()) === 25, await page.locator('#mirror [role=img]').count());
  ok('a button is found by its text too', (await page.getByText('Build the town').count()) === 1, null);
  ok('classes and nesting are the tools’ selectors', (await page.locator('.segmented [role=radio]').count()) === 4 && (await page.locator('input.code').count()) === 1 && (await page.locator('.slider').count()) === 2, null);
  ok('states are attributes', (await role('button', 'Locked').isDisabled()) && (await role('radio', 'Fast').isDisabled()) && (await role('radio', 'Pause').getAttribute('aria-checked')) === 'true' && (await role('tab', 'Needs').getAttribute('aria-selected')) === 'true' && (await role('button', 'Walls').getAttribute('aria-pressed')) === 'false', null);

  // ---- Buttons: the pointer, Enter, Space, Tab ----
  await role('button', 'Save').click();
  p = await until(page, 'k.clicks === 1');
  ok('a click on a button reaches the drawn widget', p.kitState.clicks === 1, p.kitState.clicks);
  await role('button', 'Save').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Space');
  p = await until(page, 'k.clicks === 3');
  ok('Enter and Space on the focused button click it', p.kitState.clicks === 3, p.kitState.clicks);
  await page.keyboard.press('Tab');
  const next = await focused(page);
  await page.keyboard.press('Shift+Tab');
  ok('Tab walks the widgets in their order, Shift+Tab back', next?.name === 'Apply' && (await focused(page))?.name === 'Save', [next, await focused(page)]);
  await role('button', 'Locked').click({ force: true }).catch(() => {});
  await role('button', 'Walls').click();
  p = await until(page, 'k.walls === true');
  await wait(150);
  ok('a button that stays down says so', p.kitState.walls === true && (await role('button', 'Walls').getAttribute('aria-pressed')) === 'true' && p.kitState.clicks === 3, [p.kitState.walls, p.kitState.clicks]);

  // ---- A menu's entries: arrows move the focus, Enter picks ----
  await role('button', 'New game').focus();
  await page.keyboard.press('ArrowDown');
  await wait(150);
  const down = await focused(page);
  await page.keyboard.press('End');
  await wait(150);
  const end = await focused(page);
  await page.keyboard.press('ArrowDown');
  await wait(150);
  const round = await focused(page);
  await page.keyboard.press('Enter');
  p = await until(page, 'k.menuPick === "Continue"');
  ok('↓, End and round the end move through a menu’s entries, Enter picks', down?.name === 'Load' && end?.name === 'Quit' && round?.name === 'Continue' && p.kitState.menuPick === 'Continue', [down, end, round, p.kitState.menuPick]);

  // ---- Switch and check box ----
  await role('switch', 'One-way').click();
  p = await until(page, 'k.oneWay === true');
  await wait(150);
  const on = await role('switch', 'One-way').getAttribute('aria-checked');
  await role('switch', 'One-way').focus();
  await page.keyboard.press('Space');
  p = await until(page, 'k.oneWay === false');
  ok('a switch flips by the pointer and by Space', on === 'true' && p.kitState.oneWay === false, [on, p.kitState.oneWay]);
  await role('checkbox', 'Autosave').click();
  p = await until(page, 'k.autosave === true');
  await wait(150);
  const checked = await role('checkbox', 'Autosave').isChecked();
  await role('checkbox', 'Autosave').focus();
  // (Space, as an `<input type="checkbox">` flips: the mirror's own since U-08E, as the TS's.)
  await page.keyboard.press('Space');
  p = await until(page, 'k.autosave === false');
  ok('a check box flips by the pointer and by Space', checked && p.kitState.autosave === false, [checked, p.kitState.autosave]);

  // ---- Radio group and tabs: one tab stop, arrows pick ----
  await role('radio', 'Play').click();
  p = await until(page, 'k.speed === 1');
  await wait(150);
  const stops = await page.locator('.segmented [role=radio][tabindex="0"]').count();
  await role('radio', 'Play').focus();
  await page.keyboard.press('ArrowRight');
  p = await until(page, 'k.speed === 3');
  await wait(150);
  const after = await focused(page);
  await page.keyboard.press('ArrowRight');
  p = await until(page, 'k.speed === 0');
  ok('a radio group has one tab stop; → picks the next enabled one, round the end, and the focus follows', stops === 1 && after?.name === 'Faster' && p.kitState.speed === 0, [stops, after, p.kitState.speed]);
  await role('tab', 'Skills').click();
  p = await until(page, 'k.page === 1');
  await role('tab', 'Skills').focus();
  await page.keyboard.press('End');
  p = await until(page, 'k.page === 2');
  await role('tab', 'Performance').focus();
  await page.keyboard.press('ArrowDown');
  p = await until(page, 'k.settings === 1');
  await wait(150);
  ok('tabs pick by the pointer and the arrow keys, upright ones too', p.kitState.page === 2 && p.kitState.settings === 1 && (await role('tab', 'Audio').getAttribute('aria-selected')) === 'true', [p.kitState.page, p.kitState.settings]);

  // ---- Slider and meter ----
  const slider = role('slider', 'Brush size');
  await slider.focus();
  for (let i = 0; i < 2; i++) await page.keyboard.press('ArrowRight');
  p = await until(page, 'k.brush === 42');
  const box = await slider.boundingBox();
  await page.mouse.click(box.x + 8 + (box.width - 16) * 0.5, box.y + box.height / 2);
  p = await until(page, 'k.brush > 55 && k.brush < 65');
  await wait(450);
  const now = await role('progressbar', 'Hunger').getAttribute('aria-valuenow');
  ok('a slider moves by the arrow keys and the pointer, and the meter follows', p.kitState.brush > 55 && p.kitState.brush < 65 && Number(now) === Math.round((p.kitState.brush / 120) * 100) && (await slider.inputValue()) === String(p.kitState.brush), [p.kitState.brush, now, await slider.inputValue()]);

  // ---- Text fields ----
  const name = role('textbox', 'Sim name');
  await name.fill('Ada Lovelace');
  await page.keyboard.press('Enter');
  p = await until(page, 'k.sim === "Ada Lovelace" && k.submitted === 1');
  ok('a text field takes fill and Enter submits', p.kitState.sim === 'Ada Lovelace' && p.kitState.submitted === 1 && (await name.getAttribute('maxlength')) === '24' && (await name.getAttribute('placeholder')) === 'A name', [p.kitState.sim, p.kitState.submitted]);
  await page.keyboard.press('Escape');
  await wait(200);
  ok('Escape gives the field’s focus up', (await focused(page)) === null, await focused(page));
  await role('searchbox', 'Search items').fill('sofa');
  await page.locator('input.code').fill('42');
  p = await until(page, 'k.search === "sofa" && k.seed === "42"');
  ok('a search field and a number field take their values', p.kitState.search === 'sofa' && p.kitState.seed === '42', [p.kitState.search, p.kitState.seed]);

  // ---- Select: the real element, the drawn list ----
  const select = role('combobox', 'Look');
  await select.selectOption({ label: 'Sharp' });
  p = await until(page, 'k.look === 1');
  const viaTool = p.kitState.look;
  await select.focus();
  await page.keyboard.press('ArrowDown');
  p = await until(page, 'k.look === 2');
  await page.keyboard.press('Home');
  await page.keyboard.press('End');
  p = await until(page, 'k.look === 2');
  const viaKey = p.kitState.look;
  await page.keyboard.press('Enter');
  await wait(400);
  const byEnter = await page.getByRole('listbox', { name: 'Look' }).count();
  await page.keyboard.press('Escape');
  await wait(300);
  await select.click();
  await wait(400);
  const options = await page.getByRole('listbox', { name: 'Look' }).getByRole('option').count();
  await page.screenshot({ path: join(out, `kit-open-${thread}.png`) });
  await page.getByRole('listbox', { name: 'Look' }).getByRole('option', { name: 'Soft' }).click();
  p = await until(page, 'k.look === 0');
  await wait(400);
  ok('a select takes the tools’ choice and the arrow keys, Enter opens its own list, and the list picks', viaTool === 1 && viaKey === 2 && byEnter === 1 && options === 3 && p.kitState.look === 0 && (await select.inputValue()) === '0' && (await page.getByRole('listbox').count()) === 0, [viaTool, viaKey, byEnter, options, p.kitState.look, await select.inputValue()]);
  await select.click();
  await wait(300);
  await page.keyboard.press('Escape');
  await wait(400);
  ok('Escape closes the select’s list', (await page.getByRole('listbox').count()) === 0, null);

  // ---- A dialog: the focus goes in, stays in, and comes back ----
  await role('button', 'Settings').focus();
  await page.keyboard.press('Enter');
  p = await until(page, 'k.dialog === true && k.modal === true');
  await wait(450);
  const dialog = page.getByRole('dialog', { name: 'Settings' });
  const inside = await focused(page);
  await page.screenshot({ path: join(out, `kit-dialog-${thread}.png`) });
  const inert = await page.evaluate(() => [...document.querySelectorAll('#mirror > [data-node]')].filter((e) => !e.matches('[role=dialog]')).every((e) => e.inert));
  // (Tab from the last widget of the dialog leaves the page for the browser's own bar and comes back into the dialog.)
  const walked = [];
  for (let i = 0; i < 4; i++) {
    await page.keyboard.press('Tab');
    walked.push((await focused(page))?.name ?? null);
  }
  ok('a dialog opens with the focus on the field that asks for it', (await dialog.count()) === 1 && (await dialog.getAttribute('aria-modal')) === 'true' && inside?.name === 'Save name', inside);
  ok('what is behind a dialog is inert, and Tab stays inside it', inert && walked.every((n) => n === null || ['Save name', 'Autosave', 'Reset this page', 'Close'].includes(n)) && walked.includes('Reset this page'), [inert, walked]);
  await role('textbox', 'Save name').fill('Village, Monday');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  p = await until(page, 'k.dialog === false && k.modal === false', 3000);
  await wait(450);
  ok('Escape closes the dialog and the focus goes back to what opened it', p.kitState.dialog === false && p.kitState.saveName === 'Village, Monday' && (await focused(page))?.name === 'Settings' && (await dialog.count()) === 0, [p.kitState.dialog, await focused(page)]);
  await role('button', 'Settings').click();
  await until(page, 'k.modal === true');
  await wait(450);
  await role('button', 'Close').click();
  p = await until(page, 'k.dialog === false');
  await role('button', 'Settings').click();
  await until(page, 'k.modal === true');
  await wait(450);
  await page.mouse.click(40, 980);
  p = await until(page, 'k.dialog === false');
  await wait(450);
  ok('Close and a press beside the dialog close it', p.kitState.dialog === false && (await dialog.count()) === 0, p.kitState.dialog);

  // ---- A confirmation ----
  await role('button', 'Delete the save').click();
  await until(page, 'k.ask === true');
  await wait(450);
  const ask = page.getByRole('alertdialog', { name: 'Delete the save?' });
  const start = await focused(page);
  await ask.getByRole('button', { name: 'Delete', exact: true }).click();
  p = await until(page, 'k.answer === true');
  await wait(450);
  ok('a confirmation starts on Cancel and answers', start?.name === 'Cancel' && p.kitState.answer === true && (await ask.count()) === 0, [start, p.kitState.answer]);

  // ---- A popup menu ----
  await role('button', 'More').click();
  await until(page, 'k.more === true');
  await wait(350);
  const menu = page.getByRole('menu', { name: 'More' });
  const at = await focused(page);
  await page.keyboard.press('ArrowDown');
  await wait(150);
  const moved = await focused(page);
  await page.keyboard.press('Enter');
  p = await until(page, 'k.picked === 2 && k.more === false');
  await wait(350);
  ok('a menu opens with the focus on its first entry; ↓ passes over a disabled one; Enter picks', (await menu.count()) === 0 && at?.name === 'Rename' && moved?.name === 'Move out' && p.kitState.picked === 2, [at, moved, p.kitState.picked]);
  await role('button', 'More').click();
  await until(page, 'k.more === true');
  await wait(350);
  await page.mouse.click(40, 980);
  p = await until(page, 'k.more === false');
  ok('a click on the scene closes a menu', p.kitState.more === false, p.kitState.more);
  await role('button', 'About').click();
  await until(page, 'k.popup === true');
  await wait(350);
  const about = await page.getByRole('dialog', { name: 'About' }).count();
  await role('button', 'Save').click();
  p = await until(page, 'k.popup === false');
  ok('a popup opens by its button and closes on a press elsewhere, which still counts there', about === 1 && p.kitState.popup === false && p.kitState.clicks === 4, [about, p.kitState.popup, p.kitState.clicks]);

  // ---- A toast and a tooltip ----
  await role('button', 'Toast').click();
  const toast = await page.waitForFunction(() => [...document.querySelectorAll('#mirror [role=status]')].some((e) => e.textContent === 'Saved'), null, { timeout: 2000 }).then(() => true, () => false);
  ok('a toast is a live region', toast, null);
  const walls = await role('button', 'Walls').boundingBox();
  await page.mouse.move(walls.x + walls.width / 2, walls.y + walls.height / 2);
  p = await until(page, 'k.tip === true', 2000);
  await page.screenshot({ path: join(out, `kit-tip-${thread}.png`), clip: { x: walls.x - 120, y: walls.y - 20, width: 300, height: 100 } });
  ok('a tooltip shows when the pointer rests (and is the element’s description)', p.kitState.tip === true && (await role('button', 'Walls').getAttribute('aria-description')) === 'Walls up or down', p.kitState.tip);
  await page.mouse.move(40, 980);

  // ---- A virtual list ----
  const jobs = role('list', 'Jobs');
  const built = await jobs.getByRole('listitem').count();
  const list = await jobs.boundingBox();
  await page.mouse.move(list.x + 60, list.y + 60);
  await page.mouse.wheel(0, 3200);
  await wait(400);
  const there = await jobs.getByRole('listitem', { name: 'Job 101', exact: true }).count();
  const gone = await jobs.getByRole('listitem', { name: 'Job 1', exact: true }).count();
  ok('a list of 1,000 rows builds only those near its window, and the wheel scrolls it', built > 5 && built < 20 && there === 1 && gone === 0, [built, there, gone]);

  // ---- A list reordered ----
  await role('button', 'Move Read a book').focus();
  await page.keyboard.press('ArrowUp');
  p = await until(page, 'k.goals[0] === "Read a book"');
  const byKey = p.kitState.goals.join();
  const stays = await focused(page);
  const grip = await role('button', 'Move Read a book').boundingBox();
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2 + 70, { steps: 6 });
  await wait(200);
  await page.screenshot({ path: join(out, `kit-drag-${thread}.png`), clip: { x: list.x - 20, y: list.y, width: 340, height: 340 } });
  await page.mouse.up();
  p = await until(page, 'k.goals[2] === "Read a book"');
  ok('a row moves by ↑ on its grip (the focus stays on it) and by dragging the grip', byKey === 'Read a book,Cook a meal,Go for a jog,Call a friend' && stays?.name === 'Move Read a book' && p.kitState.goals.join() === 'Cook a meal,Go for a jog,Read a book,Call a friend', [byKey, stays, p.kitState.goals]);

  const errors = logs.filter((l) => /pageerror|WebGPU:|panicked|\[shell\] mirror/.test(l));
  ok('no error on the console', errors.length === 0, errors);
  await context.close();
}

// ---- The interface's scale, at pixel ratio 2 ----
{
  const ok = (name, pass, got) => check('scale', name, pass, got);
  const { context, page, p } = await open({ width: 1600, height: 1000, ratio: 2, query: '&scale=1.5' });
  if (p?.kit) {
    const box = await page.getByRole('button', { name: 'Save', exact: true }).boundingBox();
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    const q = await until(page, 'k.clicks === 1');
    await page.screenshot({ path: join(out, 'kit-2x.png') });
    ok('at scale 1.5 a button is 60 CSS pixels high, and a click still finds it', Math.abs(box.height - 60) < 0.01 && q.kitState.clicks === 1 && q.canvas[0] === 3200, [box, q.kitState.clicks, q.canvas]);
  } else ok('the kit page starts at scale 1.5', false, null);
  await context.close();
}

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
