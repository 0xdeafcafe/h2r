// The lifted game from the page's side (docs/apps/web-runtime/web-runtime.md, "In the
// page"): which file the game worker boots, the messages between the page
// (LiftedGame.tsx) and the worker (gameWorker.ts), and how a step's report
// reads. Pure, so test/liftedRun.test.ts covers it without a browser.

import type { Opened } from "./disc";
import type { ExtraFiles, MapFolder } from "./extraDiscs";
import { BUILD_STAGES, type BuildStage, type ImportStep } from "./installState";
import type { FrameInput } from "./pageInput";
import type { PlaySetup } from "./studioPlay";
import type { RtcToPage, RtcToWorker } from "./rtcProxy";
import type { VisibleRequest } from "./workerFrames";

/** What scripts/game-web.sh builds into web/public/halo2/game/: the web runtime's wasm-bindgen glue
 * (`--target web`, a static asset the worker imports), its module (a blob on live.forbes.red,
 * siteBlobs.ts) and the lifter, a plain module. */
export const RUNTIME_GLUE = "game/web_runtime.js";
export const RUNTIME_MODULE = "game/web_runtime_bg.wasm";
export const LIFTER_MODULE = "game/lift_web.wasm";

/** Whether this page can ask for WebGPU at all. */
export function hasWebGpu(nav: Navigator | { gpu?: unknown }): boolean {
  return !!(nav as { gpu?: unknown }).gpu;
}

/** The device pixels of a CSS box, the ratio capped at 2 to keep the frame cheap. */
export function devicePixels(width: number, height: number, ratio: number): { width: number; height: number } {
  const r = Math.min(Math.max(ratio || 1, 1), 2);
  return { width: Math.max(1, Math.round(width * r)), height: Math.max(1, Math.round(height * r)) };
}

/** The page to the worker. `runtime` is the glue's URL, `runtimeWasm` its module's when it isn't
 * beside the glue (a blob). `liftCache: false` lifts even when this browser kept the module (liftCache.ts).
 * `lifterSha256` is the lifter's hash when the deploy's manifest names it (siteBlobs.ts), so the cache's
 * name needs no hash of its bytes. `canvas`, when the page has WebGPU, is what the game draws on, at
 * `width` by `height` device pixels, with the Graphics rows `render` (`field=value`, the runtime's
 * `h2rt_gpu`); `size` follows the canvas's box. */
export type GameRequest =
  | {
      op: "start";
      disc: File;
      /** The other discs the visitor added (extraDiscs.ts), each its own read handle. */
      extras?: ExtraFiles;
      /** Loose map folders (extraDiscs.ts, `MapFolder`), each map its own read handle from FOLDER_HANDLES. */
      folders?: MapFolder[];
      runtime: string;
      runtimeWasm?: string;
      lifter: string;
      lifterSha256?: string;
      options: string;
      /** A qualified map requested by the local test runner, only with the dev relay. */
      level?: string;
      liftCache?: boolean;
      /** Studio plays a level (studioPlay.ts): how it starts, and its whole map file when it is not the disc's own. The game answers the page's calls (`agent`), keeps nothing, and hands over each frame it draws as a `picture`. */
      studio?: PlaySetup & { map?: Blob };
      /** Only make the lifted module and keep it (liftCache.ts), then say `prepared`: Studio does it ahead of the first Play. */
      prepare?: boolean;
      canvas?: OffscreenCanvas;
      render?: string;
      width: number;
      height: number;
    }
  | { op: "size"; width: number; height: number }
  /** The room's tube wants the picture (Home.tsx, the couch view): after each step a copy of the canvas comes back as a `picture`. The canvas keeps its size; `size` changes that. */
  | { op: "tube"; on: boolean }
  | VisibleRequest
  /** A message of the page's own agent link (studioPlay.ts). */
  | { op: "agent"; text: string }
  /** Where the game's samples go (gameSound.ts). */
  | { op: "sound"; port: MessagePort }
  /** Once a frame: the pads, keys, mouse buttons and look (./pageInput.ts). */
  | ({ op: "input" } & FrameInput)
  /** A WebRTC link's message from the page's connection (./rtcPage.ts) to its proxy socket (./rtcProxy.ts). */
  | { op: "rtc"; msg: RtcToWorker };

/** The runtime's module: where the page put it, else beside the glue, as the glue looks for it. */
export function runtimeWasmUrl(glue: string, wasm?: string): string {
  return wasm ?? new URL(RUNTIME_MODULE.slice(RUNTIME_MODULE.lastIndexOf("/") + 1), glue).href;
}

/** A response's size for the download's share: its Content-Length, or 0 when
 * it has none or its body comes compressed (the bytes read are then the
 * unpacked ones, more than it says). */
export function sizeOf(headers: { get(name: string): string | null }): number {
  const encoded = headers.get("content-encoding");
  if (encoded && encoded !== "identity") return 0;
  const n = Number(headers.get("content-length") ?? "");
  return Number.isFinite(n) && n > 0 ? n : 0;
}

/** `?nocache` on the page's address: lift again rather than take the module this browser kept. */
export function liftCacheWanted(search: string): boolean {
  return !new URLSearchParams(search).has("nocache");
}

/** Capture the room's launch options before entering the game changes the URL.
 * The worker still requires its local agent relay for a level request. */
export function roomLaunch(search: string) {
  return {
    level: new URLSearchParams(search).get("level") ?? undefined,
    liftCache: liftCacheWanted(search),
  };
}

/** The worker to the page: a log line, whether the canvas draws (the adapter, or why not), how far
 * the download and the build have got, the first picture, the end, or the game quitting to the dashboard. */
export type GameReply =
  | { kind: "log"; text: string }
  /** The game's answer over the page's own agent link (studioPlay.ts). */
  | { kind: "agent"; text: string }
  /** The lifted module is made (`prepare`), and `kept` for the start after it. */
  | { kind: "prepared"; kept: boolean }
  /** The runtime's module and the lifter read so far, in bytes, against their sizes together (0 when a size is unknown). */
  | { kind: "download"; done: number; total: number }
  /** The lift: each stage as it starts (the lifter's `h2lift_stage`), done, or taken from this browser's cache (liftCache.ts). */
  | { kind: "build"; state: BuildStage | "done" | "cached" }
  /** An import before the boot (`h2rt_import`): each step as planned, then map by map (the runtime's `import_progress`), and how it ended. */
  | ({ kind: "import" } & ImportStep)
  | { kind: "canvas"; drawing: boolean; text: string }
  /** Something the visitor should read that is not a failure: a disc added that did not convert, and why (the Halo 1 import, `h2rt_halo1_import`). */
  | { kind: "notice"; text: string }
  /** A map or a prefab saved in Forge is in this browser's own file (forgeKeep.ts). */
  | { kind: "forge-kept" }
  /** The first step that presented: the game has a picture. Runnable steps post nothing else. */
  | { kind: "picture-ready"; step: number }
  | { kind: "end"; code: number; report: string }
  /** The game asked for the dashboard (XLaunchNewImageA with no path, `quitOf`): the machine has ended. */
  | { kind: "quit" }
  | { kind: "error"; message: string }
  /** The canvas as a step left it, its middle at the tube's shape and size, flipped bottom row first, for the room's tube (`tube`). */
  | { kind: "picture"; frame: ImageBitmap }
  /** The first frame drawn at the size the page last sent (`size`), or at once when the canvas has it already: the canvas is ready to show. */
  | { kind: "sized"; width: number; height: number }
  /** Live accounts made or recovered in the game's own sign-in, as an accounts file (`h2rt_live_account`; ./gameLive.ts `accountsFromFile`): the page keeps them and signs in as the newest. Holds private keys: never logged. */
  | { kind: "account"; file: string }
  /** A WebRTC link's message for the page, which owns the RTCPeerConnection (./rtcPage.ts): a worker has none. */
  | { kind: "rtc"; msg: RtcToPage };

/** The lifter's stage number (`h2lift_stage(n)`, `wasmgen::LiftStage`: 1 analyse to 4 lower) as the build's stage. */
export function liftStage(n: number): BuildStage | null {
  return BUILD_STAGES[n - 1] ?? null;
}

/** `frame::StepOutcome::code` (crates/apps/web-runtime/src/frame.rs). */
export const OUTCOMES = ["presented", "frame deadline", "slice budget", "exited", "stopped", "deadlock", "host stop", "failed", "launch"] as const;

/** Whether an ended step is the game asking for the dashboard: outcome `launch` (code 8) with
 * detail `launch=dashboard` (`machine::Launch::detail`). A launch of another image is not a quit. */
export function quitOf(code: number, report: string): boolean {
  return outcomeName(code) === "launch" && parseStep(report)?.detail === "launch=dashboard";
}

export function outcomeName(code: number): string {
  return OUTCOMES[code] ?? `code ${code}`;
}

/** A trap's reason for the visitor: the panic the runtime logged just
 * before it (`runtime: panic: panicked at <file>:<line>:<col>:\n<message>`,
 * crates/apps/web-runtime/src/host.rs `log_panics`), its message first
 * and then where, since the trap itself says only "unreachable". `trap`
 * when no panic was logged. */
export function trapReason(trap: string, panic: string | null): string {
  if (!panic) return trap;
  const m = /^(?:runtime: )?panic(?: in background job (\S+))?: panicked at ([^\n]*?):(\d+):\d+:\n([\s\S]*)$/.exec(panic.trim());
  if (!m) return panic.replace(/^runtime: /, "");
  const [, job, file, line, message] = m;
  const where = `${file!.split("/").slice(-2).join("/")}:${line}`;
  return `${message!.trim().split("\n")[0]} (${where}${job ? `, in ${job}` : ""})`;
}

/** Whether the page may step again (`StepOutcome::runnable`). */
export function runnable(code: number): boolean {
  return code >= 0 && code <= 2;
}

/** `h2rt_step`'s report line: `outcome=... slices=N ticks=N frames=N skipped=N detail=...`. */
export interface StepReport {
  outcome: string;
  slices: number;
  ticks: number;
  frames: number;
  skipped: number;
  detail: string;
}

export function parseStep(line: string): StepReport | null {
  const m = /^outcome=(\S+) slices=(\d+) ticks=(\d+) frames=(\d+) skipped=(\d+) detail=(.*)$/s.exec(line);
  if (!m) return null;
  const [, outcome = "", slices, ticks, frames, skipped, detail = ""] = m;
  return { outcome, slices: Number(slices), ticks: Number(ticks), frames: Number(frames), skipped: Number(skipped), detail };
}

/** Logical time from kernel ticks (100 ns). */
export function ticksText(ticks: number): string {
  return `${(ticks / 1e7).toFixed(2)} s`;
}

/** The disc image the game boots from: the runtime reads `default.xbe` and D: from it. A playable game folder is composed as an image before opening. */
export function discImage(o: Pick<Opened, "report" | "where" | "file">): File | string {
  if (o.report.source !== "iso") return "Open a Halo 2 disc image or the complete game folder to play.";
  const map = o.report.maps[0];
  const f = map ? o.file(o.where(map).handle) : undefined;
  return f ?? "The disc image isn't held by the page any more; open it again.";
}

/** The lifted module's function import names, in import order: the
 * `wasmgen_abi::IMPORTS` slots `h2rt_imports()` answers in the same order. */
export function functionImports(imports: readonly { module: string; name: string; kind: string }[]): string[] {
  return imports.filter((i) => i.kind === "function").map((i) => i.name);
}

/** The runtime's function table among its exports: `__indirect_function_table` (the linker's
 * `--export-table`), else the first other table that isn't wasm-bindgen's externref table. */
export function functionTable(exports: Record<string, unknown>, isTable: (v: unknown) => boolean): unknown {
  if (isTable(exports.__indirect_function_table)) return exports.__indirect_function_table;
  const name = Object.keys(exports).find((k) => isTable(exports[k]) && !k.includes("externref"));
  return name === undefined ? undefined : exports[name];
}
