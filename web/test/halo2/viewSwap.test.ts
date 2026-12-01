// Switching where the game's picture is (docs/apps/h2-web/web-room-tv.md,
// "Switching views"): what the game draws and sends in each view, the
// room's cover, the tube's crop, and the swap that waits for the next
// view's first frame.

import { describe, expect, test } from "bun:test";
import { Cover, TUBE_PIXELS, WARM_CAP, drawsSmall, feeding, roomCovered, tubeCrop, whenReady, type Shown, type Warming } from "../../src/halo2/viewSwap";

describe("what the game draws and sends", () => {
  test("in the window: the window's size, no copies for the tube", () => {
    expect(drawsSmall("full", null)).toBe(false);
    expect(feeding("full", null)).toBe(false);
    expect(drawsSmall("glass", null)).toBe(false);
    expect(feeding("glass", null)).toBe(false);
  });

  test("on the tube, from the TV or the couch: the tube's size, copies on", () => {
    for (const s of ["tv", "couch"] as const) {
      expect(drawsSmall(s, null)).toBe(true);
      expect(feeding(s, null)).toBe(true);
    }
  });

  test("leaving the window: the copies come on before the size changes or the canvas goes", () => {
    expect(feeding("full", "tube")).toBe(true);
    expect(drawsSmall("full", "tube")).toBe(false);
  });

  test("gliding into the glass: the tube's size until the glass covers, then the window's, copies on throughout", () => {
    expect(drawsSmall("glide", null)).toBe(true);
    expect(feeding("glide", null)).toBe(true);
    expect(drawsSmall("glide", "full")).toBe(false);
    expect(feeding("glide", "full")).toBe(true);
  });

  test("no game: nothing sent", () => {
    expect(feeding("off", null)).toBe(false);
  });
});

describe("the room's cover", () => {
  test("covered only while the game fills the window or the report is up", () => {
    const all: Shown[] = ["off", "glass", "full", "tv", "couch", "glide"];
    expect(all.filter((s) => roomCovered(s, false))).toEqual(["full"]);
    for (const s of all) expect(roomCovered(s, true)).toBe(true);
  });

  test("covering stops the loop; uncovering draws one frame at once; the same state again does nothing", () => {
    const calls: string[] = [];
    const cover = new Cover({ stop: () => calls.push("stop"), drawNow: () => calls.push("draw") });
    cover.set(false);
    expect(calls).toEqual([]);
    cover.set(true);
    cover.set(true);
    expect(calls).toEqual(["stop"]);
    expect(cover.covered).toBe(true);
    cover.set(false);
    cover.set(false);
    expect(calls).toEqual(["stop", "draw"]);
    expect(cover.covered).toBe(false);
  });
});

describe("the tube's crop", () => {
  test("a wide window: the middle at 4:3, full height", () => {
    expect(tubeCrop(2978, 1940)).toEqual({ sx: 195, sy: 0, sw: 2587, sh: 1940 });
  });

  test("a tall window: the middle at 4:3, full width", () => {
    expect(tubeCrop(800, 1200)).toEqual({ sx: 0, sy: 300, sw: 800, sh: 600 });
  });

  test("the tube's own size: the whole canvas", () => {
    expect(tubeCrop(TUBE_PIXELS.width, TUBE_PIXELS.height)).toEqual({ sx: 0, sy: 0, sw: 640, sh: 480 });
  });
});

describe("the swap", () => {
  /** A clock whose timers run when `run` says. */
  function clock() {
    const due: { at: number; f: () => void }[] = [];
    return { later: (seconds: number, f: () => void) => { due.push({ at: seconds, f }); }, run: () => { for (const d of due.splice(0)) d.f(); }, due };
  }

  test("swaps on the first frame of the next view, once", () => {
    const c = clock();
    let swaps = 0;
    const w = whenReady({ cap: WARM_CAP, later: c.later, still: () => true, then: () => swaps++ });
    expect(swaps).toBe(0);
    w.ready();
    w.ready();
    c.run();
    expect(swaps).toBe(1);
  });

  test("swaps after the cap without a frame", () => {
    const c = clock();
    let swaps = 0;
    whenReady({ cap: WARM_CAP, later: c.later, still: () => true, then: () => swaps++ });
    expect(c.due[0]!.at).toBe(WARM_CAP);
    c.run();
    expect(swaps).toBe(1);
  });

  test("a switch since cancels it", () => {
    const c = clock();
    let turn = 1, swaps = 0;
    const mine = turn;
    const w = whenReady({ cap: WARM_CAP, later: c.later, still: () => turn === mine, then: () => swaps++ });
    turn++;
    w.ready();
    c.run();
    expect(swaps).toBe(0);
  });

  test("the warm-up states the swaps pass through keep the copies on until the tube shows", () => {
    // game -> tv: full (no copies) -> full+tube (copies, window size) -> tv (copies, tube size)
    const out: [Shown, Warming][] = [["full", null], ["full", "tube"], ["tv", null]];
    expect(out.map(([s, w]) => [feeding(s, w), drawsSmall(s, w)])).toEqual([[false, false], [true, false], [true, true]]);
    // tv -> game: tv -> glide -> glide+full (window size, copies on) -> full (no copies)
    const into: [Shown, Warming][] = [["tv", null], ["glide", null], ["glide", "full"], ["full", null]];
    expect(into.map(([s, w]) => [feeding(s, w), drawsSmall(s, w)])).toEqual([[true, true], [true, true], [true, false], [false, false]]);
  });
});
