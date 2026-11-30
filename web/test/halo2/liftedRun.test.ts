import { expect, test } from "bun:test";
import { discImage, functionImports, functionTable, menuSceneRequested, outcomeName, parseStep, runnable, ticksText } from "../../src/halo2/liftedRun";
import type { DiscReport, MapReport } from "../../src/halo2/report";

const map = (name: string): MapReport => ({ path: `/maps/${name}`, bytes: 1, name, kind: "", scenario: "", tags: 1, groups: [] });
const disc = (source: "iso" | "folder", names: string[]): DiscReport => ({ source, partition_offset: 0, files: 0, xbe: null, maps: names.map(map), problems: [] });
const file = (name: string) => ({ name }) as File;

test("a step's report line reads back, detail and all", () => {
  expect(parseStep("outcome=Stopped slices=3 ticks=1666670 frames=0 skipped=0 detail=thread 1 stopped at 0x00012345: Unsupported { mnemonic: \"fsin\" }")).toEqual({
    outcome: "Stopped",
    slices: 3,
    ticks: 1666670,
    frames: 0,
    skipped: 0,
    detail: "thread 1 stopped at 0x00012345: Unsupported { mnemonic: \"fsin\" }",
  });
  expect(parseStep("outcome=Budget slices=20000 ticks=0 frames=0 skipped=0 detail=")?.detail).toBe("");
  expect(parseStep("nonsense")).toBeNull();
});

test("the outcome codes are the runtime's", () => {
  expect([0, 1, 2].every(runnable)).toBe(true);
  expect([3, 4, 5, 6, 7].some(runnable)).toBe(false);
  expect(outcomeName(4)).toBe("stopped");
  expect(outcomeName(9)).toBe("code 9");
  expect(ticksText(16_666_670)).toBe("1.67 s");
});

test("Play boots the lifted game; ?boot=scene asks for the menu's scene instead", () => {
  expect(menuSceneRequested("?boot=scene")).toBe(true);
  expect(menuSceneRequested("?x=1&boot=scene")).toBe(true);
  expect(menuSceneRequested("")).toBe(false);
  expect(menuSceneRequested("?boot=lifted")).toBe(false);
});

test("only a disc image boots", () => {
  const image = file("halo2.iso");
  const o = { report: disc("iso", ["mainmenu.map"]), where: () => ({ handle: 3, inside: "/maps/mainmenu.map" }), file: (h: number) => (h === 3 ? image : undefined) };
  expect(discImage(o)).toBe(image);
  expect(typeof discImage({ ...o, report: disc("folder", ["mainmenu.map"]) })).toBe("string");
  expect(typeof discImage({ ...o, file: () => undefined })).toBe("string");
});

test("the function imports keep their order and leave the memory out", () => {
  expect(
    functionImports([
      { module: "h2", name: "h2abi_v1_read", kind: "function" },
      { module: "h2", name: "h2abi_v1_write", kind: "function" },
      { module: "h2", name: "memory", kind: "memory" },
    ]),
  ).toEqual(["h2abi_v1_read", "h2abi_v1_write"]);
});

test("the runtime's function table is the linker's export, else the table that isn't the externref one", () => {
  class Table {}
  const isTable = (v: unknown) => v instanceof Table;
  const funcs = new Table();
  const refs = new Table();
  expect(functionTable({ memory: {}, __wbindgen_externrefs: refs, __indirect_function_table: funcs }, isTable)).toBe(funcs);
  expect(functionTable({ __wbindgen_externrefs: refs, __wbindgen_export_2: funcs }, isTable)).toBe(funcs);
  expect(functionTable({ memory: {}, h2rt_step: () => 0 }, isTable)).toBeUndefined();
});
