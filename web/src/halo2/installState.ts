// The install as the Audio CD player shows it
// (docs/apps/h2-web/web-room-install.md): the steps as its tracks, the one under way lit with
// its detail, each step's time, one forward-only bar on the knob and as a
// percentage. Pure: the page hands it where the install has got to (a
// snapshot of its signals) and the clock, and it gives back the view
// (xdash/cdPlayer.ts `CdView`). The words and the weights are the owner's
// (boot-design-2, owner's answers 6 and 7). The other games' imports
// (docs/apps/web-runtime/web-content.md, "The import steps") are steps of their own
// between the build and the start, each map by map.

import type { CdView } from "../xdash/cdPlayer";
import type { Progress } from "./disc";

/** The steps in order: their row's name, and the share of the bar each
 * spans, `from` to `to` [the owner's weights, to be re-weighted from
 * timings], with no imports. */
export const INSTALL_STEPS = [
  { key: "read", name: "Reading the disc", from: 0, to: 0.4 },
  { key: "download", name: "Loading the recompiler", from: 0.4, to: 0.5 },
  { key: "build", name: "Building for this browser", from: 0.5, to: 0.9 },
  { key: "start", name: "Starting Halo 2", from: 0.9, to: 1 },
] as const;

/** With imports, the base steps squeeze into these shares and the imports
 * split IMPORTS_SHARE evenly [by-eye, to be re-weighted from timings]. */
const WITH_IMPORTS: Record<(typeof INSTALL_STEPS)[number]["key"], [number, number]> = {
  read: [0, 0.2],
  download: [0.2, 0.25],
  build: [0.25, 0.45],
  start: [0.95, 1],
};
const IMPORTS_SHARE: [number, number] = [0.45, 0.95];

/** An import's key: `import:<game>` (the runtime's `h2rt_import` steps). */
export type ImportKey = `import:${string}`;
export type InstallStepKey = (typeof INSTALL_STEPS)[number]["key"] | ImportKey;

/** One import as the worker reports it: the map under way of how many. */
export interface ImportStep {
  key: ImportKey;
  /** The row's name: "Converting Halo 1". */
  name: string;
  state: "waiting" | "running" | "done" | "failed";
  done: number;
  total: number;
  /** The map or unit under way ("a10"). */
  current: string;
  /** What it said when it ended (kept, converted, the error). */
  said?: string;
}

/** The build's stages, in the order the lift runs them. The bar steps a
 * quarter of the build's share as each starts. */
export const BUILD_STAGES = ["analyse", "lift", "plan", "lower"] as const;
export type BuildStage = (typeof BUILD_STAGES)[number];

/** The lines under the steps while the build runs [the owner's words], two
 * rows a sentence, as one is too narrow for them: the build's time, and
 * that the browser keeps the build, so the next boot skips it. */
export const BUILD_NOTE = ["How long this takes", "depends on your computer", "The next boot is", "much quicker"] as const;

/** Where the install has got to: the read's progress and whether the disc
 * is open; the download's bytes, or that the browser had it; the build's
 * stage under way (`done` once lowered), or that the browser had it; the
 * imports chosen, in order; the start's stage; the step that failed, if one did. */
export interface InstallSnapshot {
  read: Progress | null;
  opened: boolean;
  download: { done: number; total: number } | "cached" | null;
  build: BuildStage | "done" | "cached" | null;
  imports?: readonly ImportStep[];
  start: "boot" | "picture" | null;
  failed: InstallStepKey | null;
}

export const NOTHING_YET: InstallSnapshot = { read: null, opened: false, download: null, build: null, start: null, failed: null };

export interface Step { key: InstallStepKey; name: string; from: number; to: number }

/** The snapshot's steps: the base four, its imports before the start. */
export function stepsOf(s: InstallSnapshot): Step[] {
  const imports = s.imports ?? [];
  if (!imports.length) return INSTALL_STEPS.map((x) => ({ ...x }));
  const base = (k: (typeof INSTALL_STEPS)[number]["key"]): Step => {
    const x = INSTALL_STEPS.find((y) => y.key === k)!;
    return { key: k, name: x.name, from: WITH_IMPORTS[k][0], to: WITH_IMPORTS[k][1] };
  };
  const [a, b] = IMPORTS_SHARE;
  const each = (b - a) / imports.length;
  return [
    base("read"),
    base("download"),
    base("build"),
    ...imports.map((x, i): Step => ({ key: x.key, name: x.name, from: a + each * i, to: a + each * (i + 1) })),
    base("start"),
  ];
}

/** What the count says (retail: "n Tracks"). */
export const countOf = (s: InstallSnapshot) => `${stepsOf(s).length} Steps`;
export const INSTALL_COUNT = countOf(NOTHING_YET);

/** The row the note starts on: under the steps, a row left clear [by-eye]. */
export const noteRow = (s: InstallSnapshot) => stepsOf(s).length + 1;
export const NOTE_ROW = noteRow(NOTHING_YET);

/** The step under way (its index in `stepsOf`). */
export function stepOf(s: InstallSnapshot): number {
  const steps = stepsOf(s);
  if (s.start) return steps.length - 1;
  const imports = s.imports ?? [];
  const busy = imports.findIndex((x) => x.state !== "done");
  if (imports.length && imports.some((x) => x.state !== "waiting")) return busy < 0 ? steps.length - 1 : 3 + busy;
  if (s.build) return 2;
  if (s.download || s.opened) return 1;
  return 0;
}

const clamp01 = (x: number) => Math.min(1, Math.max(0, Number.isFinite(x) ? x : 0));

/** The bar's place for a snapshot, 0 to 1, before it is held forward. */
export function shareOf(s: InstallSnapshot): number {
  const at = stepOf(s);
  const step = stepsOf(s)[at]!;
  const { from, to } = step;
  const span = to - from;
  switch (step.key) {
    case "read": {
      const r = s.read;
      return r && r.step === "maps" && r.total > 0 ? from + span * clamp01(r.done / r.total) : from;
    }
    case "download": {
      const d = s.download;
      if (d === "cached") return to;
      return d && d.total > 0 ? from + span * clamp01(d.done / d.total) : from;
    }
    case "build": {
      const b = s.build;
      if (b === "cached" || b === "done") return to;
      return from + (span * BUILD_STAGES.indexOf(b as BuildStage)) / BUILD_STAGES.length;
    }
    case "start":
      return s.start === "picture" ? to : from + span / 2;
    default: {
      const x = s.imports!.find((y) => y.key === step.key)!;
      if (x.state === "done") return to;
      return x.total > 0 ? from + span * clamp01(x.done / x.total) : from;
    }
  }
}

const mb = (bytes: number) => (bytes / 1e6).toFixed(1);

/** The lit row's words after its number: the step's detail. */
export function detailOf(s: InstallSnapshot): string {
  const steps = stepsOf(s);
  if (s.failed) return steps.find((x) => x.key === s.failed)?.name ?? "";
  const step = steps[stepOf(s)]!;
  switch (step.key) {
    case "read": {
      const r = s.read;
      if (!r || r.step !== "maps" || r.total === 0) return step.name;
      return `Reading map ${Math.min(r.done + 1, r.total)} of ${r.total}`;
    }
    case "download": {
      const d = s.download;
      if (d === "cached") return "From this browser's cache";
      return d && d.total > 0 ? `Loading ${mb(Math.min(d.done, d.total))} of ${mb(d.total)} MB` : step.name;
    }
    case "build": {
      const b = s.build;
      if (b === "cached") return "From this browser's cache";
      const n = b === "done" ? BUILD_STAGES.length : BUILD_STAGES.indexOf(b as BuildStage) + 1;
      return `Building: stage ${n} of ${BUILD_STAGES.length}`;
    }
    case "start":
      return step.name;
    default: {
      const x = s.imports!.find((y) => y.key === step.key)!;
      if (x.total === 0) return x.current ? `${step.name}: ${x.current}` : step.name;
      return `${step.name}: ${x.current || "map"} (${Math.min(x.done + 1, x.total)} of ${x.total})`;
    }
  }
}

/** Seconds as mm:ss. */
export function clockOf(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** One install's view over time: the bar held forward and each step's
 * clock. `view` is called with each new snapshot and the time (seconds);
 * `reset` starts again (B, or a new disc). */
export interface Install {
  view(s: InstallSnapshot, now: number): CdView;
  reset(): void;
}

export function createInstall(title: () => string): Install {
  let best = 0;
  /** When each step started and, once passed, ended, by key. */
  let started = new Map<string, number>();
  let ended = new Map<string, number>();
  let stoppedAt: number | null = null;
  return {
    view(s, now) {
      const steps = stepsOf(s);
      const at = stepOf(s);
      for (let i = 0; i <= at; i++) if (!started.has(steps[i]!.key)) started.set(steps[i]!.key, now);
      for (let i = 0; i < at; i++) if (!ended.has(steps[i]!.key)) ended.set(steps[i]!.key, now);
      if (s.failed) stoppedAt ??= now; else stoppedAt = null;
      const clock = stoppedAt ?? now;
      best = Math.max(best, shareOf(s));
      const lit = s.failed ? steps.findIndex((x) => x.key === s.failed) : at;
      const rows = steps.map((step, i) => {
        const from = started.get(step.key) ?? null, to = ended.get(step.key) ?? (i === lit ? clock : null);
        return {
          words: `${i + 1}. ${i === lit ? detailOf(s) : step.name}`,
          time: from !== null && to !== null ? clockOf(to - from) : "",
        };
      });
      const building = steps[at]!.key === "build" && s.build !== "cached" && !s.failed;
      const all = building ? [...rows, ...Array.from({ length: noteRow(s) - rows.length }, () => ({ words: "", time: "" })), ...BUILD_NOTE.map((words) => ({ words, time: "" }))] : rows;
      return { title: title(), count: countOf(s), rows: all, lit, p: best, time: `${Math.floor(best * 100)}%` };
    },
    reset() {
      best = 0;
      started = new Map();
      ended = new Map();
      stoppedAt = null;
    },
  };
}
