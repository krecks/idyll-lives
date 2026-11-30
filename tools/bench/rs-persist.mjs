#!/usr/bin/env bun
/**
 * Checks the Rust client's persistence (RUST-PLAN.md A-06) against the TS client in Chromium, on one origin so both
 * see the same storage:
 *
 * 1. TS → RS → TS: the TS client saves a game (`__osw.save` on its bench page) and writes its settings, a tag filter
 *    and a blueprint through its own modules (a key it does not know added to each). The Rust client's probe
 *    (`/rs/?probe=persist`, a bench build: `crates/client/app/src/main_loop/persist_probe.rs`) continues that save,
 *    plays it, saves it into a new slot and the game's autosave, keeps the home as a blueprint, changes two settings
 *    and a filter, exports the save and keeps a menu still. The TS client then reads all of it back: Continue opens
 *    the Rust client's save and plays, the settings, filters and blueprints are the Rust client's with every unknown
 *    field kept, the export imports, the still reads.
 * 2. Two tabs, each client: an open tab of an older database version blocks the open (the same words); another tab
 *    asking for a newer version is not blocked (the connection lets go), and the next call fails as the TS's does.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-persist.mjs [--port 5461] [--url http://…] [--threads worker,main] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one. Needs Playwright like render.mjs (`PLAYWRIGHT`).
 * Prints a line a check; exits non-zero when one fails.
 */

import { readFileSync } from 'node:fs';
import { devServer, launch, SITE_STORAGE } from './lib/browser.mjs';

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
const BLUEPRINT = JSON.stringify({ w: 12, d: 10, edges: [{ axis: 'h', x: 1, z: 1, kind: 'wall' }, { axis: 'h', x: 2, z: 1, kind: 'door' }, { axis: 'v', x: 1, z: 2, kind: 'fence' }], floors: [], objects: [{ def: 'bed', x: 2, z: 2, rot: 0 }] });
/** A same-origin page that is not either client (an image), for the modules and the raw database. */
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

/** The Svelte modules' runes outside Svelte's compiler are not needed: the dev server compiles `.svelte.ts`. */
const stored = (page) => page.evaluate((keys) => Object.fromEntries(keys.map((k) => [k, localStorage.getItem(k)])), [SETTINGS, TAGS, BLUEPRINTS]);

// ---- 1. TS → RS → TS ----
for (const thread of threads) {
  const check = (name, ok, got) => checkOne(`${thread.padEnd(6)} ${name}`, ok, got);
  const context = await fresh();
  const logs = [];
  const watch = (page, who) => {
    page.on('console', (m) => logs.push(`${who}: ${m.text()}`));
    page.on('pageerror', (e) => logs.push(`${who} pageerror: ${e.message}`));
  };

  // The TS client writes.
  const ts = await context.newPage();
  watch(ts, 'ts');
  await ts.goto(`${base}/?bench=village&secs=0&warmup=0`);
  await ts.waitForFunction(() => !!window.__benchReady && !!window.__osw, null, { timeout: 240_000, polling: 250 });
  const tsSlot = await ts.evaluate(() => window.__osw.save('ts-slot'));
  const tsSave = await ts.evaluate(async () => {
    const { listSaves } = await import('/src/persistence/saves.ts');
    return (await listSaves()).find((s) => s.id === 'ts-slot');
  });
  check('the TS client saved a game', tsSlot === 'ts-slot' && !!tsSave?.household, tsSave);
  await ts.goto(`${base}/`);
  await ts.waitForFunction(() => !!document.querySelector('.menu'), null, { timeout: 120_000, polling: 100 });
  await ts.evaluate(async (bp) => {
    const { settings } = await import('/src/settings/settings.svelte.ts');
    settings.graphics = 'high';
    settings.renderer = 'webgl';
    settings.clock24h = false;
    settings.masterVolume = 0.5;
    const { townHud } = await import('/src/ui/town/townHud.svelte.ts');
    townHud.toggle('sale');
    const { addBlueprint } = await import('/src/persistence/blueprints.svelte.ts');
    addBlueprint('TS house', bp, null);
    await new Promise((r) => setTimeout(r, 100));
  }, BLUEPRINT);
  // What a later build would add: a key of each the TS does not know.
  await ts.evaluate(([s, t, b]) => {
    localStorage.setItem(s, JSON.stringify({ ...JSON.parse(localStorage.getItem(s)), fromLater: { a: 1 } }));
    localStorage.setItem(t, JSON.stringify({ ...JSON.parse(localStorage.getItem(t)), farms: false }));
    const list = JSON.parse(localStorage.getItem(b));
    list[0].fromLater = [1, 2];
    localStorage.setItem(b, JSON.stringify(list));
  }, [SETTINGS, TAGS, BLUEPRINTS]);
  const before = await stored(ts);
  const tsSettings = JSON.parse(before[SETTINGS]);
  check('the TS client wrote its settings', tsSettings.renderer === 'webgl' && tsSettings.graphics === 'high' && tsSettings.clock24h === false, tsSettings);
  await ts.close();

  // The Rust client continues it.
  const rs = await context.newPage();
  watch(rs, 'rs');
  const download = rs.waitForEvent('download', { timeout: 180_000 }).catch(() => null);
  await rs.goto(rsPage(thread, 'probe=persist&do=list,roundtrip,export,still'));
  const p = await probe(rs, "p.phase === 'done'", 180_000);
  const rt = p?.roundtrip ?? {};
  check('the Rust client lists the TS save', p?.list?.some?.((s) => s.id === 'ts-slot' && s.household === tsSave?.household), p?.list ?? logs);
  check('the Rust client continues the newest save, as the TS', rt.household === tsSave?.household && !rt.error && !rt.refused, rt);
  check('the game plays in the Rust client (world in, steps on)', rt.ready === true && rt.steps?.[1] > rt.steps?.[0] && rt.bytes?.[1] > 0, rt);
  check('the Rust client saved it into a new slot and the autosave', typeof rt.saved === 'string' && /^autosave:.+:[01]$/.test(rt.autosave ?? ''), rt);
  check('the home kept as a blueprint', rt.blueprint?.walls > 0 && rt.blueprint?.things > 0, rt.blueprint);
  const file = await download;
  const fileText = file ? readFileSync(await file.path(), 'utf8') : null;
  check('the export downloads as a file', !!fileText && file.suggestedFilename() === 'Rust round trip.json', file?.suggestedFilename());
  check('the still reads back in the Rust client', p?.still?.name === 'Ålby-on-Sea · Nord' && p?.still?.bytes?.length === 7, p?.still);
  const after = await stored(rs);
  const s = JSON.parse(after[SETTINGS] ?? '{}');
  check('settings: the Rust client wrote its change, the TS-only and later keys kept', s.clock24h === true && s.uiScale === 1.25 && s.graphics === 'high' && s.masterVolume === 0.5 && s.renderer === 'webgl' && s.fromLater?.a === 1 && s.settingsVersion === 3, s);
  const t = JSON.parse(after[TAGS] ?? '{}');
  check('tag filter: the Rust client hid names, the TS filter and the unknown kind kept', t.names === false && t.sale === false && t.farms === false && t.people === true, t);
  const b = JSON.parse(after[BLUEPRINTS] ?? '[]');
  check('blueprints: the Rust client’s first, the TS’s after with its unknown field', b.length === 2 && b[1].name === 'TS house' && JSON.stringify(b[1].fromLater) === '[1,2]' && b[0].walls === rt.blueprint?.walls && /^bp-[0-9a-z]+-[0-9a-z]{4}$/.test(b[0].id), b.map(({ data, ...x }) => x));
  await rs.close();

  // The TS client reads it back.
  const back = await context.newPage();
  watch(back, 'ts');
  await back.goto(`${base}/`);
  await back.waitForFunction(() => !!document.querySelector('.menu'), null, { timeout: 120_000, polling: 100 });
  const read = await back.evaluate(async ([text, id]) => {
    const { settings } = await import('/src/settings/settings.svelte.ts');
    const { townHud } = await import('/src/ui/town/townHud.svelte.ts');
    const { blueprints } = await import('/src/persistence/blueprints.svelte.ts');
    const { latestSave, parseSaveFile } = await import('/src/persistence/saves.ts');
    const { loadStill } = await import('/src/game/menuStill.ts');
    const imported = text ? parseSaveFile(text) : null;
    return {
      settings: { clock24h: settings.clock24h, uiScale: settings.uiScale, graphics: settings.graphics, renderer: settings.renderer, masterVolume: settings.masterVolume },
      filters: { ...townHud.filters },
      blueprints: blueprints.list.map((b) => ({ name: b.name, walls: b.walls, things: b.things })),
      latest: await latestSave(),
      imported: imported && { name: imported.name, household: imported.household, bytes: imported.data.length },
      still: (await loadStill())?.name ?? null,
      ms: await (async () => {
        // The same save read and written by the TS's own code, for the measure.
        const { readSave, writeSave, deleteSave } = await import('/src/persistence/saves.ts');
        const t0 = performance.now();
        const record = await readSave(id);
        const t1 = performance.now();
        await writeSave({ ...record, id: 'ts-measure' });
        const t2 = performance.now();
        await deleteSave('ts-measure');
        return { read: t1 - t0, write: t2 - t1 };
      })(),
    };
  }, [fileText, rt.saved]);
  console.log(`       measure: a ${(rt.bytes?.[1] / 1e6).toFixed(1)} M-character save: Rust open (read + list) ${rt.ms?.open?.toFixed(0)} ms, write ${rt.ms?.write?.toFixed(0)} ms; TS read ${read.ms.read.toFixed(0)} ms, write ${read.ms.write.toFixed(0)} ms`);
  check('TS: the settings are the Rust client’s', read.settings.clock24h === true && read.settings.uiScale === 1.25 && read.settings.graphics === 'high' && read.settings.renderer === 'webgl' && read.settings.masterVolume === 0.5, read.settings);
  check('TS: the tag filters are the Rust client’s', read.filters.names === false && read.filters.sale === false, read.filters);
  check('TS: both blueprints', read.blueprints.length === 2 && read.blueprints[0].walls === rt.blueprint?.walls, read.blueprints);
  check('TS: Continue is the Rust client’s save', [rt.saved, rt.autosave].includes(read.latest?.id) && read.latest?.game === rt.game && read.latest?.members?.length > 0, read.latest);
  check('TS: the exported file imports', read.imported?.name === 'Rust round trip' && read.imported?.bytes === rt.bytes?.[1], read.imported);
  check('TS: the Rust client’s still is the menu’s', read.still === 'Ålby-on-Sea · Nord', read.still);
  // Continue, as a player does it: the game opens and plays.
  await back.waitForTimeout(3000);
  await back.locator('button.continue').click();
  const played = await back
    .waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 100 })
    .then(() => true)
    .catch(() => false);
  const minute0 = played ? await back.evaluate(() => window.__osw?.snapshotMinute?.()) : null;
  await back.waitForTimeout(3000);
  const minute1 = played ? await back.evaluate(() => window.__osw?.snapshotMinute?.()) : null;
  const household = played ? await back.evaluate(async () => (await import('/src/ui/state.svelte.ts')).game.household?.name ?? null).catch(() => null) : null;
  check('TS: Continue opens the Rust client’s save and plays', played && minute1 !== minute0, { played, minute0, minute1, household });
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
  check(`${who}: an older tab holding the saves blocks them, with the TS's words`, blocked.first?.error === BLOCKED, blocked.first);
  await context.close();

  // Version change: the connection lets a newer version through; the next call fails as the TS's.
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
const tsTabs = await tabs(
  'ts',
  async (context) => {
    const page = await context.newPage();
    await page.goto(PLAIN);
    const first = await page.evaluate(async () => {
      const { listSaves } = await import('/src/persistence/saves.ts');
      return listSaves().catch((e) => ({ error: e.message }));
    });
    return { first, page };
  },
  (page) =>
    page.evaluate(async () => {
      const { listSaves } = await import('/src/persistence/saves.ts');
      return listSaves().catch((e) => ({ error: e.message }));
    }),
);
checkOne('after the newer version: both clients fail the next call alike', rsTabs.every((r) => !!r?.error && r.error === tsTabs?.error), { rs: rsTabs, ts: tsTabs });

await browser.close();
server.stop();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
