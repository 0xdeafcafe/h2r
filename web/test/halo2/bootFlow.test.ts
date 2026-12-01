import { describe, expect, test } from "bun:test";
import { failureHead, failureLeaves, introWanted, launches, stageOf } from "../../src/halo2/bootFlow";
import { broke, lastFailure, started, type Marked } from "../../src/halo2/bootMark";

const iso: Marked = { kind: "iso", name: "halo2.iso", size: 100, modified: 5 };
const id = { kind: "iso" as const, name: "halo2.iso", size: 100, modified: 5 };
const go = { opened: true, cdSeen: true, failed: false, retry: false };

describe("the launch waits for the runtime to take the boot", () => {
  test("the compiled module is `boot`; h2rt_init returning 0 is `run`", () => {
    expect(stageOf("Compiled the lifted module (31.0 MB) in 2.1 s")).toBe("boot");
    expect(stageOf("Booted the machine in 0.2 s; stepping once per frame")).toBe("run");
  });

  test("no launch (launcher's black, intro) before the runtime takes the boot", () => {
    for (const stage of [null, "fetch", "lift", "boot"] as const) expect(launches({ ...go, stage })).toBe(false);
    expect(launches({ ...go, stage: "run" })).toBe(true);
    expect(launches({ ...go, stage: "picture" })).toBe(true);
  });

  test("a refused boot never launches: the failure shows on the CD player", () => {
    expect(launches({ ...go, stage: "boot", failed: true })).toBe(false);
  });

  test("a failure before the picture (a trap on step 0) ends the launch", () => {
    expect(launches({ ...go, stage: "run", failed: true })).toBe(false);
    // After the picture the game is up: the launch stands.
    expect(launches({ ...go, stage: "picture", failed: true })).toBe(true);
  });

  test("the CD player is seen first", () => {
    expect(launches({ ...go, cdSeen: false, stage: "run" })).toBe(false);
    expect(launches({ ...go, opened: false, stage: "run" })).toBe(false);
  });
});

describe("a disc whose last boot broke, tried again", () => {
  // Home.tsx `take`: a retry is the remembered disc with a failure before its boot starts.
  const retryOf = (r: Marked | null) => !!lastFailure(r);

  test("a disc that broke, or never finished, is a retry; a clean one is not", () => {
    expect(retryOf(broke(iso, id, "The runtime refused the boot: bad xbe", 1))).toBe(true);
    expect(retryOf(started(iso, id, 1))).toBe(true);
    expect(retryOf(iso)).toBe(false);
  });

  test("no intro movie on a retry", () => {
    const want = { room: true, reducedMotion: false, hasIntro: true };
    expect(introWanted({ ...want, retry: false })).toBe(true);
    expect(introWanted({ ...want, retry: true })).toBe(false);
    expect(introWanted({ ...want, retry: false, reducedMotion: true })).toBe(false);
    expect(introWanted({ ...want, retry: false, hasIntro: false })).toBe(false);
    expect(introWanted({ ...want, retry: false, room: false })).toBe(false);
  });

  test("no launcher's black on a retry: the CD player stays until the game's picture", () => {
    const retry = { ...go, retry: true };
    expect(launches({ ...retry, stage: "boot" })).toBe(false);
    expect(launches({ ...retry, stage: "run" })).toBe(false);
    expect(launches({ ...retry, stage: "picture" })).toBe(true);
  });
});

describe("leaving a failure", () => {
  test("with its message gone, a failure is left by OK, B, Escape, a click or a tap", () => {
    expect(failureLeaves({ failed: true, asking: false, inRoom: false })).toBe(true);
  });

  test("not while its message is on the TV, not without one, not from the room", () => {
    expect(failureLeaves({ failed: true, asking: true, inRoom: false })).toBe(false);
    expect(failureLeaves({ failed: false, asking: false, inRoom: false })).toBe(false);
    expect(failureLeaves({ failed: true, asking: false, inRoom: true })).toBe(false);
  });
});

describe("a failure's first line", () => {
  test("a failed read or build speaks of the disc or the build", () => {
    expect(failureHead("read", false)).toBe("Halo 2 can't start from this disc.");
    expect(failureHead("download", false)).toBe("Halo 2 couldn't be built for this browser.");
    expect(failureHead("build", false)).toBe("Halo 2 couldn't be built for this browser.");
  });

  test("a refused boot fails to start; a trap after the picture stops", () => {
    expect(failureHead("start", false)).toBe("Halo 2 failed to start.");
    expect(failureHead("start", true)).toBe("Halo 2 stopped.");
  });
});
