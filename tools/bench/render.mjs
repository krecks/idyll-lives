#!/usr/bin/env bun
/**
 * The rendering benchmark (`web/src/debug/bench.ts`) over a matrix: starts Vite, opens
 * `?bench=<scene>` in Chromium on the real GPU (WebGPU, and WebGL2 with `&renderer=webgl`)
 * at 1920×1080, device pixel ratio 1, once per preset × backend × scenario × CPU slow-down ×
 * diagnostic, and writes every result as JSON and a markdown table (medians when `--runs` > 1).
 *
 *   bun tools/bench/render.mjs [options]
 *     --port 5221              Vite's port (it starts its own; `--url http://localhost:5221` uses a running one)
 *     --preview                the production build (`vite preview` of web/dist: compressed textures and
 *                              models, minified code; what players get) instead of the dev server; `--build` builds it first
 *     --prod                   a production build made for the benchmark (`lib/build.mjs`: `VITE_BENCH=1`, kept in
 *                              bench-results/.dist/<key> and reused while web/ is the same), served by `vite preview`;
 *                              its textures are the sources unless `--assets prod` (pictures compare with the dev server's)
 *     --attach [keep|<port>]   the pages a kept browser holds loaded (`keep.mjs`; `--url` picks the build), used as
 *                              they are and reset after: no game load
 *     --scene village          web/public/bench/<scene>.json(.gz)
 *     --presets low,medium,high
 *     --client ts|rs           the TypeScript client (default, `/`) or the Rust client (`/rs/`, a build with the bench hooks:
 *                              `--prod`, or `cargo client-loader --bench` behind a dev server); rs has no backend axis and
 *                              runs without `--enable-unsafe-webgpu`. Every row of results.json says its `client` and `schema`
 *     --backends webgpu        (ts only; `--backends webgpu,webgl` for both: rs is WebGPU alone)
 *     --table <results.json>   the table of a results file again (an older one too: no `client`, schema 1 are read as ts)
 *     --scenarios orbit-day,orbit-night,dusk,build,wide   (also roam: a loop over the town at 12 m/s, the
 *                              street streaming and the focus lot changing as it goes; mirror-day, mirror-night, mirror-still:
 *                              the home lot's mirror in view from inside its room, the walls up, the
 *                              camera swinging before it or held (mirror-still: the game paused, nothing moving: a
 *                              client that holds a still picture draws 0 frames and sleeps; rs `clientMs`: its
 *                              thread's work a second); town-zoom: the zoom out from the home to the whole town, 900 m, and back in, 60 s, in a Big world: `--scene bigworld` and
 *                              `--secs 60` unless given)
 *     --throttle 1,3           CPU slow-down factors (CDP Emulation.setCPUThrottlingRate)
 *     --diags none,noshadows   one run each ('+' joins several: noshadows+noaa)
 *     --res 1                  resolution: 1 (every line the window has), 720, 1080, 1440, 2160, or auto
 *     --secs 20 --warmup 5 --runs 1
 *     --throughput             no vsync and no frame-rate limit: frames as fast as they can be made
 *     --hud 0|1                the game's interface during the run (default 0: measure the renderer;
 *                              1 measures the interface too, which Build mode's catalog dominates)
 *     --world <place>          `--scene bigworld`'s world: a place (default the countryside; `big=`), and
 *     --options town=city,…    its options (the place's own where not given; `options=`)
 *     --extra 'k=v&k=v'        more URL flags for every run
 *     --out <dir>              default <repo>/bench-results/<time>/
 *   --shots <dir>              fixed poses, paused (`diag=freeze`, `hud=0`): one PNG per preset × backend × pose
 *     --poses orbit-day-0,…    which (`POSES`; `play`: the play set, the pictures a change to the look is judged by;
 *                              `day`: the day set, the play camera over three homes at three hours of the day;
 *                              `ref`: the reference set, the home lot at 8 hours (render-plan/reference.md);
 *                              `close`: the close set, the play camera zoomed all the way in (6 m) by day, at dusk
 *                              and by night, and the garden by night;
 *                              `town`: the town view, over the main town's centre and over the home from 150, 400
 *                              and 900 m at midday, at dusk and by night, the game in its `town-day|dusk|night` scenes
 *                              with the interface, or `--scene bigworld` for the drawing alone)
 *     --census                 with --client rs: beside each picture the draw commands of every view by kind
 *                              (`__bench.draws()`, `<picture>.census.json`), and the renderer's memory (`__memCensus()`, `.mem.json`)
 *     --reload-per-pose        a page for every picture (as before 2026-11-20) instead of one page per scene stepped
 *                              through its poses and hours (`window.__bench`, `web/src/debug/bench.ts`)
 *     --pages [gallery,…]      with --shots: the dev pages instead (`PAGES`: the gallery, clips, residents and
 *                              poses benches, each held still), one PNG per page × backend × diag
 *   --compare <dirA> <dirB>    pixel differences between two shot folders (and `--out` for the difference images):
 *                              `cargo shots compare`, which can be run by itself
 *   --headless / --headed      without or with a window (see below)
 *   --jobs <file.json>         several runs in one go: a JSON list of command lines (each an array of the
 *                              options above), sharing one Vite server per mode and one browser per kind
 *   --fresh                    a new browser context per page, nothing cached (see below)
 *
 * Needs `bun run wasm` first, and Playwright: `PLAYWRIGHT=<path to playwright/index.mjs>` if it isn't
 * installed, `CHROME=<executable>` for a browser of your own.
 *
 * Measurements run in windows (far off to the right, `--left`): their timing is the real
 * display's. Shots, which don't time anything, run headless: no window, nothing takes the focus
 * from the app in front, and still the real GPU (Chromium's full build in its new headless mode;
 * not `chrome-headless-shell`, which draws in software, so a `CHROME` must be Chrome or Chrome for
 * Testing). `--headless` and `--headed` choose for either. A window's shots come out about 2 of
 * 255 brighter (the screen's colour profile), so compare shots taken the same way.
 *
 * The browser is kept for the whole invocation, with a profile under `bench-results/.browser/`: its
 * HTTP cache and compiled GPU shaders carry over from page to page and to later invocations (the
 * site's own storage is cleared before every page, so each one starts as a new player's would).
 * That shortens the loads and the shader compiles before a measurement's warm-up, not what is
 * measured; `--fresh` runs without it.
 */

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { attach, benchContext, CLIENT, keepInfo, launch, newWindow, openBench, ROOT, SCHEMA, serve, step, twoFrames, WEB } from './lib/browser.mjs';
import { benchBuild } from './lib/build.mjs';
import { worldFlags } from './worldFlags.mjs';

const SCENARIOS = {
  'orbit-day': 'cam=orbit&hour=13',
  'orbit-night': 'cam=orbit&hour=21',
  dusk: 'cam=dusk',
  build: 'cam=build&hour=13',
  wide: 'cam=wide&hour=13',
  // The camera's target along a loop over the town at 12 m/s (`--scenarios roam`; `--scene bigworld`: the village tiled 5 × 5 as a big world).
  roam: 'cam=roam&hour=13',
  // The home lot's mirror on screen all the time, the walls up (not in the default list: `--scenarios mirror-day,…`).
  'mirror-day': 'cam=mirror&hour=13',
  'mirror-night': 'cam=mirror&hour=21',
  'mirror-still': 'cam=mirror-still&hour=13',
  // The town view's zoom: from the home at the game's opening distance out to 900 m and
  // back in, once in 60 s, in a Big world (`SCENARIO_DEFAULTS`).
  'town-zoom': 'cam=zoom&hour=13',
  // The menus' town held from the main menu's angle (the `town-day` pose, timed: P2-FAR).
  'town-day': 'cam=town&hour=16.5',
};
/** What a scenario runs with unless the command line says otherwise: its scene and the seconds measured. */
const SCENARIO_DEFAULTS = { 'town-zoom': { scene: 'bigworld', secs: 60 } };
/** Screenshot poses: along the paths (seconds), by day and by night. */
const POSES = {
  'orbit-day-0': 'cam=orbit&hour=13&at=0',
  'orbit-day-10': 'cam=orbit&hour=13&at=10',
  'orbit-day-20': 'cam=orbit&hour=13&at=20',
  'orbit-day-30': 'cam=orbit&hour=13&at=30',
  'orbit-night-0': 'cam=orbit&hour=21&at=0',
  'orbit-night-20': 'cam=orbit&hour=21&at=20',
  'wide-day-0': 'cam=wide&hour=13&at=0',
  'wide-night-45': 'cam=wide&hour=21&at=45',
  'build-day-0': 'cam=build&hour=13&at=0',
  // The home lot's mirror in the middle of the view, the walls up (not in the default list: `--poses mirror-day-0,…`):
  // the swing's middle (at 0 s) and its far end (at 15 s).
  'mirror-day-0': 'cam=mirror&hour=13&at=0',
  'mirror-day-15': 'cam=mirror&hour=13&at=15',
  'mirror-night-0': 'cam=mirror&hour=21&at=0',
  // The play set (`--poses play`): the home lot as a game opens on it (24 m, beta 0.86) with the sun behind the
  // camera and ahead of it, at dusk and by night; the same with the walls up (the house whole, roof on); the lot
  // from across its street; and the menus' town from the main menu's angle.
  'play-day': 'cam=orbit&hour=13&at=0&beta=0.86',
  'play-day-b': 'cam=orbit&hour=13&at=20&beta=0.86',
  'play-dusk': 'cam=orbit&hour=19&at=0&beta=0.86',
  'play-night': 'cam=orbit&hour=21&at=0&beta=0.86',
  'up-day': 'cam=orbit&hour=13&at=0&beta=0.86&walls=up',
  'up-dusk': 'cam=orbit&hour=19&at=0&beta=0.86&walls=up',
  'up-night': 'cam=orbit&hour=21&at=0&beta=0.86&walls=up',
  // (Not in the play set: the walls down, for the wall-mode shots of the Rust client's cutaway, H-03.)
  'down-day': 'cam=orbit&hour=13&at=0&beta=0.86&walls=down',
  'street-day': 'cam=street&hour=13&walls=up',
  'street-night': 'cam=street&hour=21&walls=up',
  'town-day': 'cam=town&hour=16.5',
  // The day set (`--poses day`): the play camera by day over three homes of the scene, in the morning, at midday
  // and in the late afternoon. `home` is the home lot (`day-home-13` is `play-day`, `day-back-13` is `play-day-b`:
  // the same lot from its other side, the street in view); `east` a fuller house with shrubs at its foot, a hedge
  // and trees; `north` a fenced lot with its drive, the street and a neighbour's house whole.
  'day-home-9': 'cam=orbit&hour=9.5&at=0&beta=0.86',
  'day-home-13': 'cam=orbit&hour=13&at=0&beta=0.86',
  'day-home-16': 'cam=orbit&hour=16.5&at=0&beta=0.86',
  'day-back-13': 'cam=orbit&hour=13&at=20&beta=0.86',
  // A blackbird on the hedge of the lot south-west of the home (FIX-P2-B: the garden birds).
  'birds-day': 'cam=orbit&hour=13&at=10&beta=0.86&radius=12&tx=-16&tz=24',
  // The village's lit junctions south of the home (FIX-P2-B): the traffic lights and the pedestrians' heads near.
  'signals-day': 'cam=orbit&hour=13&at=0&beta=0.86&radius=30&tx=-40&tz=195',
  'signals-night': 'cam=orbit&hour=21&at=0&beta=0.86&radius=30&tx=-40&tz=195',
  'signals-night-b': 'cam=orbit&hour=21&at=20&beta=0.86&radius=30&tx=-40&tz=195',
  'day-east-9': 'cam=orbit&hour=9.5&at=0&beta=0.86&tx=34',
  'day-east-13': 'cam=orbit&hour=13&at=0&beta=0.86&tx=34',
  'day-east-16': 'cam=orbit&hour=16.5&at=0&beta=0.86&tx=34',
  'day-north-13': 'cam=orbit&hour=13&at=0&beta=0.86&tz=-34',
  'day-north-16': 'cam=orbit&hour=16.5&at=0&beta=0.86&tz=-34',
  // The close set (`--poses close`): the play camera zoomed all the way in (6 m, where a pixel is 4 mm and a finish's
  // texture, a bevel and a cushion's shape show), over the home lot from two sides by day, at dusk and by night, and
  // over the fuller house to the east; `garden-night` is the home's garden by night from 12 m (the lamps' pools, the
  // windows' light on the lawn).
  'close-day': 'cam=orbit&hour=13&at=0&beta=0.86&radius=6&tx=4&tz=2',
  'close-day-b': 'cam=orbit&hour=13&at=20&beta=0.86&radius=6&tx=4&tz=2',
  'close-dusk': 'cam=orbit&hour=19&at=0&beta=0.86&radius=6&tx=4&tz=2',
  'close-night': 'cam=orbit&hour=21&at=0&beta=0.86&radius=6&tx=4&tz=2',
  'close-east-day': 'cam=orbit&hour=13&at=0&beta=0.86&radius=6&tx=34',
  'close-east-night': 'cam=orbit&hour=21&at=0&beta=0.86&radius=6&tx=34',
  'garden-night': 'cam=orbit&hour=21&at=0&beta=0.86&radius=14&tz=5',
  // The reference set (`--poses ref`, render-plan/reference.md): the home lot at 8 hours from the play camera, the sun
  // behind it and ahead of it, and with the walls up: what the Rust client's lit core is matched to.
  'ref-8': 'cam=orbit&hour=8&at=0&beta=0.86',
  'ref-8-b': 'cam=orbit&hour=8&at=20&beta=0.86',
  'ref-8-up': 'cam=orbit&hour=8&at=0&beta=0.86&walls=up',
  // The sky set (`--poses sky`, H-07): the play camera at its lowest (beta 1.35, the game's limit) over the home lot,
  // the sky over the street, by day, at dusk from both sides (the sun's glow) and by night.
  'sky-day': 'cam=orbit&hour=13&at=0&beta=1.35',
  'sky-dusk': 'cam=orbit&hour=19&at=0&beta=1.35',
  'sky-dusk-b': 'cam=orbit&hour=19&at=20&beta=1.35',
  'sky-night': 'cam=orbit&hour=21&at=0&beta=1.35',
  // The water set (`--poses water`, R-16): the village's lake 230 m from the home (its middle near (740, 735)), from
  // 70 m over its near shore by day and at dusk, and from 30 m low over it (the ripples, the sky in it).
  'water-day': 'cam=orbit&hour=13&at=0&beta=1.0&radius=70&tx=125&tz=170',
  'water-dusk': 'cam=orbit&hour=19&at=0&beta=1.0&radius=70&tx=125&tz=170',
  'water-low': 'cam=orbit&hour=13&at=20&beta=1.25&radius=30&tx=125&tz=180',
  'water-sky': 'cam=orbit&hour=13&at=0&beta=1.35&radius=24',
};
/**
 * The town set (`--poses town`): the town view held over the main town's centre and over
 * the home, from 150 m (just into the town view), 400 m (the full town view) and 900 m (as far out as it goes), at
 * midday, at dusk and by night. Each is the game as a player has it there: a Big town with its residents, a household
 * of the player's and the interface (the town tags, the day bar), from a scene saved at that hour (`town-day`,
 * `town-dusk`, `town-night`: `scene.mjs` makes them, see its header). With `--scene` (`bigworld`, say) they are
 * of that scene instead, the interface hidden as in every other set.
 */
const TOWN_HOURS = { day: 13, dusk: 19.5, night: 23 };
const TOWN = [];
for (const over of ['centre', 'home']) {
  for (const radius of [150, 400, 900]) {
    for (const [name, hour] of Object.entries(TOWN_HOURS)) {
      POSES[`town-${over}-${radius}-${name}`] = `cam=over&over=${over}&radius=${radius}&hour=${hour}`;
      TOWN.push(`town-${over}-${radius}-${name}`);
    }
  }
}
// The town view at 783 m over the centre (RUST-PLAN.md 7's budget height), not in the town set.
for (const [name, hour] of Object.entries(TOWN_HOURS)) POSES[`town-centre-783-${name}`] = `cam=over&over=centre&radius=783&hour=${hour}`;
/** The town set's scene for a pose: the town saved at the pose's hour. */
const townScene = (pose) => `town-${pose.slice(pose.lastIndexOf('-') + 1)}`;
/** `--poses play`: the pictures a change to the look is judged by. */
const PLAY = ['play-day', 'play-day-b', 'play-dusk', 'play-night', 'up-day', 'up-dusk', 'up-night', 'wide-day-0', 'wide-night-45', 'street-day', 'street-night', 'town-day'];
/** `--poses day`: the play camera by day, where a change to the daytime look has to show. */
const DAY = ['day-home-9', 'day-home-13', 'day-home-16', 'day-back-13', 'day-east-9', 'day-east-13', 'day-east-16', 'day-north-13', 'day-north-16', 'up-day'];
/** `--poses close`: the play camera zoomed all the way in, where a change to a finish, an edge or a soft thing has to show. */
const CLOSE = ['close-day', 'close-day-b', 'close-dusk', 'close-night', 'close-east-day', 'close-east-night', 'garden-night'];
/** `--poses ref`: the reference pictures of the Rust client's lit core. */
const REF = ['ref-8', 'ref-8-b', 'ref-8-up'];
/** `--poses sky`: the sky over the street (H-07). */
const SKY = ['sky-day', 'sky-dusk', 'sky-dusk-b', 'sky-night'];
/** `--poses water`: the village's lake (R-16). */
const WATER = ['water-day', 'water-dusk', 'water-low'];
/** Poses outside the default list. */
const NAMED_ONLY = /^(mirror|play|up|down|street|town|day|close|garden|ref|sky|water)-/;

/**
 * Dev pages for `--shots --pages`: each held still (no wind, clips at a set time, residents' time
 * stepped by hand) so the same build draws the same picture. `webgl`: whether the page can draw
 * with WebGL2 (`renderer=webgl`); `prepare`: run in the page once it is ready (residents posed).
 */
const PAGES = {
  'gallery-objects': { path: '/gallery.html', query: 'keys=model.sofa,model.armchair,model.bedDouble,model.fridge,model.bathtub,model.bookcaseTall,model.wardrobe,model.toilet,model.mirror,model.tableLamp&scale=adult&still', webgl: true },
  'gallery-nature': { path: '/gallery.html', query: 'still', webgl: true },
  // A few things close up, without labels: the furniture's finishes and the trees' foliage (the sheets to judge a look by).
  'gallery-furniture': { path: '/gallery.html', query: 'keys=model.sofa,model.armchair,model.fridge,model.bedDouble,model.bathtub,model.bookcaseTall&cols=3&labels=0&still', webgl: true },
  'gallery-trees': { path: '/gallery.html', query: 'keys=model.tree,model.tree.maple,model.tree.birch,model.pine,model.bush,model.hedge&cols=3&labels=0&still', webgl: true },
  // The broadleaved trees, whose crowns are leaf cards (`--extra 'camera=game&at=model.tree.birch'`: one from the game's camera; `--extra far`: their far versions).
  'gallery-broadleaves': { path: '/gallery.html', query: 'keys=model.tree,model.tree.maple,model.tree.birch,model.tree.blossom,model.tree.fruit,model.tree.japaneseMaple,model.tree.magnolia,model.tree.willow,model.garden.lemonTree&cols=3&labels=0&still', webgl: true },
  // Six things each, close up and without labels: seats and beds (cushions, bedding), draped and stuffed things, wooden
  // furniture, plain-finished appliances and fittings, the shrubs and hedges, and the conifers. The sheets a change to a
  // texture set, a soft form, a plain finish or the planting is judged by.
  'gallery-soft': { path: '/gallery.html', query: 'keys=model.sofa,model.sofaThree,model.armchairWingback,model.armchairLeather,model.bedDouble,model.bedKing&cols=3&labels=0&still', webgl: true },
  'gallery-drape': { path: '/gallery.html', query: 'keys=model.curtains,model.towelRail,model.towelStack,model.beanBag,model.floorCushion,model.bedCanopy&cols=3&labels=0&still', webgl: true },
  'gallery-wood': { path: '/gallery.html', query: 'keys=model.diningTable,model.chairWindsor,model.bookcaseTall,model.dresser,model.deskWriting,model.chinaCabinet&cols=3&labels=0&still', webgl: true },
  'gallery-plain': { path: '/gallery.html', query: 'keys=model.fridge,model.laundryWasher,model.wallOven,model.wardrobe,model.bathtub,model.toilet&cols=3&labels=0&still', webgl: true },
  'gallery-shrubs': { path: '/gallery.html', query: 'keys=model.bush,model.bush.flowering,model.bush.small,model.hedge,model.garden.hedge,model.garden.topiaryCone&cols=3&labels=0&still', webgl: true },
  'gallery-conifers': { path: '/gallery.html', query: 'keys=model.pine,model.spruce,model.cypress&cols=3&labels=0&still', webgl: true },
  clips: { path: '/clips.html', query: 'keys=model.fridge,model.sofa,model.wardrobe,model.shower&t=0.6', webgl: true },
  characters: { path: '/characters.html', query: 'manual', webgl: true },
  // The residents' sheets (`characters.ts`): from the side, the heads close up, every skin, hairstyle, garment and
  // build, and the stages from the game's camera as a game opens (24 m) and zoomed all the way in (6 m).
  'characters-side': { path: '/characters.html', query: 'manual&view=side&labels=0', webgl: true },
  'characters-heads': { path: '/characters.html', query: 'manual&closeup=1&labels=0', webgl: true },
  'characters-close': { path: '/characters.html', query: 'manual&builds=all&closeup=1&labels=0&radius=1.3', webgl: true },
  'characters-hands': { path: '/characters.html', query: 'manual&builds=all&family=male&closeup=1&gap=0.9&radius=0.75&y=0.84&labels=0', webgl: true },
  'characters-feet': { path: '/characters.html', query: 'manual&builds=all&family=female&closeup=1&gap=0.9&radius=0.8&y=0.1&beta=1.15&alpha=1.0&labels=0', webgl: true },
  'characters-skins': { path: '/characters.html', query: 'manual&skins=all&closeup=1&labels=0', webgl: true },
  'characters-hair': { path: '/characters.html', query: 'manual&hair=all&labels=0', webgl: true },
  'characters-tops': { path: '/characters.html', query: 'manual&tops=all&labels=0', webgl: true },
  'characters-builds': { path: '/characters.html', query: 'manual&builds=all&labels=0', webgl: true },
  'characters-game': { path: '/characters.html', query: 'manual&camera=game&labels=0', webgl: true },
  'characters-near': { path: '/characters.html', query: 'manual&camera=near&labels=0', webgl: true },
  // One resident as the household creator's face view frames them (half a metre of face down the picture), bald, to
  // judge the head's outline: `--extra hd=1` draws the close-up body the creator's stage draws, without it the body.
  'characters-creator': { path: '/characters.html', query: 'manual&family=male&stage=youngAdult&closeup=1&labels=0&fov=0.46&radius=1.07&skin=%23F3D6C2&hairStyle=none&t=0', webgl: true },
  'characters-creator-female': { path: '/characters.html', query: 'manual&family=female&stage=youngAdult&closeup=1&labels=0&fov=0.46&radius=1.07&skin=%23F3D6C2&hairStyle=none&t=0', webgl: true },
  'characters-faces': { path: '/characters.html', query: 'manual&face=moods&family=female&cols=6&closeup=1&labels=0', webgl: true },
  // The faces of their own (the identity channels): the shared face, then each channel at -1 and at +1, four channels
  // a line, and a line of random faces (`--extra only=jawWidth,chinLength&per=2&radius=1.6`: a few of them, larger).
  'characters-identity': { path: '/characters.html', query: 'manual&faces=all&family=male&closeup=1&t=0', webgl: true },
  'characters-identity-female': { path: '/characters.html', query: 'manual&faces=all&family=female&closeup=1&t=0', webgl: true },
  // Random faces alone, eight men and eight women (`--extra family=male`: one family, larger).
  'characters-identity-random': { path: '/characters.html', query: 'manual&faces=random&closeup=1&t=0&cols=4', webgl: true },
  // The sliders' corners: every channel at -1, at +1, and at one end or the other (the furthest a face goes).
  'characters-identity-ends': { path: '/characters.html', query: 'manual&faces=ends&closeup=1&t=0&cols=5', webgl: true },
  poses: { path: '/poses.html', query: 'manual&labels=0', webgl: true, prepare: () => window.__poses.advance(2) },
  previews: { path: '/previews.html', query: '', webgl: true },
  // The catalog's pictures of a fixed set of things: soft, wooden, plain-finished and planted, as Buy mode shows them.
  'previews-catalogue': { path: '/previews.html', query: 'ids=sofa,armchairWingback,armchairLeather,bedDouble,towelRail,curtains,diningTable,chairWindsor,bookcaseTall,dresser,fridge,laundryWasher,wardrobe,bathtub,tableLamp,rugLarge,bush,garden.hedge,garden.topiary,pine', webgl: true },
  // The household creator's stage itself, at its face view (`--extra hd=0`: with the body, where it draws the close-up body).
  'previews-stage': { path: '/previews.html', query: 'stage=male&zoom=1&bald', webgl: true },
  'previews-stage-female': { path: '/previews.html', query: 'stage=female&zoom=1&bald', webgl: true },
  'poses-close': { path: '/poses.html', query: 'manual&only=sofa,sleep,cook,bath,piano,hug&cols=3&labels=0', webgl: true, prepare: () => window.__poses.advance(2) },
};

/** One run's options, from its command line or from one job of `--jobs`. */
function optionsOf(args) {
  const flag = (name, fallback) => {
    const i = args.indexOf(`--${name}`);
    return i >= 0 && args[i + 1] !== undefined && !args[i + 1].startsWith('--') ? args[i + 1] : fallback;
  };
  const has = (name) => args.includes(`--${name}`);
  const list = (name, fallback) => flag(name, fallback).split(',').map((s) => s.trim()).filter(Boolean);
  const shots = has('shots');
  const stamp = new Date().toISOString().replace(/\.\d+Z$/, '').replace(/[:T]/g, '-');
  return {
    args,
    flag,
    has,
    list,
    port: Number(flag('port', '5221')),
    url: flag('url', null),
    preview: has('preview'),
    build: has('build'),
    prod: has('prod'),
    assets: flag('assets', 'source'),
    attach: has('attach') ? flag('attach', 'keep') : null,
    reload: has('reload-per-pose'),
    fresh: has('fresh'),
    scene: flag('scene', 'village'),
    presets: list('presets', shots ? 'medium' : 'low,medium,high'),
    backends: CLIENT === 'rs' ? ['webgpu'] : list('backends', 'webgpu'),
    scenarios: list('scenarios', 'orbit-day,orbit-night,dusk,build,wide'),
    throttles: list('throttle', '1').map(Number),
    diags: list('diags', 'none'),
    res: flag('res', '1'),
    secs: Number(flag('secs', '20')),
    // (At least 5 s: the wasm's tier-up and the first builds are over before a measure.)
    warmup: Math.max(5, Number(flag('warmup', shots ? '6' : '5'))),
    runs: Number(flag('runs', '1')),
    extra: flag('extra', ''),
    world: worldFlags(flag, null),
    throughput: has('throughput'),
    hud: flag('hud', '0'),
    headed: has('headed') || (!shots && !has('headless')),
    left: Number(flag('left', '2600')),
    out: flag('out', shots ? flag('shots') : join(ROOT, 'bench-results', stamp)),
  };
}

/**
 * What all the jobs of one invocation share: a Vite server per mode (dev, preview), started on first
 * use, and a browser per kind (headless, a window, a window without vsync), each launched once and
 * kept until the end. A browser keeps its profile in `bench-results/.browser/<kind>-<port>/`, so its
 * HTTP cache and its compiled GPU shaders carry over from page to page and from one invocation to the
 * next; each page still starts with the site's storage (saves, settings) cleared. `--fresh`: a new
 * context per page, nothing kept (as before).
 */
const servers = new Map();
const browsers = new Map();
let built = false;
let nextPort = null;
/** The port the browser profiles are named by: the first job's. */
let profilePort = null;
const quit = [];
process.on('exit', () => {
  for (const kill of quit) kill();
});

/** The base URL of the server a job's pages come from (building `web/dist` first for `--build`, once). */
async function serverFor(o) {
  profilePort ??= o.port;
  if (o.url) return o.url;
  // (A kept browser's first build, unless `--url` names another of them.)
  if (o.attach === 'keep') return keepInfo().builds[0].url;
  if (o.prod) {
    if (!servers.has('prod')) {
      nextPort ??= o.port;
      const port = nextPort++;
      servers.set(
        'prod',
        benchBuild({ assets: o.assets }).then(async ({ dir }) => {
          const { url, stop } = await serve({ mode: 'preview', port, outDir: dir });
          quit.push(stop);
          return url;
        }),
      );
    }
    return servers.get('prod');
  }
  if (o.build && !built) {
    const build = spawn(`${WEB}node_modules/.bin/vite`, ['build'], { cwd: WEB, stdio: ['ignore', 'ignore', 'inherit'] });
    await new Promise((resolve, reject) => build.on('exit', (code) => (code ? reject(new Error(`vite build failed (${code})`)) : resolve())));
    built = true;
  }
  const mode = o.preview ? 'preview' : 'dev';
  if (!servers.has(mode)) {
    nextPort ??= o.port;
    const port = nextPort++;
    servers.set(
      mode,
      serve({ mode, port }).then(({ url, stop }) => {
        quit.push(stop);
        return url;
      }),
    );
  }
  return servers.get(mode);
}


/** The browser for a job's kind: `{ context }` (kept, with its profile) or `{ browser }` (`--fresh`). */
async function browserFor(o) {
  if (o.attach) {
    if (!browsers.has('attached')) browsers.set('attached', attach(o.attach));
    return browsers.get('attached');
  }
  const kind = `${o.headed ? 'window' : 'headless'}${o.throughput ? '-fast' : ''}${o.fresh ? '-fresh' : ''}`;
  if (!browsers.has(kind)) {
    browsers.set(
      kind,
      (async () => {
        // (One profile per kind and port, the first job's: two invocations at once, on their own ports, don't share one.)
        const profileDir = o.fresh ? null : join(ROOT, 'bench-results', '.browser', `${kind}-${profilePort ?? o.port}`);
        const b = await launch({ headless: !o.headed, throughput: o.throughput, profileDir });
        if (!b.context) return b;
        // Its first window stays open (the browser with it), out of the way like the others; each page gets a window of its own (`newWindow`).
        const first = b.context.pages()[0] ?? (await b.context.newPage());
        if (o.headed) await place(b.context, first, o.left);
        return b;
      })(),
    );
  }
  return browsers.get(kind);
}

/** Moves a page's window far off to the right (`--left`). */
async function place(context, page, left) {
  try {
    const cdp = await context.newCDPSession(page);
    const { windowId } = await cdp.send('Browser.getWindowForTarget');
    await cdp.send('Browser.setWindowBounds', { windowId, bounds: { left, top: 0 } });
    await cdp.detach();
  } catch {
    // (Some window managers refuse; it still runs.)
  }
}

/** Opens one benchmark page and waits for `key` on window (its result, or readiness for a screenshot); `done()` closes it. */
async function open(o, query, throttle, key, timeoutMs, path = '/') {
  const base = await serverFor(o);
  const b = await browserFor(o);
  // A kept browser's page with this scene and these settings, used as it is (`keep.mjs`); else a new one in it.
  if (b.attached) return openBench(b.context, base, query, { attached: true, timeoutMs, path, key });
  // A window of its own in the kept browser, or a new context (`--fresh`); placed off to the right, and slowed down.
  const context = b.context ?? (await benchContext(b.browser));
  const newPage = async () => {
    const page = b.context ? await newWindow(context) : await context.newPage();
    if (o.headed) await place(context, page, o.left);
    // (The session stays open: the slow-down lasts while it does.)
    if (throttle > 1) await (await context.newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: throttle });
    return page;
  };
  try {
    const opened = await openBench(context, base, query, { timeoutMs, path, key, newPage });
    return b.context ? opened : { ...opened, done: () => context.close() };
  } catch (err) {
    if (!b.context) await context.close();
    throw err;
  }
}

const queryOf = (o, preset, backend, more, scene = o.scene) =>
  [`bench=${scene}`, `quality=${preset}`, backend === 'webgl' ? 'renderer=webgl' : '', `res=${o.res}`, o.world.world ? `big=${o.world.world}` : '', o.world.query ? `options=${o.world.query}` : '', more, o.extra].filter(Boolean).join('&');

/** One job: a comparison, shots, page shots or a measured matrix. */
async function run(o) {
  if (o.has('table')) {
    console.log(table(o, JSON.parse(readFileSync(o.flag('table'), 'utf8'))));
    return;
  }
  if (o.has('compare')) {
    const i = o.args.indexOf('--compare');
    return compare(o.args[i + 1], o.args[i + 2], o.flag('out', null));
  }
  mkdirSync(o.out, { recursive: true });
  if (o.has('shots') && o.has('pages')) await pageShots(o);
  else if (o.has('shots')) await shots(o);
  else await matrix(o);
}

const argv = process.argv.slice(2);
const top = optionsOf(argv);
// `--jobs <file.json>`: a list of command lines (arrays of arguments) run one after another in this one session.
const jobs = top.flag('jobs', null) ? JSON.parse(readFileSync(top.flag('jobs'), 'utf8')) : [argv];
let failed = 0;
try {
  for (const [i, job] of jobs.entries()) {
    const started = performance.now();
    if (jobs.length > 1) console.log(`\n=== job ${i + 1}/${jobs.length}: ${job.join(' ')}`);
    try {
      await run(optionsOf(job));
    } catch (err) {
      failed++;
      console.log(`job failed: ${err}`);
    }
    if (jobs.length > 1) console.log(`=== job ${i + 1} took ${((performance.now() - started) / 1000).toFixed(0)} s`);
  }
} finally {
  for (const b of browsers.values()) {
    const { context, browser, attached } = await b.catch(() => ({}));
    // (A kept browser stays as it is: only the connection goes.)
    if (attached) await browser.close().catch(() => {});
    else await (context ?? browser)?.close();
  }
  for (const kill of quit) kill();
}
process.exit(failed ? 1 : 0);

async function matrix(o) {
  const { runs, backends, presets, throttles, scenarios, diags, secs, warmup, hud, throughput, out } = o;
  const results = [];
  const total = runs * backends.length * presets.length * throttles.length * scenarios.length * diags.length;
  let n = 0;
  for (let run = 0; run < runs; run++) {
    for (const backend of backends) {
      for (const preset of presets) {
        for (const throttle of throttles) {
          for (const scenario of scenarios) {
            for (const diag of diags) {
              const d = diag === 'none' ? '' : diag.replaceAll('+', ',');
              const label = [preset, backend, scenario, `cpu${throttle}`, diag, throughput ? 'fast' : 'vsync'].join('-');
              // (A scenario's own scene and length, unless the command line gives them.)
              const own = SCENARIO_DEFAULTS[scenario] ?? {};
              const runSecs = o.args.includes('--secs') ? secs : (own.secs ?? secs);
              const scene = o.args.includes('--scene') ? o.scene : (own.scene ?? o.scene);
              const query = queryOf(o, preset, backend, [SCENARIOS[scenario] ?? scenario, d && `diag=${d}`, `secs=${runSecs}`, `warmup=${warmup}`, `hud=${hud}`, `label=${label}`].filter(Boolean).join('&'), scene);
              n++;
              process.stdout.write(`[${n}/${total}] ${label} … `);
              let result;
              let opened = null;
              try {
                opened = await open(o, query, throttle, '__benchResult', (warmup + runSecs) * 1000 + 240_000);
                result = await opened.page.evaluate(() => window.__benchResult);
              } catch (err) {
                result = { ok: false, error: String(err), label };
              } finally {
                await opened?.done();
              }
              if (!result.ok) failed++;
              Object.assign(result, { client: CLIENT, schema: SCHEMA, cell: { preset, backend, scenario, throttle, diag, throughput, run } });
              results.push(result);
              console.log(result.ok ? `${result.fps.toFixed(1)} fps, frame p50 ${result.interval?.p50.toFixed(1)} ms, CPU ${result.fps >= 1 ? result.cpu.frame.avg.toFixed(1) : `held (client ${result.clientMs?.perSecond.toFixed(1)} ms, ${result.drawsPerSecond?.toFixed(0)} draws a second)`} ms, GPU ${result.gpu.frame ? result.gpu.frame.avg.toFixed(1) : 'n/a'} ms${result.gpu.overlapped ? ' (overlapped: not GPU time)' : ''}` : `failed: ${result.error}`);
              writeFileSync(join(out, 'results.json'), JSON.stringify(results, null, 1));
            }
          }
        }
      }
    }
  }
  const md = table(o, results);
  writeFileSync(join(out, 'results.md'), md);
  console.log(`\n${md}\nwritten to ${out}`);
}

/** A row's client as the table says it: rows made before `client` existed (schema 1) are the TypeScript client's, WebGL2 ones marked. */
function clientOf(r) {
  return `${r.client ?? 'ts'}${r.cell?.backend === 'webgl' ? ' (webgl)' : ''}`;
}

/** Medians over runs, one row per cell. */
function table(o, results) {
  const { scene, res, throughput, secs, warmup, runs } = o;
  const median = (xs) => {
    const s = xs.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
    return s.length ? (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2 : NaN;
  };
  const cells = new Map();
  for (const r of results) {
    const c = r.cell;
    const key = [r.client ?? 'ts', c.preset, c.backend, c.scenario, c.throttle, c.diag].join('|');
    if (!cells.has(key)) cells.set(key, []);
    cells.get(key).push(r);
  }
  const f = (x, d = 1) => (Number.isFinite(x) ? x.toFixed(d) : '–');
  // (Scenarios that ran with a scene and a length of their own: `SCENARIO_DEFAULTS`.)
  const own = [...new Set(results.filter((r) => r.ok && (r.scene !== scene || Math.round(r.secs) !== secs)).map((r) => ` ${r.cell.scenario}: scene \`${r.scene}\`, ${Math.round(r.secs)} s.`))].join('');
  const rows = [
    `Scene \`${scene}\`, 1920×1080 at DPR 1, resolution ${res}, ${throughput ? 'no vsync (throughput)' : 'vsync'}, ${secs} s after ${warmup} s warm-up, median of ${runs} run(s).${own}`,
    '',
    '| client | preset | scenario | diag | CPU× | fps | frame p50 / p95 / p99 ms | CPU ms (update + draw) | GPU ms avg / p95 | draws (shadow / mirror) | triangles M (shadow / mirror) | passes · M px×samples · targets MB | residents ms | lighting /s | reflections /s | sun map /s (whole + moving only) | long tasks | fingerprint |',
    '|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|',
  ];
  for (const list of cells.values()) {
    const ok = list.filter((r) => r.ok);
    const c = list[0].cell;
    if (!ok.length) {
      rows.push(`| ${clientOf(list[0])} | ${c.preset} | ${c.scenario} | ${c.diag} | ${c.throttle} | failed: ${list[0].error ?? ''} |`);
      continue;
    }
    const m = (get) => median(ok.map(get));
    const r = ok[0];
    rows.push(
      `| ${clientOf(r)} | ${c.preset} | ${c.scenario} | ${c.diag} | ${c.throttle} | ${f(m((x) => x.fps))} | ${f(m((x) => x.interval?.p50))} / ${f(m((x) => x.interval?.p95))} / ${f(m((x) => x.interval?.p99))} | ${r.fps >= 1 || !r.clientMs ? `${f(m((x) => x.cpu?.frame.avg), 2)} (${f(m((x) => x.cpu?.update.avg), 2)} + ${f(m((x) => x.cpu?.render.avg), 2)})` : `held: ${f(m((x) => x.clientMs.perSecond), 2)} ms/s, ${f(m((x) => x.drawsPerSecond), 0)} draws/s`} | ${r.gpu.frame ? `${f(m((x) => x.gpu.frame?.avg), 2)} / ${f(m((x) => x.gpu.frame?.p95), 2)}${r.gpu.overlapped ? ' (overlapped)' : ''}` : 'n/a'} | ${f(m((x) => x.drawCalls.total), 0)} (${f(m((x) => x.drawCalls.shadow), 0)} / ${f(m((x) => x.drawCalls.mirrors), 0)}) | ${f(m((x) => x.triangles.total / 1e6), 2)} (${f(m((x) => x.triangles.shadow / 1e6), 2)} / ${f(m((x) => x.triangles.mirrors / 1e6), 2)}) | ${r.passes.length} · ${f(r.pixelSamples / 1e6, 1)} · ${f(m((x) => x.targetBytes / 1e6), 0)} | ${f(m((x) => x.residentsMs), 2)} | ${f(m((x) => x.lightingPerSecond), 1)} | ${f(m((x) => x.reflectionsPerSecond ?? 0), 1)} | ${f(m((x) => x.sunShadowsPerSecond?.whole ?? 0), 1)} + ${f(m((x) => x.sunShadowsPerSecond?.moving ?? 0), 1)} | ${f(m((x) => x.longTasks.count), 0)} | ${r.fingerprint} |`,
    );
  }
  return rows.join('\n') + '\n' + passTable(cells, median, f);
}

/**
 * The Rust client's GPU time by pass (`gpu.passes` of a schema-2 rs row; `crates/client/render/src/timing.rs`): one
 * column a pass name. A cell is the pass' own time a frame (the part of the frame that ended with it: own times add
 * up to `busy`), then the mean stamp of one pass (on Apple GPUs a stamp holds the fragment work of the passes before
 * it), `×n` where a frame has several and `n %` where not every frame has it.
 */
function passTable(cells, median, f) {
  const lists = [...cells.values()].map((list) => list.filter((r) => r.ok && r.gpu?.passes?.some((p) => 'own' in p))).filter((ok) => ok.length);
  if (!lists.length) return '';
  const names = [...new Set(lists.flatMap((ok) => ok.flatMap((r) => r.gpu.passes.map((p) => p.name))))];
  const rows = ['', 'GPU ms a frame by pass: own (stamp of one pass, × passes a frame, share of frames).', '', `| client | preset | scenario | diag | frame | busy | ${names.join(' | ')} |`, `|---|---|---|---|---|---|${names.map(() => '---|').join('')}`];
  for (const ok of lists) {
    const c = ok[0].cell;
    const m = (get) => median(ok.map(get));
    const cell = (name) => {
      const of = (r) => r.gpu.passes.find((p) => p.name === name);
      if (!ok.some(of)) return '–';
      const [count, share] = [m((r) => of(r)?.count), m((r) => of(r)?.share)];
      return `${f(m((r) => of(r)?.own ?? 0), 2)} (${f(m((r) => of(r)?.ms), 2)}${count > 1.005 ? ` ×${f(count, 0)}` : ''}${share < 0.995 ? `, ${f(share * 100, 0)} %` : ''})`;
    };
    rows.push(`| ${clientOf(ok[0])} | ${c.preset} | ${c.scenario} | ${c.diag} | ${f(m((r) => r.gpu.frame?.avg), 2)} | ${f(m((r) => r.gpu.passes.reduce((a, p) => a + p.own, 0)), 2)} | ${names.map(cell).join(' | ')} |`);
  }
  return rows.join('\n') + '\n';
}

/**
 * The poses' pictures, one page per scene × preset × backend × diag stepped through its poses and hours
 * (`window.__bench`: `lib/browser.mjs` `step`), each pose settled before its picture; the menus' town (`cam=town`)
 * and Build mode (`cam=build`) on a page of their own. `--reload-per-pose`: a page for every picture, as before.
 */
async function shots(o) {
  const { backends, presets, diags, warmup, out } = o;
  const poses = o.list('poses', Object.keys(POSES).filter((p) => !NAMED_ONLY.test(p)).join(',')).flatMap((p) => (p === 'play' ? PLAY : p === 'day' ? DAY : p === 'close' ? CLOSE : p === 'ref' ? REF : p === 'sky' ? SKY : p === 'water' ? WATER : p === 'town' ? TOWN : [p]));
  const started = performance.now();
  let taken = 0;
  for (const backend of backends) {
    for (const preset of presets) {
      for (const diag of diags) {
        const d = ['freeze', ...(diag === 'none' ? [] : diag.split('+'))].join(',');
        // (The town set is the game in its town's scene at that hour, interface and all, unless the command line gives a scene.)
        const groups = new Map();
        for (const pose of poses) {
          const town = TOWN.includes(pose) && !o.args.includes('--scene');
          const scene = town ? townScene(pose) : o.scene;
          const alone = o.reload || /(^|&)cam=(town|build)(&|$)/.test(POSES[pose]);
          const key = `${scene}|${town}|${alone ? pose : ''}`;
          if (!groups.has(key)) groups.set(key, []);
          groups.get(key).push({ name: pose, query: POSES[pose], scene, town });
        }
        for (const list of groups.values()) {
          // (The town view over the home first: the game opens on the home, so its lot is the focus as on a page opened
          // there, and the camera then goes once to the centre as a page opened there does. The other way round, the
          // lots round the home come back dressed otherwise: 0.2 % of the picture.)
          list.sort((a, b) => Number(!/(^|&)over=home(&|$)/.test(a.query)) - Number(!/(^|&)over=home(&|$)/.test(b.query)));
          const [first] = list;
          const file = (p) => `${preset}-${backend}-${p.name}${diag === 'none' ? '' : `-${diag}`}.png`;
          const shoot = async (page, p) => {
            // (The tags are placed a frame after the camera, and fade in.)
            if (p.town) await page.waitForTimeout(1200);
            // Two more frames, then the picture.
            await twoFrames(page);
            await page.screenshot({ path: join(out, file(p)) });
            if (o.has('census') && CLIENT === 'rs') {
              writeFileSync(join(out, file(p).replace(/\.png$/, '.census.json')), JSON.stringify(await page.evaluate(() => window.__bench.draws())));
              writeFileSync(join(out, file(p).replace(/\.png$/, '.mem.json')), JSON.stringify(await page.evaluate(async () => (await window.__memCensus?.()) ?? null)));
            }
            taken++;
            console.log(`${file(p)} ok (${((performance.now() - started) / 1000).toFixed(0)} s)`);
          };
          let opened = null;
          try {
            opened = await open(o, queryOf(o, preset, backend, `${first.query}&diag=${d}&hud=${first.town ? 'game' : '0'}&secs=0&warmup=${warmup}`, first.scene), 1, '__benchReady', warmup * 1000 + 240_000);
            // A kept page shows whatever pose it last had: the first pose too is stepped to.
            await step(opened.page, opened.kept ? list : list.slice(1), shoot, { before: opened.kept ? null : () => shoot(opened.page, first) });
          } catch (err) {
            failed++;
            console.log(`${list.map(file).join(', ')}: failed: ${err}`);
          } finally {
            await opened?.done();
          }
        }
      }
    }
  }
  console.log(`${taken} shots in ${out} in ${((performance.now() - started) / 1000).toFixed(1)} s`);
}

/** The dev pages (`PAGES`), drawn still: one picture per page × backend × diag (the page's `__ready`). */
async function pageShots(o) {
  if (CLIENT === 'rs') return rsPageShots(o);
  const { backends, diags, extra, out } = o;
  const names = o.list('pages', Object.keys(PAGES).join(','));
  for (const backend of backends) {
    for (const name of names) {
      const p = PAGES[name];
      if (!p) {
        console.log(`no page ${name} (${Object.keys(PAGES).join(', ')})`);
        continue;
      }
      if (backend === 'webgl' && !p.webgl) continue;
      for (const diag of diags) {
        const file = `${name}-${backend}${diag === 'none' ? '' : `-${diag}`}.png`;
        process.stdout.write(`${file} … `);
        const query = [p.query, backend === 'webgl' ? 'renderer=webgl' : '', diag === 'none' ? '' : `diag=${diag.replaceAll('+', ',')}`, extra].filter(Boolean).join('&');
        let opened = null;
        try {
          opened = await open(o, query, 1, '__ready', 240_000, p.path);
          const { page } = opened;
          if (p.prepare) await page.evaluate(p.prepare);
          // A moment for late loads (hair, props), then two more frames, then the picture.
          await page.waitForTimeout(1500);
          await twoFrames(page);
          await page.screenshot({ path: join(out, file) });
          console.log('ok');
        } catch (err) {
          failed++;
          console.log(`failed: ${err}`);
        } finally {
          await opened?.done();
        }
      }
    }
  }
  console.log(`page shots in ${out}`);
}


/**
 * The Rust client's dev pages (`--client rs --shots --pages`, D-03; a `dev` build): each of `PAGES` is the client's
 * own page, `/rs/?gallery=1` or `/rs/?dev=<page>` with the same flags (`still` and the rest; no labels), drawn at the
 * same size and waited for until its lot has drawn (the page's title says so), then a moment for late loads. The
 * compressed assets (`web/.assets/out`) are served beside the page as `?opt=` (`cargo assets`).
 */
async function rsPageShots(o) {
  const { diags, extra, out } = o;
  const assets = join(ROOT, 'web/.assets/out');
  if (!existsSync(join(assets, 'optimized.json'))) throw new Error(`${assets}: no optimized.json (cargo assets makes it)`);
  const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
  const files = Bun.serve({
    port: 0,
    fetch(request) {
      const path = decodeURIComponent(new URL(request.url).pathname);
      if (path.includes('..')) return new Response('no', { status: 403 });
      const file = Bun.file(join(assets, path));
      return file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
    },
  });
  const base = (await serverFor(o)).replace(/\/rs\/?$/, '');
  const names = o.list('pages', Object.keys(PAGES).join(','));
  for (const name of names) {
    const p = PAGES[name];
    if (!p) {
      console.log(`no page ${name} (${Object.keys(PAGES).join(', ')})`);
      continue;
    }
    for (const diag of diags) {
      const file = `${name}-webgpu${diag === 'none' ? '' : `-${diag}`}.png`;
      process.stdout.write(`${file} … `);
      const which = p.path.replace(/^\//, '').replace(/\.html$/, '');
      const query = [which === 'gallery' ? 'gallery=1' : `dev=${which}`, `opt=${encodeURIComponent(`http://localhost:${files.port}/`)}`, p.query, 'still', diag === 'none' ? '' : `diag=${diag.replaceAll('+', ',')}`, extra].filter(Boolean).join('&');
      let opened = null;
      try {
        const b = await browserFor(o);
        const context = b.context ?? (await benchContext(b.browser));
        const page = b.context ? await newWindow(context) : await context.newPage();
        opened = { page, done: () => (b.context ? page.close() : context.close()) };
        const logs = [];
        page.on('console', (m) => logs.push(m.text()));
        page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
        await page.goto(`${base}/rs/?${query}`);
        // (The previews page: until every picture it asked for is in, `previews` in the title.)
        await page.waitForFunction(() => {
          try {
            const t = JSON.parse(document.title);
            const p = t.previews;
            return t.lot.frames > 0 && (!p || (p.asked > 0 && p.answered >= p.asked && p.items[1] >= p.items[0]));
          } catch {
            return false;
          }
        }, null, { timeout: 240_000, polling: 100 });
        // A moment for late loads (hair, props), then two more frames, then the picture.
        await page.waitForTimeout(1500);
        await twoFrames(page);
        await page.screenshot({ path: join(out, file) });
        const errors = logs.filter((l) => !/localStorage/.test(l) && /WebGPU:|panicked|pageerror|\[client\] (the lot|dev page):.*(lacks|no |did not|error)|maps drawn white/i.test(l));
        if (errors.length) throw new Error(errors.slice(0, 3).join(' | ').slice(0, 400));
        console.log('ok');
      } catch (err) {
        failed++;
        console.log(`failed: ${err}`);
      } finally {
        await opened?.done();
      }
    }
  }
  files.stop(true);
  console.log(`page shots in ${out}`);
}

/**
 * Per picture in both folders: how many pixels differ (by more than 2 and more than 16 of 255), the largest difference
 * and the PSNR; with `diffDir`, a picture of where they differ. The repo's own tool does it (`cargo shots compare`,
 * crates/tools/src/shots.rs).
 */
async function compare(a, b, diffDir) {
  const tool = spawn('cargo', ['shots', 'compare', a, b, ...(diffDir ? ['--out', diffDir] : [])], { cwd: ROOT, stdio: 'inherit' });
  const code = await new Promise((resolve) => tool.on('exit', resolve));
  if (code) throw new Error(`cargo shots compare failed (${code})`);
}
