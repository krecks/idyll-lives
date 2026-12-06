// Goldens for G-12's director (client-game/src/director.rs), from the TS `game/director.ts`, which has no tests of its
// own: `cd web && bun ../crates/client/game/goldens/director.ts` writes director.json here.
//
// Two made-up homes (a house on a lot; a flat on the first storey of a building), residents moving in and out, talking,
// fighting, carrying a parcel in, trying out what was built, a guest arriving, story events, `show`, `stop` and
// `start`, both paces and reduced motion; `Math.random` is a Park-Miller sequence the Rust test replays. After every
// step: the shots the director asked for (with their walls) and whether it is active.
import { writeFileSync } from 'node:fs';

const OUT = new URL('.', import.meta.url).pathname;
const { Director } = await import('../../../../web/src/game/director.ts');

let seed = 1;
Math.random = () => {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
};

const layout = {
  headerLen: 4,
  simStride: 12,
  maxSims: 8,
  header: { simCount: 0 },
  sim: { id: 0, x: 1, z: 2, away: 3, social: 4, role: 5, partner: 6, object: 7, action: 8, objectDef: 9, held: 10, height: 11 },
  items: ['food', 'parcel'],
};
const socials = [
  { id: 'chat', label: 'Chat', category: 'friendly', icon: '' },
  { id: 'kiss', label: 'Kiss', category: 'romantic', icon: '' },
  { id: 'fight', label: 'Fight', category: 'mean', icon: '' },
  { id: 'insult', label: 'Insult', category: 'mean', icon: '' },
  { id: 'makeup', label: 'Make up', category: 'makeup', icon: '' },
];

/** A resident's row: where, and what they're doing. */
type Row = { x: number; z: number; away?: number; social?: number; role?: number; partner?: number; object?: number; action?: number; objectDef?: number; held?: number };
type Step = { t: number; rows?: Row[]; call?: string; arg?: unknown; pace?: 'calm' | 'lively'; still?: boolean };

function run(world: object, home: number, steps: Step[]) {
  seed = 1;
  const snap = new Float32Array(layout.headerLen + layout.maxSims * layout.simStride);
  let pace: 'calm' | 'lively' = 'calm';
  let still = false;
  let shots: unknown[] = [];
  const d = new Director({
    content: { social: (i: number) => socials[i] } as never,
    layout: layout as never,
    snapshot: () => snap,
    pace: () => pace,
    reducedMotion: () => still,
    shoot: (shot, walls) => shots.push({ shot, walls }),
  });
  d.setWorld(world as never, home);
  const out = [];
  let rows: Row[] = [];
  for (const s of steps) {
    if (s.pace) pace = s.pace;
    if (s.still !== undefined) still = s.still;
    if (s.rows) {
      rows = s.rows;
      snap.fill(0);
      snap[layout.header.simCount] = rows.length;
      rows.forEach((r, i) => {
        const o = layout.headerLen + i * layout.simStride;
        const k = layout.sim;
        snap[o + k.id] = i;
        snap[o + k.x] = r.x;
        snap[o + k.z] = r.z;
        snap[o + k.away] = r.away ?? 0;
        snap[o + k.social] = r.social ?? 0;
        snap[o + k.role] = r.role ?? 0;
        snap[o + k.partner] = r.partner ?? -1;
        snap[o + k.object] = r.object ?? -1;
        snap[o + k.action] = r.action ?? -1;
        snap[o + k.objectDef] = r.objectDef ?? -1;
        snap[o + k.held] = r.held ?? 0;
      });
    }
    let answer: unknown = null;
    switch (s.call ?? 'update') {
      case 'update':
        d.update(s.t);
        break;
      case 'start':
        d.start(s.t);
        break;
      case 'stop':
        d.stop();
        break;
      case 'show':
        answer = d.show(s.arg as never, s.t);
        break;
      case 'built':
        d.noteBuilt(s.arg as number[], s.t);
        break;
      case 'events':
        d.noteEvents(s.arg as never, s.t);
        break;
    }
    out.push({ shots, active: d.active, answer });
    shots = [];
  }
  return { world, home, steps, out };
}

const ev = (id: number, a: number, b: number, importance: number) => ({ id, tick: 0, kind: 'test', a, b, importance });

/** Frames every 250 ms from `from` to `to` with the same rows. */
function frames(from: number, to: number, rows?: Row[], every = 250): Step[] {
  const out: Step[] = [];
  for (let t = from, first = true; t <= to; t += every, first = false) out.push(first && rows ? { t, rows } : { t });
  return out;
}

// A house on lot 0 (20 x 20, its walls 2..12 x 2..10); a neighbour's lot 1; residents 0, 1 at home, 2 the neighbour's.
const house = {
  width: 64,
  depth: 64,
  plots: [
    { id: 0, name: 'Home', x: 0, z: 0, w: 20, d: 20, public: false, house: [2, 2, 12, 10] },
    { id: 1, name: 'Next door', x: 30, z: 0, w: 20, d: 20, public: false },
  ],
  households: [
    { id: 0, name: 'Us', plot: 0, player: true },
    { id: 1, name: 'Them', plot: 1, player: false },
  ],
  sims: [
    { id: 0, household: 0 },
    { id: 1, household: 0 },
    { id: 2, household: 1 },
  ],
};
const calm = (x0: number, z0: number): Row[] => [
  { x: x0, z: z0 },
  { x: 8, z: 6 },
  { x: 40, z: 5 },
];

const a: Step[] = [
  { t: 0, rows: calm(4, 4), call: 'start' },
  ...frames(100, 3000),
  // A chat (priority 25): not enough to cut in, taken once the house has been held its least.
  { t: 3100, rows: [{ x: 4, z: 4, social: 1, role: 1, partner: 1 }, { x: 5, z: 4, social: 1, role: 2, partner: 0 }, { x: 40, z: 5 }] },
  ...frames(3200, 14000),
  // A fight (70) cuts in.
  { t: 14100, rows: [{ x: 4, z: 4, social: 3, role: 1, partner: 1 }, { x: 6, z: 7, social: 3, role: 2, partner: 0, }, { x: 40, z: 5 }] },
  ...frames(14200, 20000),
  // They part: the shot's people are no longer a moment; after its least the next or the house.
  { t: 20100, rows: calm(4, 4) },
  ...frames(20200, 30000),
  // The neighbour walks in: a guest (45), once.
  { t: 30100, rows: [{ x: 4, z: 4 }, { x: 8, z: 6 }, { x: 15, z: 15 }] },
  ...frames(30200, 36000),
  { t: 36000, call: 'built', arg: [7, 8] },
  // Resident 1 tries out the new thing 7 (50).
  { t: 36100, rows: [{ x: 4, z: 4 }, { x: 8, z: 6, object: 7, action: 2 }, { x: 15, z: 15 }] },
  ...frames(36200, 50000),
  // Story events: one notable (40), one big (100), one about someone away; and one too small to count.
  { t: 50000, rows: [{ x: 4, z: 4 }, { x: 8, z: 6 }, { x: 40, z: 5 }] },
  { t: 50000, call: 'events', arg: [ev(1, 0, 1, 1), ev(2, 1, 1, 2), ev(3, 2, 2, 2), ev(4, 0, 0, 0)] },
  ...frames(50100, 62000),
  // Carrying a parcel in (45), then putting it together (an objectDef, no object yet).
  { t: 62100, rows: [{ x: 3, z: 3, held: 2 }, { x: 8, z: 6 }, { x: 40, z: 5 }] },
  ...frames(62200, 70000),
  { t: 70100, rows: [{ x: 3, z: 3, objectDef: 4, action: 1 }, { x: 8, z: 6 }, { x: 40, z: 5 }] },
  ...frames(70200, 80000),
  // Away at work: nobody at home; the ambient shots go round (house, near someone, house, outside).
  { t: 80100, rows: [{ x: 4, z: 4, away: 1 }, { x: 8, z: 6 }, { x: 40, z: 5 }] },
  ...frames(80200, 180000, undefined, 500),
  // Shown on request: an event of the two at home, and one of someone away.
  { t: 180100, rows: calm(4, 4), call: 'show', arg: ev(9, 0, 1, 1) },
  { t: 180200, call: 'show', arg: ev(10, 2, 2, 1) },
  ...frames(180300, 186000),
  { t: 186100, call: 'stop' },
  { t: 186200 },
  // Lively, reduced motion: a kiss (60) from the start.
  { t: 190000, pace: 'lively', still: true, rows: [{ x: 4, z: 4, social: 2, role: 1, partner: 1 }, { x: 4, z: 6, social: 2, role: 2, partner: 0 }, { x: 40, z: 5 }], call: 'start' },
  ...frames(190100, 215000),
  { t: 215100, still: false, rows: [{ x: 4, z: 4, social: 5, role: 1, partner: 1 }, { x: 4, z: 6, social: 5, role: 2, partner: 0 }, { x: 40, z: 5 }] },
  ...frames(215200, 240000),
  // An insult (55), an old new thing forgotten after ten minutes.
  { t: 240100, rows: [{ x: 4, z: 4, social: 4, role: 1, partner: 1 }, { x: 4, z: 6, social: 4, role: 2, partner: 0 }, { x: 40, z: 5 }] },
  ...frames(240200, 250000),
  { t: 700000, rows: [{ x: 4, z: 4 }, { x: 8, z: 6, object: 8, action: 2 }, { x: 40, z: 5 }] },
  ...frames(700100, 720000),
];

// A flat (plot 2) on the first storey of the building on lot 1; storey rows 64 deep, the lot's rows 0..20 on each.
const flats = {
  width: 64,
  depth: 128,
  storeys: 2,
  storeyDepth: 64,
  plots: [
    { id: 0, name: 'House', x: 0, z: 0, w: 20, d: 20, public: false },
    { id: 1, name: 'Flats', x: 30, z: 0, w: 20, d: 20, public: false, house: [31, 1, 49, 19] },
  ],
  flats: [{ id: 2, of: 1, storey: 1, x: 32, z: 2, w: 8, d: 8, name: 'Flat 1', door: [36, 2] }],
  households: [
    { id: 0, name: 'Us', plot: 2, player: true },
    { id: 1, name: 'Below', plot: 1, player: false },
  ],
  sims: [
    { id: 0, household: 0 },
    { id: 1, household: 0 },
    { id: 2, household: 1 },
  ],
};
const b: Step[] = [
  // Upstairs (rows 64 + ...): at home; resident 2 downstairs in the same place is not.
  { t: 0, rows: [{ x: 34, z: 68, social: 1, role: 1, partner: 1 }, { x: 36, z: 70, social: 1, role: 2, partner: 0 }, { x: 34, z: 4 }], call: 'start' },
  ...frames(100, 20000),
  { t: 20100, rows: [{ x: 34, z: 68 }, { x: 36, z: 70 }, { x: 34, z: 68 }] },
  ...frames(20200, 60000, undefined, 500),
  { t: 60100, rows: [{ x: 34, z: 4 }, { x: 36, z: 6 }, { x: 34, z: 68 }] },
  ...frames(60200, 120000, undefined, 500),
];

writeFileSync(`${OUT}director.json`, JSON.stringify({ layout, socials, runs: [run(house, 0, a), run(flats, 2, b)] }));
console.log('director.json written');
