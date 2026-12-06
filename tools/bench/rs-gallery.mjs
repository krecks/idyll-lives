#!/usr/bin/env bun
/**
 * The gallery's shot sets (render.mjs `PAGES` `gallery-*`) from both clients at the same pose (H-04's check of the
 * surfaces): the TS client's `/gallery.html` and the Rust client's `/rs/?gallery=1` (lot_view.rs `Gallery`: the same
 * grid, camera and stage light; labels and `scale` residents in a `dev` build; `--extra daylight=0` for the leaves by night), screenshot side by side and compared by
 * `cargo shots compare`.
 *
 *   cargo assets && cargo client-loader --bench && bun tools/bench/rs-gallery.mjs
 *       [--sets furniture,soft,drape,wood,plain,trees,broadleaves,shrubs,conifers] [--extra 'look=soft&ground=0']
 *       [--out <dir>] [--port 5399] [--headed]
 *
 * Pictures in `<out>/ts`, `<out>/rs` and where they differ in `<out>/diff` (default bench-results/rs-gallery). Needs
 * Playwright like render.mjs (`PLAYWRIGHT`). Exits non-zero when a page fails to draw or reports an error.
 */

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { devServer, launchArgs, playwright, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
// render.mjs `PAGES`, without `labels=0` (the Rust client's gallery has none); both pages get `still` (no wind).
const SETS = {
  furniture: 'keys=model.sofa,model.armchair,model.fridge,model.bedDouble,model.bathtub,model.bookcaseTall&cols=3',
  soft: 'keys=model.sofa,model.sofaThree,model.armchairWingback,model.armchairLeather,model.bedDouble,model.bedKing&cols=3',
  drape: 'keys=model.curtains,model.towelRail,model.towelStack,model.beanBag,model.floorCushion,model.bedCanopy&cols=3',
  wood: 'keys=model.diningTable,model.chairWindsor,model.bookcaseTall,model.dresser,model.deskWriting,model.chinaCabinet&cols=3',
  plain: 'keys=model.fridge,model.laundryWasher,model.wallOven,model.wardrobe,model.bathtub,model.toilet&cols=3',
  trees: 'keys=model.tree,model.tree.maple,model.tree.birch,model.pine,model.bush,model.hedge&cols=3',
  broadleaves: 'keys=model.tree,model.tree.maple,model.tree.birch,model.tree.blossom,model.tree.fruit,model.tree.japaneseMaple,model.tree.magnolia,model.tree.willow,model.garden.lemonTree&cols=3',
  shrubs: 'keys=model.bush,model.bush.flowering,model.bush.small,model.hedge,model.garden.hedge,model.garden.topiaryCone&cols=3',
  conifers: 'keys=model.pine,model.spruce,model.cypress&cols=3',
  // Close up, the finishes to judge: cloth's sheen, wood and lacquer, the plain finishes and chrome, glazing.
  'close-soft': 'keys=model.sofa,model.armchairWingback&cols=2&radius=3.6',
  'close-wood': 'keys=model.diningTable,model.chinaCabinet&cols=2&radius=4.2',
  'close-plain': 'keys=model.fridge,model.bathtub&cols=2&radius=4.2',
};
const sets = flag('sets', Object.keys(SETS).join(',')).split(',');
const extra = flag('extra', '');
const out = flag('out', join(ROOT, 'bench-results/rs-gallery'));
for (const d of ['ts', 'rs', 'diff']) mkdirSync(join(out, d), { recursive: true });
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
const server = await devServer({ url: flag('url', null), port: Number(flag('port', '5399')) });
const { chromium } = await playwright();
const browser = await chromium.launch({
  headless: !args.includes('--headed'),
  ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chromium' }),
  args: launchArgs().filter((a) => a !== '--enable-unsafe-webgpu'),
});

let failed = 0;
for (const name of sets) {
  const query = [SETS[name], extra].filter(Boolean).join('&');
  if (!SETS[name]) throw new Error(`no set ${name}: ${Object.keys(SETS).join(', ')}`);
  for (const client of ['ts', 'rs']) {
    const page = await browser.newPage({ viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 1 });
    const logs = [];
    page.on('console', (m) => logs.push(m.text()));
    page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
    const started = Date.now();
    try {
      if (client === 'ts') {
        await page.goto(`${server.url}/gallery.html?${query}&labels=0&still`);
        await page.waitForFunction(() => !!window.__ready, null, { timeout: 180_000, polling: 250 });
      } else {
        await page.goto(`${server.url}/rs/?gallery=1&opt=${encodeURIComponent(`http://localhost:${files.port}/`)}&${query}&still`);
        await page.waitForFunction(() => { try { return JSON.parse(document.title).lot.frames > 0; } catch { return false; } }, null, { timeout: 180_000, polling: 100 });
      }
      // (A moment for late loads, then the picture.)
      await page.waitForTimeout(1500);
      await page.screenshot({ path: join(out, client, `${name}.png`) });
      const errors = logs.filter((l) => /WebGPU:|panicked|pageerror|\[client\] the lot:.*(lacks|no )|maps drawn white/i.test(l));
      console.log(`${errors.length ? 'FAIL' : 'ok  '} ${client} ${name} (${Date.now() - started} ms)${errors.length ? `: ${errors.slice(0, 4).join(' | ').slice(0, 600)}` : ''}`);
      if (errors.length) failed++;
    } catch (err) {
      failed++;
      console.log(`FAIL ${client} ${name}: ${err} ${logs.slice(-6).join(' | ').slice(0, 600)}`);
    }
    await page.close();
  }
}
await browser.close();
server.stop();
files.stop(true);
const tool = spawn('cargo', ['shots', 'compare', join(out, 'ts'), join(out, 'rs'), '--out', join(out, 'diff')], { cwd: ROOT, stdio: 'inherit' });
const code = await new Promise((resolve) => tool.on('exit', resolve));
process.exit(failed || code ? 1 : 0);
