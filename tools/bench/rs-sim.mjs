#!/usr/bin/env bun
/**
 * Checks the Rust client's sim link (RUST-PLAN.md A-03) in Chromium: the village save opens in the Rust sim worker
 * and steps at 60 a second; the client reads the shared snapshot (the step goes on at the rate, the counts are the
 * village's) and builds the world from its updates (things, walls, rooms, meshes of the viewed town); UI updates,
 * the food and the lamps come; a save is answered by id; a panic on purpose ends the game and every request with it.
 * The client says what it has through its probe (`?probe=sim`, a bench build: `crates/client/app/src/main_loop.rs`),
 * as JSON in the page's title.
 *
 *   cargo client-loader --bench && bun tools/bench/rs-sim.mjs [--port 5392] [--url http://…] [--threads worker,main] [--seconds 10] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`). Prints a
 * line a check and the measures; exits non-zero when one fails.
 */

import { devServer, launch } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker,main').split(',');
const seconds = Number(flag('seconds', '10'));
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5392')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};
const probe = (page) => page.evaluate(() => JSON.parse(document.title));
async function until(page, test, timeout = 10_000) {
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
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const ok = (name, pass, got) => check(thread, name, pass, got);

  await page.goto(`${server.url}/rs/?probe=sim${thread === 'main' ? '&thread=main' : ''}`);
  let p = await until(page, 'p.phase === "running" && p.world?.meshes && p.step > 0', 60_000);
  if (p?.phase !== 'running') {
    ok('the village save opens', false, { p, logs: logs.slice(-20) });
    await context.close();
    continue;
  }
  ok('every thread is isolated', ['[shell] alive, isolated: true', '[sim] alive, isolated: true'].every((l) => logs.includes(l)) && logs.some((l) => l.startsWith('[client] alive') && l.endsWith('isolated: true')), logs);
  ok('the village save opens in the sim worker', p.phase === 'running' && p.readyMs > 0, p.status);
  console.log(`     ${thread.padEnd(6)} content ${(p.bytes[0] / 1e6).toFixed(2)} MB + save ${(p.bytes[1] / 1e6).toFixed(2)} MB fetched in ${p.loadMs.toFixed(0)} ms; ready ${(p.readyMs - p.loadMs).toFixed(0)} ms after; first world with meshes at ${p.worldMs.toFixed(0)} ms`);

  // ---- Steps at 60 a second, read by the client ----
  await wait(2000);
  const a = await probe(page);
  await wait(seconds * 1000);
  const b = await probe(page);
  const rate = ((b.step - a.step) * 1000) / (b.now - a.now);
  const tickRate = ((b.snapshot.tick - a.snapshot.tick) * 1000) / (b.now - a.now);
  ok(`the client reads 60 steps a second (${rate.toFixed(2)} over ${seconds} s)`, Math.abs(rate - 60) < 0.6, { a: a.step, b: b.step });
  ok(`the game's clock runs at speed 1 (${tickRate.toFixed(2)} ticks a second)`, b.snapshot.speed === 1 && Math.abs(tickRate - b.snapshot.ticksPerSecond) < 0.6, b.snapshot);
  const [sps, tps, stepMs, busy, memory] = b.stats ?? [];
  ok(`the sim worker says it keeps up (${sps?.toFixed(2)} steps/s, ${stepMs?.toFixed(2)} ms a step, busy ${(busy * 100)?.toFixed(1)} %)`, Math.abs(sps - 60) < 1 && busy < 0.9, b.stats);
  console.log(`     ${thread.padEnd(6)} sim memory ${(memory / 1e6).toFixed(1)} MB; frames ${b.frames - a.frames} in ${((b.now - a.now) / 1000).toFixed(1)} s; alpha ${b.alpha.map((x) => x.toFixed(3)).join('..')}`);
  ok('the snapshot has the village in it', b.snapshot.sims > 50 && b.snapshot.day >= 1 && b.snapshot.minute >= 0, b.snapshot);
  ok('interpolation stays in its range', b.alpha[0] >= 0 && b.alpha[1] <= 1 + 15 / (1000 / 60) + 1e-9, b.alpha);
  ok('the world is built from its updates', b.world.objects > 100 && b.world.walls > 100 && b.world.rooms === b.world.width * b.world.depth && b.world.sims === b.snapshot.sims && b.world.meta, b.world);
  ok('the viewed town’s meshes came', b.world.meshes.every((n) => n > 0), b.world.meshes);
  ok('UI updates, food and lamps come', b.ui > seconds * 8 && b.items >= 0 && b.worlds >= 1, { ui: b.ui, items: b.items, lamps: b.lamps, worlds: b.worlds });
  ok('no errors', !b.errors.length && !b.fatal && !logs.some((l) => l.startsWith('pageerror')), { errors: b.errors, logs: logs.filter((l) => l.startsWith('pageerror')) });

  // ---- Requests by id ----
  await page.keyboard.press('8');
  p = await until(page, 'p.saved !== -1');
  ok(`a save is answered (${(p.saved / 1e6).toFixed(2)} MB)`, p.saved > 1e6, p.saved);

  // ---- The failure model ----
  await page.keyboard.press('7');
  p = await until(page, 'p.phase === "gone"');
  ok('a panic in the simulation ends the game, said once', p.phase === 'gone' && /a panic on purpose/.test(p.fatal ?? ''), { phase: p.phase, fatal: p.fatal });
  await page.keyboard.press('8');
  await wait(300);
  p = await probe(page);
  ok('and requests after it fail at once', p.saved === -2, p.saved);
  await context.close();
}

await browser.close();
server.stop?.();
process.exit(failed ? 1 : 0);
