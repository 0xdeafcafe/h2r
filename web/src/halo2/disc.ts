// The page's side of the worker: open what the user picked, get a report.

import type { MovieFrame, MovieInfo, Reply, Request } from "./protocol";
import type { DiscReport, MapReport, Problem, TagRow, XbeReport } from "./report";
import { pathOf, pick, type Named } from "./files";
import { siteUrl } from "./siteBlobs";
import type { IsoLayout } from "./discFolder";

/** The Rust module's URL: a blob on live.forbes.red (siteBlobs.ts). */
let wasm: Promise<string> | null = null;
export const wasmUrl = () => (wasm ??= siteUrl("h2-web.wasm"));

let worker: Worker | null = null;
let seq = 0;
const waiting = new Map<number, { ok: (v: unknown) => void; err: (e: Error) => void }>();

export type Ask = Request extends infer R ? (R extends unknown ? Omit<R, "id" | "wasm"> : never) : never;

/** One request to the worker; its `ok` answer, or its error thrown. */
export function ask<T>(q: Ask): Promise<T> {
  if (!worker) {
    worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (ev: MessageEvent<Reply>) => {
      const w = waiting.get(ev.data.id);
      // Only a job in a worker of its own (side.ts) says how far it is.
      if (!w || "heard" in ev.data) return;
      waiting.delete(ev.data.id);
      if ("error" in ev.data) w.err(new Error(ev.data.error));
      else w.ok(ev.data.ok);
    };
  }
  const id = ++seq;
  return wasmUrl().then(
    (url) =>
      new Promise<T>((ok, err) => {
        waiting.set(id, { ok: ok as (v: unknown) => void, err });
        worker!.postMessage({ ...q, id, wasm: url } as Request);
      }),
  );
}

/** Decode a complete retail WMAv2 permutation without retaining it in the worker. */
export function decodeMenuAudio(source: Blob): Promise<Blob> {
  return ask({ op: "decodeMenuAudio", source });
}

/** Where a movie is: a file inside the disc image the worker holds, or a game folder's own file. */
export type MovieSource = { handle: number; inside: string } | { file: File };

/** Where Halo 2 keeps its intro, `d:\bink\intro_60.bik` (crates/apps/h2-web/src/movie.rs, `INTRO`). */
export const INTRO_PATH = "/bink/intro_60.bik";

/** Open a movie in the worker; one is open at a time (intro.ts). */
export const movieOpen = (src: MovieSource) => ask<MovieInfo>({ op: "movie.open", ...src });
/** The open movie's next frame, its buffers transferred, or null at its end. */
export const movieNext = () => ask<MovieFrame | null>({ op: "movie.next" });
export const movieClose = () => ask<null>({ op: "movie.close" });

/** A game folder's intro: the file at INTRO_PATH under the folder, in any case. */
export function introIn<F extends Named>(files: readonly F[]): F | null {
  const want = INTRO_PATH.toLowerCase();
  return files.find((f) => `/${pathOf(f).toLowerCase()}`.endsWith(want)) ?? null;
}

/** Where the worker holds a map: a loose map's handle, or a disc image's and the map's path in it. */
export interface Where {
  handle: number;
  inside?: string;
}

/** An opened disc: its report, how to list one map's tags, and where each map is held. */
export interface Opened {
  report: DiscReport;
  /** Release just this disc's files after another disc opens. */
  release?(): Promise<void>;
  tags(map: MapReport): Promise<TagRow[]>;
  where(map: MapReport): Where;
  /** Where its default.xbe is, and its size; null when it has none. */
  executable: (Where & { bytes: number }) | null;
  /** Where the font at `path` of the report's `fonts` is. */
  font(path: string): Where;
  menuAudioSource(part: "intro" | "loop", permutation?: number): Promise<Blob>;
  /** The File the worker holds under `handle` (a `where` handle), for the
   * workers that read the same files themselves. */
  file(handle: number): File | undefined;
  /** The disc's intro movie (INTRO_PATH): inside the image, or a game
   * folder's file; null when a folder has none. Whether an image has one
   * shows when it is opened. */
  intro: MovieSource | null;
}

type Held<R> = { handle: number; report: R };

/** Where an open has got to: the step, maps read of all, and the file on now. */
export interface Progress {
  step: "starting" | "executable" | "maps";
  done: number;
  total: number;
  current: string;
}

type Listing = Omit<DiscReport, "source" | "maps"> & { maps: { path: string; bytes: number }[] };

export async function open(files: readonly File[], progress: (p: Progress) => void = () => {}, signal?: AbortSignal): Promise<Opened> {
  const handles: number[] = [];
  const release = async () => {
    await Promise.all(handles.splice(0).map((handle) => ask({ op: "doc.unlay", handle })));
  };
  if (!signal) await ask({ op: "forget" });
  try {
    const disc = await readDisc(files, progress, handles, signal);
    signal?.throwIfAborted();
    return { ...disc, release };
  } catch (e) {
    await release();
    throw e;
  }
}

/** With a signal, the current disc is left alone while the new one is read. */
async function readDisc(files: readonly File[], progress: (p: Progress) => void, heldHandles: number[], signal?: AbortSignal): Promise<Opened> {
  signal?.throwIfAborted();
  const p = pick(files);
  if (p.kind === "none") throw new Error(p.why);
  progress({ step: "starting", done: 0, total: 0, current: p.kind === "iso" ? p.image.name : "" });
  if (p.kind === "iso") {
    progress({ step: "executable", done: 0, total: 0, current: "default.xbe" });
    const { handle, report: l } = await ask<Held<Listing>>({ op: "isoList", file: p.image });
    heldHandles.push(handle);
    const maps: MapReport[] = [];
    const problems = [...l.problems];
    for (const [i, m] of l.maps.entries()) {
      signal?.throwIfAborted();
      progress({ step: "maps", done: i, total: l.maps.length, current: m.path.split("/").pop() ?? m.path });
      try {
        maps.push(await ask<MapReport>({ op: "isoMap", handle, path: m.path }));
      } catch (e) {
        problems.push({ path: m.path, error: (e as Error).message });
      }
    }
    progress({ step: "maps", done: l.maps.length, total: l.maps.length, current: "" });
    return {
      report: { source: "iso", partition_offset: l.partition_offset, files: l.files, xbe: l.xbe, maps, fonts: l.fonts, problems },
      tags: (m) => ask<TagRow[]>({ op: "tags", handle, inside: m.path }),
      where: (m) => ({ handle, inside: m.path }),
      executable: l.xbe && { handle, inside: l.xbe.path, bytes: l.xbe.bytes },
      font: (path) => ({ handle, inside: path }),
      menuAudioSource: (part, permutation = 0) => ask({ op: "menuAudioSource", handle, iso: true, part, permutation }),
      file: (h) => (h === handle ? p.image : undefined),
      intro: { handle, inside: INTRO_PATH },
    };
  }
  const problems: Problem[] = [];
  let xbe: XbeReport | null = null;
  let executable: Opened["executable"] = null;
  if (p.xbe) {
    progress({ step: "executable", done: 0, total: 0, current: pathOf(p.xbe) });
    try {
      const { handle, report } = await ask<Held<XbeReport>>({ op: "xbe", file: p.xbe, path: pathOf(p.xbe) });
      heldHandles.push(handle);
      xbe = report;
      executable = { handle, bytes: report.bytes };
    } catch (e) {
      problems.push({ path: pathOf(p.xbe), error: (e as Error).message });
    }
  }
  const maps: MapReport[] = [];
  const handles = new Map<string, number>();
  const held = new Map<number, File>();
  for (const [i, f] of p.maps.entries()) {
    signal?.throwIfAborted();
    progress({ step: "maps", done: i, total: p.maps.length, current: f.name });
    try {
      const { handle, report } = await ask<Held<MapReport>>({ op: "map", file: f, path: pathOf(f) });
      heldHandles.push(handle);
      maps.push(report);
      handles.set(report.path, handle);
      held.set(handle, f);
    } catch (e) {
      problems.push({ path: pathOf(f), error: (e as Error).message });
    }
  }
  const fonts = new Map<string, number>();
  for (const f of p.fonts) {
    signal?.throwIfAborted();
    const handle = await ask<number>({ op: "hold", file: f });
    heldHandles.push(handle);
    fonts.set(pathOf(f), handle);
  }
  progress({ step: "maps", done: p.maps.length, total: p.maps.length, current: "" });
  return {
    report: {
      source: "folder",
      partition_offset: 0,
      files: files.length,
      xbe,
      maps,
      fonts: p.fonts.map((f) => ({ path: pathOf(f), bytes: f.size })),
      problems,
    },
    tags: (m) => ask<TagRow[]>({ op: "tags", handle: handles.get(m.path)! }),
    where: (m) => ({ handle: handles.get(m.path)! }),
    executable,
    font: (path) => ({ handle: fonts.get(path)! }),
    menuAudioSource: async (part, permutation = 0) => {
      const menu = maps.find(m => m.kind === "main menu");
      if (!menu) throw new Error("The menu music needs mainmenu.map.");
      return ask({ op: "menuAudioSource", handle: handles.get(menu.path)!, iso: false, part, permutation });
    },
    file: (h) => held.get(h),
    intro: ((f) => (f ? { file: f } : null))(introIn(files)),
  };
}

/** What a disc image is, by its directory (discFolder.ts); the worker keeps no hold of it. */
export const identifyIso = (file: File) => ask<IsoLayout>({ op: "isoIdentify", file });

/** A file's first `len` bytes (a loose map's header). */
export const headOf = async (file: Blob, len: number) => new Uint8Array(await file.slice(0, len).arrayBuffer());
