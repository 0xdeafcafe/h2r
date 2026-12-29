import { expect, test } from "bun:test";
import { H2W, missing, withStandIns } from "../../src/halo2/moduleImports";

/** A module of one function that calls its last import, which is all there is to it. */
function moduleOf(imports: [string, string][]): WebAssembly.Module {
  const name = (s: string) => [s.length, ...new TextEncoder().encode(s)];
  const section = (id: number, body: number[]) => [id, body.length, ...body];
  const bytes = [
    0, 0x61, 0x73, 0x6d, 1, 0, 0, 0,
    ...section(1, [1, 0x60, 0, 0]),
    ...section(2, [imports.length, ...imports.flatMap(([m, n]) => [...name(m), ...name(n), 0, 0])]),
    ...section(3, [1, 0]),
    ...section(7, [1, ...name("run"), 0, imports.length]),
    ...section(10, [1, 4, 0, 0x10, imports.length - 1, 0x0b]),
  ];
  return new WebAssembly.Module(new Uint8Array(bytes));
}

const LEFT: [string, string] = ["__wbindgen_placeholder__", "__wbindgen_describe"];

test("what wasm-bindgen left over does not stop the module", async () => {
  let read = 0;
  const module = moduleOf([LEFT, ["h2w", "read_at"]]);
  const given = { h2w: { read_at: () => void read++ } };
  expect(() => new WebAssembly.Instance(module, given)).toThrow();
  const run = new WebAssembly.Instance(module, withStandIns(module, given)).exports.run as () => void;
  run();
  expect(read).toBe(1);
});

test("a stand-in that is called says which it was", () => {
  const module = moduleOf([LEFT]);
  const run = new WebAssembly.Instance(module, withStandIns(module, {})).exports.run as () => void;
  expect(run).toThrow("the Rust module called __wbindgen_describe");
});

test("the build refuses a module that asks for what the worker has not", () => {
  const given = { h2w: H2W };
  expect(missing(moduleOf([LEFT, ["h2w", "heard"]]), given)).toEqual([]);
  expect(missing(moduleOf([["h2w", "read_at"], ["h2w", "write_at"], ["env", "now"]]), given)).toEqual(["h2w.write_at", "env.now"]);
});
