import { describe, expect, test } from "bun:test";
import { pick, size } from "../../src/halo2/files";

const f = (path: string) => ({ name: path.split("/").pop()!, webkitRelativePath: path });

describe("pick", () => {
  test("a lone disc image is an iso", () => {
    const p = pick([{ name: "Halo2.ISO" }]);
    expect(p.kind).toBe("iso");
  });

  test("two disc images are refused", () => {
    expect(pick([{ name: "a.iso" }, { name: "b.xiso" }]).kind).toBe("none");
  });

  test("a folder finds the shallowest default.xbe and every map, sorted", () => {
    const p = pick([f("h2/backup/default.xbe"), f("h2/maps/zanzibar.map"), f("h2/default.xbe"), f("h2/maps/ascension.map"), f("h2/readme.txt")]);
    if (p.kind !== "folder") throw new Error(p.kind);
    expect(p.xbe?.webkitRelativePath).toBe("h2/default.xbe");
    expect(p.maps.map((m) => m.name)).toEqual(["ascension.map", "zanzibar.map"]);
  });

  test("maps without an executable still read", () => {
    const p = pick([f("maps/shared.map")]);
    expect(p.kind === "folder" && p.xbe === null && p.maps.length === 1).toBe(true);
  });

  test("an executable of any name, default.xbe first", () => {
    const any = pick([f("h2/halo2.xbe"), f("h2/maps/shared.map")]);
    expect(any.kind === "folder" && any.xbe?.name).toBe("halo2.xbe");
    const both = pick([f("h2/halo2.xbe"), f("h2/sub/default.xbe")]);
    expect(both.kind === "folder" && both.xbe?.name).toBe("default.xbe");
  });

  test("everything in a fonts folder is a font, extension or not", () => {
    const p = pick([f("h2/maps/fonts/CONDUIT-13"), f("h2/maps/fonts/font_table.txt"), f("h2/maps/shared.map"), f("h2/fonts.txt")]);
    if (p.kind !== "folder") throw new Error(p.kind);
    expect(p.fonts.map((m) => m.name)).toEqual(["CONDUIT-13", "font_table.txt"]);
    expect(p.maps.length).toBe(1);
  });

  test("a fonts folder alone still reads", () => {
    expect(pick([f("fonts/CONDUIT-13")]).kind).toBe("folder");
  });

  test("nothing useful says why", () => {
    const p = pick([f("photos/cat.jpg")]);
    expect(p.kind).toBe("none");
  });
});

test("size reads like people write it", () => {
  expect(size(512)).toBe("512 B");
  expect(size(4_300_000)).toBe("4.3 MB");
  expect(size(7_200_000_000)).toBe("7.2 GB");
  expect(size(830_000_000)).toBe("830 MB");
});
