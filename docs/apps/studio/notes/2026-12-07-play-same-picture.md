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

## 2026-12-07: phase 0 spike and phase 1 census

Commit: this branch (`lane/sim-in-studio`), read statically and
`cargo check -p studio --bin h2-editor`; the spike has not been run (a lane
cannot run a game). Reproduce the counts with the `rg` pattern below.

### Phase 0: the spike

`h2-editor --sim-spike <match.toml>` (`crates/apps/studio/src/sim_spike.rs`,
hidden, not in `--help`). It does what `h2 sim run` does (`cli/src/sim_cmd.rs`,
`run_one`) inside Studio's process: the same environment, the same
`tier::plan_light`/`plan`, then `boot::run_sim` on a worker thread named
`sim-spike`, while the main thread draws a cleared wgpu frame every 50 ms and
waits for it. Before the run it installs a sentinel `SIGSEGV`/`SIGBUS`
handler (standing in for Studio's own); a store into a `PROT_NONE` page no
guest owns is repaired by the sentinel, once before the run, every second
during it and once after. That passes only if `hostfault` forwards to the
handler installed before it. The run writes its report; the spike prints the
rolling `state_digest_v1` and, with `--ref`, compares it with the report
`h2 sim run` wrote for the same file (`docs/runtime/sim-examples/studio-spike.toml`:
600 ticks, `detail = "training"`).

What reading the code changed in the plan:

| Plan said | Code says |
|---|---|
| reserve the fixed guest arena before wgpu | there is no fixed host address to reserve on macOS. `Ram::new` asks the OS for the block (`cow.rs`: the preferred low address is Linux x86_64 only, with `MAP_32BIT` and OS-placed fallbacks); the flat alias (`H2_FLAT_RAM=1`, off) reserves 4 GiB anywhere. The guest's "fixed arena" is a guest physical range inside that block (`LoadOptions::halo2`). Risk 1 is smaller than the table says; the spike leaves the reservation to the runtime's loader |
| chain the fault handler | `hostfault::unix::install` saves the previous action per signal in `PREVIOUS` and forwards non-guest faults (a `SIG_DFL` previous is restored and the fault retaken). The runtime's older write-watch handler (`flat/protection.rs`) chains the same way. Both install once per process (`OnceLock`) and are never uninstalled |
| run `boot::run_sim` | `run_sim` is the whole sim: XBE load, module `dlopen` (`libloading`, through `emit::host::open_library`), kernel, VFS, hooks, a System Link host with loopback ports, bots. It takes the calling thread as the run's thread and returns a `RunReport`; it does not call `process::exit` |

### Phase 0 risks found

| Risk | Where | Effect |
|---|---|---|
| The memory watchdog counts the whole process | `mem_watch::start` in Studio's `main`; `monitor` exits with code 86 at `H2_MEM_HARD` (lesser of 16 GiB and 75% of RAM) | the sim's RAM, caches and bot data add to Studio's footprint; the spike starts the watchdog too, so a limit shows as exit 86 with a report in the data dir's `logs/mem/` |
| Registration is once per process | `recomp::prune` (`REPLACED`, `DECLARED`), `recomp::fallback` (`TABLES`, `XBE`, `STATE`, `PRUNED`, `UNREAD`), `render_entries::RETAIL_ENTRIES`, `hooks::leaves::POINTS`, `hostfault` `INSTALLED` | one run per process works; a second `run_sim`, or a rebuilt module (phase 0 row 11), hits a set `OnceLock` and keeps the first run's tables. Stop must restore, never boot again |
| The loader uses the first image's bytes | `fallback::XBE` is a `&'static [u8]` set once | a second image or a different XBE in one process is unsupported |
| Sim thread panics or a guest fault ends the thread, not the process | `run_sim` returns `Err`; a fault no handler owns goes to the sentinel and then the default action | the spike reports the join error; in Studio this is the "crash safety" row (10) |
| The sim thread count | `h2 sim` runs bot think workers and the kernel's guest threads on host threads | Studio's UI thread is separate; a busy sim contends for cores with the UI (not measured) |
| `run_sim` does not call `logging::init` | `boot::run` does | the spike's output is the run's `eprintln!`s; a Studio that wants the guest log must init it once |
| Bot nav | `H2_BOTS_NAV_AUTO=0` as `h2 sim run` sets; the CLI builds nav first (`bots_nav::ensure`, the `desktop` feature of `cli`) | the spike does not; run `h2 sim run` on the file first (it builds the nav), and the spike then finds it |
| Mid-run probe is a test of ours, not of Metal | the sentinel stands in for Studio's handlers; wgpu on Metal installs none | a driver or crash reporter loaded later (Studio's `mem_watch` hooks, a WebView) is not covered by the probe |

What would make phase 0 fail:

| Failure | Shows as |
|---|---|
| Image not built for this `H2_OPT`/tier | the spike says `h2 build --out ...` first |
| Chaining broken (a handler installed after the runtime's, or `SA_RESETHAND`) | exit 197 at a probe, or `sigaction`/`Error::Install` from `hostfault` |
| A second reservation clash (Linux preferred address taken by Studio's allocator) | `Ram::new` falls back; not a failure on macOS |
| Footprint over the watchdog limit | exit 86 |
| Digest differs from `h2 sim run` | process-global state that differs from a fresh `h2` process: environment (`H2_*` set by Studio's main or the shell), a Studio-installed hook, a different allocation order |
| The sim's threads and wgpu's | a deadlock or a stall in `gpu.frame()`: the report names the longest frame |

### Phase 1: process-global state the sim touches

Counted by `rg -c '^\s*(pub(\([a-z]+\))? )?static (mut )?[A-Z_0-9]+\s*:|thread_local!' crates/<dir>/src --glob '!*test*'`
(items with a declared type; about 1,700 under the sim's crates). The
classes: **reset** is rebuilt by a Stop that restores (cleared when a run
starts or ends); **keep** is a process cache or switch that is the same for
every run; **snapshot** is state that lives in guest RAM or kernel/device
state already, so `state.load` restores it; **gap** is state with neither a
reset nor a snapshot, which a second Play would find dirty.

| Group (crate, count) | Representative statics | What they hold | Class |
|---|---|---|---|
| runtime: `runtime` (37) | `WINDOWS`, `REGIONS`, `READERS`, `PREVIOUS`, `INSTALLED` | guest memory windows, signal-handler state | keep (handler, installed once); windows follow the guest's lifetime |
| runtime: `runtime` (cont.) | `guest_watch::{ARMED,TICK,WATCH}`, `entry_stats`, `slow_pages::{TABLE,ARMED}`, `pruned::HITS`, `trap::{HLE_ON,HLE_CALLS}`, `NEXT_LAYOUT` | counters, watches, the HLE call table | reset (counters, watches); keep (tables) |
| runtime: `kernel` (3) | `level::{LAST,LOADED}` | the loaded level's name | reset on Stop (they drive map reload decisions) |
| runtime: `vfs` (17) | `LIVE` (written files), `write_behind::LIVE`, `MAP_BYTES`, `sim_store::STATE`, `map_override` `GLOBAL`/`NEXT` | open written files, the rewritten-map cache, the sim store's spans, the map override | reset (guards end with the run, `WriteGuard`); keep (rewritten-map cache is content-addressed) |
| runtime: `recomp` (16) | `prune::{REPLACED,DECLARED}`, `fallback::{TABLES,XBE,PRUNED,STATE,UNREAD}`, `render_entries::RETAIL_ENTRIES`, `SHIM_EVENTS`, `shim::UNKNOWN_SWITCH` | the module's registration, fallback interpreter state, shim logs | keep (registration `OnceLock`s, cannot be redone: see risks); reset (`STATE`, `STATS`, logs) |
| runtime: `timeline` (55), `logging` (4), `mem-watch` (27), `background` (13) | `STEPS`, `FRAMES`, `CAPTURE`, `ON`, counters | profiling, logs, memory accounting | keep (Studio already owns the same process-wide) |
| hooking: `hooks` (8), `guest-layout` (9) | `tick::TABLES`, `lib::MADE`, `leaves::POINTS`, `entry::{RENDER_MEMORY,WRITEBACK}` (thread-locals) | the hook plan built once, per-thread scopes | keep (plan); thread-locals die with their thread |
| engine: `engine` (161) | `sim_physics::parity` (19), `render_census` (12), `hs_runtime` (10), `sim_objects::functions::arm` (10), `sim_lightmap` (9), `store_stats` (7), `tick_poses`, `read_census`, `sim_native::plan` | parity and census counters, the script runtime's globals, object-function arms, lightmap bundle, the native plan | reset (counters, `hs_runtime` state, arms); keep (plan, lightmap bundle for the same map) |
| engine: `sim-bridge` (55) | `WATCH`, `LENT`, `GENERATION`, `STRING_IDS`, `WORLD_READS`, `ENTRY_OBJECTS`, `HELD`, `STORE`, `LEDGER` | the bridge between guest memory and typed sim: object table held views, ledgers, the tag store | snapshot (the tables mirror guest RAM; `GENERATION` must advance on load so held views drop); reset (`HELD`, `LENT`, ledgers) |
| engine: `sim-collision` (35), `sim-havok` (13), `sim-core` (8), `sim-world` (5) | `EPOCH`s, `HULLS`, `SOURCES`, `WORLD`, `ACTIVITY`, `SOLVED` | collision worlds and caches keyed by an epoch | reset (the epoch bump is the reset); keep (MOPP/hull sources of a loaded BSP) |
| engine: `sim-objects` (34), `sim-ai` (23) | `REGISTERED` step tables, `MATCH`, `SLOTS`, `TRACE`, `REPORTS`, `UNPORTED`, `READER`, `TAGS`, the `BLOCKS_*` counters | registered per-run step tables and trace, the guest reader, AI tags | keep (registered tables, set once at boot); reset (`MATCH`, `SLOTS`, `TRACE`, counters, `READER`) |
| engine: `sim-players`, `sim-net`, `sim-game`, `sim-effects`, `sim-sound`, `sim-tags` (1 each) | one table or log each | | reset |
| extensions: `game-core` (404) | `setting_defs` (32), `bot_glue::retail_input` (16), `graphics_options`, `voice_settings`, `map_variant`, `hud_kit`, `clankers`, `list_class`, `h1_options`, `native_map` (9), `markers_world` (9), `ui_kit`, `firefight_options`, `pause_change_map`, `lobby_start` (7), `sandbox`, `rules_gate`, `level_boot` (4), `map_copy_direct` | setting definitions (59 `Def`), option rows, lobby and level-boot state, the open native map, bot pad inputs, UI kit data | keep (definitions, `Def`/`Setting`/`OptionRow` tables: 80 of them, immutable); reset (`lobby_start`, `level_boot`, `pause_change_map`, `map_select`, `markers_world`, `retail_input`); gap (`native_map`: the open map is a process cache, wanted to be the one Studio holds; see below) |
| extensions: `game-render` (99), `game-vr` (110) | render hooks' state, VR rig | the guest-D3D side | keep and unused in a sim with no render; `game-vr` is off |
| extensions: `game-rules` (42), `game-superbounce` (64), `game-forge` (40), `game-theater` (6), `agent` (17) | `STATE`, `MACHINE`, `OUTBOX`, `RECORDED`, `PLAYED`, `REPORT`, `HANDLE`, `LOADED`, `RESOLVER`; superbounce drill tables; the agent's `SET`, `CONSUMERS`, `TABLE`, `REQUESTS` | the rules machine and its outbox, recordings, the loaded script, forge sandbox, agent request counters | reset (rules machine, outbox, recordings, report); keep (resolver, handles); the agent's tables are keep (Studio has its own agent socket; `H2_AGENT` is removed in the spike) |
| live: `bots` (38), `live-hle` (25), `live-telemetry` (6), `live-net` (1) | `CONTEXT`, `SEATS`, `SOLO`, `DRILL`, `TRAIN`, `BOARD`, `CURRENT` (map data), `SHOTS`, `TABLE`, `VERIFIED`, `GENERATION`; `live-hle` host sockets | per-match bot context, nav map data, the loopback network | reset (context, seats, drill, shots, generation); keep (`MapData` of the same map); the loopback port block is reserved per run (`hosted::Network::reserve`) and must be released on Stop |
| platform: `gfx` (42), `input` (16), `audio` (7), `dsound` (2), `bink-hle` (4), `frame-types` (7) | gfx instance, device caches; input devices; the null audio sink | Studio's renderer and devices in the same crate | keep: shared with Studio (`gfx` instance is already a `OnceLock` shared in `GfxContext::headless`); the sim uses none of them |
| engine: `native-render` (264), `render-bridge` (201) | pipeline and texture caches, scene state | the renderer | out of the sim; Studio's `level-frame` owns them (`render_glue` is not built for a sim run: `host_graphics` is false) |

Reading of the table:

- **The shape that matters.** The typed statics split by type, not by a
  full audit: 87 plain atomics and 41 `AtomicBool` under `engine` and
  `game-core` (counters and switches), about 85 immutable definitions
  (`Def` 59, `Setting`, `OptionRow`, `Arm`), and the `Mutex`/`RwLock`
  holders, which are the run state. The classes above are by group, from the
  names and types; no group was read line by line. There is no single "end
  of run": the clears are spread over the end of `run_configured` and each
  feature's drop. Stop-as-restore needs one registry of resets (phase 2), or
  the restore must be the whole of `state.load` plus a `GENERATION` bump.
- **Process caches Studio shares.** `game-core::native_map` (the open map),
  `vfs::map_override` (the document's map, `EditorMount`), `sim-bridge::STORE`
  (the tag store) and the lightmap bundle are the same data Studio's document
  holds. In one process they must be the one copy (phase 2 row 7), not a
  reload on Play.
- **Not a state, a count.** `run_configured` ends by dropping its guards in
  order (`WriteGuard`, `EditorMount`); a run that stops with a fault skips
  none of them, but a hard exit by the watchdog skips all of them.

## 2026-12-07: owner decision, Play keeps the game warm (1c)

Commit: `lane/play-warm`, read statically and `cargo check`ed; no test or
game was run. Design page: [game-view.md](../game-view.md), "Play and the
warm game".

The owner chose, for the way things stand now (a child game embedded in the
World, not the single-process target above): the map view is Studio's own
render; Play boots the game into the open level at the editor camera and
shows its picture where the preview was; Stop returns the preview at once and
leaves the game loaded and paused; the next Play unpauses it.

| Choice | Why |
|---|---|
| 1c, warm after the first Play | a boot costs seconds to minutes; Stop and Play then switch at once, and the edits made between are the existing link's work (`Play::playtest`) |
| Nothing starts a game for the map view | the **Live view (starts a game)** toggle, `App::world_live_wanted`, `world_live_restart`, `Request::StartPreview` and `Bridge.auto_live` are removed |
| Stop is not `game.stop` | `Request::Stop` keeps the game; `Request::EndGame` (`game.stop`, Restart game, the update restart) ends it |
| "Not rendering" is the ring | the picture ring is read only while the picture is shown, and the game stops reading frames back a second after the newest went unread; no new game method |
| Memory pressure | macOS `kern.memorystatus_vm_pressure_level` of 2 or more, polled every 10 s while warm; no other platform reads it yet |

Open: the spawn default (`spawn` auto) still resumes a saved place on a later
launch of the same level; Play now puts the player at the camera unless a
spawn was chosen. The held start (`hold_next`, `--editor-hold`) stays as a
test and launch option; nothing sets it on its own.
