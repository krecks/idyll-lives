// Writes residents.json: the residents' scripted lot of web/tests/residents.test.ts ('pose data, rows, props and quilts
// per frame, as recorded'), every frame's numbers instead of its hashes, for the Rust port (`characters::residents`).
// Run from web/: `bun ../crates/client/scene/tests/golden/make_residents.ts`.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const WEB = new URL('../../../../../web/', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${WEB}public${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;
const { simFields, Pose } = await import(`${WEB}src/core/snapshot.ts`);
const { compose, quatYawPitchRoll } = await import(`${WEB}src/render/shared/math.ts`);
const { Content } = await import(`${WEB}src/content/content.ts`);
const { AssetRegistry } = await import(`${WEB}src/assets/registry.ts`);
const { Characters, MAX_CHARACTERS } = await import(`${WEB}src/render/shared/characters/residents.ts`);
const { TemplateCache } = await import(`${WEB}src/render/shared/templateCache.ts`);
const { slotPlace } = await import(`${WEB}src/render/shared/objectMotion.ts`);
const content = await Content.load('http://localhost/content/base.json');
const assets = await AssetRegistry.load('http://localhost/assets/manifest.json');

interface Part { name: string; enabled: boolean; rows: Float32Array; count: number }
interface Quilt { name: string; enabled: boolean; count: number; matrices: Float32Array; ext: Float32Array; tint: Float32Array }
interface Prop { key: string; count: number; matrices: Float32Array; top: readonly [number, number, number] }
const parts: Part[] = [];
const quilts: Quilt[] = [];
const props: Prop[] = [];
const log: string[] = [];
let ring = new Float32Array(16);
let poses = new Float32Array(0);
let width = 0;
const cam = { x: 0, y: 6, z: 12 };
const view = {
  init(_set: unknown, data: Float32Array, w: number) {
    poses = data;
    width = w;
  },
  setMorphs: () => {},
  uploadPoses: () => void log.push('poses'),
  uploadPoseRows: (from: number, count: number) => void log.push(`rows ${from} ${count}`),
  createPart(body: { name: string }, part: string, shadow: boolean) {
    const p = { name: `${shadow ? 'shadow' : 'part'}:${body.name}:${part}`, enabled: true, rows: new Float32Array(0), count: 0 };
    parts.push(p);
    return p;
  },
  partEnabled: (p: Part, on: boolean) => void (p.enabled = on),
  setPartRows(p: Part, rows: Float32Array, perFrame: boolean) {
    p.rows = rows;
    p.count = rows.length / 4;
    log.push(`set ${p.name} ${p.count} ${perFrame}`);
  },
  partRows(p: Part, rows: Float32Array, count: number, change: string) {
    p.rows = rows;
    p.count = count;
    if (change === 'new') log.push(`new ${p.name} ${count}`);
  },
  quiltMaterial: (toeZ: number, footZ: number) => void log.push(`quilts ${toeZ} ${footZ}`),
  createQuilt(name: string, _g: unknown, matrices: Float32Array, ext: Float32Array, tint: Float32Array) {
    const q = { name, enabled: false, count: 0, matrices, ext, tint };
    quilts.push(q);
    return q;
  },
  quiltRows: (q: Quilt, count: number) => void (q.count = count),
  quiltEnabled: (q: Quilt, on: boolean) => void (q.enabled = on),
  createRing: (m: Float32Array) => void (ring = m),
  ringMoved: () => {},
  props: new TemplateCache<Prop | null>({ retell: () => {}, gone: () => false, hide: () => {}, dispose: () => {} }),
  async buildProp(key: string) {
    const p = { key, count: 0, matrices: new Float32Array(MAX_CHARACTERS * 16), top: key.includes('#') ? ([0, 0.95, 0.12] as const) : ([0, 0, 0] as const) };
    props.push(p);
    return p;
  },
  showProp: (p: Prop, count: number) => void (p.count = count),
  onModelFile: () => () => {},
  fileColour: async () => undefined,
  camera(out: Float32Array) {
    [out[0], out[1], out[2], out[3], out[4]] = [cam.x, cam.y, cam.z, 720, 0.8];
    return true;
  },
  onDispose: () => {},
};

const P = Pose;
interface Station { def?: string; tag?: string; pose?: number; social?: number; script?: { seconds: number; pose: number; tag?: string }[]; female?: boolean; stage?: string; held?: string; walk?: boolean; baby?: boolean; pair?: boolean }
const stations: Station[] = [
  { def: 'bedDouble', tag: 'sleep', pose: P.Lie, pair: true },
  { def: 'bed', script: [{ seconds: 3, pose: P.Stand }, { seconds: 6, pose: P.Lie, tag: 'sleep' }] },
  { def: 'crib', baby: true, female: true, script: [{ seconds: 3, pose: P.Stand, tag: 'idle' }, { seconds: 15, pose: P.Stand, tag: 'cuddle' }, { seconds: 3, pose: P.Stand, tag: 'idle' }] },
  { def: 'diningChair', script: [{ seconds: 2, pose: P.Stand }, { seconds: 8, pose: P.Sit, tag: 'eat' }] },
  { def: 'rockingHorse', tag: 'play', pose: P.Sit, stage: 'child' },
  { def: 'sofaThree', tag: 'watch', pose: P.Sit, female: true },
  { def: 'guitarAcoustic', tag: 'music', female: true },
  { def: 'shower', tag: 'shower' },
  { def: 'counter', tag: 'chop', held: 'ingredients' },
  { def: 'chaise', tag: 'relax', pose: P.Sit, female: true, stage: 'elder' },
  { def: 'bedDaybed', tag: 'relax', pose: P.Lie, female: true },
  { social: 1 },
  { social: 6 },
  { held: 'mealPlate', walk: true, female: true },
  { walk: true, stage: 'teen' },
];
const objects: any[] = [];
const actors: any[] = [];
stations.forEach((s, n) => {
  const cx = (n % 5) * 3.4 - 6.8;
  const cz = Math.floor(n / 5) * 3.4 - 3.4;
  if (s.social) {
    actors.push({ station: n, x: cx, z: cz - 0.5, yaw: 0, object: -1, partner: actors.length + 1, role: 1 });
    actors.push({ station: n, x: cx, z: cz + 0.5, yaw: Math.PI, object: -1, partner: actors.length - 1, role: 2, female: true });
  } else if (s.def) {
    const def = content.object(s.def);
    const [w, d] = def?.footprint ?? [1, 1];
    const ox = Math.round(cx - w / 2);
    const oz = Math.round(cz - d / 2);
    const id = objects.length;
    objects.push({ id, def: s.def, x: ox, z: oz, rot: 0, w, d, quality: 0, sellValue: null });
    const at = (k: number) => slotPlace(objects[id], def, k);
    const front = { frontX: ox + Math.floor((w - 1) / 2) + 0.5, frontZ: oz + d + 0.5 };
    actors.push({ station: n, ...at(0), object: id, partner: -1, role: 0, ...front, female: s.female });
    if (s.baby) actors.push({ station: n, ...at(0), object: id, partner: -1, role: 0, baby: true });
    if (s.pair) actors.push({ station: n, ...at(1), object: id, partner: -1, role: 0, female: true });
  } else actors.push({ station: n, x: cx, z: cz, yaw: 0, object: -1, partner: -1, role: 0, female: s.female });
});
const sims = actors.map((a, i) => ({
  id: i,
  name: `sim${i}`,
  household: 0,
  gender: a.female ? 'female' : 'male',
  attractedTo: [],
  appearance: {
    body: a.female ? '#C9725F' : '#5F86C9',
    skin: ['#C08A64', '#8D5A3B', '#E8C0A0', '#6B4430'][i % 4],
    hair: ['#2B2320', '#7A4A2A', '#C9A15A', '#1A1A1A'][i % 4],
    hairStyle: a.female ? 'long' : 'short',
    height: 1,
    build: 1,
    top: 'top.tee',
    bottom: a.female ? 'bottom.skirt' : 'bottom.trousers',
    shoes: 'shoes.sneakers',
    ...(i % 5 === 3 ? { beard: true } : {}),
    ...(a.baby ? { stage: 'baby' } : stations[a.station].stage ? { stage: stations[a.station].stage } : {}),
  },
  traits: [],
  perks: [],
}));
const actions = [...content.animations];
const items = content.items.map((it: { id: string }) => it.id);
const FIELDS = ['id', 'x', 'z', 'yaw', 'pose', 'moving', 'social', 'outcome', 'partner', 'anim', 'emotion', 'role', 'away', 'object', 'action', 'mood', 'held'] as const;
const RECORDED_RATES = { ticksPerSecond: 20, ticksPerMinute: 20, driveScale: 1 };
const STEP = 1 / RECORDED_RATES.ticksPerSecond;
const layout: any = {
  capacity: 6 + FIELDS.length * MAX_CHARACTERS,
  headerLen: 6,
  simStride: FIELDS.length,
  maxSims: MAX_CHARACTERS,
  ...RECORDED_RATES,
  header: { tick: 0, day: 1, minute: 2, speed: 3, simCount: 4, structureVersion: 5 },
  sim: simFields(FIELDS),
  actions,
  items,
};
function writeSnapshot(snap: Float32Array, t: number): void {
  const k = layout.sim;
  snap[layout.header.speed] = t < 14 ? 1 : t < 18 ? 3 : 1;
  snap[layout.header.simCount] = actors.length;
  actors.forEach((a, i) => {
    const s = stations[a.station];
    const o = layout.headerLen + i * layout.simStride;
    let pose = s.pose ?? P.Stand;
    let tag = s.tag ?? '';
    if (s.script) {
      let r = t % s.script.reduce((x, y) => x + y.seconds, 0);
      const step = s.script.find((x) => (r -= x.seconds) < 0)!;
      [pose, tag] = [step.pose, step.tag ?? ''];
    }
    if (a.baby) [pose, tag] = [P.Lie, ''];
    const standing = pose === P.Stand && a.object >= 0 && tag !== 'shower';
    snap[o + k.id] = i;
    snap[o + k.x] = standing ? a.frontX : a.x;
    snap[o + k.z] = standing ? a.frontZ : a.z;
    snap[o + k.yaw] = standing ? Math.PI : a.yaw;
    snap[o + k.pose] = pose;
    snap[o + k.moving] = 0;
    if (s.walk) {
      const u = (t * 0.45) % 2;
      snap[o + k.z] = a.z - 0.9 + 1.8 * (u > 1 ? 2 - u : u);
      snap[o + k.yaw] = u > 1 ? Math.PI : 0;
      snap[o + k.moving] = 1;
    }
    snap[o + k.held] = s.held ? items.indexOf(s.held) + 1 : 0;
    snap[o + k.social] = s.social ? 1 : 0;
    snap[o + k.anim] = s.social ?? 0;
    snap[o + k.outcome] = s.social && t > 8 ? 1 : 0;
    snap[o + k.partner] = a.partner;
    snap[o + k.role] = a.role;
    snap[o + k.emotion] = (Math.floor(t / 3) + i) % (content.emotions.length + 1);
    snap[o + k.away] = 0;
    snap[o + k.object] = s.script && pose === P.Stand && !tag ? -1 : a.object;
    snap[o + k.action] = s.social ? actions.indexOf('talk') : tag ? actions.indexOf(tag) : -1;
    snap[o + k.mood] = 0.3 + (i % 5) * 0.15;
  });
}

const b64 = (a: Float32Array) => Buffer.from(a.buffer, a.byteOffset, a.byteLength).toString('base64');
let now = 0;
performance.now = () => now;
const characters = new Characters(view as never, assets, content, { castsShadows: true });
await characters.init();
characters.setEmotions(content.emotions.map((e: { id: string }) => e.id));
await characters.build({ sims, objects });
characters.setTables(new Map(objects.map((o) => [o.id, { host: o.id, top: 0.75, boxes: Float32Array.of(-0.5, 0.5, 0.7, 0.76, 0.35, 1.1) }])));
const ride = new Float32Array(16);
let t = 0;
const rock = [0, 0, 0, 1] as [number, number, number, number];
characters.setRide((id: number) => {
  if (objects[id]?.def !== 'rockingHorse') return null;
  quatYawPitchRoll(0, 0.2 * Math.sin(t * 3), 0, rock);
  compose(1, 1, 1, rock, 0, 0.03, 0, ride);
  return ride;
});
characters.setSun(() => ({ x: -0.45, z: -0.35 }));
characters.setLoop(() => (t * 0.4) % 1);
characters.select(1);
const prev = new Float32Array(layout.capacity);
const curr = new Float32Array(layout.capacity);
const frame = { prev, curr, alpha: 0, steps: 1, layout, now: 0 };
const shadows = new Float32Array(MAX_CHARACTERS * 16);
const track = { times: Float32Array.from([0, 0.12, 0.3, 0.45, 0.7, 0.9]), visemes: Uint8Array.from([10, 11, 13, 1, 4]), energy: Float32Array.from([0.4, 0.8, 1, 0.6, 0.3]) };
let tick = 0;
writeSnapshot(prev, 0);
writeSnapshot(curr, STEP);
const ROWS = actors.length + 5;
const FULL = [1, 61, 299, 301, 451, 719];
const frames: unknown[] = [];
const rowsAll: number[] = [];
let lastDrawn = '';
const full: Record<number, string> = {};
log.length = 0;
for (let f = 0; f < 30 * 24; f++) {
  t = f / 30;
  while ((tick + 1) * STEP <= t) {
    tick++;
    prev.set(curr);
    writeSnapshot(curr, (tick + 1) * STEP);
  }
  frame.alpha = (t - tick * STEP) / STEP;
  frame.now = now = 1000 + t * 1000;
  [cam.x, cam.y, cam.z] = [Math.sin(t * 0.3) * (2 + t), 1.6 + t * 0.4, Math.cos(t * 0.3) * (2 + t)];
  if (f === 60) characters.setSpeech(actors.findIndex((a) => a.role === 1), track as never, now);
  if (f === 300) characters.stress(5, 0, 6);
  if (f === 450) await characters.build({ sims, objects }, 'residents');
  characters.update(frame as never, () => true, shadows);
  // Per row: the pose row's sum and sum of magnitudes, the head, the contact shadow (size, place), drawn.
  const rows: number[] = [];
  for (let i = 0; i < ROWS; i++) {
    let s = 0;
    let m = 0;
    for (let k = i * width * 4; k < (i + 1) * width * 4; k++) {
      s += poses[k];
      m += Math.abs(poses[k]);
    }
    const h = characters.heads;
    rows.push(s, m, h[i * 3], h[i * 3 + 1], h[i * 3 + 2], shadows[i * 16], shadows[i * 16 + 12], shadows[i * 16 + 13], shadows[i * 16 + 14], characters.visible[i]);
  }
  const drawn = parts.filter((p) => p.enabled && p.count).map((p) => `${p.name} ${Array.from(p.rows.subarray(0, p.count * 4)).filter((_, j) => j % 4 === 0).join(',')}`).sort();
  const sum = (a: ArrayLike<number>, n: number) => { let s = 0; for (let j = 0; j < n; j++) s += Math.abs(a[j]); return s; };
  const covered = quilts.filter((q) => q.count).map((q) => [q.name, q.count, sum(q.matrices, q.count * 16), sum(q.ext, q.count * 2), sum(q.tint, q.count * 3)]);
  const held = props.filter((p) => p.count).map((p) => [p.key, sum(p.matrices, ROWS * 16)]).sort();
  rowsAll.push(...rows);
  // (The parts drawn, only when they change.)
  const d = JSON.stringify(drawn);
  frames.push({ drawn: d === lastDrawn ? null : drawn, covered, held, ring: [ring[0], ring[2], ring[12], ring[14]], log: log.splice(0), pulled: [...characters.pulled] });
  lastDrawn = d;
  if (FULL.includes(f)) full[f] = b64(poses.subarray(0, ROWS * width * 4));
}
writeFileSync(new URL('./residents.json', import.meta.url), JSON.stringify({ width, rows: ROWS, perRow: 10, sums: b64(Float32Array.from(rowsAll)), frames, full }));
console.log('rows', ROWS, 'width', width, 'frames', frames.length);
