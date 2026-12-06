// Goldens for build/tests.rs: the TS `BuildBuyInput` (web/src/game/buildmode.ts) on the village save's home, and
// `editFeedback` on worlds before and after commands, from the input `cargo test -p client-game --lib
// build::tests::dump -- --ignored` writes (target/tmp/g11-input.json). Run from web/:
//   bun ../crates/client/game/src/build/golden_build.ts
// Writes golden_build.json beside this file: the steps, and after each the commands sent, the store's Build fields
// and what the renderer was last given.
import { readFileSync, writeFileSync } from 'node:fs';

const noop = () => {};
Object.assign(globalThis, {
  $state: Object.assign((v: unknown) => v, { raw: (v: unknown) => v, snapshot: (v: unknown) => v }),
  $derived: Object.assign((v: unknown) => v, { by: (f: () => unknown) => f() }),
  $effect: Object.assign(noop, { root: () => noop }),
  window: { addEventListener: noop, removeEventListener: noop },
  document: { addEventListener: noop, removeEventListener: noop },
  location: { href: 'http://localhost/', search: '' },
});
const here = new URL('.', import.meta.url).pathname;
const repo = `${here}../../../../../`;
const { BuildBuyInput, editFeedback } = await import(`${repo}web/src/game/buildmode.ts`);
const { game } = await import(`${repo}web/src/ui/state.svelte.ts`);
const { Content, mergeContent } = await import(`${repo}web/src/content/content.ts`);
const { storeyRow, storeyOfRow } = await import(`${repo}web/src/core/protocol.ts`);
// (`furnishing` is a `$derived` the shim above would freeze.)
Object.defineProperty(game, 'furnishing', { get: () => game.mode === 'build' && game.buildTab === 'furnish' });

const dir = `${repo}web/public/content/`;
const baseText = readFileSync(`${dir}base.json`, 'utf8');
const includes: string[] = JSON.parse(baseText).include ?? [];
const merged = mergeContent([['base.json', baseText], ...includes.map((n): [string, string] => [n, readFileSync(`${dir}${n}`, 'utf8')])]);
const content = new (Content as unknown as new (json: string) => unknown)(JSON.stringify(merged));

const input = JSON.parse(readFileSync(`${repo}target/tmp/g11-input.json`, 'utf8'));
const world = input.world;

type V3 = [number, number, number];
/** What the step under way says the renderer sees: the pointer's ray and the arrow under it. */
let ray: { o: V3; d: V3 } | null = null;
let handle: string | null = null;
const WALL_HEIGHT = 2.8;
const shown: Record<string, unknown> = { ghost: null, edges: [], edgesValid: true, paint: null, floor: null, garage: null, porch: null, handles: null, grid: null, keepHidden: false, leftDrag: true };
const renderer = {
  setPlacementGhost: (g: unknown) => (shown.ghost = g ?? null),
  setEdgePreview: (edges: unknown[], valid: boolean) => ((shown.edges = edges), (shown.edgesValid = valid)),
  setPaintPreview: (faces: { axis: string; x: number; z: number; side: number; half: boolean }[], cover: number | null) =>
    (shown.paint = faces.length ? { faces: faces.map(({ axis, x, z, side, half }) => ({ axis, x, z, side, half })), cover } : null),
  setFloorPreview: (tiles: { x: number; z: number }[], cover: number | null) => (shown.floor = tiles.length ? { tiles: tiles.map((t) => [t.x, t.z]), cover } : null),
  setGaragePreview: (g: unknown) => (shown.garage = g ?? null),
  setPorchPreview: (p: unknown) => (shown.porch = p ?? null),
  setResizeHandles: (hs: unknown[] | null, hot?: string | null) => (shown.handles = hs ? { list: hs, hot: hot ?? null } : null),
  setBuildGrid: (g: unknown) => (shown.grid = g ?? null),
  setLeftDragCamera: (on: boolean) => (shown.leftDrag = on),
  setHeldObject: (_id: unknown, keep?: boolean) => (shown.keepHidden = !!keep),
  handleAt: () => handle,
  // (`pc/picking.ts`: the last ray against the floor in view's level, or a wall's plane.)
  pickPlane(h: number) {
    if (!ray) return null;
    const { o, d } = ray;
    const y = game.storey * WALL_HEIGHT + h;
    if (d[1] > -1e-6 || o[1] <= y) return null;
    const t = (y - o[1]) / d[1];
    return { x: o[0] + d[0] * t, z: o[2] + d[2] * t + storeyRow(world, game.storey) };
  },
  pickOnWall(axis: 'h' | 'v', line: number, row: number) {
    if (!ray) return null;
    const { o, d } = ray;
    const k = storeyOfRow(world, row);
    const D = storeyRow(world, k);
    const plane = axis === 'h' ? line - D : line;
    const across = axis === 'h' ? d[2] : d[0];
    if (Math.abs(across) < 1e-6) return null;
    const t = (plane - (axis === 'h' ? o[2] : o[0])) / across;
    if (t <= 0) return null;
    return { along: axis === 'h' ? o[0] + d[0] * t : o[2] + d[2] * t + D, y: o[1] + d[1] * t - k * WALL_HEIGHT };
  },
};

const sent: unknown[] = [];
const b = new BuildBuyInput(renderer, content, (c: unknown) => sent.push(c));
game.households = world.households;
game.plots = world.plots;
game.flats = world.flats ?? [];
game.objects = world.objects;
game.home = input.game.home;
game.funds = input.game.funds;
game.creative = input.game.creative;
game.catalog = input.game.catalog;
game.storey = 0;
b.setStructure(world);

type P = [number, number];
const down: V3 = [0, -1, 0];
/** A ray straight down onto (x, z) from 10 m up. */
const above = (x: number, z: number): { o: V3; d: V3 } => ({ o: [x, 10, z], d: down });
const chair = { def: 'diningChair', rot: 0, turn: 0, objectId: null };
// The village's home: plot 32, (606, 540) 8 × 19; the house (607, 546) to (614, 556); its kitchen and dining room
// (rooms at z 546–550), the living room behind (z 551–555); a porch over the back door (h 607 556); gardens at z
// 540–545 and 556–558. A table at (609, 548), the coffee table 3419 at (610, 553), the stairs 3414 at (613, 551).
const steps: Record<string, unknown>[] = [
  { set: { mode: 'build', buildTab: 'furnish' }, modeChanged: true },
  // Buy: a chair in the garden, then beside the dining table (it turns to face it).
  { set: { placing: chair } },
  { hover: [608.3, 542.6] },
  { click: [608.3, 542.6] },
  { hover: [609.4, 550.3] },
  { hover: [610.6, 548.4] },
  { click: [610.6, 548.4] },
  // A sofa turned, snapped to quarter tiles, then to the centimetre with Shift.
  { set: { placing: { def: 'sofaDesign', rot: 1, turn: 0, objectId: null } } },
  { hover: [609.1, 543.2] },
  { modifiers: { alt: false, shift: true } },
  { hover: [609.13, 543.27] },
  { modifiers: { alt: false, shift: false } },
  { click: [609.13, 543.27] },
  // A picture on a wall (it turns to the wall), a cabinet against the kitchen wall where something hangs.
  { set: { placing: { def: 'photoPrint', rot: 0, turn: 0, objectId: null } } },
  { hover: [608.5, 546.4] },
  { click: [608.5, 546.4] },
  { hover: [613.5, 547.5] },
  // On a top: a vase over the dining table (the ray from above), over the floor (refused), on the counter.
  { set: { placing: { def: 'vaseSmall', rot: 0, turn: 0, objectId: null } } },
  { hover: [609.5, 548.5], ray: above(609.43, 548.52) },
  { click: [609.5, 548.5], ray: above(609.43, 548.52) },
  { hover: [608.5, 553.5], ray: above(608.5, 553.5) },
  { click: [608.5, 553.5], ray: above(608.5, 553.5) },
  { hover: [612.5, 546.5], ray: above(612.5, 546.5) },
  // Outdoors only, and an arc lamp, indoors; a ceiling thing outdoors.
  { set: { placing: { def: 'bench', rot: 0, turn: 0, objectId: null } } },
  { hover: [608.5, 548.5] },
  { hover: [609.5, 541.5] },
  { set: { placing: { def: 'lampFloorArc', rot: 2, turn: 0, objectId: null } } },
  { hover: [612.4, 554.6] },
  { hover: [608.5, 549.5] },
  { set: { placing: { def: 'ceilingLight', rot: 0, turn: 0, objectId: null } } },
  { hover: [610.5, 542.5] },
  { hover: [610.5, 549.5] },
  // Picking up the coffee table by a point off its middle, moving it, putting it down; again, and Escape.
  { set: { placing: null } },
  { click: [610.7, 553.4], object: 3419 },
  { hover: [610.2, 552.6] },
  { click: [610.2, 552.6] },
  { click: [611.2, 553.6], object: 3419 },
  { hover: [611.9, 554.1] },
  { cancel: true },
  { click: [611.5, 552.5] },
  // Build: a wall dragged in the back garden, then click-then-click, a diagonal, a room.
  { set: { buildTab: 'build', buildTool: 'wall', buildLook: { cover: 0, form: 0 } }, modeChanged: true },
  { hover: [608.4, 542.1] },
  { press: [608.1, 542.1] },
  { hover: [610.2, 542.3] },
  { hover: [611.2, 542.2] },
  { release: [611.2, 542.2], moved: true },
  { press: [607.9, 541.1] },
  { release: [607.9, 541.1], moved: false },
  { hover: [607.95, 544.05] },
  { press: [607.95, 544.05] },
  { release: [607.95, 544.05], moved: false },
  { set: { buildLook: { cover: 11, form: 1 } } },
  { press: [612.0, 541.0] },
  { hover: [614.1, 543.1] },
  { release: [614.1, 543.1], moved: true },
  { set: { buildTool: 'room', buildLook: { cover: 0, form: 0 } } },
  { press: [607.0, 541.0] },
  { hover: [607.2, 544.4] },
  { hover: [610.1, 544.2] },
  { release: [610.1, 544.2], moved: true },
  // A wall over the house's own (no cost), through the porch (refused), off the lot.
  { set: { buildTool: 'wall' } },
  { press: [608.0, 546.0] },
  { hover: [611.0, 546.1] },
  { cancelDrawing: true },
  { release: [611.0, 546.1], moved: true },
  { press: [607.0, 557.0] },
  { hover: [609.0, 557.1] },
  { release: [609.0, 557.1], moved: true },
  { hover: [603.0, 542.0] },
  // Doors and windows: one into a wall, one into a wall that has none, a window by the kitchen.
  { set: { buildTool: 'door', buildLook: { door: 1 } } },
  { hover: [608.5, 546.1] },
  { click: [608.5, 546.1] },
  { hover: [606.2, 549.5] },
  { set: { buildTool: 'window', buildLook: { window: 0 } } },
  { hover: [613.2, 546.05] },
  { click: [613.2, 546.05] },
  // The kitchen window picked, made wider by its arrow, then taller.
  { press: [612.5, 546.1] },
  { release: [612.5, 546.1], moved: false },
  { hover: [612.6, 546.2], handle: 'a+' },
  { press: [612.6, 546.2], handle: 'a+', ray: { o: [614.4, 1.5, 540], d: [0, 0, 1] } },
  { hover: [614.4, 546.0], ray: { o: [614.4, 1.5, 540], d: [0, 0, 1] } },
  { release: [614.4, 546.0], moved: true },
  { press: [612.6, 546.2], handle: 'up', ray: { o: [612.5, 2.0, 540], d: [0, 0, 1] } },
  { hover: [612.6, 546.2], ray: { o: [612.5, 2.0, 540], d: [0, 0, 1] } },
  { hover: [612.6, 546.2], ray: { o: [612.5, 2.33, 540], d: [0, 0, 1] } },
  { modifiers: { alt: false, shift: true } },
  { hover: [612.6, 546.2], ray: { o: [612.5, 2.334, 540], d: [0, 0, 1] } },
  { modifiers: { alt: false, shift: false } },
  { release: [612.6, 546.2], moved: true },
  { press: [612.6, 546.2], handle: 'down', ray: { o: [612.5, 1.0, 540], d: [0, 0, 1] } },
  { abort: true },
  // Remove: a click on a door walls it up; a drag over walls tears them down.
  { set: { buildTool: 'remove' } },
  { hover: [610.5, 551.05] },
  { press: [610.5, 551.05] },
  { release: [610.5, 551.05], moved: false },
  { press: [607.0, 551.0] },
  { hover: [609.0, 551.1] },
  { release: [609.0, 551.1], moved: true },
  // Fences and a gate in the front garden.
  { set: { buildTool: 'fence', buildLook: { fence: 1 } } },
  { press: [606.2, 558.0] },
  { hover: [609.1, 558.3] },
  { release: [609.1, 558.3], moved: true },
  { set: { buildTool: 'gate' } },
  { hover: [610.5, 558.1] },
  { click: [610.5, 558.1] },
  // Paint: a drag along the kitchen's front wall, then (Shift) the dining room's every face.
  { set: { buildTool: 'paint', buildLook: { cover: 12 } } },
  { hover: [608.5, 546.3] },
  { press: [608.5, 546.3] },
  { hover: [609.5, 546.3] },
  { hover: [610.5, 546.3] },
  { release: [610.5, 546.3], moved: true },
  { modifiers: { alt: false, shift: true } },
  { hover: [607.3, 548.5] },
  { press: [607.3, 548.5] },
  { release: [607.3, 548.5], moved: false },
  { modifiers: { alt: false, shift: false } },
  { hover: [610.5, 544.5] },
  // Floor: a rectangle dragged, then (Shift) the living room.
  { set: { buildTool: 'floor', buildLook: { floor: 3 } } },
  { hover: [607.5, 547.5] },
  { press: [607.5, 547.5] },
  { hover: [609.5, 549.5] },
  { release: [609.5, 549.5], moved: true },
  { modifiers: { alt: false, shift: true } },
  { hover: [611.5, 553.5] },
  { press: [611.5, 553.5] },
  { release: [611.5, 553.5], moved: false },
  { modifiers: { alt: false, shift: false } },
  // Move room: the kitchen carried into the back garden.
  { set: { buildTool: 'move' } },
  { hover: [612.5, 548.5] },
  { press: [612.5, 548.5] },
  { hover: [612.5, 543.5] },
  { release: [612.5, 543.5], moved: true },
  // Stairs: a new staircase, then the house's own picked up.
  { set: { buildTool: 'stairs', buildLook: { stair: 1 } } },
  { click: [608.5, 541.5] },
  { hover: [608.6, 541.7] },
  { click: [608.6, 541.7] },
  { cancel: true },
  { click: [613.5, 552.5], object: 3414 },
  { hover: [612.5, 552.5] },
  { cancel: true },
  // Garage: under the pointer, turned, in the way of the house.
  { set: { buildTool: 'garage' } },
  { hover: [610.0, 542.5] },
  { rotateGarage: true },
  { hover: [609.9, 542.6] },
  { click: [609.9, 542.6] },
  { hover: [610.0, 550.0] },
  { click: [610.0, 550.0] },
  // Porch: the back door's taken down, one asked over an inside door; a step platform and a post.
  { set: { buildTool: 'porch', porchMode: 'door' } },
  { hover: [607.5, 556.1] },
  { click: [607.5, 556.1] },
  { hover: [612.5, 551.1] },
  { set: { porchMode: 'step', porchSize: [2, 2] } },
  { hover: [610.2, 558.1] },
  { click: [610.2, 558.1] },
  { rotatePorch: true },
  { hover: [610.3, 558.2] },
  { set: { porchMode: 'post' } },
  { hover: [608.5, 557.5] },
  { click: [608.5, 557.5] },
  // The eyedropper: a wall, a door, a window, a floor, a thing, nothing; Alt alone.
  { set: { buildTool: 'wall', eyedropper: true } },
  { hover: [608.5, 546.2] },
  { pick: [608.5, 546.2] },
  { hover: [609.5, 546.1] },
  { pick: [609.5, 546.1] },
  { hover: [612.5, 546.1] },
  { hover: [608.5, 548.5] },
  { pick: [608.5, 548.5] },
  { hover: [610.5, 555.5], object: 3415 },
  { pick: [610.5, 555.5], object: 3415 },
  { hover: [610.5, 541.5] },
  { set: { eyedropper: false } },
  { modifiers: { alt: true, shift: false } },
  { hover: [606.1, 547.5] },
  { modifiers: { alt: false, shift: false } },
  { set: { mode: 'live' }, modeChanged: true },
];

const build = () => ({
  buildCost: game.buildCost,
  buildValid: game.buildValid,
  buildWhy: game.buildWhy,
  buildEdges: game.buildEdges,
  paintFaces: game.paintFaces,
  floorTiles: game.floorTiles,
  buildRoom: game.buildRoom,
  buildWallUp: game.buildWallUp,
  buildStart: game.buildStart ? [game.buildStart.x, game.buildStart.z] : null,
  placeValid: game.placeValid,
  placeHint: game.placeHint,
  placeRefused: game.placeRefused,
  placing: game.placing,
  buySelection: game.buySelection,
  garageHover: game.garageHover,
  porchHover: game.porchHover,
  pickHint: game.pickHint,
  homeGarage: game.homeGarage,
  drivewayGarage: game.drivewayGarage,
  storey: game.storey,
  buildLook: game.buildLook,
  garageRot: game.garageRot,
  porchRot: game.porchRot,
});

const trace = [];
for (const step of steps) {
  ray = (step.ray as typeof ray) ?? null;
  handle = (step.handle as string) ?? null;
  const at = (k: string) => (step[k] ? { x: (step[k] as P)[0], z: (step[k] as P)[1] } : null);
  const object = (step.object as number) ?? null;
  const screen = { x: 0, y: 0 };
  let picked: unknown;
  if (step.set) {
    for (const [k, v] of Object.entries(step.set as Record<string, unknown>)) {
      if (k === 'buildLook') game.buildLook = { ...game.buildLook, ...(v as object) };
      else (game as unknown as Record<string, unknown>)[k] = v;
    }
  }
  if (step.modeChanged) b.modeChanged();
  if (step.modifiers) {
    const m = step.modifiers as { alt: boolean; shift: boolean };
    (b as unknown as { modifiers(a: boolean, s: boolean): void }).modifiers(m.alt, m.shift);
  }
  if (step.hover !== undefined) b.hover(at('hover'), object, screen);
  if (step.press) b.press(at('press'), screen);
  if (step.release) b.release(at('release'), !!step.moved);
  if (step.click) b.click(at('click'), object);
  if (step.cancel) b.cancel();
  if (step.cancelDrawing) b.cancelDrawing();
  if (step.abort) b.abortPress();
  if (step.rotateGarage) b.rotateGarage();
  if (step.rotatePorch) b.rotatePorch();
  if (step.pick) picked = b.pick(at('pick'), object) ?? null;
  // (Each step's frame: the arrows follow, as the session's frame has them.)
  b.syncHandles();
  trace.push({ step, sent: sent.splice(0), build: JSON.parse(JSON.stringify(build())), shown: JSON.parse(JSON.stringify(shown)), ...(step.pick ? { picked } : {}) });
}

// `editFeedback`: the worlds around each command the dump had the simulation carry out.
const feedback = (input.feedback ?? []).map((f: { name: string; prev: unknown; next: unknown }) => ({ name: f.name, ...editFeedback(f.prev, f.next) }));

// `bodyBox`, `bodyEdges`, `bodyCrosses` (module-private in buildmode.ts): their source taken out and run as it is.
const src = readFileSync(`${repo}web/src/game/buildmode.ts`, 'utf8');
const part = src.slice(src.indexOf('/**\n * Pairs of neighbouring tiles'), src.indexOf('export class BuildBuyInput'));
const js = new Bun.Transpiler({ loader: 'ts' }).transformSync(`${part}\nexport { bodyBox, bodyEdges, bodyCrosses };`);
writeFileSync(`${repo}target/tmp/g11-bodies.js`, js);
const { bodyBox, bodyEdges, bodyCrosses } = await import(`${repo}target/tmp/g11-bodies.js`);
const cases: [number, number, number, number, number, [number, number], [number, number]][] = [
  [3, 4, 1, 2, 1, [30, 0], [200, 90]],
  [10, 2, 2, 1, 0, [-45, 20], [180, 60]],
  [0, 0, 1, 1, 2, [50, 50], [100, 100]],
  [5, 5, 2, 3, 3, [-12, 37], [250, 140]],
];
const bodies = cases.map((c) => {
  const box = bodyBox(...c);
  const tiles = [];
  for (let tz = Math.floor(box[2] / 200) - 1; tz <= Math.floor(box[3] / 200) + 1; tz++)
    for (let tx = Math.floor(box[0] / 200) - 1; tx <= Math.floor(box[1] / 200) + 1; tx++) tiles.push([tx, tz, bodyCrosses(box, tx, tz, 'dp'), bodyCrosses(box, tx, tz, 'dn')]);
  return { args: c, box, edges: bodyEdges(...c), crosses: tiles };
});

writeFileSync(`${here}golden_build.json`, `${JSON.stringify({ trace, feedback, bodies }, null, 0)}\n`);
console.log(`${trace.length} steps, ${trace.reduce((n, t) => n + t.sent.length, 0)} commands, ${feedback.length} feedback pairs`);
