#!/usr/bin/env bun
/**
 * The pictures a change to the look is judged by: the bench scene from the play camera, by day (the sun behind
 * the camera and ahead of it), at dusk and by night, the same with the walls up, from 80 m, from across the
 * street, and the menus' town (`render.mjs` `--poses play`).
 *
 *   bun tools/bench/play.mjs --port 5241 --out <dir>
 *     the whole set on medium and low (before a change and after it; pair the two folders with
 *     `looks.mjs --pair`, and measure them with `cargo shots stats`). `--poses day`: the day set instead (the play camera
 *     over three homes in the morning, at midday and in the late afternoon); `--poses day,play`: both.
 *
 * Needs what `render.mjs` needs (the client built, Playwright).
 */

import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined && !args[i + 1].startsWith('--') ? args[i + 1] : fallback;
};

const stamp = new Date().toISOString().replace(/\.\d+Z$/, '').replace(/[:T]/g, '-');
const out = flag('out', join(ROOT, 'bench-results', `play-set-${stamp}`));
const jobs = [['--shots', out, '--poses', flag('poses', 'play'), '--presets', 'medium,low', '--port', flag('port', '5241')]];
mkdirSync(out, { recursive: true });
const file = join(out, 'jobs.json');
writeFileSync(file, JSON.stringify(jobs, null, 1));
const run = spawnSync('bun', [join(ROOT, 'tools/bench/render.mjs'), '--jobs', file], { stdio: 'inherit' });
process.exit(run.status ?? 1);
