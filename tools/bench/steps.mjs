#!/usr/bin/env bun
/**
 * Draw counts in fixed steps (\`web/src/debug/benchTime.ts\`, through \`window.__bench\`): a game state loaded into one page, the camera held at each
 * pose, and exactly \`--frames\` frames drawn \`--ticks\` ticks apart, each run starting from the state as saved. The
 * counts depend on the state, the frames and the camera only, not on the machine's load: two runs of the same give
 * the same numbers (\`hash\`: from schema 2 on a version-2 hash, not comparable with a schema 1 summary's; compare a client with itself), so one run a pose is enough, and two builds compare frame for frame.
 *
 *   bun tools/bench/steps.mjs --state town-day --poses centre:24,centre:60,home:24 [--frames 600] [--ticks 1]
 *     [--client ts|rs] [--backends webgpu] [--runs 1] [--quality medium] [--cold] [--census] [--gpu] [--port <p> | --url http://127.0.0.1:5317] [--out dir]
 *
 * \`--state\`: a state by name (\`debug-states/<name>.json\`, else \`web/public/bench/<name>.json.gz\`: \`state.mjs --name\`).
 * A pose is \`home\` or \`centre\` and the camera's distance (m), from the game's opening angle. \`--runs 2\` runs each pose
 * twice, the state loaded again in the same page between: what proves the counts repeat. \`--cold\`: no uncounted warm-up
 * run of each pose first, so the first counted run builds what it draws for the first time. Prints a line a pose and
 * backend (draws a frame: mean, least, most; the sun's still picture drawn again; the fingerprint) and writes every
 * frame's counts to \`bench-results/steps-<time>/\` (or \`--out\`), with the page's load times (\`__bench.load\`).
 *
 * What a draw is: on the TypeScript client a draw call the engine made after its own culling, so each draws something;
 * on the Rust client an indirect command its bundles issued, in every pass, which the cull on the GPU may have left
 * nothing to draw. \`--census\` (the Rust client): after each run, for each view, the commands issued and those the
 * cull left something (\`__bench.draws\`), its rows written beside the run's. The Rust client also says where a run's
 * time went (the client's frames, its waits for the simulation's ticks and for the GPU). \`--gpu\`: the page times
 * its passes on the GPU (\`?gpustats\`) and each run says the frames' GPU time as it ends (\`__gameStats().gpuMs\`).
 */

import { mkdirSync, writeFileSync } from 'node:fs';
import { benchContext, CLIENT, launch, openBench, ROOT, SCHEMA, serve } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf('--' + name);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const state = flag('state', 'town-day');
const frames = Number(flag('frames', '600'));
const ticks = Number(flag('ticks', '1'));
const runs = Number(flag('runs', '1'));
const quality = flag('quality', 'medium');
// (The Rust client is WebGPU alone; `--backends webgl,webgpu` still runs the TypeScript client's two.)
const backends = CLIENT === 'rs' ? ['webgpu'] : flag('backends', 'webgpu').split(',');
const poses = flag('poses', 'centre:24,centre:60,home:24').split(',').map((p) => {
  const [over, radius] = p.split(':');
  if (!['home', 'centre'].includes(over) || !(Number(radius) > 0)) throw new Error('steps: a pose is home:<m> or centre:<m>, not ' + p);
  return { over, radius: Number(radius) };
});
const port = flag('port', null);
const out = flag('out', ROOT + 'bench-results/steps-' + new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19));

// (Its own Vite unless `--url` names one.)
const vite = flag('url', null) ? null : await serve({ port: port === null ? undefined : Number(port) });
const base = flag('url', null) ?? vite.url;
mkdirSync(out, { recursive: true });
const results = [];
try {
  for (const backend of backends) {
    const { browser } = await launch({ headless: !args.includes('--headed') });
    try {
      const t0 = Date.now();
      const { page } = await openBench(await benchContext(browser), base, 'debug&hud=0&quality=' + quality + (backend === 'webgl' ? '&renderer=webgl' : '') + (args.includes('--gpu') ? '&gpustats' : ''), { key: '__bench', timeoutMs: 120_000 });
      // (The page to its menu: what a fresh page load costs before any game, against `load`'s swap in an open page.)
      const bootMs = Date.now() - t0;
      console.error('steps: ' + backend + ' page up in ' + (bootMs / 1000).toFixed(1) + ' s');
      results.push({ backend, bootMs });
      for (const pose of poses) {
        // A warm-up first, not counted: what the frames ask for the first time in a page (a prop, a model, a face)
        // is built then, so every counted run draws it from its first frame.
        if (!args.includes('--cold')) {
          await page.evaluate((s) => window.__bench.load(s), state);
          await page.evaluate(([n, t, p]) => window.__bench.run(n, { ticks: t, pose: p }), [frames, ticks, pose]);
        }
        for (let run = 0; run < runs; run++) {
          const loaded = await page.evaluate((s) => window.__bench.load(s), state);
          const r = await page.evaluate(([n, t, p]) => window.__bench.run(n, { ticks: t, pose: p }), [frames, ticks, pose]);
          r.minute = await page.evaluate(async () => (await window.__osw?.snapshotMinute?.()) ?? null);
          // (The frames' time on the GPU as the run ends: the renderer's own smoothed reading.)
          const gpuMs = args.includes('--gpu') ? await page.evaluate(async () => (await window.__gameStats?.())?.gpuMs ?? null) : null;
          const mean = (list) => (list ? +(list.reduce((a, n) => a + n, 0) / r.frames).toFixed(1) : null);
          const line = { client: CLIENT, backend, pose: pose.over + ':' + pose.radius, run, loaded, frames: r.frames, ticks: r.ticks, settleFrames: r.settleFrames, drawsMean: +r.drawsMean.toFixed(1), drawsMin: r.drawsMin, drawsMax: r.drawsMax, shadowMean: mean(r.shadowDraws), mirrorMean: mean(r.mirrorDraws), preMean: mean(r.preDraws), lampMean: mean(r.lampDraws), sunStill: r.sunShadows.whole, sunMoving: r.sunShadows.moving, why: r.sunShadows.why, hash: r.hash, building: r.building, ms: Math.round(r.ms), split: r.split ?? null, held: r.held ?? null, gpuMs };
          results.push(line);
          writeFileSync(out + '/' + backend + '-' + pose.over + pose.radius + '-' + run + '.json', JSON.stringify(r));
          // (The run's last frame as drawn: two runs of the same give the same picture.)
          if (args.includes('--shots')) await page.screenshot({ path: out + '/' + backend + '-' + pose.over + pose.radius + '-' + run + '.png' });
          // (The Rust client's: the other views' shares of the draws, and where the run's time went.)
          const views = line.preMean === null ? '' : ', pre-pass ' + line.preMean + ', lamps ' + line.lampMean + ', mirrors ' + line.mirrorMean;
          // (The frames before which it held its clock for work not done: a build, the street's planning, a resident's look.)
          const held = r.held?.length ? ', held before ' + r.held.length + ' frames for ' + (r.held.reduce((a, h) => a + h[2], 0) / 1000).toFixed(1) + ' s' : '';
          const split = r.split ? ' (the client ' + (r.split.cpuMs / 1000).toFixed(1) + ' s, waiting for the simulation ' + (r.split.simWaitMs / 1000).toFixed(1) + ' s, for the GPU ' + (r.split.gpuWaitMs / 1000).toFixed(1) + ' s)' : '';
          console.log('steps: ' + backend + ' ' + line.pose + ' run ' + run + ': draws ' + line.drawsMean + ' (' + r.drawsMin + '–' + r.drawsMax + '), shadow ' + line.shadowMean + views + ', late builds ' + r.lateBuilds.length + ', still picture ' + r.sunShadows.whole + ' ' + JSON.stringify(r.sunShadows.why) + ', hash ' + r.hash + ', minute ' + r.minute + ', ' + r.frames + ' frames in ' + (r.ms / 1000).toFixed(1) + ' s' + split + held + (gpuMs === null ? '' : ', GPU ' + gpuMs.toFixed(2) + ' ms a frame') + ', load ' + (loaded.upMs / 1000).toFixed(1) + '/' + (loaded.settledMs / 1000).toFixed(1) + ' s');
          if (args.includes('--census') && CLIENT === 'rs') {
            // (Each view's commands as its bundles were last recorded, and what its last cull left of them.)
            const census = await page.evaluate(() => window.__bench.draws());
            writeFileSync(out + '/' + backend + '-' + pose.over + pose.radius + '-' + run + '-census.json', JSON.stringify(census));
            const by = {};
            for (const row of census.rows) {
              const v = (by[row.view] ??= { issued: 0, live: 0, instances: 0, triangles: 0 });
              v.issued += row.issued;
              v.live += row.live;
              v.instances += row.instances;
              v.triangles += row.triangles ?? 0;
            }
            line.census = by;
            console.log('steps:   census ' + Object.entries(by).map(([view, v]) => view + ' ' + v.live + '/' + v.issued + ' ' + (v.triangles / 1e6).toFixed(2) + ' M').join(', ') + ' (commands the cull left something to draw / issued, triangles)');
          }
        }
      }
      console.error('steps: ' + backend + ' done in ' + ((Date.now() - t0) / 1000).toFixed(0) + ' s');
    } finally {
      // (Not waited for long: a headless Chromium sometimes never says it has closed.)
      await Promise.race([browser.close(), new Promise((resolve) => setTimeout(resolve, 10_000))]);
    }
  }
} finally {
  writeFileSync(out + '/summary.json', JSON.stringify({ client: CLIENT, schema: SCHEMA, state, frames, ticks, runs, quality, results }, null, 2));
  vite?.stop();
}
console.log('steps: ' + out);
// (A browser that never said it closed would keep the process.)
process.exit(0);
