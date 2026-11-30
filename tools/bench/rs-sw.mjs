#!/usr/bin/env bun
/**
 * The Rust service worker (RUST-PLAN.md A-08, OD-17) on a site built by `cargo site` (its `isolation-sw.js` is
 * `client-sw`'s `sw_main`), served as GitHub Pages does: without COOP/COEP, by a plain static server of this
 * script that counts the requests it gets. Browsers: Playwright's Chromium and WebKit; `firefox`, the installed Firefox
 * through WebDriver BiDi (`--firefox <binary>`; Playwright's own Firefox does not start on this macOS); `safari`, the
 * installed Safari opened behind the other windows and judged by the server's requests alone (WebDriver needs
 * "Allow remote automation"), so steps 1 and 2 only; it keeps the site's worker and caches, so each run needs a new
 * `--port` (a new origin). In each:
 *
 * 1. First visit to `/rs/`: the page, the worker, the page again with `?isolate=1`, then the client's module (the
 *    shell fetches it only once isolated); the page isolated (`crossOriginIsolated`) under the worker
 *    (`navigator.serviceWorker.controller`), the tries let go from its URL.
 * 2. Second load: the build's hashed files (`assets/<name>-<8>.{js,wasm}`) come from its cache: the server is not
 *    asked again for any of those it served.
 * 3. Sweep from the client (A-05B): a stale hashed file planted in `littlelives-data`, the worker stopped (Chromium:
 *    DevTools' `ServiceWorker.stopAllWorkers`; Firefox: the page left 40 s for the browser to stop the idle
 *    worker), `/rs/` opened again: the client's own `bundle.json?v=<build>` is the new worker start's first, which
 *    lets the stale file go and keeps this build's. Step 1 also checks that the client asked for
 *    `bundle.json?v=<build>`. Not in WebKit: its Playwright context drops the site's caches once no page of it is open.
 * 4. Hard reload (Chromium only: DevTools' `Page.reload` with `ignoreCache`, the Shift+reload that bypasses the
 *    worker; Playwright has none for WebKit, Firefox 161's BiDi not yet): the page is
 *    not controlled, the shell reloads it (`?isolate=1`) and it is isolated again.
 * 5. The game's data streamed from the menu (A-05B, Chromium, a new context): the server holds the first model it is
 *    asked for by content hash (`?h=`) open, headers sent and no body; the stream pill (`.stream[role=status]`, the
 *    ARIA mirror) shows, the held model is asked again 20 s later (the stall abort and the second try), every planned
 *    file reaches the server by its `?h=` URL, and the pill says "Ready, and kept for next time"; byte readers are
 *    there for fetch bodies in this browser (the client reads through one).
 *
 *   cargo site --dev --bench && bun tools/bench/rs-sw.mjs [--site web/.site] [--port 8761]
 *     [--browsers chromium,firefox,webkit,safari] [--headed]
 *
 * A line a check; exits non-zero when one fails.
 */

import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join, normalize } from 'node:path';
import { launchArgs, playwright, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i < 0 ? fallback : args[i + 1];
};
const site = join(ROOT, flag('site', 'web/.site'));
const port = Number(flag('port', 8761));
const browsers = flag('browsers', 'chromium,firefox,webkit').split(',');
const headless = !args.includes('--headed');
const build = /const BUILD = '([^']+)';/.exec(readFileSync(join(site, 'isolation-sw.js'), 'utf8'))?.[1];
if (!build || build === 'dev') throw new Error(`${site}/isolation-sw.js is not a stamped build (cargo site)`);

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.css': 'text/css' };
/** What the server was asked for (path and query) since the last `asked.length = 0`. */
const asked = [];
/** Step 5: the model whose first request is held open (`hold.path`), and when each request for it came. */
const hold = { on: false, path: null, at: [] };
const server = createServer((req, res) => {
  const url = new URL(req.url, 'http://x');
  asked.push(url.pathname + url.search);
  if (hold.on && url.search.startsWith('?h=') && url.pathname.endsWith('.glb') && (hold.path ?? url.pathname) === url.pathname) {
    hold.path = url.pathname;
    hold.at.push(Date.now());
    if (hold.at.length === 1) return res.writeHead(200, { 'content-type': 'model/gltf-binary' }).flushHeaders();
  }
  let file = normalize(join(site, decodeURIComponent(url.pathname)));
  if (!file.startsWith(site)) return res.writeHead(404).end();
  if (existsSync(file) && statSync(file).isDirectory()) file = join(file, 'index.html');
  if (!existsSync(file)) return res.writeHead(404).end();
  // (As Pages: no isolation headers; a short max-age, so a reload may ask again.)
  res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream', 'cache-control': 'max-age=0' });
  res.end(readFileSync(file));
});
await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));
const base = `http://127.0.0.1:${port}/`;

let failed = 0;
const check = (name, ok, detail = '') => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${detail ? `: ${detail}` : ''}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const hashedAsked = () => asked.filter((p) => /^\/assets\/[^/?]+-[\w-]{8}\.(?:js|wasm)$/.test(p));
/** Waits until `ok()` holds (a thrown error, as while the page navigates, counts as not yet). */
async function until(ok, what, ms = 60_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(250)) if (await ok().catch(() => false)) return;
  throw new Error(`timed out: ${what}`);
}

/** Playwright's Chromium or WebKit (`hard`: Chromium's Shift+reload through DevTools). */
async function playwrightDriver(name) {
  // (Chromium as the bench has it: new headless on the real GPU, so the client gets its WebGPU device and reads its data.)
  const browser = await (await playwright())[name].launch(name === 'chromium' ? { headless, channel: 'chromium', args: launchArgs() } : { headless });
  const context = await browser.newContext();
  const page = await context.newPage();
  return {
    version: browser.version(),
    goto: (url) => page.goto(url),
    reload: () => page.reload(),
    evaluate: (fn, arg) => page.evaluate(fn, arg),
    hard: name === 'chromium' ? async () => (await context.newCDPSession(page)).send('Page.reload', { ignoreCache: true }) : null,
    // (Stops the service worker, so the next load starts it again: a sweep runs once per start.)
    stopWorkers:
      name === 'chromium'
        ? async () => {
            const cdp = await context.newCDPSession(page);
            await cdp.send('ServiceWorker.enable');
            await cdp.send('ServiceWorker.stopAllWorkers');
          }
        : null,
    stream:
      name === 'chromium'
        ? async () => {
            const fresh = await browser.newContext();
            const p = await fresh.newPage();
            return { page: p, close: () => fresh.close() };
          }
        : null,
    close: () => browser.close(),
  };
}

/** The installed Firefox through WebDriver BiDi (Playwright's own Firefox build does not start on this macOS). */
async function firefoxDriver() {
  const profile = mkdtempSync(join(tmpdir(), 'rs-sw-firefox-'));
  const debug = port + 1;
  const ff = spawn(flag('firefox', '/Applications/Firefox.app/Contents/MacOS/firefox'), ['-no-remote', ...(headless ? ['-headless'] : []), '-profile', profile, '--remote-debugging-port', String(debug)], { stdio: 'ignore' });
  let ws;
  await until(async () => {
    ws = new WebSocket(`ws://127.0.0.1:${debug}/session`);
    return await new Promise((resolve) => ((ws.onopen = () => resolve(true)), (ws.onerror = () => resolve(false))));
  }, 'Firefox remote agent', 30_000);
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    const w = waiting.get(msg.id);
    if (!w) return;
    waiting.delete(msg.id);
    msg.type === 'error' ? w.reject(new Error(`${msg.error}: ${msg.message}`)) : w.resolve(msg.result);
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => (waiting.set(++id, { resolve, reject }), ws.send(JSON.stringify({ id, method, params }))));
  const session = await send('session.new', { capabilities: {} });
  const { contexts } = await send('browsingContext.getTree', {});
  const context = contexts[0].context;
  return {
    version: `Firefox ${session.capabilities.browserVersion}`,
    goto: (url) => send('browsingContext.navigate', { context, url, wait: 'complete' }),
    reload: () => send('browsingContext.reload', { context, wait: 'complete' }),
    async evaluate(fn, arg) {
      const expression = `Promise.resolve((${fn})(${JSON.stringify(arg)})).then((v) => JSON.stringify(v))`;
      const out = await send('script.evaluate', { expression, target: { context }, awaitPromise: true });
      if (out.type === 'exception') throw new Error(out.exceptionDetails.text);
      return JSON.parse(out.result.value);
    },
    // (No hard reload: BiDi's `ignoreCache` is "not supported yet" in Firefox 161.)
    hard: null,
    async close() {
      await send('browser.close').catch(() => {});
      ff.kill();
      rmSync(profile, { recursive: true, force: true });
    },
  };
}

/**
 * The installed Safari, which WebDriver may drive only once "Allow remote automation" is on: opened with `open -g`
 * (behind the other windows), judged by what the server is asked for alone (no `evaluate`).
 */
function safariDriver() {
  const open = (url) => new Promise((resolve) => spawn('open', ['-g', '-a', 'Safari', url]).on('exit', resolve));
  return {
    version: 'Safari (installed)',
    goto: open,
    // (Opening the same URL again only shows its tab: a new load needs another URL.)
    reload: () => open(`${base}rs/?load=${Date.now()}`),
    evaluate: null,
    hard: null,
    // (Its tabs closed by AppleScript; given up after 15 s, when macOS asks the user whether it may.)
    close: () =>
      new Promise((resolve) => {
        const p = spawn('osascript', ['-e', `tell application "Safari" to close (every tab of every window whose URL starts with "${base}")`]);
        const t = setTimeout(() => p.kill(), 15_000);
        p.on('exit', (code) => (clearTimeout(t), code !== 0 && console.log(`(Safari's tabs at ${base} left open: close them by hand)`), resolve()));
      }),
  };
}

const state = (d) =>
  d.evaluate(() => ({ isolated: crossOriginIsolated, controller: navigator.serviceWorker.controller?.scriptURL ?? null, url: location.href }));
const isolatedSoon = (d) =>
  d.evaluate
    ? until(async () => (await state(d)).isolated && (await state(d)).controller !== null, 'isolated under the worker')
    : // (Safari: the client's module is fetched only once the page is isolated.)
      until(async () => hashedAsked().some((p) => /^\/assets\/client-[\w-]{8}\.wasm$/.test(p)) || asked.some((p) => p.startsWith('/rs/')), 'the page asked for');

async function streamChecks(d) {
  const { page, close } = await d.stream();
  asked.length = 0;
  Object.assign(hold, { on: true, path: null, at: [] });
  try {
    await page.goto(`${base}rs/`);
    const pill = page.locator('.stream[role=status]');
    const seen = await until(async () => (await pill.count()) > 0, 'the stream pill').then(() => true, () => false);
    check('stream: the pill shows on the menu', seen, seen ? await pill.first().textContent() : '');
    await until(async () => hold.at.length >= 2, 'the held model asked again', 60_000).catch(() => {});
    const gap = hold.at.length >= 2 ? hold.at[1] - hold.at[0] : null;
    check('stream: the held model given up after 20 s and asked again', gap !== null && gap >= 19_500 && gap < 30_000, `${hold.path}: ${gap === null ? `${hold.at.length} request(s)` : `${(gap / 1000).toFixed(1)} s apart`}`);
    const ready = await until(async () => /Ready, and kept/.test((await pill.first().textContent()) ?? ''), 'the pill ready', 120_000).then(() => true, () => false);
    const models = new Set(asked.filter((p) => /\.glb\?h=/.test(p)).map((p) => p.split('?')[0]));
    check('stream: every planned file in, the pill ready', ready, `${models.size} models by ?h=, ${asked.filter((p) => p.includes('?h=')).length} hashed requests`);
    const byob = await page.evaluate(async () => {
      try {
        (await fetch('/bundle.json')).body.getReader({ mode: 'byob' }).releaseLock();
        return true;
      } catch {
        return false;
      }
    });
    check('stream: fetch bodies have byte readers here', byob);
  } finally {
    hold.on = false;
    await close();
  }
}

for (const name of browsers) {
  const d = name === 'firefox' ? await firefoxDriver() : name === 'safari' ? safariDriver() : await playwrightDriver(name);
  console.log(`-- ${name} ${d.version}`);
  try {
    // 1. First visit: `/rs/`, the worker, `/rs/?isolate=1`, then the client's module (only fetched once isolated).
    asked.length = 0;
    await d.goto(`${base}rs/`);
    await until(async () => hashedAsked().some((p) => /^\/assets\/client-[\w-]{8}\.wasm$/.test(p)), "the client's module asked for");
    // (The client reads `bundle.json` by the build's id, A-05B: the request the service worker sweeps by.)
    const bundleAsked = await until(async () => asked.includes(`/bundle.json?v=${build}`), 'the client asking for bundle.json').then(
      () => true,
      () => false,
    );
    check(`first visit: the client asked for bundle.json?v=${build}`, bundleAsked, asked.filter((p) => p.startsWith('/bundle')).join(' ') || 'never');
    const order = ['/rs/', '/isolation-sw.js', '/rs/?isolate=1'].map((p) => asked.indexOf(p));
    check('first visit: registered, reloaded once, the client started', order.every((at, i) => at >= 0 && (i === 0 || at > order[i - 1])) && !asked.includes('/rs/?isolate=2'), asked.slice(0, 6).join(' '));
    if (d.evaluate) {
      await isolatedSoon(d);
      const first = await state(d);
      check('first visit: isolated under the worker, the tries let go from the URL', first.isolated && first.controller === `${base}isolation-sw.js` && !first.url.includes('isolate='), JSON.stringify(first));
    }
    // (Until the client's files were fetched once through the worker, so they are kept.)
    await sleep(4000);
    const served = new Set(hashedAsked());

    // 2. Second load.
    asked.length = 0;
    await d.reload();
    await until(async () => asked.some((p) => p.startsWith('/rs/')), 'the page asked for again');
    await sleep(5000);
    // (A file the first visit did not ask for may come now: WebKit starts the sound only on the reload.)
    const again = hashedAsked().filter((p) => served.has(p));
    check('second load: no hashed file asked of the server again', served.size > 0 && again.length === 0 && !asked.some((p) => p.includes('isolate=')), again.length ? again.join(' ') : `${served.size} served once; asked now: ${asked.join(' ')}`);
    if (d.evaluate) {
      const second = await state(d);
      check('second load: isolated under the worker', second.isolated && second.controller !== null);
      const kept = await d.evaluate(async () => (await (await caches.open('littlelives-data')).keys()).map((r) => new URL(r.url).pathname));
      check('second load: the client files are in littlelives-data', kept.some((p) => /\/assets\/client-[\w-]{8}\.wasm$/.test(p)), `${kept.length} kept`);

      // 3. Sweep, by the client's own read (A-05B): a stale file planted, the worker stopped (Chromium: DevTools;
      // elsewhere the page left until the browser stops the idle worker), the page opened again: the client's
      // `bundle.json?v=<build>` is the new start's first, which sweeps (once a start: a fetch by hand now would not).
      // (WebKit not: its Playwright context lets go of the site's caches once no page of it is open, so leaving the
      // page empties littlelives-data rather than stopping the worker, and it has no DevTools stop.)
      if (name === 'webkit') console.log('-    sweep from the client: not checked in WebKit (no way to stop its worker here)');
      else {
        // (`true`: BiDi's answer must be JSON.)
        await d.evaluate(async () => ((await (await caches.open('littlelives-data')).put(new Request('/assets/stale-AAAAAAAA.js'), new Response('old'))), true));
        const before = await d.evaluate(async () => (await (await caches.open('littlelives-data')).keys()).length);
        if (d.stopWorkers) await d.stopWorkers();
        else {
          await d.goto('about:blank');
          await sleep(40_000);
        }
        asked.length = 0;
        await d.goto(`${base}rs/`);
        const gone = await until(
          async () => !(await d.evaluate(async () => !!(await (await caches.open('littlelives-data')).match('/assets/stale-AAAAAAAA.js')))),
          'the stale file let go',
          30_000,
        ).then(
          () => true,
          () => false,
        );
        const swept = await d.evaluate(async () => ({ after: (await (await caches.open('littlelives-data')).keys()).length, builds: (await caches.keys()).filter((n) => n.startsWith('littlelives-build-')) }));
        check("sweep: the client's bundle.json let go of the stale file, the build kept", gone && swept.after >= before - 1, `${JSON.stringify({ before, ...swept })}; asked: ${asked.filter((p) => p.startsWith('/bundle')).join(' ') || 'no bundle.json (from the cache)'}`);
        check("sweep: bundle.json kept in this build's cache", swept.builds.length === 1 && swept.builds[0] === `littlelives-build-${build}`, swept.builds.join(' '));
      }
    }

    // 4. Hard reload.
    if (d.hard) {
      asked.length = 0;
      await d.hard();
      await until(async () => asked.includes('/rs/?isolate=1'), 'the reload for isolation');
      await isolatedSoon(d);
      const hard = await state(d);
      check('hard reload: not controlled, reloaded once, isolated again', hard.isolated && hard.controller !== null && !hard.url.includes('isolate='), JSON.stringify(hard));
    }
    // 5. The stream from the menu, one model held (a new context: nothing kept).
    if (d.stream) await streamChecks(d);
  } catch (err) {
    check(`${name} ran`, false, String(err).split('\n')[0]);
  }
  await d.close();
}
server.close();
process.exit(failed ? 1 : 0);
