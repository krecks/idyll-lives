#!/usr/bin/env bun
/**
 * Checks the Rust client's session (RUST-PLAN.md G-10) in Chromium: the village save plays on `/rs/`. The clock runs
 * and stops with the speed keys; Tab looks at the household's residents; W takes the walls down and up (the
 * pictures differ); a click on a thing at home opens its menu, a use sent has the resident do it; a click on a
 * resident looks at them; the game saves into a slot and plays on from it (`?lot=1&save=`), and from its autosave
 * (`?lot=1&continue`); a hidden tab's return starts the HUD over; the cost rules' counts are in `__gameStats().session`.
 * Driven through real keys and clicks, read through the session's hooks (`__osw`, `__controls`: a bench build).
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-session.mjs [--port 5472] [--url http://…] [--threads worker,main] [--out <dir>] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`). Prints a
 * line a check and the session's share of a frame; with `--out`, pictures. Exits non-zero when a check fails.
 */

import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker,main').split(',');
const out = flag('out', null);
if (out) mkdirSync(out, { recursive: true });
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5472')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 700)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const thread of threads) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const ok = (name, pass, got) => check(thread, name, pass, got);
  // (`lot=1`: the game at once, without the menu's screens: U-06's page is `/rs/` alone.)
  const url = (query = '') => `${server.url}/rs/?lot=1${query && '&'}${query}${thread === 'main' ? '&thread=main' : ''}`;
  const shot = (name) => (out ? page.screenshot({ path: join(out, `${thread}-${name}.png`) }) : null);
  const session = () => page.evaluate(() => window.__osw.session());
  const stats = () => page.evaluate(async () => (await window.__gameStats()).session);
  /** Until `test(session)` holds (polled; an async test is true at once to `waitForFunction`). */
  async function until(test, ms = 20_000) {
    let s = null;
    for (const end = Date.now() + ms; Date.now() < end; ) {
      s = await session().catch(() => null);
      if (s && test(s)) return s;
      await wait(100);
    }
    return s;
  }
  /** The game in play on this page: the session's hooks up, the lot drawn, the game shown. */
  async function opened(query) {
    await page.goto(url(query));
    for (const end = Date.now() + 120_000; Date.now() < end; ) {
      const there = await page.evaluate(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true).catch(() => false);
      if (there) return true;
      await wait(250);
    }
    return false;
  }

  // (Nothing stored from an earlier run.)
  await page.goto(`${server.url}/menu/still.jpg`);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();

  if (!(await opened(''))) {
    ok('the village save opens and is shown', false, logs.slice(-15));
    await context.close();
    continue;
  }
  let s = await session();
  ok('the village save opens: the household, its home in view, time running', s.viewPlot !== null && s.selected === 0 && s.speed === 1 && s.mode === 'live' && s.funds > 0, s);
  const first = await stats();
  ok('the town streams from the reveal, once', first.townStreams === 1 && first.worlds >= 1 && first.uiUpdates > 0, first);
  await wait(1500);
  await shot('play');

  // ---- The clock and the speed keys ----
  const minute = () => page.evaluate(() => window.__osw.snapshotMinute());
  const m0 = await minute();
  await wait(1000);
  const m1 = await minute();
  ok(`the clock runs at speed 1 (${((m1 - m0) * 75).toFixed(0)} ticks in a second)`, Math.abs((m1 - m0) * 75 - 60) < 12, [m0, m1]);
  await page.keyboard.press('Space');
  s = await until((s) => s.speed === 0);
  await wait(300);
  const m2 = await minute();
  await wait(700);
  ok('Space pauses: the clock stands', s.speed === 0 && (await minute()) === m2, s.speed);
  await page.keyboard.press('3');
  s = await until((s) => s.speed === 3);
  const m3 = await minute();
  await wait(1000);
  const fast = ((await minute()) - m3) * 75;
  ok(`3 runs ten times as fast (${fast.toFixed(0)} ticks in a second)`, s.speed === 3 && fast > 400 && fast < 800, fast);
  await page.keyboard.press('0');
  s = await until((s) => s.speed === 0);
  ok('0 pauses', s.speed === 0, s.speed);

  // ---- Who is looked at; Escape's ladder ----
  await page.keyboard.press('Tab');
  s = await until((s) => s.inspected === 1);
  ok('Tab looks at the next of the household', s.inspected === 1 && s.selected === 1, s);
  await page.keyboard.press('Shift+Tab');
  s = await until((s) => s.inspected === 0);
  ok('Shift+Tab the one before', s.inspected === 0 && s.selected === 0, s);
  await wait(400);
  await shot('marker');
  await page.keyboard.press('f');
  s = await until((s) => s.follow === 0);
  ok('F follows them', s.follow === 0, s.follow);
  await page.keyboard.press('Escape');
  s = await until((s) => s.follow === null);
  await page.keyboard.press('Escape');
  s = await until((s) => s.inspected === null);
  await page.keyboard.press('Escape');
  s = await until((s) => s.pauseMenu);
  const paused = s.pauseMenu && s.follow === null && s.inspected === null;
  await page.keyboard.press('Escape');
  s = await until((s) => !s.pauseMenu);
  ok('Escape steps back: the follow, the look, then the pause menu, and out of it', paused && !s.pauseMenu, s);

  // ---- The walls ----
  const picture = async () => (await page.screenshot()).length;
  const cut = await picture();
  await page.keyboard.press('w');
  s = await until((s) => s.wallMode === 'down');
  await wait(500);
  const down = await picture();
  await shot('walls-down');
  await page.keyboard.press('w');
  s = await until((s) => s.wallMode === 'up');
  await wait(500);
  const up = await picture();
  await shot('walls-up');
  await page.keyboard.press('w');
  s = await until((s) => s.wallMode === 'cutaway');
  ok('W takes the walls down, up and back to the cutaway, and the picture follows', s.wallMode === 'cutaway' && cut !== down && down !== up, { cut, down, up });

  // ---- Build mode holds time; back in Live it runs again ----
  await page.keyboard.press('1');
  await page.keyboard.press('b');
  s = await until((s) => s.mode === 'build');
  const held = s.mode === 'build' && s.speed === 0 && s.wallMode === 'down' && s.buildTab === 'furnish';
  await page.keyboard.press('c');
  s = await until((s) => s.buildTab === 'build');
  const tab = s.buildTab === 'build';
  await page.keyboard.press('l');
  s = await until((s) => s.mode === 'live' && s.speed === 1);
  ok('B opens Build mode (time stands, walls down), C its Build tab, L goes back to Live at the speed before', held && tab && s.mode === 'live' && s.speed === 1, s);
  await page.keyboard.press('0');
  await page.keyboard.press('w');
  await page.keyboard.press('w');
  await until((s) => s.wallMode === 'cutaway' && s.speed === 0);

  // ---- A click on a thing: its menu; a use: the resident does it ----
  await page.evaluate(() => window.__controls.inspect(0));
  await until((s) => s.inspected === 0);
  const things = await page.evaluate(async () => {
    const [objects, home] = [await window.__osw.objects(), await window.__osw.home()];
    const world = await window.__world();
    const out = [];
    for (const o of objects) {
      const w = world.objects.find((x) => x.id === o.id);
      if (o.x < home.x || o.z < home.z || o.x >= home.x + home.w || o.z >= home.z + home.d) continue;
      const at = await window.__osw.project(o.x + w.w / 2, 0.4, o.z + w.d / 2);
      if (!at || at.x < 60 || at.y < 60 || at.x > innerWidth - 60 || at.y > innerHeight - 60) continue;
      const pick = await window.__osw.pick(at.x, at.y);
      if (pick.objectId === o.id) out.push({ id: o.id, def: o.def, at });
    }
    return out;
  });
  ok(`things at home are under the pointer where they are drawn (${things.length} picked by their own middle)`, things.length >= 5, things.length);
  let menu = null;
  for (const thing of things) {
    await page.mouse.click(thing.at.x, thing.at.y);
    s = await until((s) => s.menu?.objectId === thing.id, 1500);
    if (s.menu?.objectId === thing.id && s.menu.items.some((i) => i.index >= 0 && !i.disabled)) {
      menu = s.menu;
      break;
    }
    await page.keyboard.press('Escape');
    await wait(150);
  }
  ok(`a click on a thing opens its menu (${menu?.title}: ${menu?.items.map((i) => i.label).join(', ')})`, !!menu, s);
  if (menu) {
    const item = menu.items.find((i) => i.index >= 0 && !i.disabled);
    await page.evaluate(({ id, index }) => window.__controls.useObject(id, index), { id: menu.objectId, index: item.index });
    await page.keyboard.press('3');
    let doing = null;
    for (const end = Date.now() + 40_000; Date.now() < end && doing !== item.label; await wait(250)) {
      doing = (await page.evaluate(() => window.__osw.sims())).find((x) => x.id === 0)?.doing;
    }
    ok(`a use sent: the resident does it ("${item.label}")`, doing === item.label, doing);
    // (Until they are at it: on the way down the stairs their body is not where `simScreen` says, a storey lower.)
    const thing = (await page.evaluate(() => window.__osw.objects())).find((o) => o.id === menu.objectId);
    for (const end = Date.now() + 60_000; Date.now() < end; await wait(120)) {
      const pos = (await page.evaluate(() => window.__osw.sims())).find((x) => x.id === 0)?.pos ?? [];
      // (Stopped the moment they are at it: at ten times the speed a short use is soon over.)
      if (Math.abs(pos[0] - thing.x) < 2.5 && Math.abs(pos[1] - thing.z) < 2.5) break;
    }
    await page.keyboard.press('0');
    await until((s) => s.speed === 0);
    await shot('use');
  }

  // ---- A click on a resident ----
  await page.evaluate(() => window.__controls.inspect(null));
  await until((s) => s.inspected === null);
  // (`simScreen` is 0.9 m over their feet; the pick is 0.8 m under the head, lower on someone seated: a little down.)
  const who = await page.evaluate(async () => {
    for (const id of [0, 2, 3, 1]) {
      const at = await window.__osw.simScreen(id);
      if (at && at.x > 40 && at.y > 40 && at.x < innerWidth - 40 && at.y < innerHeight - 80) return { id, at };
    }
    return null;
  });
  if (who) {
    for (const down of [0, 15, 30, -15]) {
      await page.mouse.click(who.at.x, who.at.y + down);
      s = await until((s) => s.inspected !== null, 1200);
      if (s.inspected !== null) break;
      await page.keyboard.press('Escape');
      await wait(150);
      if ((await session()).pauseMenu) await page.keyboard.press('Escape');
    }
    ok(`a click on a resident looks at them (${s.inspected})`, s.inspected === who.id, { who, s });
  } else ok('a resident of the household is on screen to click', false, who);

  // ---- A hidden tab: the HUD starts over; the counts ----
  const before = await stats();
  await page.evaluate(() => window.__osw.visible(false));
  await page.evaluate(() => window.__osw.visible(true));
  await wait(500);
  const after = await stats();
  ok('back from a hidden tab the HUD starts over from a full update', after.uiResyncs === before.uiResyncs + 1 && after.generations.people > before.generations.people, [before.uiResyncs, after.uiResyncs]);
  ok('the thing in hand is named every frame and told only when it changes', after.heldFrames > 100 && after.heldChanges <= 2, [after.heldFrames, after.heldChanges]);
  ok('HUD updates that change nothing leave the state unwritten', after.uiUnchanged > 0 && after.uiUpdates > after.uiUnchanged, [after.uiUpdates, after.uiUnchanged]);
  console.log(`     ${thread.padEnd(6)} the session's share of a frame: ${after.frameMs.mean.toFixed(4)} ms mean, ${after.frameMs.most.toFixed(3)} ms at most; counts ${JSON.stringify({ ...after, generations: undefined, frameMs: undefined })}`);

  // ---- Paused and still: the session asks for no frames ----
  await page.evaluate(() => window.__controls.inspect(null));
  await page.mouse.move(5, 5);
  s = await until((s) => s.toasts.length === 0, 6000);
  await wait(3500);
  const still = await stats();
  ok('paused and still, no timer of the session runs: it asks for no frames', still.timers === false && s.speed === 0, still.timers);

  // ---- Saves: a slot and the autosave; the game plays on from each ----
  s = await session();
  const slot = await page.evaluate(() => window.__osw.save('rs-session'));
  ok('the game saves into a slot', slot === 'rs-session', slot);
  await page.keyboard.press('1');
  await wait(1500);
  await page.keyboard.press('0');
  const later = await until((x) => x.speed === 0);
  const auto = await page.evaluate(() => window.__osw.autosave());
  ok(`and into its autosave (${auto})`, typeof auto === 'string' && auto.startsWith('autosave'), auto);
  if (await opened('save=rs-session')) {
    const again = await session();
    ok(`the game plays on from the slot (day ${again.day}, minute ${again.minute}, ${again.household})`, again.day === s.day && Math.abs(again.minute - s.minute) <= 1 && again.household === s.household && again.household !== '', { saved: [s.day, s.minute, s.household], opened: [again.day, again.minute, again.household] });
    const a = await minute();
    await page.keyboard.press('1');
    await wait(1200);
    ok('and its clock runs', (await minute()) > a, a);
  } else ok('the slot opens', false, logs.slice(-10));
  if (await opened('continue')) {
    const again = await session();
    ok(`Continue opens the newest save: the autosave (minute ${again.minute})`, Math.abs(again.minute - later.minute) <= 1 && again.household === s.household, { saved: later.minute, opened: again.minute });
  } else ok('Continue opens', false, logs.slice(-10));
  const errors = logs.filter((l) => l.startsWith('pageerror') || /panicked|RuntimeError|WebGPU: /.test(l));
  ok('no errors', errors.length === 0, errors.slice(0, 5));
  await context.close();
}

await browser.close();
server.stop?.();
process.exit(failed ? 1 : 0);
