// Goldens for D-02's `__sims`, `__cars`, `__lights` (client/app/src/hooks/live.rs), from the TS `debug/sims.ts` and the
// two closures of `game/session.ts` (copied here, they are not exported): `cd web && bun ../crates/client/app/goldens/live.ts`
// writes live.json beside it: a hand-made layout, a snapshot (3 residents, 3 cars one a taxi, 4 signal heads) the
// shipped content names things in, and what the TS gives for it.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const OUT = new URL('.', import.meta.url).pathname;
const PUBLIC = new URL('../../../../web/public', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;
const { liveSims } = await import('../../../../web/src/debug/sims.ts');
const { Content } = await import('../../../../web/src/content/content.ts');
const content = await Content.load('http://localhost/content/base.json');

const sim = { id: 0, x: 1, z: 2, yaw: 3, pose: 4, moving: 5, away: 6, partner: 7, object: 8, action: 9, objectDef: 10, interaction: 11, held: 12, recipe: 13, height: 14, ride: 15, parkX: 16, parkZ: 17, parkYaw: 18 };
const layout = {
  headerLen: 8, simStride: 20, maxSims: 8,
  header: { tick: 0, day: 1, minute: 2, speed: 3, simCount: 4, structureVersion: 5, carCount: 6, lightCount: 7 },
  carBase: 8 + 3 * 20, carStride: 6, car: { shown: 0, x: 1, z: 2, yaw: 3, kind: 4, kinds: { household: 0, taxi: 1 } },
  lightBase: 8 + 3 * 20 + 3 * 6, lightStride: 5, maxLights: 8, light: { shown: 0, x: 1, z: 2, yaw: 3, state: 4, states: { red: 0, amber: 1, green: 2, walk: 3 } },
  sim, actions: ['idle', 'eat', 'sleep'], items: ['a', 'b'], recipes: ['r1'],
};
const snap = new Float32Array(8 + 3 * 20 + 3 * 6 + 4 * 5);
snap[4] = 3; snap[6] = 3; snap[7] = 4;
const row = (i: number, v: Record<string, number>) => { for (const [k, n] of Object.entries(v)) snap[8 + i * 20 + (sim as Record<string, number>)[k]] = n; };
const defs = content.objectList;
row(0, { id: 10, x: 3.5, z: 4.25, yaw: 1.5, pose: 1, moving: 0, away: 0, partner: -1, object: 7, action: 1, objectDef: 2, interaction: 0, held: 1, recipe: 1, height: 1, ride: -1 });
row(1, { id: 11, x: 9, z: 1, yaw: -1, pose: 0, moving: 1, away: 1, partner: 10, object: -1, action: -1, objectDef: -1, interaction: -1, held: 0, recipe: 0, height: 0, ride: 5 });
row(2, { id: 12, x: 2, z: 2, yaw: 0, pose: 2, moving: 0, away: 0, partner: -1, object: 3, action: -1, objectDef: 4, interaction: 1, held: 2, recipe: 0, height: 0.5, ride: -4, parkX: 7, parkZ: 8, parkYaw: 0.25 });
const car = (k: number, v: number[]) => v.forEach((n, i) => (snap[layout.carBase + k * 6 + i] = n));
car(0, [1, 5, 6, 0.5, 0]); car(1, [0, -2, 3, 1, 1]); car(2, [2, 10, 11, 2, 0]);
const light = (k: number, v: number[]) => v.forEach((n, i) => (snap[layout.lightBase + k * 5 + i] = n));
light(0, [1, 1, 2, 3, 0]); light(1, [1, 4, 5, 6, 1]); light(2, [0, 7, 8, 9, 2]); light(3, [1, 1, 1, 1, 3]);

const views = [
  { id: 10, name: 'Ann', household: 1, plot: 2, detail: true, needs: content.needs.map((_, j) => j / 10), actions: [{ label: 'Eating' }, { label: 'Sleep' }, { label: 'Wash' }] },
  { id: 11, name: 'Bob', household: 1, plot: null, detail: false, needs: [], actions: [] },
];
// (The two closures of session.ts, as written there.)
const l = layout as never as Parameters<typeof liveSims>[1];
const kindOf = (k: number) => (snap[layout.carBase + k * 6 + layout.car.kind] === layout.car.kinds.taxi ? 1 : 0);
const cars = Array.from({ length: snap[layout.header.carCount] | 0 }, (_, k) => {
  const o = layout.carBase + k * layout.carStride;
  return { car: k, x: snap[o + layout.car.x], z: snap[o + layout.car.z], yaw: snap[o + layout.car.yaw], shown: snap[o + layout.car.shown], kind: kindOf(k) };
});
const names = Object.fromEntries(Object.entries(layout.light.states).map(([k, v]) => [v, k]));
const lights = Array.from({ length: snap[layout.header.lightCount] | 0 }, (_, k) => {
  const o = layout.lightBase + k * layout.lightStride;
  return { head: k, x: snap[o + layout.light.x], z: snap[o + layout.light.z], yaw: snap[o + layout.light.yaw], shown: snap[o + layout.light.shown], state: names[snap[o + layout.light.state]] ?? 'red' };
});
const sims = liveSims(snap, l, content, views as never);
writeFileSync(OUT + 'live.json', JSON.stringify({ layout, snap: [...snap], views, sims, cars, lights, defs: [2, 4, 3].map((i) => defs[i].id) }, null, 1));
console.log('sims', sims.length, 'cars', cars.length, 'lights', lights.length);
