# The editor in the browser

Status: Partly built; the disc path is not yet run in a browser ("Not verified"). live.forbes.red/ick is Studio itself, built for `wasm32-unknown-unknown`, over the visitor's disc image or game folder, which the site's worker reads where it is: Home with the disc's maps, the Library, the tag screen, the level with its tools, undo, saving into a package, and a patched copy to download. The native-only tools are gated (see "Limits").
Code: `crates/apps/studio/src/web.rs` and `src/web/` (`shell.rs`, `editor.rs`, `start.rs`, `files.rs`, `kept.rs`, `gated.rs`, `page.rs`, `run.rs`), `src/app/browser.rs` and `src/ui/browser.rs`, `crates/apps/studio-web/src/lib.rs`, `crates/apps/h2-web/src/doc.rs` (`WebDoc`), `crates/apps/h2-web/src/ranges.rs` (the recorded load and the patch save), `crates/apps/h2-web/src/scenario.rs` (a level's scenario document), `crates/apps/h2-web/src/api.rs`, `crates/apps/h2-web/src/lib.rs` (`h2w_doc_open`, `h2w_doc_save`), `web/ick.html`, `web/src/halo2/studio/` (`main.ts`, `host.ts`, `kept.ts`, `fromDisc.ts`, `tagLists.ts`, `model.ts`), `web/src/halo2/worker.ts`, `scripts/studio-web.sh`. Tests: `crates/apps/studio/src/web.rs` (`tests`), `crates/apps/h2-web/src/ranges/tests.rs`, `crates/apps/h2-web/src/api/tests.rs`, `web/test/halo2/studio.test.ts`.
Switch: `STUDIO_WEB_PROVIDER_DIR`, `STUDIO_WEB_SKIP_PROVIDER` (build only; [switches.md](../../runtime/switches.md)).

Studio is one crate with two builds. The `native` feature (the default) is `h2studio`, the whole suite. The `web` feature, built with `--no-default-features --features web`, compiles the native build's own files of the shell, the kit, the tag screen and the level's viewport ([viewport-desk.md](viewport-desk.md#the-shell)); every native dependency is optional and belongs to `native`. Its tag document is Studio's `TagDoc`. The worker's is the web editor's `WebDoc`, with `h2_web::api`'s methods: Studio's agent API methods by the same names, params and value forms.

Nothing is uploaded and nothing from the game is hosted: the visitor's disc is read in their browser, where it is, and the patched copy is written there.

**View > Theme** and **Settings > Appearance** share the
[Studio palette](../studio/component-kit.md#colour). The loading page
reads `h2r.studio.theme` before starting WebAssembly. `crates/apps/studio/src/web/page.rs`
sets the background and browser tab colour with the canvas, including
when the computer's appearance changes.

## The route

| | (a) Studio itself on the web (chosen) | (b) a Solid editor over the Rust model (not taken) |
|---|---|---|
| UI | Dear ImGui through dear-imgui-rs 0.23's wasm provider, an Emscripten build of cimgui sharing the module's memory | Solid, as the rest of the Halo 2 page (`web/src/halo2/`) |
| Graphics | wgpu 30 on WebGPU and winit 0.30 on the page's canvas | none |
| What has to build for wasm32 | `studio` with `--features web`: Dear ImGui, wgpu, winit, `h2-web`, `map`, `tags` | `map` and `tags` |
| Shared with Studio | the shell, the theme, the fonts, the docking layout and the command set | the format crates and the command set |

Route (a) is the design: one editor, one look, and each native part moves to the browser as its crates build for wasm32. Studio's tag document is a crate, `crates/tools/tag-document`, which the native build, the page and the page's workers all use.

## What blocks wasm32

`std::fs` compiles on `wasm32-unknown-unknown` and fails at run time; `std::process::id`, `Instant::now`, `SystemTime::now` and `thread::spawn` compile and panic when called. A crate is clean when it compiles and the paths the browser calls avoid those.

| Crate | Role | Blockers | Verdict |
|---|---|---|---|
| `map` | cache reader, lossless `MapEditor` | `Map::<File>::open` only, unused | clean |
| `tags` | definitions, schema, field registry, decoders | `repo/*` uses the filesystem; the registry is `include_str!` and `OnceLock` | clean |
| `content`, `host-dirs` | pulled in by `tags` | filesystem and `process::id` behind calls the browser does not make; `host-dirs` reads only the environment | clean |
| `h2-web` | `WebDoc`, `api`, `ranges` | the page imports (`h2w.read_at`) and `h2w_*` exports, behind its `module` feature, and the boot load behind `boot`, both of which Studio leaves off | clean |
| `dear-imgui-rs`, `-wgpu`, `-winit` 0.23 | the UI | `wasm` feature: cimgui from the `imgui-sys-v1` provider; no test engine, multi-viewport, native clipboard backend or ini file on wasm32; the font atlas needs `wasm-font-atlas-experimental` | clean with the provider |
| `editor-core`, `workspace`, `scenario-edit` without `native-preview`, `anim-edit`, `sound-edit`, `bitmap-edit`, `geometry-edit`, `hopper-edit`, `hud-edit`, `content-kit` | the tools' documents | none in the build: files go through `hostfs`, zstd through `zstd-any`, clocks through `timeline::host_clock`; the page gives them the open map's file, with the bytes the tag document reads ([studio-crates.md](studio-crates.md#opening-a-map-in-a-document)) | clean |
| `scenario-edit` with `native-preview` | the viewport | wgpu and native-render ([studio-crates.md](studio-crates.md#the-viewport)) | hard |
| `studio` (`native`) | the rest of `h2studio` | the test engine, `rfd` (through `host-shell`), the agent API's Unix socket and threads, `libc::kill`, `std::process::Command`, `portable-pty`, `cpal`, `ureq` with TLS, `std::fs` paths, multi-viewport | gated by the `native` feature |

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

- The page is a Vite input (`web/ick.html`). `studio/main.ts` sizes the canvas, refuses a browser without `navigator.gpu`, installs the host, imports the provider through the importmap's name and starts the glue with `studio-web_bg.wasm`'s URL from `siteUrl` (a blob on live.forbes.red).
- When the module ends without a word of its own, as it does without memory, `studio/stopped.ts` has the words the page shows over the canvas, with **Try again** and the technical details. The next start says that the workspace stopped, and leaves it closed after two such ends.
- The page's importmap points `imgui-sys-v1` and `env` at the provider's wrapper, which owns one fixed 1 GiB `WebAssembly.Memory` (`memory_mib` in `scripts/studio-web.sh`) and the function table. Rust's data and stack sit below 64 MiB, the provider's `GLOBAL_BASE`; Rust's table entries start at 4096. The global allocator is `dear_imgui_rs::sys::WasmProviderAllocator` (`studio-web`).
- `run::start` sets a panic hook that writes to the console and the page's status line, makes the page's `performance.now()` and `Date.now()` the host clock (`page::install_clock`), makes the window on `#studio-canvas` with `WindowAttributesExtWebSys::with_canvas`, and runs `EventLoopExtWebSys::spawn_app`. The device is made in a `spawn_local` task (`gfx::GfxContext::new` on `gfx::context::web_instance`, with `GfxOptions::web()` set first: the game's own features and limits, and no compile threads or cache file) and handed to the loop through a thread-local.
- Each frame follows `h2studio`'s `Win::draw`: `prepare_frame`, `Context::frame`, `WebStudio::frame`, `prepare_render`, `try_render` into one render pass, `present`. After the frame, the shell's `Request`s go to the page: the file picker, a download, a link.

### Clipboard

With the canvas focused, use the browser’s Copy, Cut and Paste commands or
Cmd or Ctrl with C, X and V. An active text field owns the command, even
when read-only. Otherwise the focused pane handles it through Studio’s
shortcut table. Studio exports placements and groups of fields as tab-separated
text and list entries as JSON. It keeps its typed clip for a matching paste.
A paste without readable plain text leaves the selection alone.

`crates/apps/studio/src/web/run/events.rs` captures the three shortcuts
before winit can cancel them. Only the trusted clipboard event runs the
command. It finishes pending input and runs the control in an input frame
while the browser still grants access to `clipboardData`. `crates/apps/studio/src/web/editor.rs`
collects Studio’s outgoing text in that frame. `crates/apps/studio/src/web/clipboard.rs` isolates
the result so a declined copy or cut cannot publish an earlier selection.
Buttons that only set the local clipboard stay within the page.

## How files get in

Studio never reads the disc. It runs on the main thread, because Dear ImGui's provider and the module share one memory on one thread (dear-imgui-rs `docs/WASM.md`, "Runtime model"), and a page's main thread cannot read a `File` synchronously (`FileReaderSync` is a worker's only). So the page's host (`web/src/halo2/studio/host.ts`) does the reading through the site's own worker (`worker.ts`, `h2-web.wasm`), the one the home screen reads a disc with ([web-play.md](../h2-web/web-play.md)), and hands Studio only what a map's document needs.

```mermaid
sequenceDiagram
    participant S as Studio (main thread)
    participant H as host.ts
    participant W as worker.ts + h2-web.wasm
    participant D as the visitor's disc
    S->>H: request("pickDisc")
    H->>H: Open or resolve the shared source (browserDisc.ts)
    H->>W: isoList, isoMap per map (disc.ts open)
    W->>D: read_at, a few KB at a time
    H-->>S: {kind: "disc", maps}
    S->>H: request("openMap", path, saved geometry)
    H->>W: doc.lay {handle, inside, patch}, when geometry was saved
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

- **The disc.** Home has **Open disc image** and **Open game folder**
  beside each other. File provides the same commands (Ctrl or Cmd O and
  Ctrl or Cmd Shift O), and the canvas accepts either as a drop.
  **Open map files** and drops of loose `.map` files still open for
  inspection, including a folder with only maps. WAV and FLAC files open
  as sounds and `.h2pkg` files as packages. The picker opens on the
  frame after the command, inside the browser's user-activation window.
- **The shared place.** Home's **Disc settings** shows the name and type
  of the read-only place under **Location**, with **Change**
  and **Forget**. The choices
  are an ISO file, a directory with a Halo 2 ISO, and an extracted game
  directory. A directory is listed again on each open. If several Halo 2
  ISOs are found, Studio offers a choice and keeps the selected relative
  path with the directory handle. Chrome and Edge can remember the
  selected place, including a drop with a handle. If a place is missing,
  Studio names it and offers **Try again** and **Choose another place**.
- **Opening at startup.** The host uses the same resolver as the game
  (`browserDisc.ts`, [The shared disc](../h2-web/web-play.md#the-shared-disc)).
  It opens an allowed place, a completed browser copy or an image lent by
  a tab of the same origin. The game's boot mark has no effect on Studio.
  If a click is needed, **Load <name>** comes first on Home. Choose
  **Allow on every visit** in the browser's permission box when it is
  offered.
- **Keeping a copy.** Safari and Firefox use plain file and folder
  pickers or a drop. After opening a disc, **Keep a copy in this browser**
  shows the space it needs and lets either page open it on later visits.
  In Chrome and Edge this is a secondary action in **Disc settings**.
  Copying takes place in a worker and shows progress and **Cancel**.
  **Browser copy** names the saved copy. **Remove it from this browser**
  lists the space it frees. Complete game
  folders are composed as images for the worker and can be copied this
  way. The copy starts only when requested. The disc and its name stay
  in this browser.
- **The maps.** `disc.ts`'s `open` lists the disc's maps in the worker; the host hands Studio `{kind: "disc", name, maps}` (`model.ts`, `hostEvents`), and Studio lists them on Home ([below](#what-a-level-is-called)). Studio asks for the map of a disc with one at once.
- **A map.** The worker loads the map's `WebDoc` over a `Recorder` (`h2_web::ranges::record`). It records the header, tag index, strings and ordinary metadata. It reads outgoing references from that metadata and the BSPs. The BSP payloads stay on the worker. `h2w_doc_open` transfers one buffer (`Ranges::encode`, `"H2RR"`, version 2) with the map's base and length, the container's length, the runs and a length-prefixed list of references in map order. `page.rs` checks its size against `MAX_HELD_BYTES` (32 MiB) before copying it into shared memory. The shell keeps the links for the Library and makes the runs into `/maps/<name>.map` (`ranges::SentMap` in `crates/apps/studio/src/web/files.rs`). `TagDoc::load` opens it by path. A read outside the ranges reports the offset. Closing the map removes its file.
- **A level.** Studio asks the worker for the map's scenario document as soon as its tags are open (`h2w_scenario_open`), and File > Open the level asks again when it could not be read. The worker opens the document over the map and the disc's `mainmenu.map`, `shared.map` and `single_player_shared.map`, and sends the blocks it read of each (`h2_web::scenario`, `"H2RS"`). Studio opens the same document from them ([studio-crates.md](studio-crates.md#opening-a-map-in-a-document)). The page in front stays there while it is read, and Home says what is being read; the level takes its place unless the visitor has gone to another page (`Editor::waits`, `crates/apps/studio/src/web/editor.rs`). No tab of the level's scenario tag opens beside it. The tag opens when the level cannot be read or its reading is stopped, and a shared map, which has no level, opens its first tag.
- **Unsaved edits.** Picking another map while the open one has edits warns and says which are lost, a changed shape's among them; picking it again opens it. The tags' edits are offered when the first map opens again ([Saving](#saving)). One thing is read at a time.

Between Studio and the host (`globalThis.h2rStudioHost`):

| Direction | Form | Kinds |
|---|---|---|
| host to Studio, taken each frame (`take()`) | `{kind, ...}` | `reading {name}`, `disc {name, maps: [{path, name, kind, scenario, bytes}]}`, `opened {file, ranges: Uint8Array, laid}` (`laid`: with its saved geometry), `unlaid {file, why}`, `scenario {file, files: Uint8Array}`, `bytes {id, files: Uint8Array}` or `bytes {id, why}`, `saved {name, bytes}`, `patched {file, sha256, patch: Uint8Array}` or `patched {file, why}`, `cutting {level, doing, done, of}`, `cut {level, bytes: Uint8Array, kept, unkept?}` or `cut {level, why}`, `file {name, bytes: Uint8Array}`, `dropped {name, bytes: Uint8Array}`, `remembered {name \| null}`, `discStorage {data}` (JSON settings and progress), `discNote {text}`, `kept {path, bytes: Uint8Array}`, `failed {why}` |
| Studio to host (`request(kind, text, bytes?)`) | a kind, a text, a buffer | `pickDisc`, `pickFolder`, `pickIsoFolder`, `pickMap`, `continue`, `selectDiscIso` (relative path), `forgetDiscPlace`, `keepDisc`, `cancelDiscCopy`, `removeDiscCopy`, `openMap` (`{path, sha256?}` as JSON, the saved geometry's patch), `openScenario`, `readBytes` (`h2_web::on_demand::Ask` as JSON), `readNames` (the same, of the disc's `mainmenu.map` with no map open), `save` (the file name, the patches), `patch` (what it is called, the changes), `pickMaterial`, `pickPicture`, `pickClip`, `pickMesh`, `pickScript`, `pickSound`, `pickText` (the endings it takes), `cut` (a level), `stopCut`, `download` (the file name, its bytes), `keep` (a file's path, its bytes), `drop` (a file's path) |

A failure in the host, the worker or the module comes back as `failed`; closing a picker says nothing.

### What a level is called

`App::name_of_map` (`app/browser/level_names.rs`) names a level for Home, Games, **Open**, the tabs, the Level pane, Properties and the window's title, as the native `app/level_names.rs` does:

| A map | Its name |
|---|---|
| a level of the disc | the one `mainmenu.map` lists it by, the campaign's list first (`LevelCards` in `app/browser/campaign_levels.rs`) |
| a level converted from another game | the one Games lists it by |
| one made here | the title it was given |
| the menus and the shared maps | `map_cards::shared_map_name` |
| any other, and every level until the lists are read | its file's |

Home lists the campaign in play order, then the multiplayer levels by title, then each other game's (`Start::levels`, by `map_cards::place`, which orders the native lists too). The **File** column keeps the file's name. The menus and the shared maps are listed in **Open** alone, unless nothing else is open.

## Bytes read on demand

Pictures, models and sounds are not sent with a map. Studio reads each with the native reader, over the files in `/maps`, and the bytes come from the worker when a screen shows it. Nothing leaves the machine: the page asks its own worker, which reads the visitor's file.

```mermaid
sequenceDiagram
  participant R as a screen's read
  participant B as DiscBytes
  participant H as host.ts and the worker
  R->>B: read(wait, reader)
  B->>B: the reader runs: bytes not here are noted, and read as zeroes
  B-->>R: None, and what it made is dropped
  B->>H: readBytes {id, files: [{name, runs}]}
  H-->>B: bytes {id, files}
  R->>B: read(wait, reader), the next frame
  B-->>R: what it made of the real bytes
```

| Part | Where |
|---|---|
| the files, what is kept of them, what is asked for | `h2_web::on_demand::DiscBytes`, held by `Start::bytes` and laid over `/maps` by `Files::with_disc` |
| the disc's main menu, for the names of its levels | a `DiscBytes` of its own, held by `Start::menu` from when the disc is listed until another is. It asks with `readNames`, which needs no map open, and is answered with `bytes`. It keeps 16 MiB at most |
| one read's place in the queue | `h2_web::on_demand::Wait`, kept by who reads; dropping it gives its bytes up |
| the worker's half | `h2w_files_read` (`h2_web::on_demand::read_parts`) |

- The files are the map's, every other map of its disc, its `default.xbe` and its menu fonts, as `fonts/<name>` (`WebStudio::disc_bytes`, `discFiles` in `web/src/halo2/studio/model.ts`). A document reads the shared maps among them; a sky reads any ([skybox.md](../studio/design/skybox.md#in-the-browser)). A loose `.map` opened alone has none beside it, and a picture in one of them says so.
- A screen calls the native build's own reads (`app::art_reads`): `App::art_image`, `art_mesh`, `art_look`. What runs them differs, on a worker natively and inside `DiscBytes::read` here (`app/browser/disc_reads.rs`). `App::shown_map` opens the map and its shared maps.
- A read that fills what the app keeps goes through `App::disc().read(what, job)` in the frame that asks. Natively it runs `job`. Here it answers `Err(art_reads::READING)` until the bytes are in: the caller keeps nothing of that answer, drops what `job` filled, and asks again the next frame. `app::model_view` and `ui::tags::preview` read so.
- The game's own tables, which its materials and objects are drawn with, are read once from `default.xbe` (`app/browser/tables.rs`). A folder without one draws materials without them, the Log says so, and an object is drawn by Studio alone.
- The first run goes on past the zeroes, so it finds nearly all its bytes at once. A reader whose second place is written at its first asks twice.
- Outside `DiscBytes::read` such a read is an error that names the offset.
- A reader that follows links through what it read asks `DiscBytes::lacks` first: a chain of zeroes may have no end.
- A command that needs a take of a sound waits for it (`Mixes::waiting`), and is run again each frame until the take is in.
- Bytes come in parts of 64 KiB and are kept up to `max_kept_bytes` (64 MiB in the 1 GiB module). The ones used longest ago go first. A read that needs more than that says so.
- Two reads run in a frame at most, so a list of thumbnails fills in while the page answers.
- A read that nobody asks for during 30 frames gives its bytes up, and asks for them again when somebody does.

## Buildings

The Building tool makes buildings of the structures of the disc's levels ([the tool](../studio/building-tool.md#in-the-browser)). `cut` asks for those of one level:

- `web/src/halo2/studio/buildings.ts` runs the cut in a worker of its own (`web/src/halo2/side.ts`), over the same `h2-web.wasm` (`crates/apps/h2-web/src/buildings.rs`, `level_read::chunks::cut`). The disc's worker answers Studio meanwhile, and the memory a cut takes is given back when it ends.
- What is cut is kept in this browser alone, in the IndexedDB `h2studio-from-your-disc`, one record a level, marked "built from your disc". It is the game's own geometry: nothing sends it, and no download or saved copy of Studio's holds it. Dropping that database loses nothing but the time.
- The record's key has the map's header, the recipes and the cutter (`level_read::chunks::cut_key`), so another disc's level is cut again.
- `stopCut`, or another disc, ends the worker at once, and nothing is sent of that cut.
- A level whose buildings take more than an eighth of the module's memory is refused (`cut_too_big`).

## Every map's tags at once

**All levels** in the Library lists the tags of every map of the open disc or folder, and says which levels hold one. It is off until **Read every level** is pressed, once a disc: the lists are kept, and come back by themselves when the disc is opened again.

```text
 a map ─> h2w_tag_list ─> list ─> IndexedDB, store "tags" ─> listed {map, bytes}
          (worker of its own)                                      │
 Library, a tag's Used by <─ Index <─ graph::Gathered <────────────┘  one map at a time
```

| Part | Where |
|---|---|
| A map's list: each named tag, and which others its fields name, by the registry's layouts | `crates/apps/h2-web/src/tag_lists.rs` |
| Reading the maps in turn, in a worker of its own as [Buildings](#buildings) has | `web/src/halo2/studio/tagLists.ts` |
| The Index of them all | `crates/apps/studio/src/app/graph/lists.rs`, `src/app/browser/every_map.rs` |
| The list, its progress, and the line under it | `crates/apps/studio/src/ui/library/every_map.rs` |

- `lists` with no text answers from what is kept: every list when none is missing, else how many are. `lists` with `read` reads the missing ones too.
- **Stop**, or another disc, ends the worker at once. The maps that are read stay kept, and **Read the rest** goes on from there.
- A list is kept in `h2studio-from-your-disc` under the layouts' version, the map's size and the SHA-256 of its header, so a map that two discs share is read once.
- The Index is there when every map is in. A map that could not be read is named in the Log and left out.
- A click on a tag the open map lacks picks it, and the line under the list names the levels that hold it. **Open** there, or a double click, opens the smallest of them, then the tag. It asks first where the open map has unsaved work, as Home does.
- With the Index there, **Used by** lists the levels that hold a tag, and a double click on one opens the tag in that level. `map:name` in the search keeps one level's tags.
- **Bring into** the open level, in the menu of a tag that level lacks, says which level it comes from and how many tags come with it, then writes a `take` into the package ([tag-workspace.md](../../tools/workspace/tag-workspace.md#new-from-this-and-bring-into)). [Building the package](#a-package-built) reads the tag off the disc. The open level is one of the disc's.
- A package's changes are written for the levels that have their tags once the Index is there. Without it, a change for every level is written for the open one.
- The Index groups copies that name the same tags in the same order and have the same first-person and player representation slots. It holds no raw payloads.
- [**Objects**](../studio/design/tags.md#objects) uses the worker's open-map list for **In this level** and the Index for **All levels**. The page patches changed references in slices and shows the complete arrangement together. Previews use the open map's models. Other rows show the kind's icon.
- The Index stays in the module's memory. A list over a 64th of it is refused (`list_too_big`).
- Not measured: how long a disc takes to read, and what its Index takes.

## What every map has

Paint's other side, **Paint things**, lays the things of the palettes: rocks, plants, animals and what else a level places, of every map of the open disc or folder. The first time it opens on a disc it reads the maps, and lists nothing until all of them are in.

```text
 a map ─> h2w_palettes_part ─> part ─> IndexedDB, store "palettes" ─┐
          (worker of its own, a map at a time)                       │
 Paint <─ level_palettes::Catalogue <─ h2w_palettes_join <───────────┘
```

| Part | Where |
|---|---|
| A map's part and the join of them, one code with `h2studio`'s read | `crates/tools/level-read/src/palettes.rs`, `crates/apps/h2-web/src/palettes.rs` |
| Reading the maps in turn, and keeping each | `web/src/halo2/studio/palettes.ts` |
| The catalogue, one person's favourites and last placed | `crates/apps/studio/src/app/browser/palettes.rs` |
| The brush, the eraser, and what is laid: the native build's | `app/place_tools.rs`, `app/brush_tool.rs`, `app/plants.rs`, `app/rocks.rs`, `app/place_bring.rs`, `viewport/place_tools.rs` |
| The builds that take rocks and plants in | `app/browser/ground_builds.rs`, `h2_web::made_maps::Ask::Rocks` |

- A map's part is kept in `h2studio-from-your-disc` under the reader's version and the map's own bytes, so it is read once. A read that is stopped goes on from the maps that are kept.
- **On a level of the disc** the brush lays what the level has, plants of any map, and any other map's objects. Save writes the plants document and a `take` for each thing the level lacks into the package saves go to, then the level that names them ([editor-scenario.md](../studio/editor-scenario.md#from-another-map)). [Building the package](#a-package-built) reads them off the disc, and says there what cannot be carried over. The takes are not counted as they are picked, since the page has no tag tree.
- **On a map made here** it lays what the map's own tags have, and the rocks of every level. Rocks wait as rings until **Build them in**: that saves, and a worker cuts them from the disc and stands them in the ground, with the ones built in before. Plants are saved in `maps/<map>/sources/<map>/`, beside the ground, and **Build them in** puts them in the map the game plays. No other map's object is laid there: packages are built on the disc's own levels.
- A thing of another map has no model until its level is opened, so the picture has a mark in its place. The list shows [its picture](#the-games-pictures).
- A patched copy, and Play, refuse a level that places another map's things, and name them: a copy written on the page cannot hold a tag the map does not have.
- The ground of a level that was not made here is drawn and kept with the level, and no build of ick puts it in, on the page or on a computer ([ground.md](../studio/ground.md)).

## The game's pictures

A card for a kind of thing has [the game's own picture](../studio/component-kit.md#the-games-own-pictures), and a thing of the palettes one of itself: in Paint, the World page's pieces, the Forge palette and the Library. All are read off the open disc.

```text
 a card or a row shows ─> id, the maps that have it, what to draw
    kept? ─ yes ─> IndexedDB, store "pictures" ──────────┐
          └ no ──> h2w_pictures_draw ─> RGBA ─> kept ────┴─> the card
                   (a worker of its own, up to six of one map together)
```

| Part | Where |
|---|---|
| A bitmap, a model at rest in Studio light, and the game's one for each kind of thing: one code with `h2studio`'s, on the CPU | `crates/tools/tag-pictures` |
| The worker's side | `crates/apps/h2-web/src/pictures.rs` |
| The maps in turn, and keeping each | `web/src/halo2/studio/pictures.ts` |
| What is asked for, and what came | `crates/apps/studio/src/app/object_pictures/browser.rs` |

- A picture is kept in `h2studio-from-your-disc` under the map's own bytes and the number of the code that draws them, so it is drawn once. It is the visitor's game's: nothing sends it, and no download has it.
- Twelve wait at most, and only what is on screen is asked for. The worker ends when nothing waits.
- A model is drawn from its meshes and base textures without the preview renderer, which a worker has no graphics card for. The base maps, the light and the size are those of the native build.
- The open level's own objects in the Library are drawn on the page, from the bytes it has.
- What has no picture, or does not read, has its kind's icon. A card's that does not read is told in the Log. The materials of the ground have their words alone.

## Every level's values

**Search every tag** in a tag's finder, and **Find who else sets it** on a field, look for the words in the values of every tag of every level, as `h2studio` does ([editor-tags.md](../studio/editor-tags.md)): choices, switches, names and references by what they are called, `group:`, `in:` and `field:` to keep to some of them.

```text
 the open level ─> its TagDoc, as it is changed, 4 ms a frame ──────────┐
 each other map ─> h2w_values_find ─> its hits, one map after another ──┴─> the list
                   (a worker of its own; a map's tags are dropped before the next)
```

| Part | Where |
|---|---|
| A level's tags, and the search of them, one code with `h2studio`'s | `crates/tools/tag-document` (`TagDoc`, `values`) |
| The worker's side | `crates/apps/h2-web/src/values.rs` |
| The maps in turn | `web/src/halo2/studio/values.ts` |
| The open level's tags, and the list | `crates/apps/studio/src/app/browser/disc.rs` |
| What is drawn, the native build's | `ui/screens/tag/find.rs` (`everywhere`) |

- The list grows as each map is done, and names the one that is read. **Stop** ends the search and keeps what it found. It ends by itself at 200 values, and says to add a word.
- The open level is searched as it stands on the page, with what is not saved. The page has no structure's own bytes, so for those tags the worker reads the disc's level.
- A value in another level opens that level at the field.
- A map that does not read is counted under the list, and the rest go on. Nothing found is kept for the next visit.

## Halo and Halo 3

Levels of Halo and Halo 3 are converted by the game's own runtime and kept in
the browser storage the game reads them from
([web-content.md](../web-runtime/web-content.md#studio-on-the-page)), so a level
converted in Studio is in the game, and one the game converted opens in Studio.

```
Games  ->  Ask::Convert  ->  host.ts "convert"  ->  otherGames.ts
                                                       |  one job at a time
                                     otherGamesWorker.ts + web-runtime
                                       disc files  ->  /data/tags/{halo1,halo3}
Studio  <-  {kind: "others"}  <------------------------+
```

| Step | What happens | Code |
|---|---|---|
| Add a disc | Games asks for a disc image of either game, or for a folder, in which discs of both and Halo's loose maps are found. The site remembers a disc for the game and for Studio alike, and the browser may ask for it again | `web/src/halo2/studio/otherGames.ts`, `web/src/halo2/extraDiscs.ts` |
| List | What is on the disc and what is converted, as one list by campaign and multiplayer | `crates/apps/studio/src/web/others.rs` |
| Convert | The levels that are ticked, or those that do not open yet. It needs the Halo 2 disc, shows the level it is at, and stops when asked. Levels that were done stay | `web/src/halo2/otherGamesWorker.ts` |
| Open | A converted level is a map at `/converted/<game>/<map>.map`. The host asks the runtime for its map file and gives it to the disc worker, which reads it as it reads a map of the disc | `web/src/halo2/studio/host.ts`, `holdConverted` |
| Its tags | The Library's **All levels** lists them beside the disc's, and asks again when levels are converted | `crates/apps/studio/src/app/browser/every_map.rs` |
| Bring a thing in | A tag of a converted level goes into the open Halo 2 level through a package. The build is given the converted levels that the package's patches name | `donorsIn` in `otherGames.ts` |

A package is built on Halo 2's own levels and not on a converted one, and bringing a
tag into a converted level says so. The storage takes one worker at a time: while
a game runs in another tab, converting and opening these levels says that it
holds them.

## A map made here

**File > New… > Level**, or **New level…** on Home, builds a map out of the open disc with `h2studio`'s own dialog and builder ([New maps](../studio/editor-scenario.md#new-maps)): its ground, sky with its clouds and the things on it.

```text
 dialog ─> build {ask, package} ─> worker of its own ─> starter_map over the disc
             ▲                       "Lighting it, step 5 of 9"          │
             │ building {doing, done, of}   stopBuild ends it            ▼
 Studio's files  <── the package: scenario, ground, sky, report ── built {files, gone}
 IndexedDB "h2studio-from-your-disc", store "maps" <── the map itself, its layer 1
```

| Part | Where |
|---|---|
| The build in its worker | `crates/apps/h2-web/src/made_maps.rs` (`Ask`, `run`, `whole`), `starter_map::build::{build_from, rebuild_from}` |
| The page's half: the worker, what is kept, Stop | `web/src/halo2/studio/madeMaps.ts` |
| The package among Studio's files | `crates/apps/studio/src/web/made.rs` |
| The build as Studio sees it: running, done, opened | `crates/apps/studio/src/app/browser/made_maps.rs` |
| Its list on Home | `crates/apps/studio/src/ui/screens/home/made.rs` |

- The builder needs a file system and nothing else of a computer. What it needs of the disc is the base map (`coagulation`, or `05a_deltaapproach` for a campaign map), the shared maps, and each level that a material of the ground or a piece of the sky is from. The shared maps alone are 183 MiB (`shared`) and 429 MiB (`single_player_shared`), more than a worker should hold, so they are read where they lie (`starter_map::disc::Folder`). The map is the one `h2studio` builds.
- The dialog and Ground's pane name the step and count it. **Stop** ends the worker, and nothing of that build is kept.
- The package is in `/data/maps/<name>/`, as `h2studio` keeps it. Its map is made of the visitor's own game, so the page keeps it apart, marked "built from your disc", by the SHA-256 the manifest names it with. It is never sent anywhere, and **Export** has no copy of it.
- It opens from `/data/maps/<name>/<name>.map` (`made::path_of`). The worker lays the package over it (`starter_map::package_map`) and holds the result as it holds any file of the disc. The disc must be open too: the map's pictures and sounds are in the shared maps.
- **Build it in** in Ground builds the open map again with the ground as it is, and **Build** in the Skybox under the sky and the clouds it has. Both build the map as it is saved, and are refused while it has edits that are not. The map opens again with the same tool or page, seen as before.
- **Place** and **Update** of the Building tool stand the building in hand in the map, and **Take it out** builds the map without it. Studio keeps the building's shape in `/data/studio/buildings`, sealed as made of the disc, and the build finds its materials' pictures on the disc (`made_maps::Building`, `level_read::chunks::textures`).
- A ready-made structure of the disc's own levels is dragged onto the map out of the Library, and one that stands there, or a building, is moved, turned, copied and deleted by hand. The map is built again a moment after ([structure-pack.md](../studio/structure-pack.md#in-the-browser)). Whole levels are not listed there ([whole-levels.md](../studio/whole-levels.md#in-a-browser)).
- **Level > Block-out** draws the plain shapes the map is made of, as in `h2studio` ([blockout.md](../studio/blockout.md#in-the-browser)). **Build** in its pane builds the map with them. Ground's **Take the floor plate away** is an edit of them too.
- Its clouds are its sky's, once, and the build gives them their depth ([one set of clouds](../studio/design/skybox.md#one-set-of-clouds)). A level of the disc may have clouds with depth beside its sky, as an item of a package ([clouds-editor.md](../studio/clouds-editor.md#in-the-browser)).
- Save puts what is edited into the package saves go to, as for a level of the disc. File > Export > **Save patched copy** downloads the whole map, which the game plays.
- A browser with no room keeps the map until the page is closed, and says so.
- **New level** under the name of a map made here takes its place with **Replace the existing level** ticked. The old one is kept, as in `h2studio` ([In place of another map](../studio/editor-scenario.md#in-place-of-another-map)): once the new one is built its package, and what packages have for it alone, go to `/data/studio/replaced-maps/` (`app/replaced_map.rs`), and the page keeps its map too (`made::kept_layers`). **File > Bring back the replaced map** swaps the two, and **Undo it** on the entry in History does the same. The last three of a name are kept. A build that fails or is stopped leaves the old one as it was, and it is refused while the old one has unsaved edits.
- **Delete…** on Home asks once more, then drops the package and the map. What other packages change of it stays in them, and so does a level it took the place of.

## How a sound plays

One `AudioContext`, opened by the first play, since a browser starts none before a click or a key (`app/browser/audition_output.rs`). `Editor::frame` tops it up once a frame (`App::feed_sound`): what plays is written to it as blocks of samples that follow each other, 200 ms ahead (`Playback::TARGET_MS`), through the native window's own `Playback` and `Streaming`. A page in the background draws no frames, so its sound stops there and goes on when it is back.

A sound's header, its take and the codec's tables are read on demand like a picture (`app/browser/audition_read.rs`, `App::ensure_sound`). A take in Xbox ADPCM needs no `default.xbe`; one in WMA does, and says so without it.

## UI screens

**Game > Menus and HUD** is the native page ([ui-screens.md](../studio/design/ui-screens.md)): our menus and the game's, drawn by the game's own kit (`game_core::ui_kit`).

| Part | Where |
|---|---|
| the switch: feature `web-screens` of `studio`, which `studio-web`'s `screens` turns on by default | `crates/apps/studio/Cargo.toml`. Without it the page builds, and the menu items of the screens and the HUDs say why they are off (`App::screens_off`) |
| the crates it adds | `game-core`, `game-forge` and `game-theater` for the screens they register, and `hud-edit` and `hud-kit` for the HUDs. Not `boot`, and not the crate `game` |
| the kit and the disc, by the native names | `app/browser/screen_kit.rs` for `app/screen_kit.rs`. Every call into the kit goes through these two |
| `design.yaml`, the screens' and settings' files, and our pictures | in the module (`crates/apps/studio-web/build.rs`, `studio::web::bring_ui`). The pictures lie at `/ui/art` of the page's files, which is not kept |
| the game's fonts and maps | read on demand (`ui_kit::preview::Files`, by `OnPage`) |
| the page's own commands | `app/browser/ui_page.rs` |

- `mainmenu.map` and the open level, or `shared.map`, are read through `UiScreens::drawn`. While bytes are on their way the picture of before stays, and nothing drawn of zeroes is kept (`Disc::with_lacks`).
- With no map open, ours are drawn with the kit's stand-ins and the game's are not listed.
- With a changed screen of ours in front, Ctrl or Cmd S and File > **Keep the UI screens** keep it (`Editor::save_screen`). **Save into the package** saves the open map, whatever is in front.
- A changed screen of ours is kept at `/data/ui/content/ui/screens/<name>.yaml`, and Export downloads that file beside the picture, for a checkout.
- 128 small pictures are kept, about 40 MiB.

## HUDs

**Game > HUD** is the native page ([hud-ui.md](../studio/design/hud-ui.md)): the open map's HUDs, the packages' HUDs, and the pieces of a menu, picked and moved on the picture.

| What | Its edits |
|---|---|
| a HUD of the open map (`nhdt`), and one of the game's screens (`wgit`) | the tag's own: its tab, Undo and Save are those of any tag ([Saving](#saving)) |
| a HUD of a package ick comes with | kept at `/data/ui/content/<package>/huds/<name>.hud.yaml` as it is made. **Download** gives that file, for a checkout. One put back as ick has it is not kept |
| a screen of ours | kept as [UI screens](#ui-screens) says |

| Part | Where |
|---|---|
| the packages' HUD files | `crates/apps/studio/src/app/hud_kit.rs`: `hud_kit::data::BUILTIN` with the kept files over it |
| the fonts | `HudSession::open_with` takes them (`hud_edit::render::Fonts::from_files`), read on demand |
| pictures of a map's HUD | read on demand through `HudTool::read`. The picture of before stays until the bytes are there, and what was made of missing ones is let go (`HudSession::forget_read`) |
| the page's own commands | `crates/apps/studio/src/app/browser/ui_page.rs` |

A HUD of another map is shown once that map is the open one. The page has no map of its own beside it (`crates/apps/studio/src/app/hud_own.rs` is native).

## Skulls and campaigns

**Game > Skulls** and **Game > Campaigns** are the native pages ([game-setup.md](../studio/game-setup.md#skulls), [game-campaigns.md](../studio/game-campaigns.md)). A set or a campaign saves as a `data` item of the package saves go to, with Ctrl or Cmd S or from File while its page is in front, and stays open while maps come and go.

| Part | In the browser |
|---|---|
| The levels a mission can be | the campaign levels of the disc that is open (`App::campaign_levels` in `crates/apps/studio/src/app/browser/campaign_levels.rs`). They have the names and pictures of `mainmenu.map`, a picture at a time, and are called by their files until those are read |
| A mission of Halo or Halo 3, in a campaign made elsewhere | stays in it, and says that `h2studio` converts its level |
| **Open its level** | opens it on the page. **Start the mission** is off, with why |

## Fonts

**Tag > Fonts** is the native page ([fonts.md](../studio/fonts.md#in-the-browser)): the open disc's fonts, or one from a file. Save downloads the edited font.

## Strings

**Tag > Strings** opens the shared [Strings screen](../studio/design/strings.md) on the open map. Search by name, ID or words, choose any of the nine languages, and select a row to edit it. A string table tag opens the same screen for its own rows. The page asks for the map's locale bytes as needed (`app/browser/strings.rs`).

**Not saved** groups drafts by map, language and package. Drafts survive changes of map, language and page within the visit. Undo and Redo step through the drafts. File > **Save the strings** or Ctrl or Cmd S writes the displayed group. **Save all** writes every group into the packages they were typed for. A saved override is a `strings/<map>.yaml` item in the working package, or Unsorted when no package is selected. Text over 255 UTF-16 units or containing NUL stays in the draft. Build the package to apply its overrides to a downloaded level.

**String IDs > New…** adds a name using the shared [String IDs dialog](../studio/string-ids.md#saving-new-strings). A field can use that name. File > Export > **Save patched copy** keeps an unused name once the level is open. Packages keep new names through the fields that use them. A new name alone has no localised text.

Map labels and editing directly over a Menu or HUD preview are desktop features. Icon pictures use the disc fonts when available with `web-screens`. The text field uses Studio's own fonts, whose glyphs determine what it can display.

## Camera tracks

**Animate > New camera track** makes one in the package saves go to, and opens the native page ([camera-tracks.md](../studio/camera-tracks.md#in-the-browser)). It draws in the World round a unit that is picked, and follows no game.

## Short films

**Animate > New short film** is the native page ([short-film.md](../studio/short-film.md#in-the-browser)), with the people, props and sounds of the open level.

### A film's video

Studio draws each picture and mixes the sound. A worker of the page (`filmWorker.ts`) encodes them with WebCodecs and writes the MP4 (`mp4.ts`). No `ffmpeg` is on the page.

```text
 FilmView::draw_when_whole ─> film_render/page.rs ─ filmStart, filmFrame, filmEnd ─> filmVideo.ts ─> filmWorker.ts
          ^                                                                                                     │
          └──────────── one more picture <──── film {ready, took, done, failed} <────────────────────────────────┘
```

- At most three pictures are on their way at once, so a slow encoder holds the drawing back and memory stays level.
- The picture is H.264. The sound is AAC, or Opus in a browser that makes no AAC.
- A size the browser has no encoder for is refused with those words, and another can be picked.
- The finished video is a blob of the tab. **Play** opens it in a tab of its own and **Download it** saves it. It goes nowhere else, and closing the tab lets go of it.
- The browser draws nothing in a hidden tab, so the video waits until the tab is in front again.

## A person in front of the camera

**Animate > New motion capture** is the native page ([mocap.md](../studio/mocap.md#in-the-browser)), and so is **Act it out** on the Rig screen. The browser has the camera and the video, and a model that runs in the tab finds the person.

```
 press ─> body_camera::page::Ask ─> host.ts ─> bodyCamera.ts  camera or video
                                                   │ one picture at a time
                                                   v
                                    bodyWorker.ts  33 points, a copy 640 wide
                                                   │
 Session::next <─ body_camera::page::seen <────────┘
   └> mocap::landmarks::frame ─> the page, the take, the clip
```

- **The camera** is opened by a press, and by nothing else. The browser asks the person first. It is let go when another page comes in front, when the recording page is left and when the tab is hidden. A recording counts in once there is a picture.
- **The pictures** never leave the tab. They are beside a take until the tab closes, and none is written: **Keep the pictures** is off, and says why. What is kept is where the joints were.
- **A video** is an MP4, MOV or M4V file that is picked, or let go over the window. It is read at 30 pictures a second, as fast as the model takes them. Studio has its name alone.
- **The height** is not measured. The model's metres are those of somebody of the usual height, so **Height** at the right says how tall the person is.
- **Weapons** are read from the level's bytes in the frame that asks (`app/mocap/hold.rs`), and a take is worked out on the page's one thread.
- **Try** is off: the page does not start the level from here.

What finds the person is Google's MediaPipe Pose Landmarker (the full model), served by this site from `/halo2/body/`: 9.4 MB of model, 14.1 MB of code. They are fetched when a camera or a video is first opened. It runs on the graphics card through WebGL, or on the processor where a worker has none.

| | Licence | Where it says so |
|---|---|---|
| The model, `pose_landmarker_full.task` | Apache 2.0: "LICENSED UNDER Apache License, Version 2.0" | [its model card](https://storage.googleapis.com/mediapipe-assets/Model%20Card%20BlazePose%20GHUM%203D.pdf) |
| The library, `@mediapipe/tasks-vision` 1.5.0 | Apache 2.0 | `license` in its `package.json` |

The card says what it is not for: "Any form of surveillance or identity recognition", more than one person, and somebody further than 4 metres away.

**The library reports its use to Google, and here it cannot.** Its README says the MediaPipe Tasks APIs "send metrics about the performance and utilization of the APIs in your app to Google". `onlyHere.ts` runs in the worker before the library is read. It refuses every request that is not a read from this site, and every other kind of connection.

## Bones

**Animate > Pose a character** is the native screen ([rig.md](../studio/design/rig.md#in-the-browser)): a character of the open level posed, his bones changed, and a clip of another skeleton matched to him. A pose is kept in the page's files, and a clip made of it goes into the package saves go to.

## Playlists

**Game > Playlists** is the native page ([playlists.md](../studio/design/playlists.md#in-the-browser)), for anyone who opens it. Live's own are its admins' ([Live](#live)). The playlists stay open while maps come and go (`crates/apps/studio/src/app/browser/playlists.rs`).

| Part | In the browser |
|---|---|
| Where they come from | the built-in ones, sixteen unused, a `multiplayer_hopper.dat` that is picked or dropped, or a `playlist` item of a package |
| The Forge maps of a file | a second file beside it, `<file>.map-variants.json`, opened after it. It is taken only for the bytes it was made with |
| The levels | their names and pictures come from `mainmenu.map` of the disc that is open, a picture at a time. An old playlist fills one once they are read |
| Game types | the built-in ones, and a `.h2variant` that is picked or dropped while the page is in front |
| Forge maps to pick | those in the packages that are on |
| **Save**, Ctrl or Cmd S | a `playlist` item of the package saves go to |
| **Download** | the `.dat`, and the file of its Forge maps when it plays any |
| Live | an admin opens the ones Live serves, compares, publishes and puts the last ones back. Anyone else is told who can |

Opening others over changes that are not saved is refused once, and done when it is asked again.

## A Forge map

**Level > Forge** edits the open level as a Forge map variant, on the native page ([studio-flow.md](../studio/studio-flow.md#forge-mode)): the pieces, the spawns, the objectives, Undo, and **Save** into the package saves go to. `App` answers for the browser in `crates/apps/studio/src/app/browser/forge.rs`.

| Part | In the browser |
|---|---|
| Which levels | those of the disc. A variant names its map by the SHA-256 of the map's file, which the page reads whole once (`forge_sum_first`), and a map made here is in no file of the disc |
| The palette | what the open level has in the groups Forge places, the markers, the block-out pieces and the prefabs. Another level's things are in that level's file |
| The game's own maps | the Forge maps and prefabs saved in this browser's games are at the same paths under `/data` as on the desktop, so **Open** lists the maps and the palette has the prefabs. One file holds them for both (`web/src/halo2/studio/forgeFiles.ts`, [web-forge.md](../web-runtime/web-forge.md#kept-between-visits)). What a game or another tab saves comes in at once, or when the page is looked at again |
| **Save** | writes the package's item and puts the map with the game's own, where the lobby lists it (`App::forge_to_the_games`). A map of that name which the game saved and ick never had stays, and ick says so |
| Open and export | a variant of a package opens from the package's items. **Export** downloads the `.h2mapvariant` file |
| **Play in Forge** | starts the game's own Forge on the disc's level with the variant as it is here, saved or not ([web-play.md](web-play.md#a-forge-map)). What is saved there under its name comes back as one step of Undo, unless it was changed here since (`App::forge_file_came`) |
| **Play a round** | builds the variant into the disc's level in a worker, for the game type that is picked (`h2w_variant_build`, `forge_build`) |
| Edits of the level itself | are in neither: a variant is of the level as the disc has it |
| The monitor's tools in ick | off, with the reason: they work over the desktop's link to a game |

## Live

Studio uses the account the site has signed in on its own server. It has no sign-in of its own and is never given the key: `studio-web` says what it wants, and the page signs that request as the site's own pages do (`web/src/halo2/studio/liveDesk.ts`).

```
 LiveAccount (app/live_account/browser.rs)          liveDesk.ts                      /v1 on this server
   ask {do, as, ...} + files  ── request "live" ──>  the signed-in account's key ──>  one token a request,
   heard Answer | Sent | Failed  <── event "live" ─  signs, waits on 429        <──  the scope that request needs
```

| Asked | Request | Scope |
|---|---|---|
| Who is signed in, and whether Live counts it an admin | `GET accounts/{gamertag}` | `read` |
| The playlists Live serves | `GET titles/4D530064/files/multiplayer_hopper.dat?map_pack=1`, `GET titles/4D530064/hopper` | `read` |
| Others in their place | the same two again, refused when the file is not the one that was compared; then `PUT` the file and `PUT .../hopper/map-variants` | `titles.write` |
| What is shared, and one package | `GET packages`, `GET packages/{id}` | `read` |
| A package shared, or its words sent | `PUT content/{sha256}` a file, then the signed event at `PUT packages` or `PUT packages/{id}/words` | `content.write` |

- **Tools > Live account** and every **Sign in** open `/dash/signin` in a tab of its own. Studio asks again who is signed in when that tab signs in or out.
- Each request names the account the page showed. When another is signed in by then, nothing is sent.
- Live decides what the account may do. Studio's own check of a package runs first, and is `h2studio`'s (`app/package_share.rs`): a package built from the disc, or with a marked file in it, is refused before anything is asked of Live.
- The page has no tag store to hold a package's files against, so an unmarked file of the game's is Live's to refuse.
- The playlists a publish replaced are kept at `/data/playlists/replaced.dat`, with the page's other files.

## Saving

Ctrl or Cmd S, or File > **Save into the package**, saves what is edited of the open map into the package saves go to (`WebStudio::save_map`, `App::save_open_map`), by `h2studio`'s own Save (`App::save_to_edit_target`, `app/save_to_package.rs`):

| Edited | Goes in as |
|---|---|
| a tag | patches (`App::save_tags`): for every map, or for the open one alone, as the tag's reach says ([editor-tags.md](../studio/editor-tags.md)) |
| what is placed on the level, moved or taken off it, its volumes, the areas and the AI marks of its flags, its squads with their starts, zones and orders, its scripts, its cutscene camera points and its recordings | the level's document, `levels/<map>.level.toml` ([level-document.md](../../tools/scenario-edit/level-document.md)), with the recipes of its paths beside it |
| its flocks | `levels/<map>.creatures.toml` ([creatures-document.md](../../tools/scenario-edit/creatures-document.md)) |
| a clip of a character's graph, and one brought to it | an `animation` item (`App::save_clips` in `crates/apps/studio/src/app/anim/kept.rs`) |
| the mouth of a line, and its words | `sources/mouths/*.mouth.yaml` with a `raw` patch of the sound, and `lips/*.yaml` (`App::save_lines`; [lips.md](../studio/lips.md)). A patched copy keeps the mouth the sound came with, and says so. A take replaced by a file goes in at once, by **Replace…** on the sound's **Wave** (`App::sound_replace`) |
| what is painted on a bitmap | the picture with its layers, and the patch that puts it there (`App::save_pictures`). A picture that a package adds is a document of its own: Ctrl or Cmd S on its page saves it there |
| its cinematics | `cinematics/<map>/<script>.cine.yaml` each (`App::save_cinematics`). **Save** in the list of what is not saved puts them there alone |
| its setup for Firefight or Siege | a variant of the map (`App::save_setup`), as below. **Save** in its pane, or in the list of what is not saved, puts it there alone |
| the level's geometry, and a mesh of a model (Shape, Bumps, Wrap) | one patch of the map, which the disc's worker makes (`App::save_bsp` in `crates/apps/studio/src/app/browser/geometry.rs`), with Edit > **Allow unverified geometry writes** on. Geometry's **Save the geometry** saves it alone. The shape of a model made of a file goes in that file again (`App::own_shapes`) |
| what no package holds (`App::edits_beyond_lines`) | nothing: it is named as not saved, and File > Export > **Save patched copy** downloads the whole map with it |

- A script is in the level once **Save to the level** on the Scripts page has compiled it. What is typed and not compiled stays in the list of what is not saved, and so do the shots of a cutscene of the level's own whose script does not compile.
- A level opens with the document the packages that are on have for it, and with the placement patches they hold (`App::open_saved_level`). Files of the last visit that come after the level are laid when they come, unless it is edited already.
- A level's document has one home. Moved to another package, it is saved there from then on. Taken out, the level is the disc's own when it next opens, and a save while it is still open puts it in the package saves go to (`App::settle_level_home`).
- A level that places a light or a thing which only a package's build adds is not shown, and the Log says so. Save leaves its document as it is.
- A map opens with what the packages that are on give its tags, laid under its edits as in `h2studio` (`App::apply_saved_baseline`). Files of the last visit that come after the map are laid when they come, unless a tag is edited already (`App::lay_what_came`).
- What a package holds that the page does not lay is said in the Log, once for each package: a change of the level that is no placement. A patched copy lacks it too. A change of a tag the open map lacks is left alone.
- Tag edits that were not saved are the map's draft, `drafts/<map>.yaml`. A map that opens with one offers **Restore** and **Discard** over its tags.

Save patched copy sends the changes to the disc worker, which has the map's bytes. The page holds only what its load read. The copy has everything the open map has: what is placed, the geometry, and its tags' changes, saved in a package or not. A package that adds a tag of its own to the map, and a level that places one, are refused with why.

| Open | The buffer | What it carries | Written by |
|---|---|---|---|
| the level | `"H2SC"`, version 3 (`scenario-core`'s `save/carry.rs`, through `SaveJob::carried`) | the whole save: new strings, patches to the metadata, the structures and the raw data, grown lists and geometry, moved tags, whether it holds geometry of the disc's, the areas record, the decals the save writes into the structures. The tag document's edits are among them (`Session::set_tag_patches`) | `h2_web::scenario::save_carried`, with the native save's own writer |
| the tags alone | `"H2RP"` (`h2_web::ranges::encode_patches`) | each metadata address, its length and its bytes | `h2_web::ranges::save_patched` |

- `h2w_doc_save` reads the map from the disc again and writes it through the lossless `MapEditor`. The copy is made in the worker's memory and comes back as a `Blob`, which the host downloads as `<map>.edited.map`.
- The level's edits count as saved when the copy is written (`Session::landed`). Its flocks are no part of the copy. A later Save puts what only the copy has into the package too.
- Geometry's **Save the geometry** makes a patch and not a map. `patch` sends the geometry's changes alone (`Session::carry_geometry`), the worker writes them over the open map in memory and answers its difference from the disc's (`h2w_doc_patch`, `scenario-core`'s `edited` and `patch_between`), and the page keeps it in the package saves go to as the `map-patch` item `h2studio` makes ([bsp-editing.md](../studio/bsp-editing.md)). Save patched copy has the geometry in it too.
- Saved geometry is laid over its map when the map opens. `openMap` sends the patch with the SHA-256 of the map it was made for (`WebStudio::ask_map`, `App::kept_geometry` in `app/kept_geometry.rs`, which picks between packages as `h2studio` does). The worker checks the disc's map against it, makes the patched map (`h2w_doc_lay`, `scenario-core`'s `lay_patch`) and holds it as a file of its own, which every later request reads in the place of the disc's: the tags, the level, the bytes on demand and Save patched copy. A second save is a patch from the disc's map too, so it holds both edits. A patch that does not go on is said, and the level opens as the disc has it. The Geometry pane's **Open the disc's own shape** opens the level without it (`Ask::Bare`); the patch stays kept until the next save.
- A map that is as the disc has it is not copied. A change the native save refuses is refused before anything is sent, and a buffer of another version is refused by the worker.

A material of the visitor's own is a file, not a part of the map. File > New document > New material and File > Open from this device > Open material (`.h2shader`) put one in a tab, Ctrl or Cmd S with it in front downloads it under its own name (`App::save_material` in `crates/apps/studio/src/app/browser/materials.rs`), and it stays open while maps come and go. Closing one with unsaved changes warns; closing it again drops them.

**Game > Game types** lists every game type: the game's own, the examples and those of the packages the page keeps ([game-setup.md](../studio/game-setup.md#in-a-browser)). The game type script (Game > Game type script, or File > Open from this device > Open game type script for a `.rules` file) stays open while maps come and go too. Its Save writes `rules/<name>.rules` in Unsorted, which the page keeps, and its **Open** lists the scripts there (`crates/apps/studio/src/app/browser/game_type.rs`). **Export** downloads it.

What Firefight or Siege has on a map is a map variant, which names its map by the SHA-256 of the whole file. The page holds a part of the map, so the first Save on a map asks the worker for the sum (`doc.sum`, `scenario-core`'s `carry::sum`), which reads the map through once, and the save goes on when it is here (`crates/apps/studio/src/app/browser/map_setup.rs`). With a worker module the browser kept from an older visit the save says to reload the page (`TWO_VERSIONS` in `web/src/halo2/protocol.ts`). The page keeps the sum while that map is open.

A sound is like a material. New > Sound > Make, Open a sound (WAV or FLAC) and a drop on the window make one, and Import and a drop with one in front put a file on its tracks. Ctrl or Cmd S saves it into the package saves go to, with its tracks beside it, by the native build's own code (`App::mix_save` in `crates/apps/studio/src/app/mixes/save.rs`): over the sound of the level it goes into, as one more take of it, or as a new sound. Its package's page opens it again with its tracks, and [builds it](#a-package-built) into the levels that play it. File > Export > **Download the sound** gives the finished sound as a WAV (`App::mix_download` in `crates/apps/studio/src/app/browser/mix_files.rs`), and a looping one as three: its start, its loop and its end. A file of more than a sixteenth of the module's memory (32 MiB of 512 MiB) is refused (`file_too_big`).

A painted bitmap of the map is a change of the map, as a tag's fields are: Save into the package writes the pictures and their layers into the package, by the native build's own code (`App::save_pictures`), and the patched copy has them too (`crates/apps/studio/src/app/browser/pictures.rs`). File > New… > Picture makes one that the package adds. It is an item of the package, opened from its page or from Tools > Open package, and Ctrl or Cmd S saves it there. A picture file is brought in with the page's own buttons or by a drop on a picture in front (PNG, JPEG, TGA, PSD or DDS), and written out as a PNG download.

## What is kept

The World's tools and the game type page write the package files `h2studio` writes, by the same code (`app::desk::HostStore`, `app/package_doc/files.rs`), into a memory file system under `/data` (`crates/apps/studio/src/web/files.rs`). They go into the package saves go to ([Packages](#packages)), which is **Unsorted**, made by the first edit, until another is picked. The page keeps those files from one visit to the next:

```text
 tool ─> /data (MemFs) ─> web/kept.rs ─ keep, drop ─> kept.ts ─> IndexedDB "h2studio"
              ^                                            │
              └────────────── kept {path, bytes} <─────────┘  when the page opens
```

- `Kept::changed` looks over the files after a frame in which one changed (`MemFs::changes`) and no button is held, and asks the host to keep each one whose bytes are others. The host writes a frame's changes in one transaction. File names in both directions use `/`, including the leading `/data/`.
- A file that comes back does not cover one written since the page opened.
- Two pages open at once keep the files of whichever wrote last.
- Forge maps and prefabs are in the file the games of this browser use, and not in "h2studio" ([A Forge map](#a-forge-map)).
- The disc and its maps are not kept. What is made of them, the [buildings](#buildings), the [ready-made structures](../studio/structure-pack.md#in-the-browser) the [lists of tags](#every-maps-tags-at-once), [what every map can place](#what-every-map-has) and [the game's pictures](#the-games-pictures), is in a database of its own, marked "built from your disc", and so is the map of each package [made here](#a-map-made-here). What is placed on a level is, once it is saved. The ground, the sky and its clouds, the mist and the flocks are no part of a patched copy.
- A level's sky, its water and its mist are written as they change, and are over the level again when it opens ([fog.md](../studio/design/fog.md#where-it-is-kept)).
- A browser that cannot keep a file says so in the Log.

Each file of a tool is in its package's folder, here Unsorted's:

| Tool | File |
|---|---|
| Ground, Paint | `packages/scratch/sources/<map>/terrain.json` |
| Water that is placed | `packages/scratch/water/<map>.water.yaml` |
| Water that is drawn | `packages/scratch/sources/<map>/water.json`, and what the game reads of it, `packages/scratch/water/<map>-document.water.yaml` |
| A sky of the level's own | `packages/scratch/sources/<map>/sky.json`, with the pictures it uses beside it |
| What is placed on a level, once it is saved | `packages/scratch/levels/<map>.level.toml`, and its paths' recipes, `<map>.paths.json` beside it |
| The flocks, once they are saved | `packages/scratch/levels/<map>.creatures.toml` |
| The plants, once they are saved | `packages/scratch/levels/<map>.plants.toml`, or `maps/<map>/sources/<map>/plants.toml` in [a map made here](#a-map-made-here) |
| A building, once it is saved | `packages/scratch/sources/<map>/<name>.building.yaml`, or `maps/<map>/sources/<name>.building.yaml` in [a map made here](#a-map-made-here) |
| A sound, once it is saved | over one of the level's, `packages/scratch/sources/sounds/<name>/`; a new one, `packages/scratch/sounds/`; the tracks of a looping one, `packages/scratch/sources/music/<its path>/` |
| Geometry, once it is saved | `packages/scratch/maps/<map>/geometry.bps` and `geometry.base.toml` |
| A tag, once it is saved | `packages/scratch/patches.yaml` |
| A short film, once it is saved | `studio/short-films/<name>.film` |
| The takes of motion capture: where the joints were, and what was decided. No picture | `studio/mocap/<name>/` |
| The playlists that the last publish from here replaced on Live | `playlists/replaced.dat`, and their Forge maps beside it |
| A tag, until it is saved | `drafts/<map>.yaml` |
| The time of day | `environment/<map>.json`, written as a drag of the bar or the sun ends |

## Reloading the workspace

Studio checkpoints the workspace in the browser's IndexedDB file store
(`crates/apps/studio/src/web/restart.rs`) and keeps the latest sample for a reload in the same tab.
It reuses the saved level, ordered pages, front page, pane and preview state
when the document still matches the source. Placement keys are resolved
against the opened level. The console records a missing document or an
incompatible record. A disc that needs permission is offered for reopening. When
the disc has to be picked again, the console says which one, and the level
opens once that disc is there.

Strings drafts travel with their undo and redo stacks. Other pending edits
use the browser's page-leave confirmation. Screen bounds and full-screen
permission belong to the browser. The desktop and browser use the same
record validation. See [Updates and restart](../studio/update.md#the-workspace).

## Packages

A visitor's packages are folders under `/data/packages`, read and written by the native build's own code (`app/package_doc/`, `app/patch_store.rs`, `app/package_stack.rs`) and kept with the rest of `/data`. Home's **Your packages** and **Tools > Open package** open the [working package](../studio/design/package.md).

| Do | How |
|---|---|
| Make one | **New** in Packages on the package page. Give it a name and new saves go to it |
| Say where saves go | the same dialog, or **Save here** on a package |
| Open one | **Import**, File > Open from this device > Open a package, or a `.h2pkg` dropped on the window. What it holds is shown first, and it is off until it is turned on |
| Download one | **Export**: the `.h2pkg` that `h2studio` opens (`App::download_h2pkg`) |
| Share one, or send its new words | **Sharing**: the native check and its reasons, then **Share on Live** as the account this site has signed in ([Live](#live)) |
| Undo a save | its **History**, as in `h2studio` |
| See what is in one | its own page, [the native one](../studio/design/package.md). Select it from the Packages list. What it changes stands there beside the game's own, each value with **Undo it**. Its words and its picture are changed there, and an item is opened over its level or taken out |

- A package with parts made from the disc is marked in its files (`content::disc_mark`). It stays in the browser's own storage: Export and Share refuse it and name the part.
- **Not saved yet** on the page of the package that gets your saves lists the open map's changed tags and placements, and the string drafts. Tags and placements save into the working package. Each string draft saves into the package it was typed for.
- What a change reaches is counted over the open level and the levels it names: [All levels](#every-maps-tags-at-once) is not asked.
- A package turned on is laid over a level as it opens. **Build every level**, in its **More** menu and its Sharing pane, makes the levels the game plays with it ([A package built](#a-package-built)).

## A package built

```text
 the package page ─> pack {ask, files} ─> worker of its own ─> workspace::one_level, a level at a time
                                                                │ reads the disc where it lies
 Sharing: a row a level, Download <── packed {rows} <── runs of the disc's file + the build's own bytes
```

| Step | Code |
|---|---|
| Ask | `App::build_package` (`crates/apps/studio/src/app/browser/package_levels.rs`): the package and those it requires, as they are saved, and the game's list of bump directions |
| Drive | `buildPackage` (`web/src/halo2/studio/packageLevels.ts`): each map of the disc in turn. A worker that built a level is ended and a fresh one started, since its memory never shrinks |
| Build | `package_build::level` (`crates/apps/h2-web/src/package_build.rs`), over `workspace::one_level`, the code of `package.build` |
| Other maps of the disc | `workspace::disc_assets::OfDisc`: a sky made of pieces of other levels, a tag of another level and shared pictures |
| Give out | a `Blob` of slices of the disc's file and the build's own bytes, put together as **Download** is pressed |

- The build streams: the level stays on the disc and only what changes of it is held. An item that cannot be built so has the level read whole into the worker's memory, as in `h2studio`.
- **Stop** ends it, and the levels before it go with it.
- A level for the original Xbox is made in a worker too, out of what is saved of it, and refused in words by a browser that gives no memory for it ([xbox-export.md](../studio/xbox-export.md#in-the-browser)).
- Built levels are not stored. They go with the tab, with another disc and with the next build, and are made of the visitor's own game, so nothing sends them anywhere.
- A level's file lacks what the game reads out of the package itself (`workspace::changes_map`): geometry, water and light. Its row names them.
- A build has what is saved. The pane says so when edits are not saved, and when the package has changed since.

## The window

| Part | What it has |
|---|---|
| Menu bar | File (Open, Open game folder, Open map files, New, New level from mesh, New material, Open material, New sound, New picture, Open a sound, Open game type script, Continue with *name*, Open or Show the level, Save the material, Save the sound, Download the sound, Save the picture, Save the script, Keep the UI screens, Save the skull set, Save the campaign, Save the playlists, Save the strings, Download the font or Keep the pose while they are in front, Save into the package, Save patched copy, Export map for the original Xbox, Close map, Open a package, Back to h2r), Edit (Undo, Redo), Window (the panes round the page in front, Reset the panes), Tools (HUD, Game types, Game type script, Skulls, Campaigns, Playlists, Strings, Fonts, Skybox, Changes, Scripts, Cinematics, New camera track, Pose a character, UI Screens, each gated tool with why, and Settings), Help (Keyboard shortcuts, What is not in the browser) |
| Tabs | Home, Games, the guide, the level, its Skybox, its scripts, its cinematics, Keyboard shortcuts, Settings, and a tab for each open tag, material of your own, sound and picture, the game type script and the package, with the native tabs' menu |
| Home | what to open, and the open disc's levels [by name](#what-a-level-is-called): double click, Return or **Open** opens one |
| Games | the disc or folder that is open, its maps, and what is only in ick for the computer |
| Library | Objects and their parts, tags by folder or class, [every level's](#every-maps-tags-at-once), and the changed ones, beside every page but Home, Games, the guide and Keyboard shortcuts |
| A tag | the native tag screen ([tag-editing.md](../studio/tag-editing.md)). **New from this** in its menu, and **Make a copy** in the Library's, make a tag of a path of its own in the package saves go to. A map opens on its scenario's tag until the level is read |
| A material | the native Material screen ([material.md](../studio/design/material.md)): one of the disc as a form, as nodes and as code, and one of your own as nodes or a form with its preview |
| A model | the native Model screen ([model.md](../studio/design/model.md)): Looks, Damage, Shape, Bumps, Wrap, Clips and Bring clips, a look with a health of its own, and a model brought in from a `.glb`, `.gltf` or `.obj` by its button or a drop. What Shape and Wrap change is drawn at once, and again from the package when the level opens. A model opens on it; a vehicle, a weapon and a character have it beside their form |
| An animation | the native Clip screen ([animation-editor.md](../studio/animation-editor.md#in-a-browser)): one clip on the body that wears it, over its keys |
| A picture | the native Picture screen ([picture.md](../studio/design/picture.md)): Paint, Wrap and Form for a bitmap of the disc or a picture of your own. What wears it is drawn plainly beside it, and Make says why it is empty |
| A sound of the level | the shared **Sound** page: every take with its length, its loudness, its peak and its mouth, played and repeated, opened on tracks or replaced by a WAV or a FLAC of your own. A line has **Lips** beside it ([lips.md](../studio/lips.md)): the face of who says it, the words, their shapes and the curve |
| The level's cinematics | the native Cinematic screen ([cinematic.md](../studio/design/cinematic.md#in-the-browser)): the level's own and the package's on one timeline, made, changed and played in the page's picture with their people and sounds |
| A sound on tracks | the native Sound screen ([sound.md](../studio/design/sound.md)): a take of the disc or a track of a looping sound, opened by **Edit on tracks** in a tag's Preview pane, or a WAV or a FLAC of your own, with its volume lines and spectrograms |
| The level | the native World screen: picking, Move, Rotate, Size, Place, Volume, Ground, Paint, Water, Sky, Fog, Light, Squad, Creature, Event, Building and Geometry, the Level pane's rows, and Properties for what is selected ([viewport-desk.md](viewport-desk.md#the-shell)) |
| Foot | **Log**: each open, write, undo, save, refusal and failure. **Not in the browser**: the table of `gated::GATED` |
| Status bar | the page's hint, what is being read, the newest error nobody has seen, for 30 seconds |

Undo is Ctrl or Cmd Z, redo Shift+Z or Y, except while a text field has focus. They step the map's one timeline, its placements and its tags together, as in `h2studio`; the ground has its own while Ground or Paint is in hand, water has its own while Water is, the sky and the time of day have theirs while Sky is, and a material of your own, the script or a sound in front has one too. The panes start in the same places every visit.

Object previews share **Backdrop**, **Lit from** and **Brightness**.
Grid and Plain default to Studio. Level defaults to the level's sun and sky.
Brightness starts on Auto and the browser remembers the mode.
[Preview lighting](../studio/level-lights.md#the-light-of-an-objects-picture)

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

## Change colours together

**Level > Change level colours together** opens **Colours** and **Change many** in the World. The sheet includes the level's sky, air, water and lights where it has colour fields or its own documents for them. **Tag > Change tag colours together** opens the same controls for the tag in front, with an effect's linked colours where available.

Tick the colours to change and use the swatches to preview the shift. **Keep** applies the batch in one step of Undo and Redo. **File > Save into the package** files the tag changes in the working package. The level's own sky and water are written through their usual package documents.

The browser previews the swatches before applying them to the map. The desktop also previews the level while you drag, compares views and recolours its textures together.

## The level's picture

In the World, choose **View > Use it as the level's picture**, then **Frame the view**. Move or resize the frame and choose **Use this view**, or press Enter. The page reads the framed pixels from its World renderer before the editor overlays. **From a file** takes a PNG or JPEG. The picture, name and description go into the level's own package, or into main-menu patches in the working package for a supported level of the disc. Undo and Redo follow the level's timeline.

**In the game** shows the kept picture. With the disc's menu data and the browser build's screen renderer available, the same pane shows the game's flat Select Map or Select Level screen and the lobby in 4:3 or wide. The menu previews use the kept picture while you frame the next one. A loose map needs an editable package of its own or its disc's main menu to have somewhere to put its picture.

## Steer in 3D

In a tag's **Fields** view, choose **Steer in 3D** beside a supported position or marker name, or in its context menu. The shared dialog lets you move or turn it over the model, orbit around it and look through it. It supports the same [camera, marker, bone and joint fields](../studio/design/tags.md#steer-in-3d) as the desktop. **Keep** writes the tag edit in one undo step. Save into the working package as for any tag edit.

The page reads the model from the open map and its available shared files. The dialog uses mouse and keyboard here. It cannot draw the view through a camera in a running game.

## Level meshes

**File > New document > New level from mesh** takes a GLB, a glTF with embedded data or an OBJ. The mesh's file name gives the new multiplayer level its title. The map-build worker uses the disc's base map and the desktop's **Empty** starter and mesh importer, with the same scale, axis and material defaults. The result opens as a map package kept in this browser.

**File > Export > Export structure as GLB** downloads the open level's first BSP, including collision and portals. The disc worker reads the saved geometry and the available shared caches. Unsaved geometry is excluded. The export keeps the desktop's rules for marking disc meshes and refusing maps already marked as built from your disc.

The browser picker takes one file. It cannot read glTF sidecars, OBJ material libraries or separate texture images. Replacing an existing level's structure from a mesh and baking its light after import remain desktop tools.

## Limits

Every native part the web build leaves out is a row of `gated::GATED`, shown in the **Not in the browser** pane and named where the native menu would offer it.

| Part | Why not in the browser | Instead |
|---|---|---|
| The level's art as the game draws it | the page's memory holds the live light's images as far as 48 MiB a structure go, in three structures, and the light that surfaces throw on each other is traced on threads, which a page has not ([viewport-desk.md](viewport-desk.md#the-levels-live-light)) | the level in Retail or Evolve as far as its materials fit, in the light it came with where they do not and by its base maps past 128 MiB, with its sky, fog, decals and plants, the models of its placements as far as 96 MiB go, and marks for the rest |
| The assistant | a page cannot start the Claude or Codex on the computer, and has no safe place for a key | `h2studio` has it, with the owner's own Claude or Codex ([assistant.md](../studio/assistant.md)) |
| The list of whole levels | every level of a disc is read for it, and those of other games out of the levels converted on the computer, on a thread of its own (`App::whole_levels`) | Structures in the Library has most of five levels, which Slice cuts and Bridge and Fill join as in ick ([whole-levels.md](../studio/whole-levels.md#in-a-browser)) |
| Ways to join two areas made from words, and joining the level itself | a page cannot start the Claude, Codex or Ollama of the computer (`app/join/{asking,four}.rs`), and the ground of a level is there to be drawn alone (`Sides`, `NO_GROUND`) | **Join** goes straight across between two things that stand in the map, as in ick ([whole-levels.md](../studio/whole-levels.md#in-a-browser)) |
| New baked light in a level | `light_bake` blocks on the GPU between its steps (`Device::poll` with a wait in `gpu.rs`, `gpu_paths.rs`, `gpu_sums.rs` and `receivers.rs`), which WebGPU does not have. Its lowest profile holds 384 MiB at once (`light_bake::Memory`), it reads a level through `crates/apps/cmd-live/src/lighting/`, and only the game's Evolve renderer draws the `.h2lm` it writes | a map made here has the light of its sun and its sky when it is built (`ground.dress`, `content_kit::stage`), and Light moves and adds the level's own lights |
| A block-out that follows as it is drawn while it is walked | [the game in the page](web-play.md) takes new shapes only as it starts | **Build** in **Level > Block-out** puts the shapes in the level ([a map made here](#a-map-made-here)), and **Play** walks it |
| Parts of the game's own models in a model put together (**Build it here**) | Extract reads them (`app::extract`, over `cmd-live`), and it is native only | **Build it here** puts boxes and outlines drawn on the ground together, and a thing can start from a whole model in the game |
| Other clouds for a level the game gives some | `workspace::check_set` turns the later of two packages off that add one tag to a level, and `content/sky` adds these. The page draws the painted clouds of those levels in their place (`level_clouds::in_the_painting`), so a change would not show | the clouds are shown. Any other level takes clouds of its own, and the Skybox [builds it](#a-package-built) with them |
| Another map's things on a map made here | a page builds packages on the disc's own levels, and a map made here is none of them ([what every map has](#what-every-map-has)) | Paint its own things and the rocks of every level on it, or work on a level of the disc |
| A picture made from words, and a painted one as the game draws it | a page cannot start the program that makes pictures, and `native-render` has the disc's pictures alone there (`crates/apps/studio/src/app/bitmap_preview/game_off.rs`) | the Picture page paints, brings a file in and saves into the package, and shows the paint plainly on what wears it |
| The scene behind a menu, and the sheet of every screen | the scene is the menu's level as the game's renderer draws it, and drawing every screen at once would hold the page up | [UI Screens](#ui-screens) shows each screen as it moves, and Export downloads the one that is picked |
| A HUD beside the game's own picture of it | the HUD page does not read [the game in the page](web-play.md) | Play shows the HUD with its edits, and [the HUD page](#huds) draws it at any state that is set |
| A campaign started as one run, and levels of Halo and Halo 3 in it | [Play](web-play.md) starts the one level that is open, and `h2studio` converts the levels of the other games | an open mission plays from its start. [Campaigns](#skulls-and-campaigns) puts the levels of the disc in order and sets what each is played on, and Skulls makes the sets |
| Saving over the source | a page cannot write the visitor's files | the `<map>.edited.map` download |
| The check for the original Xbox before a save, and its rows in Problems | it is made from what is saved, and `workspace::xbox::make` lays the whole level out again each time, in some four times the level's size of memory | **Check after each save** in File > Export > **Export map for the original Xbox (2004)...** does it in the background and lists the same rows there ([xbox-export.md](../studio/xbox-export.md#in-the-browser)) |
| A match of bots alone, and a game that runs elsewhere | the page's game plays the open level as a walk, a round or by itself, and pairing needs a Unix socket | [Play](web-play.md) starts the open level in the page, with up to 15 bots |
| What a running game is doing (Session, Rendering, Objects, Physics, Profiler) | the pages read `play::pair`'s link, which [the game in the page](web-play.md) does not have | the status bar has its frames a second |
| Matches and missions run with no picture, and bots that are trained | each is a process of its own | none |
| The game on a phone, a television, a headset or an Xbox | a page cannot build a program, install one or find the devices on the network | `h2studio`'s [Devices](../studio/design/devices.md) |
| VR | how a weapon is held is set against a game that runs in a headset | `h2studio`'s [VR page](../studio/design/vr.md) |
| Films and pictures of a game | a game on the computer takes them, and keeps them in a folder | none |
| Tags written out as files | Extract fills a folder with files | a picture, a sound and a screen are downloaded from their own pages |
| A picture or a sound made by a script | a script runs as a process of its own | the Picture and the Sound pages take a file |
| A character of another level posed, and a sky or a level behind him | the page holds the open level alone, and those are read from the rest of the disc | [the characters of the open level](#bones), before a studio's wall, a colour or nothing |
| Word of a job that ends while the tab is hidden | a browser stops drawing a hidden tab | a window in view behind another is told, and [Settings](../studio/notices.md) says of which jobs |
| Agent API socket | a Unix socket server on its own thread | the methods in-process |
| Terminal and Director | Terminal starts a shell through `portable-pty`, and Director needs a local game connection | Console runs commands in [the game that plays](web-play.md#the-console), and Log shows activity in the browser |
| Recording a sound | the page has no microphone | Import a WAV or a FLAC |
| Announcer voice and image generation | `ureq` with TLS, `std::process::Command` | none |
| Screenshots and scripted input | Dear ImGui's test engine is native-only | none |
| Windows outside the main window | no multi-viewport on one canvas | panes dock inside the page |
| The browser's own keys | it may keep the keys that open, close and change its own tabs | a tab's cross and the middle button |
| Clipboard access outside a browser command | The page exchanges plain text during a [browser clipboard event](#clipboard) | Use the browser’s shortcuts with the field or pane in focus |
| The layout from visit to visit | the native build's is in a file on disk | the default panes each visit |

The document's own rules:

- A list grows, and a name the map has not got is added, only while the level is open: they are written with it. Without it a write keeps its length.
- The scenario tag is read only (its level edits it); tags in a structure's own bytes and tags with no data here show no fields.
- WebAssembly memory does not shrink, and Studio's is fixed, so a map whose tags take over 32 MiB is refused before they are copied in, and so is a level whose files are too big for the memory ([studio-crates.md](studio-crates.md#memory)). Its log line gives both sizes. The largest retail map sends 8.5 MiB ([document-memory.md](notes/document-memory.md)).
- The download is `<map>.edited.map`, so it never replaces the visitor's file by its name alone.
- The renderer is WebGPU only. A browser without `navigator.gpu` gets the page's message.

## Building it

`scripts/studio-web.sh` writes `web/public/halo2/studio/` (ignored by git), which Vite copies into the site and builds the page from `web/ick.html`:

| Step | Command | Output |
|---|---|---|
| the module | `cargo rustc -p studio-web --lib --release --target wasm32-unknown-unknown -- -C link-arg=--import-memory -C link-arg=--export-memory -C link-arg=--initial-memory=67108864 -C link-arg=--max-memory=536870912 -C link-arg=--import-table -C link-arg=--growable-table -C link-arg=--table-base=4096` | `studio_web.wasm` |
| the glue | `wasm-bindgen --target web --no-typescript --out-name studio-web` (wasm-bindgen-cli 0.2.130, the lock's) | `studio-web.js`, `studio-web_bg.wasm` |
| the provider | in a dear-imgui-rs v0.23.0 checkout with submodules and `SHARED_MEMORY_SIZE` and `SHARED_TABLE_SIZE` set to the script's `memory_mib` and `table_slots`: `cargo run -p xtask -- build-cimgui-provider --out-dir web/public/halo2/studio` (Emscripten 7.0.1, libclang for bindgen) | `imgui-sys-v1.js`, `.wasm`, `-wrapper.js` |

The Pages workflow (`.github/workflows/pages.yml`, "Build Studio for the browser") installs wasm-bindgen-cli and the Emscripten SDK and runs the script before `bun run build`. The step has `continue-on-error: true`, so a failed Studio build doesn't hold the site, but the step after it writes an error annotation on the run; the page then says Studio could not start. After the site is built, `scripts/ci/start-studio-web.mjs web/dist` opens `/ick` in Chrome and fails the run when the editor does not open or stops within ten seconds. Live does not reuse the bundle of a run that failed there; the module its own job builds is not opened. The page's host and the worker are the site's own, built by `bun run build`, and `h2-web.wasm` (`bun run wasm`) carries `h2w_doc_open`, `h2w_scenario_open`, `h2w_files_read` and `h2w_doc_save`.

CI's wasm32 check (`.github/workflows/ci.yml`, job `Types (wasm)`) compiles `studio-web` and, in a step of their own, the tools' documents for wasm32 on every push and pull request, so a change that breaks either fails there. On the host, `cargo xtask test -p studio` and `cargo xtask check` run `cargo check -p studio --no-default-features --features web` (`studio_web_check` in `crates/tools/xtask/src/main.rs`), the one build of the web feature set that needs no wasm32 toolchain: a native-gated module reached from `theme`, `web` or `h2-web` fails it.

Live reuses a complete Pages bundle from the same master commit ([deploy from CI](../../live/live-worker/live-worker-deploy.md#deploy-from-ci)). Otherwise the deploy workflow (`.github/workflows/live-deploy.yml`) runs the script in its own job (`web (studio)`), also `continue-on-error` with an error annotation when it fails (and a check that the module and the provider's three files exist), hands `web/public/halo2/studio/` to the deploy job as an artifact, and ships the site at live.forbes.red, so Studio is at /ick there too, and its older addresses go there ([web-play.md](../h2-web/web-play.md#on-liveforbesred)). The page's importmap names the public files' path (`/halo2/studio/`) and the rest goes through `publicPath` (`web/src/halo2/siteBlobs.ts`). There `studio-web_bg.wasm` is a blob in R2: `main.ts` asks `siteUrl` and hands the glue `/halo2/blob/<sha256>`; the provider's `imgui-sys-v1.wasm` stays a static asset ([web-play.md](../h2-web/web-play.md#heavy-files)).

## Slices

| Slice | What | Needs |
|---|---|---|
| 1 | Studio's shell and one map's tags | dear-imgui-rs 0.23's wasm provider, `h2-web` without `module` |
| 2 | Studio's `TagDoc`, `tag_api` and tag screen in the browser build; the worker keeps `WebDoc`, whose load says what is sent | host calls gated in `crates/apps/studio/src/app` |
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
- No film has been drawn or written in a browser. AAC encoders start with some milliseconds of silence, and whether the sound sits that much late is not measured.

## Related

- [studio-crates.md](studio-crates.md): every crate Studio links and whether it builds for wasm32, and the plan for the viewport.
- [web-play.md](../h2-web/web-play.md): the site, its picker, the remembered disc, the worker and the module Studio reads the disc through.
- [editor.md](../studio/editor.md): Studio, the native editor.
- [agent-api.md](../studio/agent-api/agent-api.md): Studio's socket API, whose methods the web build answers in-process.
- [editor-tags.md](../studio/editor-tags.md): the field registry and Studio's tag document.
