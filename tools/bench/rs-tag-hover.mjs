#!/usr/bin/env bun
/**
 * Step 3's stage hover on the Rust client as the pointer goes from a lot onto its tag (U-07O): the TS's tag keeps its
 * lot hovered (`mouseenter`; leaving the canvas for a tag is not leaving the lot), so the RS must too. For up to 8 tags
 * of the town built from the menu's New game: the lot under the tag's stem hovered from the town, the pointer onto the
 * tag (where it stands once that lot is hovered: the hovered lot's tag is laid out first on both clients), the hover read
 * every 20 ms for a second (`__shell.setup.stage.hover`: the tag's lot all the while), then off to the side panel (no
 * lot), onto the tag and back down onto the town (its lot again). Says each tag and a RESULT line.
 *
 *   cargo client-loader --dev --bench && bun tools/bench/rs-tag-hover.mjs [--port 5947] [--main]
 */
import { devServer, launch, ROOT } from "./lib/browser.mjs";
import { join } from "node:path";
const args = process.argv.slice(2);
const thread = args.includes("--main") ? "main" : "worker";
const assets = join(ROOT, "web/.assets/out");
const headers = {
  "access-control-allow-origin": "*",
  "cross-origin-resource-policy": "cross-origin",
};
const files = Bun.serve({
  port: 0,
  fetch(r) {
    const p = decodeURIComponent(new URL(r.url).pathname);
    const f = Bun.file(join(assets, p));
    return !p.includes("..") && f.size
      ? new Response(f, { headers })
      : new Response("no", { status: 404, headers });
  },
});
const at = args.indexOf("--port");
const server = await devServer({ port: Number(at >= 0 ? args[at + 1] : 5947) });
const { browser } = await launch({ headless: true });
const page = await (
  await browser.newContext({
    viewport: { width: 1600, height: 900 },
    deviceScaleFactor: 1,
  })
).newPage();
const logs = [];
page.on("console", (m) => logs.push(m.text()));
const enabled = (re) =>
  page.waitForFunction(
    (src) =>
      [...document.querySelectorAll("button")].some(
        (b) => new RegExp(src).test(b.textContent ?? "") && !b.disabled,
      ),
    re.source,
    { timeout: 180_000, polling: 100 },
  );
const hover = () =>
  page.evaluate(() => window.__shell?.setup?.stage?.hover ?? null);
try {
  await page.goto(
    `${server.url}/rs/?${new URLSearchParams({ opt: `http://localhost:${files.port}/`, ...(thread === "main" ? { thread: "main" } : {}) })}`,
  );
  await page.waitForFunction(
    () =>
      !!document.querySelector(".menu") && !document.querySelector(".loading"),
    null,
    { timeout: 180_000, polling: 200 },
  );
  await page.waitForTimeout(800);
  await page.getByText("New game", { exact: true }).click();
  await enabled(/Lay out the streets/);
  await page.getByRole("button", { name: /Lay out the streets/ }).click();
  await enabled(/Build the town/);
  await page.getByRole("button", { name: /Build the town/ }).click();
  await enabled(/Choose a household/);
  await page.waitForTimeout(4000);
  let runs = 0,
    kept = 0,
    cleared = 0,
    back = 0,
    flick = 0;
  const tags = await page.evaluate(() =>
    [...document.querySelectorAll('.tags .tag, [class~="tag"]')]
      .map((e) => {
        const r = e.getBoundingClientRect();
        return [
          r.x,
          r.y,
          r.width,
          r.height,
          (e.getAttribute("aria-label") ?? "").slice(0, 30),
        ];
      })
      .filter((r) => r[2] > 0 && r[0] > 450 && r[1] > 60 && r[1] < 800),
  );
  console.log(`tags ${tags.length}`);
  for (const [x, y, w, h, name] of tags) {
    if (runs >= 8) break;
    const cx = x + w / 2;
    // The lot under the tag's stem: hovered from the town.
    await page.mouse.move(cx, y + h + 14);
    await page.waitForTimeout(400);
    const lot = await hover();
    const over = await page.evaluate(
      ([px, py]) => document.elementFromPoint(px, py)?.tagName,
      [cx, y + h + 14],
    );
    if (lot === null || over !== "CANVAS") {
      continue;
    }
    runs++;
    // Up onto the tag a few px at a time, the hover sampled every 20 ms for 1 s.
    const seen = [];
    // (Its lot hovered, the tags are laid out again with its first: where its tag stands now.)
    const now = await page.evaluate((n) => {
      const e = [...document.querySelectorAll('[class~="tag"]')].find((t) =>
        t.getAttribute("aria-label")?.startsWith(n),
      );
      const r = e?.getBoundingClientRect();
      return r && [r.x + r.width / 2, r.y + r.height / 2];
    }, name);
    if (!now) continue;
    // (On the way the pointer crosses the stem's 10 px, over whatever is under it: not counted.)
    for (let k = 1; k <= 6; k++)
      await page.mouse.move(
        cx + ((now[0] - cx) * k) / 6,
        y + h + 14 + ((now[1] - (y + h + 14)) * k) / 6,
      );
    const tagged = await page.evaluate(
      () => window.__shell?.setup?.stage?.hover ?? null,
    );
    const t0 = Date.now();
    while (Date.now() - t0 < 1000) {
      seen.push(await hover());
      await page.waitForTimeout(20);
    }
    // The tag still where it was (not laid out elsewhere: a flicker).
    const still = await page.evaluate(([px, py]) => {
      const e = document.elementFromPoint(px, py);
      return e && e.tagName !== "CANVAS"
        ? (e.closest("[aria-label]")?.getAttribute("aria-label") ?? "").slice(
            0,
            30,
          )
        : null;
    }, now);
    // (Its tag's own lot: the stem's foot may stand on a neighbour's roof. The TS hovers the tag's lot too.)
    const mine = seen.find((v) => v !== null) ?? lot;
    const dropped = seen.filter((v) => v !== mine).length;
    if (dropped === 0) kept++;
    if (still !== name) flick++;
    console.log(
      `${name}: lot ${lot} (on the tag ${tagged}); on its tag ${dropped} of ${seen.length} samples not it (${[...new Set(seen)].join(",")}); under the pointer now "${still}"`,
    );
    // Off the tag to the side panel: no lot hovered.
    await page.mouse.move(200, 450, { steps: 8 });
    await page.waitForTimeout(300);
    if ((await hover()) === null) cleared++;
    // Onto the tag again, then off it back onto the town below: what is under the pointer there.
    await page.mouse.move(now[0], now[1], { steps: 8 });
    await page.waitForTimeout(300);
    await page.mouse.move(cx, y + h + 14, { steps: 4 });
    await page.waitForTimeout(300);
    const below = await hover();
    if (below === lot) back++;
    else console.log(`${name}: back below its tag ${below} (was ${lot})`);
  }
  console.log(
    `RESULT ${thread}: ${runs} tags; hover kept on the tag ${kept}/${runs}; cleared off it to the panel ${cleared}/${runs}; the town's lot again back below it ${back}/${runs}; tag moved from under the pointer ${flick}`,
  );
  const bad = logs.filter((l) => /WebGPU:|panicked|pageerror/.test(l));
  if (bad.length) console.log("FAIL logs", bad.slice(0, 3));
} finally {
  await browser.close();
  files.stop(true);
  server.stop?.();
}
process.exit(0);
