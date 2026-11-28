#!/usr/bin/env bun
/**
 * Takes a scene's real mesh set out of the TS client, for the Rust client's GPU-driven core to be measured on
 * (RUST-PLAN.md R-02; `rs-gpu.mjs` measures): every mesh instance of the PlayCanvas scene with its vertices,
 * indices, copies and flags, and the cameras of the bench's poses, in game space, as one binary file
 * (`crates/client/render/src/gpu/measure.rs` reads it; the layout is `write` below).
 *
 *   bun tools/bench/rs-gpu-capture.mjs [--scene village] [--quality medium] [--port 5394] [--out bench-results/rs-gpu/village.meshset]
 *       [--poses wide:cam=wide&hour=13&at=0,orbit:cam=orbit&hour=13&at=0]
 *
 * The static meshes have let their CPU copies go, so the page's `GPUQueue.writeBuffer` is wrapped before it loads
 * and keeps what every vertex and index buffer was given. Needs the dev server (the engine's module is imported by
 * path from the page) and Playwright like render.mjs (`PLAYWRIGHT`).
 */

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { benchContext, devServer, launch, openBench, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const scene = flag('scene', 'village');
const quality = flag('quality', 'medium');
const out = flag('out', join(ROOT, 'bench-results/rs-gpu', `${scene}.meshset`));
/** The poses whose cameras are kept, the scene taken at the last (`--poses name:query,…`, the bench's URL flags). */
const POSES = flag('poses', 'wide:cam=wide&hour=13&at=0,orbit:cam=orbit&hour=13&at=0')
  .split(',')
  .map((p) => [p.slice(0, p.indexOf(':')), p.slice(p.indexOf(':') + 1)]);

/** In the page, before its scripts: keeps what every vertex and index buffer is given. */
function keepBuffers() {
  const kept = (window.__kept = new Map());
  const write = GPUQueue.prototype.writeBuffer;
  GPUQueue.prototype.writeBuffer = function (buffer, offset, data, dataOffset = 0, size) {
    if (buffer.usage & (GPUBufferUsage.VERTEX | GPUBufferUsage.INDEX)) {
      let copy = kept.get(buffer);
      if (!copy) kept.set(buffer, (copy = new Uint8Array(buffer.size)));
      // (`dataOffset` and `size` are in elements of a typed array, in bytes of an ArrayBuffer.)
      const bytes = ArrayBuffer.isView(data) ? data.BYTES_PER_ELEMENT : 1;
      const from = (ArrayBuffer.isView(data) ? data.byteOffset : 0) + dataOffset * bytes;
      const length = size === undefined ? data.byteLength - dataOffset * bytes : size * bytes;
      copy.set(new Uint8Array(ArrayBuffer.isView(data) ? data.buffer : data, from, length), offset);
    }
    return write.call(this, buffer, offset, data, dataOffset, size);
  };
}

/** In the page: the camera of the pose it shows, in game space. */
async function camera() {
  const pc = await import('/src/render/pc/engine.ts');
  const app = pc.getApplication();
  const cam = app.scene.layers.getLayerById(pc.LAYERID_WORLD).cameras.find((c) => c.enabled && !c.renderTarget) ?? app.root.findComponent('camera');
  const e = cam.entity;
  const p = e.getPosition();
  const f = e.forward;
  const u = e.up;
  // (PlayCanvas space is game space mirrored in z.)
  return [p.x, p.y, -p.z, f.x, f.y, -f.z, u.x, u.y, -u.z, (cam.fov * Math.PI) / 180, cam.aspectRatio, cam.nearClip, cam.farClip, 0, 0, 0];
}

/** In the page: the scene's mesh instances, as transferable arrays and a summary. */
async function take() {
  const pc = await import('/src/render/pc/engine.ts');
  const app = pc.getApplication();
  const kept = window.__kept;
  const world = app.scene.layers.getLayerById(pc.LAYERID_WORLD);
  const cam = world.cameras.find((c) => c.enabled && !c.renderTarget) ?? app.root.findComponent('camera');

  // Every mesh instance of every layer, with whether the main camera draws its layer.
  const seen = new Map();
  for (const layer of app.scene.layers.layerList) {
    const drawn = cam.layers.includes(layer.id);
    for (const mi of [...layer.meshInstances, ...layer.shadowCasters]) {
      const was = seen.get(mi);
      if (was) was.drawn ||= drawn && layer.meshInstances.includes(mi);
      else seen.set(mi, { drawn: drawn && layer.meshInstances.includes(mi), layer: layer.name });
    }
  }

  const SIZE = [1, 1, 2, 2, 4, 4, 4, 2];
  const NORM = [127, 255, 32767, 65535, 2147483647, 4294967295, 1, 1];
  /** A reader of component `c` of vertex `i` of an element, as a float. */
  const reader = (view, el) => {
    // (An element has its own stride: the format's when interleaved, its size when each stream follows the last.)
    const stride = el.stride;
    const get = [view.getInt8, view.getUint8, view.getInt16, view.getUint16, view.getInt32, view.getUint32, view.getFloat32, view.getFloat16][el.dataType].bind(view);
    const scale = el.normalize ? 1 / NORM[el.dataType] : 1;
    const size = SIZE[el.dataType];
    return (i, c) => (c < el.numComponents ? get(i * stride + el.offset + c * size, true) * scale : c === 3 ? 1 : 0);
  };

  const meshes = new Map();
  const meshRows = [];
  const vertexParts = [];
  const indexParts = [];
  let vertexCount = 0;
  let indexCount = 0;
  const skipped = {};
  const skip = (why, mi) => {
    const s = (skipped[why] ??= { draws: 0, names: new Set() });
    s.draws++;
    if (s.names.size < 12) s.names.add(mi.node?.name ?? '?');
  };

  /**
   * The mesh's row (made on first use), or null when it cannot be taken. `turned`: its triangles the other way
   * round (PlayCanvas turns the front face of a draw whose node is not mirrored like the world's root is, or whose
   * faces are flipped: here every mesh is wound alike, so one front face does for all).
   */
  const meshOf = (mesh, turned) => {
    const rows = meshes.get(mesh) ?? meshes.set(mesh, [undefined, undefined]).get(mesh);
    if (rows[+turned] === undefined) rows[+turned] = takeMesh(mesh, turned);
    return rows[+turned];
  };
  const takeMesh = (mesh, turned) => {
    let row = null;
    const vb = mesh.vertexBuffer;
    const prim = mesh.primitive[0];
    const data = vb && (kept.get(vb.impl.buffer) ?? (vb.storage?.byteLength ? new Uint8Array(vb.storage) : null));
    const position = vb?.format.elements.find((e) => e.name === pc.SEMANTIC_POSITION);
    if (data && position && prim.type === pc.PRIMITIVE_TRIANGLES && prim.count >= 3) {
      const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
      const el = (name) => vb.format.elements.find((e) => e.name === name);
      const pos = reader(view, position);
      const nrm = el(pc.SEMANTIC_NORMAL) && reader(view, el(pc.SEMANTIC_NORMAL));
      const col = el(pc.SEMANTIC_COLOR) && reader(view, el(pc.SEMANTIC_COLOR));
      const uv = el(pc.SEMANTIC_TEXCOORD0) && reader(view, el(pc.SEMANTIC_TEXCOORD0));
      // The indices this primitive uses, and the vertices they reach: only those are kept.
      let indices;
      const ib = mesh.indexBuffer[0];
      if (prim.indexed && ib) {
        const bytes = kept.get(ib.impl.buffer) ?? (ib.storage?.byteLength ? new Uint8Array(ib.storage) : null);
        if (!bytes) return null;
        const wide = ib.format === pc.INDEXFORMAT_UINT32;
        const all = wide ? new Uint32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength >> 2) : ib.format === pc.INDEXFORMAT_UINT16 ? new Uint16Array(bytes.buffer, bytes.byteOffset, bytes.byteLength >> 1) : bytes;
        indices = Uint32Array.from(all.subarray(prim.base, prim.base + prim.count), (i) => i + (prim.baseVertex ?? 0));
      } else {
        indices = Uint32Array.from({ length: prim.count }, (_, i) => prim.base + i);
      }
      let lo = Infinity;
      let hi = 0;
      for (const i of indices) {
        if (i < lo) lo = i;
        if (i > hi) hi = i;
      }
      if (hi < vb.numVertices && vb.format.elements.every((e) => e.offset + hi * e.stride + e.size <= data.byteLength)) {
        const n = hi - lo + 1;
        // The static format (RUST-PLAN.md 2.2): position f32×3, normal snorm16×3 + slot u16, colour unorm8×4, uv f32×2.
        const bytes = new ArrayBuffer(n * 32);
        const o = new DataView(bytes);
        for (let k = 0; k < n; k++) {
          const i = lo + k;
          const at = k * 32;
          for (let c = 0; c < 3; c++) o.setFloat32(at + c * 4, pos(i, c), true);
          for (let c = 0; c < 3; c++) o.setInt16(at + 12 + c * 2, Math.round(Math.max(-1, Math.min(1, nrm ? nrm(i, c) : c === 1 ? 1 : 0)) * 32767), true);
          for (let c = 0; c < 4; c++) o.setUint8(at + 20 + c, col ? Math.round(Math.max(0, Math.min(1, col(i, c))) * 255) : 255);
          for (let c = 0; c < 2; c++) o.setFloat32(at + 24 + c * 4, uv ? uv(i, c) : 0, true);
        }
        for (let k = 0; k < indices.length; k++) indices[k] -= lo;
        if (turned) for (let k = 0; k + 2 < indices.length; k += 3) [indices[k + 1], indices[k + 2]] = [indices[k + 2], indices[k + 1]];
        row = meshRows.length;
        meshRows.push([vertexCount, n, indexCount, indices.length]);
        vertexParts.push(new Uint8Array(bytes));
        indexParts.push(indices);
        vertexCount += n;
        indexCount += indices.length;
      }
    }
    return row;
  };

  const flip = new pc.Mat4().setScale(1, 1, -1);
  const m = new pc.Mat4();
  const inst = new pc.Mat4();
  const materials = new Map();
  const kinds = new Map();
  /** The surface kind a material's name stands for: one WGSL surface each in the new renderer (RUST-PLAN.md 3). */
  const kindOf = (name) => {
    const KINDS = [
      [/^material\.(ground|soil|furrow)/, 'ground'],
      [/^material\.(road|sidewalk|path|finish\.roadPaint)/, 'street'],
      [/^material\.window\.clear/, 'glass'],
      [/^material\.(wall|roof|trim|window|floor)/, 'house'],
      [/^material\.finish\.(foliage|bark|leafcards)/, 'plant'],
      [/^material\.finish\.glass/, 'glass'],
      [/^material\.finish/, 'object'],
      [/^impostor:/, 'impostor'],
      [/^sim:shadow/, 'resident shadow'],
      [/^sim:/, 'resident'],
      [/^grass/, 'grass'],
      [/[sS]hadow/, 'contact shadow'],
    ];
    return KINDS.find(([re]) => re.test(name))?.[1] ?? (name || 'other');
  };
  const groups = new Map();
  const draws = [];
  const rows = [];
  let instanceCount = 0;
  const hash = (floats) => {
    let h = 2166136261;
    const b = new Uint32Array(floats.buffer, floats.byteOffset, floats.length);
    for (let i = 0; i < b.length; i++) h = Math.imul(h ^ b[i], 16777619);
    return `${floats.length}:${h >>> 0}`;
  };
  for (const [mi, where] of seen) {
    if (!mi.mesh || !mi.node?.enabled) {
      skip('disabled', mi);
      continue;
    }
    // (The lawn's blades are shaped by their own shader from their own streams: the grass package's, not a mesh.)
    if (mi.material?.name === 'grass') {
      skip('lawn blades', mi);
      continue;
    }
    const data = mi.instancingData;
    const count = data ? mi.instancingCount : 1;
    if (count === 0) {
      skip('no copies', mi);
      continue;
    }
    let copies = null;
    let extra = false;
    if (data) {
      const format = data.vertexBuffer.format;
      const lines = [pc.SEMANTIC_ATTR11, pc.SEMANTIC_ATTR12, pc.SEMANTIC_ATTR14, pc.SEMANTIC_ATTR15].map((s) => format.elements.find((e) => e.name === s));
      const storage = data.vertexBuffer.storage?.byteLength ? new Uint8Array(data.vertexBuffer.storage) : kept.get(data.vertexBuffer.impl.buffer);
      if (lines.some((l) => !l || l.dataType !== pc.TYPE_FLOAT32) || !storage) {
        skip('own instance format', mi);
        continue;
      }
      extra = format.elements.length > 5;
      copies = { view: new DataView(storage.buffer, storage.byteOffset, storage.byteLength), stride: format.size, lines };
    }
    const mat = mi.material;
    const turned = mi.flipFacesFactor * mi.node.worldScaleSign > 0 !== (mat.cull === pc.CULLFACE_FRONT);
    const mesh = meshOf(mi.mesh, turned);
    if (mesh === null) {
      skip(mi.mesh.primitive[0].type === pc.PRIMITIVE_TRIANGLES ? 'no vertex data' : 'not triangles', mi);
      continue;
    }
    const world = mi.node.getWorldTransform();
    const first = instanceCount;
    const local = new Float32Array(count * 16);
    for (let i = 0; i < count; i++) {
      if (copies) {
        for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) inst.data[c * 4 + r] = copies.view.getFloat32(i * copies.stride + copies.lines[c].offset + r * 4, true);
        local.set(inst.data, i * 16);
        m.mul2(world, inst);
      } else m.copy(world);
      m.mul2(flip, m);
      const d = m.data;
      // (Three rows of four: the matrix without its last row.)
      rows.push(d[0], d[4], d[8], d[12], d[1], d[5], d[9], d[13], d[2], d[6], d[10], d[14]);
    }
    instanceCount += count;
    if (!materials.has(mat)) materials.set(mat, materials.size);
    // A template's meshes are placed by the same matrices: the same group.
    const key = copies ? `${mi.node.parent?.name ?? ''}|${hash(local)}` : `single:${draws.length}`;
    if (!groups.has(key)) groups.set(key, groups.size);
    const blend = mat.blendType !== pc.BLEND_NONE;
    const flags =
      (mi.castShadow ? 1 : 0) |
      (blend ? 2 : 0) |
      (where.drawn ? 0 : 4) |
      (mi.skinInstance || extra ? 8 : 0) |
      (mat.alphaTest > 0 ? 16 : 0) |
      (mi.visible ? 0 : 32) |
      (mat.cull === pc.CULLFACE_NONE ? 64 : 0);
    // The pipeline it would be drawn by: the kind of surface and the state that cannot be a uniform.
    const kind = `${kindOf(mat.name ?? '')}${blend ? ' blend' : ''}${mat.alphaTest > 0 ? ' cut' : ''}${mat.cull === pc.CULLFACE_NONE ? ' both' : ''}`;
    if (!kinds.has(kind)) kinds.set(kind, kinds.size);
    draws.push([mesh, first, count, flags, groups.get(key), materials.get(mat), kinds.get(kind), 0]);
  }

  // The sun: the directional light that casts, the way to it.
  const sun = app.root.findComponents('light').find((l) => l.type === 'directional' && l.enabled) ?? null;
  const up = sun ? sun.entity.up : new pc.Vec3(0, 1, 0);
  const t = cam.entity.getPosition().clone().add(cam.entity.forward.clone().mulScalar(1));
  const bench = window.__bench.view?.() ?? {};
  const vertices = new Uint8Array(vertexCount * 32);
  let at = 0;
  for (const p of vertexParts) {
    vertices.set(p, at);
    at += p.length;
  }
  const indices = new Uint32Array(indexCount);
  at = 0;
  for (const p of indexParts) {
    indices.set(p, at);
    at += p.length;
  }
  const b64 = async (bytes) => {
    const url = await new Promise((resolve) => {
      const r = new FileReader();
      r.onload = () => resolve(r.result);
      r.readAsDataURL(new Blob([bytes]));
    });
    return url.slice(url.indexOf(',') + 1);
  };
  const names = [...materials.keys()].map((mat) => `${mat.name || '?'}${mat.blendType !== pc.BLEND_NONE ? ' (blend)' : ''}`);
  return {
    meshRows,
    draws,
    sun: [up.x, up.y, -up.z, 0],
    eyeTarget: [t.x, t.y, -t.z],
    bench,
    materials: names,
    kinds: [...kinds.keys()],
    skipped: Object.fromEntries(Object.entries(skipped).map(([k, v]) => [k, { draws: v.draws, names: [...v.names] }])),
    layers: [...new Set([...seen.values()].map((w) => w.layer))],
    vertices: await b64(vertices),
    indices: await b64(new Uint8Array(indices.buffer)),
    instances: await b64(new Uint8Array(new Float32Array(rows).buffer)),
    stats: { meshInstances: seen.size, kept: kept.size },
  };
}

const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5394')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
try {
  const context = await benchContext(browser);
  await context.addInitScript(keepBuffers);
  const query = `bench=${scene}&quality=${quality}&res=1080&${POSES.at(-1)[1]}&diag=freeze&hud=0&secs=0&warmup=3`;
  const { page } = await openBench(context, server.url, query);
  const cameras = [];
  for (const [name, q] of POSES) {
    const p = new URLSearchParams(q);
    const num = (k) => (p.has(k) ? Number(p.get(k)) : undefined);
    await page.evaluate((pose) => window.__bench.pose(pose), { cam: p.get('cam'), at: num('at') ?? 0, radius: num('radius'), beta: num('beta'), tx: num('tx'), tz: num('tz'), over: p.get('over') === 'centre' ? 'centre' : 'home' });
    await page.evaluate(() => window.__bench.settle({ limitMs: 60_000 }));
    cameras.push({ name, camera: await page.evaluate(camera) });
  }
  const counts = await page.evaluate(() => window.__bench.counts(30)).catch(() => null);
  const shot = out.replace(/\.meshset$/, '.ts.png');
  mkdirSync(dirname(out), { recursive: true });
  await page.screenshot({ path: shot });
  const got = await page.evaluate(take);
  write(got, cameras);
  const { vertices, indices, instances, ...summary } = got;
  summary.cameras = cameras;
  summary.tsCounts = counts;
  writeFileSync(out.replace(/\.meshset$/, '.json'), JSON.stringify(summary, null, 1));
  const tris = got.draws.reduce((sum, d) => sum + (got.meshRows[d[0]][3] / 3) * d[2], 0);
  console.log(`${out}: ${got.meshRows.length} meshes, ${got.draws.length} draws, ${got.draws.reduce((s, d) => s + d[2], 0)} instances, ${(tris / 1e6).toFixed(2)} M triangles placed, ${got.materials.length} materials`);
  console.log(`skipped: ${JSON.stringify(Object.fromEntries(Object.entries(got.skipped).map(([k, v]) => [k, v.draws])))}`);
  if (counts) console.log(`the TS client at the last pose: ${JSON.stringify(counts.mean)}`);
} finally {
  await browser.close();
  server.stop();
}

/**
 * The file (little-endian): `LLMS`, version 1, the counts (meshes, draws, instances, vertices, indices, cameras);
 * the cameras (16 f32 each: eye, forward, up, fov y in radians, aspect, near, far, 3 unused); the way to the sun
 * (4 f32); the meshes (4 u32 each: first vertex, vertices, first index, indices); the draws (8 u32 each: mesh, first
 * instance, instances, flags, group, material, pipeline kind, 1 unused; flags: 1 casts shadows, 2 blended, 4 only casts, 8 posed or
 * with streams of its own, 16 cut out, 32 hidden, 64 both faces); the vertices (32 B each, the static format); the
 * indices (u32, from the mesh's first vertex); the instances (12 f32 each: three rows of four, game space).
 */
function write(got, cameras) {
  const bytes = (b64) => Buffer.from(b64, 'base64');
  const head = new Uint32Array([0x534d4c4c, 1, got.meshRows.length, got.draws.length, got.draws.reduce((s, d) => s + d[2], 0), 0, 0, cameras.length]);
  const vertices = bytes(got.vertices);
  const indices = bytes(got.indices);
  head[5] = vertices.length / 32;
  head[6] = indices.length / 4;
  const f32 = (list) => Buffer.from(new Float32Array(list.flat()).buffer);
  const u32 = (list) => Buffer.from(new Uint32Array(list.flat()).buffer);
  writeFileSync(out, Buffer.concat([Buffer.from(head.buffer), f32(cameras.map((c) => c.camera)), f32(got.sun), u32(got.meshRows), u32(got.draws), vertices, indices, bytes(got.instances)]));
}
