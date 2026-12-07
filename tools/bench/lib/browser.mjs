/**
 * What the bench tools share: Playwright, Chromium's launch, `cargo serve` (the Rust client's dev files, or a built
 * site; a tree's, for an A/B: `serveBuild`), a bench page
 * opened once and stepped through its poses (`window.__bench`, `crates/client/app/src/bench`), and pages kept loaded in a
 * browser another process started (`keep.mjs`, `--attach`). The recipe for a script of one's own is in
 * tools/bench/README.md ("One page, many poses").
 */

import { spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { quiet } from '../quiet.mjs';
import { benchBuild } from './build.mjs';

export const ROOT = fileURLToPath(new URL('../../../', import.meta.url));
export const WEB = join(ROOT, 'web/');

/** Playwright: `PLAYWRIGHT=<path to playwright/index.mjs>`, else the one web/ resolves (`playwright-core`: the same API). */
export async function playwright() {
  if (process.env.PLAYWRIGHT) return import(process.env.PLAYWRIGHT);
  const require = createRequire(WEB + 'package.json');
  for (const name of ['playwright', 'playwright-core']) {
    try {
      return await import(require.resolve(name));
    } catch {}
  }
  throw new Error('Playwright not found: install it, or set PLAYWRIGHT=<path to playwright/index.mjs>');
}

/**
 * The client a result row says it measured (the Rust client's page, `/rs/`, from a build with the bench hooks: the only
 * client since X-02); `SCHEMA` is what a row says it was made under (1: before `client` and `schema` existed, absent
 * from the row; 2: `client`, `schema`, no `backend` axis by default).
 */
export const CLIENT = 'rs';
export const SCHEMA = 2;

/** The window every bench page has: 1920 × 1080 at device pixel ratio 1. */
const VIEWPORT = { viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 1 };
/** What a kept browser clears before each page: everything the site stores, not the HTTP or shader caches. */
export const SITE_STORAGE = 'cookies,file_systems,indexeddb,local_storage,service_workers,cache_storage';

/**
 * Chromium's arguments for the bench: WebGPU, full-precision GPU timestamps, drawing on in windows nobody looks at;
 * `throughput`: no vsync, no frame cap. No `--enable-unsafe-webgpu` (players do not have it;
 * `--enable-webgpu-developer-features` alone gives the full-precision timestamps).
 */
export function launchArgs({ throughput = false, debugPort = null } = {}) {
  return [
    '--enable-webgpu-developer-features',
    // (Chromium's default on macOS; there is no Metal elsewhere.)
    ...(process.platform === 'darwin' ? ['--use-angle=metal'] : []),
    '--disable-backgrounding-occluded-windows',
    '--disable-renderer-backgrounding',
    '--disable-background-timer-throttling',
    ...(throughput ? ['--disable-gpu-vsync', '--disable-frame-rate-limit'] : []),
    ...(debugPort ? [`--remote-debugging-port=${debugPort}`] : []),
  ];
}

/**
 * A browser for the bench: `{ context }` with a profile kept in `profileDir` (its HTTP cache and compiled shaders carry
 * over), or `{ browser }` with nothing kept (`profileDir` null). Headless is Chromium's new headless mode, on the real GPU.
 */
export async function launch({ headless = true, throughput = false, profileDir = null, debugPort = null } = {}) {
  const { chromium } = await playwright();
  const options = {
    headless,
    ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
    args: launchArgs({ throughput, debugPort }),
  };
  if (!profileDir) return { browser: await chromium.launch(options) };
  const context = await chromium.launchPersistentContext(profileDir, { ...options, ...VIEWPORT });
  await context.addInitScript(quiet);
  return { context };
}

/** A new context in a browser `launch` gave without a profile: nothing kept, the page's console quiet; `options` its window (`VIEWPORT`). */
export async function benchContext(browser, options = VIEWPORT) {
  const context = await browser.newContext(options);
  await context.addInitScript(quiet);
  return context;
}

/** A new page in a window of its own (a kept browser's `newPage` opens a tab in its first window instead). */
export async function newWindow(context) {
  const cdp = await context.newCDPSession(context.pages()[0]);
  const page = context.waitForEvent('page');
  await cdp.send('Target.createTarget', { url: 'about:blank', newWindow: true });
  await cdp.detach();
  return page;
}

/**
 * A browser another process keeps (`keep.mjs`): `attach` is its DevTools port, a `ws://` endpoint, or `keep` (the
 * endpoint `keep.mjs` wrote to `bench-results/.keep.json`). Its pages are already loaded: `openBench` reuses them.
 */
export async function attach(to) {
  const { chromium } = await playwright();
  const endpoint = to === 'keep' || to === true ? keepInfo().endpoint : /^\d+$/.test(String(to)) ? `http://127.0.0.1:${to}` : to;
  const browser = await chromium.connectOverCDP(endpoint);
  return { browser, context: browser.contexts()[0], attached: true };
}

/** What `keep.mjs` keeps: its endpoint and its builds (`{ name, where, url }`). */
export function keepInfo() {
  const file = join(ROOT, 'bench-results', '.keep.json');
  if (!existsSync(file)) throw new Error('no kept browser (bench-results/.keep.json): start tools/bench/keep.mjs first');
  return JSON.parse(readFileSync(file, 'utf8'));
}

/** A free TCP port on this machine (between `from` and `to` when given). */
export async function freePort(from = 0, to = from) {
  for (let port = from; port <= to; port++) {
    const free = await new Promise((resolve) => {
      const srv = createServer();
      srv.once('error', () => resolve(null));
      srv.listen(port, '127.0.0.1', () => {
        const { port: p } = srv.address();
        srv.close(() => resolve(p));
      });
    });
    if (free) return free;
  }
  throw new Error(`no free port in ${from}–${to}`);
}

/**
 * `cargo serve` run in `tree` (this one by default) from `port`: the Rust client's dev files (`web/.rs`, `web/public`,
 * the `/__debug/*` endpoints), or with `dir` a built site (`lib/build.mjs`, `cargo site`). Resolves `{ url, stop, port }`
 * once it says where it listens (the first free port from `port` on: the one it printed).
 */
export async function serve({ port, tree = ROOT, dir = null } = {}) {
  port ??= await freePort();
  const args = ['serve', '--port', String(port), ...(dir ? ['--dir', dir] : [])];
  const server = spawn('cargo', args, { cwd: tree, stdio: ['ignore', 'pipe', 'inherit'] });
  const stop = () => server.kill();
  process.on('exit', stop);
  let limit;
  const at = await new Promise((resolve, reject) => {
    server.stdout.on('data', (d) => {
      const m = /serve: http:\/\/localhost:(\d+)\//.exec(String(d));
      if (m) resolve(Number(m[1]));
    });
    server.on('exit', (code) => reject(new Error(`cargo serve exited (${code})`)));
    // (The first run builds the server.)
    limit = setTimeout(() => reject(new Error('cargo serve did not say where it listens in 600 s')), 600_000);
  }).finally(() => clearTimeout(limit));
  return { url: `http://127.0.0.1:${at}`, stop, port: at };
}

/** Whether a server answers at `url` (within 1.5 s). */
export async function answers(url) {
  try {
    return (await fetch(url, { signal: AbortSignal.timeout(1500) })).ok;
  } catch {
    return false;
  }
}

/**
 * The Rust client's compressed assets (`cargo assets`' output in web/.assets/out) served on another origin, as its
 * pages take them by `?opt=<origin>/` (on a dev server its own `/assets/` are the sources: the walls', floors' and
 * street's maps drawn white). Resolves `{ opt, stop }`: `opt` the query's `opt=…` part.
 */
export function assetServer() {
  const assets = join(ROOT, 'web/.assets/out');
  const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
  const files = Bun.serve({
    port: 0,
    fetch(request) {
      const path = decodeURIComponent(new URL(request.url).pathname);
      const file = Bun.file(join(assets, path));
      return !path.includes('..') && file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
    },
  });
  return { opt: `opt=${encodeURIComponent(`http://localhost:${files.port}/`)}`, stop: () => files.stop() };
}

/**
 * The dev server a tool's pages come from: `url` as it is, else the one already answering on `port`, else one
 * started there (`serve`). Resolves `{ url, stop, started }` (`stop` does nothing to a server this didn't start).
 */
export async function devServer({ url = null, port }) {
  if (url) return { url: url.replace(/\/$/, ''), stop: () => {}, started: false };
  const there = `http://localhost:${port}`;
  if (await answers(there)) return { url: there, stop: () => {}, started: false };
  const { url: started, stop } = await serve({ port });
  return { url: started, stop, started: true };
}

/**
 * A build to measure: `where` a running server's URL, used as it is, or a tree (a checkout or a worktree, its Rust
 * client built: `cargo client-loader --dev --bench`) served by its own `cargo serve` from `port` (a free one when not
 * given), or with `prod` its site built for the benchmark (`lib/build.mjs`, made on a miss) served with `--dir`.
 * Resolves `{ where, url, stop }`, `where` the tree's full path.
 */
export async function serveBuild(where, { prod = false, port } = {}) {
  if (/^https?:\/\//.test(where)) return { where, url: where.replace(/\/$/, ''), stop: () => {} };
  const tree = resolve(where);
  if (!prod && !existsSync(join(tree, 'web/.rs/index.html'))) throw new Error(`${tree}: its Rust client isn't built (cargo client-loader --dev --bench in it)`);
  const dir = prod ? (await benchBuild({ tree })).dir : null;
  const { url, stop } = await serve({ port, tree, dir });
  return { where: tree, url, stop };
}

/**
 * A save of the village bench game written by the client itself (`/rs/?lot=1`, the session's `__osw.save`): what a
 * check continues from the menu. Resolves the slot's id.
 */
export async function villageSave(page, base, slot = 'village') {
  await page.goto(`${base.replace(/\/rs\/?$/, '')}/rs/?lot=1`);
  for (const end = Date.now() + 240_000; ; await page.waitForTimeout(250)) {
    if (await page.evaluate(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true).catch(() => false)) break;
    if (Date.now() > end) throw new Error('the village game did not come up on /rs/?lot=1');
  }
  return page.evaluate((s) => window.__osw.save(s), slot);
}

/** The flags that make one bench page another (the scene, the build's settings): the rest a page changes as it goes. */
const PAGE_KEYS = ['bench', 'quality', 'renderer', 'res', 'diag', 'big', 'options', 'tile', 'hud'];

/** A page's identity among kept pages: its origin and `PAGE_KEYS` (the diagnostics as a set). */
function pageKey(url) {
  const u = new URL(url);
  const p = u.searchParams;
  return [u.origin + u.pathname, ...PAGE_KEYS.map((k) => `${k}=${k === 'diag' ? (p.get(k) ?? '').split(',').filter(Boolean).sort().join(',') : (p.get(k) ?? '')}`)].join('&');
}

/**
 * A bench page: `base` + `/?` + `query` (`bench=<scene>&quality=…`), waited for `window.__benchReady`. In a kept
 * browser (`attached`) a page already open with the same scene and settings is used as it is (its `__bench` reset when
 * done); otherwise a new page, the site's storage cleared first (each a new player's). `done()` closes or resets it.
 */
export async function openBench(context, base, query, { attached = false, timeoutMs = 240_000, path = '/', key = '__benchReady', newPage = null } = {}) {
  // (The client's page is `/rs/`; a `base` that already names it is used as it is.)
  base = base.replace(/\/rs\/?$/, '');
  const url = `${base}${path === '/' ? '/rs/' : path}?${query}`;
  if (attached) {
    const want = pageKey(url);
    const kept = context.pages().find((p) => p.url().startsWith(base) && pageKey(p.url()) === want);
    if (kept) {
      await kept.waitForFunction((k) => !!window[k] && !!window.__bench, key, { timeout: timeoutMs, polling: 250 });
      // (Kept pages draw nothing while nobody uses them: the one measured has the GPU to itself.)
      await kept.evaluate(() => window.__bench.idle(false));
      return {
        page: kept,
        kept: true,
        done: () =>
          kept.evaluate(async () => {
            await window.__bench.reset();
            await window.__bench.idle(true);
          }),
      };
    }
  }
  const page = newPage ? await newPage() : await context.newPage();
  const done = () => page.close();
  try {
    const cdp = await context.newCDPSession(page);
    await cdp.send('Storage.clearDataForOrigin', { origin: new URL(base).origin, storageTypes: SITE_STORAGE });
    await cdp.detach();
    page.on('pageerror', (e) => console.error(`  page error: ${e.message}`));
    page.on('console', (m) => m.type() === 'error' && console.error(`  page: ${m.text().slice(0, 300)}`));
    await page.goto(url);
    await page.waitForFunction((k) => !!window[k], key, { timeout: timeoutMs, polling: 250 });
  } catch (err) {
    await done();
    throw err;
  }
  return { page, kept: false, done };
}

/**
 * A pose as the bench's URL flags spell it (`cam=over&over=centre&radius=400&hour=13`, render.mjs's `POSES`): the hour
 * to light it at (undefined: as it is) and the pose for `__bench.pose`.
 */
function poseOf(query) {
  const p = new URLSearchParams(query);
  const num = (k) => (p.has(k) ? Number(p.get(k)) : undefined);
  const pose = { cam: p.get('cam') ?? 'orbit', at: num('at'), radius: num('radius'), beta: num('beta'), alpha: num('alpha'), tx: num('tx'), tz: num('tz'), over: p.get('over') === 'centre' ? 'centre' : 'home', walls: p.get('walls'), townCentre: p.get('townCentre') === '1' };
  return { hour: p.has('hour') ? Number(p.get('hour')) : undefined, pose };
}

/**
 * Steps a ready bench page through `poses` (each `{ name, query }`, or `{ name, hour, pose }`): the hour where it
 * changes (none given: the game's clock), the pose, `__bench.settle()`, then `fn(page, pose)` (a screenshot,
 * `__bench.counts(600)`, …). `before`: run first (the pose the page opened at, already settled). The poses are taken
 * one after another in the one page: no reload, no fixed sleeps.
 */
export async function step(page, poses, fn, { limitMs = 60_000, before = null } = {}) {
  if (before) await before();
  let hour = await page.evaluate(() => new URLSearchParams(location.search).get('hour'));
  hour = hour === null ? null : Number(hour);
  for (const p of poses) {
    const { hour: h = null, pose } = p.query !== undefined ? poseOf(p.query) : p;
    if (h !== hour) {
      await page.evaluate((x) => window.__bench.hour(x), h);
      hour = h;
    }
    await page.evaluate((x) => window.__bench.pose(x), pose);
    await page.evaluate((ms) => window.__bench.settle({ limitMs: ms }), limitMs);
    await fn(page, p);
  }
}

/** The page's Math.random, seeded (mulberry32), before any of its scripts (`context.addInitScript(seeded, n)`). */
export function seeded(n) {
  let a = (n ^ 0x9e3779b9) >>> 0;
  Math.random = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Two more frames drawn (what was placed a frame after the camera, then the picture). */
export const twoFrames = (page) => page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
