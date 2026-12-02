// How the game worker's frames went, for a dev's console: wall time against
// logical time, presents and drawn frames a second, late animation frames,
// and where the step's host time went (docs/runtime/web-runtime/web-runtime.md,
// "Pacing"). A dev page logs a line every few seconds (`pace: …`); the
// calls into the runtime are also `performance.measure` spans there, which
// a Chrome trace shows.

/** Every how many ms of wall time a line is due. */
export const STATS_EVERY_MS = 5000;

/** The runtime's step phases (`h2rt_phase_ns`, `machine::Phases::get`). */
export const PHASES = ["queued", "slices", "present", "between"] as const;

/** The runner's counts (`h2rt_trip_stats`, `runtime::trips::NAMES`): the
 * trips by why control came back to the runner, then transfers made in
 * place, host calls in place, slice ends, transfer-limit yields and the
 * callouts the runner routed in place. */
export const TRIPS = [
  "start",
  "interrupt",
  "after-host",
  "call-gen",
  "call-host",
  "jump-gen",
  "jump-host",
  "resume",
  "return",
  "other",
  "direct",
  "thunk",
  "preempt",
  "limit",
  "callout",
] as const;
/** How many of `TRIPS` are trips through the runner. */
const TRIP_KINDS = 10;

/** A frame is late when it came this many times the shortest interval after the last. */
const LATE = 1.5;

export interface Totals {
  /** Logical time in kernel ticks (100 ns), `h2rt_ticks`. */
  ticks: number;
  /** Presents so far, `h2rt_frames`. */
  frames: number;
  /** Each phase's host nanoseconds so far, in `PHASES` order. */
  phases: number[];
  /** The disc reader so far: reads asked of the runtime's block cache and
   * their bytes (`h2rt_disc_stats` 0 and 1), then the page's `read_at`
   * calls, their bytes and the ms they took (counted by the worker). */
  disc?: number[];
  /** The runner's counts so far, `TRIPS` order (`h2rt_trip_stats`). */
  trips?: number[];
}

export class StepStats {
  private since: number | null = null;
  private last: number | null = null;
  private shortest = Infinity;
  private base: Totals | null = null;
  private n = { frames: 0, late: 0, steps: 0, draws: 0, capped: 0 };
  private ms = { step: 0, service: 0, draw: 0 };

  /** An animation frame at `t` (ms). */
  frame(t: number): void {
    if (this.last !== null) {
      const gap = t - this.last;
      if (gap > 0) this.shortest = Math.min(this.shortest, gap);
      if (gap > this.shortest * LATE) this.n.late++;
    }
    this.last = t;
    this.n.frames++;
  }

  step(ms: number, serviceMs: number): void {
    this.n.steps++;
    this.ms.step += ms;
    this.ms.service += serviceMs;
  }

  draw(drawn: boolean, ms: number): void {
    if (drawn) this.n.draws++;
    this.ms.draw += ms;
  }

  /** A frame left a step due after the most it may run. */
  capped(): void {
    this.n.capped++;
  }

  /** A line when `STATS_EVERY_MS` has passed since the last (or the start), else null. */
  take(now: number, totals: Totals): string | null {
    if (this.since === null || this.base === null) {
      this.since = now;
      this.base = totals;
      return null;
    }
    const wall = now - this.since;
    if (wall < STATS_EVERY_MS) return null;
    const logical = (totals.ticks - this.base.ticks) / 1e4;
    const per = (count: number) => ((count * 1000) / wall).toFixed(1);
    const frames = this.n.frames || 1;
    const phases = PHASES.map((name, i) => `${name} ${((totals.phases[i]! - this.base!.phases[i]!) / 1e6 / frames).toFixed(2)}`).join(", ");
    const line =
      `pace: ${(wall / 1000).toFixed(1)} s wall, ${(logical / 1000).toFixed(1)} s logical (${(logical / wall).toFixed(2)}x); ` +
      `${per(totals.frames - this.base.frames)} presents/s, ${per(this.n.draws)} between/s, ${per(this.n.frames)} frames/s, ` +
      `${this.n.late} late, ${this.n.capped} capped, ${per(this.n.steps)} steps/s; ` +
      `ms a frame: step ${(this.ms.step / frames).toFixed(2)} (${phases}), service ${(this.ms.service / frames).toFixed(2)}, draw ${(this.ms.draw / frames).toFixed(2)}` +
      discLine(totals.disc, this.base.disc, wall) +
      tripLine(totals.trips, this.base.trips, wall);
    this.since = now;
    this.base = totals;
    this.n = { frames: 0, late: 0, steps: 0, draws: 0, capped: 0 };
    this.ms = { step: 0, service: 0, draw: 0 };
    return line;
  }
}

/** The disc's part of a line: reads asked a second, the page's reads a
 * second, their KiB a second and their ms a second; empty without counts. */
function discLine(now: number[] | undefined, base: number[] | undefined, wall: number): string {
  if (!now || !base) return "";
  const per = (i: number) => ((now[i]! - base[i]!) * 1000) / wall;
  return `; disc: ${per(0).toFixed(1)} reads/s asked, ${per(2).toFixed(1)} page reads/s (${(per(3) / 1024).toFixed(0)} KiB/s, ${per(4).toFixed(1)} ms/s)`;
}

/** The runner's part of a line: its trips a second, by kind (the busiest
 * first, none left out), then transfers made in place, host calls in place
 * and slice ends a second; empty without counts. */
export function tripLine(now: number[] | undefined, base: number[] | undefined, wall: number): string {
  if (!now || !base) return "";
  const per = (i: number) => ((now[i]! - base[i]!) * 1000) / wall;
  const kinds = TRIPS.slice(0, TRIP_KINDS)
    .map((name, i) => [name, per(i)] as const)
    .filter(([, n]) => n > 0)
    .sort((a, b) => b[1] - a[1]);
  const total = kinds.reduce((sum, [, n]) => sum + n, 0);
  const by = kinds.map(([name, n]) => `${name} ${n.toFixed(0)}`).join(", ");
  const at = (name: (typeof TRIPS)[number]) => per(TRIPS.indexOf(name)).toFixed(0);
  return `; trips: ${total.toFixed(0)}/s (${by}), in place ${at("direct")}/s, host in place ${at("thunk")}/s, callouts in place ${at("callout")}/s, slice ends ${at("preempt")}/s`;
}

/** `f` as a `performance.measure` span named `name` when `on`, for a trace. */
export function measured<T>(on: boolean, name: string, f: () => T): T {
  if (!on) return f();
  const start = performance.now();
  try {
    return f();
  } finally {
    performance.measure(name, { start, end: performance.now() });
  }
}
