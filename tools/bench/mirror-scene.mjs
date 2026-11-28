#!/usr/bin/env bun
/**
 * The mirror bench's scene (R-12): the village save with a mirror on the home lot's ground storey (the home's own
 * mirrors are upstairs, which neither `cam=mirror` run reaches: the TS bench finds no mirror, the Rust lot draws the
 * ground storey only). The grandfather clock against the living room's wall becomes a standing mirror
 * (`mirrorFloor`, the same place and turn). Writes web/public/bench/mirror.json.gz (not committed: made again from
 * the village save; delete it when done).
 *
 *   bun tools/bench/mirror-scene.mjs
 *   bun tools/bench/render.mjs --scene mirror --shots <dir> --poses mirror-day-0 …   (the TS client)
 *   bun tools/bench/rs-lot.mjs --poses mirror …                                       (the Rust client)
 */
import { gunzipSync, gzipSync } from 'node:zlib';
import { join } from 'node:path';
import { ROOT } from './lib/browser.mjs';

const bench = join(ROOT, 'web/public/bench');
const save = JSON.parse(gunzipSync(await Bun.file(join(bench, 'village.json.gz')).arrayBuffer()).toString());
const home = save.plots[save.households.find((h) => h.player).plot];
const clock = save.objects.find((o) => o.def === 'grandfatherClock' && o.x >= home.x && o.x < home.x + home.w && o.z >= home.z && o.z < home.z + home.d);
if (!clock) throw new Error('no clock on the home lot');
clock.def = 'mirrorFloor';
await Bun.write(join(bench, 'mirror.json.gz'), gzipSync(JSON.stringify(save)));
console.log(`web/public/bench/mirror.json.gz: the clock at (${clock.x}, ${clock.z}) turned ${clock.rot} is a mirror`);
