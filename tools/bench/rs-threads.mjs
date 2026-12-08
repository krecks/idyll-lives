#!/usr/bin/env bun
/**
 * Checks the Rust client's threads and input (RUST-PLAN.md A-02) in Chromium, once with the client in its worker
 * and once on the main thread (`?thread=main`): every thread says it is isolated; the canvas follows the window's
 * size and the pixel ratio; pointer, wheel and key events reach the client with their fields; a held key moves a
 * camera frame by frame and stops with the key or the focus; a right press cancels a drag; the shell's rules
 * (game keys, wheel, the browser's menu, pointer capture); the main thread's state and services (`localStorage`
 * and another tab's write, reduced motion, the first gesture, the clipboard, the cursor, a picked and a dropped
 * file, `pagehide`, a panic). The client says what it knows through its probe (`?probe=input`, a bench build:
 * `crates/client/app/src/main_loop.rs`), as JSON in the page's title.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-threads.mjs [--port 5391] [--url http://…] [--threads worker,main] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`).
 * Prints a line a check; exits non-zero when one fails.
 */

import { devServer, launch } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker,main').split(',');
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5391')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};

/** The probe's report. */
const probe = (page) => page.evaluate(() => JSON.parse(document.title));
/** Waits until the probe's report `p` meets `test` (an expression); the report, or what it was when time ran out. */
async function until(page, test, timeout = 5000) {
  const met = (src) => {
    try {
      return Boolean(new Function('p', `return ${src}`)(JSON.parse(document.title)));
    } catch {
      return false;
    }
  };
  await page.waitForFunction(met, test, { timeout, polling: 20 }).catch(() => {});
  return probe(page).catch(() => null);
}
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const thread of threads) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1, permissions: ['clipboard-read', 'clipboard-write'] });
  await context.addInitScript(() => localStorage.setItem('ll.probe.seed', 'from the page'));
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const ok = (name, pass, got) => check(thread, name, pass, got);
  const said = async (line) => {
    for (let i = 0; i < 100 && !logs.includes(line); i++) await wait(20);
    return logs.includes(line);
  };

  await page.goto(`${server.url}/?probe=input${thread === 'main' ? '&thread=main' : ''}`);
  let p = await until(page, 'p.canvas[0] === 1280', 20_000);
  if (!p) {
    ok('the client starts and reports', false, logs);
    await context.close();
    continue;
  }

  // ---- Threads ----
  ok('the client runs on the asked thread', p.thread === thread, p.thread);
  ok('the shell says it is isolated', await said('[shell] alive, isolated: true'), logs);
  ok('the client says it is isolated', (await said(`[client] alive (${thread === 'main' ? 'main thread' : 'worker'}), isolated: true`)) && p.isolated, logs);
  ok('the sim worker says it is isolated', (await said('[sim] alive, isolated: true')) && (await said('[shell] sim worker alive, isolated: true')), logs);

  // ---- Size and pixel ratio ----
  ok('the canvas has the window’s size', p.canvas[0] === 1280 && p.canvas[1] === 720 && p.css[0] === 1280 && p.ratio === 1, p);
  await page.setViewportSize({ width: 1000, height: 600 });
  p = await until(page, 'p.canvas[0] === 1000 && p.canvas[1] === 600');
  ok('a window resize resizes the canvas', p.canvas[0] === 1000 && p.canvas[1] === 600 && p.css[0] === 1000, p);
  const cdp = await context.newCDPSession(page);
  // (Chromium's emulation tells a page nothing of a ratio that changes alone, as a zoom or another screen would:
  // the width changes by a pixel with it.)
  await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1001, height: 600, deviceScaleFactor: 2, mobile: false });
  p = await until(page, 'p.ratio === 2 && p.canvas[0] === 2002');
  ok('a pixel-ratio change resizes the canvas', p.ratio === 2 && p.canvas[0] === 2002 && p.canvas[1] === 1200 && p.css[0] === 1001, p);
  await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 720, deviceScaleFactor: 1, mobile: false });
  p = await until(page, 'p.ratio === 1 && p.canvas[0] === 1280');
  ok('and back', p.ratio === 1 && p.canvas[0] === 1280 && p.canvas[1] === 720, p);

  // ---- State at start ----
  ok('localStorage is known at start', p.stored === 'from the page', p.stored);

  // (What the page's own later listeners see of each event: whether the shell prevented its default.)
  await page.evaluate(() => {
    window.__seen = [];
    for (const kind of ['keydown', 'wheel', 'contextmenu', 'pointerdown']) window.addEventListener(kind, (e) => window.__seen.push([kind, e.key ?? e.button ?? '', e.defaultPrevented]));
  });
  const seen = (kind, what) => page.evaluate(([kind, what]) => window.__seen.findLast((s) => s[0] === kind && (what === undefined || s[1] === what))?.[2], [kind, what]);

  // ---- Pointer ----
  await page.mouse.move(300, 200);
  p = await until(page, 'p.last?.pointer === "Move" && p.last.x === 300');
  ok('a pointer move arrives', p.last?.pointer === 'Move' && p.last.x === 300 && p.last.y === 200 && p.last.button === -1 && p.last.type === 'Mouse', p.last);
  await page.mouse.down();
  p = await until(page, 'p.stroke === "held"');
  ok('a press arrives and starts a drag', p.stroke === 'held' && p.buttons === 1 && p.last.button === 0, p);
  // (Not checked before the press: Playwright's own `evaluate` counts as a gesture to the browser.)
  ok('the first gesture is told', p.activated === true, p);
  ok('the canvas keeps the pointer', await page.evaluate(() => document.getElementById('view').hasPointerCapture(1)), null);
  await page.mouse.move(340, 230, { steps: 4 });
  p = await until(page, 'p.last?.x === 340');
  ok('the drag is followed', p.last.x === 340 && p.last.buttons === 1 && p.stroke === 'held', p);
  await page.mouse.down({ button: 'right' });
  p = await until(page, 'p.stroke === "cancelled"');
  ok('a right-click cancels the drag', p.stroke === 'cancelled' && p.buttons === 3, p);
  await page.mouse.up({ button: 'right' });
  await page.mouse.up();
  p = await until(page, 'p.buttons === 0');
  ok('the buttons are let go', p.buttons === 0 && p.stroke === 'cancelled', p);
  ok('the browser’s menu is kept off', (await seen('contextmenu')) === true, await page.evaluate(() => window.__seen));
  await page.mouse.down();
  await page.mouse.up();
  p = await until(page, 'p.stroke === "done"');
  ok('a press and release is a finished stroke', p.stroke === 'done', p);
  await page.mouse.dblclick(320, 210);
  p = await until(page, 'p.last?.pointer === "Click" && p.last.clicks === 2');
  ok('a double click says its count', p.last?.pointer === 'Click' && p.last.clicks === 2, p.last);
  await page.mouse.click(320, 210, { button: 'middle' });
  ok('a middle press loses its default (autoscroll)', (await seen('pointerdown', 1)) === true, null);

  // (A measure, not a check: from the browser making a pointer event to the client's frame acting on it.)
  const start = (await probe(page)).waits;
  await page.mouse.down();
  for (let i = 0; i < 240; i++) {
    await page.mouse.move(320 + (i % 60) * 4, 210 + (i % 7));
    await wait(4);
  }
  await page.mouse.up();
  p = await until(page, 'p.buttons === 0 && p.last.pointer === "Click"');
  const [events, sum] = [p.waits[0] - start[0], p.waits[1] - start[1]];
  console.log(`     ${thread.padEnd(6)} a pointer event waits ${(sum / events).toFixed(1)} ms for its frame (mean of ${events} in a drag; longest ${p.waits[2].toFixed(1)} ms since the start)`);

  // ---- Wheel ----
  let before = p.wheels;
  await page.mouse.wheel(0, 120);
  p = await until(page, `p.wheels === ${before + 1}`);
  ok('a wheel turn arrives', p.wheels === before + 1 && p.last.wheel?.[1] === 120 && p.last.deltaMode === 0, p.last);
  ok('the wheel over the canvas is the game’s', (await seen('wheel')) === true, null);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -60);
  p = await until(page, `p.wheels === ${before + 2}`);
  await page.keyboard.up('Control');
  ok('Ctrl+wheel arrives with Ctrl and does not zoom the page', p.last.wheel?.[1] === -60 && (p.last.mods & 2) === 2 && (await seen('wheel')) === true, p.last);

  // ---- Keys: a held key moves the camera frame by frame ----
  await until(page, 'p.keys > 0 && p.last.key === "Control" && !p.last.down');
  await wait(100);
  const idle = (await probe(page)).frames;
  await wait(400);
  ok('no frames while nothing happens', (await probe(page)).frames === idle, [(await probe(page)).frames, idle]);
  await page.keyboard.down('KeyW');
  p = await until(page, 'p.held.includes("KeyW") && p.pan[1] > 0');
  const [from, at] = [p.pan[1], Date.now()];
  ok('a key press arrives with key and code', p.last.key === 'w' && p.last.code === 'KeyW' && p.last.down && p.last.mods === 0 && !p.last.editable, p.last);
  await wait(500);
  p = await probe(page);
  const [moved, secs] = [p.pan[1] - from, (Date.now() - at) / 1000];
  ok('the held key moves the camera every frame', p.held.includes('KeyW') && moved > 0.9 * secs * 0.6 && moved < 0.9 * secs * 1.4, { moved, secs });
  await page.keyboard.down('KeyQ');
  p = await until(page, 'p.turn > 0');
  ok('two held keys move it together', p.held.length === 2 && p.turn > 0, p.held);
  await page.keyboard.up('KeyW');
  await page.keyboard.up('KeyQ');
  p = await until(page, 'p.held.length === 0');
  const rest = p.pan[1];
  await wait(300);
  p = await probe(page);
  ok('the camera stops with the keys', p.held.length === 0 && p.pan[1] === rest, p);
  await page.keyboard.down('KeyD');
  await until(page, 'p.pan[0] > 0');
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  p = await until(page, 'p.held.length === 0 && !p.focused');
  ok('a blur lets every key go', p.held.length === 0 && p.focused === false, p);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await page.keyboard.up('KeyD');
  p = await until(page, 'p.focused');
  ok('the focus comes back', p.focused === true, p.focused);

  // ---- The shell's key rules ----
  for (const key of [' ', 'Tab', 'F3', 'PageDown']) {
    await page.keyboard.press(key === ' ' ? 'Space' : key);
    ok(`${key === ' ' ? 'Space' : key} is the game’s`, (await seen('keydown', key)) === true, null);
  }
  await page.keyboard.press('Control+z');
  ok('Ctrl+Z is the game’s', (await seen('keydown', 'z')) === true, null);
  await page.keyboard.press('a');
  ok('a letter stays the browser’s', (await seen('keydown', 'a')) === false, null);
  // (The client's frames are behind these presses: the next check must not read the first Space.)
  await until(page, 'p.last.key === "a" && !p.last.down');
  await page.evaluate(() => {
    const field = document.body.appendChild(document.createElement('input'));
    field.id = 'field';
    field.style.cssText = 'position:fixed;top:0;left:0;z-index:9';
    field.focus();
  });
  await page.keyboard.press('Space');
  p = await until(page, 'p.last.key === " " && !p.last.down');
  ok('no key is taken while text is typed', (await seen('keydown', ' ')) === false && p.last.editable === true, p.last);
  await page.mouse.click(5, 5, { button: 'right' });
  ok('a text field keeps the browser’s menu', (await seen('contextmenu')) === false, null);
  await page.evaluate(() => document.getElementById('field').remove());

  // ---- The main thread's state and services ----
  const other = await context.newPage();
  await other.goto(`${server.url}/isolation-sw.js`);
  await other.evaluate(() => localStorage.setItem('ll.probe.seed', 'from another tab'));
  p = await until(page, 'p.stored === "from another tab"');
  ok('another tab’s write arrives', p.stored === 'from another tab', p.stored);
  await other.close();
  await page.bringToFront();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  p = await until(page, 'p.reducedMotion');
  ok('reduced motion arrives', p.reducedMotion === true, p.reducedMotion);
  await page.mouse.click(600, 400);
  await page.keyboard.press('1');
  for (let i = 0; i < 50 && (await page.evaluate(() => localStorage.getItem('ll.probe'))) !== 'written'; i++) await wait(20);
  ok('the client writes localStorage', (await page.evaluate(() => localStorage.getItem('ll.probe'))) === 'written', null);
  await page.keyboard.press('2');
  for (let i = 0; i < 50 && (await page.evaluate(() => localStorage.getItem('ll.probe'))) !== null; i++) await wait(20);
  ok('and removes from it', (await page.evaluate(() => localStorage.getItem('ll.probe'))) === null, null);
  await page.keyboard.press('3');
  p = await until(page, 'p.clipboard');
  ok('the clipboard is written and read', p.clipboard?.[0] === 7 && p.clipboard[1] === 'from the client', p.clipboard);
  await page.keyboard.press('4');
  for (let i = 0; i < 50 && (await page.evaluate(() => document.getElementById('view').style.cursor)) !== 'grabbing'; i++) await wait(20);
  ok('the cursor is set', (await page.evaluate(() => document.getElementById('view').style.cursor)) === 'grabbing', null);
  const chooser = page.waitForEvent('filechooser', { timeout: 5000 }).catch(() => null);
  await page.keyboard.press('5');
  await (await chooser)?.setFiles({ name: 'note.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') });
  p = await until(page, 'p.file?.[0] === 9');
  ok('a picked file’s bytes arrive', p.file?.[0] === 9 && p.file[1] === 'note.txt' && p.file[2] === 5, p.file);
  const dropped = await page.evaluate(() => {
    const data = new DataTransfer();
    data.items.add(new File(['abc'], 'model.glb'));
    return !window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }));
  });
  p = await until(page, 'p.file?.[0] === 0');
  ok('a dropped file’s bytes arrive, and the page stays', dropped && p.file?.[1] === 'model.glb' && p.file[2] === 3, p.file);
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { value: true, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  p = await until(page, '!p.visible');
  ok('a hidden page is told', p.visible === false, p.visible);
  await page.evaluate(() => {
    delete document.hidden;
    document.dispatchEvent(new Event('visibilitychange'));
  });
  p = await until(page, 'p.visible');
  ok('and a shown one', p.visible === true, p.visible);
  await page.evaluate(() => window.dispatchEvent(new Event('pagehide')));
  p = await until(page, 'p.pageHide');
  ok('pagehide reaches the client, and the sim worker is told to save', p.pageHide === true && (await said('[sim] save now (pagehide)')), logs.slice(-4));

  // ---- The client stops ----
  await page.keyboard.press('9');
  // (The crash screen the shell builds in place of the loading screen: its title, and the panic under "What happened".
  // The sim worker is told to save only when that screen's "Save and reload" is pressed, so no `saveNow` here.)
  const stopped = await page.waitForFunction(() => document.getElementById('crash-title')?.textContent ?? '', null, { timeout: 5000 }).then((h) => h.jsonValue(), () => '');
  const detail = await page.evaluate(() => document.querySelector('.crash p.detail')?.textContent ?? '');
  ok('a panic is said on the page', stopped.startsWith('The game stopped') && detail.includes("the probe's panic"), [stopped, detail, logs.slice(-4)]);

  await context.close();
}

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
