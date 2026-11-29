// Goldens for G-02 (world.rs, centre.rs, parking.rs, places.rs, place_lots.rs), from the TS:
// `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g02.ts` writes world.json, places.json, centre.json, parking.json here.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const PUBLIC = new URL('../../../../web/public', import.meta.url).pathname;
const OUT = new URL('.', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;

const W = await import('../../../../web/src/game/world.ts');
const P = await import('../../../../web/src/game/places.ts');
const L = await import('../../../../web/src/game/placeLots.ts');
const C = await import('../../../../web/src/game/centre.ts');
const K = await import('../../../../web/src/game/parking.ts');
const T = await import('../../../../web/src/game/town.ts');
const R = await import('../../../../web/src/game/roads.ts');
const { mulberry32 } = await import('../../../../web/src/game/noise.ts');
const { Content } = await import('../../../../web/src/content/content.ts');
const { objectInfos } = await import('../../../../web/src/game/housegen.ts');

const content = await Content.load('http://localhost/content/base.json');
const json = (file: string) => JSON.parse(readFileSync(`${PUBLIC}/content/${file}`, 'utf8'));
const t = { ...json('houses.json'), gen: json('housegen.json'), info: objectInfos(content), lampTiles: content.lampTiles, windowTiles: content.windowTiles };
T.useTownContent(content);

const names = (k: string, v: unknown) => (typeof v === 'function' ? v.name : v);
const write = (file: string, v: unknown) => writeFileSync(`${OUT}${file}`, JSON.stringify(v, names));

// ---- world.ts ----
const SHAPES = { highStreet: W.highStreet, crescentTown: W.crescentTown, crossroads: W.crossroads, countryLane: W.countryLane, shoreRoad: W.shoreRoad, switchback: W.switchback, lakeRoad: W.lakeRoad, clearing: W.clearing };
const shapes = [];
for (const [name, shape] of Object.entries(SHAPES)) {
  for (const [seed, scale, avenue] of [[3, 1, false], [41, 1.4, true]] as const) {
    const box = { w: 360, d: 300 };
    const layout = shape(mulberry32(seed), box, scale, avenue);
    shapes.push({ name, seed, scale, avenue, box, layout });
  }
}
const grown = [];
for (const seed of [5, 77]) {
  const box = { w: 366, d: 340 };
  const base = W.crescentTown(mulberry32(seed), box, 1.45);
  const rand = mulberry32(seed + 1);
  const extended = W.extend(rand, base.roads, box, 6, 1.45, base.greens ?? []);
  const filled = W.fill(rand, extended, box, 5, 1.45, base.greens ?? []);
  grown.push({ seed, box, base, extended, filled });
}
const OPTIONS: Partial<import('../../../../web/src/game/world.ts').WorldOptions>[] = [{}, { town: 'hamlet', villages: 'none' }, { town: 'city', villages: 'many', hills: 'mountains', woods: 'wooded' }, { town: 'village', hills: 'hilly', woods: 'open', size: 'small' }, { town: 'town', villages: 'few' }];
const specs = [];
for (const kind of W.WORLD_KINDS) {
  for (const options of OPTIONS) {
    const spec = W.specOf(kind, options);
    const looks = [undefined, 'zmin', 'zmax'].map((side, i) => spec.landscape(mulberry32(100 + i), 900, 800, side as 'zmin' | 'zmax' | undefined));
    specs.push({ kind, options, spec, looks, expected: W.expectations(kind, options), optionsFor: W.optionsFor(kind, options) });
  }
}
const classic = Object.entries(W.CLASSIC).map(([kind, spec]) => ({ kind, spec, looks: [undefined, 'zmin'].map((side, i) => spec.landscape(mulberry32(7 + i), 900, 800, side as 'zmin' | undefined)) }));
const nameLists = ['small', 'medium', 'dense', 'farm', 'seaside', 'mountain', 'lakeside', 'forest', 'river', 'heath', 'island', 'nope'];
const named = nameLists.map((n, i) => ({
  names: n,
  world: W.worldName(content, n, mulberry32(i + 1)),
  streets: W.streetNames(content, n, mulberry32(i + 50), 12, ['Mill Lane'], 'Ashby'),
  many: W.streetNames(content, n, mulberry32(i + 90), 70, [], 'Ashby'),
}));
const avenues = ['Foundry Street', 'Mill Lane, Ashby', 'Main Street 3', 'Oak Avenue', 'High', 'Ćeská Road', 'Kiln Way, Upper Moor'].map((n) => ({ name: n, free: W.avenueName(n, () => false), taken: W.avenueName(n, (m) => m.endsWith('Avenue') || m.includes('Boulevard')) }));
const taglines = specs.map((s, i) => ({ kind: s.kind, options: s.options, line: W.worldTagline(content, s.spec, mulberry32(i + 3)) }));
const homes = [0, 79, 80, 119, 120, 199, 200, 500].map((h) => [h, W.sizeByHomes(h)]);
write('world.json', { shapes, grown, specs, classic, named, avenues, taglines, homes, placeOf: ['country', 'small', 'medium', 'dense', 'heath', 'moon'].map((k) => [k, W.placeOf(k)]) });

// ---- places.ts, placeLots.ts ----
const SIZES = ['hamlet', 'village', 'town', 'city'] as const;
const zones = Object.keys(P.ZONE) as (keyof typeof P.ZONE)[];
const templates = [];
for (const size of SIZES) {
  for (const [i, c] of P.CIVIC.entries()) templates.push({ civic: i, size, id: L.placeTemplate(c, size, mulberry32(i)) });
  for (const [i, z] of zones.entries()) for (const compact of [false, true]) templates.push({ zone: z, size, compact, id: L.placeTemplate(z, size, mulberry32(i + 3), compact) });
}
const ofTemplate = [...t.parks.map((p: { id: string }) => p.id), 'nope'].map((id: string) => [id, L.placeOfTemplate(id)]);
const units = [];
for (const size of SIZES) {
  for (const [i, c] of P.CIVIC.entries()) units.push({ civic: i, size, unit: L.placeUnit(t, c, size, mulberry32(i + 11)) });
  for (const z of zones) for (const compact of [false, true]) units.push({ zone: z, size, compact, unit: L.placeUnit(t, z, size, mulberry32(9), compact) });
}
const lotNames = [];
for (const size of SIZES) {
  const taken = new Set<string>(['Ashby School']);
  const namer = P.namerFor(mulberry32(SIZES.indexOf(size) + 21), 'Ashby', size, ['Smith', 'Jones', 'Patel'], ['Mill Lane, Ashby', 'Orchard Way', 'Kiln Close'], taken);
  const out = [];
  for (const id of [...P.CIVIC.map((c) => L.placeTemplate(c, size, Math.random)), 'shopSmall', 'shopSmall', 'cafeSmall', 'restaurant', 'officeSuite', 'workshopUnit', 'farmShop', 'school', 'school', 'grocer']) out.push([id, L.lotName({ template: id }, namer)]);
  const kinds = P.PLACE_KINDS.map((k) => [k, P.placeName(k, namer)]);
  lotNames.push({ size, names: out, kinds, taken: [...taken] });
}
const hours = ['education', 'medicine', 'hospitality', 'culinary', 'nope'].map((w) => ({ work: [w], shop: P.hoursFor(P.HOURS.shop, [w], content.careerCategories), office: P.hoursFor(P.HOURS.office, [w, 'law'], content.careerCategories) }));
const hamlet = T.generateWorld(content, t, 'country', 4245, undefined, undefined, { town: 'hamlet', villages: 'none' });
const village = T.generateWorld(content, t, 'farm', 31, undefined, undefined, { town: 'village', villages: 'few' });
const drafts = [hamlet, village].map((d) => {
  const lots = d.slots.filter((s) => s.kind !== 'house' && s.kind !== 'flats');
  return {
    name: d.name,
    world: d.world,
    slots: d.slots,
    areas: d.open!.areas,
    places: d.open!.places,
    made: lots.map((s) => L.slotPlace(d, t, content, s)),
    kinds: lots.map((s) => L.lotPlaceKind(s)),
    named: lots.map((s) => {
      const taken = new Set([s.name, `${d.open!.areas[s.area ?? 0]?.name ?? d.name} ${s.name.replace(/^The /, '')}`]);
      return L.slotPlace(d, t, content, s, P.namerFor(mulberry32(1), 'Ashby', 'hamlet', ['Smith'], [], taken));
    }),
    choices: [0, 1].map((a) => P.civicChoices(d, a)),
    areaSizes: [0, 1, 2].map((a) => P.draftAreaSize(d, a)),
    civicOf: d.open!.places!.map((p) => P.civicOf(p)),
    size: P.draftSize(d),
  };
});
const need = P.byNeed([0, 1, 2, 3, 7, 8, 15, 18], new Set(['politics', 'finance', 'culinary']));
write('places.json', { templates, ofTemplate, units, lotNames, hours, drafts, need, areaSize: SIZES.flatMap((s) => [0, 1].map((a) => [s, a, P.areaSize(s, a)])) });

// ---- centre.ts ----
const centres = [];
for (const [seed, shape, box] of [[5, W.crescentTown, { w: 366, d: 340 }], [8, W.crossroads, { w: 390, d: 390 }], [12, W.highStreet, { w: 330, d: 256 }]] as const) {
  const base = shape(mulberry32(seed), box, 1.4);
  const roads = W.fill(mulberry32(seed + 1), W.extend(mulberry32(seed + 2), base.roads, box, 5, 1.4, base.greens ?? []), box, 4, 1.4, base.greens ?? []);
  const ground = new T.Ground(box.w, box.d, roads, base.greens ?? []);
  const middle = base.centre ?? [box.w / 2, box.d / 2];
  const steep = (x: number, z: number) => (x * 7 + z * 3) % 50 < 4;
  const c = C.chooseCentre(roads, roads.map((_, i) => i), middle, ground, 0, steep);
  const mask = ground.mask();
  const lots = roads.slice(0, 6).map((r, i) => ({ rect: { x: Math.floor(r.points[20][0]) + 4, z: Math.floor(r.points[20][1]) + 4, w: 14, d: 12 }, built: i % 2 === 0 }));
  const area = { x: 0, z: 0, w: box.w, d: box.d };
  let densest = null;
  let density = null;
  if (c) {
    const d = structuredClone(c);
    C.densestCentre(d, roads, box.w, box.d, null, base.greens ?? [], lots, area);
    densest = d.poly;
    const taken = R.roadMask(roads, box.w, box.d, 0);
    density = C.centreDensity(box.w, box.d, taken, area, c.poly, lots.filter((l) => l.built).map((l) => [[l.rect.x, l.rect.z], [l.rect.x + l.rect.w, l.rect.z], [l.rect.x + l.rect.w, l.rect.z + l.rect.d], [l.rect.x, l.rect.z + l.rect.d]]));
  }
  centres.push({ seed, box, roads, greens: base.greens ?? [], middle, centre: c, maskTaken: mask.reduce((n, v, i) => (n * 31 + v * (i + 1)) % 1000000007, 7), lots, densest, density, outline: c ? C.outline(roads, c, 18, 6) : null, crossing: [C.selfCrossing([[0, 0], [10, 10], [10, 0], [0, 10]]), C.selfCrossing([[0, 0], [10, 0], [10, 10], [0, 10]])] });
}
write('centre.json', centres);

// ---- parking.ts ----
const parks = [];
for (const c of centres) {
  const ground = new T.Ground(c.box.w, c.box.d, c.roads, c.greens);
  const front = T.frontageOf(c.roads, null, c.middle, mulberry32(c.seed + 3)).filter((_, i) => i % 4 === 0);
  const drives = c.roads.slice(0, 4).map((r) => ({ inner: [r.points[30][0] + 8, r.points[30][1] + 8] as [number, number], mouth: r.points[30] as [number, number] }));
  const offCorners = (f: { s: number }) => f.s > 10;
  const at = front.filter((_, i) => i % 3 === 0).slice(0, 30).map((f) => ({ f, laid: K.carParkAt(c.roads, f, 3, 1, { serves: 2 }), fits: [1, 2, 4].map((n) => K.carParkFits(c.roads, ground, f, n, offCorners, { drives })) }));
  const along = K.parkAlong(c.roads, ground, front, [2, 6], offCorners, { drives, area: 0, also: { square: true } });
  const verge = K.vergeParking(c.roads, ground, front.slice(10), 7, 1, offCorners, drives, K.LOOSE_BEND);
  const all = [...(along ? [along] : []), ...verge];
  parks.push({ seed: c.seed, front, drives, at, along, verge, cleared: K.clearOfDrives(all, drives), mask: ground.mask().reduce((n, v, i) => (n * 31 + v * (i + 1)) % 1000000007, 7), square: c.centre ? K.bySquare(c.roads, front, c.middle).length : 0, beside: K.besidePlace(front, 1, { x: 0, z: 0, w: 30, d: 20 }).length, rects: all.flatMap((p) => p.bays.map((b) => K.bayRect(b))), parkRects: all.map((p) => K.carParkRect(p.park)) });
}
write('parking.json', parks);
console.log('written');
