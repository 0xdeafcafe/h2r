// The install as the Audio CD player shows it
// (docs/apps/h2-web/web-room-install.md): the four steps as its tracks, the one under way lit with
// its detail, each step's time, one forward-only bar on the knob and as a
// percentage. Pure: the page hands it where the install has got to (a
// snapshot of its signals) and the clock, and it gives back the view
// (xdash/cdPlayer.ts `CdView`). The words and the weights are the owner's
// (boot-design-2, owner's answers 6 and 7).

import type { CdView } from "../xdash/cdPlayer";
import type { Progress } from "./disc";

/** The steps in order: their row's name, and the share of the bar each
 * spans, `from` to `to` [the owner's weights, to be re-weighted from
 * timings]. */
export const INSTALL_STEPS = [
  { key: "read", name: "Reading the disc", from: 0, to: 0.4 },
  { key: "download", name: "Loading the recompiler", from: 0.4, to: 0.5 },
  { key: "build", name: "Building for this browser", from: 0.5, to: 0.9 },
  { key: "start", name: "Starting Halo 2", from: 0.9, to: 1 },
] as const;

export type InstallStepKey = (typeof INSTALL_STEPS)[number]["key"];

/** The build's stages, in the order the lift runs them. The bar steps a
 * quarter of the build's share as each starts. */
export const BUILD_STAGES = ["analyse", "lift", "plan", "lower"] as const;
export type BuildStage = (typeof BUILD_STAGES)[number];

/** What the count says (retail: "n Tracks"). */
export const INSTALL_COUNT = `${INSTALL_STEPS.length} Steps`;

/** The lines under the steps while the build runs [the owner's words], two
 * rows a sentence, as one is too narrow for them: the build's time, and
 * that the browser keeps the build, so the next boot skips it. */
export const BUILD_NOTE = ["How long this takes", "depends on your computer", "The next boot is", "much quicker"] as const;

/** The row the note starts on: under the steps, a row left clear [by-eye]. */
export const NOTE_ROW = INSTALL_STEPS.length + 1;

/** Where the install has got to: the read's progress and whether the disc
 * is open; the download's bytes, or that the browser had it; the build's
 * stage under way (`done` once lowered), or that the browser had it; the
 * start's stage; the step that failed, if one did. */
export interface InstallSnapshot {
  read: Progress | null;
  opened: boolean;
  download: { done: number; total: number } | "cached" | null;
  build: BuildStage | "done" | "cached" | null;
  start: "boot" | "picture" | null;
  failed: InstallStepKey | null;
}

export const NOTHING_YET: InstallSnapshot = { read: null, opened: false, download: null, build: null, start: null, failed: null };

/** The step under way (its index in INSTALL_STEPS). */
export function stepOf(s: InstallSnapshot): number {
  if (s.start) return 3;
  if (s.build) return 2;
  if (s.download || s.opened) return 1;
  return 0;
}

const clamp01 = (x: number) => Math.min(1, Math.max(0, Number.isFinite(x) ? x : 0));

/** The bar's place for a snapshot, 0 to 1, before it is held forward. */
export function shareOf(s: InstallSnapshot): number {
  const at = stepOf(s);
  const { from, to } = INSTALL_STEPS[at]!;
  const span = to - from;
  switch (at) {
    case 0: {
      const r = s.read;
      return r && r.step === "maps" && r.total > 0 ? from + span * clamp01(r.done / r.total) : from;
    }
    case 1: {
      const d = s.download;
      if (d === "cached") return to;
      return d && d.total > 0 ? from + span * clamp01(d.done / d.total) : from;
    }
    case 2: {
      const b = s.build;
      if (b === "cached" || b === "done") return to;
      return from + (span * BUILD_STAGES.indexOf(b as BuildStage)) / BUILD_STAGES.length;
    }
    default:
      return s.start === "picture" ? to : from + span / 2;
  }
}

const mb = (bytes: number) => (bytes / 1e6).toFixed(1);

/** The lit row's words after its number: the step's detail. */
export function detailOf(s: InstallSnapshot): string {
  const at = stepOf(s);
  const name = INSTALL_STEPS[at]!.name;
  if (s.failed) return INSTALL_STEPS.find((x) => x.key === s.failed)!.name;
  switch (at) {
    case 0: {
      const r = s.read;
      if (!r || r.step !== "maps" || r.total === 0) return name;
      return `Reading map ${Math.min(r.done + 1, r.total)} of ${r.total}`;
    }
    case 1: {
      const d = s.download;
      if (d === "cached") return "From this browser's cache";
      return d && d.total > 0 ? `Loading ${mb(Math.min(d.done, d.total))} of ${mb(d.total)} MB` : name;
    }
    case 2: {
      const b = s.build;
      if (b === "cached") return "From this browser's cache";
      const n = b === "done" ? BUILD_STAGES.length : BUILD_STAGES.indexOf(b as BuildStage) + 1;
      return `Building: stage ${n} of ${BUILD_STAGES.length}`;
    }
    default:
      return name;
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
  /** When each step started and, once passed, ended. */
  let started: (number | null)[] = INSTALL_STEPS.map(() => null);
  let ended: (number | null)[] = INSTALL_STEPS.map(() => null);
  let stoppedAt: number | null = null;
  return {
    view(s, now) {
      const at = stepOf(s);
      for (let i = 0; i <= at; i++) started[i] ??= now;
      for (let i = 0; i < at; i++) ended[i] ??= now;
      if (s.failed) stoppedAt ??= now; else stoppedAt = null;
      const clock = stoppedAt ?? now;
      best = Math.max(best, shareOf(s));
      const lit = s.failed ? INSTALL_STEPS.findIndex((x) => x.key === s.failed) : at;
      const rows = INSTALL_STEPS.map((step, i) => {
        const from = started[i] ?? null, to = ended[i] ?? (i === lit ? clock : null);
        return {
          words: `${i + 1}. ${i === lit ? detailOf(s) : step.name}`,
          time: from !== null && to !== null ? clockOf(to - from) : "",
        };
      });
      const building = at === 2 && s.build !== "cached" && !s.failed;
      const all = building ? [...rows, ...Array.from({ length: NOTE_ROW - rows.length }, () => ({ words: "", time: "" })), ...BUILD_NOTE.map((words) => ({ words, time: "" }))] : rows;
      return { title: title(), count: INSTALL_COUNT, rows: all, lit, p: best, time: `${Math.floor(best * 100)}%` };
    },
    reset() {
      best = 0;
      started = INSTALL_STEPS.map(() => null);
      ended = INSTALL_STEPS.map(() => null);
      stoppedAt = null;
    },
  };
}
