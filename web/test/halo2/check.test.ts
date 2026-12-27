import { expect, test } from "bun:test";
import { canBoot, check, HALO2_TITLE_ID, type DiscReport, type MapReport } from "../../src/halo2/report";

const map = (name: string, kind: string): MapReport => ({ path: `/maps/${name}`, bytes: 1, name, kind, scenario: "", tags: 1, groups: [] });
const disc = (over: Partial<DiscReport>): DiscReport => ({ source: "iso", partition_offset: 0, files: 0, xbe: null, maps: [], problems: [], ...over });
const xbe = (title_id: string) => ({ path: "/default.xbe", bytes: 0, title_id, title_name: "", version: 1, kind: "retail", base: 0, entry: 0, size_of_image: 0, sections: [], libraries: [] });
const fonts = [{ path: "h2/maps/fonts/CONDUIT-13", bytes: 1 }];

test("a complete disc checks out", () => {
  const r = disc({ xbe: xbe(HALO2_TITLE_ID), maps: [map("mainmenu.map", "main menu"), map("shared.map", "shared"), map("single_player_shared.map", "campaign shared"), map("a.map", "campaign")] });
  expect(check(r).every((c) => c.ok)).toBe(true);
  expect(canBoot(r)).toBe(true);
});

test("the executable, mainmenu.map and the fonts are enough to boot", () => {
  const r = disc({ source: "folder", xbe: xbe(HALO2_TITLE_ID), maps: [map("mainmenu.map", "main menu")], fonts });
  expect(canBoot(r)).toBe(true);
  expect(check(r).every((c) => c.ok)).toBe(true);
  expect(check(r).some((c) => c.text.includes("levels also need shared.map"))).toBe(true);
});

test("a folder without fonts doesn't boot", () => {
  const r = disc({ source: "folder", xbe: xbe(HALO2_TITLE_ID), maps: [map("mainmenu.map", "main menu")] });
  expect(canBoot(r)).toBe(false);
  expect(check(r).some((c) => !c.ok && c.text.includes("fonts"))).toBe(true);
});

test("missing pieces are named", () => {
  const r = disc({ xbe: xbe("12345678"), maps: [map("shared.map", "shared")], problems: [{ path: "/x.map", error: "bad" }] });
  const bad = check(r).filter((c) => !c.ok).map((c) => c.text);
  expect(canBoot(r)).toBe(false);
  expect(bad.some((t) => t.includes("isn't Halo 2"))).toBe(true);
  expect(bad.some((t) => t.includes("mainmenu.map"))).toBe(true);
  expect(bad.some((t) => t.includes("1 file couldn't be read"))).toBe(true);
});

test("no executable says there's nothing to boot", () => {
  expect(check(disc({}))[0]!.ok).toBe(false);
});
