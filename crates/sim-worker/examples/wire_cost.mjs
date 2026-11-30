// Runs wire_cost.rs built for wasm32-wasip1 in node's V8 (Chrome's engine): node wire_cost.mjs <wire_cost.wasm>
import { readFile } from "node:fs/promises";
import { WASI } from "node:wasi";
const wasi = new WASI({ version: "preview1", preopens: { "/": "/" } });
const module = await WebAssembly.compile(await readFile(process.argv[2]));
wasi.start(await WebAssembly.instantiate(module, wasi.getImportObject()));
