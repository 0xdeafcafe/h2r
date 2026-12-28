/// <reference lib="webworker" />
// The game worker (docs/apps/web-runtime/web-runtime.md, "In the page"): lifts the
// visitor's default.xbe in the browser, runs it and draws it on the canvas
// the page hands it. It loads the web runtime (crates/apps/web-runtime,
// a wasm-bindgen module built with feature `draw`: its glue,
// web_runtime.js, and web_runtime_bg.wasm) and the lifter
// (crates/apps/lift-web, a plain module), gives the runtime the canvas's
// WebGPU device (`h2rt_gpu`) when the page sent one, reads default.xbe off
// the disc image through the runtime, lifts it, instantiates the lifted
// module against the runtime's memory and helpers, and steps the machine
// once per animation frame; each step that sees the game's Swap draws the
// frame on the canvas. The disc is read with FileReaderSync, as worker.ts
// reads it for h2-web, in the runtime's blocks of 64 KiB.

import { agentUrl, bindAgent, bootOptions, connectAgent, type AgentRuntime } from "./agentLink";
import { EXTRA_INFO, EXTRA_KINDS, FOLDER_HANDLES, extraCode, fileOf, folderFiles, importPlan, type ExtraFiles } from "./extraDiscs";
import type { ImportStep } from "./installState";
import { dataRoot } from "./dataRoot";
import { loadForge, saveForge, type ForgeFiles } from "./forgeKeep";
import { BuiltFiles, ForgeMaker } from "./forgeMaker";
import { SideWorker } from "./side";
import { keeps, type Kept } from "./gameKeep";
import { cachedLift, entryName, opfsStore } from "./liftCache";
import { functionImports, functionTable, liftStage, outcomeName, quitOf, runnable, runtimeWasmUrl, sizeOf, trapReason, type GameReply, type GameRequest } from "./liftedRun";
import { liveNet } from "./liveNet";
import { frameClock } from "./workerFrames";
import { PLAY_MAP, pageLink, playOptions } from "./studioPlay";
import { measured, PHASES, StepStats, TRIPS } from "./stepStats";
import { PRESENTED, runFrame, type FrameResult, type FrameRuntime } from "./workerPace";
import { TUBE_PIXELS, tubeCrop } from "./viewSwap";
import type { FrameInput } from "./pageInput";

interface Runtime {
  memory: WebAssembly.Memory;
  __indirect_function_table: WebAssembly.Table;
  h2rt_alloc(len: number): number;
  h2rt_free(ptr: number, len: number): void;
  h2rt_imports(): number;
  h2rt_import_count(): number;
  h2rt_abi_version(): number;
  h2rt_disc_xbe(disc: number): number;
  /** Another disc's file is held under `extraHandle(kind)`: before `h2rt_init`; nonzero for a kind it doesn't know. */
  h2rt_extra_disc?(kind: number): number;
  /** A loose map folder's file is held under `handle`, at `path` in the folder (extraDiscs.ts, `folderFiles`): before `h2rt_data_open`; nonzero when refused. */
  h2rt_source_file?(handle: number, kind: number, ptr: number, len: number): number;
  /** One import step before `h2rt_init` (importPlan's codes), `only` a direct launch's map stem or empty: 0 done, 1 refused, 2 nothing to do; its line in the result buffer. */
  h2rt_import?(step: number, onlyPtr: number, onlyLen: number): number;
  /** After `h2rt_init`, which converted the Halo 1 disc held and listed its levels: what it said. 0 converted (the line in the result buffer), 2 nothing to say, 1 refused (the named error in the result buffer). */
  h2rt_halo1_import?(): number;
  /** The kept data root's two files are open (./dataRoot.ts): install the file system over them; the line for the visitor is in the result buffer. */
  h2rt_data_open?(): number;
  /** Writes what the game changed in it; after a step it is written by itself once a second old. Nonzero with the reason in the result buffer. */
  h2rt_data_sync?(): number;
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
  /** Feature `services`: the kept settings text before init; after a step, the changed text's length (./gameKeep.ts). */
  h2rt_settings_load?(ptr: number, len: number): number;
  h2rt_settings?(): number;
  /** Feature `services`, after a step: the Live accounts made in game since the last call, as an accounts file in the result buffer; its length (src/page_accounts.rs). */
  h2rt_live_account?(): number;
  /** Presents so far. */
  h2rt_frames(): number;
  /** The kernel's logical clock, 100 ns ticks. */
  h2rt_ticks(): number;
  /** 1 when a step is due now (the pacer; ./workerPace.ts). */
  h2rt_due(): number;
  /** A frame between ticks drawn when one is due: 1 when drawn. */
  h2rt_draw(): number;
  /** Host ns the steps spent in a phase (./stepStats.ts `PHASES`). */
  h2rt_phase_ns(which: number): number;
  /** The disc reader's counts so far (src/disc.rs `totals`): 0 reads asked, 1 their bytes, 2 page reads, 3 their bytes. */
  h2rt_disc_stats?(which: number): number;
  /** The runner's trip counts so far, `TRIPS` order (./stepStats.ts; runtime::trips::NAMES). */
  h2rt_trip_stats?(which: number): number;
  /** Keep (1) or stop keeping (0) each trip's target. */
  h2rt_trip_targets?(on: number): number;
  /** The `n` busiest (trip, target) pairs kept, as lines in the result buffer; its length. */
  h2rt_trip_top?(n: number): number;
  /** Feature `services`: pads in, audio time up to the kernel's, after each step. */
  h2rt_service?(): number;
  /** Feature `services`: the page's input for the next service (src/services.rs). */
  h2rt_pad?(port: number, connected: number, buttons: number, analogLo: number, analogHi: number, left: number, right: number): number;
  h2rt_key?(code: number, len: number, down: number): number;
  h2rt_pad_name?(port: number, name: number, len: number): number;
  h2rt_mouse_button?(button: number, down: number): number;
  h2rt_mouse_motion?(dx: number, dy: number): number;
  h2rt_mouse_wheel?(notches: number): void;
  h2rt_input_release?(): number;
  /** Feature `services`: a WebSocket's event, between steps (src/net.rs). */
  h2rt_net_event?(id: number, kind: number, ptr: number, len: number): number;
  /** Feature `services`: the agent API's relayed connections (src/services.rs, `agent`; ./agentLink.ts). */
  h2rt_agent_open?(id: number): number;
  h2rt_agent_line?(id: number, ptr: number, len: number): number;
  h2rt_agent_close?(id: number): number;
  h2rt_agent_serve?(): number;
  /** Feature `services`: the level's whole map file is held under `handle` (Studio's Play), before `h2rt_init`; nonzero when refused. */
  h2rt_play_map?(handle: number): number;
  /** Feature `services`: Forge (src/forge.rs). The files kept (./forgeKeep.ts), before `h2rt_init`; the changed ones after a step, their length. */
  h2rt_forge_put?(ptr: number, len: number): number;
  h2rt_forge_files?(): number;
  /** The variant a game that starts in Forge opens with (`PlaySetup.forgeMap`), before `h2rt_init`. */
  h2rt_forge_open?(ptr: number, len: number): number;
  /** The kit of the disc's map named, asked for before a start in Forge. */
  h2rt_forge_prepare?(ptr: number, len: number): number;
  /** What Forge asks next (./forgeMaker.ts), its length; and an answer, with the file `handle`. */
  h2rt_forge_ask?(): number;
  h2rt_forge_answer?(ptr: number, len: number, handle: number): number;
  /** Whether the game may still read the file `handle` of an answer: nonzero while it may. */
  h2rt_forge_keeps?(handle: number): number;
  /** Feature `services`: the samples waiting, interleaved stereo at 48 kHz, into `max` floats at `out`; how many. */
  h2rt_audio_take?(out: number, max: number): number;
}

/** The runtime's wasm-bindgen glue (`--target web`, scripts/game-web.sh). */
interface RuntimeGlue {
  default(init?: { module_or_path: string | Response }): Promise<Record<string, unknown>>;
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
/** The other discs the visitor added, each under its own handle (./extraDiscs.ts). */
let extras: ExtraFiles | undefined;
/** The loose map folders' files, by handle (FOLDER_HANDLES on). */
let folderByHandle = new Map<number, File>();
/** The level Studio hands over, when it is not the disc's own (./studioPlay.ts). */
let playMap: Blob | null = null;
/** What Forge and Firefight built, while the runtime reads it (`forge`). */
const built = new BuiltFiles((handle) => (rt?.h2rt_forge_keeps?.(handle) ?? 0) !== 0);
/** The page's own agent link, for a game Studio plays. */
let studio: ReturnType<typeof pageLink> | null = null;
/** Where the samples go: an AudioWorklet's port (./gameSound.ts). */
let sound: MessagePort | null = null;
/** The import under way, for its progress. */
let importing: (ImportStep & { code: number }) | null = null;
let rt: Runtime | null = null;
let started = false;
/** The disc's saves and the settings, kept between visits (./gameKeep.ts). */
let kept: Kept | null = null;
/** The canvas's size the page last sent, and the size the runtime has. */
let size = { width: 1, height: 1 };
let sized = "";
/** The page waits to hear that a frame at the size it sent is drawn (`sized`). */
let sizing = false;
/** The room's tube wants the picture (`{ op: "tube" }`), and a copy is on its way. */
const tube = { on: false, busy: false };

/** The canvas as this step left it, to the page for the room's tube: one
 * copy at a time, its middle at the tube's shape and size (viewSwap.ts,
 * `tubeCrop`), so a frame drawn at the window's size, as the tube is made
 * ready or the window is, lands unsquashed; flipped so its bottom row comes
 * first, as the tube reads a picture (room.ts, `feed`). The copy stays on the GPU. */
function picture(canvas: OffscreenCanvas) {
  if (!tube.on || tube.busy) return;
  tube.busy = true;
  const { sx, sy, sw, sh } = tubeCrop(canvas.width, canvas.height);
  createImageBitmap(canvas, sx, sy, sw, sh, { imageOrientation: "flipY", resizeWidth: TUBE_PIXELS.width, resizeHeight: TUBE_PIXELS.height, resizeQuality: "medium" })
    .then((frame) => {
      if (tube.on) self.postMessage({ kind: "picture", frame } satisfies GameReply, [frame]);
      else frame.close();
    })
    .catch(() => {})
    .finally(() => { tube.busy = false; });
}
/** The page's input since the last step (./pageInput.ts): the pads as last
 * posted, the events and motion summed until the runtime takes them. */
const input = { names: [] as FrameInput["names"], pads: null as FrameInput["pads"] | null, events: [] as FrameInput["events"], dx: 0, dy: 0, wheel: 0, released: false };
const encoder = new TextEncoder();

const post = (r: GameReply) => self.postMessage(r);
const log = (text: string) => post({ kind: "log", text });
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** The runtime's last panic line, for the trap after it. */
let panicked: string | null = null;
/** What the page shows for a trap: the panic's message, else the trap's. */
const failure = (e: unknown) => trapReason(message(e), panicked);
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

const { rtcFromPage, ...netImports } = liveNet(() => rt);

/** The disc's reads so far: calls, bytes and ms (the `pace:` line's `disc:`). */
const discReads = { calls: 0, bytes: 0, ms: 0 };

/** The kept data root, which Studio converts into too (./dataRoot.ts). */
const data = dataRoot((ptr, len) => bytesAt(rt!.memory, ptr, len), failure);

/** The file the runtime names `handle`. */
function fileAt(handle: number): Blob | null {
  if (handle === PLAY_MAP) return playMap;
  const made = built.get(handle);
  if (made) return made;
  return (handle >= FOLDER_HANDLES ? folderByHandle.get(handle) : fileOf(handle, disc, extras)) ?? null;
}

const h2rt = {
  ...data.imports,
  // Each call is a Blob slice and a synchronous read of it, which costs
  // more by the call than by the byte; the runtime's block cache
  // (crates/apps/web-runtime/src/disc.rs, `BlockCache`) asks in blocks
  // of 64 KiB and runs of 512 KiB.
  read_at(handle: number, offset: number, ptr: number, len: number): number {
    const file = fileAt(handle);
    if (!file || offset >= file.size) return 0;
    const t0 = performance.now();
    const buf = reader.readAsArrayBuffer(file.slice(offset, Math.min(offset + len, file.size)));
    bytesAt(rt!.memory, ptr, buf.byteLength).set(new Uint8Array(buf));
    discReads.calls++;
    discReads.bytes += buf.byteLength;
    discReads.ms += performance.now() - t0;
    return buf.byteLength;
  },
  file_size(handle: number): number {
    return fileAt(handle)?.size ?? 0;
  },
  // An import's map under way (`h2rt_import`): its step on the CD player.
  import_progress(step: number, done: number, total: number, ptr: number, len: number) {
    if (!importing || importing.code !== step) return;
    importing = { ...importing, done, total, current: decoder.decode(bytesAt(rt!.memory, ptr, len)) };
    post({ kind: "import", ...importing });
  },
  now_ms: () => performance.now(),
  wall_ms: () => Date.now(),
  log(ptr: number, len: number) {
    const line = `runtime: ${decoder.decode(bytesAt(rt!.memory, ptr, len))}`;
    // The trap that follows a panic says only "unreachable" (`failure`).
    if (line.startsWith("runtime: panic")) panicked = line;
    log(line);
  },
  // Live's HTTP, WebSockets and WebRTC links (./liveNet.ts).
  ...netImports,
};
// The runtime's imports are wasm-bindgen imports of this global (src/host.rs).
(self as unknown as { h2rt: typeof h2rt }).h2rt = h2rt;

/** How often the download's bytes go to the page, at most (ms). */
const DOWNLOAD_EVERY = 100;

/** Fetch the modules, each `[url, what]`, posting the bytes read of them
 * all against their sizes together (`download`) as they arrive: the
 * responses, their bodies counted as they are read. */
async function download(modules: readonly (readonly [string, string])[]): Promise<Response[]> {
  const got = await Promise.all(modules.map(async ([url, what]) => {
    const res = await fetch(url);
    if (!res.ok) throw new Error(`The ${what} isn't in this build of the site (${url}: ${res.status}); scripts/game-web.sh builds it`);
    return res;
  }));
  const sizes = got.map((r) => sizeOf(r.headers));
  const total = sizes.includes(0) ? 0 : sizes.reduce((a, b) => a + b, 0);
  let done = 0, last = 0, left = got.length;
  const tell = (force: boolean) => {
    const t = performance.now();
    if (!force && t - last < DOWNLOAD_EVERY) return;
    last = t;
    post({ kind: "download", done: total ? Math.min(done, total) : done, total });
  };
  return got.map((res) => {
    if (!res.body) { if (--left === 0) tell(true); return res; }
    const counted = res.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
      transform(chunk, out) { done += chunk.byteLength; tell(false); out.enqueue(chunk); },
      flush() { if (--left === 0) tell(true); },
    }));
    return new Response(counted, { status: res.status, statusText: res.statusText, headers: res.headers });
  });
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

// The frame clock stops while the page is hidden (./workerFrames.ts).
const clock = frameClock();

/** The runtime through its glue: the raw `h2rt_*` exports, its memory and its function table. */
async function loadRuntime(q: Extract<GameRequest, { op: "start" }>, wasm: Response): Promise<{ glue: RuntimeGlue; m: Runtime }> {
  let glue: RuntimeGlue;
  let exports: Record<string, unknown>;
  try {
    glue = (await import(/* @vite-ignore */ q.runtime)) as RuntimeGlue;
    // The module as `download` reads it (runtimeWasmUrl: beside the glue
    // unless the page named it elsewhere).
    exports = await glue.default({ module_or_path: wasm });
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
    post({ kind: "canvas", drawing: false, text: `No WebGPU device (${failure(e)}): the game runs, but nothing is drawn` });
    return false;
  }
}

/** The runtime's agent exports for ./agentLink.ts; a nonzero answer throws. */
function agentRuntime(m: Runtime): AgentRuntime {
  const ok = (what: string, code: number | undefined) => {
    if (code !== 0) throw new Error(`${what} answered ${code}`);
  };
  return {
    open: (id) => ok("h2rt_agent_open", m.h2rt_agent_open?.(id)),
    line: (id, line) => withBytes(m, encoder.encode(line), (ptr, len) => ok("h2rt_agent_line", m.h2rt_agent_line?.(id, ptr, len))),
    close: (id) => ok("h2rt_agent_close", m.h2rt_agent_close?.(id)),
    serve: () => {
      const code = m.h2rt_agent_serve?.();
      const text = decoder.decode(result(m));
      if (code !== 0) throw new Error(text || `h2rt_agent_serve answered ${code}`);
      return text;
    },
  };
}

/** Forge's asks to the worker that does them, and its answers to the runtime
 * (./forgeMaker.ts). Between steps: an answer can put a map in the list. */
function forge(m: Runtime, maker: ForgeMaker) {
  if (!m.h2rt_forge_ask || !m.h2rt_forge_answer) return;
  while (m.h2rt_forge_ask() !== 0) maker.ask(decoder.decode(result(m)));
  for (const { text, file } of maker.take()) {
    let code = 0;
    const handle = file ? built.hold(file) : 0;
    withBytes(m, encoder.encode(text), (ptr, len) => { code = m.h2rt_forge_answer!(ptr, len, handle); });
    if (code !== 0) log(decoder.decode(result(m)));
    built.tidy();
  }
  built.tidy();
}

async function start(q: Extract<GameRequest, { op: "start" }>) {
  disc = q.disc;
  extras = q.extras;
  folderByHandle = new Map(folderFiles(q.folders).map((x) => [x.handle, x.file]));
  size = { width: q.width, height: q.height };
  playMap = q.studio?.map ?? null;
  if (q.studio) studio = pageLink((text) => post({ kind: "agent", text }));
  let t = performance.now();
  // The agent API, on localhost with the dev server's relay only (./agentLink.ts).
  // A game Studio plays answers the page alone.
  const agentLink = studio || q.prepare ? Promise.resolve(studio?.link ?? null) : connectAgent(agentUrl(self.location));
  const [runtimeWasm, lifterModule] = await download([[runtimeWasmUrl(q.runtime, q.runtimeWasm), "web runtime"], [q.lifter, "lifter"]]);
  const [{ glue, m }, lifterBytes] = await Promise.all([loadRuntime(q, runtimeWasm!), lifterModule!.arrayBuffer()]);
  rt = m;
  log(`Loaded the runtime and the lifter (${seconds(t)})`);
  const drawing = q.prepare ? false : await gpu(glue, q);
  // Studio said it before the start; a device that is refused is the same to it.
  if (q.studio && !drawing) throw new Error("The browser gave the game no WebGPU device to draw with");

  if (m.h2rt_disc_xbe(DISC) !== 0) throw new Error(decoder.decode(result(m)));
  const xbe = result(m);
  log(`Read default.xbe: ${(xbe.length / 1e6).toFixed(1)} MB`);
  const keep = (kept = await keeps(await opfsStore(), xbe));

  t = performance.now();
  // The lifter's one import: each stage of the lift as it starts (1 analyse to 4 lower).
  const env = {
    h2lift_stage(n: number) {
      const state = liftStage(n);
      if (state) post({ kind: "build", state });
    },
  };
  const lifter = (await WebAssembly.instantiate(lifterBytes, { env })).instance.exports as unknown as Lifter;
  if (lifter.h2lift_abi_version() !== m.h2rt_abi_version()) {
    throw new Error(`The lifter makes contract ${lifter.h2lift_abi_version()}, the runtime takes ${m.h2rt_abi_version()}`);
  }
  // A module lifted on an earlier visit from this XBE by this lifter is the
  // same module (liftCache.ts); `?nocache` on the page lifts anyway.
  const store = q.liftCache === false ? null : await opfsStore();
  const name = await entryName(xbe, lifterBytes, q.lifterSha256);
  const cached = await cachedLift(store, name, () => {
    log("Lifting default.xbe (analyse, lift, plan, lower): this takes a while");
    // The lift runs its four stages in this one call; the lifter posts each
    // as it starts (`env.h2lift_stage` above).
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
  post({ kind: "build", state: cached.hit ? "cached" : "done" });
  if (cached.hit) log(`Took the lifted module from this browser's cache in ${seconds(t)} (${(bytes.length / 1e6).toFixed(1)} MB)`);
  else if (store) log("Kept the lifted module in this browser for the next visit");
  if (q.prepare) {
    post({ kind: "prepared", kept: store !== null });
    return;
  }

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
  const link = await agentLink;
  const withAgent = link !== null && typeof m.h2rt_agent_serve === "function";
  if (link && !withAgent) link.socket.close();
  const options = new TextEncoder().encode(q.studio ? playOptions(q.studio) : bootOptions(q.options, !!withAgent, q.level));
  const put = (b: Uint8Array) => ({ ptr: block(m, b), len: b.length });
  // What an earlier visit kept: the disc's hard disk and the settings.
  const [disk, settings] = await Promise.all([keep.saves.load(), keep.settings.load()]);
  if (settings && m.h2rt_settings_load) withBytes(m, settings, (ptr, len) => m.h2rt_settings_load!(ptr, len));
  if (disk || settings) log(`Kept from an earlier visit: ${disk ? `the saves (${(disk.length / 1e3).toFixed(0)} kB)` : "no saves"}, ${settings ? "the settings" : "no settings"}`);
  const [reg, str, opt, sav] = [put(registry), put(strings), put(options), put(disk ?? new Uint8Array())] as const;
  // The other discs: each its own handle, read through its own cache.
  for (const kind of EXTRA_KINDS) {
    if (!extras?.[kind]) continue;
    if (!m.h2rt_extra_disc) log(`The runtime has no support for the ${EXTRA_INFO[kind].label} disc; leaving it out`);
    else if (m.h2rt_extra_disc(extraCode(kind)) !== 0) log(`The runtime refused the ${EXTRA_INFO[kind].label} disc`);
    else log(`Holding the ${EXTRA_INFO[kind].label} disc: ${extras[kind]!.name}`);
  }
  // The loose map folders: each map its own handle, mounted by its path in the folder.
  const loose = folderFiles(q.folders);
  if (loose.length && !m.h2rt_source_file) log(`The runtime has no support for loose map folders; leaving ${loose.length} maps out`);
  else if (loose.length) {
    let refused = 0;
    for (const x of loose) withBytes(m, encoder.encode(x.path), (ptr, len) => { if (m.h2rt_source_file!(x.handle, x.kind, ptr, len) !== 0) refused++; });
    const dirs = [...new Set(loose.map((x) => x.path.split("/")[0]))];
    log(`Holding ${loose.length - refused} maps of ${dirs.join(", ")}${refused ? `; the runtime refused ${refused}` : ""}`);
  }
  // The kept data root, before the boot: it converts the Halo 1 disc and lists the levels a
  // visit kept, both from this root (src/halo1.rs, `at_boot`). Halo 2's tags and the converted levels are large.
  // A game Studio plays needs none of it, and leaves it to a game in another tab.
  if (m.h2rt_data_open && !q.studio) {
    const why = await data.open();
    if (why === null) {
      m.h2rt_data_open();
      log(decoder.decode(result(m)));
    } else if (extras?.halo1 || loose.length) {
      post({ kind: "notice", text: `Halo 1: this visit keeps nothing between visits (${why}); everything is converted again next time` });
    }
  } else if (extras?.halo1 || loose.length) {
    post({ kind: "notice", text: "Halo 1: this visit keeps nothing between visits (the runtime has no kept data root); everything is converted again next time" });
  }
  // The other games' imports, before the boot and each its own step on the
  // CD player, map by map (docs/apps/web-runtime/web-content.md, "The import steps").
  if (m.h2rt_import) {
    const plan = importPlan({ halo1: !!extras?.halo1 || loose.length > 0, halo3: !!extras?.halo3 });
    for (const s of plan) post({ kind: "import", ...s });
    for (const s of plan) {
      importing = { ...s, state: "running" };
      post({ kind: "import", ...importing });
      const t0 = performance.now();
      // A direct launch (`level=halo1/a10`) converts only its map.
      const [game, map] = (q.level ?? "").split("/");
      const only = map && s.key === `import:${game?.toLowerCase()}` ? map : "";
      let code = 1;
      withBytes(m, encoder.encode(only), (ptr, len) => { code = m.h2rt_import!(s.code, ptr, len); });
      const said = decoder.decode(result(m));
      log(`${s.name}: ${said} (${seconds(t0)})`);
      post({ kind: "import", ...importing, state: code === 1 ? "failed" : "done", said });
      importing = null;
    }
  }
  // The maps and prefabs saved in Forge, in Studio's Play too: they are the
  // person's own work wherever they were made (./forgeKeep.ts).
  const forgeStore = await opfsStore();
  let forgeFiles: ForgeFiles = {};
  let forgeKept = forgeStore !== null;
  try {
    forgeFiles = await loadForge(forgeStore);
    if (m.h2rt_forge_put) {
      let code = 0;
      withBytes(m, encoder.encode(JSON.stringify(forgeFiles)), (ptr, len) => { code = m.h2rt_forge_put!(ptr, len); });
      if (code !== 0) throw new Error(decoder.decode(result(m)));
    }
  } catch (e) {
    // Nothing is written over what did not read.
    forgeKept = false;
    post({ kind: "notice", text: `Forge maps saved in this visit are not kept: ${message(e)}` });
  }
  let forgeSaves: Promise<unknown> = Promise.resolve();
  const keepForge = (after: ForgeFiles) => {
    const before = forgeFiles;
    forgeFiles = after;
    if (!forgeKept) return;
    forgeSaves = forgeSaves.then(() => saveForge(forgeStore!, before, after)).then(() => post({ kind: "forge-kept" })).catch((e) => {
      post({ kind: "notice", text: `The Forge map was not kept in this browser: ${message(e)}` });
    });
  };
  const maker = new ForgeMaker(q.disc, q.extras?.mappack, () => new SideWorker(), log);
  if (q.studio?.forge && !playMap) {
    if (!m.h2rt_forge_prepare) throw new Error("This build of the game cannot start in Forge");
    let code = 0;
    withBytes(m, encoder.encode(q.studio.stem), (ptr, len) => { code = m.h2rt_forge_prepare!(ptr, len); });
    if (code !== 0) throw new Error(decoder.decode(result(m)));
    // Its hash, then its build: each answer can ask the next.
    t = performance.now();
    for (let asks = 0; asks < 4; asks++) {
      forge(m, maker);
      await maker.idle();
    }
    forge(m, maker);
    log(`Built the Forge kit for ${q.studio.stem} in ${seconds(t)}`);
    if (q.studio.forgeMap !== undefined) {
      if (!m.h2rt_forge_open) throw new Error("This build of the game cannot open a map in Forge");
      withBytes(m, encoder.encode(q.studio.forgeMap), (ptr, len) => { code = m.h2rt_forge_open!(ptr, len); });
      if (code !== 0) throw new Error(decoder.decode(result(m)));
    }
  }
  if (playMap) {
    if (!m.h2rt_play_map) throw new Error("This build of the game cannot take a level from the editor");
    if (m.h2rt_play_map(PLAY_MAP) !== 0) throw new Error(decoder.decode(result(m)));
  }
  t = performance.now();
  const ok = m.h2rt_init(DISC, version, reg.ptr, reg.len, str.ptr, str.len, base, handlers, opt.ptr, opt.len, sav.ptr, sav.len);
  for (const b of [reg, str, opt, sav]) if (b.len) m.h2rt_free(b.ptr, b.len);
  if (ok !== 0) throw new Error(`The runtime refused the boot: ${decoder.decode(result(m))}`);
  log(`Booted the machine in ${seconds(t)}; stepping as wall time comes due`);
  // The boot converted the Halo 1 disc and listed its levels (inside h2rt_init); this reads what it said.
  if (m.h2rt_halo1_import) {
    const code = m.h2rt_halo1_import();
    if (code !== 2) post({ kind: "notice", text: decoder.decode(result(m)) });
  } else if (extras?.halo1 || loose.length) post({ kind: "notice", text: "The runtime cannot convert the Halo 1 disc" });
  const agent = withAgent ? bindAgent(link!, agentRuntime(m), log) : null;
  if (agent && !studio) log("agent: the dev server relays h2 agent to this game (docs/extensions/agent/agent-api.md, \"The browser game\")");

  let step = 0;
  let pictured = false;
  // On a dev's page: a `pace:` line every few seconds, and the calls as
  // performance.measure spans for a trace (./stepStats.ts).
  const dev = agentUrl(self.location) !== null;
  const stats = new StepStats();
  let report = "";
  // The steps due at an animation frame (./workerPace.ts).
  const paced: FrameRuntime = {
    due: () => m.h2rt_due() !== 0,
    ticks: () => m.h2rt_ticks(),
    // A frame between the last two ticks, on a frame no step presented.
    draw: () => {
      if (!drawing) return false;
      const t0 = performance.now();
      const drawn = measured(dev, "h2rt_draw", () => m.h2rt_draw()) !== 0;
      if (dev) stats.draw(drawn, performance.now() - t0);
      return drawn;
    },
    step: () => {
      give(m);
      const t0 = performance.now();
      const code = measured(dev, "h2rt_step", () => m.h2rt_step());
      const out = result(m);
      // A changed hard disk comes first; only the step that ends the
      // machine has a report after it. Both it and changed settings are
      // kept (./gameKeep.ts), read after each step since the next one
      // reuses the result buffer.
      const saved = m.h2rt_saves();
      // What a level tried in the editor saves stays out of the person's own saves.
      if (saved && !studio) keep.saves.offer(out.slice(0, saved));
      if (!runnable(code)) report = decoder.decode(out.subarray(saved));
      if (m.h2rt_settings?.() && !studio) keep.settings.offer(result(m));
      // An account made in the game's own sign-in: the page keeps it as
      // its signed-in account (./gameLive.ts). It holds a private key.
      if (m.h2rt_forge_files?.()) keepForge(JSON.parse(decoder.decode(result(m))) as ForgeFiles);
      if (m.h2rt_live_account?.()) post({ kind: "account", file: decoder.decode(result(m)) });
      if (!runnable(code) || quitOf(code, report)) void keep.flush();
      const t1 = performance.now();
      measured(dev, "h2rt_service", () => m.h2rt_service?.());
      if (dev) stats.step(t1 - t0, performance.now() - t1);
      step++;
      return code;
    },
  };
  const run = (t: number) => {
    let frame: FrameResult;
    try {
      if (drawing && `${size.width}x${size.height}` !== sized) {
        sized = `${size.width}x${size.height}`;
        glue.h2rt_resize(size.width, size.height);
      }
      if (dev) stats.frame(t);
      frame = runFrame(paced, runnable);
    } catch (e) {
      frames(e);
      post({ kind: "error", message: `Step ${step} trapped: ${failure(e)}` });
      return;
    }
    if (dev && frame.capped) stats.capped();
    // The agent's answers due at this frame, after the steps' results are
    // read (they share the result buffer).
    agent?.serve();
    forge(m, maker);
    samples(m);
    const code = frame.code ?? PRESENTED;
    if (quitOf(code, report)) {
      post({ kind: "quit" });
      log(`The game quit to the dashboard at step ${step}`);
      return;
    }
    if (!runnable(code)) {
      post({ kind: "end", code, report });
      log(`The machine ${outcomeName(code)} at step ${step}`);
      return;
    }
    // The page hears of the first picture only, not of every step.
    if (!pictured && frame.presented) {
      pictured = true;
      post({ kind: "picture-ready", step });
    }
    // In the same task as the frame, while it is still the canvas's.
    if (drawing && q.canvas && (frame.presented || frame.drawn)) {
      if (studio) hand(q.canvas);
      else picture(q.canvas);
      // The first frame at the size the page sent: the canvas may show.
      if (sizing && sized === `${size.width}x${size.height}`) {
        sizing = false;
        post({ kind: "sized", width: size.width, height: size.height });
      }
    }
    if (dev) {
      const disc = [m.h2rt_disc_stats?.(0) ?? 0, m.h2rt_disc_stats?.(1) ?? 0, discReads.calls, discReads.bytes, discReads.ms];
      const trips = m.h2rt_trip_stats ? TRIPS.map((_, i) => m.h2rt_trip_stats!(i)) : undefined;
      const line = stats.take(performance.now(), { ticks: m.h2rt_ticks(), frames: m.h2rt_frames(), phases: PHASES.map((_, i) => m.h2rt_phase_ns(i)), disc, trips });
      if (line) {
        log(line);
        performance.clearMeasures();
      }
    }
    // Behind (a step was still due when the frame stopped): go on at once
    // rather than idle until the display's next frame; caught up: wait for it.
    if (frame.capped) clock.soon(run);
    else clock.next(run);
  };
  clock.next(run);
}

/** The frame just drawn, handed to the page whole: the canvas takes a new
 * buffer for the next one, so nothing is copied. */
function hand(canvas: OffscreenCanvas) {
  const frame = canvas.transferToImageBitmap();
  self.postMessage({ kind: "picture", frame } satisfies GameReply, [frame]);
}

/** The most floats taken at once: a tenth of a second of stereo. */
const SAMPLES = 9600;
let sampled = 0;

/** The samples the last steps made, to the page's player (./gameSound.ts). */
function samples(m: Runtime) {
  if (!sound || !m.h2rt_audio_take) return;
  // Aligned for floats, whatever the block is at.
  sampled ||= ((m.h2rt_alloc(SAMPLES * 4 + 4) >>> 0) + 3) & ~3;
  for (;;) {
    const got = m.h2rt_audio_take(sampled, SAMPLES);
    if (!got) return;
    const block = new Float32Array(m.memory.buffer, sampled >>> 0, got).slice();
    sound.postMessage(block, [block.buffer]);
    if (got < SAMPLES) return;
  }
}

/** Each port's pad name as the runtime has it. */
const named: (string | null)[] = [];

/** `bytes` in a block of the runtime's for `use`, freed after. */
function withBytes(m: Runtime, bytes: Uint8Array, use: (ptr: number, len: number) => void) {
  if (!bytes.length) return use(0, 0);
  const ptr = m.h2rt_alloc(bytes.length);
  new Uint8Array(m.memory.buffer, ptr >>> 0, bytes.length).set(bytes);
  use(ptr, bytes.length);
  m.h2rt_free(ptr, bytes.length);
}

/** Steps a press is held at least: the game reads A, B, X and Y as
 * pressure over more than one poll, and a tap can come and go between two
 * steps. Three steps is 50 ms at 60 Hz, under a typed key's hold. */
const MIN_HOLD = 3;
/** The step each held key or button went down at (`k<code>`, `b<button>`). */
const downAt = new Map<string, number>();
let given = 0;

/** The page's input to the runtime, in the order it came: events, then
 * the look, then a release if focus went, then each port's pad. A release
 * before its press has been held `MIN_HOLD` steps waits, with what follows
 * it, so a quick tap still reaches the game as a press. */
function give(m: Runtime) {
  if (!m.h2rt_pad) return;
  given++;
  const id = (e: FrameInput["events"][number]) => (e.kind === "key" ? `k${e.code}` : `b${e.button}`);
  let n = 0;
  for (; n < input.events.length; n++) {
    const e = input.events[n]!;
    if (e.down) downAt.set(id(e), given);
    else {
      const at = downAt.get(id(e));
      if (at !== undefined && given - at < MIN_HOLD) break;
      downAt.delete(id(e));
    }
  }
  const now = input.events.slice(0, n);
  input.events = input.events.slice(n);
  for (const e of now) {
    if (e.kind === "button") m.h2rt_mouse_button?.(e.button, e.down ? 1 : 0);
    else withBytes(m, encoder.encode(e.code), (ptr, len) => m.h2rt_key?.(ptr, len, e.down ? 1 : 0));
  }
  if (input.dx || input.dy) m.h2rt_mouse_motion?.(input.dx, input.dy);
  if (input.wheel) m.h2rt_mouse_wheel?.(input.wheel);
  input.dx = input.dy = input.wheel = 0;
  if (input.released && !input.events.length) {
    m.h2rt_input_release?.();
    input.released = false;
  }
  // A pad's name when it changes: the runtime picks its icons by it.
  input.names.forEach((name, port) => {
    if (named[port] === name) return;
    named[port] = name;
    withBytes(m, encoder.encode(name ?? ""), (ptr, len) => m.h2rt_pad_name?.(port, ptr, len));
  });
  input.pads?.forEach((p, port) => {
    if (p) m.h2rt_pad!(port, 1, p[0], p[1], p[2], p[3], p[4]);
    else m.h2rt_pad!(port, 0, 0, 0, 0, 0, 0);
  });
}

self.onmessage = (ev: MessageEvent<GameRequest>) => {
  const q = ev.data;
  if (q.op === "size") {
    size = { width: q.width, height: q.height };
    // Drawn at this size already: the page need not wait.
    if (sized === `${q.width}x${q.height}`) post({ kind: "sized", width: q.width, height: q.height });
    else sizing = true;
    return;
  }
  if (q.op === "tube") {
    tube.on = q.on;
    return;
  }
  if (q.op === "visible") {
    clock.visible(q.visible);
    // The page hid: what waits is written now, before the tab can go.
    if (!q.visible) {
      void kept?.flush();
      if (rt?.h2rt_data_sync?.()) log(decoder.decode(result(rt)));
    }
    return;
  }
  if (q.op === "agent") {
    studio?.take(q.text);
    return;
  }
  if (q.op === "sound") {
    sound = q.port;
    return;
  }
  // Between steps, as a WebSocket's events come.
  if (q.op === "rtc") {
    rtcFromPage(q.msg);
    return;
  }
  if (q.op === "input") {
    input.pads = q.pads;
    input.names = q.names;
    input.events.push(...q.events);
    input.dx += q.dx;
    input.dy += q.dy;
    input.wheel += q.wheel;
    input.released ||= q.released;
    return;
  }
  if (started) return;
  started = true;
  start(q).catch((e) => {
    frames(e);
    post({ kind: "error", message: failure(e) });
  });
};
