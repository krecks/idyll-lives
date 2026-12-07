#!/usr/bin/env bun
/**
 * Checks the Rust client's persistence (RUST-PLAN.md A-06) in Chromium:
 *
 * 1. A round trip: a save of the village (`lib/browser.mjs` `villageSave`), two settings and a tag filter as the
 *    game stores them and a key a later build would add written into them. The client's probe (`/rs/?probe=persist`,
 *    a bench build: `crates/client/app/src/main_loop/persist_probe.rs`) reports what it read of them, continues that
 *    save, plays it, saves it into a new slot and the game's autosave, keeps the home as a blueprint, changes two
 *    settings and a filter, exports the save and keeps a menu still; the unknown keys are kept, and a reloaded page
 *    reads the changes back.
 * 2. Two tabs, each thread mode: an open tab of an older database version blocks the open (the game's words); another
 *    tab asking for a newer version is not blocked (the connection lets go), and the next call fails alike.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-persist.mjs [--port 5461] [--url http://…] [--threads worker,main] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`).
 * Prints a line a check; exits non-zero when one fails.
 */

import { readFileSync } from 'node:fs';
import { devServer, launch, SITE_STORAGE, villageSave } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5461')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const base = server.url;
const threads = flag('threads', 'worker,main').split(',');
/** The Rust client's page in a thread mode. */
const rsPage = (thread, query) => `${base}/rs/?${query}${thread === 'main' ? '&thread=main' : ''}`;

let failed = 0;
const checkOne = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 600)}`}`);
};
const SETTINGS = 'open-sims-wasm.settings';
const TAGS = 'idyll.townTags';
const BLUEPRINTS = 'littlelives.blueprints';
const BLOCKED = 'Your saves are open in another tab of Idyll Lives. Close it to see them here.';
/** A same-origin page that is not the client (an image), for the raw database. */
const PLAIN = `${base}/menu/still.jpg`;

async function fresh() {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1, acceptDownloads: true });
  const page = await context.newPage();
  await page.goto(PLAIN);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(base).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
  await page.close();
  return context;
}

/** The Rust probe's report once `test` (an expression on `p`) holds. */
async function probe(page, test, timeout = 120_000) {
  const met = (src) => {
    try {
      return Boolean(new Function('p', `return ${src}`)(JSON.parse(document.title)));
    } catch {
      return false;
    }
  };
  await page.waitForFunction(met, test, { timeout, polling: 50 }).catch(() => {});
  return page.evaluate(() => JSON.parse(document.title)).catch(() => null);
}

const stored = (page) => page.evaluate((keys) => Object.fromEntries(keys.map((k) => [k, localStorage.getItem(k)])), [SETTINGS, TAGS, BLUEPRINTS]);

// ---- 1. A round trip ----
for (const thread of threads) {
  const check = (name, ok, got) => checkOne(`${thread.padEnd(6)} ${name}`, ok, got);
  const context = await fresh();
  const logs = [];
  const watch = (page, who) => {
    page.on('console', (m) => logs.push(`${who}: ${m.text()}`));
    page.on('pageerror', (e) => logs.push(`${who} pageerror: ${e.message}`));
  };

  // The save, two settings and a tag filter as the game stores them, and a key of each a later build would add.
  const seed = await context.newPage();
  watch(seed, 'seed');
  check('the village saved as a game', (await villageSave(seed, base)) === 'village');
  await seed.evaluate(([s, t]) => {
    localStorage.setItem(s, JSON.stringify({ ...JSON.parse(localStorage.getItem(s) ?? '{}'), showFps: true, autosaveMinutes: 10, fromLater: { a: 1 } }));
    localStorage.setItem(t, JSON.stringify({ ...JSON.parse(localStorage.getItem(t) ?? '{}'), sale: false, farms: false }));
  }, [SETTINGS, TAGS]);
  await seed.close();

  // The Rust client continues it.
  const rs = await context.newPage();
  watch(rs, 'rs');
  const download = rs.waitForEvent('download', { timeout: 180_000 }).catch(() => null);
  await rs.goto(rsPage(thread, 'probe=persist&do=list,roundtrip,export,still'));
  const p = await probe(rs, "p.phase === 'done'", 180_000);
  const rt = p?.roundtrip ?? {};
  const seeded = p?.list?.find?.((s) => s.id === 'village');
  const read = p?.read ?? {};
  check('the Rust client read the stored settings and filter', read.settings?.showFps === true && read.settings?.autosaveMinutes === 10 && read.tags?.sale === false && read.tags?.farms === false && read.tags?.names === true, read);
  check('the Rust client lists the save', !!seeded?.household, p?.list ?? logs);
  check('the Rust client continues the newest save', rt.household === seeded?.household && !rt.error && !rt.refused, rt);
  check('the game plays in the Rust client (world in, steps on)', rt.ready === true && rt.steps?.[1] > rt.steps?.[0] && rt.bytes?.[1] > 0, rt);
  check('the Rust client saved it into a new slot and the autosave', typeof rt.saved === 'string' && /^autosave:.+:[01]$/.test(rt.autosave ?? ''), rt);
  check('the home kept as a blueprint', rt.blueprint?.walls > 0 && rt.blueprint?.things > 0, rt.blueprint);
  const file = await download;
  const fileText = file ? readFileSync(await file.path(), 'utf8') : null;
  check('the export downloads as a file', !!fileText && file.suggestedFilename() === 'Rust round trip.json', file?.suggestedFilename());
  check('the still reads back in the Rust client', p?.still?.name === 'Ålby-on-Sea · Nord' && p?.still?.bytes?.length === 7, p?.still);
  const after = await stored(rs);
  const s = JSON.parse(after[SETTINGS] ?? '{}');
  check('settings: the Rust client wrote its change, the later key kept', s.clock24h === !read.settings?.clock24h && s.uiScale === 1.25 && s.showFps === true && s.fromLater?.a === 1, s);
  const t = JSON.parse(after[TAGS] ?? '{}');
  check('tag filter: the Rust client hid names, the filter before and the unknown kind kept', t.names === false && t.sale === false && t.farms === false && t.people === true, t);
  const b = JSON.parse(after[BLUEPRINTS] ?? '[]');
  check('blueprints: the Rust client’s kept', b.length === 1 && b[0].walls === rt.blueprint?.walls && /^bp-[0-9a-z]+-[0-9a-z]{4}$/.test(b[0].id), b.map(({ data, ...x }) => x));
  await rs.close();

  // Reloaded, the client reads back what it wrote.
  const again = await context.newPage();
  watch(again, 'again');
  await again.goto(rsPage(thread, 'probe=persist&do=list'));
  const back = (await probe(again, "p.phase === 'done'", 60_000))?.read ?? {};
  check('reloaded: the Rust client reads its own settings and filter back', back.settings?.clock24h === s.clock24h && back.settings?.uiScale === 1.25 && back.settings?.showFps === true && back.tags?.names === false && back.tags?.sale === false, back);
  await again.close();

  console.log(`       measure: a ${(rt.bytes?.[1] / 1e6).toFixed(1)} M-character save: Rust open (read + list) ${rt.ms?.open?.toFixed(0)} ms, write ${rt.ms?.write?.toFixed(0)} ms`);
  if (failed) console.log(logs.filter((l) => /error|fail|warn|\[saves\]/i.test(l)).slice(-30).join('\n'));
  await context.close();
}

// ---- 2. Two tabs ----
/** One client's run of both cases: `list(page)` lists the saves in `page` (a Promise of the list or `{error}`). */
async function tabs(who, open, again) {
  const check = checkOne;
  // Blocked: an open tab holds version 1 and never lets go.
  let context = await fresh();
  const holder = await context.newPage();
  await holder.goto(PLAIN);
  await holder.evaluate(
    () =>
      new Promise((resolve) => {
        const r = indexedDB.open('open-sims-wasm', 1);
        r.onupgradeneeded = () => r.result.createObjectStore('saves', { keyPath: 'id' });
        r.onsuccess = () => {
          window.held = r.result;
          resolve();
        };
      }),
  );
  const blocked = await open(context);
  check(`${who}: an older tab holding the saves blocks them, with the game's words`, blocked.first?.error === BLOCKED, blocked.first);
  await context.close();

  // Version change: the connection lets a newer version through; the next call fails.
  context = await fresh();
  const opened = await open(context, true);
  check(`${who}: the saves list (the connection held)`, Array.isArray(opened.first), opened.first);
  const other = await context.newPage();
  await other.goto(PLAIN);
  const upgrade = await other.evaluate(
    () =>
      new Promise((resolve) => {
        let blocked = false;
        const r = indexedDB.open('open-sims-wasm', 3);
        r.onblocked = () => (blocked = true);
        r.onsuccess = () => {
          r.result.close();
          resolve({ ok: true, blocked });
        };
        r.onerror = () => resolve({ ok: false, blocked });
        setTimeout(() => resolve({ ok: false, blocked, late: true }), 5000);
      }),
  );
  check(`${who}: another tab's newer version is not blocked`, upgrade.ok && !upgrade.blocked, upgrade);
  const second = await again(opened.page, other);
  await context.close();
  return second;
}

const rsTabs = [];
for (const thread of threads) {
  rsTabs.push(await tabs(
  `rs ${thread}`,
  async (context, wait = false) => {
    const page = await context.newPage();
    await page.goto(rsPage(thread, `probe=persist&do=list${wait ? ',wait,list' : ''}`));
    const p = await probe(page, 'p.list !== undefined', 60_000);
    return { first: p?.list, page };
  },
  async (page, other) => {
    await other.evaluate(() => localStorage.setItem('ll.persist.go', '1'));
    const p = await probe(page, "p.phase === 'done'", 30_000);
    return Object.entries(p ?? {}).find(([k]) => k.startsWith('list') && k !== 'list')?.[1];
  },
  ));
}
checkOne('after the newer version: the next call fails, alike in each thread mode', rsTabs.every((r) => !!r?.error && r.error === rsTabs[0].error), rsTabs);

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
