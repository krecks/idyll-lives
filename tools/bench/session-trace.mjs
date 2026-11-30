#!/usr/bin/env bun
/**
 * The session's golden trace, taken from the TS client (RUST-PLAN.md 8.3 G-10: `game/session.ts` has no unit tests,
 * so its port is checked against what the TS session itself does). Opens the village save in the TS client
 * (`/?state=village&debug`, the dev server), plays a fixed script of keys, controls and clicks, and after each step
 * writes down what the session posted to the sim worker (commands, the view, the inspected resident, requests) and
 * the `game` store's state. The Rust session replays the same script natively against the same save
 * (`crates/client/game/src/session/tests.rs`) and must post and hold the same.
 *
 *   gunzip -c web/public/bench/village.json.gz > debug-states/village.json      # once
 *   bun tools/bench/session-trace.mjs --port 5471 [--out crates/client/game/tests/golden/session-village.json] [--headed]
 *
 * Uses the dev server answering on `--port`, or starts one (this checkout's: `web/src/*​/wasm-pkg` built or copied).
 * Needs Playwright like render.mjs (`PLAYWRIGHT`). The trace is the TS client's: never write it from the Rust port.
 */

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { devServer, launch, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const out = flag('out', join(ROOT, 'crates/client/game/tests/golden/session-village.json'));
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5471')) });
const { browser } = await launch({ headless: !args.includes('--headed') });
const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });

/** The settings the trace is taken under (the Rust test sets the same): nothing that acts on its own. */
const SETTINGS = { directorDelay: 0, autosaveMinutes: 0, autoSlow: false, sound: false, worldSound: false, voices: false, skipQuietHours: false };

await context.addInitScript((settings) => {
  localStorage.setItem('open-sims-wasm.settings', JSON.stringify(settings));
  // What the session posts to the sim worker, as the bridge posts it.
  const kept = ['command', 'view', 'inspect', 'events', 'socialOptions', 'resync'];
  window.__posted = [];
  const post = Worker.prototype.postMessage;
  Worker.prototype.postMessage = function (message, ...rest) {
    if (message && typeof message === 'object' && kept.includes(message.type)) {
      const { type, requestId, seq, ...body } = message;
      window.__posted.push(type === 'command' ? { send: body.command } : type === 'view' ? { view: body.region } : type === 'inspect' ? { inspect: body.sim } : type === 'socialOptions' ? { socialOptions: [body.actor, body.target] } : { [type]: true });
    }
    return post.call(this, message, ...rest);
  };
}, SETTINGS);

const page = await context.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
await page.goto(`${server.url}/?state=village&debug`, { timeout: 120_000 });
/** In play: the game shown, nothing loading, the debug hooks up. (Asked in a loop: an async test is true at once to `waitForFunction`.) */
async function inPlay() {
  for (const until = Date.now() + 240_000; Date.now() < until; ) {
    const there = await page
      .evaluate(async () => {
        const [{ game }, { app }] = await Promise.all([import('/src/ui/state.svelte.ts'), import('/src/ui/app.svelte.ts')]);
        return app.screen === 'game' && app.loading === null && game.sims.length > 0 && game.viewPlot !== null && typeof window.__osw === 'object' && typeof window.__world === 'function';
      })
      .catch(() => false);
    if (there) return;
    await page.waitForTimeout(500);
  }
  console.error(logs.slice(-30).join('\n'));
  throw new Error('the village save did not come into play');
}
await inPlay();
// (The dev server may reload the page once as it finds its dependencies: in play again after.)
await page.waitForTimeout(3000);
await inPlay();
// The game ran from its reveal to here; from here it stands, so the script meets the same town whenever its steps
// fall. Where it stopped (the snapshot's minute of the day, exact to the tick) goes into the trace: the replay runs
// its own simulation up to that tick first.
await page.keyboard.press('0');
await page.waitForTimeout(1000);
const pausedAt = await page.evaluate(() => window.__osw.snapshotMinute());

/** The store's fields the trace compares (`Session::trace` reads the same of the Rust state). */
const state = () =>
  page.evaluate(async () => {
    const { game: g } = await import('/src/ui/state.svelte.ts');
    const { townHud } = await import('/src/ui/town/townHud.svelte.ts');
    const c = townHud.chosen;
    return {
      chosen: c && { kind: c.kind, plot: c.plot ?? null, title: c.title },
      mode: g.mode,
      buildTab: g.buildTab,
      buildTool: g.buildTool,
      wallMode: g.wallMode,
      speed: g.speed,
      selected: g.selected,
      inspected: g.inspected,
      follow: g.follow,
      storey: g.storey,
      viewPlot: g.viewPlot,
      lookInside: g.lookInside,
      pauseMenu: g.pauseMenu,
      townOpen: g.townOpen,
      journalOpen: g.journalOpen,
      plannerOpen: g.plannerOpen,
      plannerFor: g.plannerFor,
      perfOpen: g.perfOpen,
      eyedropper: g.eyedropper,
      placing: g.placing && { def: g.placing.def, rot: g.placing.rot, turn: g.placing.turn, objectId: g.placing.objectId },
      buySelection: g.buySelection,
      undoSteps: g.undoSteps,
      redoSteps: g.redoSteps,
      menu: g.menu && { objectId: g.menu.objectId, title: g.menu.title, items: g.menu.items.map((i) => ({ ...i })), ...(g.menu.ground ? { ground: { ...g.menu.ground } } : {}) },
      socialMenu: g.socialMenu && { actor: g.socialMenu.actor, target: g.socialMenu.target },
      watching: g.watching,
    };
  });
const posted = () => page.evaluate(() => window.__posted.splice(0));
const settle = () => page.waitForTimeout(400);

// What the script points at, read off the game: the home, things at home by kind, the household, another lot.
const scene = await page.evaluate(async () => {
  const { game } = await import('/src/ui/state.svelte.ts');
  const world = await window.__world();
  const home = await window.__osw.home();
  const inside = (o) => o.x >= home.x && o.z >= home.z && o.x < home.x + home.w && o.z < home.z + home.d;
  const content = window.__content;
  const things = world.objects.filter(inside);
  const mine = game.roster.filter((s) => game.households[s.household]?.player).map((s) => s.id);
  const seen = new Set();
  const kinds = things.filter((o) => {
    const def = content.object(o.def);
    if (!def || seen.has(o.def) || !(def.interactions.length || def.light || def.overWindow)) return false;
    seen.add(o.def);
    return true;
  });
  const movable = things.find((o) => !content.object(o.def)?.stairs && (content.object(o.def)?.layer ?? 'floor') === 'floor' && content.object(o.def)?.price);
  const lamp = things.find((o) => content.object(o.def)?.light && content.object(o.def)?.light.switch !== false);
  const buy = content.shop.find((d) => !d.stairs && content.turns(d)) ?? content.shop.find((d) => !d.stairs);
  const square = content.shop.find((d) => !d.stairs && !content.turns(d));
  return {
    home,
    mine,
    kinds: kinds.map((o) => ({ id: o.id, def: o.def, x: o.x, z: o.z, w: o.w, d: o.d })),
    movable: movable?.id ?? null,
    lamp: lamp?.id ?? null,
    buy: buy?.id ?? null,
    square: square?.id ?? null,
    publicPlot: game.plots.find((p) => p.public)?.id ?? null,
    otherPlot: game.plots.find((p) => !p.public && p.id !== home.id && game.households.some((h) => h.plot === p.id))?.id ?? null,
    storeys: game.storeys,
  };
});
console.log(`home lot ${scene.home.id}, household ${scene.mine.join(',')}, ${scene.kinds.length} kinds of things at home, ${scene.storeys} storeys`);

/** The storey the game opened on: the one the first of the household stands on. */
const START_STOREY = (await state()).storey;
const key = (k) => ({ key: k });
const control = (name, ...a) => ({ control: name, args: a });
const script = [
  // Speed and pause. (Each speed for one step of the script only, and the game stands again: the town must not
  // move on between the steps.)
  key(' '), key('0'), key('3'), key(' '), key(' '), key('0'), key('4'), key('0'), key('2'), key('0'),
  // Who is looked at; follow; Escape's ladder down to the pause menu and out of it.
  key('Tab'), key('Tab'), key('Shift+Tab'), key('f'), key('Escape'), key('Escape'), key('Escape'), key('Escape'),
  // Walls, the town map, the journal, the overlay, storeys.
  key('w'), key('w'), key('w'), key('m'), key('j'), key('Escape'), key('m'), key('Escape'), key('F3'), key('F3'), key('PageUp'), key('PageUp'), key('PageDown'), key('PageDown'),
  // Build mode's tabs and tools.
  key('b'), key('c'), key('c'), key('v'), key('e'), key('Escape'), key('o'), key('o'), key('b'), key('l'),
  control('setBuildTool', 'paint'), control('setBuildTool', 'roof'), control('setBuildTool', 'stairs'), key('r'), key('Escape'), key('Escape'),
  // The catalog: a thing in hand, turned, put back; a thing at home picked up, put back, turned where it stands.
  ...(scene.buy ? [control('startPlacing', scene.buy), key('r'), key('Shift+R'), key('Shift+R'), control('cancelPlacing')] : []),
  ...(scene.square ? [control('startPlacing', scene.square), key('Shift+R'), key('Escape')] : []),
  ...(scene.movable !== null ? [control('startMoving', scene.movable), key('Escape'), key('r'), control('undo'), control('redo'), control('undo'), key('Escape')] : []),
  key('Escape'),
  // Going places, looking inside.
  ...(scene.publicPlot !== null ? [control('visit', scene.publicPlot), key('Escape'), control('goHome')] : []),
  ...(scene.otherPlot !== null ? [control('lookInside', scene.otherPlot), control('lookInside', null)] : []),
  // (The storey ends where the resident looked at next stands: the view follows them 8 s after a storey is chosen,
  // and a trace must not hang on when a frame fell.)
  control('setWallMode', 'cutaway'), control('setStorey', START_STOREY === 0 ? 1 : 0), control('setStorey', START_STOREY),
  control('frameHouse'), control('toggleJournal'), control('toggleJournal'), control('openPauseMenu'), key('Escape'),
  control('openPlanner'), { store: 'plannerOpen', value: false }, control('openPlanner', 'household'), { store: 'plannerOpen', value: false },
  // Orders: the pie menus of the things at home, a use, a lamp.
  control('inspect', scene.mine[0]),
  ...scene.kinds.map((o) => ({ click: 'thing', thing: o })),
  ...(scene.kinds[0] ? [{ click: 'thing', thing: scene.kinds[0] }, { use: true }] : []),
  ...(scene.lamp !== null ? [control('switchLamp', scene.lamp), control('switchLamp', scene.lamp)] : []),
  // Someone else on screen: what the one looked at may do with them. The floor: "Walk here".
  { click: 'sim' }, key('Escape'),
  { click: 'ground' }, { walk: true },
  key('Escape'), { click: 'ground' }, key('Escape'), key('Escape'), control('inspect', null),
];

await page.evaluate(() => window.__camera({ beta: 0.12, radius: 38 }));
await page.waitForTimeout(1500);
await posted();
const trace = { state: 'village', settings: SETTINGS, home: scene.home.id, pausedAt, start: await state(), steps: [] };
const canvas = await page.locator('canvas').first().boundingBox();
const within = (p) => p && p.x > 20 && p.y > 80 && p.x < canvas.width - 20 && p.y < canvas.height - 160;

for (const step of script) {
  let did = step;
  if (step.key) {
    await page.keyboard.press(step.key);
  } else if (step.control) {
    await page.evaluate(({ name, a }) => void window.__controls[name](...a), { name: step.control, a: step.args });
  } else if (step.store) {
    await page.evaluate(async ({ name, value }) => void ((await import('/src/ui/state.svelte.ts')).game[name] = value), { name: step.store, value: step.value });
  } else if (step.use) {
    // The first use of the open menu that isn't greyed out.
    const picked = await page.evaluate(async () => {
      const { game } = await import('/src/ui/state.svelte.ts');
      const item = game.menu?.items.find((i) => i.index >= 0 && !i.disabled);
      if (!game.menu || !item) return null;
      const use = [game.menu.objectId, item.index];
      window.__controls.useObject(...use);
      return use;
    });
    if (!picked) continue;
    did = { control: 'useObject', args: picked };
  } else if (step.walk) {
    // The floor's menu: its "Walk here".
    const to = await page.evaluate(async () => {
      const { game } = await import('/src/ui/state.svelte.ts');
      const g = game.menu?.ground;
      if (!g) return null;
      window.__controls.walkTo(g.sim, g.x, g.z);
      return [g.sim, g.x, g.z];
    });
    if (!to) continue;
    did = { control: 'walkTo', args: to };
  } else if (step.click) {
    const at = await page.evaluate(async (s) => {
      if (s.click === 'thing') return window.__osw.project(s.thing.x + s.thing.w / 2, 0.4, s.thing.z + s.thing.d / 2);
      if (s.click === 'sim') {
        // The first resident drawn in the middle of the picture who isn't the one looked at.
        const { game } = await import('/src/ui/state.svelte.ts');
        for (const sim of game.sims) {
          const at = sim.id === game.inspected ? null : window.__osw.simScreen(sim.id);
          if (at && at.x > 200 && at.y > 150 && at.x < innerWidth - 200 && at.y < innerHeight - 250) return at;
        }
        return null;
      }
      // (A spot of the garden's lawn, on the ground whatever storey is in view.)
      const home = await window.__osw.home();
      return window.__osw.project(home.x + 1.5, 0, home.z + home.d - 1.5);
    }, step);
    if (!within(at)) continue;
    // What the click meets, as the renderer says in the frame it is clicked in: the Rust replay hands its session
    // the same pick (`Seen::pick`, `building_at`), and the resident under it, if the click chose one.
    const before = await state();
    const met = await page.evaluate(({ x, y }) => {
      const r = window.__osw.renderer;
      const p = r.pick(x, y);
      return { object: p.objectId ?? null, item: p.itemId ?? null, ground: p.ground ? [p.ground.x, p.ground.z] : null, building: r.buildingAt(x, y)?.plot ?? null };
    }, at);
    await page.mouse.click(canvas.x + at.x, canvas.y + at.y);
    await settle();
    const s = await state();
    const sim = s.socialMenu ? s.socialMenu.target : s.inspected !== before.inspected && s.inspected !== null ? s.inspected : null;
    // (The floor's menu says the point the session's own pick met: a frame on, the camera has moved a hair.)
    const ground = s.menu?.ground ? [s.menu.ground.x, s.menu.ground.z] : met.ground;
    did = { click: [at.x, at.y], hit: { ...met, ground, sim } };
  }
  await settle();
  // (`at`: the snapshot's minute of the day, exact to the tick: how far the town had run when the step was read.)
  trace.steps.push({ do: did, sent: await posted(), state: await state(), at: await page.evaluate(() => window.__osw.snapshotMinute()) });
}

mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify(trace, null, 1) + '\n');
const errors = logs.filter((l) => l.startsWith('pageerror'));
console.log(`${trace.steps.length} steps written to ${out}${errors.length ? `\n${errors.join('\n')}` : ''}`);
await browser.close();
server.stop?.();
process.exit(errors.length ? 1 : 0);
