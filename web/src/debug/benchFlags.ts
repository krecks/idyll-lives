/**
 * The rendering benchmark's URL flags (`?bench=<scene>`, see `bench.ts`), read once. A leaf module:
 * the renderer and the session read them without pulling in the benchmark.
 *
 * `?diag=…` works without `?bench` too (a comma list): it leaves features out of the picture to
 * measure what each costs, or freezes time for screenshots that compare pixel for pixel.
 * `albedo` and `normals` draw every lit surface as its base colour or world normal instead of
 * its shading (`render/pc/shaders/diagView.ts`), and `nosims` leaves the residents out: geometry
 * and colour compared without the lighting (the reference pictures for the PlayCanvas port). `linear` draws the lit colour as it is,
 * without tone mapping, exposure or grading: the light compared without the image processing. `notown` leaves the town view's
 * drawing out (`render/pc/townView.ts`: the far lots, crowns, movers, the ground's map), the far LOD as before it;
 * `notownwoods`, `notownground` and `notownbuildings` one part of it: the woods as before, no colour map, no buildings;
 * `noimpostors` the far trees as themselves, not their impostors (`render/pc/impostors.ts`).
 * `wholeshadows` draws every caster into the sun's map every time, also when only the residents moved (`render/pc/sunShadows.ts`).
 * `nowarm` leaves out the load's warm-up of a Big world's lots (`warmGameNow`: a few lots built and drawn so their
 * pipelines are made before play): a page that counts draws or takes pictures loads sooner, its first frames slower.
 *
 * `?world=<place>` (and `?options=town:city,villages:many`, `game/worldOptions.ts`) works without
 * `?bench` too: step 1 of a new game makes its first world there, with those options (`WORLD_FLAG`;
 * the timing tools' worlds). `?bench=bigworld` draws a Big world of `big=<place>` (default the
 * countryside), with `options=` as well. `?code=<world code>` (`game/worldCode.ts`; a bare number is
 * the land's seed) does the same with the world's code, over `?world=` and `?options=` (`CODE_FLAG`).
 * (`?seed=` is the simulation's own dice: `game/session.ts`.)
 */

import type { WorldOptions } from '../core/protocol';
import { parseOptions } from '../game/worldOptions';
import { TOWN_MAX } from '../render/shared/lens';
import { isResolution, type Resolution } from '../render/shared/resolution';

export type BenchCamera = 'orbit' | 'wide' | 'build' | 'dusk' | 'mirror' | 'mirror-still' | 'roam' | 'street' | 'town' | 'over' | 'zoom';

export const BENCH_DIAGS = ['noshadows', 'noaa', 'nonature', 'nowoods', 'nofarwoods', 'noflowers', 'nograss', 'nolamps', 'nomirrors', 'noglass', 'nonight', 'noao', 'noclouds', 'nolayers', 'noflow', 'freeze', 'albedo', 'normals', 'nosims', 'linear', 'shaders', 'notown', 'notownwoods', 'noimpostors', 'notownground', 'notownbuildings', 'wholeshadows', 'nowarm', 'nobloom'] as const;
export type BenchDiag = (typeof BENCH_DIAGS)[number];

export interface BenchFlags {
  /** `public/bench/<scene>.json.gz`: the game state to play (`bigworld`: the village's, with a real Big world drawn: `big`). */
  scene: string;
  /** The scene's town laid out `tile × tile` times for the renderer, as a big world (`debug/tileWorld.ts`); 1: as it is. */
  tile: number;
  /**
   * A real Big world in this place for the renderer (`debug/bigTown.ts`; `bench=bigworld`: `big=`,
   * else the countryside; a kind from before places, such as `dense`, is its place at its size); null:
   * the scene's town.
   */
  big: string | null;
  /** That world's options (`options=town:city,villages:many`; the place's own where not given). */
  options: Partial<WorldOptions>;
  /** `?quality=` (the presets in `render/quality.ts`; the renderer reads it itself). */
  quality: 'low' | 'medium' | 'high' | null;
  /** `?hour=`: the lighting held at that hour (the renderer reads it itself); null: the game's clock. */
  hour: number | null;
  cam: BenchCamera;
  /** Resolution (`render/shared/resolution.ts`): 720, 1080, 1440 or 2160, or `auto` (the player's setting); `1`, the old full scale, is 2160 (every line the window has). */
  res: Resolution | 'auto';
  /** Seconds measured, after `warmup` seconds of the same camera path. */
  secs: number;
  warmup: number;
  /** Frames per second at most (`fpsCap`; 0: every frame the display shows). */
  cap: number;
  /** Game speed while measured (0 paused). */
  speed: number;
  /** The game's interface shown (`hud=0` hides it, and the summary). */
  hud: boolean;
  /** The benchmark's summary shown over the game when it is done (not with `hud=0`, nor `hud=game`: the game's interface alone, for pictures of the game as a player has it). */
  summary: boolean;
  /** GPU time measured (`gpu=0`: not, to see what measuring costs). */
  gpu: boolean;
  /** With `freeze`: the camera path at this moment (s), held. With `hold=1` (and no `freeze`), the camera is held there while the game and the wind go on. */
  at: number;
  hold: boolean;
  /**
   * The orbit's radius (to `TOWN_MAX`: the town view) and angle from vertical instead of its path's (`radius=`, `beta=`), and its target moved by
   * (`tx=`, `tz=`, m): a close look at the lawn. `townCentre=1`: round the drawn world's main town (its first area's middle) instead of the home lot.
   */
  orbit: { radius: number | null; beta: number | null; tx: number; tz: number; town: boolean };
  /** `cam=over`: what the town view is held over: the main town's centre, or the home (`over=centre|home`). */
  over: 'centre' | 'home';
  /** `walls=up|cutaway|down`: the walls held that way (`up` from the game's distance shows the house whole, roof on); null: the game's own. */
  walls: 'up' | 'cutaway' | 'down' | null;
  diag: ReadonlySet<BenchDiag>;
  /** Free text kept with the result (the runner's matrix cell). */
  label: string;
}

const params = new URLSearchParams(location.search);

/** `?diag=…`: features left out (unknown names are ignored). */
export function benchDiag(): ReadonlySet<BenchDiag> {
  const names = (params.get('diag') ?? '').split(',').map((s) => s.trim());
  return new Set(BENCH_DIAGS.filter((d) => names.includes(d)));
}

const num = (key: string, fallback: number, min: number, max: number): number => {
  const v = Number(params.get(key));
  return params.has(key) && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback;
};

function parse(): BenchFlags | null {
  const scene = params.get('bench');
  if (!scene || !/^[\w-]+$/.test(scene)) return null;
  const quality = params.get('quality');
  const cam = params.get('cam');
  const diag = benchDiag();
  const res = params.get('res');
  const walls = params.get('walls');
  const camera: BenchCamera = cam === 'wide' || cam === 'build' || cam === 'dusk' || cam === 'mirror' || cam === 'mirror-still' || cam === 'roam' || cam === 'street' || cam === 'town' || cam === 'over' || cam === 'zoom' ? cam : 'orbit';
  const frozen = diag.has('freeze');
  return {
    scene,
    tile: num('tile', 1, 1, 6),
    big: scene === 'bigworld' ? (params.get('big') ?? 'country') : params.get('big'),
    options: parseOptions(params.get('options')),
    quality: quality === 'low' || quality === 'medium' || quality === 'high' ? quality : null,
    hour: params.has('hour') && Number.isFinite(Number(params.get('hour'))) ? Number(params.get('hour')) : null,
    cam: camera,
    res: res === 'auto' || res === null ? 'auto' : res === '1' ? 2160 : isResolution(Number(res)) ? (Number(res) as Resolution) : 'auto',
    secs: num('secs', 20, 0, 600),
    warmup: num('warmup', 5, 0, 120),
    cap: num('cap', 0, 0, 1000),
    // Build mode and the paused still view stand still; the dusk run hurries through the evening; a frozen picture doesn't move.
    speed: frozen || camera === 'build' || camera === 'mirror-still' ? 0 : num('speed', camera === 'dusk' ? 3 : 1, 0, 4),
    hud: params.get('hud') !== '0',
    summary: params.get('hud') !== '0' && params.get('hud') !== 'game',
    gpu: params.get('gpu') !== '0',
    at: num('at', 0, 0, 3600),
    hold: params.get('hold') === '1',
    // (The radius out to the town view's farthest: `cam=over&radius=900`.)
    orbit: { radius: params.has('radius') ? num('radius', 24, 2, TOWN_MAX) : null, beta: params.has('beta') ? num('beta', 0.9, 0.1, 1.5) : null, tx: num('tx', 0, -200, 200), tz: num('tz', 0, -200, 200), town: params.get('townCentre') === '1' },
    over: params.get('over') === 'centre' ? 'centre' : 'home',
    walls: walls === 'up' || walls === 'cutaway' || walls === 'down' ? walls : null,
    diag,
    label: params.get('label') ?? '',
  };
}

/** The benchmark asked for in the URL, or null (a normal game). */
export const BENCH: BenchFlags | null = parse();

/**
 * `?world=<place>`: the place step 1 makes its first world in (a kind from before places, such as
 * `dense`, is its place at its size), with `?options=` (the place's own where not given); null: the
 * countryside, as a player gets it. Unknown options are left out.
 */
export const WORLD_FLAG: { kind: string; options: Partial<WorldOptions> } | null = params.has('world') ? { kind: params.get('world') ?? '', options: parseOptions(params.get('options')) } : null;

/**
 * `?code=`: the world's code step 1 of a new game opens with (`game/worldCode.ts` `readCode`: a
 * whole code, or a bare number for the land's seed), as written; null: none. Read by step 1, which
 * says nothing of a code it can't read and makes its own world.
 */
export const CODE_FLAG: string | null = params.get('code');
