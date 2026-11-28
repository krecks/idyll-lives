// Writes clips.json: every baked clip of the TS client (frames, speed, duration, a sample of q and pelvis), the
// golden `characters::clips` tests compare the Rust bake with. Run from web/: `bun ../crates/client/scene/tests/golden/make_clips.ts`.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const WEB = new URL('../../../../../web/', import.meta.url).pathname;
Object.assign(globalThis, { location: { href: 'http://localhost/', search: '', origin: 'http://localhost', pathname: '/' } });
globalThis.fetch = (async (input: string | URL | Request) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://localhost/');
  const path = `${WEB}public${decodeURIComponent(url.pathname)}`;
  return existsSync(path) ? new Response(readFileSync(path)) : new Response('missing', { status: 404 });
}) as typeof fetch;
const { loadCharacterSet } = await import(`${WEB}src/render/shared/characters/data.ts`);
const { turnDef, TURN_ANGLES } = await import(`${WEB}src/render/shared/characters/clips/locomotion.ts`);
const { bake } = await import(`${WEB}src/render/shared/characters/clips/dsl.ts`);
const set = await loadCharacterSet('http://localhost/assets/characters/rig.json');
const out: Record<string, unknown> = {};
const sample = (a: ArrayLike<number>) => {
  const n = a.length;
  const step = Math.max(1, Math.floor(n / 97));
  const v: number[] = [];
  for (let i = 0; i < n; i += step) v.push(a[i]);
  return { len: n, step, v };
};
const turns = [30, 90, 180].flatMap((d) => [turnDef(d, true, false), turnDef(d, false, true)]);
const extra = bake(turns, set);
for (const [name, c] of [...set.clips, ...extra]) out[name] = { frames: c.frames, loop: c.loop, speed: c.speed, duration: c.duration, q: sample(c.q), pelvis: sample(c.pelvis) };
void TURN_ANGLES;
writeFileSync(new URL('./clips.json', import.meta.url).pathname, JSON.stringify(out));
console.log(Object.keys(out).length, 'clips');
