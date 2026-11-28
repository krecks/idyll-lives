// Goldens for previews.rs's tests: `wallHoleFor` of the TS (run from web/: bun ../crates/client/render/src/interact/golden_previews.ts).
import { wallHoleFor } from '../../../../../web/src/render/pc/wallHole';
const e = (axis: string, x: number, z: number, kind: string) => ({ axis, x, z, kind }) as never;
console.log(JSON.stringify(wallHoleFor([e('h', 3, 24, 'door'), e('h', 4, 24, 'wall'), e('h', 2, 24, 'window')], 1, 20)));
console.log(JSON.stringify(wallHoleFor([e('dn', 1, 1, 'window')], 0, 0)));
console.log(JSON.stringify(wallHoleFor([e('h', 1, 1, 'wall'), e('v', 1, 1, 'wall')], 0, 0)), JSON.stringify(wallHoleFor([], 0, 0)));
