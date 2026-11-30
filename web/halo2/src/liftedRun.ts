// The lifted game from the page's side (docs/runtime/web-runtime.md, "In the
// page"): which file the game worker boots, the messages between the page
// (LiftedGame.tsx) and the worker (gameWorker.ts), and how a step's report
// reads. Pure, so test/liftedRun.test.ts covers it without a browser.

import type { Opened } from "./disc";

/** The two modules scripts/game-web.sh builds into web/halo2/public/game/. */
export const RUNTIME_MODULE = "game/web_runtime.wasm";
export const LIFTER_MODULE = "game/lift_web.wasm";

/** `?boot=scene` on the page's address: Play runs the boot load and the main menu's scene
 * (MenuScene.tsx) instead of the lifted game. */
export function menuSceneRequested(search: string): boolean {
  return new URLSearchParams(search).get("boot") === "scene";
}

/** The page to the worker. `liftCache: false` lifts even when this browser kept the module (liftCache.ts).
 * `lifterSha256` is the lifter's hash when the deploy's manifest names it (siteBlobs.ts), so the cache's
 * name needs no hash of its bytes. */
export type GameRequest = { op: "start"; disc: File; runtime: string; lifter: string; lifterSha256?: string; options: string; liftCache?: boolean };

/** `?nocache` on the page's address: lift again rather than take the module this browser kept. */
export function liftCacheWanted(search: string): boolean {
  return !new URLSearchParams(search).has("nocache");
}

/** The worker to the page: a log line, a step, or the end. */
export type GameReply =
  | { kind: "log"; text: string }
  | { kind: "step"; step: number; code: number; report: string }
  | { kind: "end"; code: number; report: string }
  | { kind: "error"; message: string };

/** `frame::StepOutcome::code` (crates/runtime/web-runtime/src/frame.rs). */
export const OUTCOMES = ["presented", "frame deadline", "slice budget", "exited", "stopped", "deadlock", "host stop", "failed"] as const;

export function outcomeName(code: number): string {
  return OUTCOMES[code] ?? `code ${code}`;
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

/** The disc image the game boots from: the runtime reads `default.xbe` and D: from it. A folder can't boot this way yet. */
export function discImage(o: Pick<Opened, "report" | "where" | "file">): File | string {
  if (o.report.source !== "iso") return "Booting the lifted game needs a disc image (.iso), not a game folder.";
  const map = o.report.maps[0];
  const f = map ? o.file(o.where(map).handle) : undefined;
  return f ?? "The disc image isn't held by the page any more; open it again.";
}

/** The lifted module's function import names, in import order: the
 * `wasmgen_abi::IMPORTS` slots `h2rt_imports()` answers in the same order. */
export function functionImports(imports: readonly { module: string; name: string; kind: string }[]): string[] {
  return imports.filter((i) => i.kind === "function").map((i) => i.name);
}
