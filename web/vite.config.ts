import { defineConfig, searchForWorkspaceRoot, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { appendFile, cp, mkdir, readdir, readFile, rename, rm, stat, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { basename, extname, join, resolve, sep } from 'node:path';
import { createReadStream, existsSync, lstatSync, readFileSync, realpathSync } from 'node:fs';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

// SharedArrayBuffer (zero-copy sim -> render snapshots, threads for the language model on the
// CPU) requires cross-origin isolation. Where production hosting can't send these two headers
// (GitHub Pages), a service worker adds them (public/isolation-sw.js, registered by index.html).
const crossOriginIsolation = {
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Embedder-Policy': 'require-corp',
};

/**
 * In a worktree whose `node_modules` is a link to the main checkout's: the server may read the linked
 * packages (else Vite refuses them with 403), and keeps its pre-bundled packages in this worktree
 * (`web/.vite-cache`) rather than in the shared `node_modules/.vite`, which every other worktree's
 * server would re-optimise and wipe under it. Null in a checkout with its own `node_modules`.
 */
const linkedModules = (() => {
  const dir = fileURLToPath(new URL('./node_modules', import.meta.url));
  try {
    return lstatSync(dir).isSymbolicLink() ? realpathSync(dir) : null;
  } catch {
    return null;
  }
})();

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8')) as { version: string };

/** The commit the game is built from, shown next to the version (Credits, bug reports): CI's, else git's HEAD. */
function commit(): string {
  if (process.env.GITHUB_SHA) return process.env.GITHUB_SHA.slice(0, 7);
  try {
    return execFileSync('git', ['rev-parse', '--short', 'HEAD'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  } catch {
    return 'unknown';
  }
}
const COMMIT = commit();
/**
 * This build's id, a query on runtime fetches from public/ (src/assets/build.ts): the commit in CI;
 * locally the commit and the build time, as the tree may hold changes. No dots, so a URL's last dot
 * is still its file's extension (loaders read a file's type from it).
 */
const BUILD_ID = process.env.GITHUB_SHA ? COMMIT : `${COMMIT}-${Date.now().toString(36)}`;

/** Where debug reports from the game land (dev server only): `<repo>/debug-reports/<name>/`. */
const REPORTS = fileURLToPath(new URL('../debug-reports', import.meta.url));
/** Game states written by the simulation's tests (`DUMP_STATES=1 cargo test`): `<repo>/debug-states/<name>.json`. */
const STATES = fileURLToPath(new URL('../debug-states', import.meta.url));
/** The dev play logs (src/debug/devlog.ts): `<repo>/dev-logs/<id>.jsonl`, and `latest.txt` naming the newest. */
const DEV_LOGS = fileURLToPath(new URL('../dev-logs', import.meta.url));
/** Rendering benchmark results (`?bench=<scene>`, src/debug/bench.ts): `<repo>/bench-results/<name>.json`. */
const BENCH_RESULTS = fileURLToPath(new URL('../bench-results', import.meta.url));

/** The repository's root: where cargo runs the art tools. */
const REPO = fileURLToPath(new URL('..', import.meta.url));
/** The model files and the manifests, which the inspector (`src/debug/inspect.ts`) is told of when they change. */
const MODELS = fileURLToPath(new URL('./public/assets/', import.meta.url));

/**
 * The inspector's dev server side (`/inspect.html`, src/debug/inspect.ts):
 * - a model file or a manifest written under `public/assets/` (`cargo art <family>`) is announced to the
 *   page (the `inspect:changed` event, with the paths as the page fetches them: `/assets/…`), a few at a
 *   time once the writing has stopped for 300 ms, so the model shown is rebuilt from its new file;
 * - GET /__debug/gate?key=model.<id> runs the glTF gate on that model (`cargo check-glb <key>`, from the
 *   repository's root) and answers its text and exit code (`{ code, text }`).
 */
function modelWatch(): Plugin {
  return {
    name: 'model-watch',
    apply: 'serve',
    configureServer(server) {
      let changed = new Set<string>();
      let timer: ReturnType<typeof setTimeout> | undefined;
      const seen = (file: string) => {
        if (!file.startsWith(MODELS) || !/\.glb$|(^|[\\/])manifest\.json$/.test(file)) return;
        changed.add(`/assets/${file.slice(MODELS.length).split('\\').join('/')}`);
        clearTimeout(timer);
        timer = setTimeout(() => {
          server.ws.send({ type: 'custom', event: 'inspect:changed', data: { files: [...changed] } });
          changed = new Set();
        }, 300);
      };
      server.watcher.add(MODELS);
      server.watcher.on('change', seen);
      server.watcher.on('add', seen);

      server.middlewares.use('/__debug/gate', (req, res) => {
        const key = new URL(req.url ?? '', 'http://dev').searchParams.get('key') ?? '';
        if (!/^(model|item|tool)\.[\w.-]+$/.test(key)) return void ((res.statusCode = 400), res.end('say ?key=model.<id>'));
        const run = spawn('cargo', ['check-glb', key], { cwd: REPO, stdio: ['ignore', 'pipe', 'pipe'] });
        let text = '';
        run.stdout.on('data', (chunk: Buffer) => (text += chunk.toString('utf8')));
        run.stderr.on('data', (chunk: Buffer) => (text += chunk.toString('utf8')));
        run.on('error', (err) => (text += String(err)));
        run.on('close', (code) => {
          res.setHeader('Content-Type', 'application/json');
          res.end(JSON.stringify({ code, text }));
        });
      });
    },
  };
}

/**
 * Dev server endpoints for debug reports (see src/debug/report.ts):
 * POST /__debug/report writes report.json, save.txt, screenshot.jpg and newgame.json (a report taken in New game) into a new folder;
 * GET /__debug/reports/<name>/<file> reads them back (`?debugReport=<name>` loads one);
 * GET /__debug/states/<name> reads a game state the tests wrote (`?state=<name>` loads one);
 * POST /__debug/bench writes a benchmark's result to `bench-results/`;
 * POST /__debug/devlog appends the dev play log's lines to `dev-logs/<id>.jsonl`.
 */
function debugReports(): Plugin {
  return {
    name: 'debug-reports',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/__debug/devlog', async (req, res) => {
        if (req.method !== 'POST') return void ((res.statusCode = 405), res.end());
        try {
          const chunks: Buffer[] = [];
          for await (const chunk of req) chunks.push(chunk as Buffer);
          const { id, lines } = JSON.parse(Buffer.concat(chunks).toString('utf8')) as { id: string; lines: string[] };
          if (!/^[\w-]+$/.test(id) || !Array.isArray(lines)) return void ((res.statusCode = 400), res.end());
          await mkdir(DEV_LOGS, { recursive: true });
          const file = join(DEV_LOGS, `${id}.jsonl`);
          await appendFile(file, lines.map((l) => `${l}\n`).join(''));
          await writeFile(join(DEV_LOGS, 'latest.txt'), `${id}\n`);
          res.statusCode = 204;
          res.end();
        } catch (err) {
          res.statusCode = 500;
          res.end(String(err));
        }
      });
      server.middlewares.use('/__debug/report', async (req, res) => {
        if (req.method !== 'POST') return void ((res.statusCode = 405), res.end());
        try {
          const chunks: Buffer[] = [];
          for await (const chunk of req) chunks.push(chunk as Buffer);
          const { report, save, screenshot, newGame } = JSON.parse(Buffer.concat(chunks).toString('utf8')) as {
            report: { createdAt: string; note: string };
            save: string | null;
            screenshot: string | null;
            newGame?: string | null;
          };
          const slug = report.note.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 40);
          const name = report.createdAt.replace(/\.\d+Z$/, '').replace(/[:T]/g, '-') + (slug ? `-${slug}` : '');
          // Any page can post here, so a name that could leave the folder is refused.
          if (!/^[\w-]+$/.test(name)) return void ((res.statusCode = 400), res.end());
          const dir = join(REPORTS, name);
          await mkdir(dir, { recursive: true });
          await writeFile(join(dir, 'report.json'), JSON.stringify(report, null, 2));
          // No save when the game had stopped (or none ran): the report alone.
          if (save !== null) await writeFile(join(dir, 'save.txt'), save);
          if (screenshot) await writeFile(join(dir, 'screenshot.jpg'), Buffer.from(screenshot.slice(screenshot.indexOf(',') + 1), 'base64'));
          // (New game's state: `?debugReport=<name>` opens New game again at its step.)
          if (typeof newGame === 'string') await writeFile(join(dir, 'newgame.json'), newGame);
          res.setHeader('Content-Type', 'application/json');
          res.end(JSON.stringify({ path: `debug-reports/${name}` }));
          server.config.logger.info(`[debug] report saved to debug-reports/${name}`, { timestamp: true });
        } catch (err) {
          res.statusCode = 500;
          res.end(String(err));
        }
      });
      server.middlewares.use('/__debug/bench', async (req, res) => {
        if (req.method !== 'POST') return void ((res.statusCode = 405), res.end());
        try {
          const chunks: Buffer[] = [];
          for await (const chunk of req) chunks.push(chunk as Buffer);
          const body = Buffer.concat(chunks).toString('utf8');
          const result = JSON.parse(body) as { startedAt: string; scene: string; label?: string };
          const slug = `${result.scene}-${result.label ?? ''}`.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 60);
          const stem = `${result.startedAt.replace(/\.\d+Z$/, '').replace(/[:T]/g, '-')}-${slug}`;
          // Any page can post here, so a name that could leave the folder is refused.
          if (!/^[\w-]+$/.test(stem)) return void ((res.statusCode = 400), res.end());
          const name = `${stem}.json`;
          await mkdir(BENCH_RESULTS, { recursive: true });
          await writeFile(join(BENCH_RESULTS, name), JSON.stringify(result, null, 2));
          res.setHeader('Content-Type', 'application/json');
          res.end(JSON.stringify({ path: `bench-results/${name}` }));
        } catch (err) {
          res.statusCode = 500;
          res.end(String(err));
        }
      });
      server.middlewares.use('/__debug/states/', async (req, res) => {
        const name = decodeURIComponent((req.url ?? '').split('?')[0]).replace(/^\//, '');
        if (!/^[\w.-]+$/.test(name) || name.includes('..')) return void ((res.statusCode = 404), res.end());
        try {
          res.setHeader('Content-Type', 'application/json');
          res.end(await readFile(join(STATES, `${name.replace(/\.json$/, '')}.json`)));
        } catch {
          res.statusCode = 404;
          res.end();
        }
      });
      server.middlewares.use('/__debug/reports/', async (req, res) => {
        const [name, file] = decodeURIComponent((req.url ?? '').split('?')[0]).replace(/^\//, '').split('/');
        if (!name || !file || name.includes('..') || !['report.json', 'save.txt', 'screenshot.jpg', 'newgame.json'].includes(file)) {
          return void ((res.statusCode = 404), res.end());
        }
        try {
          res.end(await readFile(join(REPORTS, name, file)));
        } catch {
          res.statusCode = 404;
          res.end();
        }
      });
    },
  };
}

/**
 * Compressed copies of the assets (KTX2 textures, meshopt models, gzipped character data: `cargo
 * assets`, crates/tools/src/assets.rs): encoded when the build starts (only files that changed since
 * the last build, the rest come from web/.assets/cache) and copied into dist/assets when it ends,
 * next to the sources. `LL_ASSETS=source` builds without them. The dev server serves sources.
 */
/** Where `cargo assets` writes: `optimized.json` and the `opt/` tree. */
const ASSETS_OUT = fileURLToPath(new URL('.assets/out', import.meta.url));

function optimizedAssets(): Plugin {
  const skip = process.env.LL_ASSETS === 'source';
  let outDir = '';
  let copies = '';
  return {
    name: 'optimized-assets',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    buildStart() {
      if (skip) return;
      for (const line of runTool(['assets'])) this.info(line);
      copies = ASSETS_OUT;
    },
    async closeBundle() {
      if (copies) {
        const assets = join(outDir, 'assets');
        await cp(copies, assets, { recursive: true });
        // Every file the build encoded is fetched as its compressed copy (`optimizedUrl` in
        // src/assets/registry.ts): ship that, not both. What the build didn't encode (icons, the
        // sky, manifests, a modder's pack) stays as it is; a source whose copy is missing stays too.
        const index = JSON.parse(await readFile(join(copies, 'optimized.json'), 'utf8')) as {
          files?: Record<string, string>;
        };
        // (Each in parallel: several hundred files, each a stat of both and a delete.)
        const sizes = await Promise.all(
          Object.entries(index.files ?? {}).map(async ([source, copy]) => {
            try {
              const [copied, original] = await Promise.all([stat(join(assets, copy)), stat(join(assets, source))]);
              if (!copied.isFile()) return null;
              await rm(join(assets, source));
              return original.size;
            } catch {
              // (No source, or no copy, under that name: nothing to drop.)
              return null;
            }
          }),
        );
        const dropped = sizes.filter((n) => n !== null);
        const bytes = dropped.reduce((a, n) => a + n, 0);
        this.info(`optimized-assets: ${dropped.length} sources dropped (${(bytes / 1e6).toFixed(1)} MB); their compressed copies ship instead`);
      }
    },
  };
}

/**
 * One of the repo's tools (`crates/tools`, through the cargo aliases in .cargo/config.toml), run
 * from this folder: its output lines, or a build-stopping error.
 */
function runTool(args: string[]): string[] {
  const result = spawnSync('cargo', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  if (result.status !== 0) throw new Error(`cargo ${args[0]}: ${(result.stderr || result.error?.message || 'failed').trim()}`);
  return result.stdout.trim().split('\n').filter((line) => line.length > 0);
}

/**
 * The release WebAssembly: once the build has written the simulation's, the sounds' and the voice's wasm, they
 * are optimised and stripped by binaryen's wasm-opt (`cargo wasm-opt`: -O3, no name or producers
 * sections; about a minute the first time, then cached). The dev server, and `bun run wasm` behind
 * it, keep them as built.
 */
function releaseWasm(): Plugin {
  let outDir = '';
  let log: (line: string) => void = () => {};
  return {
    name: 'release-wasm',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
      log = (line) => config.logger.info(line, { timestamp: true });
    },
    async closeBundle() {
      const dir = join(outDir, 'assets');
      const files = (await readdir(dir)).filter((f) => /^(sim|voice|sound)_wasm_bg-[\w-]+\.wasm$/.test(f));
      if (!files.some((f) => f.startsWith('sim_'))) throw new Error(`release-wasm: no sim_wasm_bg-*.wasm in ${dir}`);
      for (const line of runTool(['wasm-opt', ...files.map((f) => join(dir, f))])) log(line);
    },
  };
}

/** The Rust client's site as `cargo client-loader` writes it (`bun run rs`, `bun run rs:dev`): `rs/index.html` and `assets/`. */
const RS_SITE = fileURLToPath(new URL('./.rs/', import.meta.url));
const RS_TYPES: Record<string, string> = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.wasm': 'application/wasm' };

/**
 * The Rust client beside the TS one (RUST-PLAN.md 1.5). The dev server serves its page at `/rs/` and its hashed
 * files at `/assets/`, from `web/.rs/` (rebuilt by `bun run rs:dev`; a reload picks it up). A build runs
 * `cargo client-loader` (release, `--bench` in a bench build) beside the bundling, then copies the page into
 * `dist/rs/` (stamped with the build's id, so it reads this build's `bundle.json`) and the hashed files into
 * `dist/assets/`, where `dataBundle` lists them in `built` and the isolation service worker keeps them (never into
 * `public/assets/`: `isolationWorker` refuses hashed names there). Outside a bench build it also lays the site out
 * as the game ships: `index.html` sends `/` to `rs/`, the TS client's page at `ts/`, the Rust service worker.
 */
function rustClient(): Plugin {
  let outDir = '';
  let building = false;
  let built: Promise<void> | undefined;
  let log: (line: string) => void = () => {};
  return {
    name: 'rust-client',
    configResolved(config) {
      building = config.command === 'build';
      outDir = resolve(config.root, config.build.outDir);
      log = (line) => config.logger.info(line, { timestamp: true });
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const path = (req.url ?? '').split('?')[0];
        if (path === '/rs') {
          res.writeHead(302, { location: '/rs/' }).end();
          return;
        }
        const file = path === '/rs/' || path === '/rs/index.html' ? 'rs/index.html' : /^\/rs\/[\w-]+\.html$/.test(path) || /^\/assets\/[^/]+\.(?:js|wasm)$/.test(path) ? path.slice(1) : null;
        if (!file || !existsSync(join(RS_SITE, file))) {
          if (file === 'rs/index.html') res.writeHead(503, { 'content-type': 'text/plain' }).end('The Rust client is not built: bun run rs:dev in web/.');
          else next();
          return;
        }
        res.writeHead(200, { 'content-type': RS_TYPES[extname(file)], 'cache-control': 'no-cache', ...crossOriginIsolation });
        createReadStream(join(RS_SITE, file)).pipe(res);
      });
    },
    buildStart() {
      if (!building) return;
      built = new Promise((done, fail) => {
        const child = spawn('cargo', ['client-loader', ...(BENCH_BUILD ? ['--bench'] : [])], { stdio: ['ignore', 'pipe', 'inherit'] });
        let out = '';
        child.stdout.on('data', (chunk: Buffer) => (out += chunk));
        child.on('error', fail);
        child.on('close', (code) => {
          for (const line of out.trim().split('\n').filter(Boolean)) log(line);
          if (code === 0) done();
          else fail(new Error(`cargo client-loader: exit ${code}`));
        });
      });
    },
    async writeBundle() {
      await built;
      await cp(join(RS_SITE, 'rs'), join(outDir, 'rs'), { recursive: true });
      await cp(join(RS_SITE, 'assets'), join(outDir, 'assets'), { recursive: true });
      // The page names this build's bundle.json, as `cargo site` stamps it (crates/tools/src/site.rs, stamp_page).
      const page = join(outDir, 'rs', 'index.html');
      const html = await readFile(page, 'utf8');
      if (html.split('../bundle.json?v=dev').length !== 2) throw new Error('rs/index.html has no single `../bundle.json?v=dev`');
      await writeFile(page, html.replace('../bundle.json?v=dev', `../bundle.json?v=${BUILD_ID}`));
      // The switch (X-01): `/` sends the player to the Rust client, its service worker serves the whole site (the TS
      // client's too: the same rules, so one worker and one set of caches), and the TS client's page moves to `ts/`
      // for one release. A bench build keeps the old layout, which the TS client's bench tools open at `/`.
      if (BENCH_BUILD) return;
      await mkdir(join(outDir, 'ts'), { recursive: true });
      await rename(join(outDir, 'index.html'), join(outDir, 'ts', 'index.html'));
      await cp(join(RS_SITE, 'index.html'), join(outDir, 'index.html'));
      await cp(join(RS_SITE, 'isolation-sw.js'), join(outDir, 'isolation-sw.js'));
    },
  };
}

/**
 * The sky's lighting starts downloading with the page, next to the game's script and data, instead
 * of once the renderer starts and asks for it: a script in `index.html` fetches it, and
 * `render/pc/env.ts` takes the bytes (`self.__skyEnv`): the base manifest's `environment.sky`, a
 * `.pcenv` (0.3 MB, `cargo envconv`). (Not a `<link rel=preload>`: under the isolation service
 * worker Chrome doesn't hand a preload to `fetch()`, and the file would download twice.)
 */
function earlyEnvironment(): Plugin {
  let base = '/';
  let build = false;
  return {
    name: 'early-environment',
    configResolved(config) {
      base = config.base;
      build = config.command === 'build';
    },
    async transformIndexHtml() {
      const manifest = JSON.parse(readFileSync(new URL('./public/assets/manifest.json', import.meta.url), 'utf8')) as { entries: Record<string, { url?: string }> };
      const file = manifest.entries['environment.sky']?.url;
      if (!file) return [];
      // As the asset registry resolves it (src/assets/registry.ts, build.ts), so the URLs match:
      // by its content hash in a build, else with the build's id.
      const url = new URL(file, `http://x${base}assets/manifest.json`);
      const hash = build && !url.search ? (await dataHashes())[url.pathname.slice(base.length)] : undefined;
      const query = hash ? `h=${hash}` : `v=${BUILD_ID}`;
      const href = JSON.stringify(`${url.pathname}${url.search ? `${url.search}&` : '?'}${query}`);
      const children = `self.__skyEnv = { url: ${href}, bytes: fetch(${href}).then((res) => (res.ok ? res.arrayBuffer() : null)).catch(() => null) };`;
      return [{ tag: 'script', children, injectTo: 'head' }];
    },
  };
}

/**
 * The asset manifests ship without their spaces (public/ keeps them readable): the base one is
 * 1.46 MB pretty-printed and 0.59 MB minified.
 */
function minifiedManifests(): Plugin {
  let outDir = '';
  return {
    name: 'minified-manifests',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    async closeBundle() {
      const dir = join(outDir, 'assets');
      for (const file of await readdir(dir, { recursive: true })) {
        if (basename(file) !== 'manifest.json') continue;
        const path = join(dir, file);
        await writeFile(path, JSON.stringify(JSON.parse(await readFile(path, 'utf8'))));
      }
    },
  };
}

/** The folders below public/ whose files the game fetches through `withBuild` (src/assets/build.ts). */
const DATA_DIRS = ['assets', 'content', 'decoders'];

let hashed: Promise<Record<string, string>> | null = null;

/**
 * The content hash of every data file the build ships from public/ (`DATA_DIRS`), by its path below
 * the site's base as a URL spells it: the first 12 hex digits of its SHA-256. The game asks for each
 * by it (`?h=<hash>`, src/assets/build.ts), so the isolation service worker keeps a file from
 * release to release while it doesn't change. A source the build ships a compressed copy of instead
 * (`optimizedAssets`) is left out, its copy in. Made once per build (after `cargo assets` has run).
 */
function dataHashes(): Promise<Record<string, string>> {
  return (hashed ??= (async () => {
    const pub = fileURLToPath(new URL('./public/', import.meta.url));
    const copies =
      process.env.LL_ASSETS === 'source'
        ? {}
        : ((JSON.parse(await readFile(join(ASSETS_OUT, 'optimized.json'), 'utf8')) as { files?: Record<string, string> }).files ?? {});
    const replaced = new Set(Object.keys(copies).map((source) => `assets/${source}`));
    const files: [string, string][] = Object.values(copies).map((copy) => [`assets/${copy}`, join(ASSETS_OUT, copy)]);
    for (const dir of DATA_DIRS) {
      for (const entry of await readdir(join(pub, dir), { recursive: true, withFileTypes: true })) {
        if (!entry.isFile() || entry.name.startsWith('.')) continue;
        const path = join(entry.parentPath, entry.name);
        const rel = path.slice(pub.length).split(sep).join('/');
        if (!replaced.has(rel)) files.push([rel, path]);
      }
    }
    const out: Record<string, string> = {};
    // (A few dozen at a time: a thousand files open at once would pass the open-file limit.)
    for (let i = 0; i < files.length; i += 64) {
      const batch = files.slice(i, i + 64);
      const hashes = await Promise.all(batch.map(async ([, path]) => createHash('sha256').update(await readFile(path)).digest('hex').slice(0, 12)));
      batch.forEach(([rel], j) => (out[new URL(rel, 'http://x/').pathname.slice(1)] = hashes[j]));
    }
    return out;
  })());
}

/**
 * `bundle.json`: what every start fetches from public/ in one file (src/assets/bundle.ts):
 * `content/base.json` and the files it includes, the house templates, the asset manifests and the
 * packs they list, and the index of compressed copies; each file's text, minified, by its path
 * below the base URL (`files`). The files still ship one by one beside it. And the content hash of
 * every data file the build ships (`hashes`, `dataHashes`), by which the game asks for them, and the
 * build's own hashed files (`built`: scripts, styles, wasm, fonts), which the isolation service worker
 * keeps across builds while a build still ships them.
 */
function dataBundle(): Plugin {
  let outDir = '';
  return {
    name: 'data-bundle',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    async closeBundle() {
      const files: Record<string, string> = {};
      /** Adds a file below public/ (or `from`); returns its JSON. */
      const add = async (path: string, from = join(fileURLToPath(new URL('./public/', import.meta.url)), path)) => {
        const json = JSON.parse(await readFile(from, 'utf8')) as Record<string, unknown>;
        files[path] = JSON.stringify(json);
        return json;
      };
      // As Content.load and AssetRegistry.load resolve them: relative to the file that lists them.
      const relative = (path: string, name: string) => new URL(name, `http://x/${path}`).pathname.slice(1);
      const base = await add('content/base.json');
      for (const name of (base.include as string[] | undefined) ?? []) await add(relative('content/base.json', name));
      await add('content/houses.json');
      await add('content/housegen.json');
      const manifests = async (path: string): Promise<void> => {
        const manifest = await add(path);
        for (const pack of (manifest.packs as string[] | undefined) ?? []) await manifests(relative(path, pack));
      };
      await manifests('assets/manifest.json');
      if (process.env.LL_ASSETS !== 'source') await add('assets/optimized.json', join(ASSETS_OUT, 'optimized.json'));
      const [hashed, elsewhere] = [workerPattern('HASHED'), workerPattern('KEPT_ELSEWHERE')];
      const built = (await readdir(join(outDir, 'assets'))).filter((name) => hashed.test(name) && !elsewhere.test(name)).map((name) => `assets/${name}`);
      await writeFile(join(outDir, 'bundle.json'), JSON.stringify({ files, hashes: await dataHashes(), built }));
    },
  };
}

/** A pattern the isolation service worker (public/isolation-sw.js) declares as `const <name> = /…/;`. */
function workerPattern(name: string): RegExp {
  const code = readFileSync(new URL('./public/isolation-sw.js', import.meta.url), 'utf8');
  const pattern = new RegExp(`const ${name} = /(.+)/;`).exec(code)?.[1];
  if (!pattern) throw new Error(`isolation-sw.js has no \`const ${name} = /…/;\``);
  return new RegExp(pattern);
}

/**
 * The isolation service worker (public/isolation-sw.js, or the Rust one `rustClient` put in its place) gets this build's id, which names the
 * cache it keeps what the build fetches by its id in (`?v=`): every build is a new version of the
 * worker, so returning players' browsers install it and drop the last build's cache. (The files that
 * never change under their URL, hashed build files and data by content hash, it keeps across builds.)
 * The worker tells the build's files by their names in `assets/`, so no file from public/ may look
 * like one.
 */
function isolationWorker(): Plugin {
  let outDir = '';
  return {
    name: 'isolation-worker',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    async closeBundle() {
      const file = join(outDir, 'isolation-sw.js');
      const code = await readFile(file, 'utf8');
      const stamped = code.replace("const BUILD = 'dev';", `const BUILD = '${BUILD_ID}';`);
      if (stamped === code) throw new Error("isolation-worker: no `const BUILD = 'dev';` in isolation-sw.js");
      await writeFile(file, stamped);
      const hashed = workerPattern('HASHED');
      const own = await readdir(fileURLToPath(new URL('./public/assets/', import.meta.url))).catch(() => [] as string[]);
      const clash = own.filter((name) => hashed.test(name));
      if (clash.length) throw new Error(`isolation-worker: public/assets/${clash[0]} looks like a hashed build file (the service worker would keep it for good)`);
    },
  };
}

/**
 * A build made for the benchmark (`VITE_BENCH=1`, `tools/bench/lib/build.mjs`): the debug hooks a bench needs kept
 * (`src/debug/hooks.ts`), and only what a bench page loads: `public/` copied without the voice and language models
 * (`benchPublic`; 290 MB a bench never asks for) and no licence file.
 */
const BENCH_BUILD = process.env.VITE_BENCH === '1';
/** The folders of public/ a build for the benchmark leaves out. */
const BENCH_LEFT_OUT = new Set(['llm', 'voice']);

/** `public/` into the build without `BENCH_LEFT_OUT` (before the plugins that read the copied files at closeBundle). */
function benchPublic(): Plugin {
  let outDir = '';
  let publicDir = '';
  return {
    name: 'bench-public',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
      publicDir = config.publicDir;
    },
    async writeBundle() {
      for (const entry of await readdir(publicDir)) {
        if (!BENCH_LEFT_OUT.has(entry)) await cp(join(publicDir, entry), join(outDir, entry), { recursive: true, dereference: true });
      }
    },
  };
}

/** The npm packages whose code the bundles hold (the page's and the workers'), by directory. */
const bundledPackages = new Set<string>();

/** The directory of the npm package a bundled module came from (none for our own code). */
function packageDir(id: string): string | undefined {
  const path = id.replace(/^\0/, '').split('?')[0];
  const i = path.lastIndexOf('/node_modules/');
  if (i < 0) return undefined;
  const parts = path.slice(i + '/node_modules/'.length).split('/');
  const name = parts[0].startsWith('@') ? `${parts[0]}/${parts[1]}` : parts[0];
  return path.slice(0, i + '/node_modules/'.length) + name;
}

/** Notes which npm packages end up in a bundle (the page's, and each worker's: see `worker.plugins`). */
function collectPackages(): Plugin {
  return {
    name: 'collect-packages',
    apply: 'build',
    async generateBundle(_, bundle) {
      for (const chunk of Object.values(bundle)) {
        if (chunk.type !== 'chunk') continue;
        for (const [id, mod] of Object.entries(chunk.modules)) {
          const dir = mod.renderedLength > 0 ? packageDir(id) : undefined;
          if (dir) bundledPackages.add(dir);
        }
      }
    },
  };
}

/**
 * The licences of what the game ships that others made (`cargo licenses`):
 * dist/THIRD-PARTY-LICENSES.txt, and Inter's licence next to its font files. Linked from Credits.
 */
function thirdPartyLicenses(): Plugin {
  let outDir = '';
  let log: (line: string) => void = () => {};
  return {
    name: 'third-party-licenses',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
      log = (line) => config.logger.info(line, { timestamp: true });
    },
    async closeBundle() {
      const header = `Idyll Lives ${pkg.version} (build ${COMMIT}): software and models by others that the game includes, and their licences.
The game itself is free software under the GNU General Public License v3.0 or later. The art is listed in assets/CREDITS.md.`;
      const packages = [...bundledPackages].flatMap((dir) => ['--package', dir]);
      for (const line of runTool(['licenses', '--header', header, '--out', join(outDir, 'THIRD-PARTY-LICENSES.txt'), ...packages])) log(line);
      await cp(fileURLToPath(new URL('./node_modules/@fontsource-variable/inter/LICENSE', import.meta.url)), join(outDir, 'assets/inter-LICENSE.txt'));
    },
  };
}

export default defineConfig({
  plugins: [svelte(), debugReports(), modelWatch(), earlyEnvironment(), ...(BENCH_BUILD ? [benchPublic()] : []), optimizedAssets(), minifiedManifests(), rustClient(), dataBundle(), isolationWorker(), releaseWasm(), collectPackages(), ...(BENCH_BUILD ? [] : [thirdPartyLicenses()])],
  // The game's version (one number for web and Rust; `cargo release-version <x.y.z>` bumps it).
  define: { __APP_VERSION__: JSON.stringify(pkg.version), __APP_COMMIT__: JSON.stringify(COMMIT), __BUILD_ID__: JSON.stringify(BUILD_ID) },
  server: { headers: crossOriginIsolation, ...(linkedModules ? { fs: { allow: [searchForWorkspaceRoot(process.cwd()), linkedModules] } } : {}) },
  ...(linkedModules ? { cacheDir: fileURLToPath(new URL('./.vite-cache', import.meta.url)) } : {}),
  preview: { headers: crossOriginIsolation },
  worker: { format: 'es', plugins: () => [collectPackages()] },
  // The voice and language model workers' imports: Vite's start-up scan doesn't reach worker
  // imports, so it would find them only when the first line is spoken, re-bundle and reload the page.
  optimizeDeps: { include: ['onnxruntime-web/wasm', 'onnxruntime-web/webgpu', '@huggingface/tokenizers'] },
  // PlayCanvas's release build in a chunk of its own (it changes far less often than the game, so
  // a returning player keeps it cached across updates). Every chunk is then well under 2 MB: warn
  // if one grows past that.
  build: {
    target: 'es2022',
    copyPublicDir: !BENCH_BUILD,
    chunkSizeWarningLimit: 2000,
    rolldownOptions: { output: { codeSplitting: { groups: [{ name: 'playcanvas', test: /[\\/]node_modules[\\/]playcanvas[\\/]/ }] } } },
  },
});
