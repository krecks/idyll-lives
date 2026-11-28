// Goldens for ghost.rs's test: `PlacementGhostView`'s motion on PlayCanvas's null device (run from web/:
// bun ../crates/client/render/src/interact/golden_ghost.ts > …). Writes golden_ghost.txt and golden_ghost_alpha.txt.
import { mock } from 'bun:test';
import { writeFileSync } from 'node:fs';
import * as pc from '../../../../../web/src/render/pc/engine';
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
mock.module('../../../../../web/src/render/pc/layers', () => ({ overLayer: () => ({ id: 0 }) }));
mock.module('../../../../../web/src/render/pc/models', () => ({ buildModel: () => new Promise(() => {}), disposeTemplate: () => {} }));
mock.module('../../../../../web/src/render/pc/materials', () => ({ INSTANCE_COLOR_SEMANTIC: pc.SEMANTIC_ATTR10, GAME_FRONT_FACE: pc.FRONTFACE_CCW, MaterialLibrary: { for: () => ({ isCutout: () => false }) } }));
const { PlacementGhostView } = await import('../../../../../web/src/render/pc/placementGhost');
const canvas = { width: 1, height: 1, style: {}, addEventListener() {}, removeEventListener() {}, getBoundingClientRect: () => ({ width: 1, height: 1 }) } as unknown as HTMLCanvasElement;
const app = new pc.AppBase(canvas);
const options = new pc.AppOptions();
options.graphicsDevice = new pc.NullGraphicsDevice(canvas);
options.componentSystems = [pc.RenderComponentSystem];
options.resourceHandlers = [];
app.init(options);
const deps = { content: { object: () => undefined, radius: () => 0.3 }, assets: { get: () => undefined } };
const g = new PlacementGhostView(app, app.root, {} as never, deps as never);
const ghost = (x: number, rot: number, valid: boolean) => ({ model: 'model.chair', x, z: 2, rot, w: 1, d: 1, front: { x, z: 3, out: 0 }, valid }) as never;
g.set(ghost(1, 0, true));
const at: number[][] = [];
for (let i = 0; i < 40; i++) {
  if (i === 5) g.set(ghost(3, 1, false));
  g.frame(16);
  at.push([...(g as unknown as { matrix: Float32Array }).matrix]);
}
/** A number as a Rust float literal (shortest round trip). */
const lit = (v: number) => (/[.e]/.test(String(v)) ? String(v) : `${v}.0`);
// (The TS matrix is a Float32Array: the Rust test compares its f64 matrix to these within 1e-6.)
writeFileSync(new URL('golden_ghost.txt', import.meta.url), `[${[4, 12, 39].map((i) => `[${at[i].map(lit).join(', ')}]`).join(',\n')}]\n`);
writeFileSync(new URL('golden_ghost_alpha.txt', import.meta.url), `${lit((g as unknown as { now: Float64Array }).now[6])}\n`);
