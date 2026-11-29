// Writes cars.json: values of the TS client's cars code (`render/shared/cars.ts`) the Rust port is held to: the meshes
// every body, age and part is painted as (hashes of the arrays), where parked cars stand, how far doors open, garages.
// Run from web/: `bun ../crates/client/scene/tests/golden/make_cars.ts`.
import { writeFileSync } from 'node:fs';

const WEB = new URL('../../../../../web/', import.meta.url).pathname;
const cars = await import(`${WEB}src/render/shared/cars.ts`);
const { Geo } = await import(`${WEB}src/render/shared/geometry.ts`);
const { Painter } = await import(`${WEB}src/render/shared/street.ts`);

/** FNV-1a over the 32-bit words of an array (floats by their bits). */
function fnv(a: ArrayLike<number>, kind: 'f32' | 'u8' | 'idx'): number {
  const words = kind === 'f32' ? new Uint32Array(Float32Array.from(a).buffer) : Uint32Array.from(a);
  let h = 2166136261;
  for (const w of words) {
    h = Math.imul(h ^ w, 16777619) >>> 0;
  }
  return h;
}
function mesh(paint: (p: InstanceType<typeof Painter>) => void) {
  const geo = new Geo();
  paint(new Painter(geo).at(0, 0));
  const m = geo.meshData({ colors: true });
  return { v: m.positions.length / 3, i: m.indices.length, pos: fnv(m.positions, 'f32'), nor: fnv(m.normals, 'f32'), uv: fnv(m.uvs, 'f32'), idx: fnv(m.indices, 'idx'), col: fnv(m.colors!, 'u8'), alpha: m.vertexAlpha };
}

const out: Record<string, unknown> = {};
const meshes: Record<string, unknown> = {};
for (const [k, body] of cars.CARS.entries()) {
  for (const age of [0, 1, 2]) {
    for (const [apart, wheels] of [[false, true], [false, false], [true, false]] as const) {
      meshes[`car.${k}.${age}.${apart ? 'apart' : wheels ? 'wheels' : 'shut'}`] = mesh((p) => cars.paintCar(p, body, cars.CAR_PAINT[(k * 3 + age) % cars.CAR_PAINT.length], apart, wheels, age));
    }
    for (let d = 0; d < 4; d++) meshes[`door.${k}.${age}.${d}`] = mesh((p) => cars.paintDoor(p, body, cars.CAR_PAINT[(k + d) % cars.CAR_PAINT.length], d, age));
  }
  meshes[`tint.${k}`] = mesh((p) => cars.paintCar(p, body, cars.TINT_PAINT, false, false, 0));
}
meshes.wheel = mesh((p) => cars.paintWheel(p));
for (const [apart, wheels] of [[false, true], [true, false], [false, false]] as const) meshes[`taxi.${apart}.${wheels}`] = mesh((p) => cars.paintTaxi(p, apart, wheels));
for (let d = 0; d < 4; d++) meshes[`taxiDoor.${d}`] = mesh((p) => cars.paintTaxiDoor(p, d));
out.meshes = meshes;

// Door geometry and wheels.
out.doors = cars.CARS.map((b: any) => [0, 1, 2, 3].map((d) => cars.carDoor(b, d)));
out.wheels = cars.CARS.map((b: any) => [0, 1, 2, 3].map((w) => cars.wheelAt(b, w)));
out.paints = cars.CAR_PAINT.flatMap((c: string) => [0, 1, 2].map((a) => cars.carPaintColour(c, a)));

// doorSwing: a lot of cars about a car, by a little generator.
let r = 12345;
const rand = () => ((r = (r * 16807) % 2147483647) / 2147483647);
const swings: unknown[] = [];
for (let n = 0; n < 300; n++) {
  const body = Math.floor(rand() * cars.CARS.length);
  const car = { x: rand() * 4, z: rand() * 4, yaw: (rand() - 0.5) * 3, len: cars.CARS[body].len, wid: cars.CARS[body].wid };
  const others = Array.from({ length: 1 + Math.floor(rand() * 3) }, () => {
    const b = cars.CARS[Math.floor(rand() * cars.CARS.length)];
    return { x: car.x + (rand() - 0.5) * 9, z: car.z + (rand() - 0.5) * 9, yaw: car.yaw + (rand() - 0.5) * 0.5, len: b.len, wid: b.wid };
  });
  swings.push({ body, car, others, deg: [0, 1, 2, 3].map((d) => cars.doorSwing(cars.CARS[body], d, car, [car, ...others])) });
}
out.swings = swings;

// parkCar / houseCar on a lattice of plots and every facing.
const parked: unknown[] = [];
for (let i = 0; i < 120; i++) {
  const plot = { x: (i % 12) * 23.3 - 40, z: Math.floor(i / 12) * 31.7 - 20, w: 14 + (i % 5), d: 16 + (i % 7) };
  const drive = { x: plot.x + 3 + (i % 4), z: plot.z + 5, w: 3, d: 9 };
  for (const facing of [0, 1, 2, 3]) parked.push({ plot, drive, facing, car: cars.houseCar(plot, facing, drive), always: cars.houseCar(plot, facing, drive, true) });
}
out.parked = parked;
const streets = [{ x: -100, z: 100, w: 300, d: 6 }, { x: -100, z: -6, w: 300, d: 6 }, { x: 0, z: 0, w: 4, d: 80 }];
out.driveEnds = [
  { plot: { x: 0, z: 40, w: 20, d: 60 }, drive: { x: 10, z: 90, w: 3, d: 10 } },
  { plot: { x: 0, z: 0, w: 20, d: 60 }, drive: { x: 10, z: 0, w: 3, d: 10 } },
  { plot: { x: 0, z: 200, w: 20, d: 20 }, drive: { x: 10, z: 200, w: 3, d: 10 } },
].map((c) => ({ ...c, streets, end: cars.driveEnd(c.plot, c.drive, streets) }));

// Garages.
const garages: unknown[] = [];
for (let i = 0; i < 160; i++) {
  const plot = { x: (i % 10) * 25.1, z: Math.floor(i / 10) * 29.3, w: 14 + (i % 7), d: 11 + (i % 9) * 1.5 };
  const front = i % 2 === 0 ? 1 : -1;
  const side = i % 3 === 0;
  const h = { x0: plot.x + (side ? 2 : 8), z0: plot.z + 6, x1: plot.x + (side ? 10 : 15), z1: plot.z + 16 };
  const d = { x: side ? plot.x + 13 + (i % 3) : plot.x + 2 + (i % 4), z: front > 0 ? plot.z + 12 : plot.z, w: 3, d: 12 };
  const blocked = i % 4 === 0 ? [{ x: d.x + 1, z: d.z + 3, w: 2, d: 2 }] : [];
  garages.push({ plot, h, d, front, blocked, for: cars.garageFor(plot, h, d, front, blocked), at: cars.garageAt(plot, h, d, front, blocked) });
}
out.garages = garages;
out.consts = { GARAGE_DEPTH: cars.GARAGE_DEPTH, GARAGE_WIDTH: cars.GARAGE_WIDTH, DOOR_OPEN: cars.DOOR_OPEN, DOOR_OUT: cars.DOOR_OUT, DOOR_SWING_ROOM: cars.DOOR_SWING_ROOM };

// poseOnWay: the way's points (as snapshot floats) and prev/curr, frames from before `prev` to past `curr`.
const way = await import(`${WEB}src/render/shared/carWay.ts`);
const poses: unknown[] = [];
for (let n = 0; n < 60; n++) {
  const steps = 1 + Math.floor(rand() * 3);
  const pts = Array.from({ length: Math.floor(rand() * 6) }, (_, i) => [-(steps * 1.2) + i * (steps * 1.3 / 6) + rand() * 0.05, rand() * 20, rand() * 20, (rand() - 0.5) * 6]);
  const snap = Float32Array.from(pts.flat());
  const prev = { x: rand() * 20, z: rand() * 20, yaw: (rand() - 0.5) * 6 };
  const curr = { x: rand() * 20, z: rand() * 20, yaw: (rand() - 0.5) * 6 };
  const ahead = rand() < 0.5 ? 0 : rand() * 0.5;
  const rs = Array.from({ length: 12 }, (_, i) => -steps - 0.5 + (i * (steps + 1.5)) / 11);
  poses.push({ steps, pts: Array.from(snap), prev, curr, ahead, rs, out: rs.map((rr) => { const o = way.poseOnWay(prev, curr, { snap, at: 0, n: pts.length, stride: 4, fields: { t: 0, x: 1, z: 2, yaw: 3 } }, steps, rr, ahead, { x: 0, z: 0, yaw: 0 }); return [o.x, o.z, o.yaw]; }) });
}
out.poses = poses;

// carriedAlong.
const carried: unknown[] = [];
for (let n = 0; n < 100; n++) {
  const k = Math.floor(rand() * cars.CARS.length);
  const from = { x: rand() * 10, z: rand() * 10, yaw: (rand() - 0.5) * 6 };
  const to = { x: rand() * 10, z: rand() * 10, yaw: (rand() - 0.5) * 6 };
  const [x, z, yaw] = [from.x + (rand() - 0.5) * 6, from.z + (rand() - 0.5) * 6, (rand() - 0.5) * 6];
  const o = { x: 0, z: 0, yaw: 0 };
  const hit = cars.carriedAlong(cars.CARS[k], from, to, x, z, yaw, o);
  carried.push({ k, from, to, x, z, yaw, hit, out: hit ? [o.x, o.z, o.yaw] : null });
}
out.carried = carried;

writeFileSync(new URL('./cars.json', import.meta.url), JSON.stringify(out));
console.log('cars.json', JSON.stringify(out).length);
