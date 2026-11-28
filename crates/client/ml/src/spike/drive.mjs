#!/usr/bin/env bun
/**
 * ML-01's driver (a dev tool, never shipped): opens a bench page in Chromium with WebGPU as `tools/llm/bench.mjs`
 * does (headed, out of the way) and calls one hook with the options given, printing the report as JSON.
 *   PLAYWRIGHT=<playwright/index.mjs> bun crates/client/ml/src/spike/drive.mjs <page url> <hook> '<options json>'
 * e.g. http://localhost:5411/rs/llm-bench.html __llmPerf '{"frameLoad":40,"chain":8}' (frames while writing),
 * '{"device":"cpu","decodeTokens":16}' (one CPU thread), .../rs/voice-bench.html __voicePerf '{}'.
 */
const [url, hook, opts = '{}'] = process.argv.slice(2);
const { chromium } = await import(process.env.PLAYWRIGHT);
const browser = await chromium.launch({
  headless: false,
  channel: 'chromium',
  args: ['--enable-unsafe-webgpu', '--enable-features=Vulkan,WebGPU', '--use-angle=metal', '--ignore-gpu-blocklist'],
});
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  try {
    const cdp = await page.context().newCDPSession(page);
    const { windowId } = await cdp.send('Browser.getWindowForTarget');
    await cdp.send('Browser.setWindowBounds', { windowId, bounds: { left: 2600, top: 0 } });
  } catch {}
  page.on('console', (m) => m.type() === 'error' && console.error(`page: ${m.text()}`));
  page.on('pageerror', (e) => console.error(`page error: ${e.message}`));
  await page.goto(url);
  await page.waitForFunction((h) => typeof window[h] === 'function', hook, { timeout: 60_000 });
  const report = await page.evaluate(([h, o]) => window[h](JSON.parse(o)), [hook, opts]);
  console.log(JSON.stringify(report));
} finally {
  await browser.close();
}
