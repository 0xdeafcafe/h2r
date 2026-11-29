# h2r in the browser

Status: Partly built. The site reads a disc image or a game folder and browses each map's tags; it does not run the game yet: the browser runs our Rust game once it builds for wasm32 ("Playing in the browser").
Code: `play/src/` (`Home.tsx`, `disc.ts`, `worker.ts`, `remember.ts`), `crates/apps/h2-web/src/lib.rs` (the exports), `crates/apps/h2-web/src/report.rs` (the reports). Tests: `play/test/`, `crates/apps/h2-web/src/report.rs` (`mod tests`).
Switch: none.

A static site at h2r.forbes.red, on GitHub Pages. The visitor opens their own
disc image or game folder; the project's Rust format crates, built to
WebAssembly, read it in a Web Worker. Nothing is uploaded and no game data is
hosted: the site is our code only, and that rule holds for every later phase.

| Screen | File | What it does |
|---|---|---|
| Home, the one screen | `play/src/Home.tsx`, `city.ts` | Our menu over Amsterdam's real buildings: before a disc, open one (picker or drop); after, Play, Browse tags and Open another disc. The buildings stream as 3D Tiles from Kadaster's 3D Basisvoorziening on PDOK (CC BY 4.0, credited on the screen) with three.js and `3d-tiles-renderer` |
| Report, over Home | `play/src/Report.tsx` | The XBE's certificate, sections and XDK libraries, each map, and a tag browser |

## How it works

```mermaid
sequenceDiagram
    participant P as page (disc.ts)
    participant W as worker (worker.ts)
    participant R as h2-web.wasm
    P->>W: File (iso, xbe or map)
    W->>R: h2w_inspect_iso(handle)
    R->>W: read_at(handle, offset, ptr, len)
    W->>W: FileReaderSync on File.slice
    R-->>W: JSON in the result buffer
    W-->>P: report
```

- `play/src/files.ts` (`pick`) sorts what was picked: one `.iso`/`.xiso`,
  or a folder's shallowest `default.xbe` and every `.map`.
- Where the browser has the File System Access API (Chromium), the pickers
  are `showOpenFilePicker` and `showDirectoryPicker`, and the handle is
  kept in the site's IndexedDB (`play/src/remember.ts`). The next visit
  offers "Continue", which asks the browser for read permission again on
  that click; "Forget this disc" drops the handle. Elsewhere the page uses
  a plain file input and remembers nothing.
- The worker keeps each `File` under a handle. The module's `h2w.read_at`
  import reads through `FileReaderSync`, which only a worker has, so the
  format crates' `Read + Seek` readers work on a 7 GB image a few kilobytes
  at a time (`PageFile` in `lib.rs`).
- Every export writes `{"ok": ...}` or `{"error": "..."}` to one result
  buffer (`h2w_result_ptr`, `h2w_result_len`); the page copies it out before
  the next call.
- No wasm-bindgen: plain imports and exports, so the build needs only the
  `wasm32-unknown-unknown` target.

## Interfaces

| Export | Answers |
|---|---|
| `h2w_inspect_iso(handle)` | `DiscReport`: the XBE, each map, the files that didn't read |
| `h2w_iso_list(handle)` | `IsoListing`: the files, the XBE, and the maps still to read; the page reads each with `h2w_iso_map` to show progress |
| `h2w_iso_map(handle, path)` | `MapReport` for one map inside the image |
| `h2w_inspect_xbe(handle, path)` | `XbeReport` |
| `h2w_inspect_map(handle, path)` | `MapReport`: name, kind, scenario, tag count per group |
| `h2w_map_tags(handle, path)` | every tag's group and name; `path` empty for a loose map, else the map's path in the image |
| `h2w_alloc`, `h2w_free` | memory for a string argument |

Imports, module `h2w`: `read_at(handle, offset, ptr, len) -> copied` and
`file_size(handle)`. Offsets are `f64`, exact below 2^53.

## Building and deploying

| Step | Command |
|---|---|
| The Rust module | `cd play && bun run wasm` (needs `rustup target add wasm32-unknown-unknown`); writes `play/public/h2-web.wasm` |
| Dev server | `bun run dev`, http://localhost:5175 |
| Tests | `bun test`, `bun run typecheck`; `cargo xtask test -p h2-web` |
| Deploy | `.github/workflows/pages.yml` on a push to master that touches `play/`, `h2-web` or the three format crates |

`play/public/CNAME` names h2r.forbes.red. The forbes.red DNS zone needs
`h2r CNAME 0xdeafcafe.github.io`, and the repository's Pages source set to
GitHub Actions.

## Playing in the browser

```mermaid
flowchart LR
    xbe[visitor's XBE] --> lift[lifter, in wasm] --> plan["emit::plan + opt"]
    plan --> c[C backend]
    plan --> clif[Cranelift backend]
    plan --> wasm[wasm backend]
    wasm --> mod[game module, cached in OPFS]
    mod --> rt[runtime + kernel + engine on wasm32]
    rt --> gpu[gfx on wgpu: WebGPU]
```

The lifted game cannot be hosted, so the browser lifts the visitor's XBE
itself. Everything up to the backend is shared: the lifter, the IR, `emit::plan`
and the `opt` passes run unchanged in wasm. Only the last lowering is new, a
third backend beside C and Cranelift (Cranelift has no wasm target), so its
size goes with the number of IR constructs, not with the number of functions.

| Piece | What it needs |
|---|---|
| wasm backend | `emit::Owner` to one wasm module (`wasm-encoder`); the module is compiled by the browser and kept in OPFS |
| Guest memory | `crates/runtime/runtime/src/flat.rs` reserves with `mmap`; on wasm the guest's 32-bit space maps onto a region of linear memory, or memory64 |
| Threads | none: the kernel runs every guest thread on one host thread on a logical clock, so the game runs in one worker without SharedArrayBuffer, which Pages can't serve (no COOP/COEP headers) |
| Graphics | `gfx` and the native renderer are on wgpu, which has a WebGPU backend; the worker draws to an OffscreenCanvas |
| Host | Web Audio for `audio`, the Gamepad API for `input`, saves in OPFS |

The more of the game runs as Rust (the native simulation and renderer), the
less lifted code there is to run, and the smaller the risk. A game that is all
Rust needs no lift at all: the site would ship its own wasm and read only the
disc's data.

The editor (`h2-editor`, Dear ImGui on wgpu and winit) can follow the same
path to h2r.forbes.red/editor once the formats and tags crates run on wasm32;
its socket API and file access need browser stand-ins.

## Not verified

- The wasm module has not been built here: `cargo build -p h2-web --target wasm32-unknown-unknown`.
- No retail disc has been opened in a browser.
- Firefox and Safari: `webkitdirectory` folder picking and `FileReaderSync` are expected to work; untested.
