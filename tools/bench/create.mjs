#!/usr/bin/env bun
/**
 * Pictures of a new game's first four steps as a player gets there: the main menu, "New game", step 1's
 * land made and built, then shot at each size (`--sizes`) on each renderer (`--renderers`): the land's
 * view, the side panel, the way on and the figures. At the narrowest size, also the panel scrolled to
 * its end. Then, at the first size, an arrow key in the place grid (down a row: another place) and the
 * making panel while that land is made. Then "Lay out the streets →": step 2's proposed layout on that
 * land (its making panel shot meanwhile), shot at each size the same way. Then "Build the town →": step
 * 3's town built from the layout, shot at each size, its high street close (`closeTo`), and "Build again"
 * with its high street close from two sides. Then "Choose a household →":
 * step 4's households offered as cards, shot at each size once the portraits in view are drawn (the
 * narrowest with its cards scrolled to their end), then at the first size with a card chosen (the
 * camera on its area) and after "Show others".
 *
 * The stream pill (as on a first visit, while models still come) is put up for each shot's checks of the UI over the
 * town, then taken down again before the shot: the shots show the page's own (none once the game's data has all come),
 * and each says how far the page's own stream is (`stream n/m`), so a stream that stops short shows in the log.
 *
 * With `--shots …,layout`, in step 2, a scripted session in the layout editor (`--layout zones,streets`): the zone
 * brush (`zones`: a stroke of homes beside a street, the frames meanwhile, undone and painted again; zones painted
 * far from any street, hatched; a stroke erased; Clear zones and its undo), then the Street tool (`streets`, below):
 * a street drawn shows as a road at once, a refused bend says why; then "Move the town" (`move`): its box's ghost under
 * the pointer over open land, Escape puts it down, a click asks first while the layout has edits ("Keep my layout"
 * keeps it), then lays the streets out again round the spot (how long that took said). Each step shot at the edit
 * sizes.
 *
 * With `--shots …,edit`, between steps 3 and 4, a scripted edit session in step 3's town editor
 * (`web/src/ui/townedit/`), each step shot at the edit sizes (`--edit-sizes`): a lot picked, removed,
 * the removal undone, a home put down, a building of flats put down close (what it is said as its ghost
 * follows the pointer), a lot dragged elsewhere, a park made another public place, a
 * street renamed, then a street removed with its lots. It measures the frames while the Lot tool's
 * ghost follows the pointer, and each edit's way to the town built again (the pause, the settle, the
 * town shown: the editor's own timings), and says them (`create: edit …`). Then the Street tool: a
 * street drawn by clicks across open land from one road to another (the frames and the editor's own
 * work per pointer move while its ghost follows the pointer, and `drawStreet`'s own time, the one
 * the tool asks once the pointer rests), a one-way street drawn with arrows along its ghost and then made an
 * avenue from its card (what is in its way cleared), one over the water on a bridge if the world has a crossing
 * on screen, a refused tight bend, a stretch too steep if the land has one on screen, and a street
 * being drawn taken back a point (Backspace) and dropped (Esc).
 *
 * Then build-up (`--edit …,buildup`): a main-town street built up from its card (homes and the town's
 * buildings), a village's street built up with both, its buildings cleared, a civic place the village
 * lacks put down with the Lot tool, and a street drawn with the Street tool's "Along it" left as it
 * is (both in the main town); each checked by what the plan gained or lost, and shot.
 * Then villages (`--edit …,villages`): a village put down with the Village tool, dragged elsewhere,
 * removed from its card and the removal undone (`villageSession`). After it, back to step 2 and on again: the town
 * as tweaked kept (its edits and its key the same).
 *
 * Besides the pictures it checks what it can by measure, and says so (`create: …`): the side panel,
 * the way on and the figures clear of the stream pill (if it is up) and of every lot tag shown; the arrow
 * key chose the place a row down and moved the focus there; each step says it is that step of 5; step 4
 * offers 10 to 30 households (all of them in a smaller town), draws every portrait (how long
 * that took, and how many), and "Show others" offers others.
 *
 *   bun tools/bench/create.mjs [options]
 *     --sizes 2380x1546,1920x1080,740x1000   window sizes (CSS px)
 *     --renderers webgpu,webgl               the page's renderer (`?renderer=webgl`)
 *     --seed 7                               the page's Math.random seed (the same world in every run; the Rust
 *                                            client's New game dice by `?random=`, drawn the same way)
 *     --world country --options town=city    step 1's place and options (the URL's `?world=`, `?options=`)
 *     --code river-mhs-k2x9q                 the world's code instead (the URL's `?code=`; a bare number: the land's seed);
 *                                            after step 1's arrow key it is typed back into the code field, so step 2
 *                                            lays out the same world on either client (the new place's seed is each
 *                                            client's own dice: the TS's its page's Math.random)
 *     --shots 1,2,3,4                        the steps shot (`5`: step 5 after the third card's Play, once) (the others only gone through); `layout`: step 2's layout
 *                                            session; `edit`: step 3's edit session; `lot` (with `5`): step 5's first house for
 *                                            sale in the list chosen and shot, then with "An empty lot", then as the house
 *                                            with another garden size (each once the stage has drawn it again: U-07R);
 *                                            `--home <address>` that house (the same on both clients for a pair)
 *     --stay                                 step 1's place kept as given (no arrow key down the place grid: a place's
 *                                            own options would replace `--options`; the village edits want a large land)
 *     --edit-sizes 1920x1080,740x1000        the edit session's shots' sizes (it runs at the first)
 *     --layout zones,streets                 the layout session's parts: the zone brush, the Street tool (`move`: Move
 *                                            the town, last; asked for alone, as it lays the town out elsewhere)
 *     --edit lots,buildup,villages           the edit session's parts: the lot edits above, build-up, villages (`streets`:
 *                                            the Street tool there too)
 *     --keep-place                           no arrow key in step 1's place grid: the place asked for (`--code`) kept
 *     --thread main                          `--client rs`: the client on the page's main thread (default its worker)
 *     --wind 12                              the wind's clock held at 12 s on either client (`?wind=`, a dev page or a bench
 *                                            build): the grass's gusts and the plants' sway in the same places in both
 *                                            clients' pictures (default: each page's own clock)
 *     --query 'diag=albedo'                  more URL flags for the page, either client (a pass left out to compare)
 *     --draft                                step 3's town as the generator built it (`__townEditor.draft`) into
 *                                            `<out>/draft.json`, to compare the two clients' towns (`--shots` as wanted)
 *     --headed                               in a window (default headless: the real GPU either way)
 *     --port 5184 | --url <u>                a dev server on the port (started if none answers), or one already running
 *     --out <dir>                            default bench-results/create-<time>/
 *
 * Needs Playwright like render.mjs (`PLAYWRIGHT=<path to playwright/index.mjs>`).
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { benchContext, CLIENT, devServer, launch, ROOT, seeded } from './lib/browser.mjs';
import { worldFlags } from './worldFlags.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined && !args[i + 1].startsWith('--') ? args[i + 1] : fallback;
};
const has = (name) => args.includes(`--${name}`);

const sizes = flag('sizes', '2380x1546,1920x1080,740x1000')
  .split(',')
  .map((s) => s.split('x').map(Number))
  .map(([width, height]) => ({ width, height }));
// (The Rust client is WebGPU only.)
const renderers = flag('renderers', CLIENT === 'rs' ? 'webgpu' : 'webgpu,webgl').split(',');
const seed = Number(flag('seed', '7'));
// (None given: step 1 as a player gets it, the URL without them.)
const made = worldFlags(flag, null);
const code = flag('code', null);
const shots = new Set(flag('shots', '1,2,3,4').split(','));
const editSizes = flag('edit-sizes', '1920x1080,740x1000')
  .split(',')
  .map((s) => s.split('x').map(Number))
  .map(([width, height]) => ({ width, height }));
const editParts = new Set(flag('edit', 'lots,buildup,villages').split(','));
const layoutParts = new Set(flag('layout', 'zones,streets').split(','));
// (`--wind <s>`: the wind's clock held on either client, `?wind=`: the gusts in the same places on both pictures.)
const wind = flag('wind', null);
const worldQuery = [made.world ? `world=${made.world}` : '', made.query ? `options=${made.query}` : '', code ? `code=${encodeURIComponent(code)}` : '', wind !== null ? `wind=${Number(wind)}` : '', flag('query', '')];
const port = Number(flag('port', '5184'));
const stamp = new Date().toISOString().replace(/\.\d+Z$/, '').replace(/[:T]/g, '-');
const out = flag('out', join(ROOT, 'bench-results', `create-${stamp}`));
mkdirSync(out, { recursive: true });

const { url: base, stop } = await devServer({ url: flag('url', null), port });
/**
 * `--client rs`: the Rust client's page (`/rs/`, a bench build: `cargo client-loader --dev --bench`), its models from
 * `cargo assets`' output (web/.assets/out) as `rs-newgame.mjs` serves them. Its stage (steps 3 to 5) is moved by the
 * player's own drags, wheel and Home key (`closeToRs`); what reads the TS's internals (`__townEditor`, the stream's state)
 * is skipped and said.
 */
const rs = CLIENT === 'rs';
const files = rs
  ? Bun.serve({
      port: 0,
      fetch(request) {
        const path = decodeURIComponent(new URL(request.url).pathname);
        const file = Bun.file(join(ROOT, 'web/.assets/out', path));
        const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
        return !path.includes('..') && file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
      },
    })
  : null;

/** A step's world made and built: its way on (`label`, a pattern) can be pressed. */
const enabled = (page, label) => page.waitForFunction((src) => [...document.querySelectorAll('button')].some((b) => new RegExp(src).test(b.textContent ?? '') && !b.disabled), label.source, { timeout: 120_000, polling: 100 });
/** Step 1's land made and built: "Lay out the streets" can be pressed. */
const ready = (page) => enabled(page, /Lay out the streets/);
/** Step 2's layout proposed and shown: "Build the town" can be pressed. */
const layoutReady = (page) => enabled(page, /Build the town/);
/** Step 3's town built and shown: "Choose a household" can be pressed. */
const townReady = (page) => enabled(page, /Choose a household/);
/** The step's eyebrow ("Step 2 of 5 · Streets & zones"). */
const eyebrowOf = (page) => page.evaluate(() => document.querySelector('.side .head .eyebrow')?.textContent ?? '');

/**
 * What overlaps on screen now: the UI over the town (the side panel, or its two parts when narrow; the
 * way on; the stats) against the stream pill and each lot tag shown. Returns one line per overlap.
 */
function overlaps() {
  const rect = (el) => {
    const r = el.getBoundingClientRect();
    return r.width && r.height ? { l: r.left, t: r.top, r: r.right, b: r.bottom } : null;
  };
  const hit = (a, b) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;
  const panels = [...document.querySelectorAll('.side, .side .head, .side .panel, .view .actions .btn, .view .stats span, .view .offer')].map((el) => ({ name: el.className.split(' ')[0] || el.tagName, r: rect(el) })).filter((p) => p.r);
  const found = [];
  const stream = document.querySelector('.stream');
  const pill = stream && rect(stream);
  if (pill) for (const p of panels) if (hit(p.r, pill)) found.push(`the stream pill over .${p.name}`);
  for (const tag of document.querySelectorAll('.tags .pin')) {
    if (getComputedStyle(tag).visibility === 'hidden') continue;
    const t = tag.firstElementChild && rect(tag.firstElementChild);
    if (!t) continue;
    for (const p of panels) if (hit(p.r, t)) found.push(`the tag "${tag.textContent?.trim().slice(0, 30)}" over .${p.name}`);
  }
  return found;
}

/**
 * In the page: helpers for the edit session (`window.__bench`), over the town editor (`window.__townEditor`, dev only)
 * and the step's town: where a thing of the plan is on screen (a point the stage itself is under, no panel over it),
 * frames counted while the pointer moves.
 */
function benchHelpers() {
  return (async () => {
    const [{ app }, { menuScene }, lots, streets, town, pickMod, live, buildup, villages, layoutApi, uses, streetTool] = await Promise.all([
      import('/src/ui/app.svelte.ts'),
      import('/src/game/menuScene.ts'),
      import('/src/game/edit/lots.ts'),
      import('/src/game/edit/streets.ts'),
      import('/src/game/town.ts'),
      import('/src/ui/townedit/pick.ts'),
      import('/src/ui/townedit/streetLive.ts'),
      import('/src/game/edit/buildup.ts'),
      import('/src/game/edit/villages.ts'),
      import('/src/ui/townedit/layoutApi.ts'),
      import('/src/game/uses.ts'),
      import('/src/ui/townedit/streetTool.ts'),
    ]);
    const t = await town.loadTemplates();
    const ed = () => window.__townEditor;
    const plan = () => ed().draft;
    /** A ground point (m) on screen (CSS px), at the land's height there; null if no stage is under it. */
    const screen = (x, z) => {
      const out = { x: 0, y: 0 };
      let y = 0;
      for (let k = 0; k < 3; k++) {
        if (!menuScene.project(x, y, z, out)) return null;
        const g = menuScene.landAt(out.x, out.y);
        if (!g) break;
        y = g.y;
      }
      const el = document.elementFromPoint(out.x, out.y);
      return el?.classList.contains('stage') ? { x: out.x, y: out.y } : null;
    };
    const centre = (s) => {
      const r = town.plotRect(t, s);
      return [r.x + r.w / 2, r.z + r.d / 2];
    };
    const pointAt = (pts, s) => {
      let at = 0;
      for (let i = 0; i + 1 < pts.length; i++) {
        const l = Math.hypot(pts[i + 1][0] - pts[i][0], pts[i + 1][1] - pts[i][1]);
        if (at + l >= s) {
          const f = (s - at) / (l || 1);
          return [pts[i][0] + (pts[i + 1][0] - pts[i][0]) * f, pts[i][1] + (pts[i + 1][1] - pts[i][1]) * f];
        }
        at += l;
      }
      return pts[pts.length - 1];
    };
    const length = (pts) => pts.reduce((a, p, i) => (i ? a + Math.hypot(p[0] - pts[i - 1][0], p[1] - pts[i - 1][1]) : 0), 0);
    let frames = null;
    window.__bench = {
      /** A lot of the main town of kind `kind` ('home', 'park') on screen: its slot and point. */
      lot(kind, skip = 0) {
        const d = plan();
        const ok = (s) => (kind === 'home' ? s.kind === 'house' && s.lot !== 'farm' && s.lot !== 'terrace' : s.kind === kind) && (s.area ?? 0) === 0;
        let n = 0;
        for (const s of d.slots) {
          if (!ok(s)) continue;
          const p = screen(...centre(s));
          if (p && n++ >= skip) return { slot: s.index, name: s.name, ...p };
        }
        return null;
      },
      /** A road of the main town on screen (its middle), and what removing it takes: one taking homes (`withLots`) or none. */
      road(withLots) {
        const d = plan();
        for (const [i, r] of d.roads.entries()) {
          if (r.kind === 'trail' || r.bridge || (r.area ?? -1) !== 0) continue;
          const goes = streets.whatGoes(d, t, i);
          if (withLots !== undefined && ('refused' in goes || (goes.lots.length > 0) !== withLots)) continue;
          const L = length(r.points);
          for (const f of [0.5, 0.35, 0.65, 0.2, 0.8]) {
            const p = screen(...pointAt(r.points, L * f));
            if (!p) continue;
            const picked = pickMod.pick(d, t, ...pointAt(r.points, L * f));
            if (picked?.kind === 'road' && picked.road === i) return { road: i, name: r.name, lots: 'refused' in goes ? 0 : goes.lots.length, ...p };
          }
        }
        return null;
      },
      /** Where a lot of `what` (a `LotChoice`, or `{ slot }` to move one) may go along the roads (the main town's first, then the rest): points on screen of the lots' middles, in turn. */
      spots(what, most = 12) {
        const d = plan();
        const out = [];
        const order = d.roads.map((r, i) => i).sort((a, b) => ((d.roads[a].area ?? 9) === 0 ? 0 : 1) - ((d.roads[b].area ?? 9) === 0 ? 0 : 1));
        for (const i of order) {
          const r = d.roads[i];
          if (r.kind === 'trail' || r.bridge) continue;
          const L = length(r.points);
          for (let s = 8; s < L - 8 && out.length < most; s += 7) {
            for (const side of [1, -1]) {
              const fit = lots.canPlace(d, t, { road: i, s, side }, what, 1);
              if ('refused' in fit) continue;
              const p = screen(fit.x + fit.w / 2, fit.z + fit.d / 2);
              if (p) out.push({ ...p, gx: fit.x + fit.w / 2, gz: fit.z + fit.d / 2 });
            }
          }
        }
        return out;
      },
      /**
       * A street for the Street tool to draw, off a road, square to it, on screen: `join` (across open land to another
       * road, nothing in its way, no bridge; `join-any`: clearing what is in its way), `bridge` (over the water on a bridge), `tight` (a bend tighter than 9 m)
       * or `steep` (a stretch too steep, nothing else wrong); `area`: a street of that area only. Its ground points and their screen points (the last on
       * the road it reaches), and `drawStreet`'s own time on it.
       */
      stroke(what, skip = 0, area) {
        const d = plan();
        /** Steep ones found, the reddest first (the likelier the settle refuses it). */
        const found = [];
        const red = (v) => v.stretches.filter((x) => x.tone === 'bad').reduce((a, x) => a + x.to - x.from, 0);
        const order = d.roads.map((r, i) => i).sort((a, b) => ((d.roads[a].area ?? 9) === 0 ? 0 : 1) - ((d.roads[b].area ?? 9) === 0 ? 0 : 1));
        const add = (p, v, k) => [p[0] + v[0] * k, p[1] + v[1] * k];
        /**
         * The points the Street tool takes from clicks at `screens`, its magnet pulling them as it does (`pullAt`: the
         * first always, a later one where the street through it is not refused); null where it would pull a later one
         * (onto a road: the street would end there, short of the bend tried) or two clicks would make a double click.
         */
        const asClicked = (screens) => {
          const pts = [];
          for (const [k, p] of screens.entries()) {
            if (k && Math.hypot(p.x - screens[k - 1].x, p.y - screens[k - 1].y) < 10) return null;
            const [g, a, b] = [ed().ground(p.x, p.y), ed().ground(p.x - 4, p.y), ed().ground(p.x + 4, p.y)];
            if (!g || !a || !b) return null;
            const perPx = ed().scale?.(p.x, p.y) ?? Math.hypot(b.x - a.x, b.z - a.z) / 8;
            const pull = streetTool.pullAt(d, [g.x, g.z], streetTool.pullReach(perPx), 'street', k ? pts[0] : undefined);
            if (k && pull.pull && !live.liveStreet(d, t, [...pts, pull.at], { kind: 'street' }).why) return null;
            pts.push(k ? [g.x, g.z] : pull.at);
          }
          return pts;
        };
        /** The live street through `pts` if it is what is wanted (`drawStreet`'s own time on it, `ms`, for a street drawn), else null. */
        const judge = (pts) => {
          const v = live.liveStreet(d, t, pts, { kind: 'street' });
          if (area !== undefined && v.area !== area) return null;
          if (what === 'tight') return v.why === 'it bends tighter than 9 m' ? v : null;
          if (what === 'steep') {
            // (One that may be drawn, a street to another road or a short dead end, for the settle to refuse.)
            if (!v.steep || v.why || v.bridges.length || (v.open && !v.reached)) return null;
            const e = live.verdictOf(d, t, ed().content, pts, { kind: 'street' }, 1);
            return 'draft' in e ? v : null;
          }
          if (v.why || !v.reached || v.end?.kind !== 'join' || (what === 'bridge') !== v.bridges.length > 0) return null;
          // (`join-any`: a street to another road that may clear what is in its way, where none runs over open land.)
          const t0 = performance.now();
          const e = live.verdictOf(d, t, ed().content, pts, { kind: 'street' }, 1);
          const ms = performance.now() - t0;
          return 'draft' in e && (what !== 'join' || e.cleared.lots.length === 0) ? { ...v, ms } : null;
        };
        for (const i of order) {
          const r = d.roads[i];
          if (r.kind === 'trail' || r.bridge) continue;
          const L = length(r.points);
          for (let s = 20; s < L - 20; s += 9) {
            const p = pointAt(r.points, s);
            const q = pointAt(r.points, s + 1);
            const l = Math.hypot(q[0] - p[0], q[1] - p[1]) || 1;
            const tq = [(q[0] - p[0]) / l, (q[1] - p[1]) / l];
            for (const side of [1, -1]) {
              const n = [-tq[1] * side, tq[0] * side];
              const from = add(p, n, r.width / 2 + 3);
              const lens = what === 'steep' ? [30, 40, 60, 90, 120, 160, 200] : [60, 90, 120, 160, 200, 260, 320];
              // (A tight bend: out square to the road, a step 9 m aside and back in line 16 m on; out far enough for the
              // magnet to leave its points where they are clicked, `asClicked`.)
              const tries = what === 'tight' ? [34, 50, 70, 90].map((out) => [from, add(from, n, out), add(add(from, n, out), tq, 9), add(from, n, out + 16)]) : lens.map((len) => [from, add(from, n, len)]);
              for (const tried of tries) {
                const v = judge(tried);
                if (!v) continue;
                // (A line that reaches a road ends on it: the last click where the line drawn meets that road. The clicks
                // are judged again from the ground under their screen points, as the tool will have them.)
                let clicks = tried;
                if (what === 'join' || what === 'join-any' || what === 'bridge' || (what === 'steep' && v.reached)) {
                  const [a, b] = tried;
                  const e = v.line[v.line.length - 1];
                  const u = [b[0] - a[0], b[1] - a[1]];
                  const f = ((e[0] - a[0]) * u[0] + (e[1] - a[1]) * u[1]) / (u[0] * u[0] + u[1] * u[1]);
                  const end = add(a, u, f);
                  clicks = [a, add(a, u, f / 2), end];
                }
                const screens = clicks.map((g) => screen(g[0], g[1]));
                if (screens.some((x) => !x)) continue;
                const back =
                  what === 'tight'
                    ? asClicked(screens)
                    : screens.map((p) => {
                        const g = ed().ground(p.x, p.y);
                        return [g.x, g.z];
                      });
                const w = back && judge(back);
                if (!w) continue;
                if (what === 'steep') {
                  found.push({ red: red(w), road: r.name, ground: back, screens, slope: w.slope, reached: w.reached });
                  if (found.length >= 40) break;
                  continue;
                }
                return { road: r.name, ground: back, screens, verdictMs: w.ms ?? null, bridges: w.bridges, why: w.why, slope: w.slope, reached: w.reached };
              }
            }
          }
        }
        found.sort((a, b) => b.red - a.red);
        return found[skip] ?? null;
      },
      /**
       * A road to build up on screen (`where`: `town`, the main town's; `village`, a village's): of the first few that
       * may be built up, the one whose build-up (`mode`), once its buildings are cleared, adds the most buildings; its
       * point, and what it would add.
       */
      buildable(where, mode) {
        const d = plan();
        let best = null;
        let tried = 0;
        for (const [i, r] of d.roads.entries()) {
          const a = buildup.areaOfRoad(d, i);
          if ((where === 'town' ? a !== 0 : a < 1) || buildup.notBuilt(d, i)) continue;
          const L = length(r.points);
          let at = null;
          for (const f of [0.5, 0.35, 0.65, 0.2, 0.8]) {
            const g = pointAt(r.points, L * f);
            const p = screen(...g);
            const picked = p && pickMod.pick(d, t, ...g);
            if (picked?.kind === 'road' && picked.road === i) {
              at = p;
              break;
            }
          }
          if (!at) continue;
          const c = buildup.clearBuildings(d, t, i);
          const bare = 'draft' in c ? c.draft : d;
          const e = buildup.buildUp(bare, t, ed().content, { road: i, mode, seed: 1 });
          if ('refused' in e) continue;
          const adds = { buildings: buildup.buildingsOn(e.draft, t, i).length - buildup.buildingsOn(bare, t, i).length, homes: e.draft.slots.length - bare.slots.length };
          if (!best || adds.buildings > best.buildings) best = { road: i, name: r.name, area: a, ...adds, ...at };
          if (++tried >= 14) break;
        }
        return best;
      },
      /** Points on screen along a village's streets where the Lot tool's civic place (the first the village lacks) may go: each with its village. */
      civicSpots(most = 30) {
        const d = plan();
        const out = [];
        for (const [i, r] of d.roads.entries()) {
          const a = buildup.areaOfRoad(d, i);
          if (a < 1 || buildup.notBuilt(d, i)) continue;
          const [first] = buildup.civicOffered(d, a);
          if (!first) continue;
          const L = length(r.points);
          for (let s = 10; s < L - 10 && out.length < most; s += 3) {
            for (const side of [1, -1]) {
              const e = buildup.addCivic(d, t, ed().content, { civic: first.civic, road: i, s, side, seed: 1 });
              if ('refused' in e) continue;
              // (A civic place is a lot of its own: the last one.)
              const lot = town.plotRect(t, e.draft.slots[e.draft.slots.length - 1]);
              const c = [lot.x + lot.w / 2, lot.z + lot.d / 2];
              // (The pointer by the road, a little out from it on that side: where a home's ghost is aimed too.)
              const g = pointAt(r.points, s);
              const p = screen((g[0] + c[0]) / 2, (g[1] + c[1]) / 2);
              if (p) out.push({ ...p, area: a, village: d.open.areas[a].name, civic: first.label });
            }
          }
        }
        return out;
      },
      /** Where a village may be put down (`canPlaceVillage`, a 20 m grid), on screen, the nearest the middle of the view first; and how long each test took (ms). */
      villageSpots(swap = false) {
        const d = plan();
        const out = [];
        const t0 = performance.now();
        let [n, fits] = [0, 0];
        for (let z = 60; z < d.depth - 60; z += 20) {
          for (let x = 60; x < d.width - 60; x += 20) {
            n++;
            if ('refused' in villages.canPlaceVillage(d, t, { x, z, swap })) continue;
            fits++;
            const p = screen(x, z);
            if (p) out.push({ ...p, gx: x, gz: z });
          }
        }
        const each = (performance.now() - t0) / n;
        const [cx, cy] = [innerWidth / 2, innerHeight / 2];
        out.sort((a, b) => Math.hypot(a.x - cx, a.y - cy) - Math.hypot(b.x - cx, b.y - cy));
        return { spots: out.slice(0, 16), each, fits, world: `${d.world?.kind} ${d.width} m, ${d.open?.areas.length} areas` };
      },
      /** Village `area` on screen: a point in its box the Village tool picks it at (no lot or road there), and the ground there. */
      village(area) {
        const d = plan();
        const a = d.open?.areas[area];
        if (!a) return null;
        for (const fz of [0.5, 0.3, 0.7, 0.15, 0.85]) {
          for (const fx of [0.5, 0.3, 0.7, 0.15, 0.85]) {
            const [gx, gz] = [a.x + a.w * fx, a.z + a.d * fz];
            const picked = pickMod.pick(d, t, gx, gz);
            if (picked?.kind !== 'village' || picked.area !== area) continue;
            const p = screen(gx, gz);
            if (p) return { ...p, gx, gz, name: a.name };
          }
        }
        return null;
      },
      /** Where village `area`, taken at ground point (`gx`, `gz`), may be dragged to (`canMoveVillage`): points on screen, the nearest first. */
      villageMoves(area, gx, gz) {
        const d = plan();
        const out = [];
        for (let k = 6; k <= 24 && out.length < 8; k += 2) {
          for (const [ux, uz] of [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [-1, 1], [1, -1], [-1, -1]]) {
            const [dx, dz] = [ux * k * 10, uz * k * 10];
            if ('refused' in villages.canMoveVillage(d, t, area, dx, dz)) continue;
            const p = screen(gx + dx, gz + dz);
            if (p) out.push({ ...p, dx, dz });
          }
        }
        return out;
      },
      /**
       * A stroke for the zone brush on screen: along a main-town road's side (`beside`, `off` m from its kerb), else
       * out in the open, at least `far` m from every road (dry land, no zone there yet). Its ground and screen points.
       */
      zoneStroke(kind, off = 14, far = 46) {
        const d = plan();
        const dist = layoutApi.roadReach(d);
        const layer = layoutApi.layerOf(d);
        const cells = uses.unpackUses(layer);
        const cellOf = (x, z) => Math.floor(z / uses.USE_CELL) * layer.cols + Math.floor(x / uses.USE_CELL);
        // (Dry and off the roads: a dab there paints its cell.)
        const dry = (x, z) => 'draft' in layoutApi.paintUses(d, [{ x, z, size: 4 }], 'homes');
        if (kind === 'beside') {
          const order = d.roads.map((r, i) => i).sort((a, b) => ((d.roads[a].area ?? 9) === 0 ? 0 : 1) - ((d.roads[b].area ?? 9) === 0 ? 0 : 1));
          for (const i of order) {
            const r = d.roads[i];
            if (r.kind === 'trail' || r.bridge) continue;
            const L = length(r.points);
            for (let s = 20; s + 60 < L; s += 15) {
              for (const side of [1, -1]) {
                const ground = [0, 20, 40, 60].map((k) => {
                  const p = pointAt(r.points, s + k);
                  const q = pointAt(r.points, s + k + 1);
                  const l = Math.hypot(q[0] - p[0], q[1] - p[1]) || 1;
                  const o = r.width / 2 + off;
                  return [p[0] - ((q[1] - p[1]) / l) * o * side, p[1] + ((q[0] - p[0]) / l) * o * side];
                });
                if (ground.some(([x, z]) => cells[cellOf(x, z)] || dist[cellOf(x, z)] > 30 || !dry(x, z))) continue;
                const screens = ground.map(([x, z]) => screen(x, z));
                if (screens.every(Boolean)) return { road: r.name, ground, screens };
              }
            }
          }
          return null;
        }
        for (let z = 40; z < d.depth - 40; z += 12) {
          for (let x = 40; x < d.width - 80; x += 12) {
            const ground = [0, 15, 30].map((k) => [x + k, z]);
            if (ground.some(([gx, gz]) => dist[cellOf(gx, gz)] < far || cells[cellOf(gx, gz)] || !dry(gx, gz))) continue;
            const screens = ground.map(([gx, gz]) => screen(gx, gz));
            if (screens.every(Boolean)) return { ground, screens };
          }
        }
        return null;
      },
      /** The plan's zones: cells of each use, the cells hatched (too far from a street), the summary. */
      zones() {
        const d = plan();
        const cells = d.open?.uses ? uses.unpackUses(d.open.uses) : new Uint8Array(0);
        const count = [0, 0, 0, 0, 0, 0];
        for (const c of cells) count[c]++;
        const hatched = layoutApi.hatched(d);
        return { zoned: count.slice(1).reduce((a, b) => a + b, 0), homes: count[1], hatched: hatched ? hatched.reduce((a, b) => a + b, 0) : 0, summary: layoutApi.summaryLine(layoutApi.usesSummary(d)), hash: uses.usesHash(d.open?.uses) };
      },
      /** How many of the town's buildings (`buildup.ts` `isTownBuilding`: flats, terraces, compact places...), places and lots the plan has. */
      built() {
        const d = plan();
        return { buildings: d.slots.filter(buildup.isTownBuilding).length, places: d.open?.places?.length ?? 0, lots: d.slots.length };
      },
      /** The page's frames from now (their gaps, ms) until `stop`: the 50th, 95th percentiles and the longest. */
      startFrames() {
        frames = [];
        let last = performance.now();
        const tick = (now) => {
          if (!frames) return;
          frames.push(now - last);
          last = now;
          requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      },
      stopFrames() {
        const f = (frames ?? []).slice(1).sort((a, b) => a - b);
        frames = null;
        const q = (k) => f[Math.min(f.length - 1, Math.floor(f.length * k))] ?? 0;
        return { frames: f.length, p50: q(0.5), p95: q(0.95), max: f[f.length - 1] ?? 0 };
      },
      /** The editor: what it says, whether it is settling, the settles' timings, the Problems list. */
      state() {
        const e = ed();
        const areas = e.draft.open?.areas ?? [];
        const target = e.step === 'layout' ? app.layout : app.world;
        const shown = target?.draft?.open?.areas ?? [];
        return { step: e.step, hint: e.hintText, note: e.note, settling: e.settling, timings: [...e.timings], blocking: e.issues.blocking.map((i) => i.text), warnings: e.issues.warnings.length, edits: e.edits, selected: e.selected, slots: e.draft.slots.length, roads: e.draft.roads.length, areas: areas.map((a) => ({ name: a.name, x: a.x, z: a.z })), shownAreas: shown.length, edited: target?.edited, worldKey: app.world?.key ?? null, layoutEdits: app.layout?.history?.edits ?? null, layoutRoads: app.layout ? (app.layout.history?.draft ?? app.layout.plan ?? app.layout.proposal.plan).roads.length : null };
      },
    };
    return true;
  })();
}

/**
 * Until the editor is no longer settling (the town brought up to date with the edits), polled from here: a
 * `waitForFunction` with an async predicate takes its Promise for a truthy answer and returns at once. False after
 * `ms`.
 */
async function untilSettled(page, ms = 60_000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    const settling = await page.evaluate(async () => await (window.__townEditor.settling?.call?.(window.__townEditor) ?? window.__townEditor.settling));
    if (!settling) return true;
    await page.waitForTimeout(50);
  }
  return false;
}

/**
 * `benchHelpers` on the Rust client (`--client rs`): the same `window.__bench`, each helper worked out in the client
 * over the editor's plan (`__townEditor.bench(name, args)`, U-07D), the frames the client's own (`startFrames`,
 * `stopFrames`).
 */
function benchHelpersRs() {
  const ed = window.__townEditor;
  const call = (name) => (...args) => ed.bench(name, args);
  window.__bench = Object.fromEntries(['lot', 'road', 'spots', 'stroke', 'buildable', 'civicSpots', 'villageSpots', 'village', 'villageMoves', 'zoneStroke', 'zones', 'built'].map((n) => [n, call(n)]));
  Object.assign(window.__bench, { startFrames: () => ed.startFrames(), stopFrames: () => ed.stopFrames(), state: () => ed.state() });
  return true;
}

/**
 * The editor's own work per pointer move over `points` (the tool in hand's `hover`, timed in the page; the Rust client
 * times its own: `__townEditor.hover`).
 */
const hoverWork = (page, points) =>
  page.evaluate(
    async ([pts, rs]) => {
      if (rs) return window.__townEditor.hover(pts);
      const tool = window.__townEditor.stageTool;
      const times = [];
      for (let k = 0; k < 5; k++)
        for (const p of pts) {
          const t0 = performance.now();
          tool.hover(p.x + k, p.y);
          times.push(performance.now() - t0);
        }
      times.sort((a, b) => a - b);
      const q = (k) => times[Math.min(times.length - 1, Math.floor(times.length * k))] ?? 0;
      return { each: times.reduce((a, b) => a + b, 0) / (times.length || 1), median: q(0.5), p95: q(0.95), max: times[times.length - 1] ?? 0 };
    },
    [points, rs],
  );

/**
 * A scripted session in the step's editor (see the top of this file): step 2's layout (`step` 'layout': the zone
 * brush and the Street tool) or step 3's built town ('edit': lots, build-up, villages). Each step shot at every edit
 * size, each edit's way to the town settled again measured, the frames while a tool's ghost follows the pointer.
 */
/**
 * In the page: the camera brought `metres` from a ground point (`[x, z]`, or `'centre'`: the main town's compact shop with
 * flats over it with the most others round it, else its centre's middle),
 * the point dragged to the middle of the view and the view tilted `tilt` radians lower. False if the point is off screen.
 * `menuScene.reframe` takes it back.
 */
async function closeTo(page, at, metres, tilt = 0) {
  if (rs) return closeToRs(page, at, metres, tilt);
  const ok = await page.evaluate(
    async ([at, metres, tilt]) => {
      const { menuScene } = await import('/src/game/menuScene.ts');
      let p = at;
      if (at === 'centre') {
        const d = await (window.__townEditor.draft?.call?.(window.__townEditor) ?? window.__townEditor.draft);
        const mid = (s) => (s.facing % 2 ? [s.x + s.d / 2, s.z + s.w / 2] : [s.x + s.w / 2, s.z + s.d / 2]);
        // (The compact shops and cafés of the high street, shoulder to shoulder: `places.ts` `ZONE`'s `compact`.)
        const over = (d?.slots ?? []).filter((s) => (s.area ?? 0) === 0 && /^(shopTiny|cafeTiny|restaurantSmall)$/.test(s.template) && s.upper?.startsWith('over:')).map(mid);
        const round = (q) => over.filter((o) => Math.hypot(o[0] - q[0], o[1] - q[1]) < 50).length;
        const c = d?.open?.centre?.find((q) => q.area === 0);
        p = over.length ? over.reduce((a, q) => (round(q) > round(a) ? q : a)) : c?.poly.length ? [c.poly.reduce((s, q) => s + q[0], 0) / c.poly.length, c.poly.reduce((s, q) => s + q[1], 0) / c.poly.length] : null;
        if (!p) return false;
      }
      const screen = () => {
        const out = { x: 0, y: 0 };
        if (!menuScene.project(p[0], 0, p[1], out)) return null;
        const g = menuScene.landAt(out.x, out.y);
        return g && menuScene.project(p[0], g.y, p[1], out) ? out : null;
      };
      const stage = document.querySelector('.stage')?.getBoundingClientRect();
      const s = screen();
      const far = menuScene.distance;
      if (!s || !stage || !far) return false;
      menuScene.drag(s.x, s.y, (stage.left + stage.right) / 2, (stage.top + stage.bottom) / 2);
      if (tilt) menuScene.nudge(0, 1, tilt);
      const m = screen();
      if (m) menuScene.zoomAt(m.x, m.y, far / metres);
      return true;
    },
    [at, metres, tilt],
  ).catch(() => (console.log('create: step 3 close-ups need the dev server (its menuScene module): skipped'), null));
  if (ok === null) return false;
  // (The camera glides there.)
  await page.waitForTimeout(3000);
  return ok;
}

/** A drag on the page from `a` to `b` (CSS px) with `button`, as a player's. */
async function dragBy(page, a, b, button) {
  await page.mouse.move(a[0], a[1]);
  await page.mouse.down({ button });
  await page.mouse.move(b[0], b[1], { steps: 12 });
  await page.mouse.up({ button });
}

/**
 * `closeTo` on the Rust client (`--client rs`), by the player's own moves on its stage (U-07B): the stage says where the
 * main town's centre is on screen, how far the camera is, and the box its shots frame (`__shell.setup.stage`); the
 * right button drags the centre to the middle of that box, the middle button tilts it (`TILT_PX` 0.005 a px) and the
 * wheel zooms in at it (`exp(-deltaY · 0.0015)`). `'centre'`, or a ground point (where the town editor says it is).
 */
async function closeToRs(page, at, metres, tilt) {
  // (A ground point `[x, z]` is where the town editor says it is on screen, U-07D; else the main town's centre.)
  const where = (s) => (Array.isArray(at) ? page.evaluate((p) => window.__townEditor?.bench?.('screen', p).then((v) => v && [v.x, v.y]), at).catch(() => null) : s?.centre);
  const stage = async () => {
    const s = await page.evaluate(() => window.__shell?.setup?.stage ?? null);
    return s && { ...s, centre: await where(s) };
  };
  const s = await stage();
  if ((at !== 'centre' && !Array.isArray(at)) || !s?.up || !s.centre || !s.distance) return false;
  // (A tag takes the pointer and the wheel, as on the TS: each gesture starts at the nearest point with no tag on it.)
  const bare = (at) =>
    page.evaluate(([x, y]) => {
      for (let r = 0; r <= 240; r += 8) {
        for (let a = 0; a < (r ? 16 : 1); a++) {
          const p = [x + r * Math.cos((a * Math.PI) / 8), y + r * Math.sin((a * Math.PI) / 8)];
          if (document.elementFromPoint(p[0], p[1])?.tagName === 'CANVAS') return p;
        }
      }
      return [x, y];
    }, at);
  // (The pointer on a lot hovers it, and the hovered lot's tag comes first: it may come up under the pointer a frame or
  // two later, and take the press or the wheel (as the TS's tags do). So the pointer is put on a bare point, given
  // those frames, and moved to the nearest bare point again while a tag has come up under it.)
  const rest = async (at) => {
    let p = await bare(at);
    for (let k = 0; k < 8; k++) {
      await page.mouse.move(p[0], p[1]);
      await page.waitForTimeout(250);
      const over = await page.evaluate(([x, y]) => {
        const e = document.elementFromPoint(x, y);
        return e?.tagName === 'CANVAS' ? null : (e?.textContent ?? '').trim().slice(0, 40) || e?.tagName || '?';
      }, p);
      if (!over) return p;
      console.log(`create: a tag came up under the pointer at ${p.map(Math.round)} ("${over}"): moved off it`);
      p = await bare(p);
    }
    return p;
  };
  const [l, t, r, b] = s.box;
  const mid = [(l + r) / 2, (t + b) / 2];
  const from = await rest(s.centre);
  await dragBy(page, from, [mid[0] + from[0] - s.centre[0], mid[1] + from[1] - s.centre[1]], 'right');
  if (tilt) {
    const turn = await rest(mid);
    await dragBy(page, turn, [turn[0], turn[1] - tilt / 0.005], 'middle');
  }
  await page.waitForTimeout(400);
  const now = await stage();
  const m = await rest(now?.centre ?? mid);
  await page.mouse.wheel(0, -Math.log(now.distance / metres) / 0.0015);
  // (The camera glides there.)
  await page.waitForTimeout(3000);
  const after = await stage();
  if (!(after?.distance < now.distance * 0.5)) console.log(`create: the wheel at ${m.map(Math.round)} left the camera at ${Math.round(after?.distance)} m (from ${Math.round(now.distance)} m)`);
  return !!after?.distance && after.distance < now.distance * 0.5;
}

/** In the page: the camera back to the step's own shot (the Rust client's: its Home key). */
const reframe = (page) => (rs ? page.keyboard.press('Home') : page.evaluate(async () => (await import('/src/game/menuScene.ts')).menuScene.reframe(0)).catch(() => page.keyboard.press('Home')));

/**
 * `--client rs`: step 4's cards (scrolled to their end for the narrow shot) back to the top by the wheel: the mirror holds
 * no scroll of its own and gives a card scrolled out of view no size.
 */
async function cardsTop(page, wanted = null) {
  if (!rs) return;
  const cards = await page.locator('.offer .cards').boundingBox();
  if (!cards) return;
  await page.mouse.move(cards.x + cards.width / 2, cards.y + cards.height / 2);
  await page.mouse.wheel(0, -20_000);
  await page.waitForTimeout(500);
  // (Then down a little at a time until `wanted` has a size: in view.)
  for (let k = 0; wanted && k < 30; k++) {
    const box = await wanted.boundingBox().catch(() => null);
    if (box?.width && box.height && box.y + box.height <= cards.y + cards.height) return;
    await page.mouse.wheel(0, 60);
    await page.waitForTimeout(150);
  }
}

/**
 * `--client rs`: an element of the side panel scrolled out of its view is brought into it before a click, by the wheel
 * over the panel. (The TS panel is a DOM scroll area Playwright scrolls itself; the Rust client's mirror gives a clipped
 * element no size, `layout::clipped`: so the tool scrolls the drawn panel as a player would.) Selectors unchanged.
 */
function revealOnClick(page) {
  const proto = Object.getPrototypeOf(page.locator('body'));
  if (proto.__revealing) return;
  proto.__revealing = true;
  const click = proto.click;
  proto.click = async function (options) {
    for (let k = 0, moved = false; k < 16; k++) {
      const box = await this.boundingBox().catch(() => null);
      if (!box) break;
      if (box.width > 0 && box.height > 0) {
        // (Scrolled: the mirror follows the drawn panel within a frame or two; clicked once it stands still.)
        if (!moved) break;
        await this.page().waitForTimeout(200);
        const again = await this.boundingBox().catch(() => null);
        if (again && again.y === box.y) break;
        continue;
      }
      moved = true;
      const panel = await this.page().locator('.side .panel').boundingBox().catch(() => null);
      if (!panel) break;
      await this.page().mouse.move(panel.x + panel.width / 2, panel.y + panel.height / 2);
      await this.page().mouse.wheel(0, box.y <= panel.y + 2 ? -240 : 240);
      await this.page().waitForTimeout(150);
    }
    return click.call(this, options);
  };
}

async function editSession(page, renderer, shootAs, setStep, step, parts) {
  setStep(step);
  if (rs) revealOnClick(page);
  const [first] = editSizes;
  await page.setViewportSize(first);
  await page.waitForTimeout(2500);
  await page.evaluate(rs ? benchHelpersRs : benchHelpers);
  const bench = (fn, arg) => page.evaluate(fn, arg);
  const state = () => bench(() => window.__bench.state());
  let n = 0;
  /** Each edit size shot (`label`), back at the first after. */
  const shots = async (label) => {
    n++;
    const name = `${String(n).padStart(2, '0')}-${label}`;
    for (const size of editSizes) {
      if (size !== first) {
        await page.setViewportSize(size);
        await page.waitForTimeout(2200);
      }
      await shootAs(`${size.width}x${size.height}-${name}`);
    }
    if (editSizes.length > 1) {
      await page.setViewportSize(first);
      await page.waitForTimeout(2200);
    }
  };
  /** The town (or the layout) settled again with the edits (the editor no longer settling); its settle's timing said. */
  const built = async (what) => {
    const t0 = Date.now();
    if (!(await untilSettled(page))) fault(`${renderer} edit: ${what}: the town not built again within 60 s`);
    const s = await state();
    const last = s.timings[s.timings.length - 1];
    if (last) console.log(`create: ${renderer} edit ${what}: built again ${Math.round(last.fromEdit)} ms after the edit (the pause, then settle ${Math.round(last.settle)} ms, town shown ${Math.round(last.show)} ms; waited ${Date.now() - t0} ms)${s.layoutEdits != null ? `; the layout ${s.layoutEdits} edits, ${s.layoutRoads} roads` : ''}`);
    // (The Rust client shows the town from the settled draft, its game starting behind it: shot once that is in.)
    for (let i = 0; i < 200 && (await state()).behind; i++) await page.waitForTimeout(50);
    return s;
  };
  const tool = async (id) => {
    const on = await page.evaluate((id) => document.querySelector(`[data-tool="${id}"]`)?.getAttribute('aria-checked') === 'true', id);
    if (!on) await page.locator(`[data-tool="${id}"]`).click();
    await page.waitForTimeout(150);
  };
  const click = async (p) => {
    await page.mouse.move(p.x, p.y, { steps: 4 });
    await page.waitForTimeout(80);
    await page.mouse.click(p.x, p.y);
    await page.waitForTimeout(250);
  };

  const lotEdits = async () => {
    // 1. A home picked: its card.
    await tool('select');
    const home = await bench(() => window.__bench.lot('home', 2));
    if (!home) return fault(`${renderer} edit: no home on screen to pick`);
    await click(home);
    if ((await state()).selected?.kind !== 'lot') fault(`${renderer} edit: a click on ${home.name} picked ${JSON.stringify((await state()).selected)}`);
    await shots('select');

    // 2. Removed from its card: its ghost greyed at once, the town built again after the pause.
    const before = (await state()).slots;
    await page.locator('.card button', { hasText: /^\s*Remove\s*$/ }).click();
    await page.waitForTimeout(200);
    if ((await state()).slots !== before - 1) fault(`${renderer} edit: removing ${home.name} left ${(await state()).slots} lots (of ${before})`);
    await shots('remove');
    await built('remove a lot');
    await shots('removed-built');

    // 3. Undone.
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
    await page.waitForTimeout(250);
    if ((await state()).slots !== before) fault(`${renderer} edit: undo left ${(await state()).slots} lots (of ${before})`);
    await built('undo');
    await shots('undo');

    // 4. A home put down with the Lot tool, the frames measured while its ghost follows the pointer.
    await tool('lot');
    await page.locator('.lot-card [role="radio"]', { hasText: 'Home' }).first().click();
    const spots = await bench(() => window.__bench.spots({ kind: 'house', size: 'medium' }));
    if (!spots.length) fault(`${renderer} edit: nowhere on screen for a home`);
    if (spots.length > 1) {
      /** The frames while the pointer goes along the spots (the same way each time). */
      const along = async () => {
        await page.mouse.move(spots[0].x, spots[0].y);
        await bench(() => window.__bench.startFrames());
        for (const p of spots.slice(1)) await page.mouse.move(p.x, p.y, { steps: 20 });
        return bench(() => window.__bench.stopFrames());
      };
      const line = (f) => `${f.frames} frames, p50 ${f.p50.toFixed(1)} ms, p95 ${f.p95.toFixed(1)} ms, longest ${f.max.toFixed(1)} ms`;
      // (The same way with no tool in hand first: what the page does anyway, the lots lit as the pointer goes.)
      await page.keyboard.press('Escape');
      const bare = await along();
      await tool('lot');
      const f = await along();
      // The editor's own work per pointer move (the lot fitted, its ghost made and handed to the renderer), apart from the frame.
      const each = (await hoverWork(page, spots)).each;
      console.log(`create: ${renderer} edit: frames while the lot's ghost follows the pointer: ${line(f)} (with no tool in hand: ${line(bare)}); the editor's own work ${each.toFixed(2)} ms a pointer move`);
    }
    let placed = false;
    for (const p of spots) {
      await page.mouse.move(p.x, p.y, { steps: 3 });
      await page.waitForTimeout(60);
      if (!/^Click to put it down/.test((await state()).hint ?? '')) continue;
      await shots('add-ghost');
      const had = (await state()).slots;
      await page.mouse.click(p.x, p.y);
      await page.waitForTimeout(200);
      placed = (await state()).slots === had + 1;
      break;
    }
    if (!placed) fault(`${renderer} edit: no home put down (${(await state()).hint})`);
    await shots('add');
    await built('add a home');

    // 4b. A building of flats put down with the Lot tool, close: what it is said under the tools as its ghost follows the
    // pointer, then the building.
    await page.locator('.lot-card [role="radio"]', { hasText: 'Flats' }).first().click();
    const where = (await bench(() => window.__bench.spots({ kind: 'flats' }, 1)))[0];
    if (where) await closeTo(page, [where.gx, where.gz], 70, 0.2);
    const flatSpots = await bench(() => window.__bench.spots({ kind: 'flats' }, 24));
    let flats = null;
    for (const p of flatSpots) {
      await page.mouse.move(p.x, p.y, { steps: 3 });
      await page.waitForTimeout(60);
      const hint = (await state()).hint ?? '';
      if (!/Click to put it down/.test(hint)) continue;
      if (!/building of .+ flats/.test(hint)) fault(`${renderer} edit: the flats' ghost says "${hint}"`);
      await shots('flats-ghost');
      const had = (await state()).slots;
      await page.mouse.click(p.x, p.y);
      await page.waitForTimeout(200);
      flats = await page.evaluate(async (had) => {
        const s = (await (window.__townEditor.draft?.call?.(window.__townEditor) ?? window.__townEditor.draft)).slots;
        return s.length === had + 1 && s.at(-1).kind === 'flats' ? { name: s.at(-1).name, x: s.at(-1).x, z: s.at(-1).z, w: s.at(-1).w, d: s.at(-1).d, facing: s.at(-1).facing } : null;
      }, had);
      break;
    }
    if (!flats) fault(`${renderer} edit: no building of flats put down (${(await state()).hint})`);
    else {
      await built('add a building of flats');
      console.log(`create: ${renderer} edit: ${flats.name} put down`);
      await page.mouse.move(5, 5);
      await page.waitForTimeout(500);
      await shots('flats-put');
    }
    await reframe(page);
    await page.waitForTimeout(1500);
    await page.locator('.lot-card [role="radio"]', { hasText: 'House' }).first().click();

    // 5. A lot dragged elsewhere with the Lot tool.
    const mover = await bench(() => window.__bench.lot('home', 6));
    if (mover) {
      const targets = await bench((slot) => window.__bench.spots({ slot }), mover.slot);
      await page.mouse.move(mover.x, mover.y, { steps: 3 });
      await page.mouse.down();
      let moved = false;
      for (const p of targets) {
        await page.mouse.move(p.x, p.y, { steps: 8 });
        await page.waitForTimeout(60);
        if (/^Let go to move/.test((await state()).hint ?? '')) {
          await shots('move-drag');
          await page.mouse.up();
          moved = true;
          break;
        }
      }
      if (!moved) {
        await page.mouse.up();
        fault(`${renderer} edit: ${mover.name} found nowhere to go (${(await state()).hint})`);
      }
      await page.waitForTimeout(200);
      await shots('move');
      await built('move a lot');
    } else fault(`${renderer} edit: no home on screen to move`);

    // 6. A park made another public place, from its card.
    await tool('select');
    const park = await bench(() => window.__bench.lot('park'));
    if (park) {
      await click(park);
      const chip = page.locator('.card .chip[aria-checked="false"]').first();
      if (await chip.count()) {
        await chip.click();
        await page.waitForTimeout(250);
        await shots('swap-park');
        await built('swap a park');
      } else fault(`${renderer} edit: ${park.name}'s card offers no other place`);
    } else fault(`${renderer} edit: no park on screen`);

    // 7. A street renamed from its card.
    const street = await bench(() => window.__bench.road());
    if (street) {
      await click(street);
      const field = page.locator('.card input.rename');
      await field.fill('Bench Street');
      await field.press('Enter');
      await page.waitForTimeout(250);
      const named = await page.evaluate(async () => (await (window.__townEditor.draft?.call?.(window.__townEditor) ?? window.__townEditor.draft)).roads.some((r) => r.name === 'Bench Street'));
      if (!named) fault(`${renderer} edit: ${street.name} not renamed (${(await state()).note})`);
      await shots('rename');
    } else fault(`${renderer} edit: no street on screen`);

    // 8. A street removed with its lots, from its card (what goes listed first).
    const doomed = await bench(() => window.__bench.road(true));
    if (doomed) {
      await click(doomed);
      await shots('street-card');
      const had = (await state()).slots;
      await page.locator('.card button', { hasText: /^\s*Remove / }).click();
      await page.waitForTimeout(250);
      const s = await state();
      if (s.slots >= had) fault(`${renderer} edit: removing ${doomed.name} took no lots (${s.note})`);
      await shots('remove-street');
      await built('remove a street with its lots');
      await shots('remove-street-built');
    } else fault(`${renderer} edit: no street with lots that may go`);
  };

  /** The Street tool (see the top of this file). */
  const streetEdits = async () => {
    await tool('street');
    // (Step 3's card asks what goes along a new street: nothing here. Step 2's streets are zoned instead.)
    const nothing = page.locator('.street-card [role="radio"]', { hasText: 'Nothing' });
    if (await nothing.count()) await nothing.first().click();
    await page.waitForTimeout(100);
    const line = (f) => `${f.frames} frames, p50 ${f.p50.toFixed(1)} ms, p95 ${f.p95.toFixed(1)} ms, longest ${f.max.toFixed(1)} ms`;
    /** The pointer from `a` to `b` (screen points) in `steps`, the frames meanwhile. */
    const sweep = async (a, b, steps = 40) => {
      await page.mouse.move(a.x, a.y);
      await bench(() => window.__bench.startFrames());
      await page.mouse.move(b.x, b.y, { steps });
      return bench(() => window.__bench.stopFrames());
    };
    /** The editor's own work per pointer move along `a` to `b` (the street worked out, its ghost made and handed to the renderer). */
    const perMove = (a, b) => hoverWork(page, Array.from({ length: 61 }, (_, k) => ({ x: a.x + ((b.x - a.x) * k) / 60, y: a.y + ((b.y - a.y) * k) / 60 })));
    /** The Street tool taken again: a street half drawn dropped. */
    const anew = async () => {
      await tool('select');
      await tool('street');
    };
    const clickAt = async (p) => {
      await page.mouse.move(p.x, p.y, { steps: 6 });
      await page.waitForTimeout(60);
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(120);
    };
    /** The street through `s` (a `stroke`) drawn by clicks: the frames and the per-move work while the pointer goes to its last point, its ghost shot before the last click. */
    const draw = async (s, label) => {
      const had = (await state()).roads;
      await clickAt(s.screens[0]);
      for (const p of s.screens.slice(1, -1)) await clickAt(p);
      const from = s.screens[s.screens.length - 2];
      const to = s.screens[s.screens.length - 1];
      const f = await sweep(from, to);
      const work = await perMove(from, to);
      await page.mouse.move(to.x, to.y, { steps: 2 });
      await page.waitForTimeout(400);
      const ghost = await state();
      console.log(`create: ${renderer} edit ${label}: off ${s.road}${s.bridges.length ? `, bridges ${s.bridges.join(', ')} m` : ''}; frames while its ghost follows the pointer: ${line(f)}; the editor's own work a pointer move ${work.median.toFixed(2)} ms median, ${work.p95.toFixed(2)} ms p95, ${work.max.toFixed(2)} ms longest; drawStreet once the pointer rests ${s.verdictMs?.toFixed(1)} ms; says "${ghost.hint}"`);
      await shots(`${label}-ghost`);
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(250);
      const after = await state();
      if (after.roads <= had) fault(`${renderer} edit ${label}: not drawn (${after.note ?? after.hint})`);
      else if (after.selected?.kind !== 'road') fault(`${renderer} edit ${label}: drawn, but ${JSON.stringify(after.selected)} picked, not the street`);
      // (Drawn, it shows as the road it will be, picked with an outline: the pointer moved off it for the shot.)
      await page.mouse.move(to.x + 160, to.y + 90, { steps: 3 });
      await page.waitForTimeout(150);
      await shots(label);
      await built(label);
      await shots(`${label}-built`);
    };

    // 9. A street across open land from one road to another, by clicks.
    const across = (await bench(() => window.__bench.stroke('join'))) ?? (await bench(() => window.__bench.stroke('join-any')));
    if (across) await draw(across, 'street');
    else fault(`${renderer} edit: no street from one road to another on screen to draw`);

    // 9b. A one-way street (the card's One-way on): arrows along its ghost the way cars go; drawn, its card's Change
    // kind and way, then made an avenue there (what is in its way cleared).
    const oneWay = page.locator('.street-card [role="switch"][aria-label="One-way"]');
    if (await oneWay.count()) {
      await oneWay.click();
      await page.waitForTimeout(100);
      const way = (await bench(() => window.__bench.stroke('join'))) ?? (await bench(() => window.__bench.stroke('join-any')));
      if (way) {
        await draw(way, 'street-oneway');
        const road = (await state()).selected;
        const roadOf = () => (road?.kind === 'road' ? bench(async (r) => (await (window.__townEditor.draft?.call?.(window.__townEditor) ?? window.__townEditor.draft)).roads[r], road.road) : null);
        const picked = await roadOf();
        if (!picked?.oneway) fault(`${renderer} edit one-way: drawn two-way (${JSON.stringify(picked?.oneway)})`);
        const clear = page.locator('[role="switch"][aria-label="Clear what\'s in the way of it wider"]');
        if (await clear.count()) await clear.click();
        await page.locator('[role="radiogroup"][aria-label="Change its kind"] [role="radio"]', { hasText: /^Avenue$/ }).click();
        await page.waitForTimeout(150);
        const made = await roadOf();
        console.log(`create: ${renderer} edit one-way: drawn one-way ${picked?.oneway}, then made ${made?.kind} ${made?.width} m wide, one-way ${made?.oneway}; ${(await state()).note ?? 'nothing refused'}`);
        await shots('street-oneway-avenue');
        await built('a one-way street made an avenue');
        await shots('street-oneway-avenue-built');
      } else console.log(`create: ${renderer} edit: no street for a one-way one on screen`);
      await tool('street');
      await page.locator('.street-card [role="switch"][aria-label="One-way"]').click();
      await page.waitForTimeout(100);
    }

    // 10. Over the water on a bridge (if the world has a crossing on screen).
    const over = await bench(() => window.__bench.stroke('bridge'));
    if (over) await draw(over, 'street-bridge');
    else console.log(`create: ${renderer} edit: no crossing of the water on screen for a bridge`);

    // 11. A tight bend: red where it bends, why under the tools; Enter refuses it; Esc drops it. (From a street tool
    // with nothing half drawn: a street above that its clicks ended early, on a road the magnet pulled one onto, leaves
    // its last click a street begun, which the bend's clicks would carry on.)
    await anew();
    const tight = await bench(() => window.__bench.stroke('tight'));
    if (tight) {
      const had = (await state()).roads;
      for (const p of tight.screens.slice(0, -1)) await clickAt(p);
      const last = tight.screens[tight.screens.length - 1];
      await page.mouse.move(last.x, last.y, { steps: 6 });
      await page.waitForTimeout(300);
      const s = await state();
      if (!/tighter than 9 m/.test(s.hint ?? '')) fault(`${renderer} edit tight bend: says "${s.hint}"`);
      await shots('street-tight');
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(200);
      await page.keyboard.press('Enter');
      await page.waitForTimeout(200);
      const after = await state();
      if (after.roads !== had) fault(`${renderer} edit tight bend: drawn all the same`);
      console.log(`create: ${renderer} edit tight bend: says "${s.hint}"; Enter: "${after.note}"`);
      await page.keyboard.press('Escape');
      await page.waitForTimeout(150);
    } else fault(`${renderer} edit: no tight bend on screen to try`);

    // 12. A street up a slope too steep out in the country (if the land has one on screen): tinted red as it is drawn, a
    // forecast; drawn all the same, the settle refuses it with its reason and the town goes back to how it was.
    let steep = null;
    for (let k = 0; k < 3; k++) {
      steep = await bench((k) => window.__bench.stroke('steep', k), k);
      if (!steep) break;
      const had = (await state()).roads;
      for (const p of steep.screens.slice(0, -1)) await clickAt(p);
      const last = steep.screens[steep.screens.length - 1];
      await page.mouse.move(last.x, last.y, { steps: 10 });
      await page.waitForTimeout(400);
      const s = await state();
      if (!/too steep/.test(s.hint ?? '')) fault(`${renderer} edit too steep: says "${s.hint}"`);
      console.log(`create: ${renderer} edit too steep: off ${steep.road} (${Math.round(steep.red)} m of it red), says "${s.hint}"`);
      await shots(`street-steep-${k + 1}`);
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(150);
      if (!steep.reached) await page.keyboard.press('Enter');
      await page.waitForTimeout(150);
      if ((await state()).roads <= had) {
        fault(`${renderer} edit too steep: not drawn for the settle to judge (${(await state()).note})`);
        await page.keyboard.press('Escape');
        break;
      }
      // (The settle's refusal is a toast; the town goes back to the plan before the street.)
      const toasts = [];
      const watch = setInterval(async () => {
        for (const text of await page.evaluate(() => [...document.querySelectorAll('.toasts .toast')].map((el) => el.textContent?.trim() ?? '')).catch(() => [])) if (!toasts.includes(text)) toasts.push(text);
      }, 100);
      await built('a street too steep');
      await page.waitForTimeout(400);
      clearInterval(watch);
      const after = await state();
      const why = toasts.find((t) => /dug out|built up|steep|cut|fill/i.test(t));
      if (after.roads === had && why) {
        console.log(`create: ${renderer} edit too steep: drawn, then the settle refused it: "${why}"; ${after.roads} roads, as before`);
        await shots(`street-steep-${k + 1}-refused`);
        break;
      }
      // (The forecast is the settle's to judge: one it keeps is taken back, and the next tried.)
      console.log(`create: ${renderer} edit too steep: the settle kept it (${after.roads} roads of ${had}; toasts: ${toasts.join(' | ') || 'none'}): undone, the next tried`);
      await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
      await built('undo a street the settle kept');
      if (k === 2) fault(`${renderer} edit too steep: the settle kept all three streets the tool tinted too steep`);
    }
    if (!steep) console.log(`create: ${renderer} edit: no (more) streets too steep out in the country on screen`);

    // 13. Backspace takes the last point back; Esc drops the street (and a second Esc puts the tool down).
    await anew();
    const again = (await bench(() => window.__bench.stroke('tight'))) ?? (await bench(() => window.__bench.stroke('join')));
    if (again) {
      for (const p of again.screens.slice(0, 3)) await clickAt(p);
      const end = again.screens[again.screens.length - 1];
      await page.mouse.move(end.x + 30, end.y + 30, { steps: 4 });
      await page.waitForTimeout(150);
      await shots('street-points');
      await page.keyboard.press('Backspace');
      await page.waitForTimeout(150);
      await shots('street-backspace');
      await page.keyboard.press('Escape');
      await page.mouse.move(end.x + 34, end.y + 30, { steps: 2 });
      await page.waitForTimeout(150);
      const s = await state();
      if (!/start/.test(s.hint ?? '')) fault(`${renderer} edit Esc: the street not dropped ("${s.hint}")`);
      const toolOn = await page.evaluate(() => document.querySelector('[data-tool="street"]')?.getAttribute('aria-checked') === 'true');
      if (!toolOn) fault(`${renderer} edit Esc: the tool put down with the street`);
      await shots('street-esc');
      await page.keyboard.press('Escape');
      await page.waitForTimeout(150);
      const off = await page.evaluate(() => document.querySelector('[data-tool="street"]')?.getAttribute('aria-checked') !== 'true');
      if (!off) fault(`${renderer} edit Esc: a second Esc did not put the tool down`);
    }
  };

  /** Build-up (see the top of this file). */
  const buildupEdits = async () => {
    const counts = () => bench(() => window.__bench.built());
    const card = (name) => page.locator('.card button', { hasText: name });
    /** A street of `where` built up from its card with `mode`'s choice ('Both', or as the card has it). */
    const buildFromCard = async (where, mode, label) => {
      await tool('select');
      const road = await bench(([w, m]) => window.__bench.buildable(w, m), [where, mode]);
      if (!road) return fault(`${renderer} edit ${label}: no ${where} street on screen to build up`), null;
      await click(road);
      if ((await state()).selected?.kind !== 'road') return fault(`${renderer} edit ${label}: a click on ${road.name} picked ${JSON.stringify((await state()).selected)}`), null;
      if (mode === 'both') await page.locator('.card [role="radio"]', { hasText: /^Both$/ }).click();
      await page.waitForTimeout(150);
      await shots(`${label}-card`);
      // (A generated street is built up already: its buildings cleared first, then built up again.)
      if (await card('Clear its buildings').isEnabled()) {
        const full = await counts();
        await card('Clear its buildings').click();
        await page.waitForTimeout(300);
        const now = await counts();
        if (now.buildings >= full.buildings) fault(`${renderer} edit ${label}: ${road.name}'s buildings not cleared (${(await state()).note})`);
        console.log(`create: ${renderer} edit ${label}: ${full.buildings - now.buildings} buildings and ${full.places - now.places} places cleared from ${road.name} first`);
        await shots(`${label}-cleared`);
      }
      const had = await counts();
      await card('Build up this street').click();
      await page.waitForTimeout(300);
      const now = await counts();
      const s = await state();
      if (now.buildings <= had.buildings) fault(`${renderer} edit ${label}: ${road.name} built up with no buildings (${s.note})`);
      console.log(`create: ${renderer} edit ${label}: ${road.name} built up: ${now.buildings - had.buildings} buildings, ${now.places - had.places} places, ${s.slots} lots; card says "${await page.locator('.card .option').last().locator('.hint').last().textContent()}"`);
      await shots(label);
      await built(label);
      await shots(`${label}-built`);
      return road;
    };

    // 14. A main-town street built up from its card (both, the card's own choice there).
    await buildFromCard('town', 'both', 'buildup-town');
    // 15. A village's street built up with both (the card's choice for a village is homes).
    const village = await buildFromCard('village', 'both', 'buildup-village');
    // 16. What it was built up with cleared from its card again (if anything fitted along it).
    if (village && !(await card('Clear its buildings').isEnabled())) console.log(`create: ${renderer} edit clear: nothing built along ${village.name} to clear`);
    else if (village) {
      const had = await counts();
      await card('Clear its buildings').click();
      await page.waitForTimeout(300);
      const now = await counts();
      if (now.buildings >= had.buildings) fault(`${renderer} edit clear: ${village.name}'s buildings not cleared (${(await state()).note})`);
      console.log(`create: ${renderer} edit clear: ${had.buildings - now.buildings} buildings and ${had.places - now.places} places cleared from ${village.name}`);
      await shots('buildup-clear');
      await built('clear a street');
      await shots('buildup-clear-built');
    }
    // 17. A civic place a village lacks, with the Lot tool.
    await page.keyboard.press('Escape');
    await tool('lot');
    await page.locator('.lot-card [role="radio"]', { hasText: /^Civic$/ }).click();
    await page.waitForTimeout(150);
    const spots = await bench(() => window.__bench.civicSpots());
    let put = false;
    for (const p of spots) {
      await page.mouse.move(p.x, p.y, { steps: 4 });
      await page.waitForTimeout(120);
      const s = await state();
      if (!/^Click to put/.test(s.hint ?? '')) continue;
      await shots('civic-ghost');
      const had = await counts();
      await page.mouse.click(p.x, p.y);
      await page.waitForTimeout(300);
      const now = await counts();
      // (A civic place is a lot of its own, and its place: no building.)
      if (now.lots !== had.lots + 1 || now.places !== had.places + 1 || now.buildings !== had.buildings) fault(`${renderer} edit civic: ${now.lots - had.lots} lots, ${now.buildings - had.buildings} buildings and ${now.places - had.places} places added (${(await state()).note})`);
      const named = await page.evaluate(async () => (await (await (window.__townEditor.draft?.call?.(window.__townEditor) ?? window.__townEditor.draft)).open.places.at(-1))?.name);
      console.log(`create: ${renderer} edit civic: "${s.hint}" in ${p.village}: ${named}`);
      await page.mouse.move(p.x + 200, p.y + 120, { steps: 3 });
      await shots('civic');
      await built('a civic place');
      await shots('civic-built');
      put = true;
      break;
    }
    if (!put) fault(`${renderer} edit civic: no spot on screen where a village's civic place may go (${spots.length} tried)`);
    // 18. A street drawn with "Along it" by where it runs: both in the main town.
    await tool('street');
    const by = page.locator('.street-card button.link', { hasText: 'By where it runs' });
    for (const k of [0, 1]) if ((await by.count()) > k) await by.first().click();
    const across = (await bench(() => window.__bench.stroke('join', 0, 0))) ?? (await bench(() => window.__bench.stroke('join-any', 0, 0)));
    if (across) {
      const had = await counts();
      for (const p of across.screens) await click(p);
      const now = await counts();
      const s = await state();
      if (s.selected?.kind !== 'road') fault(`${renderer} edit street-both: not drawn (${s.note ?? s.hint})`);
      console.log(`create: ${renderer} edit street-both: off ${across.road}: ${now.buildings - had.buildings} buildings along it`);
      await shots('buildup-street-both');
      await built('a street drawn with both along it');
      await shots('buildup-street-both-built');
    } else fault(`${renderer} edit: no street on screen to draw with both along it`);
  };

  /** The zone brush (step 2; see the top of this file). */
  const zoneEdits = async () => {
    const zones = () => bench(() => window.__bench.zones());
    const chip = (use) => page.locator(`.zone-card [data-use="${use}"]`).click();
    const beside = async (on) => {
      const box = page.locator('.zone-card .beside input');
      if ((await box.isChecked()) !== on) await box.click();
    };
    /** A drag along `screens` (one stroke), the frames meanwhile. */
    const stroke = async (screens) => {
      await page.mouse.move(screens[0].x, screens[0].y, { steps: 3 });
      await page.waitForTimeout(80);
      await bench(() => window.__bench.startFrames());
      await page.mouse.down();
      for (const p of screens.slice(1)) await page.mouse.move(p.x, p.y, { steps: 12 });
      await page.mouse.up();
      const f = await bench(() => window.__bench.stopFrames());
      await page.waitForTimeout(250);
      return f;
    };
    const line = (f) => `${f.frames} frames, p50 ${f.p50.toFixed(1)} ms, p95 ${f.p95.toFixed(1)} ms, longest ${f.max.toFixed(1)} ms`;
    await tool('zones');
    await shots('zones-card');

    // 1. Homes beside a street: one stroke, one edit; the summary follows.
    await chip('homes');
    await page.locator('.zone-card [role="radio"]', { hasText: /^32 m$/ }).click();
    await beside(true);
    const along = await bench(() => window.__bench.zoneStroke('beside'));
    if (!along) return fault(`${renderer} layout: no street side on screen free to zone`);
    const had = await zones();
    const edits = (await state()).edits;
    const f = await stroke(along.screens);
    const now = await zones();
    const s = await state();
    if (s.edits !== edits + 1) fault(`${renderer} layout zones: a stroke made ${s.edits - edits} edits (wanted 1)`);
    if (now.homes <= had.homes) fault(`${renderer} layout zones: the stroke painted no homes`);
    console.log(`create: ${renderer} layout zones: a stroke of homes along ${along.road}: ${now.homes - had.homes} cells; frames while painting: ${line(f)}; "${had.summary}" → "${now.summary}"`);
    await shots('zones-stroke');
    // Undone and redone: one step each.
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
    await page.waitForTimeout(200);
    if ((await zones()).hash !== had.hash) fault(`${renderer} layout zones: undo left the zones changed`);
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+Shift+z' : 'Control+Shift+z');
    await page.waitForTimeout(200);
    if ((await zones()).hash !== now.hash) fault(`${renderer} layout zones: redo didn't bring the stroke back`);
    await built('a zone stroke');

    // 2. Zones far from any street: hatched (nothing is built there until a street reaches them).
    // (Homes, not parks: a green with no street near becomes an outdoor spot, and is not hatched.)
    await beside(false);
    await chip('homes');
    const open = await bench(() => window.__bench.zoneStroke('far'));
    if (open) {
      await stroke(open.screens);
      const z = await zones();
      if (!z.hatched) fault(`${renderer} layout zones: homes painted out in the open, none hatched`);
      console.log(`create: ${renderer} layout zones: ${z.hatched} cells hatched, too far from a street`);
      await page.mouse.move(open.screens[0].x + 200, open.screens[0].y + 100, { steps: 3 });
      await shots('zones-hatch');
      await built('zones far from a street');
    } else console.log(`create: ${renderer} layout zones: no open land on screen far from the streets`);

    // 3. Erased, the stroke of homes taken off again.
    await chip('erase');
    const before = await zones();
    await stroke(along.screens);
    const erased = await zones();
    if (erased.homes >= before.homes) fault(`${renderer} layout zones: Erase took no homes off`);
    await shots('zones-erase');

    // 4. Clear zones, then undone (when there are zones left to clear).
    await page.keyboard.press('Escape');
    if (!erased.zoned) return console.log(`create: ${renderer} layout zones: none left for Clear zones to clear`);
    await page.getByRole('button', { name: /Clear zones/ }).click();
    await page.waitForTimeout(250);
    if ((await zones()).zoned) fault(`${renderer} layout zones: Clear zones left ${(await zones()).zoned} cells`);
    await shots('zones-cleared');
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
    await page.waitForTimeout(250);
    if ((await zones()).hash !== erased.hash) fault(`${renderer} layout zones: undoing Clear zones didn't bring them back`);
    await built('Clear zones undone');
  };

  /**
   * "Move the town" (step 2; see the top of this file): taken up, its box's ghost under the pointer over open land, put
   * down by Escape and taken up again; a click there asks first while the layout has edits ("Keep my layout" keeps it
   * as it is), then lays the streets out again with the town's middle there.
   */
  const moveTown = async () => {
    const mover = page.locator('.group .row button', { hasText: 'Move the town' });
    const pressed = async () => (await mover.getAttribute('aria-pressed')) === 'true';
    const before = await state();
    const from = before.areas[0];
    await mover.click();
    await page.waitForTimeout(250);
    if (!(await pressed())) fault(`${renderer} layout move: "Move the town" not pressed after a click`);
    if (!(await page.locator('[role="status"]', { hasText: 'Click the land where the town should go' }).count())) fault(`${renderer} layout move: no "Click the land where the town should go" while it is in hand`);
    // (Open land away from the streets: where homes painted far from them would go.)
    const far = await bench(() => window.__bench.zoneStroke('far'));
    const at = far?.screens[Math.floor(far.screens.length / 2)];
    if (!at) {
      await page.keyboard.press('Escape');
      return fault(`${renderer} layout move: no open land on screen to move the town to`);
    }
    await page.mouse.move(at.x - 60, at.y - 20, { steps: 3 });
    await page.mouse.move(at.x, at.y, { steps: 6 });
    await page.waitForTimeout(300);
    const ghost = rs ? !!(await state()).moveGhost : await page.evaluate(() => !!document.querySelector('svg.ghost path')?.getAttribute('d'));
    if (!ghost) fault(`${renderer} layout move: no ghost of the town's box under the pointer`);
    await shots('move-ghost');
    await page.keyboard.press('Escape');
    await page.waitForTimeout(250);
    if (await pressed()) fault(`${renderer} layout move: Escape left "Move the town" in hand`);
    await mover.click();
    await page.waitForTimeout(250);
    const question = page.locator('[role="alertdialog"]', { hasText: 'Moving the town lays out the streets again' });
    const making = () => page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 20 });
    if (before.edits > 0) {
      await click(at);
      // (The Rust client answers a frame or two later, from its worker.)
      if (!(await question.waitFor({ timeout: 5000 }).then(() => true, () => false))) return fault(`${renderer} layout move: no question before a layout with ${before.edits} edits is laid out again`);
      console.log(`create: ${renderer} layout move: asked "${(await question.innerText()).split('\n')[0]}"`);
      await shots('move-asked');
      await question.getByRole('button', { name: 'Keep my layout' }).click();
      await question.waitFor({ state: 'detached', timeout: 5000 }).catch(() => fault(`${renderer} layout move: the question stayed after "Keep my layout"`));
      await page.waitForTimeout(400);
      const kept = await state();
      if (kept.edits !== before.edits || kept.areas[0]?.x !== from.x || kept.areas[0]?.z !== from.z) fault(`${renderer} layout move: "Keep my layout" changed the layout (${before.edits} → ${kept.edits} edits)`);
      if (!(await pressed())) fault(`${renderer} layout move: "Keep my layout" put "Move the town" down`);
      await click(at);
      const shown = making();
      shown.catch(() => {});
      await question.getByRole('button', { name: 'Move the town' }).click({ timeout: 5000 });
      await shown.catch(() => fault(`${renderer} layout move: no making panel after the town was moved`));
    } else {
      const shown = making();
      shown.catch(() => {});
      await click(at);
      await shown.catch(() => fault(`${renderer} layout move: no making panel after the town was moved`));
    }
    const t0 = Date.now();
    await layoutReady(page);
    const ms = Date.now() - t0;
    await page.waitForTimeout(1500);
    const after = await state();
    const to = after.areas[0];
    if (!to || (to.x === from.x && to.z === from.z)) fault(`${renderer} layout move: the town stayed at ${from.x}, ${from.z}`);
    if (await pressed()) fault(`${renderer} layout move: "Move the town" still in hand after the move`);
    console.log(`create: ${renderer} layout move: the town from ${Math.round(from.x)}, ${Math.round(from.z)} to ${Math.round(to?.x)}, ${Math.round(to?.z)} (${before.edits} edits → ${after.edits}, ${after.roads} roads), laid out again in ${ms} ms`);
    await shots('move');
  };

  if (parts.has('zones')) await zoneEdits();
  if (parts.has('lots')) await lotEdits();
  if (parts.has('streets')) await streetEdits();
  if (parts.has('buildup')) await buildupEdits();
  if (parts.has('villages')) await villageSession(page, renderer, { bench, state, shots, built, tool, click });
  if (parts.has('move')) await moveTown();
  const end = await state();
  console.log(`create: ${renderer} ${step}: ${end.edits} edits, ${end.slots} lots, ${end.roads} roads; problems: ${end.blocking.length} blocking${end.blocking.length ? ` (${end.blocking.join('; ')})` : ''}, ${end.warnings} warnings; edited: ${end.edited}`);
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);
}

/**
 * Step 3's villages (part of the edit session): a village put down with the Village tool (its ghost shot where it may go
 * and over the main town, where it may not), the town built again with it (the real `edit` job's settle: what it took,
 * what it refused); dragged elsewhere and built again; picked and removed from its card (what goes listed first); the
 * removal undone. Each step shot; the settles' timings and the Problems list said.
 */
async function villageSession(page, renderer, { bench, state, shots, built, tool, click }) {
  /** What the editor says once the town is built again after a village edit: the areas the settled town has, the refusal if any, what blocks. */
  const settled = async (what, areas) => {
    const s = await built(what);
    console.log(`create: ${renderer} edit ${what}: settled town has ${s.shownAreas} areas (the plan ${s.areas.length}, wanted ${areas})${s.note ? `; said "${s.note}"` : ''}; problems: ${s.blocking.length} blocking${s.blocking.length ? ` (${s.blocking.join('; ')})` : ''}, ${s.warnings} warnings`);
    if (s.areas.length !== areas || s.shownAreas !== areas) fault(`${renderer} edit ${what}: ${s.areas.length} areas in the plan, ${s.shownAreas} in the town shown (wanted ${areas})`);
    return s;
  };
  await tool('village');
  const had = (await state()).areas.length;
  const { spots, each, fits, world } = await bench(() => window.__bench.villageSpots(false));
  console.log(`create: ${renderer} edit: ${world}: ${fits} village sites, ${spots.length} of them on screen; canPlaceVillage ${each.toFixed(3)} ms a test`);
  if (!spots.length) return fault(`${renderer} edit: nowhere on screen for a village`);
  // (Its ghost over the main town first: red, with why.)
  const main = await bench(() => window.__bench.village(0));
  const town = main ?? (await bench(() => window.__bench.lot('home', 0)));
  if (town) {
    await page.mouse.move(town.x, town.y, { steps: 4 });
    await page.waitForTimeout(150);
    console.log(`create: ${renderer} edit: the village's ghost over the main town says "${(await state()).hint}"`);
    await shots('village-refused');
  }
  let placed = false;
  for (const p of spots) {
    await page.mouse.move(p.x, p.y, { steps: 4 });
    await page.waitForTimeout(80);
    if (!/^Click to put a village down/.test((await state()).hint ?? '')) continue;
    await shots('village-ghost');
    const t0 = Date.now();
    await page.mouse.click(p.x, p.y);
    await page.waitForTimeout(200);
    const s = await state();
    placed = s.areas.length === had + 1;
    console.log(`create: ${renderer} edit: village ${placed ? `${s.areas[had].name} put down (${Date.now() - t0} ms to the click's answer)` : `not put down (${s.note})`}`);
    break;
  }
  if (!placed) return fault(`${renderer} edit: no village put down (${(await state()).hint})`);
  const area = had;
  await shots('village');
  await settled('place a village', had + 1);
  await shots('village-built');

  // Dragged elsewhere by its box.
  const v = await bench((a) => window.__bench.village(a), area);
  if (!v) return fault(`${renderer} edit: the village is not on screen to drag`);
  const targets = await bench(([a, gx, gz]) => window.__bench.villageMoves(a, gx, gz), [area, v.gx, v.gz]);
  const from = (await state()).areas[area];
  await page.mouse.move(v.x, v.y, { steps: 3 });
  await page.mouse.down();
  let dragged = false;
  for (const p of targets) {
    await page.mouse.move(p.x, p.y, { steps: 10 });
    await page.waitForTimeout(80);
    if (!/^Let go to move/.test((await state()).hint ?? '')) continue;
    await shots('village-drag');
    await page.mouse.up();
    dragged = true;
    break;
  }
  if (!dragged) {
    await page.mouse.up();
    return fault(`${renderer} edit: ${v.name} found nowhere to go (${(await state()).hint})`);
  }
  await page.waitForTimeout(250);
  const to = (await state()).areas[area];
  if (!to || (to.x === from.x && to.z === from.z)) fault(`${renderer} edit: ${v.name} not moved (${(await state()).note})`);
  else console.log(`create: ${renderer} edit: ${v.name} moved by ${to.x - from.x}, ${to.z - from.z}`);
  await shots('village-moved');
  await settled('move a village', had + 1);
  await shots('village-moved-built');

  // Picked (a click on it with the Village tool) and removed from its card.
  const w = await bench((a) => window.__bench.village(a), area);
  if (!w) return fault(`${renderer} edit: the village is not on screen to pick`);
  await click(w);
  if ((await state()).selected?.kind !== 'village') return fault(`${renderer} edit: a click on ${w.name} picked ${JSON.stringify((await state()).selected)}`);
  const says = await page.evaluate(() => document.querySelector('.card .option .hint')?.textContent ?? '');
  console.log(`create: ${renderer} edit: ${w.name}'s card: "${says}"`);
  await shots('village-card');
  await page.locator('.card button', { hasText: /^\s*Remove / }).click();
  await page.waitForTimeout(250);
  if ((await state()).areas.length !== had) fault(`${renderer} edit: removing ${w.name} left ${(await state()).areas.length} areas (wanted ${had})`);
  await shots('village-removed');
  await settled('remove a village', had);

  // The removal undone.
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
  await page.waitForTimeout(300);
  if ((await state()).areas.length !== had + 1) fault(`${renderer} edit: undoing the removal left ${(await state()).areas.length} areas`);
  await settled('undo the removal', had + 1);
  await shots('village-undo');
  await page.keyboard.press('Escape');
}

/** Step 1: an arrow key down the place grid, the place a row down chosen and its land made (see where it is called). */
async function anotherPlace(page, renderer, shoot) {
  await page.locator('.places [role="radio"][aria-checked="true"]').focus();
  const { before, row, count } = await page.evaluate(() => {
    const grid = document.querySelector('.places');
    const radios = [...grid.querySelectorAll('[role="radio"]')];
    // (The Rust client's mirror is no grid: it says its columns.)
    const row = Number(grid.getAttribute('data-columns')) || getComputedStyle(grid).gridTemplateColumns.split(' ').length;
    return { before: radios.findIndex((b) => b.getAttribute('aria-checked') === 'true'), row, count: radios.length };
  });
  const [key, wanted] = before + row < count ? ['ArrowDown', before + row] : ['ArrowRight', (before + 1) % count];
  // (The Rust client answers a frame or two later, from its worker, and with no 3D stage to build its making panel is
  // up only while the town worker makes the land: watched for from the key on.)
  const making = page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 20 });
  making.catch(() => {});
  await page.keyboard.press(key);
  if (rs) await page.waitForTimeout(300);
  const after = await page.evaluate(() => {
    const radios = [...document.querySelectorAll('.places [role="radio"]')];
    return { checked: radios.findIndex((b) => b.getAttribute('aria-checked') === 'true'), focused: radios.indexOf(document.activeElement) };
  });
  if (after.checked !== wanted || after.focused !== wanted) fault(`${renderer}: ${key} from place ${before} chose ${after.checked}, focus on ${after.focused} (wanted ${wanted})`);
  await making.catch(() => fault(`${renderer}: no making panel after a new place`));
  await page.waitForTimeout(700);
  if (shots.has('1')) await shoot(`${sizes[0].width}x${sizes[0].height}-making`);
  await ready(page);
  await page.waitForTimeout(2500);
  if (shots.has('1')) await shoot(`${sizes[0].width}x${sizes[0].height}-place`);
  if (!code) return;
  // (`--code`: the world asked for taken back, typed into the code field as a player pastes one.)
  const back = page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 20 });
  back.catch(() => {});
  await page.locator('input.code').fill(code);
  await page.locator('input.code').press('Enter');
  await back.catch(() => fault(`${renderer}: no making panel after the code typed back`));
  await ready(page);
  await page.waitForTimeout(1500);
  const now = await page.evaluate(() => document.querySelector('input.code')?.value ?? '?');
  console.log(`create: ${renderer} world ${now} (typed back after the place's)`);
  if (now !== code) fault(`${renderer}: the code typed back reads ${now}, not ${code}`);
}

const { browser } = await launch({ headless: !has('headed') });
let faults = 0;
const fault = (line) => {
  faults++;
  console.warn(`create: ${line}`);
};
try {
  for (const renderer of renderers) {
    const context = await benchContext(browser, { viewport: sizes[0], deviceScaleFactor: 1 });
    await context.addInitScript(seeded, seed);
    const page = await context.newPage();
    page.on('pageerror', (e) => console.error(`page error: ${e.message}`));
    const query = [renderer === 'webgl' ? 'renderer=webgl' : '', ...worldQuery].filter(Boolean).join('&');
    const thread = rs && flag('thread', 'worker') === 'main' ? 'thread=main' : '';
    await page.goto(rs ? `${base}/rs/?${[query, thread, `random=${seed}`, `opt=${encodeURIComponent(`http://localhost:${files.port}/`)}`].filter(Boolean).join('&')}` : `${base}/?${query}`);
    await page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
    await page.waitForTimeout(1500);
    await page.getByText('New game', { exact: true }).click();
    await ready(page);
    // (The world made: the same code from the same seed in every run, and on either client from the same `--code`.)
    console.log(`create: ${renderer} world ${await page.evaluate(() => document.querySelector('input.code')?.value ?? '?')}`);
    /**
     * The stream pill as on a first visit, while the models still come (`on`), for the UI over the town to be checked
     * against; else the page's own again (none if its stream is done: it went a few seconds after). How far the page's
     * own stream is.
     */
    const pill = (on) =>
      rs
        ? Promise.resolve('stream: not put up on the Rust client')
        : page.evaluate(async (on) => {
        const [{ streamState }, { streamSnapshot }] = await Promise.all([import('/src/assets/streamState.svelte.ts'), import('/src/assets/stream.ts')]);
        const own = streamSnapshot();
        streamState.apply(on ? { total: 400, done: 260, label: 'Loading the town nearby…', active: true } : own.active ? own : { ...own, total: 0 });
        await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        return `stream ${own.done}/${own.total}${own.active ? `, still coming: ${own.label}` : ''}`;
      }, on).catch(() => 'stream: not put up on a build (`--url`: its modules are bundled)');

    /**
     * Step 5's lot (U-07R): the list's first house for sale (not theirs, not too dear, not a flat) chosen, the camera
     * come to it, shot; then "An empty lot", then "The house" with another garden size, each shot once the stage has
     * drawn the lot again (the TS: `menu: showTown (renderer)` done; the RS: `__shell.setup.stage.drawn`). On the RS the
     * side panel is wheeled to what is clicked (the mirror gives a clipped element no size).
     */
    const lotShots = async (size) => {
      const wheelOver = async (sel, dy) => {
        const b = await page.locator(sel).first().boundingBox();
        if (b) await page.mouse.move(b.x + b.width / 2, b.y + Math.min(b.height / 2, 300));
        await page.mouse.wheel(0, dy);
        await page.waitForTimeout(150);
      };
      // (The Rust client's narrow panel stands apart from its `.side`, under the world.)
      const panelOf = rs ? '.panel' : '.side .panel';
      /**
       * `el` brought wholly into the side panel by the wheel over it, on both clients (U-07S: a click's own scrolling,
       * the TS's only, would leave the panels scrolled otherwise for a pair).
       */
      const reveal = async (el, dy) => {
        const inside = async () => {
          const [b, p] = [await el.boundingBox(), await page.locator(panelOf).first().boundingBox()];
          return !!b?.height && !!p && b.y >= p.y - 0.5 && b.y + b.height <= p.y + p.height + 0.5;
        };
        let moved = false;
        for (let k = 0; k < 80 && !(await inside()); k++) {
          moved = true;
          // (Over the panel's own margin beside the list, not the list: the TS's list keeps its wheel, `contain`.)
          const p = await page.locator(panelOf).first().boundingBox();
          if (!p) break;
          await page.mouse.move(p.x + 6, p.y + p.height / 2);
          // (Towards it: on a narrow canvas the list comes first, the choices after it.)
          const b = await el.boundingBox();
          await page.mouse.wheel(0, b ? Math.sign(b.y - p.y) * Math.abs(dy) : dy);
          await page.waitForTimeout(150);
        }
        // (Then in the panel's middle, as a click's own scrolling puts it: where the lists above differ by a pixel a
        // row, the same place on both.)
        const [b, p] = [await el.boundingBox(), await page.locator(panelOf).first().boundingBox()];
        if (moved && b && p) {
          await page.mouse.move(p.x + 6, p.y + p.height / 2);
          await page.mouse.wheel(0, Math.round(b.y + b.height / 2 - (p.y + p.height / 2)));
        }
        await page.waitForTimeout(300);
      };
      const closed = page.locator('.list .toggle[aria-expanded="false"]');
      if (await closed.count()) {
        await reveal(closed, 300);
        await closed.click();
        await page.waitForFunction(() => document.querySelectorAll('.homes [role="option"]').length > 0, null, { timeout: 10_000, polling: 50 });
      }
      // (The rows tried in order till one has "An empty lot" and a garden: a farm, a house without one, is passed.)
      const has = async (name) => (await page.getByRole('radio', { name, exact: true }).count()) > 0;
      const tried = new Set();
      for (let k = 0; k < 60 && !((await has('An empty lot')) && (await has('Roomy'))); k++) {
        const at = await page.evaluate(
          ({ tried, home }) => {
            const rows = [...document.querySelectorAll('.homes [role="option"]')];
            return rows.findIndex((o) => {
              const key = o.getAttribute('data-home') ?? o.id;
              // (The mirror's rows carry their words as their names.)
              const named = !home || `${o.getAttribute('aria-label') ?? ''} ${o.textContent}`.includes(home);
              return named && !tried.includes(key) && !/\b(own|dear|unit)\b/.test(o.className) && !key.includes(':');
            });
          },
          { tried: [...tried], home: flag('home', '') },
        );
        if (at < 0) break;
        const row = page.locator('.homes [role="option"]').nth(at);
        tried.add((await row.getAttribute('data-home')) ?? (await row.getAttribute('id')));
        // Chosen by the keys as a player can (U-07S): Home, the arrow down to it, Enter. Each key brings the row into
        // view as little as it takes, the list's own scroll and the panel's, on both clients (`scrollIntoView` nearest,
        // the kit's `show`): the same scroll on both, where a click's own scrolling (Playwright's, the TS's only) is not.
        // (The pointer off the list and the stage first: a row or lot under it is hovered, its tag up.)
        const head = await page.locator('.side .head').first().boundingBox();
        if (head) await page.mouse.move(head.x + head.width / 2, head.y + head.height / 2);
        await (rs ? page.locator('.homes [role="option"]').first() : page.locator('.homes')).focus();
        await page.keyboard.press('Home');
        // (A key a frame on the Rust client: two in one frame move its list one row. Where the keys left it is checked.)
        const on = () => page.evaluate(() => [...document.querySelectorAll('.homes [role="option"]')].findIndex((o) => o === document.activeElement || o.classList.contains('active')));
        for (let d = 0; d < at; d++) {
          await page.keyboard.press('ArrowDown');
          if (rs) await page.waitForTimeout(50);
        }
        await page.waitForTimeout(300);
        for (let c = 0, now = await on(); c < 20 && now !== at; c++, now = await on()) {
          await page.keyboard.press(now < at ? 'ArrowDown' : 'ArrowUp');
          await page.waitForTimeout(100);
        }
        await page.keyboard.press('Enter');
        await page.waitForFunction((at) => document.querySelectorAll('.homes [role="option"]')[at]?.getAttribute('aria-selected') === 'true', at, { timeout: 10_000, polling: 50 }).catch(() => {});
        await page.waitForTimeout(600);
      }
      if (!(await has('An empty lot'))) return fault(`${renderer} step 5: no house for sale with "An empty lot" in the list`);
      await page.waitForTimeout(3400);
      await shoot(`${size}-house`);
      const drawnAgain = async (name) => {
        const radio = page.getByRole('radio', { name, exact: true });
        if (!(await radio.count())) return false;
        await reveal(radio, -300);
        if (!(await radio.isEnabled())) return false;
        const before = await page.evaluate(() => window.__shell?.setup?.stage?.drawn ?? 0);
        const t0 = await page.evaluate(() => performance.now());
        await radio.click();
        await page
          .waitForFunction(
            ({ t0, before, rs }) =>
              rs
                ? (window.__shell?.setup?.stage?.drawn ?? 0) > before
                : window.__perfReport?.().entries.some((e) => e.name === 'menu: showTown (renderer)' && e.start >= t0),
            { t0, before, rs },
            { timeout: 30_000, polling: 'raf' },
          )
          .catch(() => fault(`${renderer} step 5: "${name}" not drawn on the stage within 30 s`));
        await page.waitForTimeout(2000);
        return true;
      };
      if (await drawnAgain('An empty lot')) await shoot(`${size}-empty`);
      await drawnAgain('The house');
      const garden = await page.evaluate(() => [...document.querySelectorAll('[role=radio]')].find((b) => ['Snug', 'Roomy', 'Big'].includes(b.textContent.trim()) && b.getAttribute('aria-checked') === 'true')?.textContent.trim());
      for (const other of ['Snug', 'Roomy', 'Big'].filter((g) => g !== garden)) {
        if (await drawnAgain(other)) {
          await shoot(`${size}-garden`);
          break;
        }
      }
    };

    let stepName = 'step1';
    const shoot = async (name) => {
      const file = join(out, `${stepName}-${renderer}-${name}.png`);
      await pill(true);
      for (const line of await page.evaluate(overlaps)) fault(`${renderer} ${name}: ${line}`);
      const own = await pill(false);
      await page.screenshot({ path: file });
      const up = await page.evaluate(() => !!document.querySelector('.stream'));
      console.log(`create: ${file} (${own}${up ? '; its pill up' : ''})`);
    };
    /** The step at every size, and the narrowest with its choices (`scroller`) scrolled to their end. `settled`: waited for after each resize. */
    const everySize = async (scroller = '.side .panel', settled = async () => {}) => {
      for (const size of sizes) {
        await page.setViewportSize(size);
        // (The camera glides to frame the world in the resized view; its tags settle after it.)
        await page.waitForTimeout(2500);
        await settled();
        await shoot(`${size.width}x${size.height}`);
      }
      const narrow = sizes.reduce((a, b) => (b.width < a.width ? b : a));
      await page.setViewportSize(narrow);
      await page.waitForTimeout(800);
      // (The Rust client's mirror holds no scroll: its panel is scrolled by the wheel over it, as a player does.)
      const box = rs ? await page.locator(scroller).first().boundingBox().catch(() => null) : null;
      if (box) {
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
        await page.mouse.wheel(0, 4000);
      }
      const scrolls = !!box || (await page.evaluate((selector) => {
        const panel = document.querySelector(selector);
        if (!panel) return false;
        panel.scrollTop = panel.scrollHeight;
        return panel.scrollHeight > panel.clientHeight + 1;
      }, scroller));
      await settled();
      await page.waitForTimeout(400);
      await shoot(`${narrow.width}x${narrow.height}-scrolled`);
      if (!scrolls) console.log(`create: ${renderer} ${stepName}: the panel fits at ${narrow.width}x${narrow.height} (nothing to scroll)`);
    };
    if (shots.has('1')) await everySize();

    // Back to the first size: an arrow key down the place grid chooses the place a row down (as
    // many as the grid shows in a row; across by one if there is no row under it), and its world is
    // made (the making panel shown meanwhile). Not with `--keep-place` (`--code`'s place kept through
    // step 1) or `--stay`.
    await page.setViewportSize(sizes[0]);
    await page.waitForTimeout(1200);
    if (!has('keep-place') && !has('stay')) await anotherPlace(page, renderer, shoot);

    // Step 2: the layout proposed on that land (its making panel shot while it is made), then at every size.
    await page.getByRole('button', { name: /Lay out the streets/ }).click();
    stepName = 'step2';
    await page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 50 }).catch(() => fault(`${renderer}: no making panel while the streets are laid out`));
    await page.waitForTimeout(700);
    if (shots.has('2')) await shoot(`${sizes[0].width}x${sizes[0].height}-making`);
    await layoutReady(page);
    const eyebrow2 = await eyebrowOf(page);
    if (!/Step 2 of 5 · Streets & zones/.test(eyebrow2)) fault(`${renderer}: step 2 says "${eyebrow2}"`);
    if (shots.has('2')) await everySize();
    if (shots.has('layout')) {
      await editSession(page, renderer, (name) => shoot(name), (name) => (stepName = name), 'layout', layoutParts);
      // (A problem the session's streets left blocks the way on: said, and the layout put back as proposed to go on.)
      const blocked = await layoutReady(page).then(
        () => false,
        () => true,
      );
      if (blocked) {
        const s = await page.evaluate(() => window.__bench.state());
        fault(`${renderer} layout: the way on shut after the session (${s.blocking.join('; ') || 'no blocking problem listed'}): the layout reset to go on`);
        await page.getByRole('button', { name: /Reset the layout/ }).click();
        await page.getByRole('button', { name: /Reset all/ }).click();
        await layoutReady(page);
      }
    }

    // Step 3: the town built from the layout (its making panel shot meanwhile), then at every size, then Build again.
    await page.setViewportSize(sizes[0]);
    await page.waitForTimeout(800);
    await page.getByRole('button', { name: /Build the town/ }).click();
    stepName = 'step3';
    await page.waitForFunction(() => !!document.querySelector('.making'), null, { timeout: 10_000, polling: 50 }).catch(() => console.log(`create: ${renderer}: no making panel while the town is built (built at once)`));
    await page.waitForTimeout(400);
    if (shots.has('3')) await shoot(`${sizes[0].width}x${sizes[0].height}-making`);
    await townReady(page);
    const eyebrow3 = await eyebrowOf(page);
    if (!/Step 3 of 5 · Build/.test(eyebrow3)) fault(`${renderer}: step 3 says "${eyebrow3}"`);
    if (has('draft')) writeFileSync(join(out, 'draft.json'), JSON.stringify(await page.evaluate(async () => await (window.__townEditor.draft?.call?.(window.__townEditor) ?? window.__townEditor.draft))));
    if (shots.has('3')) {
      await everySize();
      await page.setViewportSize(sizes[0]);
      await page.waitForTimeout(800);
      // The main town's centre close as the generator built it (its shops, most with flats over them), then built again.
      if (await closeTo(page, 'centre', 80, 0.2)) await shoot(`${sizes[0].width}x${sizes[0].height}-centre-proposed`);
      await reframe(page);
      await page.waitForTimeout(1500);
      const t0 = Date.now();
      await page.getByRole('button', { name: /Build again/ }).click();
      await page.waitForTimeout(300);
      // (Nothing tweaked yet: built again without asking.)
      if (await page.locator('[role="alertdialog"]').count()) fault(`${renderer}: Build again asked first with nothing tweaked`);
      await townReady(page);
      console.log(`create: ${renderer} step 3: built again in ${Date.now() - t0} ms`);
      await page.waitForTimeout(1500);
      await shoot(`${sizes[0].width}x${sizes[0].height}-built-again`);
      // (From two sides.)
      if (await closeTo(page, 'centre', 80, 0.2)) {
        await shoot(`${sizes[0].width}x${sizes[0].height}-centre`);
        if (!rs) await page.evaluate(async () => (await import('/src/game/menuScene.ts')).menuScene.nudge(Math.PI * 0.6, 1)).catch(() => {});
        else {
          // (The middle button turns it: `TURN_PX` 0.006 radians a px.)
          const s = await page.evaluate(() => window.__shell?.setup?.stage ?? null);
          const [l, t, r, b] = s?.box ?? [0, 0, 0, 0];
          await dragBy(page, [(l + r) / 2 + 160, (t + b) / 2], [(l + r) / 2 + 160 - (Math.PI * 0.6) / 0.006, (t + b) / 2], 'middle');
        }
        await page.waitForTimeout(2500);
        await shoot(`${sizes[0].width}x${sizes[0].height}-centre-turned`);
      } else fault(`${renderer} step 3: the camera not brought close to the main town's centre`);
      await reframe(page);
      await page.waitForTimeout(1500);
    }

    if (shots.has('edit')) {
      await editSession(page, renderer, (name) => shoot(name), (name) => (stepName = name), 'edit', editParts);
      // Back to step 2 and on again, the layout unchanged: the town as tweaked is kept.
      const settled = () => untilSettled(page);
      await settled();
      let tweaked = await page.evaluate(() => window.__bench.state());
      // (The session's edits together can leave a blocking problem, which shuts the way on until mended, as the game
      // means: step 2's one-way avenue leaves homes no way in or out once a street is removed here. Undone, the last
      // edit first, until none is left.)
      for (let k = 0, most = tweaked.edits; k < most && tweaked.blocking.length; k++) {
        console.log(`create: ${renderer} edit: "${tweaked.blocking.join('; ')}" (${tweaked.edits} edits, ${tweaked.roads} roads): the last edit undone`);
        await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
        await page.waitForTimeout(250);
        await settled();
        tweaked = await page.evaluate(() => window.__bench.state());
      }
      if (tweaked.blocking.length) fault(`${renderer}: back to step 2 and on again not tried: ${tweaked.blocking.join('; ')}`);
      else {
        await page.locator('.side .head .back').click();
        // (What step 2's editor has then: the layout with step 3's streets put in, and its problems.)
        await page.waitForTimeout(2500);
        await untilSettled(page);
        const back = await page.evaluate(() => window.__bench.state());
        console.log(`create: ${renderer}: back in step 2: ${back.roads} roads, ${back.edits} edits; problems: ${back.blocking.length} blocking${back.blocking.length ? ` (${back.blocking.join('; ')})` : ''}, ${back.warnings} warnings${back.layoutEdits != null ? `; the layout kept ${back.layoutEdits} edits, ${back.layoutRoads} roads` : ''}`);
        await layoutReady(page);
        await page.waitForTimeout(800);
        await page.getByRole('button', { name: /Build the town/ }).click();
        await townReady(page);
        await page.waitForTimeout(800);
        const kept = await page.evaluate(() => window.__bench.state());
        if (kept.worldKey !== tweaked.worldKey || !kept.edited || kept.edits !== tweaked.edits) fault(`${renderer}: back to step 2 and on again, the town not kept as tweaked (${tweaked.edits} edits, key ${tweaked.worldKey} → ${kept.edits} edits, edited ${kept.edited}, key ${kept.worldKey})`);
        else console.log(`create: ${renderer}: back to step 2 and on again: the town kept with its ${kept.edits} edits`);
      }
    }

    if (shots.has('4')) {
      // Step 4: the town lived in, its households offered as cards; shot once the portraits in view are drawn.
      await page.setViewportSize(sizes[0]);
      await page.waitForTimeout(800);
      stepName = 'step4';
      const opened = Date.now();
      await page.getByRole('button', { name: /Choose a household/ }).click();
      await page.waitForFunction(() => document.querySelectorAll('.offer .card').length > 0, null, { timeout: 60_000, polling: 50 });
      const cardsAt = Date.now() - opened;
      /** The portraits in the cards on screen drawn (each has its picture). */
      const inView = () =>
        page
          .waitForFunction(
            () => {
              const list = document.querySelector('.offer .cards');
              if (!list) return false;
              const box = list.getBoundingClientRect();
              const faces = [...list.querySelectorAll('.face')].filter((f) => {
                const r = f.getBoundingClientRect();
                return r.bottom > box.top && r.top < box.bottom;
              });
              // (Scrolled to the end, the cards in view may show no faces: the last card's are above.)
              return list.querySelector('.card') !== null && faces.every((f) => f.querySelector('img'));
            },
            null,
            { timeout: 60_000, polling: 50 },
          )
          .catch(() => fault(`${renderer}: step 4's portraits in view not drawn within 60 s`));
      await inView();
      const viewAt = Date.now() - opened;
      await page
        .waitForFunction(() => [...document.querySelectorAll('.offer .face')].every((f) => f.querySelector('img')), null, { timeout: 120_000, polling: 100 })
        .catch(() => fault(`${renderer}: step 4's portraits not all drawn within 120 s`));
      const allAt = Date.now() - opened;
      const offer = await page.evaluate(() => ({
        step: document.querySelector('.side .head .eyebrow')?.textContent ?? '',
        cards: [...document.querySelectorAll('.offer .card[data-home]')].map((c) => c.getAttribute('data-home')),
        faces: document.querySelectorAll('.offer .face').length,
        households: Number(/(\d+) households/.exec(document.querySelector('.view .stats')?.textContent ?? '')?.[1] ?? NaN),
        names: [...document.querySelectorAll('.offer .card[data-home] .go')].slice(0, 6).map((b) => (b.getAttribute('aria-label') ?? b.textContent ?? '').replace(/^Play the /, '')),
      }));
      console.log(`create: ${renderer} step 4: ${offer.names.join(', ')}, …`);
      console.log(`create: ${renderer} step 4: ${offer.cards.length} cards of ${offer.households} households, ${offer.faces} portraits; cards ${cardsAt} ms, portraits in view ${viewAt} ms, all ${allAt} ms`);
      if (!/Step 4 of 5 · Household/.test(offer.step)) fault(`${renderer}: step 4 says "${offer.step}"`);
      if (offer.cards.length > 30 || offer.cards.length < Math.min(10, offer.households)) fault(`${renderer}: step 4 offers ${offer.cards.length} of ${offer.households} households`);
      await everySize('.offer .cards', inView);
      // (`--draft`: the tags shown over the stage too, their words and boxes, to compare the two clients' choice.)
      if (has('draft'))
        writeFileSync(
          join(out, 'tags4.json'),
          JSON.stringify(
            await page.evaluate(() =>
              [...document.querySelectorAll('.tag')]
                .map((t) => ({ text: t.textContent.trim().replace(/\s+/g, ' '), r: t.getBoundingClientRect().toJSON(), seen: getComputedStyle(t).visibility !== 'hidden' && getComputedStyle(t.parentElement).visibility !== 'hidden' }))
                .filter((t) => t.r.width > 0),
            ),
          ),
        );

      // A card chosen: its home lit, the camera on its area, the way on naming them.
      await page.setViewportSize(sizes[0]);
      await page.waitForTimeout(1200);
      await cardsTop(page);
      await page.locator('.offer .card[data-home] .pick').nth(2).click();
      await page.waitForTimeout(2500);
      const way = await page.evaluate(() => document.querySelector('.view .actions .btn.primary')?.textContent?.trim() ?? '');
      if (!/^Play the .+s →$/.test(way)) fault(`${renderer}: with a card chosen the way on says "${way}"`);
      await shoot(`${sizes[0].width}x${sizes[0].height}-chosen`);
      // Show others: other households.
      await page.getByRole('button', { name: /Show others/ }).click();
      await page.waitForTimeout(400);
      await inView();
      await page.waitForTimeout(1500);
      const others = await page.evaluate(() => [...document.querySelectorAll('.offer .card[data-home]')].map((c) => c.getAttribute('data-home')));
      const again = others.filter((s) => offer.cards.includes(s)).length;
      console.log(`create: ${renderer} step 4: Show others offers ${others.length}, ${again} of them shown before`);
      if (offer.households > offer.cards.length + 10 && again) fault(`${renderer}: Show others offered ${again} households again`);
      await shoot(`${sizes[0].width}x${sizes[0].height}-others`);
    }
    if (shots.has('5')) {
      // Step 5: the third card's household played (after step 4's Show others when it was shot): their home on the
      // stage and the homes to choose from, shot once its faces are drawn and the camera has come to the home.
      await page.setViewportSize(sizes[0]);
      if (!shots.has('4')) {
        await page.getByRole('button', { name: /Choose a household/ }).click();
        await page.waitForFunction(() => document.querySelectorAll('.offer .card[data-home]').length > 2, null, { timeout: 60_000, polling: 50 });
      }
      stepName = 'step5';
      const go = page.locator('.offer .card[data-home] .go').nth(2);
      await cardsTop(page, go);
      const who = (await go.getAttribute('aria-label')) ?? '';
      await go.click();
      await page.waitForFunction(() => /Step 5 of 5/.test(document.querySelector('.side .head .eyebrow')?.textContent ?? ''), null, { timeout: 60_000, polling: 100 });
      await page.locator('.btn.move-in').waitFor({ timeout: 60_000 });
      await page
        .waitForFunction(() => [...document.querySelectorAll('.side .face')].every((f) => f.querySelector('img')), null, { timeout: 60_000, polling: 100 })
        .catch(() => fault(`${renderer}: step 5's faces not drawn within 60 s`));
      await page.waitForTimeout(3500);
      console.log(`create: ${renderer} step 5: ${who}`);
      await shoot(`${sizes[0].width}x${sizes[0].height}`);
      if (shots.has('lot')) await lotShots(`${sizes[0].width}x${sizes[0].height}`);
    }
    await context.close();
  }
} finally {
  await browser.close();
  stop();
  files?.stop();
}
console.log(faults ? `create: ${faults} fault(s); pictures in ${out}` : `create: clean; pictures in ${out}`);
process.exitCode = faults ? 1 : 0;
