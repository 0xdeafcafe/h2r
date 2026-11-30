import { expect, test } from "bun:test";
import { STAGES, bootSources, percent, problemLines, stageState, summaryRows, type BootProgress, type BootSummary } from "../../src/halo2/boot";
import type { DiscReport, MapReport } from "../../src/halo2/report";

const map = (name: string): MapReport => ({ path: `/maps/${name}`, bytes: 1, name, kind: "", scenario: "", tags: 1, groups: [] });
const disc = (source: "iso" | "folder", names: string[]): DiscReport => ({ source, partition_offset: 0, files: 0, xbe: null, maps: names.map(map), problems: [] });
const font = { name: "CONDUIT-13" } as File;

test("a disc image's boot reads every map and its fonts inside the image", () => {
  const s = bootSources({ report: disc("iso", ["mainmenu.map", "shared.map", "single_player_shared.map"]), where: (m) => ({ handle: 4, inside: m.path }), fontFiles: [] });
  expect(s.mainmenu).toEqual({ handle: 4, inside: "/maps/mainmenu.map" });
  expect(s.shared).toEqual({ handle: 4, inside: "/maps/shared.map" });
  expect(s.single_player_shared).toEqual({ handle: 4, inside: "/maps/single_player_shared.map" });
  expect(s.fontsIn).toBe(4);
  expect(s.fonts).toEqual([]);
});

test("a folder with only the main menu boots, its fonts as files", () => {
  const handles = new Map([["/maps/mainmenu.map", 7]]);
  const s = bootSources({ report: disc("folder", ["mainmenu.map"]), where: (m) => ({ handle: handles.get(m.path)! }), fontFiles: [font] });
  expect(s.mainmenu).toEqual({ handle: 7 });
  expect(s.shared).toBeUndefined();
  expect(s.single_player_shared).toBeUndefined();
  expect(s.fontsIn).toBeUndefined();
  expect(s.fonts).toEqual([font]);
});

test("no main menu, no boot", () => {
  expect(() => bootSources({ report: disc("folder", ["shared.map"]), where: () => ({ handle: 1 }), fontFiles: [] })).toThrow("mainmenu.map");
});

const at = (index: number, done: number, total: number, finished = false): BootProgress => ({
  stage: STAGES[index]?.id ?? "done",
  index,
  done,
  total,
  detail: "",
  finished,
});

test("stages before the running one are done, after it waiting", () => {
  const p = at(3, 1, 2);
  expect(STAGES.map((_, i) => stageState(p, i))).toEqual(["done", "done", "done", "running", "waiting", "waiting", "waiting"]);
  expect(stageState(at(3, 2, 2), 3)).toBe("done");
  expect(stageState(null, 0)).toBe("waiting");
  expect(STAGES.every((_, i) => stageState(at(STAGES.length, 0, 0, true), i) === "done")).toBe(true);
});

test("the percentage counts each stage as an equal share", () => {
  expect(percent(null)).toBe(0);
  expect(percent(at(0, 0, 4))).toBe(0);
  expect(percent(at(0, 4, 4))).toBe(Math.round(100 / STAGES.length));
  expect(percent(at(6, 1, 2))).toBe(Math.round((6.5 / STAGES.length) * 100));
  expect(percent(at(7, 0, 0, true))).toBe(100);
});

const summary: BootSummary = {
  maps: [{ name: "mainmenu.map", present: true, tags: 1200, bytes: 1 }, { name: "shared.map", present: false, tags: 0, bytes: 0 }],
  fonts: 9, glyphs: 4000, font_tables: 1, tags_indexed: 1200, tags_resolved: 300, scenario: "scenarios\\ui\\mainmenu\\mainmenu",
  bsps: 1, sections: 40, failed_sections: 0, vertices: 50000, triangles: 30000, instances: 12, lightmaps: 1, lightmap_buckets: 3,
  shaders: 20, bitmaps: 250, bitmaps_decoded: 249, bitmaps_failed: 1, images: 260, texel_bytes: 2_000_000, bytes_read: 90_000_000,
  problems: ["x: unsupported"], more_problems: 2,
};

test("the summary names what was loaded", () => {
  const rows = new Map(summaryRows(summary));
  expect(rows.get("Maps")).toBe("mainmenu.map · 1,200 tags");
  expect(rows.get("Level geometry")).toBe("1 BSP · 40 sections · 50,000 vertices · 30,000 triangles");
  expect(rows.get("Bitmaps")).toBe("249 of 250 · 260 images · 2.0 MB decoded");
  expect(rows.get("Read from the disc")).toBe("90 MB");
  expect(problemLines(summary)).toEqual(["x: unsupported", "and 2 more"]);
});
