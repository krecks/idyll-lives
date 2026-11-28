#!/usr/bin/env bun
/**
 * Creates every pipeline of the Rust client's table in Chromium (RUST-PLAN.md 3, R-03): naga validates the WGSL in
 * `cargo test`, but in the browser WGSL goes straight to Tint, whose uniformity analysis rejects what naga accepts.
 * The client's probe (`?probe=pipelines`, a bench build: `crates/client/app/src/main_loop.rs`) makes the session's
 * set as the game does (every creation issued at once through `createRenderPipelineAsync`, the first view's part
 * first), then every other preset's set, then reads `getCompilationInfo` on every module; it reports as JSON in the
 * page's title. Fails on any compiler message, any WebGPU error or warning on the console, a pipeline missing, or one
 * made in play.
 *
 * It also times the session's set: cold (a fresh browser profile, so no Chrome/Dawn shader cache, and `&salt=` so
 * the driver's own cache cannot have the code either), warm (the same profile again: Dawn's cache), and with
 * `--serial` one at a time in a fresh profile (what one pipeline costs).
 *
 *   cargo client-loader --dev --bench && bun tools/render/check-pipelines.mjs [--port 5394] [--url http://…]
 *     [--quality medium] [--runs 3] [--serial] [--thread worker|main] [--headed]
 *
 * Needs Playwright like tools/bench (`PLAYWRIGHT`). Chromium runs without `--enable-unsafe-webgpu` (as a player's).
 */

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { devServer, playwright } from '../bench/lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const quality = flag('quality', 'medium');
const runs = Number(flag('runs', '3'));
const thread = flag('thread', 'worker');
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5394')) });
const { chromium } = await playwright();
const chrome = {
  headless: !args.includes('--headed'),
  ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
  args: ['--enable-webgpu-developer-features', ...(process.platform === 'darwin' ? ['--use-angle=metal'] : [])],
  viewport: { width: 1280, height: 720 },
};

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)}`}`);
};

/** One boot of `/rs/?probe=pipelines` in the profile `dir`: the probe's report and the console's WebGPU lines. */
async function boot(dir, extra = '') {
  const context = await chromium.launchPersistentContext(dir, chrome);
  const page = context.pages()[0] ?? (await context.newPage());
  const logs = [];
  page.on('console', (m) => logs.push({ type: m.type(), text: m.text() }));
  page.on('pageerror', (e) => logs.push({ type: 'error', text: `pageerror: ${e.message}` }));
  page.on('worker', (w) => w.on('console', (m) => logs.push({ type: m.type(), text: m.text() })));
  await page.goto(`${server.url}/rs/?probe=pipelines&quality=${quality}${thread === 'main' ? '&thread=main' : ''}${extra}`);
  const report = await page
    .waitForFunction(() => { try { return JSON.parse(document.title); } catch { return null; } }, null, { timeout: 180_000, polling: 50 })
    .then((h) => h.jsonValue())
    .catch(() => null);
  await context.close();
  const bad = logs.filter((l) => l.type === 'error' || l.type === 'warning' || /WebGPU:|pageerror/.test(l.text));
  return { report, bad, logs };
}

const ms = (v) => (typeof v === 'number' ? `${v.toFixed(0)} ms` : String(v));
const rows = [];
const salt = () => 1 + Math.floor(Math.random() * 1e6);

for (let run = 0; run < runs; run++) {
  const dir = mkdtempSync(join(tmpdir(), 'll-pipelines-'));
  try {
    // (warm: the same profile and the same code as the cold boot before it.)
    const extra = `&salt=${salt()}`;
    for (const phase of ['cold', 'warm']) {
      const { report, bad, logs } = await boot(dir, extra);
      if (!report) {
        check(`run ${run + 1} ${phase}: the probe reports`, false, logs.slice(-8));
        continue;
      }
      const s = report.session;
      rows.push({ run: run + 1, phase, ...s });
      if (run === 0 && phase === 'cold') {
        console.log(`table: ${report.rows} render rows, ${report.compute} compute, ${report.modules} modules (${report.standins} stand-ins)`);
        check(`the ${quality} set is made whole (${s.total} pipelines, ${s.first} in the first view's part)`, s.made === s.total && s.allMs > 0, s);
        for (const o of report.others) check(`the other preset's set is made whole (${o.samples}× ${o.scene}: ${o.total})`, o.made === o.total, o);
        check('every module compiles without a message (getCompilationInfo)', report.messages.length === 0, report.messages.slice(0, 10));
        check('no WebGPU error or warning on the console', bad.length === 0, bad.slice(0, 10));
        check('no pipeline made in play', report.madeInPlay === 0, report.madeInPlay);
      } else if (bad.length || report.messages.length) {
        check(`run ${run + 1} ${phase}: clean`, false, [...report.messages, ...bad].slice(0, 10));
      }
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (args.includes('--serial')) {
  const dir = mkdtempSync(join(tmpdir(), 'll-pipelines-'));
  const { report } = await boot(dir, `&serial=1&salt=${salt()}`);
  rmSync(dir, { recursive: true, force: true });
  if (report) rows.push({ run: 1, phase: 'serial cold', ...report.session });
  else check('the serial boot reports', false, null);
}

console.log('\nrun  phase        pipelines  first part      whole set   issue (thread)');
for (const r of rows) console.log(`${String(r.run).padEnd(4)} ${r.phase.padEnd(12)} ${String(r.total).padEnd(10)} ${ms(r.firstMs).padEnd(15)} ${ms(r.allMs).padEnd(11)} ${ms(r.issueMs)}`);
const median = (phase) => {
  const v = rows.filter((r) => r.phase === phase).map((r) => r.allMs).sort((a, b) => a - b);
  return v.length ? v[Math.floor(v.length / 2)] : null;
};
console.log(`median whole set: cold ${ms(median('cold'))}, warm ${ms(median('warm'))}`);

server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
