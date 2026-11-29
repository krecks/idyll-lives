// Goldens for the Rust nature port (S-07): what the TS landscape makes where the TS tests take no golden of their own.
// Regenerate with `cd web && nice -n 19 bun ../crates/client/scene/src/nature/tests/golden.ts`, which writes golden.json here.
import { writeFileSync } from 'node:fs';

Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
const R = '../../../../../../web/src/';
const Ns = await import(`${R}render/shared/nature.ts`);
const Gr = await import(`${R}render/shared/grass.ts`);
const Cr = await import(`${R}render/shared/countryRoads.ts`);
const Lb = await import(`${R}render/shared/landBake.ts`);
const L = await import(`${R}game/land.ts`);
const Fx = await import('../../../../../../web/tests/support/landFixtures.ts');

function digest(values: ArrayLike<number>): string {
  const bytes = new Uint8Array(Float32Array.from(values).buffer);
  let h = 0x811c9dc5;
  for (const b of bytes) h = Math.imul(h ^ b, 0x01000193) >>> 0;
  return h.toString(16);
}
const bytes = (values: ArrayLike<number>) => digest(Array.from(values));
const layout = (world: any) => new Ns.LandscapeLayout(world, (l: any, w: any, name: string) => new Cr.CountryRoads(l, w, name)) as any;

async function terrain(land: any, from: number, to: number, step: number) {
  const n = Math.floor((to - from) / step) + 1;
  const positions = new Float32Array(n * n * 3);
  for (let v = 0; v < n * n; v++) {
    positions[v * 3] = from + (v % n) * step;
    positions[v * 3 + 2] = from + Math.floor(v / n) * step;
  }
  const colors = new Float32Array(n * n * 4);
  await land.shadeTerrain(positions, colors);
  const heights: number[] = [];
  for (let v = 0; v < n * n; v++) heights.push(land.heightAt(positions[v * 3], positions[v * 3 + 2]));
  return { terrain: digest(positions), colours: digest(colors), heights: digest(heights) };
}
async function woods(land: any) {
  const w = await land.woods();
  const out: Record<string, string> = {};
  for (const [part, map] of [['near', w.near], ['far', w.far]] as const) for (const [key, list] of map as Map<string, Float32Array[]>) out[`${part}:${key}`] = `${list.length}:${digest(list.flatMap((m) => [...m]))}`;
  return { woods: out, sector: [w.sector(10, 20), w.sector(-300, 700), w.sector(900, -50)] };
}
async function lawns(land: any, world: any) {
  const ls = await land.lawns(world);
  return ls.map((l: any) => ({ key: l.key, n: l.matrices.length, m: digest(l.matrices.flatMap((m: Float32Array) => [...m])), t: digest(l.tiles), clear: !!l.clear, cell: l.cell ? l.cell(70, 300) : null }));
}
function grass(field: any) {
  return { w: field.w, d: field.d, pw: field.pw, pd: field.pd, colour: bytes(field.colour), ground: digest(field.ground), patches: bytes(field.patches), town: bytes(field.town), shade: bytes(field.shade), lawn: bytes(field.lawn), uneven: field.uneven ? bytes(field.uneven) : null };
}
async function all(world: any, land: any, from: number, to: number, step: number) {
  const out: any = { ...(await terrain(land, from, to, step)), ...(await woods(land)), lawns: await lawns(land, world) };
  out.grass = grass(await Gr.grassField(world, land, undefined, 40));
  const f = land.farmland();
  out.farmland = f ? { box: f.box, key: f.key } : null;
  out.flags = [land.watered, land.seaSheet, land.mountainous];
  out.near = land.woodsNear(80, 120, 60).length;
  return out;
}

const out: Record<string, any> = {};
// A big world as drawn (zones), with its grass field and farmland.
{
  const world = Fx.plainWorld();
  out.plain = await all(world, layout(world), -260, Fx.SIDE + 260, 8);
}
// Drawn from its land surveyed: the woods and flowers in squares.
{
  const world = Fx.plainWorld();
  const land = layout(world);
  land.setLand(Lb.bakeLand(layout(world), Fx.SIDE, Fx.SIDE));
  out.field = await all(world, land, -260, Fx.SIDE + 260, 8);
}
// A land its town follows: the surface (pads, roads, graded land) and the grass on the pads.
{
  const world = Fx.plainWorld();
  const baked = Lb.bakeLand(layout(world), Fx.SIDE, Fx.SIDE);
  // (A slope across the town: the pads stand at their own heights.)
  for (let j = 0; j < baked.rows; j++) for (let i = 0; i < baked.cols; i++) baked.h[j * baked.cols + i] += Math.round(i * 2 + j * 1.5);
  baked.seeded = 'follow';
  const follow = { ...world, meta: { ...world.meta!, land: L.encodeLand(baked) } };
  const land = layout(follow);
  out.follow = await all(follow, land, -100, Fx.SIDE + 100, 7);
  out.follow.pads = [land.padAt(205, 230), land.padAt(10, 10), land.heightAt(256, 256), land.terrainAt(206, 226)];
}
// A relief world among mountains and an island.
{
  const world = Fx.reliefWorld(140, { slope: 0.75, mountains: 140 }, 'mountain');
  out.relief = await all(world, layout(world), -260, Fx.SIDE + 260, 9);
  const island = Fx.islandWorld();
  out.island = await all(island, layout(island), -260, Fx.SIDE + 260, 9);
}
// The garden dressing and the wind.
{
  const trees: [number, number, number, number][] = Array.from({ length: 40 }, (_, k) => [3 + (k % 8) * 1.3, 2 + Math.floor(k / 8) * 1.7, 0.8 + (k % 5) * 0.1, k * 0.3]);
  out.decor = {
    trees: Ns.natureDecor('model.tree', trees),
    bushes: Ns.natureDecor('model.bush', trees.map(([x, z, s, y]) => [x + 0.5, z, s, y])),
    hedge: Ns.natureDecor('model.bush', trees.map(([x, z, s, y]) => [x * 0 + 40.5 + (z % 3), z, s, y])),
    other: Ns.natureDecor('model.rock', trees.slice(0, 3)),
  };
  out.wind = [Ns.windSwayAt(3.7, 0.8, 12, -5), Ns.windSwayAt(100, 1, 300, 20)];
  const d = { x: 0, z: 0 };
  Ns.windDirection(0.7, 1, 2.5, d);
  out.windDir = [d.x, d.z];
  out.gust = bytes(Gr.gustNoise());
  out.keys = [Ns.LandscapeLayout.key(Fx.plainWorld()), Ns.LandscapeLayout.key(Fx.reliefWorld(120, {})), Ns.LandscapeLayout.relayKey(Fx.plainWorld())];
}
writeFileSync(new URL('./golden.json', import.meta.url), JSON.stringify(out, (_k, v) => (typeof v === 'number' && !Number.isFinite(v) ? String(v) : v)));
console.log('wrote golden.json');
