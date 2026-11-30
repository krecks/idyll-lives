// Goldens for G-05 (housegen.rs, flats.rs, garden_fences.rs, town_rides.rs), from the TS:
// `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g05.ts` writes houses.json here (a hash of every house,
// building of flats and place with floors made below, and the turner's cases).
// `FULL=/tmp/g05` also writes each item's canonical JSON there, one line each, to diff against the Rust's (`G05_FULL`).
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const PUBLIC = new URL('../../../../web/public', import.meta.url).pathname;
const OUT = new URL('.', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;

const H = await import('../../../../web/src/game/housegen.ts');
const F = await import('../../../../web/src/game/flats.ts');
const T = await import('../../../../web/src/game/town.ts');
const { Content } = await import('../../../../web/src/content/content.ts');

const content = await Content.load('http://localhost/content/base.json');
const json = (file: string) => JSON.parse(readFileSync(`${PUBLIC}/content/${file}`, 'utf8'));
const houses = json('houses.json');
const t = { ...houses, gen: json('housegen.json'), info: H.objectInfos(content), lampTiles: content.lampTiles, windowTiles: content.windowTiles };

/** Keys sorted, `undefined` left out: the form both sides hash. */
const canon = (v: unknown): unknown => (Array.isArray(v) ? v.map(canon) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().filter((k) => (v as Record<string, unknown>)[k] !== undefined).map((k) => [k, canon((v as Record<string, unknown>)[k])])) : v);
/** FNV-1a 64 over the UTF-8 bytes, as hex. */
export function fnv(s: string): string {
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(s)) h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return h.toString(16).padStart(16, '0');
}
const full: string[] = [];
const hashOf = (label: string, v: unknown) => {
  const s = JSON.stringify(canon(v ?? null));
  full.push(`${label}\t${s}`);
  return fnv(s);
};

// ---- houses: every lot size but the farm's, 20 seeds, the sample's households, its garden sizes, a shell; and
// a few with no garden (older ids) and a tight one ----
type Residents = import('../../../../web/src/game/housegen.ts').Residents;
const households: [string, Residents | 'shell' | undefined][] = [
  ['empty', undefined],
  ['couple', { couples: 1, adults: 0, children: 0, babies: 0 }],
  ['friends', { couples: 0, adults: 2, children: 0, babies: 0 }],
  ['family', { couples: 1, adults: 0, children: 2, babies: 0, stages: ['child', 'child'] }],
  ['teenager', { couples: 1, adults: 0, children: 1, babies: 0, stages: ['teen'] }],
  ['baby', { couples: 1, adults: 1, children: 3, babies: 1, stages: ['child', 'teen', 'child'] }],
  ['shell', 'shell'],
];
const houseCases: unknown[] = [];
for (const size of Object.keys(houses.lotSizes).filter((s) => s !== 'farm')) {
  for (let seed = 1; seed <= 20; seed++) {
    const garden = H.GARDEN_SIZES[seed % H.GARDEN_SIZES.length];
    for (const [who, r] of households) {
      const h = H.generateHouse(t.gen, t.info, houses.lotSizes[size], houses.plot, size, seed * 7919, content.lampTiles, content.windowTiles, r, garden);
      houseCases.push({ size, seed: seed * 7919, garden, who, hash: hashOf(`house ${size} ${seed * 7919} ${garden} ${who}`, h) });
    }
  }
  for (const [seed, garden] of [[5, undefined], [6, 'tight']] as const) {
    const h = H.generateHouse(t.gen, t.info, houses.lotSizes[size], houses.plot, size, seed * 31, content.lampTiles, content.windowTiles, households[3][1], garden);
    houseCases.push({ size, seed: seed * 31, garden, who: 'family', hash: hashOf(`house ${size} ${seed * 31} ${garden} family`, h) });
  }
}

// ---- buildings of flats, flats over places, floors above places (the sample's and the flats test's) ----
const cycle = households.slice(1, 5).map(([, r]) => r);
const flatCases: unknown[] = [];
const flatIds: string[] = [];
for (let seed = 1; seed <= 20; seed++) flatIds.push(`flats:${seed * 104729}:${2 + (seed % 2)}:${(seed >> 1) % 2}${(seed >> 2) % 2 ? ':p' : ''}`);
flatIds.push('flats:1234:3:1:p', 'flats:523645:2:1', 'flats:104729:3:1', 'flats:209458:2:1:p', 'flats:314187:3:0', 'flats:418916:2:0:p');
for (const place of ['shopSmall', 'shopGoods', 'cafeSmall', 'restaurant', 'boutique', 'villageShop', 'farmShop', 'inn']) for (const storeys of [2, 3]) for (const seed of [1, 2]) flatIds.push(F.overId(place, seed * 7919 + storeys, storeys));
for (const [i, id] of flatIds.entries()) {
  const bare = F.flatsTemplate(t, id);
  flatCases.push({ id, who: [], hash: hashOf(`flats ${id}`, bare) });
  if (!bare) continue;
  const who = bare.units.map((_, k) => (i % 3 === 0 && k === bare.units.length - 1 ? 'shell' : cycle[(i + k) % cycle.length]));
  flatCases.push({ id, who: who.map((w) => (w === 'shell' ? 'shell' : w)), hash: hashOf(`flats ${id} lived`, F.flatsTemplate(t, id, who)) });
}
const FLOORS: [string, string][] = [['officeSuite', 'office'], ['bank', 'office'], ['newspaper', 'office'], ['solicitors', 'office'], ['police', 'office'], ['medical', 'office'], ['works', 'office'], ['armyReserve', 'office'], ['fireStation', 'workshop'], ['garage', 'workshop'], ['workshopUnit', 'workshop'], ['studios', 'workshop'], ['builders', 'workshop'], ['parishHall', 'hall'], ['hotel', 'office'], ['shopSmall', 'office']];
const floorCases: unknown[] = [];
for (const [place, use] of FLOORS) {
  for (const storeys of [2, 3]) {
    const id = F.floorsId(place, 7919 + storeys, storeys, use);
    floorCases.push({ id, hash: hashOf(`floors ${id}`, F.placeFloors(t, id)) });
  }
}
// flatsFor / floorsFor from a seeded draw (the slot a town takes).
const { mulberry32 } = await import('../../../../web/src/game/noise.ts');
const slots: unknown[] = [];
for (const zone of ['centre', 'town'] as const) {
  const rand = mulberry32(zone === 'centre' ? 5 : 6);
  for (let i = 0; i < 6; i++) slots.push({ zone, slot: F.flatsFor(t, zone, rand) });
}
const floorsFor = { id: F.floorsFor(t, 'officeSuite', 'office', 3, mulberry32(3)), over: F.flatsOverFor(t, 'cafeSmall', 3, mulberry32(9)) };

// ---- turner (town.ts), as flats and the sample use it ----
const turned: unknown[] = [];
for (const facing of [0, 1, 2, 3] as const) {
  const turn = T.turner(3, 5, 12, 9, facing);
  turned.push({
    facing,
    point: turn.point([2.5, 1.5]),
    rect: turn.rect({ x: 1, z: 2, w: 9.4, d: 3 }),
    wall: turn.wall([1, 2, 6, 2], 22),
    edges: [turn.edge({ x: 2, z: 3, axis: 'x' }), turn.edge({ x: 4, z: 1, axis: 'z' }, 22)],
    place: turn.place({ def: 'sofa', x: 2, z: 3, rot: 1, turn: 15, offset: [12, -7] }, () => [2, 1], 22),
  });
}

// ---- tools/housegen/sample.ts, 20 houses per lot size and 20 buildings of flats: its town file's hash ----
const ROOT = new URL('../../../../', import.meta.url).pathname;
const sampled = `${process.env.TMPDIR ?? '/tmp/'}g05-sample.json`;
Bun.spawnSync(['bun', `${ROOT}tools/housegen/sample.ts`, sampled, '20', '20', '--no-timing'], { cwd: `${ROOT}web`, stdout: 'ignore', stderr: 'ignore' });
const text = readFileSync(sampled, 'utf8');
const sample = { houses: 20, flats: 20, length: text.length, hash: fnv(text) };
if (process.env.FULL) writeFileSync(`${process.env.FULL}.sample`, text);

writeFileSync(`${OUT}houses.json`, JSON.stringify({ houses: houseCases, flats: flatCases, floors: floorCases, slots, floorsFor, turned, sample }));
if (process.env.FULL) writeFileSync(process.env.FULL, full.join('\n') + '\n');
console.log(`${houseCases.length} houses, ${flatCases.length} buildings of flats, ${floorCases.length} places with floors`);
