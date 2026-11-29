/// <reference lib="webworker" />
// The game worker (docs/runtime/web-runtime.md, "In the page"): lifts the
// visitor's default.xbe in the browser and runs it. It loads the web
// runtime (crates/runtime/web-runtime) and the lifter (crates/apps/lift-web),
// both plain wasm32 modules with no glue, reads default.xbe off the disc
// image through the runtime, lifts it, instantiates the lifted module
// against the runtime's memory and helpers, and steps the machine once per
// animation frame. The disc is read with FileReaderSync, a few kilobytes at
// a time, as worker.ts reads it for h2-web.

import { cachedLift, entryName, opfsStore } from "./liftCache";
import { functionImports, outcomeName, runnable, type GameReply, type GameRequest } from "./liftedRun";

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

const post = (r: GameReply) => self.postMessage(r);
const log = (text: string) => post({ kind: "log", text });
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const decoder = new TextDecoder();

const h2rt = {
  read_at(handle: number, offset: number, ptr: number, len: number): number {
    if (handle !== DISC || !disc || offset >= disc.size) return 0;
    const buf = reader.readAsArrayBuffer(disc.slice(offset, Math.min(offset + len, disc.size)));
    new Uint8Array(rt!.memory.buffer, ptr, buf.byteLength).set(new Uint8Array(buf));
    return buf.byteLength;
  },
  file_size(handle: number): number {
    return handle === DISC && disc ? disc.size : 0;
  },
  now_ms: () => performance.now(),
  wall_ms: () => Date.now(),
  log(ptr: number, len: number) {
    log(`runtime: ${decoder.decode(new Uint8Array(rt!.memory.buffer, ptr, len))}`);
  },
};

async function fetchModule(url: string, what: string): Promise<ArrayBuffer> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`The ${what} isn't in this build of the site (${url}: ${res.status}); scripts/game-web.sh builds it`);
  return res.arrayBuffer();
}

/** The runtime's result buffer, copied out. */
const result = (m: Runtime) => new Uint8Array(m.memory.buffer, m.h2rt_result_ptr(), m.h2rt_result_len()).slice();

/** Copy `bytes` into a new block of the runtime's; its pointer. */
function block(m: Runtime, bytes: Uint8Array): number {
  if (bytes.length === 0) return 0;
  const p = m.h2rt_alloc(bytes.length);
  new Uint8Array(m.memory.buffer, p, bytes.length).set(bytes);
  return p;
}

const seconds = (since: number) => `${((performance.now() - since) / 1000).toFixed(1)} s`;

// A dedicated worker has requestAnimationFrame in the browsers with
// OffscreenCanvas; a timer stands in elsewhere.
const nextFrame = (f: () => void) => {
  if (typeof self.requestAnimationFrame === "function") self.requestAnimationFrame(() => f());
  else setTimeout(f, 1000 / 60);
};

async function start(q: GameRequest) {
  disc = q.disc;
  let t = performance.now();
  const [runtimeBytes, lifterBytes] = await Promise.all([fetchModule(q.runtime, "web runtime"), fetchModule(q.lifter, "lifter")]);
  rt = (await WebAssembly.instantiate(runtimeBytes, { h2rt })).instance.exports as unknown as Runtime;
  const m = rt;
  log(`Loaded the runtime and the lifter (${seconds(t)})`);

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
    new Uint8Array(lifter.memory.buffer, p, xbe.length).set(xbe);
    const code = lifter.h2lift_run(p, xbe.length);
    lifter.h2lift_free(p, xbe.length);
    const out = new Uint8Array(lifter.memory.buffer, lifter.h2lift_result_ptr(), lifter.h2lift_result_len()).slice();
    if (code !== 0) throw new Error(`The lift failed: ${decoder.decode(out)}`);
    const report = decoder.decode(new Uint8Array(lifter.memory.buffer, lifter.h2lift_report_ptr(), lifter.h2lift_report_len()));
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
  const slots = new Uint32Array(m.memory.buffer, m.h2rt_imports(), count).slice();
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
      code = m.h2rt_step();
    } catch (e) {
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
  if (started || ev.data.op !== "start") return;
  started = true;
  start(ev.data).catch((e) => post({ kind: "error", message: message(e) }));
};
