import { describe, expect, test } from "bun:test";
import { MAX_STEPS, PRESENTED, runFrame, type FrameRuntime } from "../../src/halo2/workerPace";

/** Kernel ticks a second, and a 30 Hz tick's half: the runtime's steps end at
 * a present or a 60 Hz deadline, so a 30 Hz game takes two a tick. */
const SECOND = 1e7;
const HALF_TICK = SECOND / 60;
const DEADLINE = 1;
const ENDED = 3;

/** A runtime on a fake wall clock: due while logical time is not ahead of
 * wall time (the pacer's rule, with no lag limit), each step half a tick,
 * every other one presenting; it counts steps and frames drawn between. */
function game(wall: { ms: number }, opts: { endAfter?: number } = {}) {
  const g = { ticks: 0, steps: 0, presents: 0, draws: 0 };
  const rt: FrameRuntime = {
    due: () => g.ticks <= wall.ms * 1e4,
    ticks: () => g.ticks,
    step: () => {
      g.steps++;
      g.ticks += HALF_TICK;
      if (opts.endAfter !== undefined && g.steps >= opts.endAfter) return ENDED;
      if (g.steps % 2 === 0) {
        g.presents++;
        return PRESENTED;
      }
      return DEADLINE;
    },
    draw: () => {
      g.draws++;
      return true;
    },
  };
  return { g, rt };
}

const runnable = (code: number) => code <= 2;

/** `seconds` of animation frames at `hz` (a fake rAF). */
function display(hz: number, seconds: number, rt: FrameRuntime, wall: { ms: number }) {
  for (let i = 0; i < hz * seconds; i++) {
    wall.ms += 1000 / hz;
    runFrame(rt, runnable);
  }
}

describe("workerPace", () => {
  for (const hz of [60, 120, 144]) {
    test(`a ${hz} Hz display runs the game at 30 presents a second and draws between`, () => {
      const wall = { ms: 0 };
      const { g, rt } = game(wall);
      display(hz, 2, rt, wall);
      expect(g.ticks / SECOND).toBeCloseTo(2, 1);
      expect(Math.abs(g.presents - 60)).toBeLessThanOrEqual(1);
      // Every frame shows something: the game's frame or one between.
      expect(Math.abs(g.presents + g.draws - hz * 2)).toBeLessThanOrEqual(2);
    });
  }

  test("a frame after a stall catches up at most two ticks", () => {
    const wall = { ms: 0 };
    const { g, rt } = game(wall);
    wall.ms = 1000;
    const f = runFrame(rt, runnable);
    expect(f.capped).toBe(true);
    expect(f.steps).toBe(4);
    expect(g.ticks).toBe(4 * HALF_TICK);
  });

  test("steps that don't move logical time stop at the step cap", () => {
    const rt: FrameRuntime = { due: () => true, ticks: () => 0, step: () => 2 };
    const f = runFrame(rt, runnable);
    expect(f).toEqual({ steps: MAX_STEPS, code: 2, presented: false, drawn: false, capped: true });
  });

  test("a step that ends the machine ends the frame, with no draw", () => {
    const wall = { ms: 1000 };
    const { g, rt } = game(wall, { endAfter: 1 });
    const f = runFrame(rt, runnable);
    expect(f).toEqual({ steps: 1, code: ENDED, presented: false, drawn: false, capped: false });
    expect(g.draws).toBe(0);
  });

  test("a frame with nothing due only draws", () => {
    const wall = { ms: 0 };
    const { g, rt } = game(wall);
    g.ticks = 1e6;
    expect(runFrame(rt, runnable)).toEqual({ steps: 0, code: null, presented: false, drawn: true, capped: false });
  });
});
