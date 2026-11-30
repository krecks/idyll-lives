// Goldens for G-07 (macro_/), from the TS only: `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g07.ts`
// writes macro.json: for every world below, the canonical JSON's FNV-1a 64 of its draft (keys sorted, `undefined`
// left out; `open.land` as its `landHash`) and of each of its parts; for the classic worlds also the first 16 hex
// digits of the SHA-256 of `JSON.stringify(draft)`, checked here against classicWorlds.slow's pins.
// `FULL=/tmp/g07` also writes each world's canonical JSON there (`/tmp/g07.<label>.json`), to diff with the Rust's.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';

const PUBLIC = new URL('../../../../web/public', import.meta.url).pathname;
const OUT = new URL('.', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;

const SRC = '../../../../web/src';
const H = await import(`${SRC}/game/housegen.ts`);
const T = await import(`${SRC}/game/town.ts`);
const M = await import(`${SRC}/game/macro.ts`);
const { landHash, LAND_CELL } = await import(`${SRC}/game/land.ts`);
const { Content } = await import(`${SRC}/content/content.ts`);
const { CLASSIC } = await import('../../../../web/tests/support/classicWorlds.ts');
const { settleLand } = await import(`${SRC}/game/landFollow.ts`);
const { previewWorld } = await import(`${SRC}/game/townPreview.ts`);

const content = await Content.load('http://localhost/content/base.json');
T.useTownContent(content);
const json = (file: string) => JSON.parse(readFileSync(`${PUBLIC}/content/${file}`, 'utf8'));
const t = { ...json('houses.json'), gen: json('housegen.json'), info: H.objectInfos(content), lampTiles: content.lampTiles, windowTiles: content.windowTiles };
Math.random = () => {
  throw new Error('Math.random was called');
};

/** Keys sorted, `undefined` left out: the form both sides hash. */
const canon = (v: unknown): unknown =>
  Array.isArray(v) ? v.map(canon) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().filter((k) => (v as Record<string, unknown>)[k] !== undefined).map((k) => [k, canon((v as Record<string, unknown>)[k])])) : v;
function fnv(s: string): string {
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(s)) h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return h.toString(16).padStart(16, '0');
}
const FULL = process.env.FULL;

/** A draft as both sides hash it: its land as its `landHash`, the rest as JSON. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const plain = (d: any) => JSON.parse(JSON.stringify({ ...d, ...(d.open ? { open: { ...d.open, ...(d.open.land ? { land: landHash(d.open.land) } : {}) } } : {}) }));
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const worlds: Record<string, any> = {};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
function record(label: string, draft: any, ms: number, sha?: string) {
  const p = plain(draft);
  const s = JSON.stringify(canon(p));
  if (FULL) writeFileSync(`${FULL}.${label.replace(/[^a-z0-9]+/gi, '_')}.json`, s);
  const parts: Record<string, string> = {};
  for (const k of Object.keys(p)) if (k !== 'open') parts[k] = fnv(JSON.stringify(canon(p[k])));
  for (const k of Object.keys(p.open ?? {})) parts[`open.${k}`] = fnv(JSON.stringify(canon(p.open[k])));
  worlds[label] = { hash: fnv(s), parts, ms: Math.round(ms), ...(sha ? { sha } : {}) };
  console.log(label, worlds[label].hash, Math.round(ms), 'ms');
}
const timed = <R>(f: () => R): [R, number] => {
  const t0 = performance.now();
  const r = f();
  return [r, performance.now() - t0];
};

// ---- the classic worlds: classicWorlds.slow.test.ts's pins ----
const PINS: [string, number, string][] = [
  ['small', 11, 'ad7e1aeae3b5d44d'], ['small', 22, '5e9d475fbf39a8d9'], ['medium', 11, 'caa30a5ab9c106fb'], ['medium', 22, 'e9a365b546449ecf'],
  ['dense', 11, '2f40d45a08b1c156'], ['dense', 22, '536eaf8bdad6b315'], ['farm', 11, '98b8b6e2cfbb8134'], ['farm', 22, 'ee22b1dc3b0dec69'],
  ['seaside', 11, '4b53c8bc5ad81378'], ['seaside', 22, 'd63bdc3650fa89a2'], ['mountain', 11, '7be313904fff3377'], ['mountain', 22, '6e1ec82c2cd0b591'],
  ['lakeside', 11, '02414342ce8855bf'], ['lakeside', 22, '158fec3671ad17d8'], ['forest', 11, '202ec567588e8385'], ['forest', 22, '683716bec9dfac10'],
  ['dense', 808114082, '6f15a39acd379243'], ['dense', 45, 'b07f18985ff04e7d'], ['small', 199762, '53d1404115b4fca6'], ['forest', 223520, '8a0082da846d38ad'],
  ['medium', 104735, '5112db7531757ede'], ['mountain', 231441, '440da34c5376b012'], ['lakeside', 239360, '195159c7796d6c94'], ['farm', 271032, '57b1fbcf4a337ef6'],
  ['small', 278952, '42c9fbdd83d24ac0'], ['forest', 278953, 'efbeefdcf0cf3485'], ['forest', 425059, 'ba5acf0db8a2ca53'], ['lakeside', 215603, '3c8671f2f9082669'],
  ['forest', 320330, '5dd92e45a38195b0'], ['dense', 320329, '51d0d0ed6b4267d4'], ['seaside', 215602, '41c5be8cacda85f9'], ['forest', 104735, '0b5dbb8f2623fa4c'],
  ['forest', 112654, 'fceda88fd52e89da'], ['lakeside', 225304, '766ed383611cfb30'], ['small', 314192, 'c402c860ae43f8cd'],
];
const ONLY = process.env.ONLY;
for (const [kind, seed, pin] of PINS) {
  const label = `classic ${kind} ${seed}`;
  if (ONLY && !label.includes(ONLY)) continue;
  const [draft, ms] = timed(() => M.generateFromSpec(content, t, CLASSIC[kind], seed));
  const sha = createHash('sha256').update(JSON.stringify(draft)).digest('hex').slice(0, 16);
  if (sha !== pin) throw new Error(`${label}: the TS no longer gives its pin (${sha}, pinned ${pin})`);
  record(label, draft, ms, sha);
}

// ---- a place's worlds, as a new game makes them (`generateWorld`: its land, then its town laid on it) ----
for (const kind of ['country', 'farm', 'seaside', 'lakeside', 'river', 'mountain', 'forest', 'heath', 'island']) {
  const label = `world ${kind} 11`;
  if (ONLY && !label.includes(ONLY)) continue;
  const [draft, ms] = timed(() => T.generateWorld(content, t, kind, 11));
  record(label, draft, ms);
}
for (const kind of ['seaside', 'river']) {
  const label = `world ${kind} 7 city`;
  if (ONLY && !label.includes(ONLY)) continue;
  const [draft, ms] = timed(() => T.generateWorld(content, t, kind, 7, undefined, undefined, { town: 'city' }));
  record(label, draft, ms);
}

// ---- the land first, then towns on it (`landDraft`, `layOn`) ----
const crossed = (land: any) => { // eslint-disable-line @typescript-eslint/no-explicit-any
  const was = land.open.land;
  const shaped = { ...was, h: was.h.slice(), wl: was.wl.slice(), cover: was.cover.slice(), edited: true };
  const W = land.width;
  for (let j = 0; j < shaped.rows; j++) {
    for (let i = 0; i < shaped.cols; i++) {
      const [x, z] = [i * LAND_CELL, j * LAND_CELL];
      if (Math.abs(x - W / 2 + 3 * Math.sin(z / 8)) >= 15 && Math.abs(z - W / 2 + 3 * Math.sin(x / 8)) >= 15) continue;
      const k = j * shaped.cols + i;
      shaped.h[k] = Math.min(shaped.h[k], -150);
      shaped.wl[k] = -40;
    }
  }
  return { ...land, open: { ...land.open, land: shaped } };
};
const lands: [string, string, number, object][] = [
  ['river village', 'river', 7, { town: 'village', villages: 'few' }],
  ['heath large', 'heath', 5, { size: 'large', town: 'village', villages: 'few' }],
  ['heath alone', 'heath', 5, { size: 'large', town: 'village', villages: 'none' }],
];
for (const [name, kind, seed, options] of lands) {
  if (ONLY && !`land ${name}`.includes(ONLY) && !`town ${name}`.includes(ONLY)) continue;
  const [land, ms] = timed(() => M.landDraft(content, t, kind, options, seed));
  record(`land ${name}`, land, ms);
  if (name === 'river village') {
    const [kept, a] = timed(() => M.layOn(content, t, land, {}, { townSeed: seed, waterKept: true }, land.name));
    record(`town ${name} kept`, kept, a);
    const [changed, b] = timed(() => M.layOn(content, t, land, {}, { townSeed: seed, waterKept: false }, land.name));
    record(`town ${name} changed`, changed, b);
    const [other, c] = timed(() => M.layOn(content, t, land, {}, { townSeed: 99, waterKept: true }, land.name));
    record(`town ${name} seed 99`, other, c);
  } else {
    const cross = crossed(land);
    const [town, a] = timed(() => M.layOn(content, t, cross, {}, { townSeed: seed, waterKept: false }, land.name));
    record(`town ${name} crossed`, town, a);
    if (name === 'heath large') {
      const W = land.width;
      const [moved, b] = timed(() => M.layOn(content, t, cross, {}, { townSeed: seed, waterKept: false, site: [W * 0.25, W * 0.25] }, land.name));
      record(`town ${name} crossed moved`, moved, b);
      // (A shaped land laid again with no plan: the `world` job's `land`.)
      const [again, c] = timed(() => T.generateWorld(content, t, kind, seed, undefined, undefined, options, cross.open.land));
      record(`world ${name} crossed again`, again, c);
    }
  }
}

// ---- worlds with their land settled under them (townJobs.ts `laidOut`: the preview and the settle the slow tests use) ----
for (const [kind, seed] of [['country', 11], ['mountain', 11]] as const) {
  const label = `settled world ${kind} ${seed}`;
  if (ONLY && !label.includes(ONLY)) continue;
  const [draft, ms] = timed(() => settleLand(T.generateWorld(content, t, kind, seed), (d) => previewWorld(content, t, d, null), undefined, content.careerCategories).draft);
  record(label, draft, ms);
}

writeFileSync(`${OUT}macro.json`, JSON.stringify({ worlds }, null, 1) + '\n');
console.log('wrote macro.json:', Object.keys(worlds).length, 'worlds');
