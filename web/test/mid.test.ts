// Players at 30 Hz: the sample a frame carries from the tick before it.
import { describe, expect, test } from "bun:test";
import type { Frame, FramePlayer } from "../src/api/types";
import { sampleFrames } from "../src/state/frames";

const fp = (over: Partial<FramePlayer>): FramePlayer => ({ index: 0, alive: true, pos: [0, 0, 0], yaw: 0, ...over });
const frame = (tick: number, p: Partial<FramePlayer>, extra: Partial<Frame> = {}): Frame => ({ game_id: "g", tick, players: [fp(p)], ...extra });

/** A player who starts from rest at tick 11, between two frames: nothing the
 *  frames at 10 and 12 say places the start. */
const start = [
  frame(10, { pos: [0, 0, 0], vel: [0, 0, 0], aim: [1, 0, 0] }),
  frame(12, { pos: [0.3, 0, 0], vel: [9, 0, 0], yaw: 0.4, aim: [0, 1, 0], mid: { pos: [0, 0, 0], yaw: 0.4, aim: [0, 0, 1] } }),
];

describe("players between frames", () => {
  test("they are where the game had them on the tick between", () => {
    const at = (tick: number) => sampleFrames(start, tick)[0]!;
    expect([at(11).x, at(11).yaw]).toEqual([0, 0.4]);
    expect(at(11).aim).toEqual([0, 0, 1]);
    expect(at(10).x).toBe(0);
    expect(at(12).x).toBeCloseTo(0.3, 12);
    // Without it the player had moved by then.
    const bare = start.map(f => ({ ...f, players: f.players.map(({ mid: _, ...p }) => p) }));
    expect(sampleFrames(bare, 11)[0]!.x).toBeGreaterThan(0.05);
    // The turn happens in the first half and is over by the second.
    expect(at(10.5).yaw).toBeCloseTo(0.2, 12);
    expect(at(11.5).yaw).toBeCloseTo(0.4, 12);
  });

  test("the path through it has no corner", () => {
    const near = (tick: number) => sampleFrames(start, tick)[0]!.vel![0];
    expect(near(11 - 1e-6)).toBeCloseTo(near(11 + 1e-6), 3);
    expect(near(11)).toBeCloseTo(4.5, 9);
  });

  test("it is left alone in a vehicle, across a cut, and when it is not one", () => {
    const x = (b: Partial<FramePlayer>, extra: Partial<Frame> = {}, a: Partial<FramePlayer> = {}) =>
      sampleFrames([frame(10, a), frame(12, { pos: [2, 0, 0], mid: { pos: [5, 0, 0], yaw: 0 }, ...b }, extra)], 11)[0]!.x;
    expect(x({})).toBe(5);
    expect(x({ vehicle: "v" }, {}, { vehicle: "v" })).toBe(1);
    expect(x({}, { cut: 3 })).toBe(0);
    expect(x({ mid: { pos: [NaN, 0, 0], yaw: 0 } })).toBe(1);
    // Frames a second apart: it is the last tick's, not the middle's.
    const far = sampleFrames([frame(0, {}), frame(30, { pos: [2, 0, 0], mid: { pos: [1.9, 0, 0], yaw: 0 } })], 29)[0]!;
    expect(far.x).toBeCloseTo(1.9, 12);
  });
});
