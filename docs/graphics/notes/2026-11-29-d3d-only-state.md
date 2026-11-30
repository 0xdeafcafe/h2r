# State only the D3D path wrote

Supports [d3d-entries.md](../../rewrites/render-bridge/guest-entries.md) and
[render-loop.md](../../rewrites/engine/render-loop.md), "One frame". Follows
[2026-11-28-d3d-live-callers.md](2026-11-28-d3d-live-callers.md).

## 2026-11-29: static sweep at 26ceb3a1a

**Question.** Which guest globals, device fields and Rust clocks did only
the deleted D3D path (the D3D code range `0x3f5000..0x402000`, the
`crates/platform/d3d` crate, or the guest orchestrators Rust replaced)
write, while code that still runs reads them?

**Method.** Static, no run, over the lifted image
(`/Volumes/Builds/h2recomp/image/src`, 18 774 functions).

| Step | What |
|---|---|
| accesses | every `H2_LD`/`H2_ST`/`H2_SPAN_*`/`H2_LDR`/`H2_STR` whose address is a data literal (`0x402000..0x600000`) or a temp built from one, per function and pc (an indexed access counts at its base) |
| stops | `implement`/`implement_async` points, `register_override`, `replaces_guest_at`, the cut table; the D3D code range (every entry is overridden) |
| live | reach from `game_main` `0x12190` and every guest call Rust names (`*CALLS` lists, `calls_guest*`, `GuestCall::new`, `call_guest*`), over calls, tail jumps, taken addresses and the data tables they point into |
| gone writer | D3D code, implemented, or every caller gone; a function nothing names, or one in a data table, counts as running |
| candidate | a global with at least one writer, every writer gone, at least one live reader |
| device fields | each live function that loads `[0x407488]`, then the offsets it reads or writes through that register |

**Reproduce.** Scripts in the coordinator's keep folder, `sweep/`:
`python3 access.py <image src> access.json`, then
`D3DDATA=1 CALLEES=12c000-12e400 python3 orphans.py <checkout> access.json <default.xbe> orphans.json`
(writes `orphans.json` and `orphans-strict.json`), then
`python3 devfields.py <image src> <fn>...` for the device readers.

**Over-count.** `before` hooks that return (`native_ui_enter` on the
fade, `HUD_QUAD_SETUP`, `HUD_SENSOR_DRAW`, the UI backdrop sites) pass
through, and a Rust guest call counts as made though the Rust that makes
it may have no caller (`engine::render::light_gather`'s object shadows and
first-person passes). **Under-count.** Writes through a pointer held in a
register across blocks (record fields, cache entries), `rep stos`/`movs`,
and readers reached only through a vtable Rust fills.

### Result

| Class | Count | Open at the sweep | After the fixes (`1c04251e1`, `b58188a8a`) |
|---|---|---|---|
| A. D3D device object `[0x407488]`, never made (0) | 25 live readers | 15 (10 behind the cache-wait skips and the Rust cache flushes) | 0: none has a running caller ([fixes](#2026-11-29-the-fixes)) |
| B. View and frame globals the replaced orchestrators wrote | 46 candidates | 4 unwritten groups, none a crash on a path traced to a running frame | 0: no group has a running reader; no store ported |
| C. Per-frame guest calls only the D3D-era frame made | 25 cache functions with a gone caller | 0: `display::begin_frame` makes the view begin's calls | 0 |
| D. Rust state only the deleted crate advanced | 7 checked | 0 to tick; 2 profiling hooks with no caller | 0: both hooks deleted |

409 more globals have every writer outside the live set but a writer that
is not proven gone (no direct caller): a pointer-called writer, so not
counted.

### A. Device fields read through `[0x407488]`

Writers: `Direct3D_CreateDevice` `0x3f5240` (a gap), `0x12420`/`0x141c0`
(Rust, `rasterizer`). The pointer stays 0, so each access faults on page
0 at its offset (`GuestFault` read or write at `0x0`..`0x934`).

| Field | Live readers | Use | Reached from | State |
|---|---|---|---|---|
| `+0x934` (push-buffer fence) | `0x6a8a0` `0x80e10` `0x862e0` `0x1241b0` `0x12d400` `0x156090` `0x1995a0` `0x199740` | cache allocation's kick, peek, yield | main loop, loading, movie | covered: `points::cache_wait::WAITS` skips each peek |
| `+0x934` | `0x12d0a0` `0x12e0c0` | cache flush | main loop | covered: Rust (`engine::native_cache_flush`) |
| `+0x0`, `+0x4`, `+0x8` (put, threshold), with `[0x408648]` (push size, also unwritten) | `0x15ec0` `0x18d70` `0x32ce0` `0x34420` `0x254490` `0x2548f0` `0x254b95` | inline `MakeRequestedSpace` | gels (`0x16610`), shader draw `0x16b90`, creature shadow, screen fan, HUD sensor and UI backdrop | fixed: `0x18d70` by the HUD quad cut (H); `0x254490` `0x2548f0` `0x254b95` behind the sensor hook (S); `0x15ec0` `0x32ce0` `0x34420` test oracle only (O) |
| `+0x790` (PSTextureModes cache) | `0x17b60` `0x1a170` | shader draw state | `0x16b90` under `SHADER_DRAW_BEGIN` `0x1bbf0` | fixed: H |
| `+0x924`, `+0x928`, `+0x92c` (pixel-shader combiner) | `0x15180` `0x1b050` `0x20f30` `0x32ac0` | inline `SetPixelShader` prologue (store, then jump to the gap) | UI fade `0x40890`, shader draw, flare, creature shadow setup | fixed: `0x15180` behind the fade hook (F) and S; `0x1b050` H; `0x20f30` `0x32ac0` O |
| pointer passed on | `0x18ee0` `0x222d0` | state block, render-state list | `0x16b90`, creature shadow | fixed: `0x18ee0` H; `0x222d0` F, S and O |

The device's `+0x2478` swap count, which the old `count_swap` wrote: no
game function reads it.

### B. Globals whose every writer is gone

39 of the 46 are written by the Rust that replaced their writer:
`rasterizer` (`0x5093b0`, `0x485aca`, `0x485ae4..ec`, `0x509354..7c`,
`0x4b72c0`, `0x51f408`), `display::begin_words` (`0x485898..0x4858ac`,
`0x485adc`, `0x485ae0`), `view_records::split_globals` (`0x4670e4`,
`0x4ba01c..0x4ba028`), `one_frame` upkeep, environment and game
(`0x4ba048`, `0x4ba04c`, `0x4ba050`, `0x4b9ed4..0x4b9eec`, `0x4858b8`,
`0x5234c4`), `view_scene` (`0x485b28`, `0x509440`), `native_post`
(`0x4c19b0..bc`), `native_hud` (`0x4e6980..8c`, `0x4e69c0`), and the
render state `device_state` keeps (`0x4076c4`). The rest:

| Global | Writer (gone) | Live readers | Effect | Fix class | Fix |
|---|---|---|---|---|---|
| `0x407488` device | `0x3f5240`, `0x12420`, `0x141c0` | 25, table A | page-0 fault | A: replace the caller | table A |
| `0x5093b4`, `0x5093b8` view cull, `0x901`/`0x900` | view setup `0x132d0` (`0x13320`, Rust `view_setup`) | `0x496f0` (layer 11's receiver blend begin) | `SetRenderState_CullMode(0)`: slot 147 stores `D3DCULL_NONE`; no fault | B: port the store with its reader, or cut the reader | no running reader: `0x496f0` is called by `0x32350` and the layer begin `0x44370`, both reached only from the light-gather oracles (O) |
| `0x4b5130`, `0x4b5134` (a target's two dimensions **S**) | `0x494b0`, only from additional shadow casters `0x30ed0` | `0x19530` (layer target select, from `0x18a90` under `0x16b90`) | the case returns 0, 0; a zero-size target downstream | B | reader cut: H |
| `0x4850c4..0x4850cc` scene-pass arguments | scene begin `0x13450` (`0x1346f`..`0x1349b`, cut) | `0x209b0` flare register gate, `0x13630`, `0x13870` | read as 0: the flare gate passes, as for a game view **S** | none while only game views run; B if a texture camera lands | no running reader: `0x209b0` only through `0x32350` (O); `0x13630`, `0x13870` have no running caller |
| `0x485a75`, `0x485a76` fog bytes | `0x41cc0` (live) and side-view passes `0x2bcd0` (gone) | `0x19530`, `0x44370`, `0x44550`, `native_world::scene_build` | 0 outside the side view, as retail | none | none |
| `0x408648` push size | `0x12560` (Rust `rasterizer` drops it) | table A, push rows | part of class A | A | no running reader: the push rows of table A |

### C. Per-frame guest calls the D3D-era frame made

The view begin `0x12a50` (`RENDER_VIEW_BEGIN`) made the cache upkeep
calls `0x206a0`, `0x12dd80`, `0x12c600` and the target retirement
`0x1de50`. Its guest callers are the replaced orchestrators; Rust's
`display::view_begin` and `one_frame::upkeep` (`display::begin_frame`)
make the calls, so the geometry cache ages and the texture cache pumps
each frame. The only cache functions with no running caller are below
the view begin (`0x12dd80` > `0x12dc10` > `0x12dba0`) or below the Rust
flushes (`0x12ddd0`, `0x12e150`).

### D. Rust state the deleted crate advanced

| State | Advanced by (deleted) | Now | Effect |
|---|---|---|---|
| `timeline::frames()` | `Device::count_swap` | `frame_wait::swapped` (`frame_wait.rs`), for every Swap: the answer, `scene_step::seal`, `render_frame::loop_present` | fixed (`de1b6337d`, `20e397f9f`) |
| `presents::PRESENTS`, `ON_SWAP`, `phase::frame_end` | the swap callback | `frame_wait::swapped` | fine |
| `phase::forward_frame` / `WorkerFrame` | `ThreadedBackend` (`threaded.rs`) | no caller | deleted with the worker join (`b58188a8a`) |
| `timeline::native::mark_render_thread` | `ThreadedBackend` worker | no caller; nothing records `Metric::PrepareNs` either | deleted with `render_prepare_ns` (`b58188a8a`) |
| device `+0x2478` swap count | `count_swap` | not written | no guest reader (table A) |

No Rust clock or counter needs a tick. The two profiling hooks are dead
code to delete with their metrics, not state to advance.

### Fix plans

**A. Device fields.** There is no device to answer them, and none is made
(no fake device block, no field stubs). Each open reader is a draw helper:
the push-buffer reservation, the pixel-shader prologue, the shader draw's
state. Every one sits under a caller that already reaches a gap entry in
[2026-11-28-d3d-live-callers.md](2026-11-28-d3d-live-callers.md), so the
fix is the same as for those gaps: the caller's draw becomes a native
stage or a cut (`render_bridge::cut`, an `implement` with `replaces_guest`),
and the helper drops out of the lift. Order by reach: the shader draw
`0x1bbf0` > `0x16b90` (HUD widgets and gels, behind `HUD_QUAD_SETUP` now),
the UI backdrop `0x254490`/`0x2548f0`, then the creature shadows
`0x32ac0`/`0x32ce0`. A crash names its pc on page 0; the reader in this
table gives the caller to replace.

**B. Orphaned view globals.** A global the replaced orchestrator wrote is
written by the Rust that replaced it when game code still reads it, as the
`rasterizer`, `display` and `one_frame` modules do; the store goes in that
module, cited by the guest pc. Before porting a store, confirm its reader
runs: the two open rows (`0x5093b4` from `0x496f0`, `0x4b5130` from
`0x19530`) are reached only through the layer draw setup and the engine's
light-gather Rust, which nothing in the native frame calls. If the reader
is dead, delete it from the reach (cut its caller); otherwise port the
store. No default value is written in their place.

**C and D.** Nothing open. A new Rust replacement of a guest frame or view
function lists the per-frame calls its body made and makes them, as
`display::view_begin` does.

## 2026-11-29: the fixes

**Method.** The same reach (`orphans.py`'s, with the data tables), run on
the branch at `1c04251e1` with two corrections: a file is cut at its
`#[cfg(test)] mod`, not its first `#[cfg(test)]` (which counted
`UI_MODAL_BLUR`'s `implement` out and made the dialog blur's
`0x20f30`/`0x34420` look live), and the light-gather oracles' guest calls
are not roots. The hooks that always return count as stops.

| Key | Fix | Rows |
|---|---|---|
| H | `HUD_QUAD_SETUP` (`0x22a7b3`) never continues: a quad is drawn from its Rust material or panics by name (`native_hud::setup_quad`, `hud: a shader quad ...`); the guest draw after it (`HUD_QUAD_READY`, `walk_quad`) is deleted. The site is the running frame's only way into `0x1bbf0` > `0x16b90` (every HUD caller of `0x22a664`: indicators `0x200462`, navpoint labels `0x24da7d`, the black overlay's respawn text `0x159880` > `0x161420`) | `0x17b60` `0x18d70` `0x18ee0` `0x1a170` `0x1b050`; B `0x19530` |
| S | `HUD_SENSOR_DRAW` (`0x1a2823`) always returns; its comment names the backdrop fans it cuts | `0x254490` `0x2548f0` `0x254b95`, and their `0x15180`, `0x222d0` |
| F | the fade `0x40890` always returns at `native_ui_enter`; its comment names the reads it cuts | `0x15180` `0x222d0` |
| O | no running caller: the guest caller `0x335e0` is cut (`object_shadows`), and the Rust that calls `0x32350`, `0x32ac0`, `0x32ce0`, `0x44370` and `0x496f0` is `engine::render::light_gather`'s test oracles (its module doc says so) | `0x15ec0` `0x20f30` `0x32ac0` `0x32ce0` `0x34420` `0x222d0`; B `0x496f0`, `0x209b0` |

**Result.** With H, S and F as stops and no oracle roots, the live readers
of `[0x407488]` are the ten covered `+0x934` rows and `0x15180` through
`0x31c100` > `0x31c940` > `0x31c7d0`, a false edge (`mov esi, 0x15180` in
the Havok solver is a constant, not a call). No live function reads
`[0x408648]`, `0x5093b4..b8`, `0x4b5130..34` or `0x4850c4..cc`.

**Left, then deleted.** Hooks reached only through a body that never
runs: the backdrop fans (`native_hud/backdrop.rs`, inside the sensor), the
fade's fan (`FADE_FAN_READY`), `render_aspect`'s `HUD_QUAD_READY` site and
`h1_cinematics`' `SHADER_DRAW_BEGIN` observer (with its model-reflection
tint, which the native object path has no producer for).
