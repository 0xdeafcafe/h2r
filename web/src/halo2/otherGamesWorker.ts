/// <reference lib="webworker" />
// Halo and Halo 3 for Studio (docs/apps/web-runtime/web-content.md, "Studio on
// the page"): the game's own runtime (crates/apps/web-runtime) in a worker with
// no machine started, over the visitor's discs and the data root the game
// keeps (dataRoot.ts). It lists what is on a disc, converts levels as the game
// does before it starts (`h2rt_import`), lists what is converted, and hands a
// converted level over as a map file. One job a worker: the files are let go
// when it ends, and a game can have them.

import { dataRoot, HELD } from "./dataRoot";
import { EXTRA_KINDS, FOLDER_HANDLES, extraCode, fileOf, folderFiles, importPlan, type ExtraFiles, type ExtraKind, type MapFolder } from "./extraDiscs";
import { trapReason } from "./liftedRun";

export type OtherGame = "halo1" | "halo3";

/** A level on a disc (crates/apps/web-runtime/src/shelf.rs, `OnDisc`). */
export interface OnDisc { stem: string; bytes: number }

/** A converted level, or one that did not convert (the same file, `Row`). */
export interface StoreRow { game: OtherGame; stem: string; map: string; kind: string; name: string; opens: boolean; errors: number; why: string; rev: string }

/** What a job reads. */
export interface OtherFiles { halo2: File | null; extras: ExtraFiles; folders: MapFolder[] }

export type OtherJob =
  /** What is on a disc: OnDisc[]. It takes no hold of the data root. */
  | { op: "disc"; game: OtherGame }
  /** What is converted: StoreRow[]. */
  | { op: "store" }
  /** Convert these levels, by the names their files have; all with none. Answers what it said, and every StoreRow. */
  | { op: "convert"; game: OtherGame; levels: string[] }
  /** The converted level `map` as a file: LevelFile. */
  | { op: "level"; map: string };

export interface Converted { said: string; failed: boolean; rows: StoreRow[] }
export interface ConvertedLevel { file: File; hash: string }

export type OtherRequest = OtherJob & { runtime: string; wasm: string; files: OtherFiles };

export type OtherReply =
  | { kind: "step"; doing: string; level: string; done: number; of: number }
  | { kind: "ok"; ok: unknown }
  | { kind: "error"; why: string };

interface Runtime {
  memory: WebAssembly.Memory;
  h2rt_alloc(len: number): number;
  h2rt_free(ptr: number, len: number): void;
  h2rt_result_ptr(): number;
  h2rt_result_len(): number;
  h2rt_extra_disc(kind: number): number;
  h2rt_source_file(handle: number, kind: number, ptr: number, len: number): number;
  h2rt_data_open(): number;
  h2rt_import(step: number, ptr: number, len: number): number;
  h2rt_disc_levels(kind: number): number;
  h2rt_store_levels(): number;
  h2rt_level_open(ptr: number, len: number): number;
  h2rt_level_read(offset: number, len: number): number;
}

/** A level is read this much at a time: what is read goes into the browser's
 * own storage of files and not into the module's memory. */
const CHUNK = 8 << 20;

const reader = new FileReaderSync();
const decoder = new TextDecoder();
const encoder = new TextEncoder();
let rt: Runtime | null = null;
let files: OtherFiles = { halo2: null, extras: {}, folders: [] };
let loose = new Map<number, File>();
let panicked: string | null = null;
let doing = "";

const post = (r: OtherReply) => self.postMessage(r);
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const failure = (e: unknown) => trapReason(message(e), panicked);
const bytesAt = (ptr: number, len: number) => new Uint8Array(rt!.memory.buffer, ptr >>> 0, len >>> 0);
const held = (handle: number) => (handle >= FOLDER_HANDLES ? loose.get(handle) : fileOf(handle, files.halo2, files.extras)) ?? null;
const data = dataRoot(bytesAt, failure);

(self as unknown as { h2rt: unknown }).h2rt = {
  ...data.imports,
  read_at(handle: number, offset: number, ptr: number, len: number): number {
    const file = held(handle);
    if (!file || offset >= file.size) return 0;
    const buf = reader.readAsArrayBuffer(file.slice(offset, Math.min(offset + len, file.size)));
    bytesAt(ptr, buf.byteLength).set(new Uint8Array(buf));
    return buf.byteLength;
  },
  file_size: (handle: number): number => held(handle)?.size ?? 0,
  import_progress(_step: number, done: number, total: number, ptr: number, len: number) {
    post({ kind: "step", doing, level: decoder.decode(bytesAt(ptr, len)), done, of: total });
  },
  now_ms: () => performance.now(),
  wall_ms: () => Date.now(),
  log(ptr: number, len: number) {
    const line = `runtime: ${decoder.decode(bytesAt(ptr, len))}`;
    if (line.startsWith("runtime: panic")) panicked = line;
    console.info(line);
  },
};

const result = () => bytesAt(rt!.h2rt_result_ptr(), rt!.h2rt_result_len()).slice();
const text = () => decoder.decode(result());

function withText<T>(s: string, run: (ptr: number, len: number) => T): T {
  const bytes = encoder.encode(s);
  if (!bytes.length) return run(0, 0);
  const ptr = rt!.h2rt_alloc(bytes.length);
  try {
    bytesAt(ptr, bytes.length).set(bytes);
    return run(ptr, bytes.length);
  } finally {
    rt!.h2rt_free(ptr, bytes.length);
  }
}

/** A call that answers 0 with its answer in the result buffer. */
function answered(code: number): Uint8Array {
  if (code !== 0) throw new Error(text());
  return result();
}
const json = <T>(code: number): T => JSON.parse(decoder.decode(answered(code))) as T;

async function load(q: OtherRequest) {
  files = q.files;
  const folders = folderFiles(files.folders);
  loose = new Map(folders.map((x) => [x.handle, x.file]));
  try {
    const glue = (await import(/* @vite-ignore */ q.runtime)) as { default(init: { module_or_path: string }): Promise<unknown> };
    rt = (await glue.default({ module_or_path: q.wasm })) as Runtime;
  } catch (e) {
    throw new Error(`the game's runtime did not load (${message(e)})`);
  }
  if (!rt.h2rt_store_levels) throw new Error("this page is part old and part new. Reload the page");
  for (const kind of EXTRA_KINDS) if (kind !== "mappack" && files.extras[kind]) rt.h2rt_extra_disc(extraCode(kind));
  for (const x of folders) {
    withText(x.path, (ptr, len) => {
      if (rt!.h2rt_source_file(x.handle, x.kind, ptr, len) !== 0) throw new Error(text());
    });
  }
}

/** The data root open, or why nothing can be read or kept. */
async function keepers() {
  const why = await data.open();
  if (why === HELD) throw new Error("the converted levels are in use by a game or another tab of this site. Close it, then try again");
  if (why) throw new Error(`converted levels can't be kept here: ${why}`);
  rt!.h2rt_data_open();
}

/** Convert levels as the game does before it starts: Halo 2's tags first, which
 * the levels of both games are made with. */
function convert(game: OtherGame, levels: string[]): Converted {
  let said = "";
  for (const step of importPlan({ halo1: game === "halo1", halo3: game === "halo3" })) {
    const own = step.key === `import:${game}`;
    doing = own ? "Converting" : "Reading Halo 2's tags";
    post({ kind: "step", doing, level: "", done: 0, of: 0 });
    const code = withText(own ? levels.join("\n") : "", (ptr, len) => rt!.h2rt_import(step.code, ptr, len));
    said = code === 2 ? "there was nothing to convert" : text();
    if (code !== 0) return { said, failed: true, rows: json(rt!.h2rt_store_levels()) };
  }
  return { said, failed: false, rows: json(rt!.h2rt_store_levels()) };
}

/** The converted level `map` as a file of the browser's. */
function level(map: string): ConvertedLevel {
  doing = "Building the level";
  post({ kind: "step", doing, level: map, done: 0, of: 0 });
  const { bytes, hash } = withText(map, (ptr, len) => json<{ bytes: number; hash: string }>(rt!.h2rt_level_open(ptr, len)));
  const parts: Blob[] = [];
  for (let at = 0; at < bytes; ) {
    post({ kind: "step", doing: "Reading the level", level: map, done: Math.floor(at / CHUNK), of: Math.ceil(bytes / CHUNK) });
    const part = answered(rt!.h2rt_level_read(at, Math.min(CHUNK, bytes - at)));
    if (!part.length) throw new Error(`${map} ends early`);
    parts.push(new Blob([part as BlobPart]));
    at += part.length;
  }
  return { file: new File(parts, `${map}.map`), hash };
}

async function run(q: OtherRequest): Promise<unknown> {
  await load(q);
  if (q.op === "disc") return json<OnDisc[]>(rt!.h2rt_disc_levels(extraCode(q.game satisfies ExtraKind)));
  await keepers();
  switch (q.op) {
    case "store":
      return json<StoreRow[]>(rt!.h2rt_store_levels());
    case "convert":
      return convert(q.game, q.levels);
    case "level":
      return level(q.map);
  }
}

self.onmessage = (ev: MessageEvent<OtherRequest>) => {
  run(ev.data)
    .then((ok) => {
      data.close();
      post({ kind: "ok", ok });
    })
    .catch((e) => {
      data.close();
      post({ kind: "error", why: failure(e) });
    });
};
