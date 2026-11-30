import { expect, test } from "bun:test";
import { BUILD_NOTE, clockOf, createInstall, detailOf, INSTALL_COUNT, INSTALL_STEPS, type InstallSnapshot, NOTE_ROW, NOTHING_YET, shareOf, stepOf } from "../../src/halo2/installState";

const at = (over: Partial<InstallSnapshot>): InstallSnapshot => ({ ...NOTHING_YET, ...over });
const maps = (done: number, total = 13) => ({ step: "maps" as const, done, total, current: "x.map" });

test("the steps span the bar end to end, in the owner's weights", () => {
  expect(INSTALL_STEPS.map((s) => [s.from, s.to])).toEqual([[0, 0.4], [0.4, 0.5], [0.5, 0.9], [0.9, 1]]);
  expect(INSTALL_STEPS.map((s) => s.name)).toEqual(["Reading the disc", "Downloading the game", "Building for this browser", "Starting Halo 2"]);
  expect(INSTALL_COUNT).toBe("4 Steps");
});

test("reading: the maps read share the first 40%", () => {
  expect(stepOf(NOTHING_YET)).toBe(0);
  expect(shareOf(NOTHING_YET)).toBe(0);
  expect(shareOf(at({ read: { step: "starting", done: 0, total: 0, current: "" } }))).toBe(0);
  expect(shareOf(at({ read: maps(5) }))).toBeCloseTo((0.4 * 5) / 13, 9);
  expect(detailOf(at({ read: maps(5) }))).toBe("Reading map 6 of 13");
  expect(detailOf(at({ read: maps(13) }))).toBe("Reading map 13 of 13");
  expect(detailOf(NOTHING_YET)).toBe("Reading the disc");
});

test("downloading: the bytes share 40-50%, a cache hit goes to 50%", () => {
  expect(stepOf(at({ opened: true }))).toBe(1);
  expect(shareOf(at({ opened: true }))).toBe(0.4);
  const half = at({ opened: true, download: { done: 18_600_000, total: 31_000_000 } });
  expect(shareOf(half)).toBeCloseTo(0.46, 9);
  expect(detailOf(half)).toBe("Downloading 18.6 of 31.0 MB");
  expect(shareOf(at({ opened: true, download: "cached" }))).toBe(0.5);
  expect(detailOf(at({ opened: true, download: "cached" }))).toBe("From this browser's cache");
});

test("building: a quarter of 50-90% per stage, a cache hit goes to 90%", () => {
  const b = (build: InstallSnapshot["build"]) => at({ opened: true, download: "cached", build });
  expect([b("analyse"), b("lift"), b("plan"), b("lower"), b("done")].map(shareOf).map((x) => Math.round(x * 100))).toEqual([50, 60, 70, 80, 90]);
  expect(detailOf(b("plan"))).toBe("Building: stage 3 of 4");
  expect(shareOf(b("cached"))).toBe(0.9);
  expect(detailOf(b("cached"))).toBe("From this browser's cache");
});

test("starting: the boot at 95%, the first picture at 100%", () => {
  const s = (start: InstallSnapshot["start"]) => at({ opened: true, download: "cached", build: "cached", start });
  expect(stepOf(s("boot"))).toBe(3);
  expect(shareOf(s("boot"))).toBeCloseTo(0.95, 9);
  expect(shareOf(s("picture"))).toBe(1);
  expect(detailOf(s("boot"))).toBe("Starting Halo 2");
});

test("the view: the lit row carries its detail, the rest their names, and the percentage", () => {
  const install = createInstall(() => "Halo 2");
  install.view(at({ read: maps(0) }), 0);
  const v = install.view(at({ opened: true, download: { done: 18_600_000, total: 31_000_000 } }), 21);
  expect(v.title).toBe("Halo 2");
  expect(v.count).toBe("4 Steps");
  expect(v.lit).toBe(1);
  expect(v.rows.map((r) => r.words)).toEqual(["1. Reading the disc", "2. Downloading 18.6 of 31.0 MB", "3. Building for this browser", "4. Starting Halo 2"]);
  expect(v.time).toBe("46%");
  expect(v.p).toBeCloseTo(0.46, 9);
});

test("each step's time: done steps their length, the lit one counting, the rest blank", () => {
  const install = createInstall(() => "Halo 2");
  install.view(at({ read: maps(0) }), 10);
  install.view(at({ opened: true }), 31);
  const v = install.view(at({ opened: true, download: { done: 1, total: 4 } }), 35);
  expect(v.rows.map((r) => r.time)).toEqual(["00:21", "00:04", "", ""]);
  expect(clockOf(125.9)).toBe("02:05");
});

test("the bar never goes back", () => {
  const install = createInstall(() => "Halo 2");
  expect(install.view(at({ opened: true, download: "cached", build: "cached" }), 0).p).toBe(0.9);
  // A step reported again from earlier (the lift's cache missed after all).
  const v = install.view(at({ opened: true, download: "cached", build: "analyse" }), 1);
  expect(v.p).toBe(0.9);
  expect(v.time).toBe("90%");
  install.reset();
  expect(install.view(NOTHING_YET, 2).p).toBe(0);
});

test("while the build runs, a row under the steps says its time depends on the computer", () => {
  const install = createInstall(() => "Halo 2");
  const v = install.view(at({ opened: true, download: "cached", build: "lift" }), 0);
  expect(v.rows.slice(NOTE_ROW).map((r) => r.words)).toEqual([...BUILD_NOTE]);
  expect(v.rows[NOTE_ROW - 1]!.words).toBe("");
  expect(install.view(at({ opened: true, download: "cached", build: "cached" }), 1).rows.length).toBe(4);
});

test("a failed step stays lit, its clock stopped", () => {
  const install = createInstall(() => "Halo 2");
  install.view(at({ opened: true }), 0);
  install.view(at({ opened: true, download: "cached", build: "lift" }), 5);
  const v = install.view(at({ opened: true, download: "cached", build: "lift", failed: "build" }), 9);
  expect(v.lit).toBe(2);
  expect(v.rows[2]!.words).toBe("3. Building for this browser");
  expect(install.view(at({ opened: true, download: "cached", build: "lift", failed: "build" }), 30).rows[2]!.time).toBe("00:04");
});
