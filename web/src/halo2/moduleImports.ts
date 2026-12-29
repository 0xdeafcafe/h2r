// What the page gives a plain Rust module (h2-web.wasm) when it starts it.
//
// A browser refuses a module when one import is missing, called or not. A
// crate among the module's own can bring wasm-bindgen's runtime with it
// (getrandom, for the Live protocol), which leaves imports nothing calls and
// this module has no glue for. Each of those gets a stand-in here that says
// which it was, should anything call it after all.

type Given = Record<string, Record<string, WebAssembly.ImportValue>>;

/** The namespaces of wasm-bindgen's own imports, before its tool has run. */
const LEFT_OVER = new Set(["__wbindgen_placeholder__", "__wbindgen_externref_xform__"]);

/** What `module` asks for that is neither in `given` nor left over from wasm-bindgen, as `module.name`. */
export function missing(module: WebAssembly.Module, given: Record<string, readonly string[]>): string[] {
  return WebAssembly.Module.imports(module)
    .filter((i) => !LEFT_OVER.has(i.module) && !given[i.module]?.includes(i.name))
    .map((i) => `${i.module}.${i.name}`);
}

/** `given`, with a stand-in for every function wasm-bindgen left over. */
export function withStandIns(module: WebAssembly.Module, given: Given): Given {
  const all: Given = { ...given };
  for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
    if (kind !== "function" || !LEFT_OVER.has(from)) continue;
    all[from] = {
      ...all[from],
      [name]: () => {
        throw new Error(`the Rust module called ${name}, which the page doesn't have`);
      },
    };
  }
  return all;
}

/** What worker.ts gives h2-web.wasm as `h2w`. The build checks the module against it. */
export const H2W = ["read_at", "file_size", "heard"] as const;
