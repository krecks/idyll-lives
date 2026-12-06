// Goldens for G-06 (town.rs, dense.rs, price.rs, people.rs, household.rs, staff.rs), from the TS only:
// `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g06.ts` writes town.json (hashes and values) and
// town_drafts.json (the TS's own generated worlds the Rust starts from: generateWorld and generateFromSpec are macro.ts's,
// G-07). `FULL=/tmp/g06` also writes each item's canonical JSON there, one line each, to diff against the Rust's (`G06_FULL`).
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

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
const P = await import(`${SRC}/game/people.ts`);
const HH = await import(`${SRC}/game/household.ts`);
const D = await import(`${SRC}/game/dense.ts`);
const S = await import(`${SRC}/game/staff.ts`);
const PR = await import(`${SRC}/game/price.ts`);
const PK = await import(`${SRC}/game/parking.ts`);
const M = await import(`${SRC}/game/macro.ts`);
const W = await import(`${SRC}/game/world.ts`);
const { townGround } = await import(`${SRC}/game/edit/ground.ts`);
const await_roads = await import(`${SRC}/game/roads.ts`);
const { encodeLand } = await import(`${SRC}/game/land.ts`);
const { rle } = await import(`${SRC}/game/landMasks.ts`);
const { mulberry32 } = await import(`${SRC}/game/noise.ts`);
const { Content } = await import(`${SRC}/content/content.ts`);
const { AssetRegistry } = await import(`${SRC}/assets/registry.ts`);
const { CLASSIC } = await import('../../../../web/tests/support/classicWorlds.ts');

const content = await Content.load('http://localhost/content/base.json');
const assets = await AssetRegistry.load('http://localhost/assets/manifest.json', []);
T.useTownContent(content);
const json = (file: string) => JSON.parse(readFileSync(`${PUBLIC}/content/${file}`, 'utf8'));
const t = { ...json('houses.json'), gen: json('housegen.json'), info: H.objectInfos(content), lampTiles: content.lampTiles, windowTiles: content.windowTiles };

/** Keys sorted, `undefined` left out: the form both sides hash. */
const canon = (v: unknown): unknown =>
  Array.isArray(v) ? v.map(canon) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().filter((k) => (v as Record<string, unknown>)[k] !== undefined).map((k) => [k, canon((v as Record<string, unknown>)[k])])) : v;
/** FNV-1a 64 over the UTF-8 bytes, as hex. */
function fnv(s: string): string {
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(s)) h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return h.toString(16).padStart(16, '0');
}
const full: string[] = [];
/** The canonical JSON's hash. */
const hashOf = (label: string, v: unknown) => {
  const s = JSON.stringify(canon(v ?? null));
  full.push(`${label}\t${s}`);
  return fnv(s);
};
/** The hash of `JSON.stringify` as it is (its keys in the order the TS set them). */
const exact = (label: string, v: unknown) => {
  const s = JSON.stringify(v);
  full.push(`${label}\t${s}`);
  return fnv(s);
};
// (Nothing below may roll Creation's dice.)
Math.random = () => {
  throw new Error('Math.random was called');
};

// ---- a number's base 36 (a member's uid) ----
const r36 = mulberry32(7);
const radix = Array.from({ length: 2000 }, () => {
  const v = r36();
  return [v, v.toString(36)];
});

// ---- households, looks ----
const households = [];
for (let seed = 1; seed <= 60; seed++) {
  const size = seed % 5 === 0 ? undefined : (seed % 4) + 1;
  const avoid = seed % 3 === 0 ? content.names.last.slice(0, 40) : [];
  const h = HH.randomHousehold(content, assets, size, avoid, { older: seed % 7 === 0 }, mulberry32(seed * 977));
  households.push({ seed, size: size ?? null, avoid: avoid.length, older: seed % 7 === 0, hash: exact(`household ${seed}`, h), name: h.name });
}
const looks = [];
const parents = [];
for (let seed = 1; seed <= 40; seed++) {
  const gender = seed % 2 ? 'female' : 'male';
  const ps = seed % 3 === 0 && parents.length >= 2 ? [parents[parents.length - 1], parents[parents.length - 2]] : [];
  const look = HH.lookFromSeed(assets, gender, seed * 104729 + (seed % 4 === 0 ? 2 ** 31 : 0), ps);
  parents.push(look);
  const stages = content.lifeStages.map((s) => HH.lookAtStage(look, s, HH.palette(assets, 'palette.hair')));
  looks.push({ seed, gender, parents: ps.length, hash: exact(`look ${seed}`, look), stages: hashOf(`look ${seed} stages`, stages) });
}
const greyed = ['#2B2320', '#C9935A', '#E7C77D', '#B6B3AE', '#000000', 'zz'].flatMap((c) => [0, 0.3, 0.55, 1, 1.4].map((a) => [c, a, HH.greyed(c, a), HH.isGreyHair(c)]));

// ---- people on a town of fixed houses (seededPeople's gridTown) ----
const gridTown = (size: number, rows = 8) => {
  const kinds = [
    ['maple', 'small'],
    ['willow', 'medium'],
    ['oakridge', 'large'],
  ] as const;
  const slots: any[] = [];
  const add = (x: number, z: number, area: number) => {
    const [template, lot] = kinds[slots.length % kinds.length];
    slots.push({ index: slots.length, kind: 'house', template, lot, name: `${slots.length + 1} Grid Road`, x, z, facing: 0, area });
  };
  for (let i = 0; i < size; i++) add(40 + (i % rows) * 30, 40 + Math.floor(i / rows) * 40, 0);
  for (let i = 0; i < 12; i++) add(640 + (i % 4) * 30, 80 + Math.floor(i / 4) * 40, 1);
  const areas = [
    { name: 'Grid', kind: 'hamlet', x: 0, z: 0, w: 320, d: rows === 8 ? 320 : 600 },
    { name: 'Outlying', kind: 'hamlet', x: 600, z: 40, w: 160, d: 160 },
  ];
  return { name: 'Grid', width: 800, depth: rows === 8 ? 400 : 640, slots, roads: [], greens: [], households: [], open: { areas } };
};
const player = () => HH.randomHousehold(content, assets, 2, [], {}, mulberry32(1));
const wave = (label: string, town: any, seed: number, cap = P.FILL_CAP) => {
  const streams = P.peopleStreams(seed);
  const first = P.populate(content, assets, t, town, undefined, streams);
  const offer = P.offered(first, streams);
  const home = T.vacantSlots(first)[0].index;
  const filled = P.fillTown(content, assets, t, first, home, streams, { cap });
  return {
    label,
    seed,
    streams: { seed: streams.seed, bonds: streams.bonds, sim: streams.sim },
    first: exact(`${label} first`, first.households),
    firstCount: first.households.length,
    offer,
    home,
    filled: exact(`${label} filled`, filled.households),
    filledCount: filled.households.length,
    shells: hashOf(`${label} shells`, filled.shells ?? []),
    residentsMost: filled.residentsMost,
    homes: hashOf(`${label} homes`, P.homesOf(content, t, town).map((h) => ({ slot: h.slot.index, flat: h.flat, bedrooms: h.bedrooms, price: h.price }))),
    tiers: ['half', 'near'].map((tier) => exact(`${label} tier ${tier}`, P.fillPlan(content, assets, t, first, home, streams, { tier: tier as 'half' }))),
    ahead: exact(`${label} ahead`, P.fillPlan(content, assets, t, first, undefined, streams, { cap: 10_000 })),
  };
};
const grid = [
  wave('grid 2026', gridTown(48), 2026),
  wave('grid 2027', gridTown(48), 2027),
  wave('grid 7', gridTown(48), 7),
  wave('grid 99', gridTown(48), 99),
  wave('grid 96 12', gridTown(96), 12),
  wave('grid 96 8', gridTown(96), 8),
  wave('grid 160 22', gridTown(160), 22),
  wave('grid 600 21', gridTown(600), 21),
];
// The neighbours' bonds (seededPeople "each neighbour knows about 35 others").
const bonds = [
  [59, 2],
  [75, 2],
  [15, 2],
].map(([households, per]) => {
  const homes = Array.from({ length: households }, (_, i): [number, number] => [(i % 12) * 40, Math.floor(i / 12) * 40]);
  const sims = homes.flatMap((_, h) => Array.from({ length: per }, () => ({ household: h })));
  return { households, per, hash: exact(`bonds ${households}`, P.neighbourBonds(sims, homes, mulberry32(3))) };
});
const gridFile = (() => {
  // (With the open world's fields every generated draft has: the Rust's draft can't leave them out.)
  const grid = gridTown(96);
  const town = { ...grid, open: { ...grid.open, zones: [], water: [], pads: {} } };
  const streams = P.peopleStreams(8);
  const first = P.populate(content, assets, t, town, undefined, streams);
  const home = T.vacantSlots(first)[0].index;
  const filled = P.fillTown(content, assets, t, first, home, streams);
  return hashOf('grid file', JSON.parse(T.assembleTown(content, t, filled, player(), home, {}, mulberry32(streams.bonds))));
})();

// ---- generated worlds (macro.ts's: kept as fixtures for the Rust) ----
const fixture = (d: any) => ({ ...d, open: d.open && { ...d.open, land: d.open.land && encodeLand(d.open.land), heights: undefined, gentle: undefined } });
const hamlet = T.generateWorld(content, t, 'country', 4242, undefined, undefined, { town: 'hamlet', villages: 'none' });
const village = T.generateWorld(content, t, 'country', 5150, undefined, undefined, { town: 'village', villages: 'few' });
const drafts: Record<string, unknown> = { hamlet: fixture(hamlet), village: fixture(village) };

/** A town file's canonical hash, and the file itself's parts the Rust checks besides. */
const fileHash = (label: string, file: string) => hashOf(label, JSON.parse(file));
const worldPeople = (label: string, town: any, seed: number) => {
  const streams = P.peopleStreams(seed);
  const first = P.populate(content, assets, t, town, undefined, streams);
  const home = T.vacantSlots(first)[0].index;
  const filled = P.fillTown(content, assets, t, first, home, streams);
  const p = player();
  const own = first.households.find((h: any) => h.flat === undefined);
  const flatOwn = first.households.find((h: any) => h.flat !== undefined);
  // (Move in a flat, as `townOnMoveIn` fills round it: `ui/newGame.ts`.)
  const forSale = P.homesOf(content, t, first).filter((h: any) => !first.households.some((q: any) => q.slot === h.slot.index && q.flat === h.flat));
  const flatHome = forSale.find((h: any) => h.flat !== undefined);
  const inFlat = flatHome && P.fillTown(content, assets, t, first, flatHome.slot.index, streams, { avoid: [p.name], flat: flatHome.flat });
  return {
    label,
    seed,
    first: exact(`${label} first`, first.households),
    offer: P.offered(first, streams),
    home,
    filled: exact(`${label} filled`, filled.households),
    shells: hashOf(`${label} shells`, filled.shells ?? []),
    homes: hashOf(`${label} homes`, P.homesOf(content, t, town).map((h: any) => ({ slot: h.slot.index, flat: h.flat, bedrooms: h.bedrooms, price: h.price }))),
    file: fileHash(`${label} file`, T.assembleTown(content, t, filled, p, home, { mode: 'living', lifespan: 'normal' }, mulberry32(streams.bonds))),
    firstFile: fileHash(`${label} first file`, T.assembleTown(content, t, first, p, home, {}, mulberry32(streams.bonds))),
    ownFile: own ? fileHash(`${label} own file`, T.assembleTown(content, t, first, own.household, own.slot, { existing: true }, mulberry32(3))) : null,
    ownSlot: own?.slot ?? null,
    flatOwn: flatOwn ? { slot: flatOwn.slot, flat: flatOwn.flat, file: fileHash(`${label} flat own file`, T.assembleTown(content, t, first, flatOwn.household, flatOwn.slot, { existing: true, flat: flatOwn.flat }, mulberry32(3))) } : null,
    flatHome: flatHome ? { slot: flatHome.slot.index, flat: flatHome.flat, filled: exact(`${label} in flat filled`, inFlat.households), file: fileHash(`${label} in flat file`, T.assembleTown(content, t, inFlat, p, flatHome.slot.index, { flat: flatHome.flat, mode: 'living' }, mulberry32(3))) } : null,
    emptyFile: fileHash(`${label} empty file`, T.assembleTown(content, t, T.withLot(filled, home, T.EMPTY_LOT), p, home, { mode: 'living' }, mulberry32(4))),
  };
};
const worlds = [worldPeople('hamlet', hamlet, 2026), worldPeople('hamlet 31', hamlet, 31), worldPeople('village', village, 5150)];

// ---- the lots a town puts down (wantedLots, frontageOf, LotPlacer) on the hamlet's roads ----
const lotsCase = (label: string, kind: string, town: any, seed: number) => {
  const spec = W.specOf(W.placeOf(kind), { town: 'village' });
  const rand = mulberry32(seed);
  const wanted = T.wantedLots(content, t, spec, spec.town, rand, { park: true, avoid: [] });
  const centre: [number, number] = [town.width / 2, town.depth / 2];
  const roads = town.roads.map((r: any) => ({ ...r }));
  const ground = new T.Ground(town.width, town.depth, roads, town.greens);
  const placer = new T.LotPlacer(content, t, ground, roads, spec.gaps, rand, true);
  const front = T.frontageOf(roads, null, centre, rand);
  const left = placer.place(wanted, front, town.greens, centre, 0, true);
  const units = D.terraceUnits(t, 3, 0, rand);
  const row = placer.placeRow(units, front, 0);
  placer.number(roads.map((r: any, i: number) => (i % 2 ? `Road ${i}` : undefined)));
  return {
    label,
    kind,
    seed,
    wanted: hashOf(`${label} wanted`, wanted),
    frontage: hashOf(`${label} frontage`, front.slice(0, 400)),
    frontageCount: front.length,
    slots: hashOf(`${label} slots`, placer.slots),
    placed: hashOf(`${label} placed`, [...placer.placed].map(([s, f]) => [s.index, f])),
    left: hashOf(`${label} left`, left),
    row: row.map((s: any) => s.index),
    dropped: hashOf(`${label} dropped`, placer.dropped),
    ground: fnv(rle(ground.mask()).join(',')),
  };
};
const lots = [lotsCase('lots hamlet', 'country', hamlet, 11), lotsCase('lots village', 'farmland', village, 12), lotsCase('lots hamlet 2', 'river', hamlet, 13)];

// ---- the dense pass: over a generated town's roads (`DenseInput`) and over a draft (`DenseDraft`, its ground the TS's) ----
const denseCase = (label: string, town: any, civic: string, seed: number) => {
  const rand = mulberry32(seed);
  const open = town.open;
  const areas = open.areas.map((a: any, i: number) => ({ name: a.name, rect: { x: a.x, z: a.z, w: a.w, d: a.d }, centre: [a.x + a.w / 2, a.z + a.d / 2], roads: town.roads.flatMap((r: any, k: number) => (r.area === i && r.kind !== 'trail' ? [k] : [])) }));
  const ground = new T.Ground(town.width, town.depth, town.roads, town.greens);
  const lotsP = new T.LotPlacer(content, t, ground, town.roads, [0, 0], () => 0.5, true);
  const pass = new D.DensePass({ content, t, roads: town.roads, areas, lots: lotsP, centres: open.highStreets ?? [], density: 0.6, civic });
  const flats = pass.centreFlats(rand, 3);
  pass.lay(rand);
  const country = town.roads.flatMap((r: any, k: number) => (r.kind === 'country' ? [k] : []));
  pass.approaches(rand, country, () => true);
  const { slots, places } = pass.result();
  const raised = slots.map((s: any) => ({ ...s, ...(s.dress ? { dress: { ...s.dress } } : {}) }));
  D.raisePlaces(t, raised, (open.centre ?? []).map((c: any) => c.poly), rand);
  const named = D.townPlaces(content, t, town.roads, areas, raised, [0], (a: number) => (a === 0 ? civic : 'village'), rand);
  // A draft's pass: its lots kept, the new after them, rows limited and points filled by hand.
  // (Its first 24 lots only: room for more.)
  const sparse = { ...town, slots: town.slots.slice(0, 24) };
  const dground = townGround(sparse, t);
  const mask = rle(dground.mask());
  const dpass = new D.DensePass({ draft: sparse, t, content, ground: dground });
  const r0 = areas[0].roads[0];
  const rows = dpass.rowsAlong(0, r0, [1, -1], rand, undefined, { from: 10, to: 160, kinds: ['house', 'terrace', 'shop'] });
  const kindsAt = (p: [number, number]) => ((Math.floor(p[0] / 40) + Math.floor(p[1] / 40)) % 3 === 0 ? null : ['terrace', 'flats', 'cafe']);
  const rows2 = dpass.rowsAlong(0, areas[0].roads[1 % areas[0].roads.length], [1], rand, 'town', { kindsAt });
  // (Points 8 m past a road's edge, either side, along the main town's roads.)
  const { pointAt, leftOf } = await_roads;
  const points = Array.from({ length: 16 }, (_, i) => {
    const r = town.roads[areas[0].roads[i % areas[0].roads.length]];
    const { p, t: tt } = pointAt(r.points, 20 + i * 13);
    const [lx, lz] = leftOf(tt);
    const k = (r.width / 2 + 8) * (i % 2 ? 1 : -1);
    return [p[0] + lx * k, p[1] + lz * k] as [number, number];
  });
  const filled = dpass.fillPoints(0, points, rand, kindsAt);
  const after = dpass.result();
  return {
    label,
    civic,
    seed,
    flats,
    slots: hashOf(`${label} slots`, slots),
    count: slots.length,
    places: hashOf(`${label} places`, places),
    raised: hashOf(`${label} raised`, raised),
    named: hashOf(`${label} named`, named),
    ground: fnv(rle(ground.mask()).join(',')),
    mask,
    rows: hashOf(`${label} rows`, rows),
    rows2: hashOf(`${label} rows2`, rows2),
    filled,
    draftSlots: hashOf(`${label} draft slots`, after.slots),
    draftPlaces: hashOf(`${label} draft places`, after.places),
    designs: D.designs(mulberry32(seed)),
  };
};
const dense = [denseCase('dense hamlet', hamlet, 'hamlet', 21), denseCase('dense village', village, 'village', 22)];

// ---- the households' homes priced (price.ts) on the generated worlds' lots ----
const priced = [hamlet, village].map((town: any, k: number) => hashOf(`priced ${k}`, town.slots.map((s: any) => [s.index, PR.priceParts(content, t, s), PR.priceParts(content, t, s, true)])));
const flatPrices = [hamlet, village].map((town: any, k: number) =>
  hashOf(`flat prices ${k}`, town.slots.flatMap((s: any) => { const id = T.flatsIdOf(s); return id ? [[s.index, [0, 1, 2, 3, 4, 5].map((u) => PR.flatPriceParts(content, t, { template: id }, u))]] : []; })),
);

// ---- the driveways' lines the generator keeps its parking clear of (parking.ts `driveLines`) ----
const driveLines = [hamlet, village].map((town: any, k: number) => hashOf(`drive lines ${k}`, PK.driveLines(t, town.slots, town.roads, (def: string) => content.object(def)?.footprint ?? [1, 1])));

// ---- staff ----
const civic = json('civic.json').objects as any[];
const staffWorld = { sims: new Array(7), objects: civic.filter((o) => o.staff).slice(0, 12).map((o, i) => ({ id: 100 + i, def: o.id, x: i, z: 0, rot: 0 })), staff: Array.from({ length: 16 }, (_, k) => ({ seed: k * 7919 + 3, posts: [100 + (k % 12), 100 + ((k * 5) % 12)] })) };
const staff = hashOf('staff', S.staffResidents(content, assets, staffWorld as any));

// ---- driveways.slow's worlds (`tools/worlds/sample.ts`): the generator's draft, the town file made from it with
// `Math.random` seeded by the world's seed ----
const driveways = [
  ['forest', 425059],
  ['lakeside', 215603],
  ['forest', 320330],
  ['dense', 320329],
  ['seaside', 215602],
].map(([kind, seed]) => {
  let draws = 0;
  const rand = mulberry32(seed as number);
  Math.random = () => {
    draws++;
    return rand();
  };
  const draft = M.generateFromSpec(content, t, CLASSIC[kind as 'forest'], seed as number);
  const before = draws;
  Math.random = rand;
  const town = P.populate(content, assets, t, draft);
  const home = T.vacantSlots(town)[0];
  const file = T.assembleTown(content, t, town, HH.randomHousehold(content, assets, 2), home.index);
  Math.random = () => {
    throw new Error('Math.random was called');
  };
  drafts[`${kind} ${seed}`] = fixture(draft);
  return { kind, seed, draws: before, home: home.index, households: exact(`driveways ${kind} ${seed} households`, town.households), file: fileHash(`driveways ${kind} ${seed} file`, file) };
});

writeFileSync(
  `${OUT}/town.json`,
  JSON.stringify({ radix, households, looks, greyed, grid, bonds, gridFile, worlds, lots, dense, priced, flatPrices, driveLines, staff, driveways }),
);
writeFileSync(`${OUT}/town_drafts.json`, JSON.stringify(drafts));
if (process.env.FULL) writeFileSync(process.env.FULL, full.join('\n') + '\n');
console.log('wrote town.json and town_drafts.json');
