#!/usr/bin/env bun
/**
 * Build mode's pictures at a held pose (RUST-PLAN.md R-11): the Rust client's `/rs/?build=<scene>` stages one of
 * Build mode's previews in the village save's home lot (`lot_view/build_mode.rs`) and says in its title the renderer
 * calls that make it. A picture per scene to judge by eye; checks that the page drew with no WebGPU message, panic or
 * page error.
 *
 *   cargo assets && cargo client-loader --bench && bun tools/bench/rs-build.mjs
 *       [--scenes grid,walls,door,invalid,paint,paint-cover,floor,floor-cover,rooms,garage,porch,ghost,ghost-red,
 *        handles,cursor,fx,marker] [--out <dir>] [--port 5399] [--size 1600x900]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). Exits non-zero when a check fails.
 */

import { existsSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launchArgs, playwright, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = join(ROOT, 'web/.assets/out');
if (!existsSync(join(out, 'optimized.json'))) throw new Error(`${out}: no optimized.json (cargo assets makes it)`);
const shots = flag('out', join(ROOT, 'bench-results/rs-build'));
mkdirSync(shots, { recursive: true });
const ALL = 'grid,walls,door,invalid,paint,paint-cover,floor,floor-cover,rooms,garage,porch,ghost,ghost-red,handles,cursor,fx,marker';
const scenes = flag('scenes', ALL).split(',');
const [width, height] = flag('size', '1600x900').split('x').map(Number);
// render.mjs's `play-day` pose: the bench's orbit at its start, held, 13 hours.
const POSE = { bench: 'village', hold: '1', freeze: '1', hour: '13', at: '0', beta: '0.86', secs: '600', warmup: '0' };
// More of the Rust page's query (`--extra 'alpha=1.9'`).
const extra = Object.fromEntries(new URLSearchParams(flag('extra', '')));

const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
const files = Bun.serve({
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname);
    if (path.includes('..')) return new Response('no', { status: 403 });
    const file = Bun.file(join(out, path));
    return file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
  },
});
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5399')) });
const { chromium } = await playwright();
const browser = await chromium.launch({
  headless: !args.includes('--headed'),
  ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
  args: launchArgs(),
});

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 800)}`}`);
};
const title = (page) => page.evaluate(() => { try { return JSON.parse(document.title); } catch { return null; } });

for (const scene of scenes) {
  // The Rust client stages the scene and says the calls.
  const page = await browser.newPage({ viewport: { width, height } });
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  await page.goto(`${server.url}/rs/?${new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...POSE, ...extra, build: scene })}`);
  await page.waitForFunction(() => { try { return JSON.parse(document.title).lot.frames > 0; } catch { return false; } }, null, { timeout: 180_000, polling: 100 }).catch(() => {});
  await page.waitForTimeout(1500);
  const said = await title(page);
  await page.screenshot({ path: join(shots, `${scene}-rs.png`) });
  const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|no such scene|not in the set/i.test(l));
  check(`${scene}: the Rust page drew it`, !!said?.lot && said.lot.draws[0] > 0, [said, logs.slice(-8)]);
  check(`${scene}: no WebGPU message, panic or page error`, errors.length === 0, errors.slice(0, 6));
  await page.close();
}
await browser.close();
server.stop();
files.stop(true);
process.exit(failed ? 1 : 0);
