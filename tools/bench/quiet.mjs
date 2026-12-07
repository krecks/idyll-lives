/**
 * The game at 1 % volume for the browser tools (`render.mjs`, `check.mjs`, `../llm/devices.mjs`):
 * their windows open while someone works at the computer. Runs in the page before the game's own
 * scripts (`page.addInitScript(quiet)` or the context's), so Settings › Audio › Master and World
 * volume start at 1 %; the other settings stay as they are.
 */
export function quiet() {
  // The settings' storage key (crates/client/base/src/settings.rs `STORAGE_KEY`).
  const key = 'open-sims-wasm.settings';
  let settings = {};
  try {
    settings = JSON.parse(localStorage.getItem(key) ?? '{}');
  } catch {
    // Unreadable: the game starts from its defaults anyway.
  }
  localStorage.setItem(key, JSON.stringify({ ...settings, masterVolume: 0.01, worldVolume: 0.01 }));
}
