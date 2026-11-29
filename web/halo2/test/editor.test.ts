import { describe, expect, test } from "bun:test";
import { accessNote, crumbs, filter, parse, savedName, shown, toggle, tree, type Row, type TagEntry } from "../src/editor/model";

const tag = (group: string, name: string): TagEntry => ({ id: "0x00000000", group, name, size: 16, access: "edit", edited: false });

const row = (over: Partial<Row>): Row => ({
  name: "speed", label: "speed", offset: 0, type: "f32", size: 4, value: 1.5, file_value: 1.5, edited: false,
  named: true, section: "", description: null, unit: null, editable: true, read_only: null, path: "speed", ...over,
});

describe("tree", () => {
  test("tags sit in the folders of their paths, sorted", () => {
    const t = tree([tag("weap", "objects\\weapons\\rifle"), tag("bitm", "objects\\weapons\\rifle"), tag("weap", "objects\\weapons\\pistol"), tag("matg", "globals")]);
    expect(t.tags.map((x) => x.name)).toEqual(["globals"]);
    expect(t.folders.map((f) => f.name)).toEqual(["objects"]);
    const weapons = t.folders[0]!.folders[0]!;
    expect(weapons.path).toBe("objects\\weapons");
    expect(weapons.tags.map((x) => `${x.group}:${x.name.split("\\").pop()}`)).toEqual(["weap:pistol", "bitm:rifle", "weap:rifle"]);
  });
});

describe("filter", () => {
  const all = [tag("weap", "objects\\weapons\\rifle"), tag("bitm", "objects\\weapons\\rifle_skin"), tag("vehi", "objects\\vehicles\\hog")];
  test("a group alone names its tags", () => {
    expect(filter(all, "bitm").map((t) => t.group)).toEqual(["bitm"]);
  });
  test("every word must be in group:path", () => {
    expect(filter(all, "weapons rifle").length).toBe(2);
    expect(filter(all, "weap: rifle").length).toBe(1);
  });
  test("empty keeps all", () => {
    expect(filter(all, "  ").length).toBe(3);
  });
});

describe("parse", () => {
  test("one number", () => {
    expect(parse(row({}), " 2.5 ")).toEqual({ ok: 2.5 });
    expect(parse(row({}), "0x10")).toEqual({ ok: 16 });
    expect("error" in parse(row({}), "fast")).toBe(true);
    expect("error" in parse(row({}), "")).toBe(true);
  });
  test("a list of numbers keeps its length", () => {
    const r = row({ type: "f32[3]", value: [0, 0, 0] });
    expect(parse(r, "1, 2 3")).toEqual({ ok: [1, 2, 3] });
    expect("error" in parse(r, "1, 2")).toBe(true);
  });
  test("a reference takes group:name, empty clears it", () => {
    const r = row({ type: "tagref", value: null, groups: ["weap"] });
    expect(parse(r, " weap:objects\\weapons\\rifle ")).toEqual({ ok: "weap:objects\\weapons\\rifle" });
    expect(parse(r, "")).toEqual({ ok: null });
  });
  test("a string ID is its text", () => {
    expect(parse(row({ type: "string id", value: "a" }), "b c")).toEqual({ ok: "b c" });
  });
  test("data is hex", () => {
    const r = row({ type: "data", value: "00" });
    expect(parse(r, "DE ad")).toEqual({ ok: "dead" });
    expect("error" in parse(r, "abc")).toBe(true);
  });
});

test("shown joins lists and blanks null", () => {
  expect(shown([1, 2.5])).toBe("1, 2.5");
  expect(shown(null)).toBe("");
  expect(shown("on")).toBe("on");
});

test("toggle switches one flag", () => {
  expect(toggle(["a", "b"], "a")).toEqual(["b"]);
  expect(toggle(["b"], "a")).toEqual(["b", "a"]);
  expect(toggle(null, "a")).toEqual(["a"]);
});

test("crumbs step through each element", () => {
  expect(crumbs("")).toEqual([]);
  expect(crumbs("parts[1].bones[0]")).toEqual([
    { label: "parts[1]", path: "parts[1]" },
    { label: "bones[0]", path: "parts[1].bones[0]" },
  ]);
});

test("a saved copy is named for its map", () => {
  expect(savedName("zanzibar")).toBe("zanzibar.edited.map");
  expect(savedName("a b.map")).toBe("a_b.edited.map");
  expect(savedName("")).toBe("map.edited.map");
});

test("access notes say why", () => {
  expect(accessNote("edit")).toBeNull();
  expect(accessNote({ read_only: "x" })).toBe("x");
  expect(accessNote({ none: "y" })).toBe("y");
});
