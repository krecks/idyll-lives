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
 * `--relot <rounds>` (U-07R) first times, `rounds` times each, "An empty lot", "The house" back, another garden size and
 * the first back: from the click to the chosen lot drawn again on the stage (the TS: the end of `menu: showTown
 * (renderer)` in `__perfReport()`; the RS: `__shell.setup.stage.drawnAt`, the frame its lot and street were drawn again,
 * on its own clock, as its report reaches the page some frames later);
 * then "An empty lot" once more and the windows with it. `--frames <dir>` (with `--relot`) shoots the chosen lot's light
 * beating (every 200 ms for 2 s) and a lot lit fading in as a list row is hovered with the whole world in view.
 *
 *   bun tools/bench/rs-home.mjs [--client rs] [--thread main] [--port 5947] [--secs 3] [--relot 3] [--url <a TS build's preview>]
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
const relot = Number(flag('relot', '0'));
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
if (process.env.DEBUG) page.on('console', (m) => /validation|panick/i.test(m.text()) && console.log(`console: ${m.text()}`));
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
  const drawn0 = rs ? await page.evaluate(() => window.__shell?.setup?.stage?.drawn ?? 0) : 0;
  const t5 = await page.evaluate(() => performance.now());
  await page.locator('.offer .card[data-home] .go').first().click();
  await page.locator('.btn.move-in').waitFor({ timeout: 60_000 });
  await page.waitForTimeout(5000);
  // (Their own home, lived in, laid as the player's with their car in its drive (U-08B); the stage's lot in view when the
  // stage's household is theirs: taken on in place, the street drawing it.)
  if (rs) {
    const s = await page.evaluate(() => ({ ...window.__shell?.setup?.stage, origin: performance.timeOrigin }));
    const ms = (s.drawn ?? 0) > drawn0 ? Math.round(s.drawnAt - s.origin - t5) : null;
    console.log(`rs-home: rs ${main ? 'main' : 'worker'} step 5 opened on their own home: drawn again ${ms ?? 'no'} ms after Play, the lot in view handed to the street: ${s?.handed}`);
  }
  const relots = {};
  let reveal;
  if (relot) {
    // (One click, then the next frame on which the lot is shown again: ms from the click.)
    const timed = async (name) => {
      const before = await page.evaluate(() => window.__shell?.setup?.stage?.drawn ?? 0);
      const radio = page.getByRole('radio', { name, exact: true });
      // (A choice the step does not show now, or shows disabled (a garden that does not fit), is not timed: a missing
      // radio's `isEnabled` would wait out Playwright's 30 s and end the run, as it did once on the TS's "Snug".)
      await radio.waitFor({ state: 'attached', timeout: 10_000 }).catch(() => {});
      if (!(await radio.count())) {
        console.log(`rs-home: "${name}" not offered, not timed`);
        return null;
      }
      await reveal(radio, -300);
      if (!(await radio.isEnabled())) return null;
      const t0 = await page.evaluate(() => performance.now());
      await radio.click();
      const h = await page.waitForFunction(
        ({ t0, before, rs }) => {
          // (The RS's own time of it: its report to the page comes a few frames later.)
          const s = window.__shell?.setup?.stage;
          if (rs) return (s?.drawn ?? 0) > before && s.drawnAt - performance.timeOrigin - t0;
          const e = window.__perfReport?.().entries.find((e) => e.name === 'menu: showTown (renderer)' && e.start >= t0);
          return e && e.start + e.ms - t0;
        },
        { t0, before, rs },
        { timeout: 30_000, polling: 'raf' },
      ).catch(() => null);
      if (!h) {
        console.log(`rs-home: "${name}" clicked, its lot not drawn again within 30 s, not timed`);
        return null;
      }
      const ms = Math.round(await h.jsonValue());
      (relots[name] ??= []).push(ms);
      console.log(`rs-home: ${rs ? `rs ${main ? 'main' : 'worker'}` : 'ts'} relot "${name}": ${ms} ms`);
      await page.waitForTimeout(1500);
      if (process.env.DEBUG) await page.screenshot({ path: `/tmp/u07r-${rs ? 'rs' : 'ts'}-${name}.png` });
      return ms;
    };
    // (A house for sale to start with: the list opened by its header and its rows tried till one has "An empty lot"
    // and a garden. On the RS the side panel is wheeled to what is clicked: the mirror gives a clipped element no size.)
    const side = await page.locator('.side').first().boundingBox();
    const wheel = async (dy) => {
      if (side) await page.mouse.move(side.x + side.width / 2, side.y + side.height / 2);
      await page.mouse.wheel(0, dy);
      await page.waitForTimeout(150);
    };
    reveal = async (el, dy) => {
      for (let k = 0; k < 24 && !(await el.boundingBox())?.height; k++) await wheel(dy);
    };
    const closed = page.locator('.list .toggle[aria-expanded="false"]');
    if (await closed.count()) {
      await reveal(closed, 300);
      await closed.click();
      await page.waitForFunction(() => document.querySelectorAll('.homes [role="option"]').length > 0, null, { timeout: 10_000, polling: 50 });
    }
    const empty = page.getByRole('radio', { name: 'An empty lot', exact: true });
    const tried = new Set();
    for (let k = 0; k < 40; k++) {
      if ((await empty.count()) && (await page.getByRole('radio', { name: 'Roomy', exact: true }).count())) break;
      // (A house's row: not their own, not too dear, not a flat; the TS's rows have no `data-home`, their `id` keys them.)
      // (In view on the RS; the TS's rows are scrolled to by the click.)
      const free = await page.evaluate((rs) =>
        [...document.querySelectorAll('.homes [role="option"]')]
          .map((o, i) => {
            const r = o.getBoundingClientRect();
            const key = o.getAttribute('data-home') ?? o.id;
            const seen = !rs || (r.height > 0 && r.bottom <= innerHeight && r.top >= 0);
            return seen && !/\b(own|dear|unit)\b/.test(o.className) && !key.includes(':') ? [i, key] : null;
          })
          .filter(Boolean), rs,
      );
      const at = free.find(([, h]) => !tried.has(h));
      if (!at) {
        // (Down the list itself: it scrolls inside the panel.)
        const list = await page.locator('.homes').boundingBox();
        if (list) await page.mouse.move(list.x + list.width / 2, list.y + list.height / 2);
        await page.mouse.wheel(0, 300);
        await page.waitForTimeout(150);
        continue;
      }
      tried.add(at[1]);
      await page.locator('.homes [role="option"]').nth(at[0]).click();
      await page.waitForTimeout(600);
    }
    await page.waitForTimeout(3000);
    const gardens = ['Snug', 'Roomy', 'Big'];
    const garden = await page.evaluate((names) => names.find((n) => [...document.querySelectorAll('[role=radio]')].some((b) => b.textContent.trim() === n && b.getAttribute('aria-checked') === 'true')), gardens);
    const other = gardens.find((g) => g !== garden);
    for (let k = 0; k < relot; k++) {
      await timed('An empty lot');
      await timed('The house');
      if (garden && other) {
        await timed(other);
        await timed(garden);
      }
    }
    const dir = flag('frames');
    if (dir) {
      // (The chosen lot's light beating: the stage's middle shot every 200 ms for 2 s, a beat's length.)
      const { mkdirSync } = await import('node:fs');
      mkdirSync(dir, { recursive: true });
      const who = rs ? 'rs' : 'ts';
      const clip = { x: 560, y: 140, width: 1000, height: 640 };
      for (let k = 0; k < 10; k++) {
        await page.screenshot({ path: join(dir, `${who}-beat-${k}.png`), clip });
        await page.waitForTimeout(200);
      }
      // (A lot lit as the pointer comes onto it, the whole world in view, the camera's drift stopped by a wheel: the
      // page's frames as painted (CDP screencast) for 0.8 s, named by their time from the pointer's move.)
      await page.locator('.jump .chip').first().click();
      await page.waitForTimeout(3000);
      const at = { x: 1150, y: 520 };
      await page.mouse.move(at.x, at.y);
      await page.mouse.wheel(0, -120);
      await page.waitForTimeout(2500);
      await page.mouse.move(1900, 1070);
      await page.waitForTimeout(1500);
      {
        const box = { x: at.x, y: at.y, width: 0, height: 0 };
        const cast = await context.newCDPSession(page);
        const frames = [];
        cast.on('Page.screencastFrame', (f) => {
          frames.push(f);
          cast.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
        });
        await cast.send('Page.startScreencast', { format: 'png', everyNthFrame: 1, maxWidth: 960, maxHeight: 540 });
        await page.waitForTimeout(300);
        const t0 = Date.now() / 1000;
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
        await page.waitForTimeout(800);
        await cast.send('Page.stopScreencast');
        for (const f of frames) {
          const ms = Math.round((f.metadata.timestamp - t0) * 1000);
          await Bun.write(join(dir, `${who}-fade-${ms}ms.png`), Buffer.from(f.data, 'base64'));
        }
      }
    }
    // (The windows then with the lot left empty: the stage's town is the simulation's with a lot laid otherwise.)
    await timed('An empty lot');
  }
  if (process.env.DEBUG) await page.screenshot({ path: `/tmp/u07r-${rs ? 'rs' : 'ts'}-idle.png` });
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
  console.log(`RESULT ${JSON.stringify({ client: rs ? `rs-${main ? 'main' : 'worker'}` : 'ts', ...results, ...(relot ? { relots } : {}) })}`);
} finally {
  await browser.close();
  server.stop();
  files?.stop();
}
