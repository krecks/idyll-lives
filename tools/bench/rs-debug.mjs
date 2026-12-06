#!/usr/bin/env bun
/**
 * Checks D-02's debug hooks of the Rust client in Chromium: `__sims`, `__cars`, `__lights`, `__content`, `__places`,
 * `__lookInside`, `__customise`, `__renderer.*`, `__birds`, `__osw.focusSim`, `__osw.stats`, the perf spans and the
 * allocation counters (`__perfReport`, `__memCensus().alloc`, `__gameStats().frameAllocs`), `__threads()`, a debug
 * report (F8: `debug-reports/<name>/` with its report, save and picture), the dev play log (`dev-logs/latest.txt`'s
 * log has the start, the session, the perf spans and a sample), and `__crash('render')` stopping the client. A bench
 * build, the village save. No timings. The report's and the log's files are read in this checkout: a `--url` server
 * of another checkout writes them there (`--no-files` skips those checks). `--llm`: also `__llmBench()`, the model's
 * device test (needs `web/public/llm` and `web/public/voice`; a minute or more).
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-debug.mjs [--port 5483] [--url http://…] [--threads worker|main] [--headed] [--no-files] [--llm]
 */

import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launch, ROOT, SITE_STORAGE } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const threads = flag('threads', 'worker').split(',');
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5483')) });

let failed = 0;
const { browser } = await launch({ headless: !args.includes('--headed') });
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const thread of threads) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const ok = (name, pass, got) => {
    if (!pass) failed++;
    console.log(`${pass ? 'ok  ' : 'FAIL'} ${thread.padEnd(6)} ${name}${pass ? '' : `: ${JSON.stringify(got)?.slice(0, 600)}`}`);
  };
  const ev = (fn, arg) => page.evaluate(fn, arg);
  await page.goto(`${server.url}/menu/still.jpg`);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Storage.clearDataForOrigin', { origin: new URL(server.url).origin, storageTypes: SITE_STORAGE });
  await cdp.detach();
  await page.goto(`${server.url}/rs/?lot=1${thread === 'main' ? '&thread=main' : ''}`);
  let there = false;
  for (const end = Date.now() + 120_000; Date.now() < end && !there; await wait(250)) {
    there = await ev(async () => typeof window.__sims === 'function' && (await window.__gameStats()).session?.revealed === true).catch(() => false);
  }
  if (!there) {
    ok('the village save opens', false, logs.slice(-10));
    await context.close();
    continue;
  }
  await wait(1500);

  const sims = await ev(() => window.__sims());
  ok('__sims lists the residents with the TS shape', sims.length > 0 && ['id', 'name', 'household', 'plot', 'away', 'x', 'z', 'storey', 'yaw', 'pose', 'moving', 'object', 'def', 'interaction', 'using', 'action', 'held', 'recipe', 'ride', 'parked', 'partner', 'needs', 'doing', 'queue'].every((k) => k in sims[0]), sims[0]);
  ok('a resident of the player\'s household has needs and a name', sims.some((s) => s.name && s.needs && Object.keys(s.needs).length > 3), sims.slice(0, 2));
  const cars = await ev(() => window.__cars());
  ok('__cars is a list of {car, x, z, yaw, shown, kind}', Array.isArray(cars) && cars.every((c) => 'car' in c && 'kind' in c && 'shown' in c), cars.slice(0, 2));
  const lights = await ev(() => window.__lights());
  ok('__lights is a list of {head, x, z, yaw, shown, state}', Array.isArray(lights) && lights.every((l) => ['red', 'amber', 'green', 'walk'].includes(l.state)), lights.slice(0, 2));
  const content = await ev(() => window.__content());
  ok('__content() gives needs, skills, socials, phoneActions', content.needs?.length > 3 && content.skills?.length > 0 && content.socials?.length > 0 && content.phoneActions?.length > 0, Object.keys(content));
  const def = await ev(async () => (await window.__content('object', 'bed')) ?? (await window.__content('object', (await window.__world()).objects[0].def)));
  ok('__content("object", id) gives the definition', def && Array.isArray(def.interactions) && def.id, def && Object.keys(def));
  ok('__content("object", nonsense) is null', (await ev(() => window.__content('object', 'no-such-thing'))) === null);
  const places = await ev(() => window.__places());
  ok('__places is a list', Array.isArray(places) && places.every((p) => p.name && 'plot' in p && 'storeys' in p), places);
  ok('__lookInside of a name nobody has is null', (await ev(() => window.__lookInside('No such place'))) === null);
  if (places.length) ok('__lookInside of a place gives its lot', (await ev((n) => window.__lookInside(n, 0), places[0].name)) === places[0].plot);

  const things = (await ev(() => window.__osw.objects())).map((o) => o.id);
  const boxes = await ev(async (ids) => Promise.all(ids.map((id) => window.__renderer.objectBox(id))), things);
  ok('__renderer.objectBox gives height and bottom of things drawn', boxes.some((b) => b && b.height > 0 && 'bottom' in b), { things: things.length, answered: boxes.filter(Boolean).length });
  const clips = await ev(async (ids) => (await Promise.all(ids.map(async (id) => [id, await window.__renderer.objectClips(id), await window.__renderer.objectMotions(id)]))).filter((c) => c[1] || c[2]), things);
  ok('__renderer.objectClips / objectMotions answer for things with moving parts', clips.length > 0 && clips.every(([, c]) => c === null || !c || c.every(([name, i]) => typeof name === 'string' && 'time' in i && 'duration' in i && 'kind' in i)), clips.slice(0, 2));
  const cam = await ev(() => window.__renderer.cameraInfo());
  ok('__renderer.cameraInfo has the lens and limits', cam.fov > 0 && cam.radius.length === 2 && cam.beta.length === 2, cam);
  ok('__renderer.objectPoints is refused, not faked', (await ev(() => window.__renderer.objectPoints(0).then(() => 'answered', (e) => e.message))).includes('no CPU copy'));
  const birds = await ev(() => window.__birds());
  ok('__birds lists stats and birds', Array.isArray(birds) || (birds.stats && Array.isArray(birds.birds)), birds);

  await ev((id) => window.__osw.focusSim(id), sims[0].id);
  ok('__osw.focusSim answers', true);
  const stats = await ev(() => window.__osw.stats());
  ok('__osw.stats is the stats', stats.session && stats.frameAllocs?.frames > 0 && stats.frameAllocs.mean > 0, stats.frameAllocs);
  const census = await ev(() => window.__memCensus());
  ok('__memCensus().alloc counts the allocations', census.alloc?.allocs > 0 && census.alloc.liveBytes > 0 && census.alloc.peakBytes >= census.alloc.liveBytes, census.alloc);
  const perf = await ev(() => window.__perfReport());
  ok('__perfReport lists spans (the lot build)', perf.entries.some((e) => e.name === 'world build' && e.ms >= 0), perf.entries.slice(0, 4));
  ok('__perfReport.slowest are the spans over 20 ms, longest first', perf.slowest.every((e, i) => e.ms >= 20 && (i === 0 || perf.slowest[i - 1].ms >= e.ms)), perf.slowest);

  const t = await ev(() => window.__threads());
  ok('__threads has the client\'s thread, the sim\'s report and the work in cores', t.overall?.cores > 0 && t.overall.isolated === true && typeof t.overall.busyCores === 'number' && 'frameWork' in t.main && typeof t.main.longTasks === 'number' && 'stepsPerSecond' in (t.sim ?? {}), t);
  ok('__perfReport has the session\'s span', perf.entries.some((e) => e.name === 'session: start → shown'), perf.entries.map((e) => e.name));

  if (!args.includes('--no-files')) {
    const reports = join(ROOT, 'debug-reports');
    const had = new Set(existsSync(reports) ? readdirSync(reports) : []);
    await ev(() => window.__osw.key('F8'));
    let made = null;
    for (const end = Date.now() + 30_000; Date.now() < end && !made; await wait(500)) {
      made = (existsSync(reports) ? readdirSync(reports) : []).find((n) => !had.has(n) && existsSync(join(reports, n, 'report.json')));
    }
    const dir = made && join(reports, made);
    const report = dir && JSON.parse(readFileSync(join(dir, 'report.json'), 'utf8'));
    ok('F8 keeps a debug report (report.json with the TS\'s fields)', report && ['note', 'version', 'createdAt', 'url', 'userAgent', 'screen', 'gpu', 'renderer', 'threads', 'settings', 'camera', 'ui', 'log', 'saveMeta'].every((k) => k in report) && report.ui.mode && report.camera.radius > 0, report && Object.keys(report));
    const save = dir && existsSync(join(dir, 'save.txt')) && JSON.parse(readFileSync(join(dir, 'save.txt'), 'utf8'));
    ok('the report has the game\'s save', save && typeof save.tick === 'number' && Array.isArray(save.sims), save && Object.keys(save).slice(0, 8));
    const shot = dir && join(dir, 'screenshot.jpg');
    ok('the report has a picture of the view', shot && existsSync(shot) && statSync(shot).size > 5000, shot && existsSync(shot) && statSync(shot).size);

    await wait(7000);
    const latest = join(ROOT, 'dev-logs/latest.txt');
    const name = existsSync(latest) && readFileSync(latest, 'utf8').trim();
    const file = name && [join(ROOT, 'dev-logs', name), join(ROOT, 'dev-logs', `${name}.jsonl`)].find((f) => existsSync(f));
    const lines = file ? readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : [];
    const kinds = new Set(lines.map((l) => l.kind));
    ok('the dev play log has the start, the renderer, the session, perf spans and a sample', ['start', 'renderer', 'session', 'perf', 'sample'].every((k) => kinds.has(k)) && lines.find((l) => l.kind === 'start')?.client === 'rs', { file, kinds: [...kinds] });
  }

  if (args.includes('--llm')) {
    const r = await ev(() => window.__llmBench().then((v) => v, (e) => ({ error: e.message })));
    ok('__llmBench runs the device test (a DeviceReport)', r && !r.error && ['model', 'gpu', 'device', 'result', 'usable', 'voicesOk'].every((k) => k in r), r);
  }

  await ev((id) => window.__customise(id), things[0]);
  await ev(() => window.__customise(null));
  ok('__customise opens and closes the studio (no error)', true);

  const bad = await ev(() => window.__crash('nonsense').then(() => 'answered', (e) => e.message));
  ok('__crash refuses what it does not know', String(bad).includes('not one of'), bad);
  await ev(() => window.__crash('render'));
  await wait(1500);
  const after = await ev(() => window.__gameStats().then(() => 'answered', (e) => e.message)).catch((e) => `page: ${e.message}`);
  ok("__crash('render') stops the client (its calls reject)", after !== 'answered', after);
  ok('no WebGPU validation error on the page', !logs.some((l) => /validation/i.test(l) && !/on purpose/.test(l)), logs.filter((l) => /validation/i.test(l)).slice(0, 3));
  await context.close();
}
await browser.close();
server.stop?.();
console.log(failed ? `${failed} FAILED` : 'all pass');
process.exit(failed ? 1 : 0);
