#!/usr/bin/env bun
/**
 * The Rust client's interface spike (RUST-PLAN.md U-01, GATE-2) in Chromium: the client says what it knows through
 * its probe (`?probe=ui`, a bench build: the first panel of `crates/client/app/src/main_loop/kit_page.rs`, made of
 * the kit's widgets since U-02; `rs-kit.mjs` checks the widgets themselves), as JSON in the page's title.
 *
 * - Checks, with the client in its worker and on the main thread: Playwright's `getByRole` click on a button drawn on
 *   the canvas, a keyboard click, `fill` on the text field and its `.value`, typing, a composition (an IME's, made
 *   through DevTools), the range moved by arrow keys and by the pointer, the F3 overlay, and the hold gate (a still
 *   interface submits nothing; a hover draws pass 14 alone for as long as the button's transition runs).
 * - Text: the samples at 11 to 13 px beside Chrome's own in the same face, at pixel ratio 1 and 2: screenshots
 *   (`<out>/text-1x.png`, `text-2x.png`) and what differs (ink, width, baseline, per-pixel difference).
 * - Pass 14: a 3840 × 2160 canvas (1920 × 1080 at pixel ratio 2), interface-only frames and scene frames with 0, 8
 *   and 16 extra glass panels, the same without glass, and with the picture copied instead of composed: GPU time by
 *   pass timestamps, the client thread's time; and a cleared canvas alone, the floor under any pass 14.
 *
 *   cargo client-loader --bench && bun tools/bench/rs-ui.mjs [--port 5395] [--url http://…] [--threads worker,main]
 *     [--out render-plan/gate-2] [--json <file>] [--only checks,text,pass14] [--headed] [--throughput]
 *
 * `--throughput` (with `--only pass14 --threads main`): no vsync, so the GPU runs at its full clock and pass 14's own
 * time can be read (at vsync it moves by a factor of 3 with the clock).
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`). Gate
 * numbers are taken on the release profile (no `--dev`). Prints a line a check; exits non-zero when one fails.
 */

import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { ROOT, devServer, launch } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker,main').split(',');
const only = flag('only', 'checks,text,pass14').split(',');
const out = resolve(ROOT, flag('out', 'render-plan/gate-2'));
mkdirSync(out, { recursive: true });
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5395')) });
// (`--throughput`: no vsync and no frame-rate limit. At vsync an interface-only frame leaves the GPU nearly idle and
// Apple's lowers its clock: pass 14's time then moves by a factor of 3 and cannot carry a budget, gpu-budget.md.)
const throughput = args.includes('--throughput');
const { browser } = await launch({ headless: !args.includes('--headed'), throughput });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const result = { checks: {}, text: {}, pass14: [] };

/** The probe's report, or null. */
const probe = (page) => page.evaluate(() => JSON.parse(document.title)).catch(() => null);
/** Waits until the report `p` meets `test` (an expression); the report, or what it was when time ran out. */
async function until(page, test, timeout = 5000) {
  const met = (src) => {
    try {
      return Boolean(new Function('p', `return ${src}`)(JSON.parse(document.title)));
    } catch {
      return false;
    }
  };
  await page.waitForFunction(met, test, { timeout, polling: 20 }).catch(() => {});
  return probe(page);
}

/** The spike's page in a window of `width` × `height` CSS pixels at `ratio`. */
async function open({ width, height, ratio, query }) {
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: ratio });
  // (Without vsync the client's own cap, a new player's 60, would still hold the frames back.)
  if (throughput) await context.addInitScript(() => localStorage.setItem('open-sims-wasm.settings', JSON.stringify({ fpsCap: 0 })));
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  await page.goto(`${server.url}/rs/?probe=ui${query}`);
  const p = await until(page, 'p.ui && p.frames >= 1 && p.canvas[0] > 300', 30_000);
  return { context, page, logs, p };
}

/** Counts the client thread's submits, canvas textures and frame requests (`self.__counts`). */
function patch() {
  if (self.__counts) return true;
  const counts = (self.__counts = { submit: 0, texture: 0, raf: 0 });
  const wrap = (proto, name, key) => {
    const was = proto[name];
    proto[name] = function (...a) {
      counts[key]++;
      return was.apply(this, a);
    };
  };
  wrap(GPUQueue.prototype, 'submit', 'submit');
  wrap(GPUCanvasContext.prototype, 'getCurrentTexture', 'texture');
  const raf = self.requestAnimationFrame.bind(self);
  self.requestAnimationFrame = (callback) => {
    counts.raf++;
    return raf(callback);
  };
  return true;
}

/** Where the client runs: its worker, or the page. */
async function clientThread(page, thread) {
  if (thread === 'main') return page;
  for (let i = 0; i < 200; i++) {
    const worker = page.workers().find((w) => w.url().includes('client-worker'));
    if (worker) return worker;
    await wait(20);
  }
  return null;
}

/** The counts over `ms` from now. */
async function countOver(where, ms, during = async () => {}) {
  await where.evaluate(() => Object.assign(self.__counts, { submit: 0, texture: 0, raf: 0 }));
  await during();
  await wait(ms);
  return where.evaluate(() => ({ ...self.__counts }));
}

/** A page to read screenshots' pixels with (no image library here). */
const reader = await (await browser.newContext()).newPage();
/**
 * The ink in each of `boxes` (`[x, y, w, h]` in the picture's pixels) of a PNG: dark text on a light ground. For a
 * box: its ink as a share of full coverage summed (pixels), the ink's own box, and the coverage a pixel.
 */
async function ink(png, boxes) {
  return reader.evaluate(
    async ({ b64, boxes }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${b64}`;
      await image.decode();
      const canvas = new OffscreenCanvas(image.width, image.height);
      const g = canvas.getContext('2d');
      g.drawImage(image, 0, 0);
      return boxes.map(([x, y, w, h]) => {
        const { data } = g.getImageData(x, y, w, h);
        const lum = (i) => 0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2];
        // The ground is the box's lightest pixel; the text's own colour is #1c2430 (luminance 35).
        let ground = 0;
        for (let i = 0; i < data.length; i += 4) ground = Math.max(ground, lum(i));
        const cover = new Float32Array(w * h);
        let sum = 0;
        const box = [w, h, -1, -1];
        for (let p = 0; p < w * h; p++) {
          const c = Math.max(0, Math.min(1, (ground - lum(p * 4)) / (ground - 35)));
          cover[p] = c;
          sum += c;
          if (c > 0.15) {
            const px = p % w;
            const py = (p / w) | 0;
            box[0] = Math.min(box[0], px);
            box[1] = Math.min(box[1], py);
            box[2] = Math.max(box[2], px);
            box[3] = Math.max(box[3], py);
          }
        }
        return { sum, box, cover: Array.from(cover), w, h };
      });
    },
    { b64: png.toString('base64'), boxes },
  );
}

/**
 * Two inks of the same words compared: `a` is moved over `b` by up to 3 pixels each way and the place where they
 * differ least is taken.
 */
function compare(a, b) {
  let best = null;
  for (let dy = -3; dy <= 3; dy++) {
    for (let dx = -3; dx <= 3; dx++) {
      let diff = 0;
      let both = 0;
      for (let y = 0; y < a.h; y++) {
        for (let x = 0; x < a.w; x++) {
          const [bx, by] = [x - dx, y - dy];
          const cb = bx >= 0 && bx < b.w && by >= 0 && by < b.h ? b.cover[by * b.w + bx] : 0;
          const ca = a.cover[y * a.w + x];
          diff += Math.abs(ca - cb);
          both += Math.max(ca, cb);
        }
      }
      if (!best || diff / both < best.difference) best = { difference: diff / both, offset: [dx, dy] };
    }
  }
  const round = (v) => Math.round(v * 1000) / 1000;
  return {
    inkRatio: round(a.sum / b.sum),
    width: [a.box[2] - a.box[0] + 1, b.box[2] - b.box[0] + 1],
    // How far `a`'s ink is from `b`'s (right, down), in the picture's pixels.
    offset: best.offset,
    // The share of the ink that is not where the other's is once they are laid over each other (0: the same
    // picture; 1: nowhere the same).
    difference: round(best.difference),
  };
}

// ---- The checks, in each thread mode ----
if (only.includes('checks')) {
  for (const thread of threads) {
    const ok = (name, pass, got) => check(thread, name, pass, got);
    const { context, page, logs, p: first } = await open({ width: 1280, height: 720, ratio: 1, query: thread === 'main' ? '&thread=main' : '' });
    if (!first?.ui) {
      ok('the interface starts and draws', false, logs);
      await context.close();
      continue;
    }
    // (New glyphs come in at most 96 a frame: the panel is whole a few frames after the first.)
    let p = await until(page, 'p.quads > 300');
    ok('the interface starts and draws', p.frames >= 1 && p.quads > 300, p);
    p = first;
    ok('the first frame is the picture, the glass copy and pass 14', p.last.passes === 5 || p.frames > 1, p.last);

    // ---- The mirror: a button ----
    const button = page.getByRole('button', { name: 'Count' });
    await button.click();
    p = await until(page, 'p.count === 1');
    ok('getByRole click on the button reaches the drawn widget', p.count === 1, p.count);
    const said = await page
      .waitForFunction(() => document.querySelector('#mirror [role=status]')?.textContent === 'Pressed 1 times', null, { timeout: 2000 })
      .then(() => true, () => false);
    ok('the status is a live region with the new words', said, await page.locator('#mirror [role=status]').textContent());
    await button.focus();
    await page.keyboard.press('Enter');
    p = await until(page, 'p.count === 2');
    ok('a keyboard click activates the button', p.count === 2, p.count);

    // ---- The mirror: the text field ----
    const field = page.getByRole('textbox', { name: 'Street name' });
    await field.fill('Bench Street');
    p = await until(page, 'p.name === "Bench Street" && p.live');
    ok('fill on the text field reaches the client', p.name === 'Bench Street', p.name);
    ok('the field reads back by .value', (await page.evaluate(() => document.querySelector('#mirror input[type=text]').value)) === 'Bench Street', null);
    ok('with the focus the real field shows the text (the client does not draw it)', p.live === true, p.live);
    await page.keyboard.press('End');
    await page.keyboard.type(' 12');
    p = await until(page, 'p.name === "Bench Street 12"');
    ok('typing goes on in the field', p.name === 'Bench Street 12', p.name);
    await page.keyboard.press('Enter');
    // The same words, drawn by the browser (focused) and by the client (not): where the ink is.
    const [fx, fy, fw, fh] = p.rects.field;
    const clip = { x: fx, y: fy, width: fw, height: fh };
    await wait(700); // (The caret is in its shown half-second.)
    const focused = await page.screenshot({ clip });
    await page.mouse.click(900, 600);
    p = await until(page, 'p.live === false');
    ok('without the focus the client draws the text again', p.live === false, p.live);
    await wait(150);
    const drawn = await page.screenshot({ clip });
    writeFileSync(join(out, `field-focused-${thread}.png`), focused);
    writeFileSync(join(out, `field-drawn-${thread}.png`), drawn);
    // (Without the caret's column: the text ends before the field's right half.)
    const inside = [[12, 3, Math.floor(fw / 2), fh - 6]];
    const [a] = await ink(drawn, inside);
    const [b] = await ink(focused, inside);
    const hand = compare(a, b);
    ok('the drawn text sits where the field showed it (within a pixel)', Math.abs(hand.offset[0]) <= 1 && Math.abs(hand.offset[1]) <= 1 && Math.abs(hand.width[0] - hand.width[1]) <= 2, hand);
    result.checks[thread] = { fieldHandOver: hand };

    // ---- A composition (an IME's), through DevTools ----
    await field.focus();
    await page.keyboard.press('End');
    const cdp = await context.newCDPSession(page);
    await cdp.send('Input.imeSetComposition', { text: 'にほん', selectionStart: 3, selectionEnd: 3 });
    p = await until(page, 'p.composing === true && p.name.endsWith("にほん")');
    ok('a composition starts in the field and its text reaches the client', p.composing === true && p.name === 'Bench Street 12にほん', [p.composing, p.name]);
    await cdp.send('Input.insertText', { text: '日本' });
    p = await until(page, 'p.composing === false && p.name.endsWith("日本")');
    ok('the composition commits', p.composing === false && p.name === 'Bench Street 12日本', [p.composing, p.name]);
    ok('the field holds what the client holds', (await field.inputValue()) === p.name, [await field.inputValue(), p.name]);
    await field.fill('Bench Street');
    await until(page, 'p.name === "Bench Street"');

    // ---- The mirror: the range ----
    const slider = page.getByRole('slider', { name: 'Volume' });
    await slider.focus();
    for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
    p = await until(page, 'p.volume === 43');
    ok('arrow keys move the range', p.volume === 43 && (await slider.inputValue()) === '43', [p.volume, await slider.inputValue()]);
    await page.keyboard.press('Home');
    p = await until(page, 'p.volume === 0');
    await page.keyboard.press('End');
    p = await until(page, 'p.volume === 100');
    ok('Home and End move it to its ends', p.volume === 100, p.volume);
    const [rx, ry, rw] = p.rects.range;
    const at = (share) => rx + 8 + (rw - 16) * share;
    await page.mouse.click(at(0.25), ry + 8);
    p = await until(page, 'p.volume === 25');
    await wait(50);
    ok('a press on the range sets it by the pointer’s place, and the element follows', p.volume === 25 && (await slider.inputValue()) === '25', [p.volume, await slider.inputValue()]);
    await page.mouse.move(at(0.25), ry + 8);
    await page.mouse.down();
    await page.mouse.move(at(0.75), ry + 40, { steps: 6 });
    p = await until(page, 'p.volume === 75');
    await page.mouse.up();
    ok('a drag moves it, also outside its box', p.volume === 75, p.volume);

    // ---- The F3 overlay ----
    await page.mouse.click(900, 600);
    await page.keyboard.press('F3');
    p = await until(page, 'p.overlay && /fps/.test(p.overlayText[0])');
    ok('F3 shows the overlay with the renderer’s numbers', p.overlay && /fps/.test(p.overlayText[0]) && /GPU/.test(p.overlayText[1]) && /quads/.test(p.overlayText[4]), p.overlayText);
    await page.mouse.move(700, 500);
    await wait(400);
    await page.mouse.move(710, 500);
    await wait(200);
    await page.screenshot({ path: join(out, `spike-${thread}.png`) });
    result.checks[thread].overlay = (await probe(page)).overlayText;

    // ---- The hold gate ----
    const where = await clientThread(page, thread);
    ok('the client’s thread is found', Boolean(where) && (await where.evaluate(patch)), null);
    await wait(400);
    let c = await countOver(where, 1000);
    ok('a still interface submits nothing, takes no canvas texture and asks for no frame', c.submit === 0 && c.texture === 0 && c.raf === 0, c);
    const [bx, by, bw, bh] = p.rects.button;
    c = await countOver(where, 500, () => page.mouse.move(bx + bw / 2, by + bh / 2));
    p = await probe(page);
    // (The button's lift and shadow follow the pointer over 140 ms: 9 frames at 60 Hz, 17 at 120.)
    ok('a hover draws pass 14 alone while the button’s transition runs', c.submit >= 1 && c.submit <= 20 && p.last.passes === 1 && p.last.draws === 2, [c, p.last]);
    c = await countOver(where, 600);
    ok('and then nothing again, the pointer resting on the button', c.submit === 0 && c.raf === 0, c);
    await page.keyboard.press('F3');
    p = await until(page, '!p.overlay');
    ok('F3 hides the overlay again', p.overlay === false, p.overlay);
    const errors = logs.filter((l) => /pageerror|WebGPU:|panicked|\[shell\] mirror/.test(l));
    ok('no error on the console', errors.length === 0, errors);
    await context.close();
  }
}

// ---- The text beside Chrome's ----
if (only.includes('text')) {
  for (const ratio of [1, 2]) {
    const ok = (name, pass, got) => check(`${ratio}x`, name, pass, got);
    const { context, page, p } = await open({ width: 1280, height: 720, ratio, query: '&plain=1' });
    if (!p?.ui) {
      ok('the interface starts and draws', false, null);
      await context.close();
      continue;
    }
    // Chrome's own lines in the same face (the shell's `@font-face`), 400 px to the right, on white as ours are.
    await page.evaluate(async (samples) => {
      await document.fonts.load("500 12px 'Inter Variable'");
      const box = document.createElement('div');
      box.style.cssText = 'position:fixed;left:416px;top:16px;width:380px;height:373px;background:#fff;border-radius:14px;pointer-events:none';
      for (const s of samples) {
        const line = document.createElement('div');
        line.textContent = s.text;
        line.style.cssText = `position:absolute;left:${s.rect[0] - 16}px;top:${s.rect[1] - 16}px;white-space:nowrap;color:#1c2430;font:${s.weight} ${s.size}px/1.4 'Inter Variable';-webkit-font-smoothing:antialiased`;
        box.append(line);
      }
      document.body.append(box);
      await document.fonts.ready;
    }, p.samples);
    await wait(300);
    const first = p.samples[0].rect;
    const last = p.samples.at(-1).rect;
    const clip = { x: 16, y: first[1] - 6, width: 780, height: last[1] + last[3] - first[1] + 12 };
    const shot = await page.screenshot({ clip });
    writeFileSync(join(out, `text-${ratio}x.png`), shot);
    const box = (s, dx) => [(s.rect[0] + dx - clip.x - 4) * ratio, (s.rect[1] - clip.y - 3) * ratio, 360 * ratio, (s.rect[3] + 6) * ratio];
    const ours = await ink(shot, p.samples.map((s) => box(s, 0)));
    const chromes = await ink(shot, p.samples.map((s) => box(s, 400)));
    const rows = p.samples.map((s, i) => ({ size: s.size, weight: s.weight, ...compare(ours[i], chromes[i]) }));
    for (const r of rows) console.log(`     ${ratio}x   ${String(r.size).padEnd(4)} px ${r.weight}: ink ×${r.inkRatio}, width ${r.width[0]} / ${r.width[1]} px, offset ${r.offset}, difference ${r.difference}`);
    ok('every sample has ink where Chrome’s has (within a pixel, widths within 1 %)', rows.every((r) => Math.abs(r.offset[0]) <= ratio && Math.abs(r.offset[1]) <= ratio && Math.abs(r.width[0] - r.width[1]) <= Math.max(2, r.width[1] * 0.01)), rows);
    result.text[`${ratio}x`] = rows;
    await context.close();
  }
}

// ---- Pass 14 at 2160p, pixel ratio 2 ----
if (only.includes('pass14')) {
  const pass = (p, name) => p.passes.find(([n]) => n === name)?.[1] ?? null;
  // The floor under any pass 14: the canvas cleared and presented, nothing else (R-01's probe).
  {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 2 });
    const page = await context.newPage();
    await page.goto(`${server.url}/rs/?probe=device`);
    await until(page, 'p.frames >= 1 && p.canvas[0] > 300', 30_000);
    await wait(1500);
    for (let run = 0; run < 3; run++) {
      await page.keyboard.press('KeyR');
      await until(page, 'p.running > 0', 2000);
      await until(page, 'p.running <= 1', 5000);
      await wait(200);
    }
    const p = await probe(page);
    result.clear = { canvas: p.canvas, gpuMs: pass(p, 'canvas'), cpuMs: p.stats.cpuMs };
    console.log(`     a cleared ${p.canvas.join('×')} canvas alone: GPU ${result.clear.gpuMs?.toFixed(3)} ms`);
    await context.close();
  }
  const median = (values) => [...values].sort((a, b) => a - b)[values.length >> 1];
  const ms = (v) => (v === null || v === undefined ? '—' : v.toFixed(3));
  /** What is drawn: extra panels, `plain` 2 no glass, `copy` the picture copied, `bare` no interface at all. */
  const variants = [
    { ratio: 2, load: 0, plain: 2, bare: true },
    { ratio: 2, load: 0, plain: 2, bare: true, copy: true },
    { ratio: 2, load: 0, plain: 0 },
    { ratio: 2, load: 8, plain: 2 },
    { ratio: 2, load: 8, plain: 0 },
    { ratio: 2, load: 16, plain: 0 },
    { ratio: 1, load: 0, plain: 2, bare: true },
    { ratio: 1, load: 0, plain: 0 },
    { ratio: 1, load: 8, plain: 0 },
  ];
  for (const thread of threads) {
    // (The main thread: the gate's own rows only.)
    for (const v of thread === 'main' && !throughput ? variants.filter((v) => v.ratio === 2 && !v.bare && v.plain === 0) : variants) {
      const ok = (name, good, got) => check(thread, name, good, got);
      const kind = `${v.ratio}x ${v.bare ? 'no interface' : `load ${v.load}${v.plain === 2 ? ' no glass' : ''}`}${v.copy ? ' (picture copied, not composed)' : ''}`;
      const query = `&load=${v.load}&plain=${v.plain}${v.bare ? '&bare=1' : ''}${v.copy ? '&compose=copy' : ''}${thread === 'main' ? '&thread=main' : ''}`;
      const { context, page, p: cold } = await open({ width: 1920, height: 1080, ratio: v.ratio, query });
      if (!cold?.ui) {
        ok(`${kind}: the interface starts and draws`, false, null);
        await context.close();
        continue;
      }
      await wait(1500); // (Past the start: the modules' tier-up, the first frames.)
      // Six runs of 120 interface-only frames (a label changes each frame); the last 60 frames of each are timed.
      // (Another process on the GPU stretches a pass: the least of the runs is the pass' own time.)
      const runs = [];
      let p = cold;
      for (let run = 0; run < 6; run++) {
        await page.keyboard.press('KeyI');
        await until(page, 'p.run[0] > 0', 2000);
        await until(page, 'p.run[0] === 0', 15_000);
        await wait(150);
        p = await probe(page);
        runs.push({ gpu: pass(p, 'present'), cpu: p.cpuMs, build: p.workMs.build, layout: p.workMs.layout, paint: p.workMs.paint, mirror: p.workMs.mirror, frameMs: p.frameMs });
      }
      const of = (key) => runs.map((r) => r[key]);
      const row = {
        thread,
        ...v,
        canvas: p.canvas,
        render: p.render,
        quads: p.quads,
        cold: { layoutMs: cold.workMs.last[0], paintMs: cold.workMs.last[1], glyphs: cold.glyphs, uploads: cold.uploads },
        interface: {
          presentGpuMs: median(of('gpu')),
          presentGpuRange: [Math.min(...of('gpu')), Math.max(...of('gpu'))],
          cpuMs: median(of('cpu')),
          buildMs: median(of('build')),
          layoutMs: median(of('layout')),
          paintMs: median(of('paint')),
          mirrorMs: median(of('mirror')),
          frameMs: median(of('frameMs')),
          passes: p.last.passes,
          coarse: p.coarse,
          timing: p.timing,
        },
      };
      ok(`${kind}: interface-only frames are pass 14 alone, timed by pass timestamps`, p.last.passes === 1 && runs.every((r) => r.gpu !== null) && p.timing === 'Passes', [p.last, p.passes, p.timing]);
      await page.keyboard.press('KeyS');
      await until(page, 'p.run[1] > 0', 2000);
      await until(page, 'p.run[1] === 0', 15_000);
      await wait(250);
      p = await probe(page);
      row.scene = { passes: Object.fromEntries(p.passes), frameGpuMs: p.gpuMs, cpuMs: p.cpuMs, frameMs: p.frameMs };
      result.pass14.push(row);
      const i = row.interface;
      console.log(`     ${thread} ${kind}: ${row.canvas.join('×')} (picture ${row.render.join('×')}), ${row.quads} quads; pass 14 GPU ${ms(i.presentGpuRange[0])} ms at least, ${ms(i.presentGpuMs)} median, ${ms(i.presentGpuRange[1])} at most${i.coarse ? ' (coarse)' : ''}, client thread ${ms(i.cpuMs)} ms a frame (build ${ms(i.buildMs)}, layout ${ms(i.layoutMs)}, paint ${ms(i.paintMs)}, mirror ${ms(i.mirrorMs)}); scene frame GPU ${ms(row.scene.frameGpuMs)} ms; first show: layout ${ms(row.cold.layoutMs)} + paint ${ms(row.cold.paintMs)} ms for ${row.cold.glyphs} glyphs`);
      await context.close();
    }
  }
}

if (flag('json', null)) writeFileSync(resolve(flag('json', null)), `${JSON.stringify(result, null, 2)}\n`);
await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
