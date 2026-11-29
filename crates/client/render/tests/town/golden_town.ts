// Goldens for tests/town.rs: today's WGSL chunks of the town's buildings and the ground's colour maps, as the TS
// client generates them (run from web/: bun ../crates/client/render/tests/town/golden_town.ts). Writes ts-chunks.json.
// (`./chunks` is mocked with its own `float`, chunks.ts:69: the real module pulls in the settings and the engine.)
import { mock } from 'bun:test';
import { writeFileSync } from 'node:fs';
mock.module('../../../../../web/src/render/pc/shaders/chunks', () => ({
  float: (n: number): string => (Number.isInteger(n) ? n.toFixed(1) : String(n)),
  registerShaderFeature: () => {},
}));
mock.module('../../../../../web/src/render/pc/engine', () => ({ SEMANTIC_ATTR8: 'ATTR8', SEMANTIC_ATTR9: 'ATTR9', SEMANTIC_ATTR10: 'ATTR10' }));
const t = await import('../../../../../web/src/render/pc/shaders/townBuilding');
const g = await import('../../../../../web/src/render/pc/shaders/townGround');
const f = await import('../../../../../web/src/render/pc/shaders/fieldGround');
const out = { town: t.TOWN_BUILDING.wgsl, townGround: g.TOWN_GROUND.wgsl, fieldGround: f.FIELD_GROUND.wgsl };
writeFileSync(new URL('./ts-chunks.json', import.meta.url), JSON.stringify(out, null, 1) + '\n');
