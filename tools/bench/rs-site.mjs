#!/usr/bin/env bun
/**
 * The built site (`cargo site`) as Pages serves it: only what `web/.site` holds, by a plain static server that counts
 * what it could not answer. `/rs/?lot=1` plays the village save; checks that the server was asked for nothing it
 * does not have (a file the client asks for by its source path while the site ships only its compressed copy, as the
 * residents' `characters/*.bin` once did), that the residents' files came, that the console never said "did not
 * load", and on a bench site (`--bench`) that residents were drawn (the lot's report in the title). A screenshot.
 *
 *   cargo site [--bench] && bun tools/bench/rs-site.mjs [--site web/.site] [--port 5197] [--secs 40] [--out <dir>]
 *
 * The dev server serves the sources too, so it cannot show such a miss. Exits non-zero when a check fails.
 */

import { existsSync, mkdirSync } from 'node:fs';
import { extname, join, normalize } from 'node:path';
import { launch, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const site = join(ROOT, flag('site', 'web/.site'));
if (!existsSync(join(site, 'bundle.json'))) throw new Error(`${site}: not a built site (cargo site)`);
const shots = flag('out', join(ROOT, 'bench-results/rs-site'));
mkdirSync(shots, { recursive: true });
const secs = Number(flag('secs', '40'));

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json' };
const missing = [];
const served = [];
const server = Bun.serve({
  port: Number(flag('port', '5197')),
  fetch(request) {
    const path = normalize(decodeURIComponent(new URL(request.url).pathname));
    const name = path.endsWith('/') ? `${path}index.html` : path;
    const file = Bun.file(join(site, name));
    if (path.includes('..') || !file.size) {
      missing.push(path);
      return new Response('not found', { status: 404 });
    }
    served.push(path);
    return new Response(file, { headers: { 'content-type': TYPES[extname(name)] ?? 'application/octet-stream' } });
  },
});

let failed = 0;
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failed++;
};

const { browser } = await launch();
try {
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  const said = [];
  page.on('console', (m) => said.push(m.text()));
  page.on('pageerror', (e) => said.push(`pageerror: ${e.message}`));
  await page.goto(`http://localhost:${server.port}/rs/?lot=1`);
  // (A bench site says what the lot drew in the title; a release site has no hooks: wait the time out.)
  const drawn = () =>
    page.evaluate(() => {
      try {
        return JSON.parse(document.title).residents?.drawn ?? null;
      } catch {
        return null;
      }
    });
  const until = Date.now() + secs * 1000;
  let residents = null;
  while (Date.now() < until && !(residents > 0)) {
    await page.waitForTimeout(1000);
    residents = await drawn();
  }
  // (The HUD's faces come after the residents.)
  await page.waitForTimeout(5000);
  const shot = join(shots, 'lot.png');
  await page.screenshot({ path: shot });
  console.log(`screenshot ${shot}`);

  if (args.includes('--verbose')) console.log([...served.filter((p) => p.includes('characters')), ...said].join('\n'));
  check(missing.length === 0, `nothing asked for that the site lacks${missing.length ? `: ${[...new Set(missing)].join(', ')}` : ''}`);
  check(served.some((p) => /\/characters\/.*\.bin/.test(p)), "the residents' bodies were fetched");
  const notLoaded = said.filter((s) => /did not load|panicked/.test(s));
  check(notLoaded.length === 0, `no "did not load" or panic${notLoaded.length ? `: ${notLoaded.join(' | ')}` : ''}`);
  if (residents !== null || args.includes('--bench')) check(residents > 0, `residents drawn (${residents})`);
} finally {
  await browser.close();
  server.stop(true);
}
process.exit(failed ? 1 : 0);
