# Play in Studio's own process: one engine, one renderer

Evidence for [game-view.md](../game-view.md). A design note, not a
description of the code; the design pages state what the code does.

## 2026-12-07: the owner's target, and what it takes

Commit: this branch (`lane/play-embedded`), read statically; nothing was
built for this note beyond a `cargo check`. Reproduce the pointers with
`git grep -n` on the paths below.

**Target.** The map is loaded and drawn by Studio. The simulation exists
beside it, paused. **Play** starts the ticks; **Stop** stops them and
restores the edited state. Nothing boots or loads on Play, there is no
second process and no second renderer, and so no "game picture" to embed.

## Where it stands

| Piece | Today | Path |
|---|---|---|
| Edit view | Studio's own renderer draws the document (Draft); no sim | `crates/apps/studio/src/viewport/`, `app/world.rs` |
| Play | a child `h2 play --editor`, owned by Studio, its picture read from a ring | `play/launch.rs` (`OwnedChild`), `play.rs` (`run_preview`), `play/picture.rs` |
| Sim | lifted guest code (clang or Cranelift dylib) over a fixed guest RAM, driven by `boot` | `crates/apps/boot/src/lib.rs` (`run_hosted`, `run_sim`), `crates/runtime/runtime/` |
| Sim to render | the sim thread extracts guest memory into an owned `FrameScene`, published through a mailbox; the render thread never reads guest memory | `crates/engine/scene-extract`, `crates/engine/frame-scene` (`mailbox.rs`), `crates/engine/native-render` |
| Edits to a running sim | per-edit agent calls into the child, a reload as the fallback | `crates/extensions/hot-tags`, `agent/src/hot.rs`, [realtime-edits.md](../realtime-edits.md), [live-edit audit](2026-12-07-live-edit-audit.md) |
| Restore | `state.save` / `state.load` (RAM, kernel, devices, a RAM hash; `cow` image) | `crates/runtime/snapshot`, `extensions/game-core/src/snapshot_glue.rs`, [snapshots.md](../../../runtime/snapshot/snapshots.md) |
| Studio's link to `boot` | already an optional dependency (UI kit, sound tables), never a run | `crates/apps/studio/Cargo.toml` (`boot`) |

What helps: the generated module is a `dlopen`ed dylib, so loading it from
Studio is the same call; `FrameScene` is typed, guest-free and `Serialize`;
`h2 sim` already runs the sim headless with no window
(`boot::run_sim`); snapshots already give "restore the state before Play".

## What it takes

| # | Piece | What is needed | Blocker today |
|---|---|---|---|
| 1 | Guest address space | the guest's RAM, page table and dirty bits are one process-wide arena at a fixed layout (`runtime/src/guest.rs`, `ffi/memory.rs`); Studio must reserve it at start (its own allocations fall elsewhere) and keep it for the process | not tried; Studio is a large process (wgpu, Dear ImGui, WebView): the reservation can fail or fragment, and a 32-bit-style fixed window is hard to add late |
| 2 | Lifted module | `dlopen` the clang dylib (`H2_TIER=clang`, built beside the editor by `h2 build`); `recomp::register_*` installs its tables | module staleness checks live in `cli`, not `boot`; the module is built by an `h2 build` (about 16 min cold, [build-cache.md](../../../recompiler/emit/build-cache.md)); Studio must find it or ask for the build |
| 3 | Fault handling | one process-wide `SIGBUS`/`SIGSEGV` handler for the guest RAM window and fixup tables (`recompiler/hostfault`), chained to the previous handler | Studio's own crash reporting, Metal/driver handlers and the Rust stack-overflow handler share the signals; chaining is designed ("goes to the handler installed before") but never run beside wgpu |
| 4 | Process-global state | the engine, hooks and extensions keep process singletons (a census finds about 1,500 `static` items with `OnceLock`, `Mutex`, atomics or `thread_local` under `engine`, `extensions`, `runtime`, `platform`, `apps/boot`) | a run is assumed to be the only one in a process and to end it: Stop that returns to editing cannot tear them down, so Stop must be "restore", never "exit and boot again". Needs a census of what a second Play would find dirty |
| 5 | Threads and the host | `run_hosted` takes the entry thread, wants a `Host` (D3D backend, audio, input, a between-slices callback that paces and can end the run) and an event loop in `app::run` | Studio owns the one winit loop; the sim would run as a `Host` with no window: no D3D backend (see 6), audio sink, Studio input |
| 6 | Renderer | the sim must publish `FrameScene`s that Studio's renderer takes; the child must not need a GPU. `native-render` is the renderer; `level-frame` (lane/frame-builder-spike) is the trial of that renderer in Studio | the carried part (`GuestOp`, HUD, menus, transparents, effects, decals: [frame-scene.md](../../../engine/frame-scene/frame-scene.md) 4.3) is still guest draws that need the D3D state model; slices 4 to 6 and 9 are not built. A scene with carried ops cannot be drawn without the guest's D3D entries |
| 7 | World from the document | the sim loads a `.map` through the VFS (`map_override`, `H2_MAP_DIR`, `level_boot::tags_request`); the document is a tag store plus edits | the sim has no "build my world from this document" entry; Play today writes a play copy (`launch::write_launch_copy`) and boots it. Hosted, the map must load once at open (not on Play), so the open document is also the sim's loaded map |
| 8 | Edits to paused sim state | Studio's edit stream applied to the sim's memory at the paused boundary: `hot-tags` raw overlay, placement transactions, edit arena (`realtime-edits.md`) | the audit lists what still needs a reload (BSP rebuild paths); in one process the reload becomes a direct call instead of an agent round trip, but the set that cannot apply live stays |
| 9 | Restore on Stop | `state.save` at Play, `state.load` at Stop, with the edit journal replayed on top of the restored state | snapshots are "tested over synthetic machines; not yet run against the game" ([snapshots.md](../../../runtime/snapshot/snapshots.md)); quiescence needed; the checkpoint covers RAM and devices but not Studio's own copies of sim-derived data |
| 10 | Crash safety | a sim crash is now Studio's crash: edits must be on disk first | Studio's autosave and the edit journal exist (`app/doc_save.rs`, `project-history.md`) but are not tied to the sim; a fault in lifted code with an unresolved fixup (a bad guest pointer from an edit) takes Studio down |
| 11 | Hot reload of the module | a rebuilt dylib replaces the old one | `dlopen` of a new image beside a live arena is unsupported; the module is replaced only with the sim stopped and the process-global tables (`register_*`, fixups) re-registered; they have no unregister today |
| 12 | Loading, fades, menu | none to skip: the map is already loaded; the first tick is Play | the guest's own front end (main menu request, attract, movies) must be bypassed at the sim's start, which `--editor` does today in the child (`level_boot`, `play_cmd.rs`) |

## Phases

| Phase | Content | Exit | Risk |
|---|---|---|---|
| 0 | Spike: in a Studio test or a `--sim-spike` flag, `dlopen` the module, reserve the arena and run `boot::run_sim` on a worker thread beside the UI, no render | the sim ticks 600 ticks in Studio's process with wgpu alive; fault handler chained; digest equal to `h2 sim` | 1, 3, 4. Fail here and the design needs a different shape (below) |
| 1 | Survey: census the process-global statics the sim needs reset on Stop (pass the second-run test: `state.load` then run again) | a list per static: reset, keep, or restore by snapshot | 4 |
| 2 | Sim state from the open map: load the map once when opened, paused at the first tick; `Play` ticks, `Stop` is `state.load` of the open-time snapshot | Play, Stop, Play again repeat with equal digests | 7, 9 |
| 3 | Scene stream: the sim publishes `FrameScene`; Studio's renderer (`level-frame`) takes it and draws objects, players and camera in the World. Typed content first (views, instances, lights, fog, post); carried content (HUD, effects) draws through the guest D3D path until typed | the World shows Play with no second renderer for typed content | 6, the largest piece of work |
| 4 | Edits at the paused boundary: route the existing edit stream into the in-process sim; keep the reload set | every row of the live-edit audit applies or says it reloads | 8 |
| 5 | Crash safety: write the journal before every edit that touches sim memory; run the sim under a guard (fault in lifted code is recoverable only by restart) | a sim fault leaves the document recoverable | 10 |

If phase 0 fails (arena reservation, signal chaining or process-global state),
the fallback shape is the one in the tree: an owned child whose frames are
either read from a ring (today) or built as a `FrameScene` and streamed over
the agent socket to Studio's renderer. The scene stream is the same work as
phase 3, so building it first loses nothing: the child can run with the
renderer and window off (`frame-scene.sink` is built for a locked run that
publishes without a GPU, [switches.md](../../../runtime/switches.md)) if the
scene it publishes is typed enough. `FrameScene` is `Serialize` today; the
carried ops and the texture uploads are not a streamable form.

## Risks

| Risk | Why | Mitigation |
|---|---|---|
| A sim fault takes Studio down | lifted code on a fixed arena, faults handled by a signal handler | journal first; phase 5; keep the child shape available |
| Process singletons | about 1,500 statics, no teardown | Stop as restore; phase 1 census; tests that run Play twice |
| Carried guest draws | the renderer cannot draw them without guest D3D | type them first (HUD, effects, transparents), or keep them guest-drawn through phase 3 |
| Arena reservation | big fixed address range in a large host | reserve at process start, before wgpu |
| Module build time | 16 min cold clang build | the object cache (`H2_OBJ_CACHE`), the fast tier for edit sessions |
| Edit-then-Stop semantics | Stop restores the snapshot; edits made while playing do not exist | edits while Play is on are refused or kept on a journal replayed after the restore |

## First step

Phase 0 is the smallest step, and it is not small: it needs a built module,
the arena and a worker thread, and a Studio run that cannot be asserted in a
unit test without the disc. It was not started here. This lane built the
parts that hold in either shape (an owned game that ends with Studio, no
window or menu, Stop returns to the map, no Game-window entry in the menus).

## Evidence kept in this lane

- Owned child: `play/launch.rs` `OwnedChild`, `play_cmd/editor.rs` `watch_parent`, now with a forced end after `PARENT_GRACE` for a game wedged in a load.
- Stop returns to the map: `Play::back_to_map`.
- The View menu no longer opens the Game window; `game.placement` does.
