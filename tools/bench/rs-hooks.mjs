#!/usr/bin/env bun
/**
 * Checks the Rust client's bench bridge (RUST-PLAN.md D-01, `render-plan/hooks.md`) in Chromium, with the client in its
 * worker and on the main thread (`?thread=main`): every D-01 hook is on the page and returns a Promise answered by
 * the client; `__bench` holds and gives back a pose, walls, an hour, freezes, settles, counts frames, loads a state,
 * runs fixed frames twice to the same hash; `__gameStats`, `__memCensus`, `__perfReport`, `__camera` answer in their
 * shapes; a `?bench=` page sets `__benchReady` and `__benchResult` (measured in the client's thread); and the
 * input-to-picture probe times a mouse drag (`__bench.input`), printed per thread mode.
 *
 *   cargo client-loader --bench && bun tools/bench/rs-hooks.mjs [--port 5397] [--url http://…] [--threads worker,main] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`).
 * Prints a line a check; exits non-zero when one fails.
 */

import { benchContext, devServer, launch } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker,main').split(',');
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5397')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

const HOOKS = ['__bench.pose', '__bench.hour', '__bench.freeze', '__bench.settle', '__bench.counts', '__bench.walls', '__bench.view', '__bench.release', '__bench.reset', '__bench.idle', '__bench.load', '__bench.step', '__bench.run', '__bench.state', '__bench.input', '__bench.draws', '__gameStats', '__memCensus', '__perfReport', '__camera'];

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 400)}`}`);
};

async function open(context, query) {
  const page = await context.newPage();
  page.on('console', (m) => m.type() === 'error' && console.error(`  page: ${m.text().slice(0, 300)}`));
  await page.goto(`${server.url}/rs/?${query}`);
  return page;
}

try {
  for (const thread of threads) {
    const t = thread === 'main' ? '&thread=main' : '';
    const context = await benchContext(browser);
    const page = await open(context, `debug${t}`);
    await page.waitForFunction(() => !!window.__bench?.input && !!window.__camera, null, { timeout: 30_000 });
    const installed = await page.evaluate((hooks) => hooks.filter((h) => typeof h.split('.').reduce((o, k) => o?.[k], window) !== 'function'), HOOKS);
    check(thread, `all ${HOOKS.length} hooks are functions`, installed.length === 0, installed);
    check(thread, 'a hook returns a Promise', await page.evaluate(() => window.__bench.view() instanceof Promise), null);

    const pose = { cam: 'over', over: 'centre', radius: 400, walls: 'cutaway' };
    const view = await page.evaluate(async (p) => {
      await window.__bench.pose(p);
      return window.__bench.view();
    }, pose);
    check(thread, 'pose is held and given back (BenchView)', view.cam === 'over' && view.over === 'centre' && view.orbit.radius === 400 && view.walls === 'cutaway' && view.alpha === null, view);
    const walls = await page.evaluate(async () => {
      await window.__bench.walls('up');
      return (await window.__bench.view()).walls;
    });
    check(thread, 'walls', walls === 'up', walls);
    const timed = await page.evaluate(async () => {
      const t0 = performance.now();
      await window.__bench.hour(19.5);
      await window.__bench.freeze(true);
      await window.__bench.settle({ limitMs: 5000 });
      await window.__bench.freeze(false);
      return performance.now() - t0;
    });
    check(thread, `hour, freeze and settle resolve (${timed.toFixed(0)} ms)`, timed < 5000, timed);
    const counts = await page.evaluate(() => window.__bench.counts(30));
    check(thread, 'counts(30): 30 frames in BenchCounts', counts.frames === 30 && typeof counts.mean.draws === 'number' && 'medianDraws' in counts && counts.sun.whole === 0, counts);

    const loaded = await page.evaluate(() => window.__bench.load('village'));
    check(thread, `load('village'): up ${loaded.upMs?.toFixed(0)} ms, settled ${loaded.settledMs?.toFixed(0)} ms`, loaded.tick === 44625 && loaded.upMs > 0 && loaded.settledMs >= loaded.upMs, loaded);
    const state = await page.evaluate(() => window.__bench.state());
    check(thread, 'state() is the loaded JSON', typeof state === 'string' && JSON.parse(state).tick === 44625, typeof state);
    const missing = await page.evaluate(() => window.__bench.load('no-such-state').then(() => 'resolved', (e) => String(e)));
    check(thread, 'load of a missing state rejects', missing.includes('No game state'), missing);
    // (As steps.mjs: a warm-up run, then the state loaded again before each counted run, which starts from it.)
    const runs = await page.evaluate(async () => {
      const pose = { over: 'home', radius: 24 };
      await window.__bench.run(60, { ticks: 1, pose });
      const out = [];
      for (let i = 0; i < 2; i++) {
        await window.__bench.load('village');
        out.push(await window.__bench.run(60, { ticks: 1, pose }));
      }
      return out;
    });
    check(thread, `run(60) twice: the same hash ${runs[0].hash}, 60 ticks, settled in ${runs[0].settleFrames} frames`, runs.every((r) => r.frames === 60 && r.draws.length === 60 && r.ticks === 60 && r.hash === runs[0].hash && r.settleFrames >= 10), runs.map((r) => [r.frames, r.ticks, r.hash, r.settleFrames]));
    await page.evaluate(() => window.__bench.step(null));

    const stats = await page.evaluate(() => window.__gameStats());
    check(thread, '__gameStats(): RenderStats + gpuPasses + simMemoryBytes', stats.backend === 'WebGPU' && stats.renderWidth > 0 && Array.isArray(stats.gpuPasses) && 'simMemoryBytes' in stats, stats);
    const census = await page.evaluate(() => window.__memCensus());
    check(thread, `__memCensus(): client wasm ${(census.wasm.client / 1048576).toFixed(1)} MB`, census.wasm.client > 0 && 'storage' in census && 'owners' in census, census);
    const perf = await page.evaluate(() => window.__perfReport());
    check(thread, '__perfReport(): PerfReport', ['entries', 'longTasks', 'droppedFrames', 'slowest'].every((k) => Array.isArray(perf[k])), perf);
    const camera = await page.evaluate(() => window.__camera({ radius: 30, y: 2 }));
    check(thread, '__camera(pose): CameraPose', camera.radius === 30 && camera.target[1] === 2 && typeof camera.alpha === 'number', camera);

    // The input probe: a left-button drag over the canvas, 4 ms a move.
    await page.evaluate(() => window.__bench.input(true));
    await page.mouse.move(400, 360);
    await page.mouse.down();
    for (let k = 0; k < 240; k++) {
      await page.mouse.move(400 + k * 2, 360 + Math.sin(k / 20) * 40);
      await page.waitForTimeout(4);
    }
    await page.mouse.up();
    await page.evaluate(() => window.__bench.settle({ limitMs: 2000 }));
    const input = await page.evaluate(() => window.__bench.input(false));
    const f = (s) => (s ? `mean ${s.avg.toFixed(1)}, p95 ${s.p95.toFixed(1)}, max ${s.max.toFixed(1)} ms` : 'none');
    console.log(`     ${thread.padEnd(6)} input → frame: ${f(input.toFrame)}; input → GPU done: ${f(input.toGpuDone)} (${input.moves} drawn moves)`);
    check(thread, 'the input probe timed the drag', input.moves > 30 && input.toGpuDone?.avg > 0 && input.toGpuDone.avg >= input.toFrame.avg, input);
    const kept = await page.evaluate(async () => {
      await window.__bench.idle(true);
      const r = await window.__bench.settle({ limitMs: 300 });
      await window.__bench.idle(false);
      await window.__bench.reset();
      return r === undefined;
    });
    check(thread, 'idle, then reset', kept, kept);
    await page.close();

    // A `?bench=` page: ready after the warm-up, then the result.
    const measured = await open(context, `bench=village&quality=medium&secs=2&warmup=1&hud=0${t}`);
    await measured.waitForFunction(() => window.__benchReady === true, null, { timeout: 30_000 });
    await measured.waitForFunction(() => !!window.__benchResult, null, { timeout: 30_000 });
    const result = await measured.evaluate(() => window.__benchResult);
    check(thread, `__benchResult: ${result.fps?.toFixed(1)} fps, CPU ${result.cpu?.frame.avg.toFixed(2)} ms, GPU ${result.gpu?.frame?.avg.toFixed(2)} ms`, result.ok && result.thread === thread && result.frames > 60 && result.interval.p50 > 0 && result.cpu.frame.avg > 0, result);
    const bad = await open(context, `bench=no-such-scene&secs=1&warmup=0${t}`);
    await bad.waitForFunction(() => !!window.__benchResult, null, { timeout: 30_000 });
    const error = await bad.evaluate(() => window.__benchResult);
    check(thread, 'a missing scene: ok false with the error', error.ok === false && /not found/.test(error.error), error);
    await context.close();
  }
} finally {
  await Promise.race([browser.close(), new Promise((resolve) => setTimeout(resolve, 10_000))]);
  server.stop();
}
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
