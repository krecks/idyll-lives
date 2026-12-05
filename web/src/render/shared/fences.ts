/**
 * Fences and gates the player builds (Build mode's Fence and Gate tools): one baked mesh of
 * every fence edge in its style (picket, ranch rails, slats, wrought iron, low stone wall).
 * Fences are drawn per 1 m grid edge with posts on the grid corners they share, so runs and
 * corners join up; a gate is a framed leaf in the fence's style between two stout posts, which
 * swings open for someone going through it (`Fences.gates`, `swingGate`) by moving its vertices
 * in the one mesh: no draw of its own.
 *
 * A hedge (`kind` 'hedge', the hedges a town plants round its gardens) is the street's hedge model,
 * one instance per edge (`FencePlan.hedges`), drawn with the garden's plants; a gate in it is a
 * wooden one between two posts.
 *
 * Engine-neutral: `planFences` writes the geometry and the gates' leaves, `swungGate` where a
 * leaf's vertices go as it swings; `pc/fences.ts` draws them. The street writes other lots' fences
 * into its own meshes with `writeFences`.
 */

import type { FenceStyleDef } from '../../content/content';
import type { FenceEdge } from '../../core/protocol';
import { EASE, Geo } from './geometry';
import { hash } from './cars';
import { Painter, type Inst } from './street';

type Kind = FenceStyleDef['kind'];

const FALLBACK: FenceStyleDef = { id: 'picket', label: 'Picket', kind: 'picket', color: '#F2F0EA', height: 1 };
/** Colour of iron gate leaves in stone walls. */
const IRON = '#2B2D30';
/** A gate in a hedge: weathered wood. */
const HEDGE_GATE: FenceStyleDef = { id: 'hedgeGate', label: 'Gate', kind: 'rails', color: '#7C6146', height: 1.05 };
/** The hedge model's length along its run at scale 1 (as the street plants it, `edgeRun`). */
const HEDGE_LENGTH = 1.05;

/** How far out from its post a gate leaf's hinge stands, along the fence (the leaf starts at 0.09). */
const GATE_HINGE = 0.08;

/** A gate's leaf in the fences' mesh: its vertices, and where it turns. */
export interface GateLeaf {
  axis: 'h' | 'v';
  /** The middle of its gateway, and the hinge it turns about (x, z). */
  centre: [number, number];
  hinge: [number, number];
  /** Along the fence from the hinge to the latch (unit x, z). */
  along: [number, number];
  /** Its vertices in the mesh (from `first`, as many as `rest` holds), shut: positions and normals. */
  first: number;
  rest: Float32Array;
  restNormals: Float32Array;
  /** The ground it stands on (m, `writeFences` `ground` at its middle; 0 without), and its posts (shared with a gate beside it). */
  y: number;
  posts: GatePost[];
}

/** A gate's post in the fences' mesh: its corner (x, z), the ground it stands on (m), its vertices (`count` from `first`). */
interface GatePost {
  x: number;
  z: number;
  y: number;
  first: number;
  count: number;
}

/** The fences' geometry (plain finish, by vertex colour), their gates' leaves in it, and the hedges' instances. */
export interface FencePlan {
  geo: Geo;
  gates: GateLeaf[];
  /** The hedge model's instances (`street.ts` `Inst`: x, z, length scale, height scale, yaw), one per hedge edge. */
  hedges: Inst[];
}

/**
 * Writes all fences and gates (null when there are none). `hedgeBoxes`: hedges as plain green boxes
 * too (Build mode's previews, which have no hedge model to hand). `wallAt`, `ground`: see `writeFences`.
 */
export function planFences(
  fences: readonly FenceEdge[],
  styles: readonly FenceStyleDef[],
  { hedgeBoxes = false, wallAt, ground }: { hedgeBoxes?: boolean; wallAt?: (x: number, z: number) => boolean; ground?: (x: number, z: number) => number } = {},
): FencePlan | null {
  if (!fences.length) return null;
  const p = new Painter(new Geo());
  const gates: GateLeaf[] = [];
  const hedges: Inst[] = [];
  writeFences(p, fences, styles, { gates, hedges, hedgeBoxes, wallAt, ground });
  return { geo: p.geo, gates, hedges };
}

/**
 * Writes fences and gates into `p` (posts where they meet or end, once per grid corner); `gates`
 * collects the leaves (null: they are drawn shut and not kept), `hedges` the hedge model's
 * instances (see `FencePlan.hedges`). Written in parts (the street's chunks): `postsFrom` the fences
 * round them too (a post's style is the tallest there), `postHere` the corners this part draws.
 * `wallAt`: whether a wall ends or turns at a grid corner (`wallCorners`): a fence or gate meeting a
 * wall there is fixed to it, with no post of its own standing in the wall.
 */
export function writeFences(
  p: Painter,
  fences: readonly FenceEdge[],
  styles: readonly FenceStyleDef[],
  out: {
    gates: GateLeaf[] | null;
    hedges: Inst[];
    hedgeBoxes?: boolean;
    postsFrom?: readonly FenceEdge[];
    postHere?: (x: number, z: number) => boolean;
    wallAt?: (x: number, z: number) => boolean;
    /** On a land the town follows: the ground (m) a fence stands on at a point (its lot's pad, the higher of two on their shared edge), taken at an edge's middle and at a post. None: 0. */
    ground?: (x: number, z: number) => number;
  },
): void {
  // (Its boxes chamfered as the street's are, whoever draws it: `Geo.easing`, set back after.)
  const was = p.geo.ease;
  p.geo.easing(EASE);
  writeAll(p, fences, styles, out);
  p.geo.easing(was);
}

function writeAll(p: Painter, fences: readonly FenceEdge[], styles: readonly FenceStyleDef[], out: Parameters<typeof writeFences>[3]): void {
  const ground = out.ground;
  const styleOf = (f: FenceEdge) => styles[f.style ?? 0] ?? styles[0] ?? FALLBACK;
  // Posts where fences meet or end: once per grid corner, in the tallest style there.
  const posts = new Map<string, { x: number; z: number; style: FenceStyleDef; gate: boolean }>();
  for (const f of out.postsFrom ?? fences) {
    const style = styleOf(f);
    const ends: [number, number][] = f.axis === 'h' ? [[f.x, f.z], [f.x + 1, f.z]] : [[f.x, f.z], [f.x, f.z + 1]];
    for (const [x, z] of ends) {
      const key = `${x}:${z}`;
      const had = posts.get(key);
      if (!had || (style.height ?? 1) > (had.style.height ?? 1)) posts.set(key, { x, z, style, gate: f.kind === 'gate' || !!had?.gate });
      else if (f.kind === 'gate') had.gate = true;
    }
  }
  const gateCorners = gateCornersOf(out.postsFrom ?? fences);
  for (const f of fences) {
    const style = styleOf(f);
    // Local frame: +x along the edge (0..1), +z across it.
    const y = ground ? (f.axis === 'h' ? ground(f.x + 0.5, f.z) : ground(f.x, f.z + 0.5)) : 0;
    p.at(f.x, f.z, f.axis === 'h' ? 0 : -Math.PI / 2, y);
    if (f.kind !== 'gate') {
      if (style.kind !== 'hedge') panel(p, style);
      else {
        const h = hedgeOf(f, gateCorners, out.wallAt);
        out.hedges.push(y ? [h[0], h[1], h[2], h[3], h[4], y] : h);
        if (out.hedgeBoxes) p.paint(style.color, 0.9, 0).box(0, 0, -0.38, 1, height(style), 0.38, 'ny');
      }
      continue;
    }
    const first = p.geo.pos.length / 3;
    gate(p, style.kind === 'hedge' ? HEDGE_GATE : style);
    if (!out.gates) continue;
    const [hx, , hz] = p.p(GATE_HINGE, 0, 0);
    out.gates.push({
      axis: f.axis,
      centre: f.axis === 'h' ? [f.x + 0.5, f.z] : [f.x, f.z + 0.5],
      hinge: [hx, hz],
      along: f.axis === 'h' ? [1, 0] : [0, 1],
      first,
      rest: new Float32Array(p.geo.pos.slice(first * 3)),
      restNormals: new Float32Array(p.geo.nor.slice(first * 3)),
      y,
      posts: [],
    });
  }
  // (Each gate's posts, by corner: a land stroke moves them with it, `pc/fences.ts` `regroundGates`.)
  const leavesAt = new Map<string, GateLeaf[]>();
  for (const leaf of out.gates ?? []) {
    const [cx, cz] = leaf.centre;
    for (const key of leaf.axis === 'h' ? [`${cx - 0.5}:${cz}`, `${cx + 0.5}:${cz}`] : [`${cx}:${cz - 0.5}`, `${cx}:${cz + 0.5}`]) leavesAt.set(key, [...(leavesAt.get(key) ?? []), leaf]);
  }
  // Only where a fence drawn here ends (the others' posts, the lot in view's, are theirs to draw:
  // hidden with them over the basement).
  const ends = new Set<string>();
  for (const f of fences) for (const [x, z] of f.axis === 'h' ? [[f.x, f.z], [f.x + 1, f.z]] : [[f.x, f.z], [f.x, f.z + 1]]) ends.add(`${x}:${z}`);
  for (const post of posts.values()) {
    if (!ends.has(`${post.x}:${post.z}`)) continue;
    if (out.postHere && !out.postHere(post.x, post.z)) continue;
    if ((post.style.kind === 'stone' || post.style.kind === 'hedge') && !post.gate) continue;
    // (Against a wall: the wall holds it; a post there would stand in the wall, its faces flickering in the wall's.)
    if (out.wallAt?.(post.x, post.z)) continue;
    const y = ground ? ground(post.x, post.z) : 0;
    const first = p.geo.pos.length / 3;
    p.at(post.x, post.z, 0, y);
    postAt(p, post.style.kind === 'hedge' ? HEDGE_GATE : post.style, post.gate);
    const leaves = leavesAt.get(`${post.x}:${post.z}`);
    if (!leaves) continue;
    const gatePost: GatePost = { x: post.x, z: post.z, y, first, count: p.geo.pos.length / 3 - first };
    for (const leaf of leaves) leaf.posts.push(gatePost);
  }
}

/** The hedge model's instances for the hedge-style fences among `fences` (not their gates); `wallAt` as `writeFences`'. */
export function fenceHedges(fences: readonly FenceEdge[], styles: readonly FenceStyleDef[], wallAt?: (x: number, z: number) => boolean): Inst[] {
  const gateCorners = gateCornersOf(fences);
  return fences.filter((f) => f.kind === 'fence' && (styles[f.style ?? 0] ?? styles[0])?.kind === 'hedge').map((f) => hedgeOf(f, gateCorners, wallAt));
}

/** The grid corners a gate hangs at (`x:z`): its posts. */
function gateCornersOf(fences: readonly FenceEdge[]): Set<string> {
  const corners = new Set<string>();
  for (const f of fences) {
    if (f.kind !== 'gate') continue;
    corners.add(`${f.x}:${f.z}`);
    corners.add(f.axis === 'h' ? `${f.x + 1}:${f.z}` : `${f.x}:${f.z + 1}`);
  }
  return corners;
}

/** How far short of a gate's post a hedge beside it stops (m): the post stands clear at the hedge's end. */
const HEDGE_GATE_GAP = 0.12;

/**
 * A hedge edge's stretch (`hedgeAt`), but clear of a gate's post at either end (`gateCorners`), so the
 * post isn't buried in the hedge's rounded end: moved back along its edge, `HEDGE_GATE_GAP` short of
 * the post, at its size as planted (it overlaps the next stretch a little more; the viewed lot draws a
 * hedge at one scale every way, so a shorter one would be lower too). Between two gates it is
 * shortened to fit. A wall's corner (`wallAt`) stops it the same: as planted it runs through a house's
 * corner into its room.
 */
function hedgeOf(f: FenceEdge, gateCorners: ReadonlySet<string>, wallAt?: (x: number, z: number) => boolean): Inst {
  const [x, z] = f.axis === 'h' ? [f.x + 0.5, f.z] : [f.x, f.z + 0.5];
  const plain = hedgeAt(x, z, f.axis);
  const stop = (cx: number, cz: number) => gateCorners.has(`${cx}:${cz}`) || !!wallAt?.(cx, cz);
  const atStart = stop(f.x, f.z);
  const atEnd = f.axis === 'h' ? stop(f.x + 1, f.z) : stop(f.x, f.z + 1);
  if (!atStart && !atEnd) return plain;
  // Along its edge (0 at its start corner, 1 at its end): the stretch as planted spans `-over`..`1 + over`.
  const length = plain[2] * HEDGE_LENGTH;
  let [from, scale] = [-(length - 1) / 2, plain[2]];
  if (atStart && atEnd) {
    from = HEDGE_GATE_GAP;
    scale = (1 - 2 * HEDGE_GATE_GAP) / HEDGE_LENGTH;
  } else if (atStart) from = HEDGE_GATE_GAP;
  else from = 1 - HEDGE_GATE_GAP - length;
  const mid = from + (scale * HEDGE_LENGTH) / 2 - 0.5;
  const [cx, cz] = f.axis === 'h' ? [x + mid, z] : [x, z + mid];
  return [cx, cz, scale, atStart && atEnd ? scale : plain[3], plain[4]];
}

/** The grid corners where a wall ends or turns (`x:z`), from the walls' edges: a fence meeting one there needs no post (`writeFences` `wallAt`). */
export function wallCorners(walls: readonly { axis: 'h' | 'v'; x: number; z: number }[]): Set<string> {
  const corners = new Set<string>();
  for (const w of walls) {
    corners.add(`${w.x}:${w.z}`);
    corners.add(w.axis === 'h' ? `${w.x + 1}:${w.z}` : `${w.x}:${w.z + 1}`);
  }
  return corners;
}

/**
 * One edge's stretch of clipped hedge, centred on (x, z) along its edge: a touch longer than the
 * edge (so stretches overlap and corners close), scaled evenly (the viewed lot plants it with its
 * garden's shrubs, the street with its own), turned either way by where it is.
 */
export function hedgeAt(x: number, z: number, axis: 'h' | 'v'): Inst {
  const s = (1 / HEDGE_LENGTH) * (1.04 + hash(x, z, 60) * 0.05);
  return [x, z, s, s, (axis === 'h' ? 0 : Math.PI / 2) + (hash(x, z, 62) < 0.5 ? 0 : Math.PI)];
}

const scratch = { pos: new Float32Array(0), nor: new Float32Array(0) };

/**
 * A gate's leaf `open` of the way (0 shut, 1 a quarter turn) about its hinge, its latch end
 * towards the side `towards` (+1: +z of a fence along x, +x of one along z; -1 the other): its
 * vertices' positions and normals (from `GateLeaf.first` in the mesh; scratch arrays, reused).
 */
export function swungGate(gate: GateLeaf, open: number, towards: number): { pos: Float32Array; nor: Float32Array } {
  const { rest, restNormals, hinge, along } = gate;
  // A turn of +90 degrees takes `along` to (z, -x).
  const across = gate.axis === 'h' ? [0, towards] : [towards, 0];
  const turn = (along[1] * across[0] - along[0] * across[1] >= 0 ? 1 : -1) * (Math.PI / 2) * open;
  const [c, s] = [Math.cos(turn), Math.sin(turn)];
  if (scratch.pos.length < rest.length) scratch.pos = new Float32Array(rest.length);
  if (scratch.nor.length < rest.length) scratch.nor = new Float32Array(rest.length);
  const pos = scratch.pos.subarray(0, rest.length);
  const nor = scratch.nor.subarray(0, rest.length);
  for (let i = 0; i < rest.length; i += 3) {
    const dx = rest[i] - hinge[0];
    const dz = rest[i + 2] - hinge[1];
    pos[i] = hinge[0] + dx * c + dz * s;
    pos[i + 1] = rest[i + 1];
    pos[i + 2] = hinge[1] - dx * s + dz * c;
    const [nx, nz] = [restNormals[i], restNormals[i + 2]];
    nor[i] = nx * c + nz * s;
    nor[i + 1] = restNormals[i + 1];
    nor[i + 2] = -nx * s + nz * c;
  }
  return { pos, nor };
}

const height = (s: FenceStyleDef) => s.height ?? 1;
const rough: Record<Kind, number> = { picket: 0.6, rails: 0.8, slats: 0.55, iron: 0.45, stone: 0.95, hedge: 0.9 };

/** A grid-corner post (stouter beside a gate). */
function postAt(p: Painter, s: FenceStyleDef, gate: boolean): void {
  const h = height(s) + (gate ? 0.08 : 0.04);
  const r = s.kind === 'iron' ? (gate ? 0.06 : 0.035) : s.kind === 'stone' ? 0.2 : gate ? 0.07 : 0.05;
  const colour = s.kind === 'stone' ? s.color : s.color;
  p.paint(colour, rough[s.kind], s.kind === 'iron' ? 0.4 : 0);
  p.box(-r, 0, -r, r, h, r, 'ny');
  if (s.kind === 'picket' || s.kind === 'rails') p.paint(shade(colour, 0.92), rough[s.kind], 0).box(-r - 0.015, h, -r - 0.015, r + 0.015, h + 0.035, r + 0.015, 'ny');
  if (s.kind === 'iron') p.box(-0.03, h, -0.03, 0.03, h + 0.07, 0.03, 'ny');
}

/** A panel's rails' and boards' ends, not drawn: they run from post to post, their ends in the posts (or in a wall, `wallAt`). */
const ENDS = 'nx px';

/** One metre of fence between two posts. */
function panel(p: Painter, s: FenceStyleDef): void {
  const h = height(s);
  p.paint(s.color, rough[s.kind], s.kind === 'iron' ? 0.4 : 0);
  switch (s.kind) {
    case 'picket':
      for (const y of [0.25 * h, 0.7 * h]) p.box(0, y, -0.03, 1, y + 0.06, -0.01, `ny ${ENDS}`);
      for (let x = 0.12; x < 0.95; x += 0.15) {
        for (const [z, n] of [[0.01, 1], [-0.01, -1]] as const) {
          p.poly([[x - 0.036, 0.05, z], [x + 0.036, 0.05, z], [x + 0.036, h * 0.86, z], [x, h * 0.94, z], [x - 0.036, h * 0.86, z]], [0, 0, n]);
        }
      }
      return;
    case 'rails':
      for (const y of [0.22, 0.52, 0.82]) p.box(0, y * h, -0.025, 1, y * h + 0.09, 0.025, `ny ${ENDS}`);
      return;
    case 'slats':
      for (let y = 0.06; y + 0.09 <= h; y += 0.12) p.box(0, y, -0.02, 1, y + 0.09, 0.02, ENDS);
      return;
    case 'iron':
      p.box(0, 0.1, -0.012, 1, 0.13, 0.012, ENDS);
      p.box(0, h - 0.12, -0.012, 1, h - 0.09, 0.012, ENDS);
      for (let x = 0.1; x < 0.95; x += 0.1) {
        // (Its top in its finial.)
        p.box(x - 0.01, 0.02, -0.01, x + 0.01, h - 0.02, 0.01, 'ny py');
        p.box(x - 0.02, h - 0.02, -0.02, x + 0.02, h + 0.02, 0.02, 'ny');
      }
      return;
    case 'stone':
      // A dry-stone wall, a little overlapping its neighbours so corners close, with a cap.
      p.box(-0.16, 0, -0.16, 1.16, h - 0.06, 0.16, 'ny');
      p.paint(shade(s.color, 1.12), 0.9, 0).box(-0.19, h - 0.06, -0.19, 1.19, h, 0.19, 'ny');
      return;
  }
}

/** A gate leaf: a frame with a brace, filled in the fence's style (iron in a stone wall). */
function gate(p: Painter, s: FenceStyleDef): void {
  const stone = s.kind === 'stone';
  const h = stone ? 1.0 : height(s);
  const colour = stone ? IRON : s.color;
  const [x0, x1, y0, y1] = [0.09, 0.91, 0.06, h * 0.92];
  const t = s.kind === 'iron' || stone ? 0.012 : 0.03;
  p.paint(shade(colour, 0.9), rough[stone ? 'iron' : s.kind], stone || s.kind === 'iron' ? 0.4 : 0);
  p.box(x0, y0, -t, x1, y0 + 0.07, t);
  p.box(x0, y1 - 0.07, -t, x1, y1, t);
  p.box(x0, y0, -t, x0 + 0.06, y1, t);
  p.box(x1 - 0.06, y0, -t, x1, y1, t);
  p.paint(colour, rough[stone ? 'iron' : s.kind], stone || s.kind === 'iron' ? 0.4 : 0);
  if (s.kind === 'iron' || stone) {
    for (let x = x0 + 0.12; x < x1 - 0.06; x += 0.1) p.box(x - 0.01, y0, -0.01, x + 0.01, y1, 0.01);
    return;
  }
  // Diagonal brace from the hinge foot to the latch head.
  const [bx0, by0, bx1, by1] = [x0 + 0.06, y0 + 0.07, x1 - 0.06, y1 - 0.07];
  const w = 0.04;
  // (A centimetre proud of the frame: 2 mm flickered in the rails behind it, a hair too near for the depth buffer.)
  for (const [z, n] of [[t + 0.01, 1], [-t - 0.01, -1]] as const) {
    p.poly([[bx0, by0, z], [bx0 + w, by0, z], [bx1, by1 - w, z], [bx1, by1, z], [bx1 - w, by1, z], [bx0, by0 + w, z]], [0, 0, n]);
  }
  if (s.kind === 'picket') {
    for (let x = x0 + 0.11; x < x1 - 0.06; x += 0.13) p.box(x - 0.03, y0, -0.01, x + 0.03, y1 + 0.04, 0.01);
  } else if (s.kind === 'slats') {
    for (let y = y0 + 0.1; y + 0.08 < y1 - 0.06; y += 0.12) p.box(x0 + 0.06, y, -0.015, x1 - 0.06, y + 0.08, 0.015);
  } else {
    p.box(x0, (y0 + y1) / 2 - 0.04, -t, x1, (y0 + y1) / 2 + 0.04, t);
  }
}

/** A colour lightened (>1) or darkened (<1). */
function shade(hex: string, k: number): string {
  const n = parseInt(hex.slice(1), 16);
  const c = [n >> 16, (n >> 8) & 255, n & 255].map((v) => Math.max(0, Math.min(255, Math.round(v * k))));
  return `#${c.map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}
