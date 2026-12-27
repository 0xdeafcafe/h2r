# The editor in the browser

Status: Partly built; the disc path is not yet run in a browser ("Not verified"). live.forbes.red/couch/halo2/edit/ is Studio itself, built for `wasm32-unknown-unknown`: its theme, docking shell and menu bar over the visitor's disc image or game folder, which the site's worker reads where it is, with the disc's maps, the tag tree, the tag fields, fixed-length edits with undo, and a patched copy to download. The scenario viewport and every native-only tool are gated (see "Limits").
Code: `crates/apps/studio/src/web.rs` and `src/web/` (`shell.rs`, `files.rs`, `tree.rs`, `gated.rs`, `page.rs`, `run.rs`), `crates/apps/studio-web/src/lib.rs`, `crates/apps/h2-web/src/doc.rs` (`WebDoc`), `crates/apps/h2-web/src/ranges.rs` (the recorded load and the patch save), `crates/apps/h2-web/src/scenario.rs` (a level's scenario document), `crates/apps/h2-web/src/api.rs`, `crates/apps/h2-web/src/lib.rs` (`h2w_doc_open`, `h2w_doc_save`), `web/couch/halo2/edit/index.html`, `web/src/halo2/studio/` (`main.ts`, `host.ts`, `model.ts`), `web/src/halo2/worker.ts`, `scripts/studio-web.sh`. Tests: `crates/apps/studio/src/web.rs` (`tests`), `crates/apps/h2-web/src/ranges/tests.rs`, `crates/apps/h2-web/src/api/tests.rs`, `web/test/halo2/studio.test.ts`.
Switch: `STUDIO_WEB_PROVIDER_DIR`, `STUDIO_WEB_SKIP_PROVIDER` (build only; [switches.md](../../runtime/switches.md)).

Studio is one crate with two builds. The `native` feature (the default) is `h2studio`, the whole suite. The `web` feature, built with `--no-default-features --features web`, compiles `theme`, `context()` and `web` only; every native dependency is optional and belongs to `native`. The web build's tag document is the web editor's `WebDoc` and its methods are `h2_web::api`'s, Studio's agent API methods by the same names, params and value forms.

Nothing is uploaded and nothing from the game is hosted: the visitor's disc is read in their browser, where it is, and the patched copy is written there.

## The route

| | (a) Studio itself on the web (chosen) | (b) a Solid editor over the Rust model (not taken) |
|---|---|---|
| UI | Dear ImGui through dear-imgui-rs 0.23's wasm provider, an Emscripten build of cimgui sharing the module's memory | Solid, as the rest of the Halo 2 page (`web/src/halo2/`) |
| Graphics | wgpu 30 on WebGPU and winit 0.30 on the page's canvas | none |
| What has to build for wasm32 | `studio` with `--features web`: Dear ImGui, wgpu, winit, `h2-web`, `map`, `tags` | `map` and `tags` |
| Shared with Studio | the shell, the theme, the fonts, the docking layout and the command set | the format crates and the command set |

Route (a) is the design: one editor, one look, and each native part moves to the browser as its crates build for wasm32. Studio's own tag document (`crates/apps/studio/src/app/tag_doc.rs`) is a module of the native build, so the web build uses `WebDoc`, the subset it needs, until the model moves into a crate both builds use (slice 2).

## What blocks wasm32

`std::fs` compiles on `wasm32-unknown-unknown` and fails at run time; `std::process::id`, `Instant::now`, `SystemTime::now` and `thread::spawn` compile and panic when called. A crate is clean when it compiles and the paths the browser calls avoid those.

| Crate | Role | Blockers | Verdict |
|---|---|---|---|
| `map` | cache reader, lossless `MapEditor` | `Map::<File>::open` only, unused | clean |
| `tags` | definitions, schema, field registry, decoders | `repo/*` uses the filesystem; the registry is `include_str!` and `OnceLock` | clean |
| `content`, `host-dirs` | pulled in by `tags` | filesystem and `process::id` behind calls the browser does not make; `host-dirs` reads only the environment | clean |
| `h2-web` | `WebDoc`, `api`, `ranges` | the page imports (`h2w.read_at`) and `h2w_*` exports, behind its `module` feature, and the boot load behind `boot`, both of which Studio leaves off | clean |
| `dear-imgui-rs`, `-wgpu`, `-winit` 0.23 | the UI | `wasm` feature: cimgui from the `imgui-sys-v1` provider; no test engine, multi-viewport, clipboard or ini file on wasm32; the font atlas needs `wasm-font-atlas-experimental` | clean with the provider |
| `editor-core`, `workspace`, `scenario-edit` without `native-preview`, `anim-edit`, `sound-edit`, `bitmap-edit`, `geometry-edit`, `hopper-edit`, `hud-edit`, `content-kit` | the tools' documents | none in the build: files go through `hostfs`, zstd through `zstd-any`, clocks through `timeline::host_clock`; the page gives them the open map's file, with the bytes the tag document reads ([studio-crates.md](studio-crates.md#opening-a-map-in-a-document)) | clean |
| `scenario-edit` with `native-preview` | the viewport | wgpu and native-render ([studio-crates.md](studio-crates.md#the-viewport)) | hard |
| `studio` (`native`) | the rest of `h2studio` | the test engine, `rfd`, the agent API's Unix socket and threads, `libc::kill`, `std::process::Command`, `portable-pty`, `cpal`, `ureq` with TLS, `std::fs` paths, multi-viewport | gated by the `native` feature |

Every crate Studio links, with its state, is in [studio-crates.md](studio-crates.md). The verdicts are read from the manifests and sources; see "Not verified".

## How it runs

```mermaid
sequenceDiagram
    participant P as editor/index.html (studio/main.ts)
    participant I as imgui-sys-v1 (Emscripten)
    participant S as studio-web.wasm
    P->>P: host.ts: globalThis.h2rStudioHost, drops on the canvas
    P->>I: import imgui-sys-v1-wrapper.js (memory, table)
    P->>S: init({ memory })
    S->>S: start(): winit on #studio-canvas
    S->>S: WebGPU device (async), context(), WgpuRenderer
    loop each animation frame
        S->>P: page::take(): the host's events
        S->>S: WebStudio::frame, render
        S->>I: cimgui calls in the shared memory
        S->>P: page::ask(): the shell's requests
    end
```

- The page is a Vite input (`web/couch/halo2/edit/index.html`). `studio/main.ts` sizes the canvas, refuses a browser without `navigator.gpu`, installs the host, imports the provider through the importmap's name and starts the glue with `studio-web_bg.wasm`'s URL from `siteUrl` (a blob on live.forbes.red).
- The page's importmap points `imgui-sys-v1` and `env` at the provider's wrapper, which owns one fixed 512 MiB `WebAssembly.Memory` (`memory_mib` in `scripts/studio-web.sh`) and the function table. Rust's data and stack sit below 64 MiB, the provider's `GLOBAL_BASE`; Rust's table entries start at 4096. The global allocator is `dear_imgui_rs::sys::WasmProviderAllocator` (`studio-web`).
- `run::start` sets a panic hook that writes to the console and the page's status line, makes the page's `performance.now()` and `Date.now()` the host clock (`page::install_clock`), makes the window on `#studio-canvas` with `WindowAttributesExtWebSys::with_canvas`, and runs `EventLoopExtWebSys::spawn_app`. The device is made in a `spawn_local` task (`gfx::GfxContext::new` on `gfx::context::web_instance`, with `GfxOptions::web()` set first: the game's own features and limits, and no compile threads or cache file) and handed to the loop through a thread-local.
- Each frame follows `h2studio`'s `Win::draw`: `prepare_frame`, `Context::frame`, `WebStudio::frame`, `prepare_render`, `try_render` into one render pass, `present`. After the frame, the shell's `Request`s go to the page: the file picker, a download, a link.

## How files get in

Studio never reads the disc. It runs on the main thread, because Dear ImGui's provider and the module share one memory on one thread (dear-imgui-rs `docs/WASM.md`, "Runtime model"), and a page's main thread cannot read a `File` synchronously (`FileReaderSync` is a worker's only). So the page's host (`web/src/halo2/studio/host.ts`) does the reading through the site's own worker (`worker.ts`, `h2-web.wasm`), the one the home screen reads a disc with ([web-play.md](../h2-web/web-play.md)), and hands Studio only what a map's document needs.

```mermaid
sequenceDiagram
    participant S as Studio (main thread)
    participant H as host.ts
    participant W as worker.ts + h2-web.wasm
    participant D as the visitor's disc
    S->>H: request("pickDisc")
    H->>H: pickIso (remember.ts), the remembered entry
    H->>W: isoList, isoMap per map (disc.ts open)
    W->>D: read_at, a few KB at a time
    H-->>S: {kind: "disc", maps}
    S->>H: request("openMap", path)
    H->>W: doc.open {handle, inside}
    W->>W: ranges::record: WebDoc::load over a Recorder
    W-->>H: the ranges buffer (transferred)
    H-->>S: {kind: "opened", ranges}
    S->>S: files.rs: /maps/<name>.map, and WebDoc over it
    S->>H: request("save", name, patches)
    H->>W: doc.save {handle, inside, patches}
    W->>D: read_at the whole map
    W-->>H: the patched map as a Blob
    H->>H: download <map>.edited.map
```

- **The disc.** File > Open disc image (Ctrl or Cmd O) and Open game folder (Ctrl or Cmd Shift O) are the site's pickers (`remember.ts`, `pickIso` and `pickFolder`: `showOpenFilePicker` and `showDirectoryPicker` where the browser has them, which keep the handle in the site's IndexedDB). The entry is the one the home screen keeps, so a disc opened in Studio is the one the game continues with, and the other way round: File > Continue with *name*, and the Maps panel's button, reopen it (`reopen`, which asks the browser for permission again on that click). Elsewhere they are plain file inputs (`.iso`/`.xiso`, `webkitdirectory`) and nothing is remembered. File > Open map files takes loose `.map` files. A disc image or `.map` files dropped on the canvas open the same way (`model.ts`, `routeDrop`); a folder goes through the folder picker. A picker opens on the frame after the menu item or key, inside the browser's user-activation window.
- **The maps.** `disc.ts`'s `open` lists the disc's maps in the worker; the host hands Studio `{kind: "disc", name, maps}` (`model.ts`, `hostEvents`), and Studio lists them in the Maps panel. A disc with one map opens it at once.
- **A map.** The worker loads the map's `WebDoc` over a `Recorder` (`h2_web::ranges::record`), which keeps every byte range the load read: the header, the tag index, the strings and the ordinary metadata, never the map's raw data or BSP regions. `h2w_doc_open` writes them as one buffer (`Ranges::encode`: `"H2RR"`, version 1, the map's base and length in its container, the container's length, then each run), which the worker transfers to the page. `page.rs` checks its size against `MAX_HELD_BYTES` (32 MiB) before copying it into the shared memory, and the shell makes it the file `/maps/<name>.map` (`ranges::SentMap` in `crates/apps/studio/src/web/files.rs`), which the same document opens by its path: the same reads, the same answers, and a read outside the ranges is an error that names the offset, not a stall. One map is there at a time; closing it removes its file. Nothing of the map is kept in the worker.
- **A level.** Tools > Scenario, or the Viewport panel's **Open the level**, asks the worker for the open map's scenario document (`h2w_scenario_open`): it opens the document over the map and the disc's `mainmenu.map`, `shared.map` and `single_player_shared.map`, and sends the blocks it read of each (`h2_web::scenario`, `"H2RS"`). Studio opens the same document from them ([studio-crates.md](studio-crates.md#opening-a-map-in-a-document)).
- **Unsaved edits.** Picking another map while the open one has edits warns in the log; picking it again opens it and drops them.

Between Studio and the host (`globalThis.h2rStudioHost`):

| Direction | Form | Kinds |
|---|---|---|
| host to Studio, taken each frame (`take()`) | `{kind, ...}` | `reading {name}`, `disc {name, maps: [{path, name, kind, scenario, bytes}]}`, `opened {file, ranges: Uint8Array}`, `scenario {file, files: Uint8Array}`, `saved {name, bytes}`, `remembered {name \| null}`, `failed {why}` |
| Studio to host (`request(kind, text, bytes?)`) | a kind, a text, a buffer | `pickDisc`, `pickFolder`, `pickMap`, `continue`, `openMap` (the map's path), `openScenario`, `save` (the file name, the patches) |

A failure in the host, the worker or the module comes back as `failed`; closing a picker says nothing.

## Saving

File > Save patched copy (Ctrl or Cmd S) sends the changes to the disc worker, which has the map's bytes. The page holds only what its load read.

| Open | The buffer | What it carries | Written by |
|---|---|---|---|
| the level | `"H2SC"`, version 2 (`scenario-core`'s `save/carry.rs`, through `SaveJob::carried`) | the whole save: new strings, patches to the metadata, the structures and the raw data, grown lists and geometry, moved tags, the areas record, the decals the save writes into the structures. The tag document's edits are among them (`Session::set_tag_patches`) | `h2_web::scenario::save_carried`, with the native save's own writer |
| the tags alone | `"H2RP"` (`h2_web::ranges::encode_patches`) | each metadata address, its length and its bytes | `h2_web::ranges::save_patched` |

- `h2w_doc_save` reads the map from the disc again and writes it through the lossless `MapEditor`. The copy is made in the worker's memory and comes back as a `Blob`, which the host downloads as `<map>.edited.map`.
- The level's edits count as saved when the copy is written (`Session::landed`).
- A map with no edits is not saved. A change the native save refuses is refused before anything is sent, and a buffer of another version is refused by the worker.

## The window

| Part | What it has |
|---|---|
| Menu bar | File (Open disc image, Open game folder, Open map files, Continue with *name*, Open package or project (gated), Save patched copy, Close map, Back to h2r), Edit (Undo, Redo), View (the panels, Unnamed fields, Reset layout), Tools (each gated tool, with why), Help; the status at its right |
| Maps | the open disc's maps by file and kind, the open one selected, the path, scenario and size as a tooltip; with no disc, Continue with *name* and the two pickers |
| Tags | a filter on `group:path`, or the tree by group and folder (`tree::TagTree`) |
| Tag data | breadcrumbs, then the rows of `tag.data`: lists open their elements, enums are combos, flags are checkboxes, the rest is typed text written by `tag.set` on Enter; read-only rows say why |
| Viewport | the open map's level: a button that opens it, its triangle and placement counts, and what a level lacks here |
| Scenario (Tools > Scenario) | the level in the new shell's screens, over the panels: the picture, the gizmo, picking, the camera, undo, duplicate, delete, volumes ([viewport-desk.md](viewport-desk.md#the-shell)). Tools > Tags goes back. Help > Keyboard shortcuts opens in the same place |
| Log | each open, write, undo, save, refusal and failure |
| Not in the browser | the table of `gated::GATED` |

The layout is `Keys::layout` in `shell.rs` (Maps over Tags on the left), applied with `DockLayoutApply::IfMissing` on the first frame (always, as nothing is saved) and with `Replace` on View > Reset layout. Undo is Ctrl or Cmd Z, redo Shift+Z or Y, except while a text field has focus. They change the level while it is in front, and the tags otherwise. The panels keep their places while the level is in front.

## One command set

| Method | Params | Answers |
|---|---|---|
| `session.methods` | | every method with its params and result |
| `session.status` | | the map, tags edited, changed runs and bytes, `can_undo`, `can_redo` |
| `tag.list` | `group?`, `name?`, `limit?` | `total` and `{id, group, name, size, access, edited}` |
| `tag.data` | `tag`, `path?` (a list element), `unnamed?` | the rows: path, label, type, value, file value, edited, editable or `read_only`, choices, bits, groups, count |
| `tag.elements` | `tag`, `path` (a list), `offset?`, `limit?` | `count` and each element's path |
| `tag.set` | `tag`, `path`, `value` | the value as `tag.data` shows it; one undo step |
| `doc.undo`, `doc.redo` | | `done`, `can_undo`, `can_redo`, `log` |
| `doc.diff` | | each changed metadata run and the tags it touches |

The names are `studio_proto::method`'s; the test `the_names_are_studios` fails when one drifts. Paths and values follow `crates/apps/studio/src/app/tag_api.rs`: `parts[1].speed`, `+0x14` for an unnamed field, enum names, flag-name lists, `group:name` or null for references, hex for data. `tag` takes a datum (`0x...` or a number), `group:name` or a name. Studio's web build calls them in-process (`h2_web::api`); no socket serves them in the browser.

## Limits

Every native part the web build leaves out is a row of `gated::GATED`, shown in the **Not in the browser** panel and named where the native menu would offer it.

| Part | Why not in the browser | Instead |
|---|---|---|
| The level's art | the worker's read leaves out the models, textures and light; the sky and the lit objects draw through the game's renderer ([viewport-desk.md](viewport-desk.md#the-picture)) | the level's shape in grey, with its placements, volumes and gizmo |
| Block-out, cinematics, encounters, creatures and lighting in a level | each has a document of its own with files beside the map | placements, areas, collision and paths |
| HUD editor | its panel is native; `hud-edit` draws its picture on the CPU and builds for wasm32 | the HUD's tags in the fields |
| Scripts, Variants, Playlists, UI Screens, Textures, Modeling, Animation and Sound tools | their panels are native, and the open map's file has only the bytes the tag and scenario documents read ([studio-crates.md](studio-crates.md#opening-a-map-in-a-document)) | their tags in the fields |
| Packages and projects | the page has no way to put a package folder in its files | the disc's maps |
| Native file dialogs | `rfd` | the browser's file and folder pickers, or a drop |
| Saving over the source | a page cannot write the visitor's files | the `<map>.edited.map` download |
| Play and pair | `std::process::Command`, a Unix socket, `libc::kill` | none |
| Agent API socket | a Unix socket server on its own thread | the methods in-process |
| Console | `portable-pty` | none |
| Sound audition | `cpal` | none |
| Announcer voice and image generation | `ureq` with TLS, `std::process::Command` | none |
| Screenshots and scripted input | Dear ImGui's test engine is native-only | none |
| Windows outside the main window | no multi-viewport on one canvas | panels dock inside the page |
| Clipboard | dear-imgui-rs 0.23 wires none on wasm32 | copying works inside the page |
| Saved layout | the ini file on disk | the default layout each visit |

The document's own rules:

- Writes are fixed length and in the ordinary metadata only: a list's count and address, data lengths and raw pointers are shown and refused (`api::STRUCTURAL`).
- The scenario tag is read only (`doc::SCENARIO_OWNED`); tags in a structure BSP region and tags with no data here show no fields.
- A string ID takes only a string the map has; the web editor does not add strings (`MapEditor::add_string` is the later path).
- WebAssembly memory does not shrink, and Studio's is fixed, so a map whose tags take over 32 MiB is refused before they are copied in, and so is a level whose files are too big for the memory ([studio-crates.md](studio-crates.md#memory)). Its log line gives both sizes. The largest retail map sends 8.5 MiB ([document-memory.md](notes/document-memory.md)).
- The download is `<map>.edited.map`, so it never replaces the visitor's file by its name alone.
- The renderer is WebGPU only. A browser without `navigator.gpu` gets the page's message.

## Building it

`scripts/studio-web.sh` writes `web/public/halo2/studio/` (ignored by git), which Vite copies into the site and builds the page from `web/couch/halo2/edit/index.html`:

| Step | Command | Output |
|---|---|---|
| the module | `cargo rustc -p studio-web --lib --release --target wasm32-unknown-unknown -- -C link-arg=--import-memory -C link-arg=--export-memory -C link-arg=--initial-memory=67108864 -C link-arg=--max-memory=536870912 -C link-arg=--import-table -C link-arg=--growable-table -C link-arg=--table-base=4096` | `studio_web.wasm` |
| the glue | `wasm-bindgen --target web --no-typescript --out-name studio-web` (wasm-bindgen-cli 0.2.130, the lock's) | `studio-web.js`, `studio-web_bg.wasm` |
| the provider | in a dear-imgui-rs v0.23.0 checkout with submodules and `SHARED_MEMORY_SIZE` set to the module's memory: `cargo run -p xtask -- build-cimgui-provider --out-dir web/public/halo2/studio` (Emscripten 7.0.1, libclang for bindgen) | `imgui-sys-v1.js`, `.wasm`, `-wrapper.js` |

The Pages workflow (`.github/workflows/pages.yml`, "Build Studio for the browser") installs wasm-bindgen-cli and the Emscripten SDK and runs the script before `bun run build`. The step has `continue-on-error: true`, so a failed Studio build doesn't hold the site, but the step after it writes an error annotation on the run; the page then says Studio could not start. The page's host and the worker are the site's own, built by `bun run build`, and `h2-web.wasm` (`bun run wasm`) carries `h2w_doc_open`, `h2w_scenario_open` and `h2w_doc_save`.

CI's wasm32 check (`.github/workflows/ci.yml`, job `wasm32`) compiles `studio-web` and, in a step of their own, the tools' documents for wasm32 on every push and pull request, so a change that breaks either fails there. On the host, `cargo xtask test -p studio` and `cargo xtask check` run `cargo check -p studio --no-default-features --features web` (`studio_web_check` in `crates/tools/xtask/src/main.rs`), the one build of the web feature set that needs no wasm32 toolchain: a native-gated module reached from `theme`, `web` or `h2-web` fails it.

Live reuses a complete Pages bundle from the same master commit ([deploy from CI](../../live/live-worker/live-worker-deploy.md#deploy-from-ci)). Otherwise the deploy workflow (`.github/workflows/live-deploy.yml`) runs the script in its own job (`web (studio)`), also `continue-on-error` with an error annotation when it fails (and a check that the module and the provider's three files exist), hands `web/public/halo2/studio/` to the deploy job as an artifact, and ships the site at live.forbes.red, so Studio is at /couch/halo2/edit/ there too; `/sofa/halo2/edit` and the old `/halo2/editor/` go there ([web-play.md](../h2-web/web-play.md#on-liveforbesred)). The page's importmap names the public files' path (`/halo2/studio/`) and the rest goes through `publicPath` (`web/src/halo2/siteBlobs.ts`). There `studio-web_bg.wasm` is a blob in R2: `main.ts` asks `siteUrl` and hands the glue `/halo2/blob/<sha256>`; the provider's `imgui-sys-v1.wasm` stays a static asset ([web-play.md](../h2-web/web-play.md#heavy-files)).

## Slices

| Slice | What | Needs |
|---|---|---|
| 1 | Studio's shell, tag tree and fields over one map | dear-imgui-rs 0.23's wasm provider, `h2-web` without `module` |
| 2 | move `TagDoc` and `tag_api` into a UI-free crate both builds use; `WebDoc` goes | `scenario_edit::{BspPatch, layout}` moved down to `map` or `tags` |
| 3 | disc images and game folders in Studio through the site's worker, the recorded load and the worker's save, the disc remembered with the game's (this page) | `h2-web`'s `ranges` |
| 3b | the loose tag repository in the browser ("The tag repository in the browser"), and Studio reading tags from it | slice 2 |
| 4 | list add, remove, duplicate and growth; new strings | slice 2 |
| 5 | the tools' panels over their documents | the worker recording those documents' reads ([studio-crates.md](studio-crates.md#opening-a-map-in-a-document)) |
| 6 | the scenario viewport | [studio-crates.md](studio-crates.md#the-viewport), and native-render on WebGPU ([wasm32-port.md](../web-runtime/wasm32-port.md)) |

## The tag repository in the browser

Slice 3b, the owner's "non-built maps" direction ([tag-repo.md](../../formats/tags/tag-repo.md), [asset-store.md](../../tools/workspace/asset-store.md)): the disc's tags taken apart once into a repository in the browser, which Studio edits and the game assembles its levels from, so neither holds a built map.

- **Where.** The origin private file system (OPFS), under `h2r-tags/<disc fingerprint>/`, the same files `TagRepo` keeps on disk: one loose tag per file (`tags::repo::format`), the manifests and headers by map, `extract.toml`. The disc worker writes and reads them synchronously through `FileSystemSyncAccessHandle`, which suits `TagRepo`'s synchronous file API better than IndexedDB's asynchronous one, and bulk writes are faster. The main thread reads OPFS only asynchronously, and Studio asks the worker for tags anyway. IndexedDB keeps only the remembered handles (`remember.ts`), which only it can hold.
- **The fingerprint.** The image's name and size and the SHA-256 of its `default.xbe`, so two discs never mix.
- **Raw data stays on the disc.** A loose tag's raw entry already names its cache file, offset, length and SHA-256; the worker reads it from the disc when asked. The repository holds tag trees, megabytes, not the disc's gigabytes.
- **Extraction** runs in the worker, one map at a time when Studio first opens it, through `MapSource` over `PageFile`; `TagRepo`'s storage goes behind a trait both the file system and OPFS implement.
- **Studio** shows a map's tags from its manifest and asks the worker for each tag's tree as it is opened; its edits are `workspace::edits` lines kept beside the repository. That needs slice 2's document over loose tags.
- **The game** assembles a level from the repository, as `store-maps` does natively (asset-store AS2), which is off there too.

## Not verified

- Nothing of Studio's web build has been compiled or run; the shell, the theme and `h2-web` were read for native-only modules, not built. The checks: `cargo check -p studio --tests` and `cargo xtask test -p studio` (native, with the 0.23 upgrade; the web shell's host tests are in the native test build), `cargo check -p studio --no-default-features --features web` (host) and the same with `--target wasm32-unknown-unknown`, `scripts/studio-web.sh`, and `bun run build` in `web/`.
- That the dear-imgui-rs 0.23 font atlas path (`wasm-font-atlas-experimental`) loads Studio's fonts, and that Studio's docking layout and tables draw through the provider, is read from the crates' sources and the upstream web demo, not from a run.
- No retail disc has been opened in Studio in a browser; no retail map has been opened, edited or saved there, and no saved copy has been played. The recorded load, the file made of it and the worker's save are proven on a small built map at an offset in an image (`h2-web` `ranges::tests`, `studio` `web::tests`), and the host's events and drop routing in `bun test` (`studio.test.ts`); the host, the worker's `doc.open` and `doc.save` and `page.rs` have not run.
- `page.rs` and `run.rs` (wasm32 only) and `h2-web`'s exports have not been compiled for wasm32 with these changes: `cargo check -p studio-web --target wasm32-unknown-unknown`, `cargo build -p h2-web --target wasm32-unknown-unknown`.
- The module's memory with a map open is not measured in a browser.

## Related

- [studio-crates.md](studio-crates.md): every crate Studio links and whether it builds for wasm32, and the plan for the viewport.
- [web-play.md](../h2-web/web-play.md): the site, its picker, the remembered disc, the worker and the module Studio reads the disc through.
- [editor.md](../studio/editor.md): Studio, the native editor.
- [agent-api.md](../studio/agent-api/agent-api.md): Studio's socket API, whose methods the web build answers in-process.
- [editor-tags.md](../studio/editor-tags.md): the field registry and Studio's tag document.
