// Dumps what the TS loader (`importFile` of web/src/render/pc/models.ts) reads from each model's compressed copy:
// per file its pieces' arrays as FNV-1a hashes of their bytes (and the arrays whole for `--full <source>`).
// The golden of `cargo test -p client-render --test assets sampled -- --ignored` (R-04): needs `cargo assets`' copies.
// bun tools/bench/ts-loader-dump.ts <out.json> [--full <source>]
// PlayCanvas's container is stood in for by `loadContainer` below: it opens the glb as the container does (the JSON,
// every view, meshopt ones decoded by the npm decoder the TS client uses); the rest is the TS client's own code.
import { plugin } from 'bun';
import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const WEB = resolve(import.meta.dir, '../../web');
const { MeshoptDecoder } = await import(Bun.resolveSync('meshoptimizer/decoder', WEB));
Object.assign(globalThis, { $state: (x: unknown) => x, $derived: (x: unknown) => x, $effect: Object.assign(() => {}, { root: () => () => {} }), localStorage: { getItem: () => null, setItem() {}, removeItem() {} }, location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });

/** The glb at `url` (under web/.assets/out) as PlayCanvas's container hands it: the JSON, every view decoded. */
async function loadContainer(_app: unknown, url: string) {
  const bytes = readFileSync(join(WEB, '.assets/out', url));
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 12;
  let gltf: any;
  let bin: Uint8Array | undefined;
  while (at < bytes.byteLength) {
    const len = dv.getUint32(at, true);
    const type = dv.getUint32(at + 4, true);
    const body = bytes.subarray(at + 8, at + 8 + len);
    if (type === 0x4e4f534a) gltf = JSON.parse(new TextDecoder().decode(body));
    else if (type === 0x004e4942) bin = body;
    at += 8 + len;
  }
  await MeshoptDecoder.ready;
  for (const node of gltf.nodes ?? []) delete node.skin;
  const views = (gltf.bufferViews ?? []).map((v: any) => {
    const ext = v.extensions?.EXT_meshopt_compression;
    if (ext) {
      const out = new Uint8Array(ext.count * ext.byteStride);
      MeshoptDecoder.decodeGltfBuffer(out, ext.count, ext.byteStride, bin!.subarray(ext.byteOffset ?? 0, (ext.byteOffset ?? 0) + ext.byteLength), ext.mode, ext.filter);
      return out;
    }
    if (v.buffer !== 0 || !bin) return undefined;
    return bin.slice(v.byteOffset ?? 0, (v.byteOffset ?? 0) + v.byteLength);
  });
  return { gltf, views, materials: (gltf.materials ?? []).map(() => null), textures: [] };
}

plugin({
  setup(build) {
    build.onLoad({ filter: /render\/pc\/models\.ts$/ }, async (args) => ({ contents: (await Bun.file(args.path).text()) + '\nexport { importFile };\n', loader: 'ts' }));
    build.onLoad({ filter: /render\/pc\/container\.ts$/ }, () => ({ contents: 'export const VIEWS_WAIT_MS = 5000; export const loadContainer = globalThis.__loadContainer;', loader: 'ts' }));
  },
});
(globalThis as any).__loadContainer = loadContainer;
const { importFile } = (await import(join(WEB, 'src/render/pc/models.ts'))) as any;

function fnv(a: ArrayBufferView | undefined): string | null {
  if (!a) return null;
  const b = new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
  let h = 0x811c9dc5;
  for (let i = 0; i < b.length; i++) h = Math.imul(h ^ b[i], 0x01000193) >>> 0;
  return `${a.constructor.name}:${a.byteLength}:${h.toString(16)}`;
}
const data = (d: any) => d && { positions: fnv(d.positions), normals: fnv(d.normals), uvs: fnv(d.uvs), colors: fnv(d.colors), tangents: fnv(d.tangents), indices: fnv(d.indices) };
const whole = (d: any) => d && Object.fromEntries(Object.entries(d).map(([k, v]) => [k, v ? Array.from(v as ArrayLike<number>) : null]));

const [out, flag, fullOf] = process.argv.slice(2);
const index = JSON.parse(readFileSync(join(WEB, '.assets/out/optimized.json'), 'utf8')).files as Record<string, string>;
const result: Record<string, unknown> = {};
for (const [source, copy] of Object.entries(index)) {
  if (!source.endsWith('.glb') || (flag === '--full' && source !== fullOf)) continue;
  const f = await importFile({}, copy, false);
  const shape = flag === '--full' ? whole : data;
  result[source] = {
    pieces: f.pieces.map((p: any) => ({ material: p.materialName, part: p.part, nodes: p.nodes, data: shape(p.data), full: shape(p.full) ?? null })),
    parts: f.parts.map((p: any) => ({ name: p.name, pivot: p.pivot, rest: fnv(new Float32Array(p.rest)) })),
    named: [...f.named].map(([n, m]: any) => [n, fnv(m)]),
    clips: [...f.clips].map(([n, c]: any) => ({ name: n, duration: c.duration, tracks: c.tracks.map((t: any) => ({ part: t.part, depth: t.depth, poses: fnv(t.poses) })) })),
  };
}
writeFileSync(out, JSON.stringify(result));
console.log(Object.keys(result).length, 'files');
