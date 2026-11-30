#!/usr/bin/env bun
/**
 * The Rust client's planner and goals screen (RUST-PLAN.md U-05) in Chromium: `?probe=planner` (a bench build:
 * `crates/client/app/src/main_loop/kit_page.rs`) shows the planner over a sample household and the shipped content,
 * and says what the screen asked the game to do (`planner.cmds`: `setRoutines`, `moveGoal`, ...) as JSON in its title.
 * Everything is found the way a screen reader and the tools find it (Playwright's `getByRole` on the ARIA mirror) and
 * worked by the pointer and by the keyboard, with the client in its worker and on the main thread:
 * - the roles and names of the dialog, the residents, the activities, the week's blocks, the editor, the goals;
 * - a block dragged (to another day and hour), resized by its bottom edge, moved, resized, turned and removed by keys;
 * - an activity picked and the calendar clicked, an activity dragged onto the calendar, a preset (it asks first);
 * - the editor (activity, days, start, length, Remove) and the household's week (Everyone) and its blocks skipped;
 * - the goals: reordered by the grip's keys and by dragging it, dropped, added, an idea taken, the purchase.
 * Pictures into `--out`.
 *
 * `--measure` (instead of the checks): the planner's cost at 3840 x 2160: pass 14's GPU time by pass timestamps with the
 * planner open and with no interface (the floor), and the client thread's time a frame while the whole screen is built
 * again every frame (the worst case; the page's `I` key), six runs of 120 frames each, the least and the median.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-planner.mjs [--port 5471] [--threads worker,main] [--out render-plan/notes/U-05]
 *   [--measure [--throughput] [--query '&diag=noglass']]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). A line a check; exits non-zero when one fails.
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
const out = resolve(ROOT, flag('out', 'render-plan/notes/U-05'));
mkdirSync(out, { recursive: true });
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5471')) });
// (`--throughput` with `--measure --threads main`: no vsync, so the GPU runs at its full clock, as rs-ui.mjs.)
const throughput = args.includes('--throughput');
const measure = args.includes('--measure');
const { browser } = await launch({ headless: !args.includes('--headed'), throughput });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const probe = (page) => page.evaluate(() => JSON.parse(document.title)).catch(() => null);

/** Waits until `test` (an expression of the report `p`) holds; the report at the end. */
async function until(page, test, timeout = 5000) {
  const met = (src) => {
    try {
      const p = JSON.parse(document.title);
      return Boolean(new Function('p', `return ${src}`)(p));
    } catch {
      return false;
    }
  };
  await page.waitForFunction(met, test, { timeout, polling: 20 }).catch(() => {});
  return probe(page);
}

async function open({ query = '', width = 1500, height = 1000, ratio = 1 }) {
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: ratio });
  if (throughput) await context.addInitScript(() => localStorage.setItem('open-sims-wasm.settings', JSON.stringify({ fpsCap: 0 })));
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  await page.goto(`${server.url}/rs/?probe=planner${query}`);
  const p = await until(page, 'p.planner && p.planner.open && p.frames >= 3 && p.canvas[0] > 300', 240_000);
  await wait(1200);
  return { context, page, logs, p };
}

const focused = (page) =>
  page.evaluate(() => {
    const e = document.activeElement;
    return e?.closest('#mirror') ? (e.getAttribute('aria-label') ?? e.firstChild?.textContent ?? '') : null;
  });

for (const thread of measure ? [] : threads) {
  const ok = (name, pass, got) => check(thread, name, pass, got);
  const { context, page, logs, p: first } = await open({ query: thread === 'main' ? '&thread=main' : '' });
  if (!first?.planner?.open) {
    ok('the planner page starts and draws', false, logs);
    await context.close();
    continue;
  }
  const role = (r, name, exact = true) => page.getByRole(r, { name, exact });
  const sets = async () => (await probe(page)).planner.cmds.filter((c) => c.setRoutines);
  const last = async () => (await sets()).at(-1)?.setRoutines?.[1];
  const mouse = async (box, by, { steps = 8, from = [0.5, 0.5] } = {}) => {
    const x = box.x + box.width * from[0];
    const y = box.y + box.height * from[1];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + by[0], y + by[1], { steps });
    await wait(100);
    await page.mouse.up();
  };
  /** The last week sent once `test` (a function of it) holds (polled for 3 s); whatever it is at the end. */
  const settle = async (test, timeout = 3000) => {
    const end = Date.now() + timeout;
    let list = await last();
    while (!(list && test(list)) && Date.now() < end) {
      await wait(50);
      list = await last();
    }
    return list;
  };
  let p = await probe(page);
  ok('the planner page starts and draws', p.frames >= 3 && p.quads > 300, [p.frames, p.quads]);
  await page.screenshot({ path: join(out, `planner-${thread}.png`) });

  // ---- Roles and names ----
  const expected = [
    ['dialog', 'Planner'], ['group', 'Whose plan'], ['button', 'Everyone'], ['button', 'Ada'], ['button', 'Ben'],
    ['toolbar', 'Activities'], ['button', 'Sleep'], ['button', 'Work out'], ['button', 'Read & study'],
    ['combobox', 'Presets'], ['group', 'Week'], ['group', 'Calendar'],
    ['button', 'Work out, Mon 06:30, 45 min'], ['button', 'Train: Cooking, Tue 18:00, 1 h'], ['button', 'Sleep, Mon 22:30, 8 h'],
    ['checkbox', 'Eat · 07:30'], ['checkbox', 'Read & study · 16:00'],
  ];
  const missing = [];
  for (const [r, name] of expected) if ((await role(r, name).count()) < 1) missing.push(`${r} ${name}`);
  if ((await page.locator('#mirror [role=status]').count()) < 1) missing.push('status');
  ok(`every part is found by role and name (${expected.length + 1})`, missing.length === 0, missing);
  ok(
    'the chosen resident and the skipped household block say so',
    (await role('button', 'Ada').getAttribute('aria-pressed')) === 'true' &&
      (await role('button', 'Everyone').getAttribute('aria-pressed')) === 'false' &&
      (await role('checkbox', 'Read & study · 16:00').isChecked()) === false &&
      (await role('checkbox', 'Eat · 07:30').isChecked()) === true,
    null,
  );

  // ---- A block dragged to another day and hour ----
  let box = await role('button', 'Work out, Mon 06:30, 45 min').boundingBox();
  const colWidth = (await page.locator('#mirror [aria-label=Calendar]').boundingBox()).width / 7;
  await mouse(box, [colWidth * 2, 78], { from: [0.5, 0.4] });
  let list = await settle((l) => l.some((r) => r.activity === 'workout' && r.start === 570));
  let moved = list?.find((r) => r.activity === 'workout');
  ok('a block dragged two days over and 3 hours down goes to the sim: Wed Fri Sun at 09:30', moved?.start === 570 && moved?.days === 84 && list.length === 3, [moved, p.planner]);
  await wait(700);
  ok('what the sim says is shown again (the block is where it was dropped)', (await role('button', 'Work out, Wed 09:30, 45 min').count()) === 1, null);
  await page.screenshot({ path: join(out, `planner-dragged-${thread}.png`) });

  // ---- A block resized by its bottom edge ----
  box = await role('button', 'Work out, Wed 09:30, 45 min').boundingBox();
  await mouse(box, [0, 26], { from: [0.5, 0.92] });
  list = await settle((l) => l.some((r) => r.activity === 'workout' && r.minutes === 105));
  ok('dragging the bottom edge 26 px down makes it an hour longer', list?.find((r) => r.activity === 'workout')?.minutes === 105, list);

  // ---- Keys on a block ----
  await role('button', 'Train: Cooking, Tue 18:00, 1 h').focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('ArrowRight');
  list = await settle((l) => l.some((r) => r.activity === 'train' && r.days === 84));
  const train = list?.find((r) => r.activity === 'train');
  ok('arrows move a block by a quarter hour, Shift+arrows lengthen it, ← → turn its days', train?.start === 1095 && train?.minutes === 75 && train?.days === 84, train);
  ok('the focus stays on the block that moved', ((await focused(page)) ?? '').startsWith('Train: Cooking'), await focused(page));
  await page.keyboard.press('Delete');
  list = await settle((l) => !l.some((r) => r.activity === 'train'));
  ok('Delete removes the focused block', list?.length === 2 && !list.some((r) => r.activity === 'train'), list);
  await page.screenshot({ path: join(out, `planner-keys-${thread}.png`) });

  // ---- An activity picked, then the calendar clicked; then dragged there ----
  await role('button', 'Read & study').click();
  await wait(150);
  ok('a picked activity says so', (await role('button', 'Read & study').getAttribute('aria-pressed')) === 'true', null);
  const cal = await page.locator('#mirror [aria-label=Calendar]').boundingBox();
  const view = await page.locator('#mirror [role=group][aria-label=Week]').boundingBox();
  await page.mouse.click(cal.x + colWidth * 3.5, view.y + 230);
  list = await settle((l) => l.some((r) => r.activity === 'read'));
  const added = list?.find((r) => r.activity === 'read');
  ok('a click on an empty slot adds a block of it there (an hour, that day)', list?.length === 3 && added?.days === 8 && added?.minutes === 60 && added.start % 15 === 0, added);
  ok('the new block is selected: its editor is shown', (await role('combobox', 'Activity').count()) === 1 && (await role('slider', 'Duration').count()) === 1, null);
  await page.screenshot({ path: join(out, `planner-editor-${thread}.png`) });
  await role('button', 'Read & study').click();
  await role('button', 'Create').hover();
  const chip = await role('button', 'Create').boundingBox();
  await mouse(chip, [cal.x + colWidth * 5.5 - chip.x - chip.width / 2, view.y + 190 - chip.y - chip.height / 2], { steps: 12 });
  list = await settle((l) => l.some((r) => r.activity === 'create'));
  ok('an activity dragged from the palette onto the calendar adds a block on that day', list?.some((r) => r.activity === 'create' && r.days === 32), list);

  // ---- The editor ----
  await role('combobox', 'Activity').selectOption({ label: 'Have fun' });
  list = await settle((l) => l.some((r) => r.activity === 'fun'));
  ok('the editor changes the activity', list?.some((r) => r.activity === 'fun' && r.days === 32), list);
  await role('button', 'Tue', true).click();
  list = await settle((l) => l.some((r) => r.activity === 'fun' && r.days === 34));
  ok('a day is toggled', list?.find((r) => r.activity === 'fun')?.days === 34, list?.find((r) => r.activity === 'fun'));
  const starts = role('textbox', 'Starts');
  await starts.fill('08:00');
  await starts.press('Enter');
  list = await settle((l) => l.some((r) => r.activity === 'fun' && r.start === 480));
  ok('the start is typed as a time', list?.find((r) => r.activity === 'fun')?.start === 480, list?.find((r) => r.activity === 'fun'));
  await role('slider', 'Duration').fill('90');
  list = await settle((l) => l.some((r) => r.activity === 'fun' && r.minutes === 90));
  ok('the length slider sets the block’s minutes', list?.find((r) => r.activity === 'fun')?.minutes === 90, list?.find((r) => r.activity === 'fun'));
  await role('button', 'Remove').click();
  list = await settle((l) => !l.some((r) => r.activity === 'fun'));
  ok('Remove takes the block out', !list?.some((r) => r.activity === 'fun'), list);

  // ---- Overlap: nothing is sent ----
  const before = (await sets()).length;
  await role('button', 'Sleep, Mon 22:30, 8 h').focus();
  for (let i = 0; i < 14; i++) await page.keyboard.press('Shift+ArrowDown');
  await wait(1000);
  ok('a block that overlaps another is not sent', (await sets()).length === before, [before, (await sets()).length]);
  ok('and the screen says so', (await page.getByText('Two blocks overlap', { exact: false }).count()) >= 1, null);
  for (let i = 0; i < 14; i++) await page.keyboard.press('Shift+ArrowUp');
  await settle((l) => l.find((r) => r.activity === 'sleep')?.minutes === 480);

  // ---- A preset asks first ----
  await role('combobox', 'Presets').selectOption({ label: 'Night owl' });
  await wait(300);
  ok('a preset over a week with blocks asks first', (await role('alertdialog', 'Replace this week?').count()) === 1, null);
  await page.screenshot({ path: join(out, `planner-preset-${thread}.png`) });
  await role('button', 'Replace').click();
  list = await settle((l) => l.length === 2);
  ok('Replace puts the preset’s blocks in', list?.length === 2 && list.some((r) => r.activity === 'sleep' && r.start === 60 && r.minutes === 540), list);

  // ---- The household's week and a resident skipping its blocks ----
  await role('button', 'Everyone').click();
  await wait(500);
  ok('Everyone shows the household’s blocks, to be edited as a resident’s own', (await role('button', 'Eat, Mon 07:30, 45 min').count()) === 1 && (await role('group', 'Calendar').count()) === 1, null);
  await role('button', 'Eat, Mon 07:30, 45 min').focus();
  await page.keyboard.press('ArrowDown');
  await wait(900);
  const household = (await sets()).at(-1)?.setRoutines;
  ok('an edit there goes to the household (no resident)', household?.[0] === null && household[1].some((r) => r.activity === 'eat' && r.start === 465), household);
  await role('button', 'Ben').click();
  await wait(500);
  await role('checkbox', 'Eat · 07:45').click();
  await wait(400);
  p = await probe(page);
  ok('a resident skips a household block from their own week', p.planner.cmds.some((c) => c.skipHousehold && c.skipHousehold.sim === 2 && c.skipHousehold.skip === true), p.planner.cmds.at(-1));
  await role('button', 'Ada').click();
  await wait(500);

  // ---- Goals ----
  await page.mouse.move(1150, 500);
  await page.mouse.wheel(0, 700);
  await wait(400);
  await page.screenshot({ path: join(out, `planner-goals-${thread}.png`) });
  const goal = role('button', 'Move Reach Cooking level 4');
  ok(
    'the goals, their grips, progress, ideas, the purchase and the add form are found',
    (await goal.count()) === 1 &&
      (await role('progressbar', 'Progress of Reach Cooking level 4').count()) === 1 &&
      (await role('button', 'Drop goal Save $5,000').count()) === 1 &&
      (await role('button', 'Yes').count()) === 1 &&
      (await role('button', 'Buy').count()) === 1 &&
      (await role('combobox', 'New goal').count()) === 1,
    null,
  );
  await goal.focus();
  await page.keyboard.press('ArrowDown');
  await until(page, 'p.planner.cmds.some((c) => c.moveGoal)', 2000);
  p = await probe(page);
  ok('↓ on a goal’s grip moves it down one (and the focus stays)', JSON.stringify(p.planner.cmds.find((c) => c.moveGoal)?.moveGoal) === '[1,0,1]' && ((await focused(page)) ?? '').startsWith('Move Reach Cooking'), p.planner.cmds.find((c) => c.moveGoal));
  await wait(400);
  const grip = await role('button', 'Move Save $5,000').boundingBox();
  await mouse(grip, [0, -90], { steps: 8 });
  await wait(300);
  p = await probe(page);
  const moves = p.planner.cmds.filter((c) => c.moveGoal).map((c) => c.moveGoal);
  ok('dragging a goal’s grip up moves it to the top', moves.length === 2 && JSON.stringify(moves[1]) === '[1,1,0]', moves);
  await role('button', 'Yes').click();
  await role('button', 'Buy').click();
  await role('button', 'Drop goal Save $5,000').click();
  await wait(400);
  p = await probe(page);
  const names = p.planner.cmds.flatMap((c) => (typeof c === 'string' ? [c] : Object.keys(c)));
  ok('Yes takes an idea, Buy accepts the purchase, ✕ drops a goal', names.includes('acceptSuggestion') && names.includes('acceptPurchase') && names.includes('removeGoal'), names);
  await role('combobox', 'New goal').selectOption({ label: 'Have N good friends' });
  await wait(300);
  await role('spinbutton', 'Target').fill('4');
  await role('button', 'Add', true).click();
  await wait(300);
  p = await probe(page);
  const added2 = p.planner.cmds.find((c) => c.addGoal)?.addGoal;
  ok('a goal is added with its target', added2?.[0] === 1 && added2[1].def === 'friends' && added2[1].target === 4, added2);
  await role('button', 'Find in catalog').first().click();
  p = await until(page, 'p.planner.cmds.some((c) => c.openCatalog)', 2000);
  ok('a wish opens the catalog narrowed to what helps', p.planner.cmds.some((c) => c.openCatalog), p.planner.cmds.at(-1));

  // ---- Close ----
  await page.keyboard.press('Escape');
  p = await until(page, '!p.planner.open', 2000);
  ok('Escape closes the planner', p.planner.open === false && p.planner.cmds.includes('close'), p.planner);

  const errors = logs.filter((l) => /pageerror|WebGPU:|panicked|\[shell\] mirror/.test(l));
  ok('no error on the console', errors.length === 0, errors);
  await context.close();
}

// ---- What it costs (--measure): pass 14 at 3840 x 2160 with the planner open, against the same without any interface ----
if (measure) {
  const pass = (p, name) => p.passes.find(([n]) => n === name)?.[1] ?? null;
  const median = (v) => [...v].sort((a, b) => a - b)[v.length >> 1];
  const ms = (v) => (v === null || v === undefined ? '—' : v.toFixed(3));
  for (const thread of threads) {
    for (const bare of [true, false]) {
      const { context, page, p: cold } = await open({ width: 1920, height: 1080, ratio: 2, query: `${bare ? '&bare=1' : ''}${thread === 'main' ? '&thread=main' : ''}${flag('query', '')}` });
      if (!cold?.planner?.open) {
        check(thread, 'the planner page starts', false, null);
        await context.close();
        continue;
      }
      await wait(1500);
      const runs = [];
      let p = cold;
      for (let run = 0; run < 6; run++) {
        await page.keyboard.press('KeyI');
        await until(page, 'p.run[0] > 0', 2000);
        await until(page, 'p.run[0] === 0', 15_000);
        await wait(150);
        p = await probe(page);
        runs.push({ gpu: pass(p, 'present'), cpu: p.cpuMs, build: p.workMs.build, layout: p.workMs.layout, paint: p.workMs.paint, mirror: p.workMs.mirror });
      }
      const of = (k) => runs.map((r) => r[k]);
      const gpu = of('gpu');
      console.log(`     ${thread} ${bare ? 'no interface' : 'the planner'}: ${p.canvas.join('×')}, ${p.quads} quads in ${p.runs} runs; pass 14 GPU ${ms(Math.min(...gpu))} ms at least, ${ms(median(gpu))} median, ${ms(Math.max(...gpu))} at most${p.coarse ? ' (coarse)' : ''}; client thread ${ms(median(of('cpu')))} ms a frame (build ${ms(median(of('build')))}, layout ${ms(median(of('layout')))}, paint ${ms(median(of('paint')))}, mirror ${ms(median(of('mirror')))}); first show: layout ${ms(cold.workMs.last[0])} + paint ${ms(cold.workMs.last[1])} ms, ${cold.glyphs} glyphs`);
      await context.close();
    }
  }
}

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
