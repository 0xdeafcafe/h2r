import { expect, test } from "bun:test";
import { devicePixels, hasWebGpu, sceneSources, statsLine, type SceneStats } from "../../src/halo2/sceneFiles";
import type { DiscReport, MapReport } from "../../src/halo2/report";

const map = (name: string): MapReport => ({ path: `/maps/${name}`, bytes: 1, name, kind: "", scenario: "", tags: 1, groups: [] });
const disc = (source: "iso" | "folder", names: string[]): DiscReport => ({ source, partition_offset: 0, files: 0, xbe: null, maps: names.map(map), problems: [] });
const file = (name: string) => ({ name }) as File;

test("a disc image is one file, every map inside it", () => {
  const image = file("halo2.iso");
  const s = sceneSources({
    report: disc("iso", ["mainmenu.map", "shared.map", "single_player_shared.map"]),
    where: (m) => ({ handle: 4, inside: m.path }),
    fontFiles: [],
    file: (h) => (h === 4 ? image : undefined),
  });
  expect(s.files).toEqual([image]);
  expect(s.spec).toEqual({
    mainmenu: { handle: 1, inside: "/maps/mainmenu.map" },
    shared: { handle: 1, inside: "/maps/shared.map" },
    single_player_shared: { handle: 1, inside: "/maps/single_player_shared.map" },
  });
});

test("a folder's maps are a file each, numbered from 1", () => {
  const files = new Map([[7, file("mainmenu.map")], [9, file("shared.map")]]);
  const handles = new Map([["/maps/mainmenu.map", 7], ["/maps/shared.map", 9]]);
  const s = sceneSources({
    report: disc("folder", ["mainmenu.map", "shared.map"]),
    where: (m) => ({ handle: handles.get(m.path)! }),
    fontFiles: [],
    file: (h) => files.get(h),
  });
  expect(s.files.map((f) => f.name)).toEqual(["mainmenu.map", "shared.map"]);
  expect(s.spec).toEqual({ mainmenu: { handle: 1, inside: null }, shared: { handle: 2, inside: null }, single_player_shared: null });
});

test("the main menu's file is needed; a shared map's is not", () => {
  const where = (m: MapReport) => ({ handle: m.name === "mainmenu.map" ? 1 : 2 });
  const report = disc("folder", ["mainmenu.map", "shared.map"]);
  expect(() => sceneSources({ report, where, fontFiles: [], file: () => undefined })).toThrow("main menu");
  const s = sceneSources({ report, where, fontFiles: [], file: (h) => (h === 1 ? file("mainmenu.map") : undefined) });
  expect(s.spec.shared).toBeNull();
});

test("WebGPU is there when navigator.gpu is", () => {
  expect(hasWebGpu({})).toBe(false);
  expect(hasWebGpu({ gpu: {} })).toBe(true);
});

test("device pixels round, never zero, the ratio capped at 2", () => {
  expect(devicePixels(100.4, 50, 1)).toEqual({ width: 100, height: 50 });
  expect(devicePixels(100, 50, 3)).toEqual({ width: 200, height: 100 });
  expect(devicePixels(0, 0, 0)).toEqual({ width: 1, height: 1 });
});

test("the stats line counts what drew and what didn't", () => {
  const s: SceneStats = {
    scenario: "invented\\mainmenu",
    bsps: 1,
    sections: 10,
    failed_sections: 0,
    instances: 2,
    vertices: 400,
    triangles: 1234,
    draws: 5,
    base_maps: 3,
    lightmap_pages: 2,
    texture_bytes: 1,
    problems: ["a"],
    more_problems: 1,
  };
  expect(statsLine(s)).toBe("invented\\mainmenu · 1,234 triangles · 3 base maps · 2 lightmap pages · 2 things didn't load");
  expect(statsLine({ ...s, problems: [], more_problems: 0 })).not.toContain("didn't load");
});
