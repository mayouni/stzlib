// AICHA-ATELIER-SLM-01, the browser probe: runs encoder.wasm (the engine's encoder built for wasm32-wasi) on V8.
//   node run.mjs <embed|rerank> <model .gguf> <set .tsv>      (paths relative to this folder)
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
const wasi = new WASI({ version: 'preview1', args: ['encoder', ...process.argv.slice(2)], preopens: { '.': process.cwd() } });
const module = await WebAssembly.compile(await readFile('encoder.wasm'));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
wasi.start(instance);
