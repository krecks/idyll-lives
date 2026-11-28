#!/usr/bin/env bun
/**
 * Checks the Rust client's device and frame loop (RUST-PLAN.md R-01) in Chromium, with the client in its worker and
 * on the main thread (`?thread=main`): the device has the adapter's buffer, binding and layer limits and the
 * optional features it offers, the canvas the preferred format; a held view submits nothing, calls no
 * `getCurrentTexture` and asks for no frame (counted by wrapping `GPUQueue.submit`, `getCurrentTexture` and
 * `requestAnimationFrame` in the client's thread); a change draws one frame, an interface change one too; `stats()`
 * is filled (fps, frame and CPU times, GPU time by timestamps, render size at the resolution setting, refresh rate,
 * memory); every kept `?diag=` switch (and `nowarm`, accepted and ignored) starts the client and is reported; a
 * lost device and a missing WebGPU show the shell's crash screen. The client says what it knows through its probe
 * (`?probe=device`, a bench build: `crates/client/app/src/main_loop.rs`), as JSON in the page's title.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-device.mjs [--port 5391] [--url http://…] [--threads worker,main] [--headed]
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

/** The kept switches (RUST-PLAN.md 3.2) and `nowarm`. */
const DIAGS = ['noshadows', 'noaa', 'nonature', 'nowoods', 'nofarwoods', 'noflowers', 'nograss', 'nolamps', 'nomirrors', 'noglass', 'nonight', 'noao', 'noclouds', 'nolayers', 'noflow', 'freeze', 'albedo', 'normals', 'nosims', 'linear', 'shaders', 'notown', 'notownwoods', 'noimpostors', 'notownground', 'notownbuildings', 'wholeshadows', 'nobloom'];

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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

for (const thread of threads) {
  const ok = (name, pass, got) => check(thread, name, pass, got);
  const suffix = thread === 'main' ? '&thread=main' : '';
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));

  await page.goto(`${server.url}/rs/?probe=device${suffix}`);
  let p = await until(page, 'p.frames >= 1', 20_000);
  if (!p) {
    ok('the client starts and draws', false, logs);
    await context.close();
    continue;
  }

  // ---- The device ----
  const adapter = await page.evaluate(async () => {
    const a = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
    const want = ['timestamp-query', 'indirect-first-instance', 'texture-compression-bc', 'texture-compression-astc', 'texture-compression-etc2', 'rg11b10ufloat-renderable', 'subgroups'];
    return {
      format: navigator.gpu.getPreferredCanvasFormat(),
      maxBufferSize: a.limits.maxBufferSize,
      maxStorageBufferBindingSize: a.limits.maxStorageBufferBindingSize,
      maxTextureArrayLayers: a.limits.maxTextureArrayLayers,
      features: want.filter((f) => a.features.has(f)),
    };
  });
  ok('the canvas has the preferred format', p.format.toLowerCase() === adapter.format, [p.format, adapter.format]);
  ok('the adapter’s buffer, binding and layer limits are asked for', p.limits.maxBufferSize === adapter.maxBufferSize && p.limits.maxStorageBufferBindingSize === adapter.maxStorageBufferBindingSize && p.limits.maxTextureArrayLayers === adapter.maxTextureArrayLayers, [p.limits, adapter]);
  const named = { 'timestamp-query': 'TIMESTAMP_QUERY', 'indirect-first-instance': 'INDIRECT_FIRST_INSTANCE', 'texture-compression-bc': 'TEXTURE_COMPRESSION_BC', 'texture-compression-astc': 'TEXTURE_COMPRESSION_ASTC', 'texture-compression-etc2': 'TEXTURE_COMPRESSION_ETC2', 'rg11b10ufloat-renderable': 'RG11B10UFLOAT_RENDERABLE', subgroups: 'SUBGROUP' };
  ok('every optional feature the adapter has is taken', adapter.features.every((f) => p.features.includes(named[f])), [adapter.features, p.features]);
  ok('the client says its device', logs.some((l) => l.startsWith('[client] WebGPU device:')), logs);

  // ---- The hold gate ----
  const where = await clientThread(page, thread);
  ok('the client’s thread is found', Boolean(where) && (await where.evaluate(patch)), null);
  await wait(300);
  let c = await countOver(where, 1500);
  ok('a held view submits nothing, takes no canvas texture and asks for no frame', c.submit === 0 && c.texture === 0 && c.raf === 0, c);
  p = await probe(page);
  ok('stats say the view is held, with no draws', p.stats.holdStillFrames === true && p.stats.drawCalls === 0, p.stats);
  const before = p.frames;
  c = await countOver(where, 500, () => page.keyboard.press('KeyX'));
  ok('input that changes nothing submits nothing', c.submit === 0 && c.texture === 0, c);
  c = await countOver(where, 500, () => page.keyboard.press('KeyC'));
  p = await probe(page);
  ok('a scene change draws one frame, then holds', c.submit === 1 && c.texture === 1 && p.frames === before + 1, [c, p.frames, before]);
  c = await countOver(where, 500, () => page.keyboard.press('KeyU'));
  p = await probe(page);
  ok('an interface change draws one frame, then holds', c.submit === 1 && p.frames === before + 2, [c, p.frames]);

  // ---- Stats ----
  c = await countOver(where, 100, () => page.keyboard.press('KeyR'));
  p = await until(page, 'p.running === 1', 5000);
  const s = p?.stats ?? {};
  ok('a moving scene draws every refresh', p && p.frames >= before + 60, p?.frames);
  ok('stats: backend and preset', s.backend === 'WebGPU' && s.preset === 'medium', s);
  ok('stats: fps, frame and CPU times', s.fps > 20 && s.frameMs > 0 && s.frameMs < 50 && s.cpuMs > 0 && s.cpuMs < s.frameMs, s);
  ok('stats: render size at the resolution setting', s.renderWidth === 1280 && s.renderHeight === 720 && s.renderScale === 1, s);
  ok('stats: refresh rate measured', s.refreshHz > 29 && s.refreshHz < 250 && s.refreshDivisor >= 1, s);
  ok('stats: GPU time by pass timestamps (full precision)', typeof s.gpuMs === 'number' && s.gpuMs > 0 && s.gpuMs < 20 && p.timing === 'Passes' && p.coarse === false && p.passes[0]?.[0] === 'canvas', [s.gpuMs, p?.timing, p?.coarse, p?.passes]);
  ok('stats: GPU memory', s.vram && s.vram.tex >= 1280 * 720 * 4 && s.vram.total >= s.vram.tex, s.vram);
  ok('stats: the moving frame drew its pass', p.last.passes === 1 && p.last.submits === 1, p.last);
  console.log(`     ${thread.padEnd(6)} measured: ${s.fps?.toFixed(1)} fps, CPU ${s.cpuMs?.toFixed(3)} ms, GPU ${s.gpuMs?.toFixed(3)} ms (${p.passes.map(([n, ms]) => `${n} ${ms.toFixed(3)}`).join(', ')}), ${s.refreshHz?.toFixed(1)} Hz, ${p.adapter}`);

  // ---- Resolution ----
  {
    const hi = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 2 });
    const hp = await hi.newPage();
    await hp.goto(`${server.url}/rs/?probe=device${suffix}`);
    let q = await until(hp, 'p.canvas[0] === 2560', 20_000);
    ok('a 1440-line canvas at the 1080 setting draws 1920 × 1080', q && q.stats.renderWidth === 1920 && q.stats.renderHeight === 1080 && q.stats.renderScale === 0.75, q?.stats);
    await hp.keyboard.press('KeyC');
    q = await until(hp, `p.frames >= ${(q?.frames ?? 0) + 1}`);
    ok('a resize reconfigures the canvas and draws', q && q.canvas[0] === 2560 && q.canvas[1] === 1440, q?.canvas);
    await hi.close();
  }

  // ---- ?diag= ----
  for (const d of [...DIAGS, 'nowarm', DIAGS.join(',')]) {
    const dp = await context.newPage();
    const errors = [];
    dp.on('pageerror', (e) => errors.push(e.message));
    dp.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
    await dp.goto(`${server.url}/rs/?probe=device&diag=${d}${suffix}`);
    let q = await until(dp, 'p.frames >= 1', 20_000);
    const expect = d === 'nowarm' ? [] : d.split(',');
    let pass = q && JSON.stringify(q.diag) === JSON.stringify(expect) && errors.length === 0;
    if (pass && d === 'freeze') {
      await dp.keyboard.press('KeyR');
      q = await until(dp, 'p.running === 1');
      pass = q && q.frames > 30 && q.shownMs === 0;
    }
    ok(`?diag=${d.length > 20 ? 'every kept switch' : d} starts, draws and is reported${d === 'freeze' ? ' (the shown clock stands)' : ''}`, pass, [q?.diag, q?.shownMs, errors]);
    await dp.close();
  }

  // ---- Device loss ----
  await page.keyboard.press('KeyL');
  const stopped = await page
    .waitForFunction(() => document.getElementById('boot')?.className === 'refused' && document.body.innerText, null, { timeout: 5000 })
    .then((h) => h.jsonValue())
    .catch(() => '');
  ok('a lost device shows the crash screen', stopped.includes('The game stopped:') && stopped.includes('device was lost'), [stopped, logs.slice(-3)]);
  ok('the sim worker is told to save', logs.includes('[sim] save now (crash)'), logs.slice(-4));
  c = await countOver(where, 500, () => page.keyboard.press('KeyC'));
  ok('nothing is drawn after', c.submit === 0, c);
  await context.close();
}

// ---- No WebGPU (on the main thread, where the page can take `navigator.gpu` away) ----
if (threads.includes('main')) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 } });
  await context.addInitScript(() => Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined }));
  const page = await context.newPage();
  await page.goto(`${server.url}/rs/?probe=device&thread=main`);
  const said = await page
    .waitForFunction(() => document.getElementById('boot')?.className === 'refused' && document.body.innerText, null, { timeout: 20_000 })
    .then((h) => h.jsonValue())
    .catch(() => '');
  check('main', 'no WebGPU shows the crash screen, saying so', said.includes('The game stopped:') && said.includes('WebGPU'), said);
  await context.close();
}

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
