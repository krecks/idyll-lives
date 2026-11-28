// GATE-1's input probe on the M0 lot with the player's orbit (no held pose): a left drag, 4 ms a move, timed by
// __bench.input; shots before and after show the camera turned. Args: <server url> <opt url> <out dir> [--headed]
import { join } from 'node:path';
const ROOT = new URL("../../", import.meta.url).pathname;
const { launchArgs, playwright } = await import(ROOT + 'tools/bench/lib/browser.mjs');
const [url, opt, out] = process.argv.slice(2);
const headed = process.argv.includes('--headed');
const { chromium } = await playwright();
const browser = await chromium.launch({ headless: !headed, channel: 'chromium', args: launchArgs().filter((a) => a !== '--enable-unsafe-webgpu') });
const f = (s) => (s ? `mean ${s.avg.toFixed(1)}, p95 ${s.p95.toFixed(1)}, max ${s.max.toFixed(1)}` : 'none');
for (const thread of ['worker', 'main']) {
  for (let run = 0; run < 3; run++) {
    const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (m) => /panicked|WebGPU:/.test(m.text()) && errors.push(m.text()));
    await page.goto(`${url}/rs/?${new URLSearchParams({ opt, ...(thread === 'main' ? { thread: 'main' } : {}) })}`);
    await page.waitForFunction(() => { try { return JSON.parse(document.title).lot.frames > 0; } catch { return false; } }, null, { timeout: 120_000, polling: 100 });
    await page.waitForFunction(() => !!window.__bench?.input, null, { timeout: 30_000 });
    await page.waitForTimeout(1500);
    const iso = await page.evaluate(() => self.crossOriginIsolated);
    if (run === 0) await page.screenshot({ path: join(out, `drag-${thread}-${headed ? 'headed' : 'headless'}-before.png`) });
    await page.evaluate(() => window.__bench.input(true));
    await page.mouse.move(500, 450);
    await page.mouse.down();
    for (let k = 0; k < 240; k++) { await page.mouse.move(500 + k * 2, 450 + Math.sin(k / 20) * 40); await page.waitForTimeout(4); }
    await page.mouse.up();
    await page.waitForTimeout(500);
    const r = await page.evaluate(() => window.__bench.input(false));
    if (run === 0) await page.screenshot({ path: join(out, `drag-${thread}-${headed ? 'headed' : 'headless'}-after.png`) });
    console.log(`${headed ? 'headed' : 'headless'} ${thread} run ${run}: isolated ${iso}; input → frame: ${f(r.toFrame)}; input → GPU done: ${f(r.toGpuDone)} (${r.moves} drawn moves)${errors.length ? ' ERRORS ' + errors.slice(0, 3).join(' | ') : ''}`);
    await page.close();
  }
}
await browser.close();
