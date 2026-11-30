// Goldens for G-08 (edit/*, proposal, build, town_check, town_preview), from the TS only:
// `cd web && nice -n 19 bun ../crates/client/worldgen/goldens/g08.ts` writes editor.json: for each step of the flows the
// ported tests run (the same worlds, edits and seeds as editLots, editBuildup, buildFromUses.slow, editVillages.slow,
// editSettle.slow), what it gave: a draft as the FNV-1a 64 of its canonical JSON (as g07.ts hashes one), an edit as
// `{ draft, cleared, notes, made, leftOut }` or `{ refused }`, other values as they are. `ONLY=<part>` runs one part.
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
const { landHash } = await import(`${SRC}/game/land.ts`);
const { Content } = await import(`${SRC}/content/content.ts`);
const { runTownJob } = await import(`${SRC}/game/townJobs.ts`);
const G = await import(`${SRC}/game/edit/ground.ts`);
const L = await import(`${SRC}/game/edit/lots.ts`);
const B = await import(`${SRC}/game/edit/buildup.ts`);
const S = await import(`${SRC}/game/edit/streets.ts`);
const V = await import(`${SRC}/game/edit/villages.ts`);
const U = await import(`${SRC}/game/edit/uses.ts`);
const C = await import(`${SRC}/game/edit/checked.ts`);
const P = await import(`${SRC}/game/proposal.ts`);
const BU = await import(`${SRC}/game/build.ts`);
const R = await import(`${SRC}/game/roads.ts`);
const UZ = await import(`${SRC}/game/uses.ts`);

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
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const plain = (d: any) => JSON.parse(JSON.stringify({ ...d, ...(d.open ? { open: { ...d.open, ...(d.open.land ? { land: landHash(d.open.land) } : {}) } } : {}) }));
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const hash = (d: any) => fnv(JSON.stringify(canon(plain(d))));
const FULL = process.env.FULL;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const out: Record<string, any> = {};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const draft = (label: string, d: any) => {
  if (FULL) writeFileSync(`${FULL}.${label.replace(/[^a-z0-9]+/gi, '_')}.json`, JSON.stringify(canon(plain(d))));
  out[label] = hash(d);
};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const edit = (label: string, e: any) => {
  if ('refused' in e) out[label] = { refused: e.refused };
  else {
    if (FULL) writeFileSync(`${FULL}.${label.replace(/[^a-z0-9]+/gi, '_')}.json`, JSON.stringify(canon(plain(e.draft))));
    out[label] = { draft: hash(e.draft), cleared: e.cleared.lots, ...(e.notes ? { notes: e.notes } : {}), ...(e.made ? { made: e.made } : {}), ...(e.leftOut ? { leftOut: e.leftOut } : {}) };
  }
  return e;
};
const value = (label: string, v: unknown) => (out[label] = JSON.parse(JSON.stringify(v)));
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const made = (e: any) => {
  if ('refused' in e) throw new Error(`refused: ${e.refused}`);
  return e.draft;
};
const ONLY = process.env.ONLY;
const part = (name: string, f: () => void) => {
  if (ONLY && !name.includes(ONLY)) return;
  const t0 = performance.now();
  f();
  console.log(name, Math.round(performance.now() - t0), 'ms');
};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const job = (j: any) => runTownJob(content, t, structuredClone(j)) as any;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const planOf = (world: string, seed: number, options: any) => {
  const land = job({ kind: 'land', world, seed, options });
  const town = job({ kind: 'town', land: land.draft, seed, options, waterKept: true });
  return town.plan;
};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const bare = (d: any, road: number) => {
  const e = G.entriesOf(d, t);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  return L.removeLots(d, new Set(d.slots.filter((_: any, i: number) => e[i].road === road).map((s: any) => s.index)));
};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const streetsOf = (d: any, area: number) =>
  d.roads
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    .map((r: any, i: number) => ({ r, i, L: R.lengths(r.points).at(-1)! }))
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    .filter(({ r }: any) => r.area === area && (r.kind === 'street' || r.kind === 'lane') && !r.bridge)
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    .sort((a: any, b: any) => b.L - a.L)
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    .map(({ i }: any) => i);

// ---- editLots: the generated hamlet ----
part('lots', () => {
  const hamlet = T.generateWorld(content, t, 'country', 4245, undefined, undefined, { town: 'hamlet', villages: 'none' });
  draft('lots.hamlet', hamlet);
  value('lots.entries', G.entriesOf(hamlet, t));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const homesOn = (d: any, road: number) => {
    const e = G.entriesOf(d, t);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    return d.slots.filter((s: any, i: number) => s.kind === 'house' && s.lot !== 'farm' && e[i].road === road);
  };
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const road = hamlet.roads.map((_: any, i: number) => i).sort((a: number, b: number) => homesOn(hamlet, b).length - homesOn(hamlet, a).length)[0];
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const bareH = L.removeLots(hamlet, new Set(homesOn(hamlet, road).map((s: any) => s.index)));
  draft('lots.bare', bareH);
  edit('lots.fill11', L.fillStreet(bareH, t, content, road, 11));
  edit('lots.fill12', L.fillStreet(bareH, t, content, road, 12));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  edit('lots.fillTrail', L.fillStreet(hamlet, t, content, hamlet.roads.findIndex((r: any) => r.kind === 'trail'), 1));
  // canPlace every third frontage.
  const choice = { kind: 'house', size: 'medium', garden: 'roomy' };
  const fits: unknown[] = [];
  for (const [k, f] of T.frontageOf(hamlet.roads, null, [0, 0], () => 0).entries()) {
    if (k % 3) continue;
    fits.push(L.canPlace(hamlet, t, { road: f.road, s: f.s, side: f.side }, choice, 7));
  }
  value('lots.fits', fits);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const spots = (d: any, road?: number, step = 2) =>
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    d.roads.flatMap((r: any, i: number) => {
      if (road !== undefined && i !== road) return [];
      const ls = R.lengths(r.points);
      const o = [];
      for (let s = 0; s < ls[ls.length - 1]; s += step) o.push({ road: i, s, side: 1 }, { road: i, s, side: -1 });
      return o;
    });
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const fitting = (d: any, what: any, seed = 0, road?: number) => {
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const at = spots(d, road).find((p: any) => !('refused' in L.canPlace(d, t, p, what, seed)));
    if (!at) throw new Error('nowhere fits');
    return at;
  };
  const at7 = fitting(hamlet, choice, 7);
  value('lots.at7', at7);
  edit('lots.add7', L.addLot(hamlet, t, content, at7, choice, 7));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const busy = G.entriesOf(hamlet, t)[hamlet.slots.findIndex((s: any) => s.kind === 'house' && s.lot === 'medium')];
  edit('lots.addBusy', L.addLot(hamlet, t, content, busy, choice, 7));
  edit('lots.farm', L.addLot(hamlet, t, content, fitting(hamlet, { kind: 'farm' }, 3), { kind: 'farm' }, 3));
  const cafe = { kind: 'shop', template: 'cafe' };
  edit('lots.cafe', L.addLot(hamlet, t, content, fitting(hamlet, cafe), cafe, 1));
  const spot = { kind: 'outdoor', template: 'lookout' };
  edit('lots.spot', L.addLot(hamlet, t, content, fitting(hamlet, spot), spot, 1));
  edit('lots.parkCafe', L.addLot(hamlet, t, content, fitting(hamlet, cafe), { kind: 'park', template: 'cafe' }, 1));
  // moving
  const e = G.entriesOf(hamlet, t);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const from = hamlet.slots.find((s: any) => s.kind === 'house' && s.lot !== 'farm' && s.lot !== 'terrace');
  const left = e[from.index].road;
  const lived = { ...hamlet, households: [{ household: { name: 'Test', members: [], bonds: [] }, slot: from.index }] };
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const mroad = hamlet.roads.findIndex((r: any, i: number) => i !== left && r.kind !== 'trail' && spots(lived, i).some((p: any) => !('refused' in L.canPlace(lived, t, p, { slot: from.index }))));
  const mat = fitting(lived, { slot: from.index }, 0, mroad);
  value('lots.moveAt', { road: mroad, at: mat, fit: L.canPlace(lived, t, mat, { slot: from.index }) });
  edit('lots.move', L.moveLot(lived, t, from.index, mat));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  value('lots.onto', hamlet.slots.filter((s: any) => s !== from && s.kind === 'house').map((s: any) => { const v = L.moveLot(lived, t, from.index, e[s.index]); return 'refused' in v ? v.refused : 'moved'; }));
  // removal
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const homes = new Set(hamlet.slots.filter((s: any) => T.homesOn(s, { farms: true }) > 0).map((s: any) => s.index));
  edit('lots.removeHomes', L.removeLotsEdit(hamlet, homes));
  edit('lots.removeAllButOne', L.removeLotsEdit(hamlet, new Set([...homes].slice(1))));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const parks = hamlet.slots.filter((s: any) => s.kind === 'park' && s.template !== 'market');
  edit('lots.removePark', L.removeLotsEdit(hamlet, new Set([parks[0].index])));
  edit('lots.swapPark', L.swapPlace(hamlet, t, content, parks[0].index, 'grocer'));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const market = hamlet.slots.find((s: any) => s.template === 'market');
  edit('lots.removeMarket', L.removeLotsEdit(hamlet, new Set([market.index])));
  draft('lots.removeLotsHomes', L.removeLots(hamlet, homes));
  // same seed
  const large = { kind: 'house', size: 'large' };
  const at5 = fitting(hamlet, large, 5);
  edit('lots.large5', L.addLot(hamlet, t, content, at5, large, 5));
  edit('lots.large6', L.addLot(hamlet, t, content, at5, large, 6));
  // garden, house, place, civic
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const home = hamlet.slots.find((s: any) => s.kind === 'house' && s.template.startsWith('gen:') && s.lot !== 'farm' && s.lot !== 'terrace' && s.garden !== 'snug' && s.garden !== 'tight');
  edit('lots.snug', L.setGarden(hamlet, t, home.index, 'snug'));
  edit('lots.sameGarden', L.setGarden(hamlet, t, home.index, home.garden));
  const smaller = T.generatedId(home.lot, 123, 'snug');
  edit('lots.another', L.anotherHouse(hamlet, t, home.index, smaller));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const farm = hamlet.slots.find((s: any) => s.lot === 'farm');
  edit('lots.anotherFarm', L.anotherHouse(hamlet, t, farm.index, smaller));
  value('lots.publicChoices', L.publicChoices(t));
  edit('lots.bakery', L.swapPlace(hamlet, t, content, market.index, 'bakery'));
  edit('lots.lookout', L.swapPlace(hamlet, t, content, market.index, 'lookout'));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const hall = hamlet.slots.find((s: any) => L.civicOfLot(s) === 0);
  edit('lots.hallBakery', L.swapPlace(hamlet, t, content, hall.index, 'bakery'));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const school = L.CIVIC_PLACES.findIndex((c: any) => c.label === 'School');
  value('lots.hallSwaps', L.civicSwaps(hamlet, hall.index));
  edit('lots.hallSchool', L.swapCivic(hamlet, t, content, hall.index, school, 1));
  const grown = { ...hamlet, slots: [...hamlet.slots, ...Array.from({ length: 60 }, (_, k) => ({ ...home, index: hamlet.slots.length + k }))] };
  value('lots.grownSwaps', L.civicSwaps(grown, hall.index));
  edit('lots.grownSchool', L.swapCivic(grown, t, content, hall.index, school, 1));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const inn = hamlet.slots.find((s: any) => s.template === 'inn');
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const [garage, studios] = ['Garage', 'Studios'].map((label) => L.CIVIC_PLACES.findIndex((c: any) => c.label === label));
  value('lots.innSwaps', L.civicSwaps(grown, inn.index));
  edit('lots.garage', L.swapCivic(grown, t, content, inn.index, garage, 1));
  edit('lots.studios', L.swapCivic(grown, t, content, inn.index, studios, 1));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const church = L.CIVIC_PLACES.findIndex((c: any) => c.label === 'Church');
  edit('lots.church', L.swapCivic(hamlet, t, content, hall.index, church, 0));
  edit('lots.marketSchool', L.swapCivic(hamlet, t, content, market.index, school, 0));
  // a town edited so
  let town = hamlet;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const hs = town.slots.filter((s: any) => s.kind === 'house' && s.lot !== 'farm');
  town = made(edit('lots.mix1', L.removeLotsEdit(town, new Set([hs[1].index, hs[4].index]))));
  const house = { kind: 'house', size: 'small' };
  town = made(edit('lots.mix2', L.addLot(town, t, content, fitting(town, house, 21), house, 21)));
  town = made(edit('lots.mix3', L.addLot(town, t, content, fitting(town, cafe), cafe, 22)));
  const camp = { kind: 'outdoor', template: 'campfire' };
  town = made(edit('lots.mix4', L.addLot(town, t, content, fitting(town, camp), camp, 23)));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const mover = town.slots.find((s: any) => s.kind === 'house' && s.lot === 'medium').index;
  town = made(edit('lots.mix5', L.moveLot(town, t, mover, fitting(town, { slot: mover }))));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const outdoor = town.slots.find((s: any) => s.kind === 'outdoor').index;
  town = made(edit('lots.mix6', L.moveLot(town, t, outdoor, fitting(town, { slot: outdoor }))));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const country = town.roads.findIndex((r: any) => r.kind === 'country' && !r.bridge && !('refused' in L.fillStreet(town, t, content, town.roads.indexOf(r), 24)));
  town = made(edit('lots.mix7', L.fillStreet(town, t, content, country, 24)));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const mk = town.slots.find((s: any) => s.template === 'market').index;
  town = made(edit('lots.mix8', L.swapPlace(town, t, content, mk, 'grocer')));
  value('lots.mixProblems', C.editedProblems(town, t, content));
  value('lots.hamletProblems', C.editedProblems(hamlet, t, content));
});

// ---- editBuildup: a town's plan ----
part('buildup', () => {
  const town = planOf('country', 11, { town: 'town', villages: 'few', size: 'medium' });
  draft('buildup.town', town);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const centre = town.open.centre[0].poly;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const plainRoad = streetsOf(town, 0).find((i: number) => !town.roads[i].points.some(([x, z]: any) => R.inside(centre, x, z)));
  const plain = bare(town, plainRoad);
  value('buildup.plainRoad', plainRoad);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const highRoad = streetsOf(town, 0).sort((a: number, b: number) => town.roads[b].points.filter(([x, z]: any) => R.inside(centre, x, z)).length - town.roads[a].points.filter(([x, z]: any) => R.inside(centre, x, z)).length)[0];
  const high = bare(town, highRoad);
  value('buildup.highRoad', highRoad);
  for (const [mode, seed] of [['both', 7], ['both', 8], ['homes', 9], ['both', 9], ['buildings', 9], ['both', 2]] as const) edit(`buildup.plain.${mode}.${seed}`, B.buildUp(plain, t, content, { road: plainRoad, mode, seed }));
  edit('buildup.high', B.buildUp(high, t, content, { road: highRoad, mode: 'both', seed: 3 }));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const area = town.open.areas.findIndex((_: any, a: number) => a > 0 && streetsOf(town, a).length > 0);
  const vroad = streetsOf(town, area)[0];
  value('buildup.village', { area, road: vroad, areaOfRoad: B.areaOfRoad(town, vroad) });
  edit('buildup.villageUp', B.buildUp(bare(town, vroad), t, content, { road: vroad, mode: 'both', seed: 5 }));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const croad = town.roads.findIndex((_: any, i: number) => town.roads[i].kind === 'country' && !town.roads[i].bridge && B.areaOfRoad(town, i) < 0);
  edit('buildup.country', B.buildUp(town, t, content, { road: croad, mode: 'both', seed: 1 }));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const avenue = { ...town, roads: town.roads.map((r: any, i: number) => (i === croad ? { ...r, kind: 'avenue' } : r)) };
  edit('buildup.avenue', B.buildUp(avenue, t, content, { road: croad, mode: 'both', seed: 1 }));
  let d = plain;
  let refused = '';
  for (let k = 0; k < 12 && !refused; k++) {
    const e = edit(`buildup.full.${k}`, B.buildUp(d, t, content, { road: plainRoad, mode: 'both', seed: 100 + k }));
    if ('refused' in e) refused = e.refused;
    else d = e.draft;
  }
  value('buildup.on', B.buildingsOn(d, t, plainRoad));
  const c = made(edit('buildup.clear', B.clearBuildings(d, t, plainRoad)));
  edit('buildup.clearAgain', B.clearBuildings(c, t, plainRoad));
  // civic places
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const civicLot = (dd: any, a: number, civic: number) => dd.slots.findIndex((s: any) => (s.area ?? 0) === a && L.civicOfLot(s) === civic);
  const church = civicLot(town, 0, 1);
  const without = L.removeLots(town, new Set([church]));
  value('buildup.offered', B.civicOffered(without, 0));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const door = town.open.places.find((p: any) => p.plot === church);
  const near = new R.RoadIndex(without.roads).nearest(door.x, door.z, 60);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let put: any = null;
  const tries: unknown[] = [];
  for (let s = Math.floor(near.s) - 10; s <= near.s + 10 && !put; s++) {
    for (const side of [1, -1] as const) {
      const e = B.addCivic(without, t, content, { civic: 1, road: near.road, s, side, seed: 4 });
      tries.push('refused' in e ? e.refused : 'put');
      if ('draft' in e) {
        put = edit('buildup.church', e).draft;
        break;
      }
    }
  }
  value('buildup.churchTries', tries);
  edit('buildup.churchAgain', B.addCivic(put, t, content, { civic: 1, road: streetsOf(put, 0)[0], s: 40, side: 1, seed: 1 }));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const [police, bank] = ['Police station', 'Bank'].map((label) => L.CIVIC_PLACES.findIndex((cc: any) => cc.label === label));
  edit('buildup.hadBank', L.swapCivic(town, t, content, civicLot(town, 0, police), bank, 1));
  const noBank = L.removeLots(town, new Set([civicLot(town, 0, bank)]));
  edit('buildup.bank', L.swapCivic(noBank, t, content, civicLot(noBank, 0, police), bank, 1));
  value('buildup.problems', C.editedProblems(town, t, content));
  let dd = made(B.buildUp(plain, t, content, { road: plainRoad, mode: 'both', seed: 7 }));
  dd = made(edit('buildup.highUp', B.buildUp(bare(dd, highRoad), t, content, { road: highRoad, mode: 'both', seed: 7 })));
  value('buildup.problemsUp', C.editedProblems(dd, t, content));
  // A street taken up and drawn again, built along.
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let found: any = null;
  for (const road of streetsOf(town, 0)) {
    const r = town.roads[road];
    if (r.ends[0] !== 'join' || r.ends[1] !== 'join') continue;
    const e = S.removeRoad(town, t, road);
    if (!('draft' in e)) continue;
    const pts = r.points.map(([x, z]: [number, number]) => [x, z]);
    for (const points of [pts, [pts[0], pts[Math.floor(pts.length / 2)], pts[pts.length - 1]]]) {
      const drawn = S.drawStreet(e.draft, t, content, { points, kind: 'street', clear: true, fill: false, seed: 6 });
      if ('draft' in drawn) found = { road, gone: e.draft, points, drawn };
      if (found) break;
    }
    if (found) break;
  }
  value('buildup.redrawRoad', found.road);
  edit('buildup.removed', { draft: found.gone, cleared: { lots: [] } });
  edit('buildup.drawn', found.drawn);
  edit('buildup.builtAlong', B.builtAlong(found.gone, found.drawn, t, content, 'both', 6));
  edit('buildup.drawnFilled', S.drawStreet(found.gone, t, content, { points: found.points, kind: 'street', clear: true, fill: true, seed: 6 }));
});


// ---- editVillages.slow: a village placed, moved, removed ----
part('villages', () => {
  const big = planOf('country', 11, { town: 'village', villages: 'none', size: 'large' });
  draft('villages.big', big);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const sites = (d: any, swap = false) => {
    const all: { p: number[]; why: string | null }[] = [];
    for (let z = 60; z < d.depth - 60; z += 20) for (let x = 60; x < d.width - 60; x += 20) {
      const at = V.canPlaceVillage(d, t, { x, z, swap });
      all.push({ p: [x, z], why: 'refused' in at ? at.refused : null });
    }
    const mid = [d.width / 2, d.depth / 2];
    const ok = all.filter((s) => !s.why).sort((a, b) => Math.hypot(a.p[0] - mid[0], a.p[1] - mid[1]) - Math.hypot(b.p[0] - mid[0], b.p[1] - mid[1]));
    return { all, ok };
  };
  const found = sites(big);
  value('villages.sites', found.all.map((s) => s.why));
  const at = found.ok[0];
  const placed = edit('villages.placed', V.placeVillage(big, t, content, { x: at.p[0], z: at.p[1], swap: false, seed: 5 }));
  edit('villages.other', V.placeVillage(big, t, content, { x: at.p[0], z: at.p[1], swap: false, seed: 6 }));
  const a = placed.draft.open.areas.length - 1;
  const name = placed.draft.open.areas[a].name;
  const settled = job({ kind: 'edit', plan: placed.draft, ops: 1, steps: [big, placed.draft], check: false });
  draft('villages.settled', settled.draft);
  value('villages.settledRefused', settled.refused);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let shift: any = null;
  const tries: unknown[] = [];
  for (const k of [6, 8, 10, 12, 14]) {
    for (const [ux, uz] of [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [-1, 1], [1, -1], [-1, -1]]) {
      if (shift) continue;
      const [dx, dz] = [ux * k * 10, uz * k * 10];
      const c = V.canMoveVillage(placed.draft, t, a, dx, dz);
      tries.push(c);
      if (!('refused' in c)) shift = [dx, dz];
    }
  }
  value('villages.moveTries', tries);
  const moved = edit('villages.moved', V.moveVillage(placed.draft, t, a, shift[0], shift[1]));
  const ms = job({ kind: 'edit', plan: moved.draft, ops: 1, steps: [placed.draft, moved.draft], check: false });
  value('villages.movedRefused', ms.refused);
  // A home on the village's road.
  const d0 = placed.draft;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const road = d0.roads.findIndex((r: any) => r.kind === 'country' && r.name?.startsWith(`${name} `));
  const ls = R.lengths(d0.roads[road].points);
  let homeAt = -1;
  for (let s = 20; s < ls[ls.length - 1] - 20 && homeAt < 0; s += 6) {
    for (const side of [1, -1] as const) {
      const e = L.addLot(d0, t, content, { road, s, side }, { kind: 'house', size: 'medium' }, 9);
      if (!('draft' in e)) continue;
      const m = V.moveVillage(e.draft, t, a, shift[0], shift[1]);
      if ('refused' in m && m.refused === 'a lot stands there') continue;
      homeAt = s * 10 + (side > 0 ? 1 : 0);
      edit('villages.withHome', e);
      edit('villages.withHomeMoved', m);
      break;
    }
  }
  value('villages.homeAt', homeAt);
  const goes = V.villageGoes(placed.draft, t, a);
  value('villages.goes', goes);
  edit('villages.removed', V.removeVillage(placed.draft, t, a));
  edit('villages.removeMain', V.removeVillage(big, t, 0));
  edit('villages.moveMain', V.moveVillage(big, t, 0, 100, 0));
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const r0 = d0.roads.findIndex((r: any) => r.kind === 'country' && r.name?.startsWith(`${name} `));
  edit('villages.roadRemoved', S.removeRoad(d0, t, r0));
  // A generated village removed.
  const coast = planOf('coast', 5, { town: 'village', villages: 'few', size: 'large' });
  draft('villages.coast', coast);
  const goesOf = (d: any) => d.open.areas.map((_: any, i: number) => (i ? V.villageGoes(d, t, i) : null));
  value('villages.coastGoes', goesOf(coast));
  const n = coast.open.areas.length;
  let k = -1;
  for (const i of [...Array.from({ length: n - 2 }, (_, i) => i + 1), n - 1]) if (k < 0 && !('refused' in V.villageGoes(coast, t, i))) k = i;
  value('villages.coastK', k);
  edit('villages.coastRemoved', V.removeVillage(coast, t, k));
  const cs = sites(coast);
  value('villages.coastSites', cs.all.map((s) => s.why));
  const near = cs.all.find((s) => s.why?.includes(`of ${coast.open.areas[0].name}`) || s.why?.includes(`${coast.open.areas[0].name}'s`))!;
  const wet = found.all.find((s) => s.why?.includes('water'))!;
  edit('villages.nearPlaced', V.placeVillage(coast, t, content, { x: near.p[0], z: near.p[1], swap: false, seed: 1 }));
  edit('villages.wetPlaced', V.placeVillage(big, t, content, { x: wet.p[0], z: wet.p[1], swap: false, seed: 1 }));
  // Across a painted river.
  for (const [across, label] of [[30, 'river30'], [50, 'river50']] as const) {
    const options = { town: 'village', villages: 'none', size: 'large' };
    const land = job({ kind: 'land', world: 'country', seed: 11, options }).draft;
    const site = land.open.plan.site;
    const z0 = site[1] > land.depth / 2 ? site[1] - 180 : site[1] + 180;
    const was = land.open.land;
    const shaped = { ...was, h: was.h.slice(), wl: was.wl.slice(), cover: was.cover.slice(), edited: true };
    for (let j = 0; j < shaped.rows; j++) for (let i = 0; i < shaped.cols; i++) {
      if (Math.abs(j * 2 - z0 + 3 * Math.sin(i / 4)) >= across / 2) continue;
      shaped.h[j * shaped.cols + i] = Math.min(shaped.h[j * shaped.cols + i], -150);
      shaped.wl[j * shaped.cols + i] = -40;
    }
    const town = job({ kind: 'town', land: { ...land, open: { ...land.open, land: shaped } }, seed: 11, options, waterKept: false });
    const base = town.plan;
    draft(`villages.${label}.base`, base);
    const far = (z: number) => (z < z0) !== (site[1] < z0);
    let at2: number[] | null = null;
    for (let d = 140; d < base.depth && !at2; d += 20) {
      const z = site[1] < z0 ? z0 + d : z0 - d;
      if (z < 60 || z > base.depth - 60) break;
      for (let x = 100; x < base.width - 100 && !at2; x += 20) if (far(z) && !('refused' in V.canPlaceVillage(base, t, { x, z, swap: false }))) at2 = [x, z];
    }
    value(`villages.${label}.at`, at2);
    const e = edit(`villages.${label}.placed`, V.placeVillage(base, t, content, { x: at2![0], z: at2![1], swap: false, seed: 3 }));
    edit(`villages.${label}.removed`, V.removeVillage(e.draft, t, e.draft.open.areas.length - 1));
  }
  const small = planOf('country', 21, { town: 'village', villages: 'few', size: 'small' });
  value('villages.smallSites', sites(small).all.map((s) => s.why));
  for (const swap of [false, true]) edit(`villages.small.${swap}`, V.placeVillage(small, t, content, { x: small.width / 2, z: small.depth / 2, swap, seed: 2 }));
});

// ---- buildFromUses.slow: the layout, Build ----
part('build', () => {
  const cases = [
    ['country', 7, { town: 'town', villages: 'few' }],
    ['farm', 11, { town: 'town', villages: 'few' }],
    ['seaside', 3, { town: 'village', villages: 'few', hills: 'hilly' }],
  ] as const;
  for (const [world, seed, options] of cases) {
    const key = `build.${world}${seed}`;
    const land = job({ kind: 'land', world, seed, options });
    const j = { land: land.draft, seed, options, waterKept: true };
    const town = job({ kind: 'town', ...j });
    const layout = job({ kind: 'layout', ...j });
    const { proposal } = layout;
    draft(`${key}.town`, town.draft);
    draft(`${key}.plan`, proposal.plan);
    draft(`${key}.built`, proposal.built);
    value(`${key}.hash`, proposal.hash);
    draft(`${key}.layout`, layout.draft);
    value(`${key}.marks`, layout.marks);
    const untouched = job({ kind: 'build', plan: proposal.plan, proposal, seed: BU.PROPOSAL_SEED });
    draft(`${key}.untouched`, untouched.draft);
    const plan = proposal.plan;
    const a0 = plan.open.areas[0];
    const mid = [a0.x + a0.w / 2, a0.z + a0.d / 2];
    const erased = made(U.paintUses(plan, [{ x: mid[0], z: mid[1], size: 64 }], null));
    draft(`${key}.erased`, erased);
    draft(`${key}.erasedBuilt`, job({ kind: 'build', plan: erased, proposal, seed: BU.PROPOSAL_SEED }).draft);
    const shops = made(U.paintUses(plan, [{ x: mid[0], z: mid[1], size: 64 }], 'shops'));
    draft(`${key}.shopsBuilt`, job({ kind: 'build', plan: shops, proposal, seed: BU.PROPOSAL_SEED }).draft);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const along = (d: any, r: number, side: 1 | -1) => {
      const road = d.roads[r];
      const ls = R.lengths(road.points);
      const o = [];
      for (let s = 0; s <= ls[ls.length - 1]; s += 6) {
        const { p, t: tt } = R.pointAt(road.points, s, ls);
        const n = R.leftOf(tt).map((v: number) => v * side);
        o.push({ x: p[0] + n[0] * (road.width / 2 + 16), z: p[1] + n[1] * (road.width / 2 + 16), size: 32 });
      }
      return o;
    };
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    let drawn: any = null;
    for (const i of streetsOf(plan, 0)) {
      const r = plan.roads[i];
      const gone = S.removeRoad(plan, t, i);
      if (!('draft' in gone)) continue;
      const points = r.ends[0] === 'dead' ? [...r.points].reverse() : r.points;
      const e = S.drawStreet(gone.draft, t, content, { points, kind: 'street', clear: true, fill: false, seed: 6 });
      if (!('draft' in e)) continue;
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      const road = e.draft.roads.findIndex((q: any) => !gone.draft.roads.includes(q));
      let d = e.draft;
      for (const side of [1, -1] as const) d = made(U.paintUses(d, along(d, road, side), 'homes'));
      drawn = d;
      value(`${key}.drawnRoad`, i);
      break;
    }
    draft(`${key}.drawn`, drawn);
    draft(`${key}.drawnBuilt`, job({ kind: 'build', plan: drawn, proposal, seed: BU.PROPOSAL_SEED }).draft);
    let small = { ...plan, open: { ...plan.open, uses: UZ.usesEmpty(plan.open.uses.cols, plan.open.uses.rows) } };
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    for (let a = plan.open.areas.length - 1; a >= 1; a--) small = V.removeArea({ ...small, roads: small.roads.filter((r: any) => r.area !== a) }, a);
    const kinds = ['homes', 'shops', 'homes', 'green', 'public', 'rows'];
    streetsOf(plan, 0).slice(0, 3).forEach((i: number, k: number) => {
      for (const side of [1, -1] as const) {
        const e = U.paintUses(small, along(small, i, side), kinds[k * 2 + (side > 0 ? 0 : 1)]);
        if ('draft' in e) small = e.draft;
      }
    });
    draft(`${key}.small`, small);
    const sb = job({ kind: 'build', plan: small, proposal, seed: 5 });
    draft(`${key}.smallBuilt`, sb.draft);
    value(`${key}.smallBuiltMarks`, sb.marks ?? null);
    value(`${key}.summary`, P.usesSummary(plan, proposal));
    value(`${key}.summaryRaw`, P.usesSummary(plan));
    value(`${key}.summarySmall`, P.usesSummary(small));
    value(`${key}.summarySmallAnchored`, P.usesSummary(small, proposal));
    value(`${key}.laid9`, P.townSummary(BU.layOutUses(proposal, plan, t, content, 9)));
    draft(`${key}.laid23`, BU.layOutUses(proposal, plan, t, content, 23));
    value(`${key}.hatched`, Array.from(P.hatched(plan)).join(''));
    value(`${key}.stretches`, P.stretchesOf(plan));
    value(`${key}.spots`, P.greenSpots(plan));
  }
});

// ---- editSettle.slow: the settles of step 2's edits ----
part('settle', () => {
  const land = job({ kind: 'land', world: 'country', seed: 7, options: { town: 'village', villages: 'few', size: 'medium' } });
  const village = job({ kind: 'town', land: land.draft, seed: 7, options: { town: 'village', villages: 'few', size: 'medium' }, waterKept: true });
  const plan = village.plan;
  const first = job({ kind: 'edit', plan, ops: 0, check: false });
  draft('settle.first', first.draft);
  value('settle.firstMarks', first.marks);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const home = plan.slots.findIndex((s: any) => s.kind === 'house');
  const removed = made(L.removeLotsEdit(plan, new Set([home])));
  const edited = job({ kind: 'edit', plan: removed, ops: 1, steps: [plan, removed], before: first.marks, check: true });
  draft('settle.removed', edited.draft);
  value('settle.removedProblems', edited.problems);
  value('settle.removedRefused', edited.refused);
});

writeFileSync(`${OUT}/editor.json`, `${JSON.stringify(out, null, 1)}\n`);
console.log(Object.keys(out).length, 'entries');
