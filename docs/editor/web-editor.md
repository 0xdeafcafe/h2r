# The editor in the browser

Status: Partly built, not yet compiled. live.forbes.red/halo2/editor/ is Studio itself, built for `wasm32-unknown-unknown`: its theme, docking shell and menu bar over one `.map` the page reads into memory, with the tag tree, the tag fields, fixed-length edits with undo, and a patched copy to download. The scenario viewport and every native-only tool are gated (see "Limits"). The Solid editor stays at /editor/lite/ until Studio's build has passed in the Pages workflow.
Code: `crates/apps/studio/src/web.rs` and `src/web/` (`shell.rs`, `tree.rs`, `gated.rs`, `page.rs`, `run.rs`), `crates/apps/studio-web/src/lib.rs`, `crates/apps/h2-web/src/doc.rs` (`WebDoc`), `crates/apps/h2-web/src/api.rs`, `scripts/studio-web.sh`, `web/halo2/public/editor/index.html`. Lite editor: `web/halo2/src/editor/`, `web/halo2/editor/lite/index.html`. Tests: `crates/apps/studio/src/web.rs` (`tests`), `crates/apps/h2-web/src/api/tests.rs`, `web/halo2/test/editor.test.ts`.
Switch: `STUDIO_WEB_PROVIDER_DIR`, `STUDIO_WEB_SKIP_PROVIDER` (build only; [switches.md](../runtime/switches.md)).

Studio is one crate with two builds. The `native` feature (the default) is `h2-editor`, the whole suite. The `web` feature, built with `--no-default-features --features web`, compiles `theme`, `context()` and `web` only; every native dependency is optional and belongs to `native`. The web build's tag document is the web editor's `WebDoc` and its methods are `h2_web::api`'s, Studio's agent API methods by the same names, params and value forms.

Nothing is uploaded and nothing from the game is hosted: the visitor's map is read in their browser and the patched copy is written there.

## The route

| | (a) Studio itself on the web (chosen) | (b) a Solid editor over the Rust model (the lite editor) |
|---|---|---|
| UI | Dear ImGui through dear-imgui-rs 0.23's wasm provider, an Emscripten build of cimgui sharing the module's memory | Solid, as the rest of `web/halo2/` |
| Graphics | wgpu 30 on WebGPU and winit 0.30 on the page's canvas | none |
| What has to build for wasm32 | `studio` with `--features web`: Dear ImGui, wgpu, winit, `h2-web`, `map`, `tags` | `map` and `tags` |
| Shared with Studio | the shell, the theme, the fonts, the docking layout and the command set | the format crates and the command set |

Route (a) is the design: one editor, one look, and each native part moves to the browser as its crates build for wasm32. Studio's own tag document (`crates/apps/studio/src/app/tag_doc.rs`) sits behind `scenario-edit`, which pulls in wgpu and native-render, so the web build uses `WebDoc`, the subset it needs, until the model moves into a crate both builds use (slice 2).

## What blocks wasm32

`std::fs` compiles on `wasm32-unknown-unknown` and fails at run time; `std::process::id`, `Instant::now`, `SystemTime::now` and `thread::spawn` compile and panic when called. A crate is clean when it compiles and the paths the browser calls avoid those.

| Crate | Role | Blockers | Verdict |
|---|---|---|---|
| `map` | cache reader, lossless `MapEditor` | `Map::<File>::open` only, unused | clean |
| `tags` | definitions, schema, field registry, decoders | `repo/*` uses the filesystem; the registry is `include_str!` and `OnceLock` | clean |
| `content`, `host-dirs` | pulled in by `tags` | filesystem and `process::id` behind calls the browser does not make; `host-dirs` reads only the environment | clean |
| `h2-web` | `WebDoc`, `api` | the page imports (`h2w.read_at`) and `h2w_*` exports, behind its `module` feature, and the boot load behind `boot`, both of which Studio leaves off | clean |
| `dear-imgui-rs`, `-wgpu`, `-winit` 0.23 | the UI | `wasm` feature: cimgui from the `imgui-sys-v1` provider; no test engine, multi-viewport, clipboard or ini file on wasm32; the font atlas needs `wasm-font-atlas-experimental` | clean with the provider |
| `editor-core` | map sources, undo, tag bundles | `h1-assets` takes `gfx` with its default `gpu` feature (wgpu); sources open paths | gate: `gfx` without defaults, an in-memory source |
| `workspace` | package builds onto a `TagSet` | `game` always pulls `zstd` (C); `live-proto` needs wasm-bindgen on wasm32; `Instant::now` in `kits.rs` and `project_build.rs` | hard until `zstd` and `live-proto` are gated |
| `anim-edit`, `sound-edit`, `bitmap-edit` | edit documents | none found (`audio` without its `cpal` default) | clean |
| `geometry-edit`, `hopper-edit` | modelling writes, playlists | inherit `editor-core`; `hopper-edit` also `live-proto` | gate |
| `scenario-edit`, `hud-edit` | placements, HUD | direct `wgpu`, `native-render`, `Instant::now` in `session.rs` | hard: split the render half out |
| `studio` (`native`) | the rest of `h2-editor` | the test engine, `rfd`, the agent API's Unix socket and threads, `libc::kill`, `std::process::Command`, `portable-pty`, `cpal`, `ureq` with TLS, `std::fs` paths, multi-viewport | gated by the `native` feature |

The verdicts are read from the manifests and sources; see "Not verified".

## How it runs

```mermaid
sequenceDiagram
    participant P as editor/index.html
    participant I as imgui-sys-v1 (Emscripten)
    participant S as studio-web.wasm
    P->>I: import imgui-sys-v1-wrapper.js (memory, table)
    P->>S: init({ memory })
    S->>S: start(): winit on #studio-canvas
    S->>S: WebGPU device (async), context(), WgpuRenderer
    loop each animation frame
        S->>S: page::take(), WebStudio::frame, render
        S->>I: cimgui calls in the shared memory
    end
```

- The page's importmap points `imgui-sys-v1` and `env` at the provider's wrapper, which owns one fixed 256 MiB `WebAssembly.Memory` and the function table. Rust's data and stack sit below 64 MiB, the provider's `GLOBAL_BASE`; Rust's table entries start at 4096. The global allocator is `dear_imgui_rs::sys::WasmProviderAllocator` (`studio-web`).
- `run::start` sets a panic hook that writes to the console and the page's status line, makes the window on `#studio-canvas` with `WindowAttributesExtWebSys::with_canvas`, and runs `EventLoopExtWebSys::spawn_app`. The device is made in a `spawn_local` task (`new_instance_with_webgpu_detection`, WebGL2-sized limits with the adapter's resolution and alignment) and handed to the loop through a thread-local.
- Each frame follows `h2-editor`'s `Win::draw`: `prepare_frame`, `Context::frame`, `WebStudio::frame`, `prepare_render`, `try_render` into one render pass, `present`. After the frame, the shell's `Request`s go to the page: the file picker, a download, a link.

## How files get in

The page reads one loose `.map` into the module's memory on the main thread (`page.rs`).

- **File > Open map** (Ctrl or Cmd O) asks the page for its hidden `<input type="file" accept=".map">`; the click runs on the frame after the menu item, inside the browser's user-activation window.
- A `.map` dropped on the canvas is read the same way.
- `Blob.arrayBuffer()` copies the file in; the shell gets `Incoming::Opened(name, bytes)` and opens it with `h2_web::doc_open` over a `Cursor`.
- `shell::refusal` turns away disc images (`.iso`, `.xiso`, `.xbe`, `.zip`), pointing at /editor/lite/, and files over `MAX_MAP_BYTES` (80 MiB): the source and, while saving, the patched copy share the provider heap above 64 MiB.
- **File > Save patched copy** (Ctrl or Cmd S) writes through `MapEditor` from the held source and downloads `<map>.edited.map` through an object URL.

The read is not done in a worker as the site's player does it: Dear ImGui's provider and the module share one memory on one thread (dear-imgui-rs `docs/WASM.md`, "Runtime model").

## The window

| Part | What it has |
|---|---|
| Menu bar | File (Open map, Save patched copy, Close, Disc images (gated), Open the lite editor, Back to h2r), Edit (Undo, Redo), View (the panels, Unnamed fields, Reset layout), Tools (each gated tool, with why), Help; the status at its right |
| Tags | a filter on `group:path`, or the tree by group and folder (`tree::TagTree`) |
| Fields | breadcrumbs, then the rows of `tag.fields`: lists open their elements, enums are combos, flags are checkboxes, the rest is typed text written by `tag.set` on Enter; read-only rows say why |
| Viewport | "The scenario viewport is not in the browser yet." |
| Log | each open, write, undo, save and refusal |
| Not in the browser | the table of `gated::GATED` |

The layout is `Keys::layout` in `shell.rs`, applied with `DockLayoutApply::IfMissing` on the first frame (always, as nothing is saved) and with `Replace` on View > Reset layout. Undo is Ctrl or Cmd Z, redo Shift+Z or Y, except while a text field has focus.

## One command set

| Method | Params | Answers |
|---|---|---|
| `session.methods` | | every method with its params and result |
| `session.status` | | the map, tags edited, changed runs and bytes, `can_undo`, `can_redo` |
| `tag.list` | `group?`, `name?`, `limit?` | `total` and `{id, group, name, size, access, edited}` |
| `tag.fields` | `tag`, `path?` (a list element), `unnamed?` | the rows: path, label, type, value, file value, edited, editable or `read_only`, choices, bits, groups, count |
| `tag.elements` | `tag`, `path` (a list), `offset?`, `limit?` | `count` and each element's path |
| `tag.set` | `tag`, `path`, `value` | the value as `tag.fields` shows it; one undo step |
| `doc.undo`, `doc.redo` | | `done`, `can_undo`, `can_redo`, `log` |
| `doc.diff` | | each changed metadata run and the tags it touches |

The names are `studio_proto::method`'s; the test `the_names_are_studios` fails when one drifts. Paths and values follow `crates/apps/studio/src/app/tag_api.rs`: `parts[1].speed`, `+0x14` for an unnamed field, enum names, flag-name lists, `group:name` or null for references, hex for data. `tag` takes a datum (`0x...` or a number), `group:name` or a name. Both editors call them in-process (`h2_web::api`); no socket serves them in the browser.

## Limits

Every native part the web build leaves out is a row of `gated::GATED`, shown in the **Not in the browser** panel and named where the native menu would offer it.

| Part | Why not in the browser | Instead |
|---|---|---|
| Scenario viewport | native-render and gfx need a device made synchronously, compile and render threads and a pipeline cache on disk ([wasm32-port.md](../runtime/wasm32-port.md)) | the Viewport panel says so |
| HUD editor | `hud-edit` draws its preview through wgpu and native-render | the HUD's tags in the fields |
| Scripts, Variants, Playlists, UI Screens, Textures, Modeling, Animation and Sound tools | their documents sit on `editor-core`, `scenario-edit`, `workspace` (table above) | their tags in the fields |
| Disc images, game folders and packages | read through `std::fs` paths | one `.map`; disc images in the lite editor |
| Native file dialogs | `rfd` | the page's picker, or a drop |
| Saving over the source | a page cannot write the visitor's files | the `<map>.edited.map` download |
| Play and pair | `std::process::Command`, a Unix socket, `libc::kill` | none |
| Agent API socket | a Unix socket server on its own thread | the methods in-process |
| Console | `portable-pty` | none |
| Sound audition | `cpal` | none |
| Announcer voice and image generation | `ureq` with TLS, `std::process::Command` | none |
| Screenshots and scripted input | Dear ImGui's test engine is native-only | none |
| Windows outside the main window | no multi-viewport on one canvas | panels dock inside the page |
| Clipboard | dear-imgui-rs 0.23 wires none on wasm32 | none |
| Saved layout | the ini file on disk | the default layout each visit |

The document's own rules hold in both editors:

- Writes are fixed length and in the ordinary metadata only: a list's count and address, data lengths and raw pointers are shown and refused (`api::STRUCTURAL`).
- The scenario tag is read only (`doc::SCENARIO_OWNED`); tags in a structure BSP region and tags with no data here show no fields.
- A string ID takes only a string the map has; the web editor does not add strings (`MapEditor::add_string` is the later path).
- WebAssembly memory does not shrink, and Studio's is fixed at 256 MiB, so a map over 80 MiB is refused before it is read.
- The download is `<map>.edited.map`, so it never replaces the visitor's file by its name alone.
- The renderer is WebGPU only. A browser without `navigator.gpu` gets the page's message and a link to the lite editor.

## The lite editor

The Solid editor at /editor/lite/ (`web/halo2/editor/lite/index.html`, a Vite input in `web/halo2/vite.config.ts`) opens a map from a disc image or game folder through the site's picker (`web/halo2/src/disc.ts`), and drives `WebDoc` in the site's worker and `h2-web.wasm` through `h2w_doc_open`, `h2w_doc_call` (`api::call_text`) and `h2w_doc_save`, with the worker ops `doc.open`, `doc.call` and `doc.save` (`web/halo2/src/protocol.ts`). The reads go through `read_at` (`FileReaderSync`), so it needs no WebGPU and holds only the map's metadata. It goes once Studio reads disc images.

## Building it

`scripts/studio-web.sh` writes `web/halo2/public/studio/` (ignored by git), which Vite copies into the site with `web/halo2/public/editor/index.html`:

| Step | Command | Output |
|---|---|---|
| the module | `cargo rustc -p studio-web --lib --release --target wasm32-unknown-unknown -- -C link-arg=--import-memory -C link-arg=--export-memory -C link-arg=--initial-memory=67108864 -C link-arg=--max-memory=268435456 -C link-arg=--import-table -C link-arg=--growable-table -C link-arg=--table-base=4096` | `studio_web.wasm` |
| the glue | `wasm-bindgen --target web --no-typescript --out-name studio-web` (wasm-bindgen-cli 0.2.130, the lock's) | `studio-web.js`, `studio-web_bg.wasm` |
| the provider | in a dear-imgui-rs v0.23.0 checkout with submodules: `cargo run -p xtask -- build-cimgui-provider --out-dir web/halo2/public/studio` (Emscripten 7.0.1, libclang for bindgen) | `imgui-sys-v1.js`, `.wasm`, `-wrapper.js` |

The Pages workflow (`.github/workflows/pages.yml`, "Build Studio for the browser") installs wasm-bindgen-cli and the Emscripten SDK (`.github/actions/web-tools`, a prebuilt wasm-bindgen and a cached SDK) and runs the script before `bun run build`. The step has `continue-on-error: true`, so a failed Studio build doesn't hold the site; /editor/ then says Studio could not start and links /editor/lite/. CI's wasm32 check (`.github/workflows/ci.yml`, job `wasm32`) compiles `studio-web` for wasm32 on every push and pull request, so a change that breaks the web build fails there.

The Live deploy (`.github/workflows/live-deploy.yml`) runs the script the same way, also `continue-on-error`, and ships the site at live.forbes.red/halo2/, so Studio is at /halo2/editor/ there too ([web-play.md](../runtime/web-play.md#on-liveforbesred)). `web/halo2/public/editor/index.html`'s URLs are relative to its own folder (`../studio/`, `lite/`), so the one page works under either base. There `studio-web_bg.wasm` is a blob in R2: the page reads `../blobs.json` and hands the glue `../blob/<sha256>`; the provider's `imgui-sys-v1.wasm` stays a static asset ([web-play.md](../runtime/web-play.md#heavy-files)).

## Slices

| Slice | What | Needs |
|---|---|---|
| 1 | Studio's shell, tag tree and fields over one loose map; the lite editor beside it (this page) | dear-imgui-rs 0.23's wasm provider, `h2-web` without `module` |
| 2 | move `TagDoc` and `tag_api` into a UI-free crate both builds use; `WebDoc` goes | `scenario_edit::{BspPatch, layout}` moved down to `map` or `tags` |
| 3 | disc images in Studio (a `read_at` source over the picked `File`), then the lite editor goes | a reader that does not hold the disc in the shared memory |
| 4 | list add, remove, duplicate and growth; new strings | slice 2 |
| 5 | `editor-core` on wasm32, and the tools on it | `gfx` without defaults in `h1-assets`, an in-memory map source |
| 6 | the scenario viewport | native-render on WebGPU ([wasm32-port.md](../runtime/wasm32-port.md)) |

## Not verified

- Nothing of Studio's web build has been compiled or run. The checks: `cargo check -p studio --tests` and `cargo xtask test -p studio` (native, with the 0.23 upgrade; the web shell's host tests are in the native test build), `cargo check -p studio --no-default-features --features web` (host) and the same with `--target wasm32-unknown-unknown`, `scripts/studio-web.sh`, and `bun run build` in `web/`.
- That the dear-imgui-rs 0.23 font atlas path (`wasm-font-atlas-experimental`) loads Studio's fonts, and that Studio's docking layout and tables draw through the provider, is read from the crates' sources and the upstream web demo, not from a run.
- No retail map has been opened, edited or saved in Studio in a browser, and no saved copy has been played.
- The lite editor is unchanged apart from its path (now `web/halo2/editor/lite/`): `bun test`, `bun run typecheck`, `bun run build` in `web/`.

## Related

- [web-play.md](../runtime/web-play.md): the site, the worker and the module the lite editor shares.
- [editor.md](editor.md): Studio, the native editor.
- [agent-api.md](agent-api.md): Studio's socket API, whose methods both editors answer in-process.
- [editor-tags.md](editor-tags.md): the field registry and Studio's tag document.
