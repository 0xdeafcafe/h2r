# Make ick fast to change

Measured at `163a2f8d51` for source counts. Studio source paths start in `crates/apps/studio/src`.

**Give the running window live design values first.** Changing one button colour recompiles the library that owns every editor. For Rust edits, make one screen independently runnable before splitting the suite. Moving widgets underneath the same enormous library can make a widget edit slower.

## Where the time goes

`git ls-files` and `wc -l` give 968,137 lines across 2,598 Rust files under `src`, including 149,105 in test paths alone. The Studio entry in `Cargo.lock` lists 155 dependencies including optional, platform and test dependencies, 124 without an external source. Neither number measures a warm edit.

Two dev cache misses in the local kache log show why timing the linker alone would mislead. Filter [kache events](../dev/notes/2026-12-26-rebuild-time.md#reproduce) for session `213191649eb1eae9`, checkout `69b53231`, 17:01 to 17:03 UTC on 27 December. This build also compiled dependencies. The log does not identify a single edit.

| Unit | Elapsed | Cache key | Compiler | Cache store |
|---|---:|---:|---:|---:|
| studio library | 258 s | 36.9 s | 213.0 s | 5.6 s |
| h2studio executable | 50 s | 4.5 s | 28.7 s including link | 16.1 s |

`lib.rs` contains all four local cases below. `main.rs:9` imports the library. After a Rust source change, expect Cargo to revisit the library, then compile and link the launcher. Unchanged dependencies stay fresh. Rustc parses, expands and checks the library, then generates machine code and archives it. A check skips that last part and the executable link. A normal build excludes test-only bodies.

| Edit to replay | Additional work or reuse |
|---|---|
| `theme.rs:421`, RAISED | `ui/kit/tokens.rs:8` re-exports BUTTON. Constant users can change across many codegen units. |
| `ui/kit/button.rs:100`, natural padding | A small calculation with potential for local reuse. Inlining can spread it. |
| `ui/screens/history/mod.rs:37`, LIST_W | Same library even with History closed. A saved pane width can mask this default. Other editors could stay fresh behind separate crates. |
| `api/update.rs:44`, refusal text | Same library even in a window that receives no calls. Wire types stay fresh. |
| `crates/tools/sky-edit/src/lib.rs:101`, smooth | Rebuild sky-edit and affected consumers including skybox, level-view/process and Studio. See their manifests. Building h2studio alone does not replace the renderer executable. |

Rustc can reuse queries and unchanged codegen units with incremental state. On an uncached agent dev build, [`scripts/agent-build.rs:209`](../../scripts/agent-build.rs#L209) disables it. The same applies to `play` despite its 256 units and incremental setting. The wrapper preserves it for `engine-loop` with optimisation level 1 and LTO off. Compare whole profiles, never attribute the difference solely to incremental compilation. [Studio test trials](../dev/notes/not-adopted.md) lost at both 4 and 256 units. Nightly Cranelift saved one second elsewhere and broke a test. Keep [dev defaults](../dev/build-speed.md).

[Cargo timings](https://doc.rust-lang.org/cargo/reference/timings.html) show overlap and sometimes the library codegen boundary. Use warm check as a front-end proxy. Never subtract check from build or call the binary bar link time. Time the final linker driver separately. Track queue, cache and disk alongside the [critical path](../dev/build-measurements.md).

## Who owns an edit?

`app.rs:1190` has 233 fields. 471 files contain `impl App {`. Of 771 UI files, 308 mention `&mut App`. Of 414 API files, 388 name App.

These disjoint groups count literal `app.field` access, including `cx.app.field`, in UI, API and play modules including their roots. Write columns count distinct fields with visible assignments, including subfields, or mutable borrows. This source scan skips line comments, conventional test paths and simple test modules. It misses aliases, setters and indirect writes. Absence means no direct match in those three modules.

| Access from | Fields | UI writes | API writes | Play writes | Examples and proposed owner |
|---|---:|---:|---:|---:|---|
| None | 83 | 0 | 0 | 0 | source, loaded, pending, tabs stay behind session operations |
| UI only | 28 | 13 | 0 | 0 | window_menus, dialogs to shell |
| API only | 9 | 0 | 2 | 0 | page_gpu to capture service, scan requests to workers |
| UI and API | 78 | 46 | 41 | 0 | past, menus, sky_screen, devices to editor documents and view state |
| API and play | 2 | 0 | 1 | 1 | game_maps_stale, shader_overrides to game link |
| All three | 33 | 23 | 19 | 20 | session and tags to documents, frame to shell, pairing to process owner |

For example, `ui/screens/tag/try_it.rs:84`, `api/game.rs:186` and `play/setup.rs:145` all mutate pairing. Give callers requests and a read-only status. Keep one writer for each document, including undo, dirty state and save decisions.

| Cycle blocking a split | Smallest useful cut |
|---|---|
| Screen receives mutable App, Studio and GPU through `ui/shell/mod.rs:74,221`. `app/stage.rs:153` draws a UI menu. | Return menu intents. Narrow the existing Screen context one editor at a time. |
| Provider takes `&mut App` (`api/seams.rs:113`). `app/shell/view.rs:644` constructs Api to save strings. `api/tag_outline.rs:15` imports UI, which takes Api in `ui.rs:593`. | Extract save and outline queries shared by both adapters. Keep validation, grants, refusals and held calls at the API boundary. |
| `app.rs` owns play's Bridge and viewport ToolOptions. `play/edits.rs:1302` uses API parsing. `play/tag_sync.rs:1190` uses fields, which imports play issues (`fields.rs:80`). | Move block decoding and tag write construction below both. Send edit results back. |
| Play imports viewport poses (`play.rs:3513`). `viewport/stage.rs` has implementations in `app/stage.rs` and `app/browser.rs`, yet `viewport/desk.rs:13` imports concrete app tools. | Share pose maths and narrow borrowed views. Keep synchronous drag feedback. |
| All six kit files naming App do so in tests. Production still imports shortcuts in tips, rules in code, GPU and MapListUi in icon. `theme.rs:29,1182` imports tips, LinkTone and rules state. `app/colours.rs` imports kit swatches. | Keep theme with kit. Pass chord text, spans, texture IDs and redraw callbacks. Leave upload, platform interaction and domain adapters outside. |

## Build boundaries worth paying for

Source sizes include tests and overlap. Arrows point towards dependencies.

| Target | Current source or budget | Export and allowed dependencies |
|---|---:|---|
| studio-kit | 37.7k kit + 8.2k theme | Controls, tokens, fonts and gallery → ImGui and small utilities. No engine. `ui/kit/page.rs:216` already takes only Ui and Fonts. |
| studio-contracts | 1 to 2k budget | IDs, command descriptors, replies and service interfaces → existing protocol/value types. No App or catch-all Action. |
| studio-history | 1.9k screen + selected parts of 6.5k app/past | Book, Filter, Ask and screen factory → contracts, kit. Move Model's keyboard predicate to kit and share comparison widgets with Changes (`ui/screens/changes/compare.rs:12`). |
| Later editor candidates | Screen trees in k lines | Tag 7.5 plus fields 16.2, World 31.5 plus viewport 27.3, Sound 3.6, Model 12.2, Skybox 3.7, Menus 4.1, Devices 3.3, VR 4.4 → kit, contracts and their own tools. No sibling imports. |
| Process client | subset of 69k play | Launch, attach, commands and frames → wire types. Native supervisor owns children. Browser supplies in-process services. |
| Studio host and launcher | 375k app, 156k API before extraction, 1.8k main | Host implements services. Thin launcher depends on host and editor factories. Host never imports extracted editors. |

Adapt `ui/screens/mod.rs::all` and `api/seams.rs::register` to accept contributions from the launcher. Give each screen `draw(view, services) → commands` and `restore(saved)`. Replace History’s direct `past.page.way` assignment (`ui/screens/history/mod.rs:166`) with an Ask. Register one descriptor per editor with ordered menu rows, shortcuts, method shapes and handlers beside the document. Preserve provider precedence and duplicate checks. Let `app/commands/menu_bar.rs` keep deriving menus from the catalogue. Compose local slices instead of growing `app/commands/catalogue.rs:502`, `api/mod.rs::METHODS` and both screen lists.

This direction keeps the old library fresh on a migrated screen edit. Shared kit or contract edits still fan out. Extra crates add metadata, public interfaces, feature wiring and test links. Keep local tests with each owner. Keep whole-window tests in Studio.

## Save to visible frame

**S** denotes planning estimates in seconds on a warm Mac. B is the measured Rust build still required. No Studio reload timings are available.

| Route | S seconds and effort | Requirements and failure modes |
|---|---|---|
| Live design file | 0.05 to 0.25, day for buttons, days for icons | Watch a loose dev file, wake idle windows and validate against embedded defaults. Replace const reads at `ui/kit/button.rs:112,119` with a frame snapshot. Swap before `main.rs:1163`, reapply style per context, update both measurement and paint. Replace `ui/kit/icon.rs:47` OnceLock and fixed GPU key with versioned sheets. Retire old textures after frames finish. Keep the last valid set. Font changes need atlas rebuilds. |
| Rust function patch | 0.3 to 3 for a small experiment, 2 days | [Subsecond](https://docs.rs/subsecond/latest/subsecond/) supports Apple silicon. [DX](https://dioxuslabs.com/learn/0.7/essentials/ui/hotreload/) patches the main crate only. Studio's library is outside that boundary. Try a pure gallery function via `subsecond::call`, `dx serve --hotpatch` and a devtools connection. Verify compiler wrapper compatibility. Static initialisers stay old, thread locals can reset (`theme.rs:345`), layout changes can crash. Keep C++ contexts, font IDs and callbacks in the host (`lib.rs:220,236`). |
| Editor dylibs | 2 to 15 including small rebuild, weeks | Follow the [XR boundary](../dev/build-iteration-plan.md). Versioned C ABI, opaque handles, owner frees memory, drain callbacks before unloading. Keep Rust traits and unwinding inside each module. Host owns ImGui. Crossing by draw commands adds marshalling each frame. Copy DLLs on Windows. No browser equivalent. |
| Restore on restart | B + 1 to 3 target with warm services, weeks | New window and GPU context. No guarantee for cold map reads. See below. |
| Layout data | 0.05 to 0.25, days per form family | Reload pane widths, order and field groups by stable ID. Keep focus and scroll, reject missing keys. Leave gestures and custom canvases in Rust. |

`update.rs:80` needs two stable observations a second apart. Relaunch directly on successful build in dev. `main.rs:727` relaunches the executable, repeating registration, GPU setup and font loading. `app/restore.rs:206,590` already saves layout, level tabs and chain selection strings. Restore actual document tabs, selection IDs, scroll, camera and lens after loading. Retain save prompts until versioned draft and undo recovery round-trip. Never serialise App.

Both children watch their parent and both owners kill on drop (`play/launch.rs:773`, `play/level_view.rs:482,535`). A supervisor must own both children and scratch files, lease control to one UI, verify protocol and document revision, reconnect picture streams and reap abandoned sessions. Reuse [game.rebuild](../apps/studio/engine-loop.md) for engine-only edits. Even with separate Rust renderer and simulation processes, Studio still compiles against `boot/gpu`, `native-render`, `scenario-edit/native-preview` and `level-view/process` (`../Cargo.toml`). Remove each native edge only after replacing its last local use, including `api/ui_rules.rs`. Extend `play/running_copy.rs` to the Windows launcher so builds can replace it. The `web` build substitutes app, UI and play modules in `lib.rs`. Feed the same validated data from the page and restore from browser storage, without native watchers.

## Land independently

| When | Deliver and measure |
|---|---|
| Day one | Live button colour and height in Component kit and a real page. Ten saves, p95 under 250 ms, same process and selection, correct hit box, invalid save keeps last valid values. |
| Week one | Restore camera and selection on clean restart. Require ten exact round trips including a moved camera and a selected placement. Separately run button specimens without App. Compare time to first useful failure. `headless/gate.rs:384` multiplies fixtures by sizes and scales. Run affected cases locally, retain full CI coverage. |
| Only on evidence | If library work dominates, extract kit with a gallery binary. Require button edits there to skip Studio entirely. Then pilot History through adapters. Require Cargo to leave the host library fresh and median screen-edit time to drop at least 30%. If cache keys dominate, investigate those first. If returning dominates, fund supervision. Skip wholesale splits, a layout language and plugin infrastructure. |

`ui/kit/grid_tests.rs:63` constructs Headless and App, opens the kit and waits three frames to exercise a cell. Keep the direct cursor tests at line 14. Exercise interaction in a single widget fixture and retain one page routing test. Split `api/tests.rs` (8,603 lines) by provider for merges. File moves alone save no compiler time. A file move can exhaust `ui/kit/raw.rs` per-path budgets. Move allowances with files, run `never.rs` and colour scans over all registered roots once, and group failures by rule and component. Update CI filters as tests move. `.github/workflows/studio.yml` builds one archive and runs four Studio groups.

## Not verified

Use one checkout and target. Warm each profile, repeat unchanged, then replay three distinct variants per edit with fixed features and comparable load. Record median, range, dirty units, cache hits, peak memory and disk. Time restart request, usable frame and recovered selection separately on History and World. Compare `session.status`, `shell.front`, `nav.status`, `view.camera` and `game.status` before and after. Check macOS, Windows and wasm before widening any cut.
