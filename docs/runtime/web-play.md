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
  or a folder's executable (the shallowest `default.xbe`, else the
  shallowest `.xbe` of any name), every `.map`, and every file in a folder
  named `fonts` (Halo 2's `maps/fonts/` files have no extension). The
  fonts are listed in the report's `fonts`; a disc image's are not.
- A disc boots to the main menu with a Halo 2 executable, `mainmenu.map`
  and, for a folder, its fonts (`canBoot` in `play/src/report.ts`).
  `shared.map` and `single_player_shared.map` are for the levels; the
  summary says when they're absent, and their absence doesn't stop a boot.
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
| Deploy | `.github/workflows/pages.yml` on a push to master that touches `play/`, `h2-web` or the format crates it builds |

`play/public/CNAME` names h2r.forbes.red. The forbes.red DNS zone needs
`h2r CNAME 0xdeafcafe.github.io`, and the repository's Pages source set to
GitHub Actions.

## Playing in the browser

```mermaid
flowchart LR
    disc[visitor's disc] --> fmt[formats + assets: maps, tags]
    fmt --> world["sim-world + sim-* systems"]
    pkg[content packages] --> ui[ui_kit screens]
    world --> ex[scene-extract] --> fs[FrameScene]
    ui --> fs
    fs --> nr[native-render on wgpu: WebGPU] --> canvas[OffscreenCanvas]
    world --> snd[audio: Web Audio]
    pad[Gamepad API] --> input[input: TickInput] --> world
```

The browser runs our own game, built to `wasm32-unknown-unknown`, over the
visitor's disc. No guest code runs: the lifted remainder is ported, replaced
or deleted until no lifter is left
([lifted-to-rust-map.md](../engine/lifted-to-rust-map.md), slice Z), and the
site ships the World-based game and reads only the disc's data.

| Piece | Crates | On the web |
|---|---|---|
| Disc and tags | `xiso`, `map`, `tags`, `assets` | read through the worker's `read_at`, as the reports are (`PageFile`) |
| Simulation | `sim-world`, `sim-core` and the `sim-*` stores and systems | one tick per frame callback, on one thread |
| Menus | `ui_kit` in `crates/extensions/game` running screens from content packages | slice U of the map: lobby, settings and pause screens as data, the HUD from `hud-kit-core` |
| Frame | `scene-extract`, `frame-scene` | `scene-extract` joins once its sources are guest-free (slice R) |
| Graphics | `native-render`, `gfx` on wgpu | WebGPU in the worker, drawing to an OffscreenCanvas |
| Host | `crates/platform/audio`, `crates/platform/input` | Web Audio for the mixer, the Gamepad API for `TickInput`, saves in OPFS |
| Threads | none | the game runs in one worker without SharedArrayBuffer, which Pages can't serve (no COOP/COEP headers) |

[wasm32-port.md](wasm32-port.md) is the work list: what stops each crate's
wasm32 build and the fix. The Pages workflow checks the crates that build
for wasm32 already, so they stay clean.

A wasm backend for the lifter, so the browser would lift the visitor's XBE
itself, is not adopted: it would be retired with the lifter
([lifter not-adopted](../lifter/notes/not-adopted.md)).

The editor at h2r.forbes.red/editor is Studio's own `web` build, a module of
its own (`crates/apps/studio-web`). The lite editor at /editor/lite/ is a
Solid UI over the `map` and `tags` crates in this site's worker and module,
driven by Studio's agent API methods. See [web-editor.md](../editor/web-editor.md).

## Not verified

- The wasm module has not been built here: `cargo build -p h2-web --target wasm32-unknown-unknown`.
- No retail disc has been opened in a browser.
- Firefox and Safari: `webkitdirectory` folder picking and `FileReaderSync` are expected to work; untested.
