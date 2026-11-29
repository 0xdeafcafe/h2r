# The editor in the browser

Status: Partly built. h2r.forbes.red/editor opens a map from the visitor's own disc image or game folder, shows its tags as a tree and a tag's fields through the field registry, edits fixed-length fields in memory with undo, and downloads a patched copy. Lists do not grow, strings are not added, the scenario and BSP regions are read only, and there is no viewport.
Code: `crates/apps/h2-web/src/doc.rs` (`WebDoc`), `crates/apps/h2-web/src/api.rs` (`call`, the methods), `crates/apps/h2-web/src/lib.rs` (`h2w_doc_*`), `play/src/editor/` (`Editor.tsx`, `doc.ts`, `model.ts`), `play/editor/index.html`. Tests: `crates/apps/h2-web/src/api/tests.rs`, `play/test/editor.test.ts`.
Switch: none.

The web editor is a second page of the static site. Its user interface is Solid in `play/`; its model is the Rust format crates (`map`, `tags`) built to `wasm32-unknown-unknown` in the same Web Worker and module as [web-play.md](../runtime/web-play.md). The page drives the model with Studio's agent API methods, by the same names, params and value forms, so one command set serves `h2-editor`'s socket and the browser. Nothing is uploaded and nothing from the game is hosted: the visitor's files are read in their browser and the patched copy is written there.

## The route

| | (a) Studio itself on the web | (b) a Solid editor over the Rust model (chosen) |
|---|---|---|
| UI | Dear ImGui is C++: needs emscripten, or a rewrite of every panel in a pure-Rust toolkit | Solid, as the rest of `play/`; DOM text, forms and file pickers come free |
| Graphics | wgpu and winit on wasm32 need wasm-bindgen and web-sys, which the site does not use | none yet; a viewport is a later WebGPU canvas |
| What has to build for wasm32 | all of `studio` and its dependency tree (table below) | `map` and `tags`, which build today |
| Shared with Studio | the whole app | the format crates and the command set (method names, params, value forms) |
| First useful slice | months of porting before anything opens | one page and two Rust modules |

Route (b) is the design. Studio's tag model (`crates/apps/studio/src/app/tag_doc.rs`, `tag_api.rs`) sits inside the GUI crate and depends on `scenario-edit`, which pulls in wgpu, so the browser has its own document, `WebDoc`, the subset it needs. The two converge by moving that model into a crate both use (slices below), not by porting the GUI.

## What blocks wasm32

`std::fs` compiles on `wasm32-unknown-unknown` and fails at run time; `std::process::id`, `Instant::now`, `SystemTime::now` and `thread::spawn` compile and panic when called. A crate is clean when it compiles and the paths the browser calls avoid those.

| Crate | Role | Blockers | Verdict |
|---|---|---|---|
| `map` | cache reader, lossless `MapEditor` | `Map::<File>::open` only, unused | clean |
| `tags` | definitions, schema, field registry, decoders | `repo/*` uses the filesystem; the registry is `include_str!` and `OnceLock` | clean |
| `content`, `host-dirs` | pulled in by `tags` | filesystem and `process::id` behind calls the browser does not make; `host-dirs` reads only the environment | clean |
| `editor-core` | map sources, undo, tag bundles | `h1-assets` takes `gfx` with its default `gpu` feature (wgpu); sources open paths | gate: `gfx` without defaults, an in-memory source |
| `workspace` | package builds onto a `TagSet` | `game` always pulls `zstd` (C); `live-proto` needs wasm-bindgen on wasm32; `Instant::now` in `kits.rs` and `project_build.rs` | hard until `zstd` and `live-proto` are gated |
| `anim-edit`, `sound-edit`, `bitmap-edit` | edit documents | none found (`audio` without its `cpal` default) | clean |
| `geometry-edit`, `hopper-edit` | modelling writes, playlists | inherit `editor-core`; `hopper-edit` also `live-proto` | gate |
| `scenario-edit`, `hud-edit` | placements, HUD | direct `wgpu`, `native-render`, `Instant::now` in `session.rs` | hard: split the render half out |
| `studio` | `h2-editor` | Dear ImGui C++ bindings, wgpu and winit (wasm-bindgen), `rfd` dialogs, Unix sockets for the agent API, `libc::kill`, `std::process::Command`, threads, `ureq` with TLS, `portable-pty`, `cpal` | hard |

Survey by reading the manifests and sources; nothing was built (see "Not verified").

## How it works

```mermaid
sequenceDiagram
    participant E as Editor.tsx
    participant W as worker.ts
    participant R as h2-web.wasm
    E->>W: doc.open {handle, inside?}
    W->>R: h2w_doc_open
    R->>W: read_at (FileReaderSync)
    R-->>E: session.status
    E->>W: doc.call {method, params}
    W->>R: h2w_doc_call (JSON)
    R-->>E: tag.list / tag.fields / tag.set ...
    E->>W: doc.save
    W->>R: h2w_doc_save, then h2w_saved_ptr/len
    W-->>E: Blob, downloaded as <map>.edited.map
```

- The page opens files with `open` in `play/src/disc.ts` (the site's picker and report); `Opened.where` names the worker's handle for a map and, in a disc image, the map's path.
- `WebDoc::load` reads the map's tag index and its whole ordinary metadata into memory. Edits are a byte overlay on it with an undo stack (`WebDoc::write`, `undo`, `redo`), as Studio's `TagDoc` keeps them.
- Layouts come from `tags::registry::Registry::builtin()`: every byte of each group's root and list elements as a labelled, typed field ([editor-tags.md](editor-tags.md)).
- `WebDoc::save` reads the source again through the page and writes it through `MapEditor::patch_metadata` and `MapEditor::write_to` into memory: every other byte is the source's, and the header checksum is refreshed. The worker copies the bytes into a Blob and the module frees them.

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

The names are `studio_proto::method`'s; the test `the_names_are_studios` fails when one drifts. Paths and values follow `crates/apps/studio/src/app/tag_api.rs`: `parts[1].speed`, `+0x14` for an unnamed field, enum names, flag-name lists, `group:name` or null for references, hex for data. `tag` takes a datum (`0x...` or a number), `group:name` or a name. The params and results are a subset of Studio's, with no field Studio lacks.

## Interfaces

| Export | Does |
|---|---|
| `h2w_doc_open(handle, path)` | opens the loose map `handle` (empty `path`) or the map at `path` in the disc image; answers `session.status` |
| `h2w_doc_call(json)` | `{"method", "params"}` through `api::call_text` |
| `h2w_doc_save()` | writes the patched copy into the saved buffer; answers `{bytes, name}` |
| `h2w_saved_ptr`, `h2w_saved_len`, `h2w_saved_free` | the saved buffer, and its release |

The worker's ops are `doc.open`, `doc.call` and `doc.save` (`play/src/protocol.ts`). The page is `play/editor/index.html`, a second Vite input (`play/vite.config.ts`) served at `/editor/` as a static file, so Pages needs no 404 fallback. The home screen's **Editor** item links to it (`play/src/Home.tsx`).

## Rules and limits

- Writes are fixed length and in the ordinary metadata only: a list's count and address, data lengths and raw pointers are shown and refused (`api::STRUCTURAL`).
- The scenario tag is read only (`doc::SCENARIO_OWNED`); tags in a structure BSP region and tags with no data here show no fields.
- A string ID takes only a string the map has; the web editor does not add strings (`MapEditor::add_string` is the later path).
- The whole metadata of the open map and, at save, the whole patched map sit in the module's memory. WebAssembly memory does not shrink, so a large campaign map keeps its peak until the page reloads.
- The download is `<map>.edited.map`, so it never replaces the visitor's file by its name alone.

## Slices

| Slice | What | Needs |
|---|---|---|
| 1 | tag tree, field rows, fixed-length edits, undo, patched copy (this page) | `map`, `tags` |
| 2 | move `TagDoc` and `tag_api` into a UI-free crate Studio and `h2-web` both use; `WebDoc` goes | `scenario_edit::{BspPatch, layout}` moved down to `map` or `tags` |
| 3 | list add, remove, duplicate and growth; new strings | slice 2 |
| 4 | `editor-core` on wasm32: `gfx` without defaults in `h1-assets`, an in-memory map source | slice 2 |
| 5 | a viewport on a WebGPU canvas | the render half of `scenario-edit` split from its model |

## Not verified

- Nothing here has been built or run: `cargo check -p h2-web --target wasm32-unknown-unknown`, `cargo xtask test -p h2-web`, and `bun test`, `bun run typecheck`, `bun run build` in `play/`.
- That `tags` and `content` compile for `wasm32-unknown-unknown` is read from their sources, not from a build.
- No retail map has been opened, edited or saved in a browser, and no saved copy has been played.

## Related

- [web-play.md](../runtime/web-play.md): the site, the worker and the module this page shares.
- [agent-api.md](agent-api.md): Studio's socket API, whose methods this page answers.
- [editor-tags.md](editor-tags.md): the field registry and Studio's tag document.
