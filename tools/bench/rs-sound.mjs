#!/usr/bin/env bun
/**
 * Checks the Rust client's sound (RUST-PLAN.md AU-03) in Chromium: nothing sounds before the first gesture; a press
 * makes the context, the mixer's node and the sounds' job worker; the world's loops, the street, the birds and the
 * feet play through the mixer as the village save runs at speed; the bench hooks `__osw.sound()`, `.mix()` and
 * `.soundOf()` answer as the TypeScript client's; a hidden tab stops sound and a shown one starts it again; a blurred
 * window fades the master out (with "Mute in background") and the next press brings it back.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-sound.mjs [--port 5473] [--url http://…] [--seconds 40] [--headed] [--threads worker,main]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). Prints a line a check and what the mixer did; exits non-zero when
 * a check fails. The checks read the engine's own stats (voices playing, the output's peak, errors), through
 * `__gameStats().session.sound`.
 */

import { devServer, launch, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker').split(',');
const seconds = Number(flag('seconds', '40'));
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5473')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const thread of threads) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const ok = (name, pass, got) => {
    if (!pass) failed++;
    console.log(`${pass ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${pass ? '' : `: ${JSON.stringify(got)?.slice(0, 900)}`}`);
  };
  const url = `${server.url}/rs/?lot=1${thread === 'main' ? '&thread=main' : ''}`;
  const sound = () => page.evaluate(async () => (await window.__gameStats()).session?.sound ?? null);
  async function until(test, ms = 20_000) {
    let s = null;
    for (const end = Date.now() + ms; Date.now() < end; ) {
      s = await sound().catch(() => null);
      if (s && test(s)) return s;
      await wait(150);
    }
    return s;
  }

  await page.goto(`${server.url}/menu/still.jpg`);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
  await page.goto(url);
  let revealed = false;
  for (const end = Date.now() + 120_000; Date.now() < end && !revealed; ) {
    revealed = await page.evaluate(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true).catch(() => false);
    if (!revealed) await wait(250);
  }
  if (!revealed) {
    ok('the village save opens', false, logs.slice(-15));
    await context.close();
    continue;
  }

  // ---- Nothing before the first gesture ----
  await wait(1500);
  // (A page the tool navigated to may have had activation already: then the sound starts at once, as it should.)
  const active = await page.evaluate(() => navigator.userActivation.hasBeenActive);
  if (!active) {
    ok('nothing is made before a gesture: no mixer, no sound', (await sound()) === null, await sound());
    ok('__osw.mix() is null before sound can play', (await page.evaluate(() => window.__osw.mix())) === null, null);
  } else {
    ok('a page that has had a gesture already starts sound at once', (await until((s) => s.running, 30_000))?.running === true, await sound());
  }

  // ---- soundOf: pure, as the TypeScript's ----
  const of = (...a) => page.evaluate((a) => window.__osw.soundOf(...a), a);
  const shower = await of('showerStall', 'shower');
  ok('soundOf(showerStall, shower): the loop is shower', shower.loop === 'shower', shower);
  const fountain = await of('garden.fountain', null);
  ok('soundOf(fountain): it sounds by itself', fountain.ambient === 'fountain', fountain);
  const none = await of('nothing', null);
  ok('soundOf(nothing): nothing', none.loop === null && none.end === null && none.ambient === null, none);

  // ---- The first press starts it ----
  await page.mouse.click(20, 20);
  let s = await until((s) => s.running && s.rooms, 60_000);
  ok('a press makes the context and the mixer: running, the three rooms connected', s?.running === true && s.rooms === true, s);
  ok('the worklet runs: frames advance, no bad record', s?.frames > 0 && s.errors === 0, s);
  const m = await page.evaluate(() => window.__osw.mix());
  ok('__osw.mix() reports speaking, duck, limiting and the bus levels', m && m.speaking === 0 && m.duck === 1 && m.limiting === 0 && m.effects === 0.5 && m.world > 0 && m.voices > 0 && m.music === 1, m);

  // ---- The interface's blips: the first asks for the sound, the next ones play ----
  for (const k of ['2', '1', '2', '1']) {
    await page.keyboard.press(k);
    await wait(700);
  }
  s = await until((s) => s.blips > 0, 5000);
  ok('the speed keys blip through the effects bus', s && s.blips > 0 && s.errors === 0, s);

  // ---- The village plays at speed ----
  await page.keyboard.press('3');
  const seen = { loops: new Set(), once: new Set(), cars: 0, steps: 0, walkers: 0, birds: 0 };
  const began = Date.now();
  let last = s;
  while (Date.now() - began < seconds * 1000) {
    await wait(400);
    const w = await page.evaluate(() => window.__osw.sound());
    if (w) {
      Object.keys(w.loops).forEach((k) => seen.loops.add(k));
      w.once.forEach((o) => seen.once.add(o.kind));
      seen.cars = Math.max(seen.cars, w.outside.cars.length);
      seen.steps = Math.max(seen.steps, w.steps.steps);
      seen.walkers = Math.max(seen.walkers, w.steps.walkers);
    }
    last = (await sound()) ?? last;
  }
  console.log(`     ${thread}: loops ${[...seen.loops].join(',') || '-'} | once ${[...seen.once].join(',') || '-'} | cars ${seen.cars} | steps ${seen.steps} (walkers ${seen.walkers})`);
  console.log(`     ${thread}: ${JSON.stringify(last)}`);
  const w = await page.evaluate(() => window.__osw.sound());
  ok('__osw.sound() has the TypeScript\'s shape', w && typeof w.loops === 'object' && typeof w.places === 'object' && Array.isArray(w.once) && typeof w.radius === 'number' && 'steps' in w && 'outside' in w && 'piece' in w, w);
  ok('something of the world was heard (a loop, a step, a car or a sound once)', seen.loops.size + seen.steps + seen.cars + seen.once.size > 0, seen);
  ok('the mixer was fed and the engine took it all: voices played, a peak, no bad record', last.records > 20 && last.uploads >= 4 && last.errors === 0 && last.peak > 0, last);
  ok('the producer is cheap: the tick and the world\'s frame under 0.5 ms a frame on average', last.tickMs.mean < 0.5 && last.frameMs.mean < 0.5, [last.tickMs, last.frameMs]);

  // ---- Hidden and shown ----
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  s = await until((s) => !s.running, 5000);
  ok('a hidden tab stops sound', s && s.running === false, s);
  await wait(700);
  const quiet = await sound();
  await wait(700);
  const quiet2 = await sound();
  ok('the suspended context makes no frames', quiet2.frames - quiet.frames < 20_000, [quiet.frames, quiet2.frames]);
  await page.evaluate(() => {
    delete document.hidden;
    document.dispatchEvent(new Event('visibilitychange'));
  });
  s = await until((s) => s.running, 8000);
  ok('a shown tab starts it again', s && s.running === true, s);

  // ---- Blur and focus ----
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  s = await until((s) => s.away && s.master === 0, 5000);
  ok('another window with the focus: the master fades out (Mute in background)', s && s.away === true && s.master === 0, s);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  s = await until((s) => !s.away && s.master > 0, 5000);
  ok('the focus back: the master is back', s && s.away === false && s.master > 0, s);

  ok('no error in the page', !logs.some((l) => /panic|pageerror|RuntimeError/i.test(l)), logs.filter((l) => /panic|pageerror|RuntimeError|error/i.test(l)).slice(-5));
  await context.close();
}

await browser.close();
if (server.started) server.stop();
console.log(failed ? `${failed} check(s) failed` : 'all checks passed');
process.exit(failed ? 1 : 0);
