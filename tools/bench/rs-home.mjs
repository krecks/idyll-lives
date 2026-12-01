#!/usr/bin/env bun
/**
 * Step 5's cost on either client (U-07Q): New game through to step 5 (the first card's Play), then three windows of
 * `--secs` each: idle, the pointer swept over the stage (a lot hovered and its tag shown at every move), and the
 * homes' list opened with the pointer going down its rows (each row's home lit on the stage). For each window: the
 * page's frames (rAF), the main thread's busy time a frame (CDP `TaskDuration`: on the Rust client run it with
 * `--thread main`, so the client's work is on that thread too), and on the Rust client the step's fills (`fill` runs
 * only on a change: `__shell.setup.fills`) and the interface's own work a frame it built (`&measure=1`: build, layout,
 * paint). Prints a line a window and a RESULT line.
 *
 *   bun tools/bench/rs-home.mjs [--client rs] [--thread main] [--port 5947] [--secs 3] [--url <a TS build's preview>]
 */
import { benchContext, devServer, launch, ROOT } from './lib/browser.mjs';
import { join } from 'node:path';

const args = process.argv.slice(2);
const flag = (name, d) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : d;
};
const rs = flag('client', 'ts') === 'rs';
const main = flag('thread', 'worker') === 'main';
const secs = Number(flag('secs', '3'));
const files = rs
  ? Bun.serve({
      port: 0,
      fetch(r) {
        const p = decodeURIComponent(new URL(r.url).pathname);
        const f = Bun.file(join(ROOT, 'web/.assets/out', p));
        const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
        return !p.includes('..') && f.size ? new Response(f, { headers }) : new Response('no', { status: 404, headers });
      },
    })
  : null;
const server = flag('url') ? { url: flag('url'), stop() {} } : await devServer({ port: Number(flag('port', '5947')) });
const { browser } = await launch({ headless: true });
const size = { width: 1920, height: 1080 };
const context = await benchContext(browser, { viewport: size, deviceScaleFactor: 1 });
const page = await context.newPage();
page.on('pageerror', (e) => console.error(`page error: ${e.message}`));
const enabled = (re) =>
  page.waitForFunction((src) => [...document.querySelectorAll('button')].some((b) => new RegExp(src).test(b.textContent ?? '') && !b.disabled), re.source, {
    timeout: 180_000,
    polling: 100,
  });
const shell = () => page.evaluate(() => (window.__shell ? { fills: window.__shell.setup?.fills, m: window.__shell.measure } : null));
try {
  const q = rs ? `/rs/?${['measure=1', main ? 'thread=main' : '', 'random=7', `opt=${encodeURIComponent(`http://localhost:${files.port}/`)}`].filter(Boolean).join('&')}` : '/';
  await page.goto(`${server.url}${q}`);
  await page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
  await page.waitForTimeout(1500);
  await page.getByText('New game', { exact: true }).click();
  for (const step of [/Lay out the streets/, /Build the town/, /Choose a household/]) {
    await enabled(step);
    await page.getByRole('button', { name: step }).click();
  }
  await page.waitForFunction(() => document.querySelectorAll('.offer .card[data-home] .go').length > 0, null, { timeout: 120_000, polling: 100 });
  await page.locator('.offer .card[data-home] .go').first().click();
  await page.locator('.btn.move-in').waitFor({ timeout: 60_000 });
  await page.waitForTimeout(5000);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Performance.enable');
  const busy = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value])).TaskDuration;
  await page.evaluate(() => {
    window.__raf = 0;
    const tick = () => {
      window.__raf++;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const results = {};
  const window_ = async (name, act) => {
    const [t0, f0, s0] = [await busy(), await page.evaluate(() => window.__raf), rs ? await shell() : null];
    const end = Date.now() + secs * 1000;
    let k = 0;
    while (Date.now() < end) {
      await act(k++);
      await page.waitForTimeout(16);
    }
    await page.waitForTimeout(rs ? 600 : 50);
    const [t1, f1, s1] = [await busy(), await page.evaluate(() => window.__raf), rs ? await shell() : null];
    const frames = f1 - f0;
    const r = { frames, busyMsAFrame: +(((t1 - t0) * 1000) / Math.max(1, frames)).toFixed(3) };
    if (rs && s0 && s1) {
      r.fills = (s1.fills?.count ?? 0) - (s0.fills?.count ?? 0);
      r.fillMs = +((s1.fills?.ms ?? 0) - (s0.fills?.ms ?? 0)).toFixed(2);
      const sum = (s) => (s?.m ? (s.m.build + s.m.layout + s.m.paint) * s.m.built : 0);
      const built = (s1.m?.built ?? 0) - (s0.m?.built ?? 0);
      r.uiBuilt = built;
      r.uiMsABuild = built > 0 ? +((sum(s1) - sum(s0)) / built).toFixed(3) : 0;
    }
    results[name] = r;
    console.log(`rs-home: ${rs ? `rs ${main ? 'main' : 'worker'}` : 'ts'} ${name}: ${JSON.stringify(r)}`);
  };
  await window_('idle', async () => {});
  // The pointer over the stage, back and forth across the town.
  await window_('stage', async (k) => {
    const t = (k % 60) / 60;
    await page.mouse.move(700 + 1000 * Math.abs(2 * t - 1), 350 + 400 * ((k * 7) % 60) / 60);
  });
  // The list opened, the pointer down its rows.
  const toggle = page.locator('.list .toggle');
  if ((await toggle.getAttribute('aria-expanded')) === 'false') await toggle.click();
  await page.waitForTimeout(800);
  const box = await page.locator('.homes').boundingBox();
  await window_('list', async (k) => {
    if (box) await page.mouse.move(box.x + box.width / 2, box.y + 10 + ((k * 9) % Math.max(1, box.height - 20)));
  });
  console.log(`RESULT ${JSON.stringify({ client: rs ? `rs-${main ? 'main' : 'worker'}` : 'ts', ...results })}`);
} finally {
  await browser.close();
  server.stop();
  files?.stop();
}
