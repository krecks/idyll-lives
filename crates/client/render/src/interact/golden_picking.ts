import { Picker } from '../../../../../web/src/render/pc/picking';
const l = Math.hypot(1, -2, 1.5);
const d = { x: 1 / l, y: -2 / l, z: 1.5 / l };
const camera = { ray: (_x: number, _y: number, _w: number, _h: number, o: any, dir: any) => { o.x = 2; o.y = 12; o.z = -6; dir.x = d.x; dir.y = d.y; dir.z = d.z; } };
const placed = [
  { id: 1, minX: 5.5, minZ: -1, maxX: 7, maxZ: 1, y0: 2.8, bottom: 0, height: 0.8 },
  { id: 2, minX: 5.5, minZ: -0.7, maxX: 6, maxZ: 0, y0: 2.8, bottom: 1.5, height: 2 },
  { id: 3, minX: 3, minZ: -3, maxX: 7, maxZ: 3, y0: 2.8, bottom: 0, height: 0.5 },
];
const items = [
  { id: 9, minX: 5.4, minZ: -0.8, maxX: 6, maxZ: 0, y0: 4.9, height: 0.1 },
  { id: 8, minX: 0, minZ: -9, maxX: 1, maxZ: -8, y0: 2.8, height: 0.1 },
];
const lot = { placed, wallItemHidden: (id: number) => id === 3, items: { placed: items } };
const view = { storey: () => 1, storeyOf: (z: number) => (z >= 20 ? 1 : 0), rowOf: (k: number) => k * 20, size: { width: 100, height: 100 } };
const p = new Picker(camera as any, lot as any, view as any);
console.log(JSON.stringify(p.pick(0, 0)), JSON.stringify(p.pickPlane(0.5)), JSON.stringify(p.pickOnWall('h', 21, 22)), JSON.stringify(p.pickOnWall('v', 1, 0)), JSON.stringify(p.objectBox(2)));
