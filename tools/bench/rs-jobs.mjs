#!/usr/bin/env bun
/**
 * Checks the Rust client's job workers (RUST-PLAN.md A-04) in Chromium, with the client in its worker and on the
 * main thread: a cold start (module, content blob, one job), warm round trips, a cancel while a job runs (stopped
 * within one pass), newest wins, a cancelled ask behind another never starting, notes, an unknown job, the hold and
 * the idle stop, a panic (its job fails, the next runs in a fresh worker), and every job in the `perf` spans. The
 * client's probe (`?probe=jobs`, a bench build: `crates/client/app/src/main_loop/jobs_probe.rs`) says what it found
 * as JSON in the page's title.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-jobs.mjs [--port 5471] [--url http://…] [--threads worker,main] [--headed]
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5471')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const check = (thread, name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};

for (const thread of threads) {
  const context = await browser.newContext({ viewport: { width: 640, height: 360 } });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const ok = (name, pass, got) => check(thread, name, pass, got);
  await page.goto(`${server.url}/rs/?probe=jobs${thread === 'main' ? '&thread=main' : ''}`);
  await page.waitForFunction(() => document.title.includes('"done"') || document.title.includes('"error"'), null, { timeout: 60_000, polling: 100 }).catch(() => {});
  let p;
  try {
    p = JSON.parse(await page.title());
  } catch {
    ok('the probe reports', false, logs.slice(-20));
    await context.close();
    continue;
  }
  if (p.error) {
    ok('the probe runs', false, p.error);
    await context.close();
    continue;
  }
  const isolated = p.worker?.detail?.includes('isolated: true') && logs.includes('[job] alive, isolated: true');
  ok('a job worker starts, isolated, and reads the content blob', isolated && p.cold.answer.careers > 0 && p.cold.run === 1, { worker: p.worker, cold: p.cold });
  ok('answers by id, warm', p.warm.median < 5, p.warm);
  ok('a running job is cancelled within one pass', p.cancel.afterCancelMs <= p.cancel.passMs && p.cancel.run === 1, p.cancel);
  ok('newest wins: the replaced job stops, the newest answers about a pass later', p.newest.answer.passes === 1 && p.newest.ms < 2 * 20 + 10, p.newest);
  ok('a cancelled ask behind another never starts', p.queued.ahead.passes === 5 && /^cancelled; .* 0 passes$/.test(p.queued.behind ?? ''), p.queued);
  ok('notes arrive in order before the answer', JSON.stringify(p.notes.heard) === '[0,1,2,3,4]' && p.notes.answer.passes === 5, p.notes);
  ok('an unknown job fails alone', p.unknown.error === 'nope: no such job', p.unknown);
  ok('held it outlives the idle time; let go it stops', p.hold.held > 0 && p.hold.after === 0, p.hold);
  ok('a panic fails its job; the next runs in a fresh worker', /^the job panicked: [\s\S]*asked to panic/.test(p.panic.crashed.error ?? '') && p.panic.after.passes === 1 && p.panic.run > p.hold.held, p.panic);
  ok('a panic does not break the job workers', !logs.some((l) => l.includes('[jobs] the job worker broke')), logs.filter((l) => l.includes('[jobs]')));
  const perf = await page.evaluate(() => window.__perfReport?.()).catch(() => null);
  ok('every job is a perf span', p.spans.filter((s) => s.name === 'job probe').length >= 25 && perf?.entries.some((e) => e.name === 'job probe' && e.start > 0), p.spans.length);
  console.log(`       ${thread}: cold ${p.cold.ms.toFixed(1)} ms (${p.worker?.detail}; worker up ${p.worker?.ms.toFixed(1)} ms), warm median ${p.warm.median.toFixed(2)} ms max ${p.warm.max.toFixed(2)}, cancel ${p.cancel.afterCancelMs.toFixed(2)} ms after (pass ${p.cancel.passMs} ms), newest ${p.newest.ms.toFixed(1)} ms, content ${p.contentBytes} B, blob made in ${p.blobMs.toFixed(2)} ms`);
  await context.close();
}

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
