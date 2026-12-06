#!/usr/bin/env bun
/**
 * The storey in view and the opening camera on the Rust client (FIX-P3-A; `render-plan/p3-fit.md` gap 1, `p3-check.md`
 * gap 2), on the save `rs-fit.mjs` continues, beside the TS client:
 *
 * 1. The TS client writes a save and continues it: where its camera stands as the game comes up, pictures of the
 *    storey it opens on and of the ground storey.
 * 2. The Rust client continues the same save: its camera stands where the TS's does; the storey the session has in
 *    view is the one drawn (the save opens upstairs); pictures at the same two moments.
 * 3. Upstairs: the things there are picked at their own places, and the floor under the pointer is the upper storey's.
 * 4. PageDown and PageUp: the storey drawn follows within a few frames and no lot is built for it; on the ground
 *    storey nothing of the storey above is picked.
 * 5. The residents upstairs are drawn and a click picks one of them.
 * 6. Build mode upstairs: a thing in hand follows the pointer over the upper floor and a click buys it there.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-storeys.mjs [--port 5560] [--url http://…] [--thread main] [--out <dir>] [--headed]
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT`) and `cargo assets`' output (web/.assets/out). Prints a line a check;
 * exits non-zero when one fails. The pictures (`ts-*.png`, `rs-*.png`, 1600 × 900) go to `--out`
 * (bench-results/rs-storeys): `cargo shots sheet` puts the pairs side by side.
 */
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const thread = flag('thread', 'worker');
const out = flag('out', join(ROOT, 'bench-results/rs-storeys'));
for (const client of ['ts', 'rs']) mkdirSync(join(out, client), { recursive: true });
const assets = join(ROOT, 'web/.assets/out');
const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
const files = Bun.serve({
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname);
    const file = Bun.file(join(assets, path));
    return !path.includes('..') && file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
  },
});
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5560')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const query = new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === 'main' ? { thread: 'main' } : {}) });

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 700)}`}`);
};
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
const shot = async (name, pointer = true) => {
  if (pointer) await page.mouse.move(800, 120);
  await wait(300);
  await page.screenshot({ path: join(out, `${name}.png`) });
  console.log(`     ${join(out, `${name}.png`)}`);
};
const hook = (name, ...a) => page.evaluate(({ name, a }) => name.split('.').reduce((o, k) => o[k], window)(...a), { name, a });
const session = () => hook('__osw.session');
/** Until `test()` gives something (polled). */
async function until(test, ms = 10_000, every = 50) {
  let v = null;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    v = await test().catch(() => null);
    if (v) return v;
    await wait(every);
  }
  return v;
}
const gameUp = (ms = 240_000) => page.waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: ms, polling: 50 });
/** The storey the top bar names (the TS's; the Rust client's bar is drawn: the session's storey by the same names). */
const named = async () => (await page.locator('.hud-root').innerText()).match(/Floor \d|Ground|Basement/)?.[0] ?? null;
const storeyName = (k) => (k < 0 ? 'Basement' : k === 0 ? 'Ground' : `Floor ${k}`);
/** The lots built so far (a bench build says it in the page's title). */
const built = () => page.evaluate(() => JSON.parse(document.title).world.built).catch(() => null);

await page.goto(`${server.url}/menu/still.jpg`);
{
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
}

// ---- 1. The TS client: the save, where its camera opens, its pictures ----
await page.goto(`${server.url}/?bench=village&secs=0&warmup=0`);
await page.waitForFunction(() => !!window.__benchReady && !!window.__osw, null, { timeout: 240_000, polling: 250 });
check('the TS client saved a game', (await page.evaluate(() => window.__osw.save('ts-slot'))) === 'ts-slot');
await page.goto(`${server.url}/?debug`);
await page.locator('button.continue').waitFor({ timeout: 120_000 });
await wait(800);
await page.locator('button.continue').click();
await gameUp();
const ts = await page.evaluate(() => window.__camera());
// (Any input keeps the camera the player's: it would start watching on its own 2.5 s in.)
await page.keyboard.press('Shift');
const tsStorey = await until(async () => ((await named()) !== 'Ground' ? named() : null), 8000);
await wait(3000);
await shot('ts/open');
for (let i = 0; i < 4 && (await named()) !== 'Ground'; i++) {
  await page.keyboard.press(/Basement/.test(await named()) ? 'PageUp' : 'PageDown');
  await wait(600);
}
await wait(1500);
await shot('ts/ground');
console.log(`     the TS client opens on ${tsStorey} at alpha ${ts.alpha.toFixed(4)}, beta ${ts.beta.toFixed(3)}, radius ${ts.radius.toFixed(2)}, target ${ts.target.map((v) => v.toFixed(2))}`);

// ---- 2. The Rust client on the same save ----
await page.goto(`${server.url}/rs/?${query}`);
await page.locator('button.continue').waitFor({ timeout: 120_000 });
await wait(800);
await page.locator('button.continue').click();
await gameUp();
const rs = await hook('__camera');
await page.keyboard.press('Shift');
const near = (a, b, by) => Math.abs(a - b) <= by;
check(
  `the camera opens where the TS's does (alpha ${rs.alpha.toFixed(4)} against ${ts.alpha.toFixed(4)})`,
  near(rs.alpha, ts.alpha, 0.002) && near(rs.beta, ts.beta, 0.002) && near(rs.radius, ts.radius, 0.05) && rs.target.every((v, i) => near(v, ts.target[i], 0.05)),
  [rs, ts],
);
const opened = await until(async () => {
  const s = await session();
  return s.storey > 0 && s.storeyDrawn === s.storey ? s : null;
}, 8000);
check(`the storey the game opens on is drawn (${storeyName(opened?.storey)}, the TS's ${tsStorey})`, !!opened && storeyName(opened.storey) === tsStorey, [await session().then((s) => [s.storey, s.storeyDrawn]), tsStorey]);
await wait(3000);
await shot('rs/open');
const lots = await built();

// ---- 3. Upstairs: the things picked ----
const world = await hook('__world');
const rows = world.storeyDepth ?? world.depth;
const home = await hook('__osw.home');
const upstairs = (z) => Math.floor(z / rows) === 1;
const things = (await hook('__osw.objects')).filter((o) => upstairs(o.z) && o.x >= home.x && o.x < home.x + home.w && o.z - rows >= home.z && o.z - rows < home.z + home.d);
const picks = [];
for (const o of things) {
  const at = await hook('__osw.project', o.x + 0.5, 2.8 + 0.3, o.z - rows + 0.5);
  if (!at) continue;
  const hit = await hook('__osw.pick', at.x, at.y);
  picks.push({ id: o.id, def: o.def, at, hit });
}
const own = picks.filter((p) => p.hit.objectId === p.id);
const floors = picks.filter((p) => p.hit.ground && upstairs(p.hit.ground[1]));
// (A ray 0.3 m over a thing's middle meets it unless another stands before it, or it hangs higher: the beds are met.)
const beds = picks.filter((p) => /^bed/.test(p.def));
check(`the beds upstairs are picked at their own places (${beds.filter((p) => own.includes(p)).length} of ${beds.length}; ${own.length} of the ${picks.length} things there)`, beds.length > 0 && beds.every((p) => own.includes(p)), picks.map((p) => [p.def, p.id, p.hit.objectId]));
check('the floor under the pointer is the upper storey\'s', picks.length > 0 && floors.length === picks.length, picks.map((p) => p.hit.ground));

// ---- 4. The storeys switched ----
async function turn(key, to) {
  const from = Date.now();
  await page.keyboard.press(key);
  const s = await until(async () => {
    const s = await session();
    return s.storey === to && s.storeyDrawn === to ? s : null;
  }, 4000, 5);
  return [!!s, Date.now() - from];
}
const [down, downMs] = await turn('PageDown', 0);
check(`PageDown: the ground storey drawn (${downMs} ms)`, down && downMs < 500, [await session().then((s) => [s.storey, s.storeyDrawn]), downMs]);
const below = [];
for (const p of own) below.push(await hook('__osw.pick', p.at.x, p.at.y));
check('on the ground storey nothing of the storey above is picked', below.every((h) => !things.some((o) => o.id === h.objectId) && (!h.ground || !upstairs(h.ground[1]))), below);
await wait(1500);
await shot('rs/ground');
const [again, againMs] = await turn('PageUp', 1);
check(`PageUp: the storey above drawn again (${againMs} ms)`, again && againMs < 500, [await session().then((s) => [s.storey, s.storeyDrawn]), againMs]);
check('no lot was built for the storeys', (await built()) === lots && lots !== null, [lots, await built()]);

// ---- 5. A resident upstairs ----
const before = await session();
const up = (await hook('__osw.sims')).filter((s) => s.plot === home.id && s.away === null && s.pos && upstairs(Number(s.pos[1])));
let drawn = 0;
let clicked = null;
for (const s of up) {
  const at = await hook('__osw.simScreen', s.id);
  if (!at) continue;
  drawn++;
  if (clicked || s.id === before.inspected || at.x < 250 || at.x > 1350 || at.y < 110 || at.y > 780) continue;
  await page.mouse.click(at.x, at.y);
  clicked = await until(async () => ((await session()).inspected === s.id ? s : null), 3000);
}
check(`the residents upstairs are drawn (${drawn} of ${up.length})`, up.length > 0 && drawn === up.length, up);
check(`a click on one of them picks them (${clicked?.name})`, !!clicked, [await session().then((s) => [s.selected, s.inspected]), up.map((s) => s.id)]);

// ---- 6. Build mode upstairs ----
await page.keyboard.press('b');
await until(async () => ((await session()).mode === 'build' ? true : null), 5000);
await wait(900);
await page.getByRole('complementary', { name: 'Tip' }).getByRole('button', { name: 'Got it' }).click({ timeout: 2000 }).catch(() => {});
check('Build mode keeps the storey', (await session()).storey === 1 && (await session()).storeyDrawn === 1, await session().then((s) => [s.storey, s.storeyDrawn]));
await hook('__controls.startPlacing', 'diningChair');
await wait(300);
const count = (await hook('__osw.objects')).length;
// (Where it fits and the simulation takes it: not every tile that fits is free, one may block the way.)
let spot = null;
let chair = null;
for (let z = home.z + 7; z < home.z + home.d - 3 && !chair; z++) {
  for (let x = home.x + 2; x < home.x + home.w - 1 && !chair; x++) {
    const at = await hook('__osw.project', x + 0.5, 2.8, z + 0.5);
    if (!at || at.x < 250 || at.x > 1100 || at.y < 110 || at.y > 760) continue;
    await page.mouse.move(at.x, at.y);
    await wait(120);
    const p = await hook('__osw.buildPreview');
    if (!(p?.ghost?.valid && p.ghost.x === x && p.ghost.z === z + rows)) continue;
    if (!spot) await shot('rs/build-upstairs', false);
    spot = [x, z];
    await page.mouse.down();
    await page.mouse.up();
    chair = await until(async () => (await hook('__osw.objects')).find((o) => o.x === x && o.z === z + rows && /chair/i.test(o.def)), 1500);
  }
}
check('a thing in hand follows the pointer over the upper floor and fits there', !!spot, await hook('__osw.buildPreview'));
check('a click buys it there, on the upper storey', !!chair && (await hook('__osw.objects')).length === count + 1, [spot, chair, logs.filter((l) => l.includes('sim:')).slice(-3)]);
await wait(1500);
await shot('rs/bought-upstairs');
await page.keyboard.press('Escape');
await page.keyboard.press('Escape');

const bad = logs.filter((l) => /WebGPU:|panicked|mirror:|pageerror/.test(l));
check('no WebGPU message or panic in the console', bad.length === 0, bad.slice(0, 4));
console.log(failed ? `${failed} failed` : 'all passed');
await browser.close();
files.stop(true);
server.stop();
process.exit(failed ? 1 : 0);
