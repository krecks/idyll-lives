// Goldens for the Rust house port (S-01): per part of a few houses, its counts and weighted sums. Regenerate with
// `cd web && bun ../crates/client/scene/src/house/tests/golden.ts > ../crates/client/scene/src/house/tests/golden.json`.
import { HousePlanner, houseScheme } from '../../../../../../web/src/render/shared/house';
import { Geo } from '../../../../../../web/src/render/shared/geometry';

const stat = (name: string, g: any) => {
  const sum = (a: ArrayLike<number>) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * ((i % 7) + 1); return s; };
  return { name, v: g.pos.length / 3, t: g.idx.length / 3, pos: sum(g.pos), nor: sum(g.nor), uv: sum(g.uv), col: sum(g.col), cut: sum(g.cut), idx: sum(g.idx) };
};
const plan = (p: any) => ({ parts: p.parts.filter((q: any) => !p.doors.some((d: any) => d.parts.includes(q))).map((q: any) => stat(q.name, q.geo)), doors: p.doors.map((d: any) => ({ pivot: d.pivot, close: d.close, opens: d.opens, front: d.front, slide: d.slide ?? null, parts: d.parts.map((q: any) => stat(q.name, q.geo)) })), shrubs: p.shrubs, trees: p.trees, rooms: [...p.rooms.entries()], faces: [...p.surfaces.faces.keys()], floors: p.surfaces.floors.size });
const out: Record<string, unknown> = {};
/** A build case: its inputs as the Rust test reads them, and the TS's result. */
const build = (key: string, world: any, view: any, opts: any = {}, looks?: any) => {
  const p = new HousePlanner();
  if (looks) p.setLooks(looks);
  const o: any = { ...opts };
  if (o.covered === false) o.covered = () => false;
  if (o.holes) o.holes = new Set(o.holes);
  if (o.landings) o.landings = new Set(o.landings);
  out[key] = { world, view, opts, looks: looks ?? null, result: plan(p.build(world, view, o)!) };
};

// chamfers.test.ts's house.
{
  const [W, D] = [20, 16]; const [X0, Z0, X1, Z1] = [4, 4, 12, 10];
  const walls: any[] = []; const rooms = new Array(W * D).fill(0);
  const inside = (x: number, z: number) => x >= X0 && x < X1 && z >= Z0 && z < Z1;
  for (let z = 0; z < D; z++) for (let x = 0; x < W; x++) { if (inside(x, z)) rooms[z * W + x] = 1; if (inside(x, z) !== inside(x, z - 1)) walls.push({ axis: 'h', x, z }); if (inside(x, z) !== inside(x - 1, z)) walls.push({ axis: 'v', x, z }); }
  const openings = [{ axis: 'h', x: 6, z: Z0, kind: 'door' }, { axis: 'h', x: 9, z: Z0, kind: 'window' }, { axis: 'v', x: X1, z: 6, kind: 'window' }];
  const world = { width: W, depth: D, walls, openings, diagonals: [], rooms, objects: [], plots: [], households: [], sims: [], exits: [] } as any;
  build('chamfers', world, { x: 0, z: 0, w: W, d: D });
}
// wallCut.test.ts's two storeys (diagonal window and door, a door meeting a wall).
{
  const DEPTH = 12, W = 12; const walls: any[] = []; const openings: any[] = []; const diagonals: any[] = []; const rooms = new Array(W * DEPTH * 2).fill(0);
  for (let k = 0; k < 2; k++) {
    const z0 = 2 + k * DEPTH;
    const edge = (axis: string, x: number, z: number, kind?: string) => { walls.push({ axis, x, z }); if (kind) openings.push({ axis, x, z, kind }); };
    for (let x = 2; x < 8; x++) { edge('h', x, z0, x === 3 || x === 6 ? 'window' : undefined); edge('h', x, z0 + 5, x === 4 || x === 5 ? 'window' : x === 6 && k === 0 ? 'door' : undefined); }
    for (let z = z0; z < z0 + 5; z++) { edge('v', 2, z, z === z0 + 2 ? 'window' : undefined); edge('v', 8, z, z === z0 + 2 ? 'window' : undefined); if (k === 1) edge('v', 5, z, z === z0 + 3 ? 'door' : undefined); }
    if (k === 0) edge('v', 5, 2, 'door');
    for (let z = z0; z < z0 + 5; z++) for (let x = 2; x < 8; x++) rooms[z * W + x] = k === 1 && x >= 5 ? 3 : k + 1;
    diagonals.push({ axis: 'dp', x: 3, z: z0 + 3, kind: 'window', rooms: [k + 1, k + 1] }, { axis: 'dn', x: 4, z: z0 + 3, kind: 'door', rooms: [k + 1, k + 1] });
  }
  const world = { width: W, depth: DEPTH * 2, storeyDepth: DEPTH, storeys: 2, walls, openings, diagonals, rooms, objects: [], plots: [], households: [], sims: [], exits: [] } as any;
  build('wallCut0', world, { x: 0, z: 0, w: W, d: DEPTH });
  build('wallCut1', world, { x: 0, z: DEPTH, w: W, d: DEPTH }, { upper: true, covered: false });
  build('wallCutPreview', world, { x: 0, z: 0, w: W, d: DEPTH }, { preview: true });
}
// roofShapes.test.ts's plans, the lot's look and the three styles.
{
  const PLANS: Record<string, string[]> = { L: ['######', '######', '######', '###...', '###...', '###...'], courtyard: ['#######', '#######', '##...##', '##...##', '#######', '#######'], plus: ['..##..', '..##..', '######', '######', '..##..', '..##..'] };
  const ROOFS = [{ id: 'steep', label: 'Steep', shape: 'gable', pitch: 46 }, { id: 'low', label: 'Low', shape: 'hip', pitch: 20 }, { id: 'flat', label: 'Flat', shape: 'flat' }];
  const W = 16, DEPTH = 16, AT = 3;
  for (const [name, style] of [['L', undefined], ['courtyard', undefined], ['plus', undefined], ['L', 0], ['courtyard', 1], ['L', 2]] as [string, number | undefined][]) {
    const pl = (x: number, z: number) => PLANS[name][z - AT]?.[x - AT] === '#';
    const walls: any[] = []; const rooms = new Array(W * DEPTH).fill(0);
    for (let z = 0; z < DEPTH; z++) for (let x = 0; x < W; x++) { if (pl(x, z)) rooms[z * W + x] = 1; if (pl(x, z) !== pl(x, z - 1)) walls.push({ axis: 'h', x, z }); if (pl(x, z) !== pl(x - 1, z)) walls.push({ axis: 'v', x, z }); }
    const plots = [{ id: 0, name: 'Home', x: 0, z: 0, w: W, d: DEPTH, public: false, entry: null, house: [AT, AT, W - AT, DEPTH - AT], ...(style === undefined ? {} : { roof: [style, 0] }) }];
    const world = { width: W, depth: DEPTH, walls, openings: [], diagonals: [], rooms, objects: [], plots, households: [], sims: [], exits: [] } as any;
    build(`roof-${name}-${style ?? 'own'}`, world, { x: 0, z: 0, w: W, d: DEPTH }, {}, { coverings: [], floors: [], doors: [], windows: [], roofs: ROOFS as any, roofColors: [{ id: 'slate', label: 'Slate', color: '#5C626A' }] });
  }
}
// A furnished house with looks: coverings, floors, door and window styles, a double door, a wide window, a half wall, stairs.
{
  const W = 16, D = 14;
  const walls: any[] = []; const openings: any[] = []; const rooms = new Array(W * D).fill(0);
  const inside = (x: number, z: number) => x >= 2 && x < 11 && z >= 2 && z < 9;
  for (let z = 0; z < D; z++) for (let x = 0; x < W; x++) { if (inside(x, z)) rooms[z * W + x] = x < 6 ? 1 : 2; if (inside(x, z) !== inside(x, z - 1)) walls.push({ axis: 'h', x, z, faces: x === 3 ? [2, 0] : undefined }); if (inside(x, z) !== inside(x - 1, z)) walls.push({ axis: 'v', x, z }); }
  for (let z = 2; z < 9; z++) walls.push({ axis: 'v', x: 6, z, ...(z === 7 ? { form: 1 } : {}), ...(z === 4 ? { faces: [1, 3] } : {}) });
  openings.push({ axis: 'h', x: 4, z: 2, kind: 'door', style: 1 }, { axis: 'h', x: 5, z: 2, kind: 'door', style: 1 }, { axis: 'h', x: 7, z: 9, kind: 'window', style: 1 }, { axis: 'h', x: 8, z: 9, kind: 'window', style: 1 }, { axis: 'h', x: 9, z: 9, kind: 'window', style: 1 }, { axis: 'v', x: 6, z: 3, kind: 'door', style: 2 }, { axis: 'v', x: 11, z: 5, kind: 'window', sill: 120, head: 200 }, { axis: 'v', x: 2, z: 6, kind: 'door', style: 3 });
  const objects = [{ id: 1, def: 'bed', x: 7, z: 3, w: 2, d: 2, rot: 0, quality: 0, sellValue: null }, { id: 2, def: 'sofa', x: 3, z: 6, w: 2, d: 1, rot: 0, quality: 0, sellValue: null }];
  const world = { width: W, depth: D, walls, openings, diagonals: [], rooms, objects, floors: [[3, 3, 1], [4, 3, 2]], plots: [], households: [], sims: [], exits: [] } as any;
  const looks = ({
    coverings: [{ id: 'a', label: 'A', finish: 'wallpaper', color: '#AA8866' }, { id: 'b', label: 'B', finish: 'brick', color: '#884422' }, { id: 'c', label: 'C', finish: 'tile', color: '#EEEEEE' }],
    floors: [{ id: 'f', label: 'F', finish: 'parquet', color: '#AA7744' }, { id: 'g', label: 'G', finish: 'whitewash', color: '#DDDDDD' }],
    doors: [{ id: 'p', label: 'P', leaf: 'panel' }, { id: 'o', label: 'O', leaf: 'oak' }, { id: 'h', label: 'H', leaf: 'halfGlass', color: '#335577' }, { id: 'g', label: 'G', leaf: 'glass' }],
    windows: [{ id: 'c', label: 'C', panes: 'cross', sill: 0.9, head: 2.1, inset: 0.12, shutters: 'house' }, { id: 'g', label: 'G', panes: 'grid', sill: 0.6, head: 2.2, inset: 0.1, shutters: true }],
  } as any);
  build('furnished', world, { x: 0, z: 0, w: W, d: D }, { holes: [5 * W + 8], landings: [6 * W + 8] }, looks);
}
// Silhouettes: a porch (neighbour and viewed), pieces, a garage, windows and a door, two storeys.
{
  const spec = { x0: 3, z0: 5, x1: 14, z1: 14, lot: { x: 0, z: 0 }, front: [0, 1], door: 8.5, garage: { x0: 15, z0: 8, x1: 18, z1: 14 }, porches: [{ plot: 0, axis: 'h', x: 8, z: 14, out: 1 }], pieces: [{ plot: 0, kind: 'canopy', x: 1, z: 7, w: 2, d: 3, rot: 3 }, { plot: 0, kind: 'step', x: 15, z: 15, w: 2, d: 3, rot: 1 }, { plot: 0, kind: 'post', x: 16, z: 16, w: 1, d: 1, rot: 0 }] } as any;
  const openings = [{ axis: 'h', x: 8, z: 14, kind: 'door' }, { axis: 'h', x: 5, z: 14, kind: 'window' }, { axis: 'h', x: 10, z: 14, kind: 'window' }, { axis: 'v', x: 3, z: 9, kind: 'window' }, { axis: 'h', x: 6, z: 34, kind: 'window' }] as any;
  const layout = { depth: 40, storeyDepth: 20, storeys: 2 };
  const walled = (axis: string, x: number, z: number) => axis === 'v' && x === 3;
  for (const [k, sp] of [['sil-neighbour', { ...spec, storeys: 2 }], ['sil-viewed', { ...spec, dressingOnly: true, walled }], ['sil-lived', { ...spec, lived: true, cover: 0, lot: { x: 7, z: 0 } }]] as [string, any][]) {
    const p = new HousePlanner().silhouettes([sp], openings, layout);
    out[k] = { spec: { ...sp, walled: sp.walled ? [3] : undefined }, openings, layout, parts: p.parts.map((q) => stat(q.name, q.geo)), homes: p.homes.map((h) => stat('panes', h.panes)), lamps: p.lamps };
  }
}
// Far versions.
{
  const p = new HousePlanner();
  for (const x of [0, 1, 2, 3, 4, 5]) {
    const g = new Geo();
    const plot = { x, z: 10, house: [x + 3, 14, x + 12, 20], storeys: 1 + (x % 2), garage: x % 3 ? { x0: x + 13, z0: 14, x1: x + 16, z1: 19 } : null } as any;
    p.farHouse(g, plot);
    out[`far-${x}`] = { plot, geo: stat('far', g), look: p.farLook({ x, z: 10, house: [x + 3, 14, x + 12, 20] }), top: p.roofTop({ x, z: 10, house: [x + 3, 14, x + 12, 20] }) };
  }
}
console.log(JSON.stringify(out));
