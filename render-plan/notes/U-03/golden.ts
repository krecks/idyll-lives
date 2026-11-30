// Goldens for U-03 from the TS: the story words (`ui/story.ts`), the town tags' rules (`ui/town/tags.ts`,
// `ui/town/places.ts`). From web/: `bun ../render-plan/notes/U-03/golden.ts > /tmp/golden.json`, then split into
// `crates/client/ui/src/screens/live/story_golden.json` and `screens/town/town_golden.json`.
import { existsSync, readFileSync } from 'node:fs';
const g = globalThis as Record<string, unknown>;
const id = (v: unknown) => v;
g.$state = Object.assign(id, { raw: id });
g.$derived = Object.assign(id, { by: (f: () => unknown) => f() });
g.$effect = Object.assign(() => {}, { root: () => {} });
const PUBLIC = `${process.cwd()}/public`;
g.location = { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' };
g.fetch = (async (input: string | URL) => {
  const url = new URL(String(input), 'http://localhost/');
  const path = `${PUBLIC}${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;
const { Content } = await import(`${process.cwd()}/src/content/content.ts`);
const content = await Content.load('http://localhost/content/base.json');
const { services } = await import(`${process.cwd()}/src/ui/services.ts`);
services.content = content;
const { game } = await import(`${process.cwd()}/src/ui/state.svelte.ts`);
const story = await import(`${process.cwd()}/src/ui/story.ts`);
const places = await import(`${process.cwd()}/src/ui/town/places.ts`);
const tags = await import(`${process.cwd()}/src/ui/town/tags.ts`);

// A small town of people for the story's names.
game.everyone = [
  { id: 0, name: 'Finn Novak', household: 0 },
  { id: 1, name: 'Zoe Novak', household: 0 },
  { id: 2, name: 'Mateo Ruiz', household: 1 },
] as never;
game.former = [{ name: 'Old Tom' }] as never;
game.households = [
  { id: 0, name: 'Novak', plot: 3, player: true },
  { id: 1, name: 'Ruiz', plot: 5, player: false },
] as never;
game.catalog = {
  careers: [{ id: 'c', label: 'Investment Banking', category: 'finance', skills: [], levels: [{ title: 'Summer Analyst' }, { title: 'Investment Analyst' }] }],
} as never;
const FORMER = 2147483648;
const events = [
  { kind: 'met', a: 0, b: 2 },
  { kind: 'becameFriends', a: 0, b: 1 },
  { kind: 'promoted', a: 0, b: 0, career: 0, n: 1, pay: 250 },
  { kind: 'promoted', a: 0, b: 0, career: 0, n: 1 },
  { kind: 'jobFound', a: 1, b: 1, career: 0, n: 0 },
  { kind: 'skillUp', a: 0, b: 0, skill: 2, n: 3 },
  { kind: 'goalReached', a: 0, b: 0, goal: 0, n: 3 },
  { kind: 'died', a: FORMER, b: FORMER },
  { kind: 'paidRent', a: 0, b: 0, n: 1234.4 },
  { kind: 'graduated', a: 1, b: 1, n: 91 },
  { kind: 'graduated', a: 1, b: 1, n: 55 },
  { kind: 'accident', a: 0, b: 0, n: 0 },
  { kind: 'grewOlder', a: 1, b: 1, n: 2 },
  { kind: 'served', a: 0, b: 1, n: 0 },
  { kind: 'served', a: 0, b: 1, n: 3 },
  { kind: 'boughtCar', a: 0, b: 0, n: 1 },
  { kind: 'bought', a: 0, b: 0, object: 3 },
  { kind: 'movedInWith', a: 0, b: 2, c: 1 },
  { kind: 'fight', a: 0, b: 9 },
  { kind: 'nonsense', a: 0, b: 2 },
].map((e, i) => ({ id: i, tick: i * 997, importance: 1, ...e }));
const storyOut = events.map((e) => ({ event: e, text: story.storyText(e), icon: story.storyIcon(e), tone: story.storyTone(e), aboutUs: story.aboutUs(e) }));

// The places' rules.
const time = (m: number) => `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
const DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
const hours = [undefined, { open: 480, close: 1080, days: 31 }, { open: 1200, close: 120, days: 127 }, { open: 540, close: 1020, days: 64 }];
const open = [];
for (const h of hours) for (const [minute, weekday] of [[300, 0], [600, 0], [1100, 4], [60, 5], [1300, 6], [700, 6]]) {
  const state = places.openState(h, minute, weekday);
  open.push({ hours: h ?? null, minute, weekday, state, text: places.openText(state, weekday, time, DAYS), why: places.closedWhy(h, minute, weekday, time, DAYS) });
}
const plots = [
  { id: 0, name: 'Town Park', x: 0, z: 0, w: 20, d: 20, public: true },
  { id: 1, name: 'Corner Café', x: 30, z: 0, w: 10, d: 12, public: true, entry: [35, 12] },
  { id: 2, name: '1 Elm Street', x: 0, z: 30, w: 12, d: 16, public: false, house: [2, 32, 10, 42], storeys: 2 },
  { id: 3, name: '2 Elm Street', x: 14, z: 30, w: 12, d: 16, public: false, house: [16, 32, 24, 40] },
  { id: 4, name: '3 Elm Street', x: 28, z: 30, w: 12, d: 16, public: false },
  { id: 5, name: 'Elm Flats', x: 42, z: 30, w: 20, d: 20, public: false, kind: 'flats' },
  { id: 6, name: 'Lake Lookout', x: 70, z: 0, w: 10, d: 10, public: true },
];
const flats = [
  { id: 7, of: 5, storey: 1, x: 44, z: 32, w: 8, d: 8, name: 'Flat 1', door: [44, 32] },
  { id: 8, of: 5, storey: 2, x: 44, z: 32, w: 8, d: 6, name: 'Flat 2', door: [44, 32] },
];
const rates = content.economy.homePrice;
const sale = places.homesForSale(plots, [{ plot: 3 }, { plot: 7 }], rates, flats);
const meta = {
  pads: { 6: 1.5 },
  areas: [{ name: 'Maplefield', kind: 'hamlet', x: 0, z: 0, w: 60, d: 60 }, { name: 'Lakeside', kind: 'hamlet', x: 60, z: 0, w: 40, d: 40 }, { name: 'Wilds', kind: 'countryside', x: 100, z: 0, w: 40, d: 40 }],
  roads: [
    { name: 'Elm Street', kind: 'street', width: 6, points: [[0, 28], [60, 28]] },
    { name: 'Elm Street', kind: 'street', width: 6, points: [[0, 50], [10, 50]] },
    { name: 'Old Trail', kind: 'trail', width: 2, points: [[0, 0], [5, 5]] },
    { name: 'Lake Road', kind: 'country', width: 5, points: [[60, 10], [70, 10], [70, 30]] },
  ],
  centre: [{ area: 0, poly: [[10, 10], [20, 10], [20, 20]] }],
};
const townPlaces = places.townPlaces(meta, plots);
const names = places.nameLabels(meta);
const near = [];
for (const [radius, most] of [[100, 3], [400, 2], [5, 10]]) {
  const list = [{ key: 'b', far: 3 }, { key: 'a', far: 3 }, { key: 'c', far: 1 }, { key: 'd', far: 9 }];
  near.push({ radius, most, nearest: [...tags.nearestFew(list, most)], places: tags.mostPlaces(radius), sales: tags.mostSales(radius) });
}
console.log(JSON.stringify({ story: storyOut, open, sale, townPlaces, names, near, input: { plots, flats, meta, taken: [3, 7] } }, null, 1));
