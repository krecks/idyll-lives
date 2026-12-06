#!/usr/bin/env bun
/**
 * Checks the Rust client's resident voices (RUST-PLAN.md ML-05) in Chromium: with voices on, the village save's
 * inspected resident says a line through the ML worker's speech, the clip plays on the voices' bus (the mixer
 * reports speaking), their mouth follows it (the resident's row has a viseme track), the subtitle is kept for the
 * speech bubble; lines come by themselves as the game plays; and slow frames while speech is made step the voices
 * down from the graphics card to the processor, with the toast.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-voices.mjs [--port 5491] [--url http://…] [--seconds 60] [--llm]
 *     [--thread worker|main] [--shot <png>] [--quick] [--headed]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`), and the voice model under web/public/voice (the main checkout's).
 * Prints a line a check and the director's counts; exits non-zero when a check fails. Reads `__voices.stats()`
 * (`render-plan/hooks.md`), `__osw.mix()` and `__osw.session()`.
 */

import { devServer, launch, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const seconds = Number(flag('seconds', '60'));
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5491')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let failed = 0;
const ok = (name, pass, got) => {
  if (!pass) failed++;
  console.log(`${pass ? 'ok  ' : 'FAIL'} ${name}${pass ? '' : `: ${JSON.stringify(got)?.slice(0, 1200)}`}`);
};

const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const voices = () => page.evaluate(() => window.__voices.stats()).catch(() => null);
async function until(test, ms) {
  let s = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    s = await voices();
    if (s && test(s)) return s;
    await wait(200);
  }
  return s;
}

await page.goto(`${server.url}/menu/still.jpg`);
const cdp = await context.newCDPSession(page);
await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
await cdp.detach();
// `--llm`: the model writes the lines. The game does not run the device test: ML-04's page runs it here first and
// keeps the report on this origin, where the game reads it.
const llm = args.includes('--llm');
if (llm) {
  await page.goto(`${server.url}/rs/ml-service.html`);
  await page.waitForFunction(() => typeof window.__mlService === 'function', null, { timeout: 60_000 });
  const report = await page.evaluate(() => window.__mlService({}));
  ok('the device test (ML-04\'s page) finds the model usable here', report?.usable === true || report?.report?.usable === true, report);
}
await page.evaluate((writer) => {
  localStorage.setItem('open-sims-wasm.settings', JSON.stringify({ voices: true, voiceDevice: 'auto', subtitles: true, voiceWriter: writer, settingsVersion: 3 }));
}, llm ? 'llm' : 'lines');
await page.goto(`${server.url}/rs/?lot=1${flag('thread', 'worker') === 'main' ? '&thread=main' : ''}`);
let revealed = false;
for (const end = Date.now() + 120_000; Date.now() < end && !revealed; ) {
  revealed = await page.evaluate(async () => typeof window.__voices?.stats === 'function' && (await window.__gameStats()).session?.revealed === true).catch(() => false);
  if (!revealed) await wait(250);
}
if (!revealed) {
  ok('the village save opens', false, logs.slice(-15));
  process.exit(1);
}
// The first press starts the sound.
await page.mouse.click(20, 20);

// ---- The voices load ----
let v = await until((v) => v.services?.voice === 'Ready', 90_000);
ok('voices on: the speech loads in the ML worker, on the graphics card', v?.services?.voice === 'Ready' && v.services.voiceDevice === 'gpu', [v, logs.slice(-10)]);
ok(`the lines are in, the director speaks English, its lines ${llm ? "the model's" : 'hand-written'}`, v?.language === 'english' && v.writer === (llm ? 'llm' : 'lines'), v);
if (llm) {
  v = await until((v) => v.services?.llm === 'Ready', 90_000);
  ok('the model loads for its lines', v?.services?.llm === 'Ready', v);
}

// ---- A line said by the inspected resident ----
const sims = await page.evaluate(() => window.__osw.sims());
const home = sims.find((s) => s.away === null && s.plot !== null) ?? sims[0];
await page.evaluate((id) => window.__controls.inspect(id), home.id);
const text = 'Hello there, what a lovely day it is today. Shall we go for a walk in the park?';
await page.evaluate(([id, t]) => window.__voices.say(id, t), [home.id, text]);
let mixed = null;
v = await until((v) => v.spoken >= 1 && v.mouths.length > 0, 20_000);
for (let i = 0; i < 20 && !(mixed?.speaking > 0); i++) {
  mixed = await page.evaluate(() => window.__osw.mix());
  await wait(50);
}
ok(`${home.name} says it: spoken, their mouth has the line's track (row ${home.id})`, v?.spoken >= 1 && v.mouths.includes(home.id), v);
ok('the clip plays on the voices bus (the mixer is speaking, the world gives way)', mixed?.speaking > 0, mixed);
ok('the subtitle is kept for the bubble: the first piece, for its length and the linger', v?.said?.some((s) => s.id === home.id && text.startsWith(s.text)), v?.said);
ok('the heard list has the line', v?.heard?.some((h) => h.startsWith(`${home.id} bench:`)), v?.heard);
const after = await until((v) => v.speaking === 0 && v.mouths.length === 0, 30_000);
ok('the line ends: nobody speaking, the mouth rests', after?.speaking === 0 && after.mouths.length === 0, after);

// ---- The mouth follows the line: a resident drawn on screen (the lot view draws the ground storey only) ----
let mover = null;
let segs = new Set();
for (const s of sims.filter((s) => s.away === null && s.plot !== null).slice(0, 6)) {
  await page.evaluate((id) => window.__controls.follow(id), s.id);
  await wait(800);
  for (let i = 0; i < 12; i++) {
    await page.mouse.move(640, 400);
    await page.mouse.wheel(0, -400);
    await wait(40);
  }
  await wait(1200);
  await page.evaluate(([id, t]) => window.__voices.say(id, t), [s.id, `Oh look, ${s.name.split(' ')[0]}, the apples by the fence are ripe at last.`]);
  await until((v) => v.mouths.includes(s.id), 15_000);
  segs = new Set();
  for (let i = 0; i < 25; i++) {
    const v = await voices();
    v?.mouths?.forEach((row, k) => row === s.id && segs.add(v.segments[k]));
    if (i === 8 && flag('shot', null)) await page.screenshot({ path: flag('shot', null) });
    await wait(80);
  }
  await until((v) => v.speaking === 0, 20_000);
  if (segs.size >= 3) {
    mover = s;
    break;
  }
}
ok(`the mouth goes through the line's shapes as it plays (${mover?.name ?? 'nobody drawn'})`, segs.size >= 3, [...segs]);
await page.evaluate(() => window.__controls.follow(null));
if (args.includes('--quick')) process.exit(failed ? 1 : 0);

// ---- Lines come by themselves as the game plays ----
await page.keyboard.press('2');
const began = Date.now();
let natural = null;
while (Date.now() - began < seconds * 1000) {
  natural = await voices();
  if (natural?.heard?.some((h) => !h.includes(' bench:'))) break;
  await wait(500);
}
if (llm) {
  // (A moment the model writes for: wait for one of its lines rather than any.)
  while (Date.now() - began < seconds * 1000 && !natural?.heard?.some((h) => h.includes(' llm:'))) {
    await wait(500);
    natural = await voices();
  }
}
const own = natural?.heard?.filter((h) => !h.includes(' bench:')) ?? [];
if (llm) ok('the model wrote one of them', own.some((h) => h.includes(' llm:')), natural);
ok(`lines come by themselves in ${seconds} s of play (the inspected resident's events)`, own.length > 0, natural);
natural = await until((v) => v.spoken >= 2, 15_000);
ok('and are spoken', natural?.spoken >= 2, natural);
console.log(`     heard: ${JSON.stringify(own.slice(-4))}`);
console.log(`     ${JSON.stringify({ spoken: natural?.spoken, dropped: natural?.dropped, services: natural?.services, frameMs: natural?.frameMs })}`);

// ---- The step-down: slow frames while speech is made ----
await page.keyboard.press('1');
await page.evaluate(() => window.__voices.stall(70));
let n = 0;
const stepBegan = Date.now();
let stepped = null;
while (Date.now() - stepBegan < 60_000) {
  // Fresh text each time: made, not taken from the clip cache.
  await page.evaluate(([id, t]) => window.__voices.say(id, t), [home.id, `Line number ${n++}, said to keep the voices busy for a while.`]);
  await wait(150);
  stepped = await voices();
  if (stepped?.steppedDown > 0 || stepped?.paused) break;
}
await page.evaluate(() => window.__voices.stall(0));
ok('slow frames while speech is made step Auto down to the processor (not paused)', stepped?.steppedDown === 1 && !stepped.paused, stepped);
const toasts = (await page.evaluate(() => window.__osw.session())).toasts;
ok('with the toast', toasts.some((t) => t.includes("switching to this computer's processor")), toasts);
v = await until((v) => v.services?.voice === 'Ready', 60_000);
ok('the voices load again on the processor and speak there', v?.services?.voiceDevice === 'cpu' && v.services.voice === 'Ready', v);
await page.evaluate(([id, t]) => window.__voices.say(id, t), [home.id, 'And now from the processor, a short line.']);
v = await until((v) => v.heard.some((h) => h.includes('from the processor')) && v.spoken > (stepped?.spoken ?? 0), 20_000);
ok('a line said on the processor', v?.spoken > (stepped?.spoken ?? 0), v);
console.log(`     after: ${JSON.stringify({ spoken: v?.spoken, dropped: v?.dropped, services: v?.services, frameMs: v?.frameMs })}`);
const errors = logs.filter((l) => /pageerror|panicked|RuntimeError/.test(l));
ok('no page error or panic', errors.length === 0, errors.slice(0, 5));

await context.close();
await browser.close();
server.stop();
process.exit(failed ? 1 : 0);
