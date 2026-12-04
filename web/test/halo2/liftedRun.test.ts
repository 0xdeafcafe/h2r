import { expect, test } from "bun:test";
import { devicePixels, discImage, functionImports, functionTable, liftStage, hasWebGpu, outcomeName, parseStep, quitOf, runnable, runtimeWasmUrl, sizeOf, ticksText, trapReason } from "../../src/halo2/liftedRun";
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

test("the lifter's stage numbers are the build's stages", () => {
  expect([1, 2, 3, 4].map(liftStage)).toEqual(["analyse", "lift", "plan", "lower"]);
  expect(liftStage(0)).toBeNull();
  expect(liftStage(5)).toBeNull();
});

test("a launch of the dashboard is a quit; another launch or a stop is not", () => {
  const line = (outcome: string, detail: string) => `outcome=${outcome} slices=1 ticks=0 frames=0 skipped=0 detail=${detail}`;
  expect(outcomeName(8)).toBe("launch");
  expect(runnable(8)).toBe(false);
  expect(quitOf(8, line("Launch", "launch=dashboard"))).toBe(true);
  expect(quitOf(8, line("Launch", "launch=D:\\update.xbe"))).toBe(false);
  expect(quitOf(4, line("Stopped", "launch=dashboard"))).toBe(false);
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

test("the runtime's module is where the page put it, else beside the glue", () => {
  expect(runtimeWasmUrl("https://h2.example/halo2/game/web_runtime.js")).toBe("https://h2.example/halo2/game/web_runtime_bg.wasm");
  expect(runtimeWasmUrl("https://h2.example/halo2/game/web_runtime.js", "https://blobs.example/abc")).toBe("https://blobs.example/abc");
});

test("a download's size is its Content-Length, unknown when missing or compressed", () => {
  const h = (o: Record<string, string>) => ({ get: (k: string) => o[k] ?? null });
  expect(sizeOf(h({ "content-length": "31000000" }))).toBe(31_000_000);
  expect(sizeOf(h({}))).toBe(0);
  expect(sizeOf(h({ "content-length": "12", "content-encoding": "br" }))).toBe(0);
  expect(sizeOf(h({ "content-length": "12", "content-encoding": "identity" }))).toBe(12);
  expect(sizeOf(h({ "content-length": "nope" }))).toBe(0);
});

test("a trap's reason is the panic logged before it, its message then where", () => {
  const panic = "runtime: panic: panicked at /rustc/48a2/library/std/src/sys/time/unsupported.rs:13:9:\ntime not implemented on this platform";
  expect(trapReason("unreachable", panic)).toBe("time not implemented on this platform (time/unsupported.rs:13)");
  expect(trapReason("Step 3 trapped: unreachable", null)).toBe("Step 3 trapped: unreachable");
  const job = "runtime: panic in background job lightmaps: panicked at crates/a/src/b.rs:7:1:\nindex out of bounds\nmore";
  expect(trapReason("unreachable", job)).toBe("index out of bounds (src/b.rs:7, in lightmaps)");
  expect(trapReason("unreachable", "runtime: panic: something odd")).toBe("panic: something odd");
});
