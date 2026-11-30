/// <reference lib="webworker" />
// The game worker (docs/runtime/web-runtime.md, "In the page"): lifts the
// visitor's default.xbe in the browser, runs it and draws it on the canvas
// the page hands it. It loads the web runtime (crates/runtime/web-runtime,
// a wasm-bindgen module built with feature `draw`: its glue,
// web_runtime.js, and web_runtime_bg.wasm) and the lifter
// (crates/apps/lift-web, a plain module), gives the runtime the canvas's
// WebGPU device (`h2rt_gpu`) when the page sent one, reads default.xbe off
// the disc image through the runtime, lifts it, instantiates the lifted
// module against the runtime's memory and helpers, and steps the machine
// once per animation frame; each step that sees the game's Swap draws the
// frame on the canvas. The disc is read with FileReaderSync, a few
// kilobytes at a time, as worker.ts reads it for h2-web.

import { cachedLift, entryName, opfsStore } from "./liftCache";
import { functionImports, functionTable, outcomeName, runnable, type GameReply, type GameRequest } from "./liftedRun";

interface Runtime {
  memory: WebAssembly.Memory;
  __indirect_function_table: WebAssembly.Table;
  h2rt_alloc(len: number): number;
  h2rt_free(ptr: number, len: number): void;
  h2rt_imports(): number;
  h2rt_import_count(): number;
  h2rt_abi_version(): number;
  h2rt_disc_xbe(disc: number): number;
  h2rt_init(
    disc: number,
    version: number,
    registry: number,
    registryLen: number,
    strings: number,
    stringsLen: number,
    base: number,
    count: number,
    options: number,
    optionsLen: number,
    saves: number,
    savesLen: number,
  ): number;
  h2rt_step(): number;
  h2rt_result_ptr(): number;
  h2rt_result_len(): number;
  h2rt_saves(): number;
  /** Feature `services`: pads in, audio time up to the kernel's, after each step. */
  h2rt_service?(): number;
}

/** The runtime's wasm-bindgen glue (`--target web`, scripts/game-web.sh). */
interface RuntimeGlue {
  default(init?: { module_or_path: string }): Promise<Record<string, unknown>>;
  /** The canvas's device, before `h2rt_init`; resolves to the adapter's name (src/page_gpu.rs). */
  h2rt_gpu(canvas: OffscreenCanvas, render: string): Promise<string>;
  h2rt_resize(width: number, height: number): void;
  h2rt_render_options(render: string): void;
}

interface Lifter {
  memory: WebAssembly.Memory;
  h2lift_alloc(len: number): number;
  h2lift_free(ptr: number, len: number): void;
  h2lift_run(ptr: number, len: number): number;
  h2lift_result_ptr(): number;
  h2lift_result_len(): number;
  h2lift_result_free(): void;
  h2lift_report_ptr(): number;
  h2lift_report_len(): number;
  h2lift_abi_version(): number;
}

/** The disc is the runtime's file 1. */
const DISC = 1;

const reader = new FileReaderSync();
let disc: File | null = null;
let rt: Runtime | null = null;
let started = false;
/** The canvas's size the page last sent, and the size the runtime has. */
let size = { width: 1, height: 1 };
let sized = "";

const post = (r: GameReply) => self.postMessage(r);
const log = (text: string) => post({ kind: "log", text });
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** A trap's wasm frames, innermost first, to the log: the panic line says
 * what, these say where. */
// V8 keeps 10 frames by default: a panic's own machinery fills those.
(Error as { stackTraceLimit?: number }).stackTraceLimit = 80;
const frames = (e: unknown) => {
  const stack = e instanceof Error ? (e.stack ?? "") : "";
  const wasm = stack
    .split("\n")
    .filter((l) => l.includes("wasm") && !/panick|rust_(panic|begin_unwind|start_panic|abort)|backtrace|assert_failed/.test(l))
    .slice(0, 32);
  if (wasm.length) log(`where:\n${wasm.map((l) => l.trim()).join("\n")}`);
};
const decoder = new TextDecoder();

/** Bytes of a module's memory. Its exports hand pointers and lengths back as
 * i32, which JS reads signed: a block past 2 GiB (the lifter's memory grows to
 * 4 GiB) comes back negative, so both are taken unsigned. */
const bytesAt = (memory: WebAssembly.Memory, ptr: number, len: number) => new Uint8Array(memory.buffer, ptr >>> 0, len >>> 0);

const h2rt = {
  read_at(handle: number, offset: number, ptr: number, len: number): number {
    if (handle !== DISC || !disc || offset >= disc.size) return 0;
    const buf = reader.readAsArrayBuffer(disc.slice(offset, Math.min(offset + len, disc.size)));
    bytesAt(rt!.memory, ptr, buf.byteLength).set(new Uint8Array(buf));
    return buf.byteLength;
  },
  file_size(handle: number): number {
    return handle === DISC && disc ? disc.size : 0;
  },
  now_ms: () => performance.now(),
  wall_ms: () => Date.now(),
  log(ptr: number, len: number) {
    log(`runtime: ${decoder.decode(bytesAt(rt!.memory, ptr, len))}`);
  },
};
// The runtime's imports are wasm-bindgen imports of this global (src/host.rs).
(self as unknown as { h2rt: typeof h2rt }).h2rt = h2rt;

async function fetchModule(url: string, what: string): Promise<ArrayBuffer> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`The ${what} isn't in this build of the site (${url}: ${res.status}); scripts/game-web.sh builds it`);
  return res.arrayBuffer();
}

/** The runtime's result buffer, copied out. */
const result = (m: Runtime) => bytesAt(m.memory, m.h2rt_result_ptr(), m.h2rt_result_len()).slice();

/** Copy `bytes` into a new block of the runtime's; its pointer. */
function block(m: Runtime, bytes: Uint8Array): number {
  if (bytes.length === 0) return 0;
  const p = m.h2rt_alloc(bytes.length);
  bytesAt(m.memory, p, bytes.length).set(bytes);
  return p;
}

const seconds = (since: number) => `${((performance.now() - since) / 1000).toFixed(1)} s`;

// A dedicated worker has requestAnimationFrame in the browsers with
// OffscreenCanvas; a timer stands in elsewhere.
const nextFrame = (f: () => void) => {
  if (typeof self.requestAnimationFrame === "function") self.requestAnimationFrame(() => f());
  else setTimeout(f, 1000 / 60);
};

/** The runtime through its glue: the raw `h2rt_*` exports, its memory and its function table. */
async function loadRuntime(q: Extract<GameRequest, { op: "start" }>): Promise<{ glue: RuntimeGlue; m: Runtime }> {
  let glue: RuntimeGlue;
  let exports: Record<string, unknown>;
  try {
    glue = (await import(/* @vite-ignore */ q.runtime)) as RuntimeGlue;
    // Beside the glue (import.meta.url) unless the page named it elsewhere.
    exports = await glue.default(q.runtimeWasm ? { module_or_path: q.runtimeWasm } : undefined);
  } catch (e) {
    throw new Error(`The web runtime isn't in this build of the site (${message(e)}); scripts/game-web.sh builds it`);
  }
  const table = functionTable(exports, (v) => v instanceof WebAssembly.Table);
  if (!table) throw new Error("The web runtime exports no function table (scripts/game-web.sh links it with --export-table)");
  return { glue, m: { ...(exports as unknown as Runtime), __indirect_function_table: table as WebAssembly.Table } };
}

/** The canvas's device for the runtime, before `h2rt_init`: whether it draws. */
async function gpu(glue: RuntimeGlue, q: Extract<GameRequest, { op: "start" }>): Promise<boolean> {
  if (!q.canvas) {
    post({ kind: "canvas", drawing: false, text: "This browser has no WebGPU: the game runs, but nothing is drawn" });
    return false;
  }
  q.canvas.width = size.width;
  q.canvas.height = size.height;
  try {
    const adapter = await glue.h2rt_gpu(q.canvas, q.render ?? "");
    sized = `${size.width}x${size.height}`;
    post({ kind: "canvas", drawing: true, text: `Drawing with WebGPU${adapter ? ` on ${adapter}` : ""} at ${sized}` });
    return true;
  } catch (e) {
    post({ kind: "canvas", drawing: false, text: `No WebGPU device (${message(e)}): the game runs, but nothing is drawn` });
    return false;
  }
}

async function start(q: Extract<GameRequest, { op: "start" }>) {
  disc = q.disc;
  size = { width: q.width, height: q.height };
  let t = performance.now();
  const [{ glue, m }, lifterBytes] = await Promise.all([loadRuntime(q), fetchModule(q.lifter, "lifter")]);
  rt = m;
  log(`Loaded the runtime and the lifter (${seconds(t)})`);
  const drawing = await gpu(glue, q);

  if (m.h2rt_disc_xbe(DISC) !== 0) throw new Error(decoder.decode(result(m)));
  const xbe = result(m);
  log(`Read default.xbe: ${(xbe.length / 1e6).toFixed(1)} MB`);

  t = performance.now();
  const lifter = (await WebAssembly.instantiate(lifterBytes, {})).instance.exports as unknown as Lifter;
  if (lifter.h2lift_abi_version() !== m.h2rt_abi_version()) {
    throw new Error(`The lifter makes contract ${lifter.h2lift_abi_version()}, the runtime takes ${m.h2rt_abi_version()}`);
  }
  // A module lifted on an earlier visit from this XBE by this lifter is the
  // same module (liftCache.ts); `?nocache` on the page lifts anyway.
  const store = q.liftCache === false ? null : await opfsStore();
  const name = await entryName(xbe, lifterBytes, q.lifterSha256);
  const cached = await cachedLift(store, name, () => {
    log("Lifting default.xbe (analyse, lift, plan, lower): this takes a while");
    const p = lifter.h2lift_alloc(xbe.length);
    bytesAt(lifter.memory, p, xbe.length).set(xbe);
    const code = lifter.h2lift_run(p, xbe.length);
    lifter.h2lift_free(p, xbe.length);
    const out = bytesAt(lifter.memory, lifter.h2lift_result_ptr(), lifter.h2lift_result_len()).slice();
    if (code !== 0) throw new Error(`The lift failed: ${decoder.decode(out)}`);
    const report = decoder.decode(bytesAt(lifter.memory, lifter.h2lift_report_ptr(), lifter.h2lift_report_len()));
    lifter.h2lift_result_free();
    log(`Lifted in ${seconds(t)}: ${report}`);
    return out;
  });
  const bytes = cached.bytes;
  if (cached.hit) log(`Took the lifted module from this browser's cache in ${seconds(t)} (${(bytes.length / 1e6).toFixed(1)} MB)`);
  else if (store) log("Kept the lifted module in this browser for the next visit");

  t = performance.now();
  const module = await WebAssembly.compile(bytes);
  log(`Compiled the lifted module (${(bytes.length / 1e6).toFixed(1)} MB) in ${seconds(t)}`);
  const names = functionImports(WebAssembly.Module.imports(module));
  const count = m.h2rt_import_count();
  if (names.length !== count) throw new Error(`The lifted module imports ${names.length} functions; the runtime serves ${count}`);
  const slots = new Uint32Array(m.memory.buffer, m.h2rt_imports() >>> 0, count).slice();
  const table = m.__indirect_function_table;
  const h2: Record<string, unknown> = { memory: m.memory };
  names.forEach((name, i) => {
    h2[name] = table.get(slots[i]!);
  });
  const lifted = (await WebAssembly.instantiate(module, { h2: h2 as WebAssembly.ModuleImports })).exports as {
    h2w_abi_version(): number;
    h2w_table: WebAssembly.Table;
  };
  const version = lifted.h2w_abi_version();
  if (version !== m.h2rt_abi_version()) throw new Error(`The lifted module is contract ${version}, the runtime takes ${m.h2rt_abi_version()}`);

  // The handlers into the runtime's table, after what it has.
  const handlers = lifted.h2w_table.length;
  const base = table.grow(handlers);
  for (let i = 0; i < handlers; i++) table.set(base + i, lifted.h2w_table.get(i));
  log(`${handlers} handlers at table index ${base}`);

  const section = (name: string) => new Uint8Array(WebAssembly.Module.customSections(module, name)[0] ?? new ArrayBuffer(0));
  const registry = section("h2w.registry");
  const strings = section("h2w.strings");
  const options = new TextEncoder().encode(q.options);
  const put = (b: Uint8Array) => ({ ptr: block(m, b), len: b.length });
  const [reg, str, opt] = [put(registry), put(strings), put(options)] as const;
  t = performance.now();
  const ok = m.h2rt_init(DISC, version, reg.ptr, reg.len, str.ptr, str.len, base, handlers, opt.ptr, opt.len, 0, 0);
  for (const b of [reg, str, opt]) if (b.len) m.h2rt_free(b.ptr, b.len);
  if (ok !== 0) throw new Error(`The runtime refused the boot: ${decoder.decode(result(m))}`);
  log(`Booted the machine in ${seconds(t)}; stepping once per frame`);

  let step = 0;
  const run = () => {
    let code: number;
    try {
      if (drawing && `${size.width}x${size.height}` !== sized) {
        sized = `${size.width}x${size.height}`;
        glue.h2rt_resize(size.width, size.height);
      }
      code = m.h2rt_step();
      m.h2rt_service?.();
    } catch (e) {
      frames(e);
      post({ kind: "error", message: `Step ${step} trapped: ${message(e)}` });
      return;
    }
    const out = result(m);
    // A changed hard disk comes first; the report follows. Not kept yet.
    const report = decoder.decode(out.subarray(m.h2rt_saves()));
    if (!runnable(code)) {
      post({ kind: "end", code, report });
      log(`The machine ${outcomeName(code)} at step ${step}`);
      return;
    }
    post({ kind: "step", step, code, report });
    step++;
    nextFrame(run);
  };
  nextFrame(run);
}

self.onmessage = (ev: MessageEvent<GameRequest>) => {
  const q = ev.data;
  if (q.op === "size") {
    size = { width: q.width, height: q.height };
    return;
  }
  if (started) return;
  started = true;
  start(q).catch((e) => {
    frames(e);
    post({ kind: "error", message: message(e) });
  });
};
