/**
 * Creation (the household creator, U-07F) on both clients, by today's selectors: the menu's New game, steps 1 to 3
 * (`--code`, the same world on both), step 4's "Create your own" (the TS's), the household made there kept ("Households"),
 * then on each client its own card's "Change" into Creation on that same household (the Rust client's by `?household=`,
 * the TS's `app.household`). Each tab shot once the stage has stood 4 s (`ts/`, `rs/`), and the pairs measured (mean of
 * 255, % of pixels off by more than 8). On the Rust client then the editing checks (tabs, a member added and removed,
 * Surprise me, a trait, the problems said for a household with no name; all on a member added and taken out again, so
 * the household moves in as made), "Choose a home →" to step 5 and Move in: the game up with the household made in it. Times each stretch.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-creator.mjs [--port 5967] [--thread main] [--only rs|ts] [--compare]
 *       [--code country-lrstm-j4r8ws] [--out <dir>] [--headed]
 *
 * Prints a line a check, the pairs' table and a JSON line of the times; exits non-zero when a check fails.
 */
import { mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { benchContext, devServer, launch, ROOT } from './lib/browser.mjs';

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};
const thread = flag('thread', 'worker');
// (`--only ts|rs`: one client; `--compare`: the pictures already in `--out` measured again.)
const clients = args.includes('--compare') ? [] : flag('only', null) ? [flag('only', null)] : ['ts', 'rs'];
const code = flag('code', 'country-lrstm-j4r8ws');
const out = flag('out', join(ROOT, 'bench-results/rs-creator'));
const TABS = ['Identity', 'Look', 'Traits', 'Perks', 'Bonds'];
const size = { width: 1920, height: 1080 };
const headers = { 'access-control-allow-origin': '*', 'cross-origin-resource-policy': 'cross-origin' };
const files = Bun.serve({
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname);
    const file = Bun.file(join(ROOT, 'web/.assets/out', path));
    return !path.includes('..') && file.size ? new Response(file, { headers }) : new Response('no', { status: 404, headers });
  },
});
const { url: base, stop } = await devServer({ url: flag('url', null), port: Number(flag('port', '5967')) });
const { browser } = await launch({ headless: !args.includes('--headed') });

let failed = 0;
const check = (name, ok, got) => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : `: ${JSON.stringify(got)?.slice(0, 400)}`}`);
};
const times = {};
let household = null;

/** A button whose words match `re` can be pressed. */
const enabled = (page, re, ms = 120_000) =>
  page
    .waitForFunction((src) => [...document.querySelectorAll('button')].some((b) => new RegExp(src).test(b.textContent ?? '') && !b.disabled), re.source, { timeout: ms, polling: 100 })
    .then(() => true, () => false);

/** The running page's console, printed when a run stops on an error (a crash screen says only "crash"). */
let lastLogs = [];

async function run(client) {
  const rs = client === 'rs';
  const dir = join(out, client);
  mkdirSync(dir, { recursive: true });
  const context = await benchContext(browser, { viewport: size, deviceScaleFactor: 1 });
  const page = await context.newPage();
  const logs = (lastLogs = []);
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
  const query = [`code=${encodeURIComponent(code)}`];
  if (rs) {
    query.push(`opt=${encodeURIComponent(`http://localhost:${files.port}/`)}`);
    if (thread === 'main') query.push('thread=main');
    if (household) query.push(`household=${encodeURIComponent(JSON.stringify(household))}`);
  }
  await page.goto(`${base}/${rs ? 'rs/' : ''}?${query.join('&')}`);
  await page.waitForFunction(() => !!document.querySelector('.menu') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 200 });
  await page.waitForTimeout(1000);
  await page.getByText('New game', { exact: true }).click();
  for (const [press, next] of [
    [null, /Lay out the streets/],
    [/Lay out the streets/, /Build the town/],
    [/Build the town/, /Choose a household/],
    [/Choose a household/, null],
  ]) {
    if (press) await page.getByRole('button', { name: press }).first().click();
    if (next) check(`${client}: ${next.source} can be pressed`, await enabled(page, next), null);
  }
  await page.waitForSelector('.offer .card[data-home]', { timeout: 120_000 });
  await page.waitForTimeout(800);
  if (!household) {
    // The household Creation makes, kept by its way back (`app.household`): both clients open Creation on it.
    await page.getByRole('button', { name: /Create your own/ }).first().click();
    await page.waitForSelector('.cas', { timeout: 30_000 });
    await page.waitForTimeout(500);
    const made = rs ? await page.evaluate(() => window.__shell?.setup?.creator?.household ?? null) : null;
    await page.getByRole('button', { name: 'Households' }).click();
    household = rs ? made : await page.evaluate(async () => (await import('/src/ui/app.svelte.ts')).app.household);
    check(`${client}: the household made in Creation is kept on the way back`, !!household?.members?.length, household);
  } else if (!rs) {
    await page.evaluate(async (h) => ((await import('/src/ui/app.svelte.ts')).app.household = h), household);
  }
  // Its own card: Change, into Creation on the household made.
  await page.getByRole('button', { name: 'Change' }).waitFor({ timeout: 30_000 });
  check(`${client}: step 4's own card shows the household made`, await page.evaluate(() => !!document.querySelector('.card.own.made')), null);
  const t0 = Date.now();
  await page.getByRole('button', { name: 'Change' }).click();
  await page.waitForSelector('.cas', { timeout: 30_000 });
  if (rs) {
    const up = await page
      .waitForFunction(() => (window.__shell?.setup?.creator?.made ?? 0) > 0, null, { timeout: 60_000, polling: 50 })
      .then(() => true, () => false);
    check('rs: the creator stage drew the member', up, await page.evaluate(() => window.__shell?.setup?.creator ?? null));
  } else {
    await page.waitForSelector('.cas .stage canvas', { timeout: 60_000 });
  }
  times[`${client}Open`] = Date.now() - t0;
  await page.waitForTimeout(4000);
  for (const tab of TABS) {
    const el = page.getByRole('tab', { name: tab });
    if (!(await el.count())) continue;
    await el.click();
    await page.waitForTimeout(700);
    await page.screenshot({ path: join(dir, `creator-${tab.toLowerCase()}.png`) });
  }
  if (rs) await edits(page);
  // On to step 5 and into the game.
  await page.getByRole('tab', { name: 'Identity' }).click();
  const t1 = Date.now();
  await page.getByRole('button', { name: /Choose a home/ }).click();
  const homed = await page
    .waitForFunction(() => !!document.querySelector('.btn.move-in:not(:disabled)'), null, { timeout: 60_000, polling: 100 })
    .then(() => true, () => false);
  check(`${client}: step 5 opens with a home chosen for the household made`, homed, rs ? await page.evaluate(() => window.__shell?.setup ?? null) : null);
  times[`${client}Home`] = Date.now() - t1;
  await page.waitForTimeout(1500);
  await page.screenshot({ path: join(dir, 'step5.png') });
  const t2 = Date.now();
  await page.locator('.btn.move-in').click();
  const asked = () => [...document.querySelectorAll('button')].some((b) => b.textContent?.trim() === 'Move in anyway');
  await page.waitForFunction(`(${asked})() || (!!document.querySelector('.hud-root') && !document.querySelector('.loading'))`, null, { timeout: 180_000, polling: 100 });
  if (await page.evaluate(asked)) await page.getByRole('button', { name: 'Move in anyway' }).click();
  const up = await page
    .waitForFunction(() => !!document.querySelector('.hud-root') && !document.querySelector('.loading'), null, { timeout: 180_000, polling: 100 })
    .then(() => true, () => false);
  times[`${client}MoveIn`] = Date.now() - t2;
  check(`${client}: Move in → the game up`, up, logs.slice(-20));
  const names = await page.evaluate(async () => ((await window.__osw?.sims?.()) ?? []).map((s) => s.name));
  const want = household.members.map((m) => m.name);
  check(`${client}: the household made lives in the game (${want.join(', ')})`, want.every((n) => names.includes(n)), names.slice(0, 40));
  await page.waitForTimeout(3000);
  await page.screenshot({ path: join(dir, 'game.png') });
  const bad = logs.filter((l) => /validation|uncaptured|panicked|pageerror/i.test(l));
  check(`${client}: no WebGPU message, panic or page error`, bad.length === 0, bad);
  await context.close();
}

/**
 * `el` wheeled wholly into Creation's pane, as a player scrolls to it (U-07S). A card scrolled out of the pane has no
 * size in the mirror (no click reaches it there either), and nothing scrolls it in for a tool's click: the household's
 * traits are its own each run, so the selected card was below the pane's fold in some runs ("not visible").
 */
async function into(page, el) {
  for (let k = 0; k < 30; k++) {
    const [b, p] = [await el.boundingBox(), await page.locator('.pane').first().boundingBox()];
    if (!p || (b?.height && b.y >= p.y - 0.5 && b.y + b.height <= p.y + p.height + 0.5)) return;
    await page.mouse.move(p.x + p.width / 2, p.y + p.height / 2);
    await page.mouse.wheel(0, b ? Math.sign(b.y + b.height / 2 - (p.y + p.height / 2)) * 200 : 200);
    await page.waitForTimeout(120);
  }
}

/** The Rust client's editing, as the TS's handlers do it (its draft read off `__shell.setup.creator`). */
async function edits(page) {
  const draft = () => page.evaluate(() => window.__shell?.setup?.creator?.household ?? null);
  const settle = () => page.waitForTimeout(300);
  const before = (await draft()).members.length;
  await page.getByRole('button', { name: 'Add member' }).click();
  await settle();
  check('rs: Add member adds one and edits them', (await draft()).members.length === before + 1, await draft());
  // (The edits below are made on the member added, taken out again after them: the household moves in as made, the
  // TS's run's, so the game pictures show the same residents.)
  await page.getByRole('tab', { name: 'Traits' }).click();
  await settle();
  const active = () => page.evaluate(() => window.__shell?.setup?.creator?.active ?? 0);
  const traitsOf = async () => (await draft()).members[await active()].traits;
  const traits = (await traitsOf()).length;
  // (A trait let go, then picked again: the cards keep the most.)
  const letGo = page.locator('.cards .card.selected').last();
  await into(page, letGo);
  await letGo.click();
  await settle();
  check('rs: a trait let go', (await traitsOf()).length === traits - 1, await traitsOf());
  const pick = page.locator('.cards .card:not(.selected):not([disabled])').first();
  await into(page, pick);
  await pick.click();
  await settle();
  check('rs: a trait picked', (await traitsOf()).length === traits, await traitsOf());
  // An age typed is taken on Enter (not each key); a skin tone picked; the member made again.
  await page.getByRole('tab', { name: 'Identity' }).click();
  await settle();
  const age = page.getByRole('spinbutton', { name: 'Age in years' }).or(page.getByRole('textbox', { name: 'Age in years' }));
  await age.fill('52');
  await age.press('Enter');
  await settle();
  check('rs: an age typed and Enter', (await draft()).members[await active()].age === 52, (await draft()).members[await active()].age);
  await page.getByRole('tab', { name: 'Look' }).click();
  await settle();
  const skin = page.locator('[role=radiogroup][aria-label="Skin tone"] [role=radio][aria-checked=false]').first();
  const tone = await skin.getAttribute('aria-label');
  await skin.click();
  await settle();
  check(`rs: a skin tone picked (${tone})`, `Skin tone ${(await draft()).members[await active()].appearance.skin}` === tone, (await draft()).members[await active()].appearance.skin);
  const uid = (await draft()).members[await active()].uid;
  const was = JSON.stringify((await draft()).members[await active()].appearance);
  await page.locator('.randomize').click();
  await settle();
  const now = (await draft()).members[await active()];
  check('rs: Randomize makes the member again, the same one', now.uid === uid && JSON.stringify(now.appearance) !== was, now.uid);
  // The framing: the face, then the body again.
  await page.getByRole('button', { name: 'Face', exact: true }).click();
  await settle();
  const zoom = () => page.evaluate(() => window.__shell?.setup?.creator?.zoom ?? -1);
  check('rs: Face frames the face', (await zoom()) === 1, await zoom());
  await page.getByRole('button', { name: 'Body', exact: true }).click();
  await settle();
  check('rs: Body frames the body', (await zoom()) === 0, await zoom());
  const last = (await draft()).members.at(-1).name;
  await page.getByRole('button', { name: `Remove ${last}` }).click({ force: true });
  await settle();
  check('rs: Remove takes them out again', (await draft()).members.length === before, (await draft()).members.map((m) => m.name));
  // No name: Next says what is wrong and stays.
  const name = (await draft()).name;
  await page.getByRole('textbox', { name: 'Household name' }).fill('');
  await settle();
  await page.getByRole('button', { name: /Choose a home/ }).click();
  await settle();
  const said = await page.evaluate(() => document.querySelector('[role=alert]')?.textContent ?? '');
  check('rs: a household with no name is not taken on, and says so', /Give your household a name/.test(said) && !!(await page.$('.cas')), said);
  await page.getByRole('textbox', { name: 'Household name' }).fill(name);
  await settle();
  check('rs: its name typed again', (await draft()).name === name, (await draft()).name);
  // (What filling the screens' state cost over the whole New game so far: the creator's edits among them.)
  const fills = await page.evaluate(() => window.__shell?.setup?.fills ?? null);
  if (fills) times.rsFillMs = +(fills.ms / Math.max(1, fills.count)).toFixed(2);
}

/**
 * Creation's own parts at 1920 × 1080 (as the TS lays them out): the header, the members and savings down the left,
 * the framing buttons, the nameplate, the editor; and a stretch of the town behind with nothing over it (the stage's
 * renderer, not Creation's).
 */
const BOXES = {
  header: [0, 0, 1920, 90],
  members: [28, 105, 268, 1056],
  framing: [1322, 112, 1406, 188],
  nameplate: [620, 884, 1080, 1056],
  editor: [1432, 106, 1892, 1056],
  // (No Creation here: the town behind alone, what the glass above lets through.)
  town: [280, 300, 560, 880],
};

/** The pairs (in a page: each picture as the browser decodes it): mean of 255 over the channels, share of pixels off by more than 8. */
async function compare() {
  const page = await browser.newPage();
  const rows = [];
  for (const name of [...TABS.map((t) => `creator-${t.toLowerCase()}`), 'step5', 'game']) {
    const read = (c) => {
      try {
        return `data:image/png;base64,${readFileSync(join(out, c, `${name}.png`)).toString('base64')}`;
      } catch {
        return null;
      }
    };
    const [a, b] = [read('ts'), read('rs')];
    if (!a || !b) continue;
    const d = await page.evaluate(
      async ([a, b, boxes]) => {
        const load = async (src) => {
          const img = new Image();
          img.src = src;
          await img.decode();
          const c = new OffscreenCanvas(img.width, img.height);
          const g = c.getContext('2d');
          g.drawImage(img, 0, 0);
          return g.getImageData(0, 0, img.width, img.height);
        };
        const [x, y] = [await load(a), await load(b)];
        if (x.width !== y.width || x.height !== y.height) return null;
        /** Mean of 255 and % of pixels over 8 within a box (left, top, right, bottom; the whole picture: none). */
        const within = ([l, t, r, bm] = [0, 0, x.width, x.height]) => {
          let [sum, over, n] = [0, 0, 0];
          for (let py = t; py < bm; py++) {
            for (let px = l; px < r; px++) {
              const i = (py * x.width + px) * 4;
              let most = 0;
              for (let k = 0; k < 3; k++) {
                const e = Math.abs(x.data[i + k] - y.data[i + k]);
                sum += e;
                most = Math.max(most, e);
              }
              if (most > 8) over++;
              n++;
            }
          }
          return { mean: sum / (n * 3), over: (100 * over) / n };
        };
        const parts = Object.fromEntries(Object.entries(boxes).map(([k, box]) => [k, within(box)]));
        // (Where they differ: each pixel's largest channel difference, four times over, on black.)
        const c = new OffscreenCanvas(x.width, x.height);
        const g = c.getContext('2d');
        const img = g.createImageData(x.width, x.height);
        for (let i = 0; i < x.data.length; i += 4) {
          const e = Math.max(...[0, 1, 2].map((k) => Math.abs(x.data[i + k] - y.data[i + k])));
          img.data[i] = img.data[i + 1] = img.data[i + 2] = Math.min(255, e * 4);
          img.data[i + 3] = 255;
        }
        g.putImageData(img, 0, 0);
        const blob = await c.convertToBlob({ type: 'image/png' });
        const bytes = [...new Uint8Array(await blob.arrayBuffer())];
        return { ...within(), parts, bytes };
      },
      [a, b, BOXES],
    );
    if (!d) continue;
    const part = (p) => `${p.mean.toFixed(2)} / ${p.over.toFixed(1)} %`;
    rows.push(`| ${name} | ${part(d)} | ${Object.values(d.parts).map(part).join(' | ')} |`);
    mkdirSync(join(out, 'diff'), { recursive: true });
    await Bun.write(join(out, 'diff', `${name}.png`), new Uint8Array(d.bytes));
  }
  await page.close();
  const heads = Object.keys(BOXES);
  console.log(
    [`| pair (mean of 255 / pixels over 8) | whole | ${heads.join(' | ')} |`, `|---|---|${heads.map(() => '---|').join('')}`, ...rows].join('\n'),
  );
}

try {
  for (const c of clients) await run(c);
  if (clients.length !== 1) await compare();
  console.log(JSON.stringify({ times }));
} catch (e) {
  failed++;
  console.error(e);
  console.error(`the page's last console lines:\n${lastLogs.slice(-40).join('\n')}`);
} finally {
  await browser.close();
  files.stop(true);
  stop();
}
process.exit(failed ? 1 : 0);
