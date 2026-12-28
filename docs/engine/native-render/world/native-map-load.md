# Native renderer: the map load

Status: Built. Sub-page of [native-renderer.md](../native-renderer.md). First-person models and decorator materials still load at first draw.
Code: `crates/engine/render-bridge/src/map_load.rs` (`finish`, `Set`, `not_resident`), `crates/engine/render-bridge/src/load_progress.rs`. Tests: `map_load::tests`, `load_progress::tests`, `native_objects_glue::tests::the_map_load_waits_for_the_object_models`, `native_world_glue::tests::the_map_load_waits_for_the_whole_world`.
Switch: none.

Retail has every resource of a map resident before the first game frame:
activation (`GAME_ACTIVATE`, `0x0018f000`) reads the cache file in with
the loading screen up. The native stages load their sets from the map
file on workers, so the map load waits for them too. The rule: no game
tick and no game view runs before every set with work for the map is in.

## How it works

```text
GAME_ACTIVATE returns (map and first BSP in)
  native_map_work::reset          new generation, old sets retired
  map_load::finish                on the guest's thread, loading screen's last frame up
    poll every Set                each poll starts its load, publishes what finished
    until none is Loading         180 s (map_load::LIMIT), then "map load: <sets> still loading"
    timeline::frame()             what published is resident from the first game frame
first game tick, first game view
```

`native_map_work`'s `native_map_reset` listener runs `finish` after the
reset. A BSP switch or a revert (`BSP_SWITCH`, `GAME_STATE_REVERT`) to
another BSP reloads it (`native_map_work::reload_bsp`, once) and runs
`finish` again. The BSP is identified by the map load's generation, the
tag data's address (`0x4e0348`) and the signed index at `[GAME_GLOBALS] + 2`.

The loader and draw stages share `native_map_work::active_bsp_index`.
A different index requires a load even when the structure reuses the same
address. A revert to the loaded BSP keeps its world and pipelines.
Each poll takes the guest's memory for
that poll only, so other threads read it in between.

| Set (`map_load::Set`) | Resident when | Idle when |
|---|---|---|
| `world` (`native_world_glue::Glue`) | the active BSP's world is current and its worker has published every stage it had: fog, water, ocean, layers, decorator looks, the world's lights (`MapState::loaded`) | the native world is off, or no BSP load started |
| `objects` (`native_objects_glue::Glue`): object and sky models | the loader published | the map has no object or sky model (the stage stands down) |
| `lights` (`native_lights_glue::Glue`): the model light parts | `models::Loader::get` has them | the map's name does not read |
| `post` (`native_post_glue::Glue`): the screen effects | `EffectsSlot` has them | the map's name does not read |

## Rules and limits

- A loader that fails, or ends with nothing to publish, stops the load
  by name.
- After `finish`, a stage that finds its set not resident in a game view
  draws nothing and logs the gap once by name (`map_load::not_resident`:
  `one_frame: <stage>: <set> not resident after the map load`).
- A load `finish` did not wait on (a snapshot restore's reset, a live
  edit's BSP reload) holds the frame back instead
  ([native-renderer.md](../native-renderer.md#waits)).
- Still made at draw time, and held rather than named: pipelines
  compiling, the sky's rest pose (made at the view setup after the sky
  model changes, `0x0003ea60`, and retail draws no sky that frame either),
  decorator materials (uploaded as their sets first draw) and first-person
  models (loaded as the player first holds each).

## Progress off the guest thread

A map load runs inside one guest frame. Nothing presents between the
activation and the first game frame, and the agent's game-thread methods
wait until it ends. The aim is a guest thread that does only guest and sim
work, with the rest of the load on workers, a loading screen that keeps
drawing and moving, and an agent that keeps answering.

### Where the time goes

| Step | Thread | Work | Presents |
|---|---|---|---|
| Copy | guest, kernel job worker | the cache-slot copy machine, boosted up to 60 ms of steps per loading frame (`map_copy::FRAME_LIMIT`) | each loading frame |
| `GAME_ACTIVATE` | guest | the scenario and its tags through the guest's file reads (synchronous host reads: `read_bytes`, `file_io_us`), the guest's fix-ups and table builds, then the `on_start` listeners | no |
| `map_load::finish` | guest waits, polling every 2 ms | the sets load on workers: `native-world load`, `native-objects load`, `native-post load` and the lights' loader (decode, upload, programs) | no |
| First game frames | render thread | pipelines still compiling, held and drawn when ready | yes |

The guest's own scenario load is sim data and stays on the guest thread.
The load's host-side bulk work already runs on workers. The guest thread
only waits for it, and nothing presents while it waits. `load.timeline`'s
`stall` segment splits that frame by phase and by counter (`read_bytes`,
`uploads`, `pipelines`): see
[agent-api-host.md](../../../extensions/agent/agent-api-host.md#load-timeline).

### The progress value

`render_bridge::load_progress` holds the load's progress in Rust, readable
from any thread. The guest thread writes it at points it already passes.
Readers call `snapshot()`.

```text
copy (guest share)    activation        native sets           done
0 ........... 0.5 | 0.5 ...... 0.7 | 0.7 ......... 1.0 |   1.0
loading::draw_art   GAME_ACTIVATE      map_load::wait_for    map_load::finish
```

- **Copy.** Each loading-screen draw records the share it draws with
  (`loading_share::progress`). The value never falls within a load.
- **Activation.** `native_map_work` records the start and end of
  `GAME_ACTIVATE`. The start fills the copy part, because a map that is
  already in its slot has nothing to copy.
- **Sets.** Each poll records how many of the sets with work are resident.
  `finish` ends the load at 1.
- **Display only.** Nothing writes it to guest memory and no sim input
  comes from it, so how long a load takes cannot change the game.

`load.progress` answers it on the connection's own thread
([agent-api-host.md](../../../extensions/agent/agent-api-host.md#load-progress)).

### Threads

```text
guest thread   copy steps | GAME_ACTIVATE (guest) | finish: poll, sleep ... | ticks
workers                     world, objects, lights, post: read, decode, upload
load-screen    host loading frames every 16 ms once no guest frame for 100 ms
render thread  draws what the mailbox holds ........................... | game frames
agent conns    connection reads (load.progress, host.*) answered throughout
```

### The host-drawn loading screen

```text
guest draw     draw_art keeps Kept (art, tint, rect, timers, clock, share)
guest sealed   no frame for 100 ms, load_progress not idle
load-screen    every 16 ms: Replay::frame -> screen::draw -> Frame -> mailbox
guest sealed   the next sealed frame replaces it; the loop sees it and rests
```

1. `loading::draw_art` keeps a `loading::host::Kept` for each draw, none of
   it in guest memory: the five bitmaps' sizes, the tint, the view
   rectangle, `Timers`, the widget's offset, the fade, the screen's start
   and the game clock, the share it drew with, the host clock, and the
   step between its last two draws. `loading::finish` forgets it.
2. `game::hud_overlay::place_menu` hands the assets it resolved for a
   loading pass (the one that samples the back buffer's hold) to
   `game::loading_host`, which keeps them.
3. `game::loading_host` runs on a thread of its own (`load-screen`, not in
   runs that capture presents in order: headless, `--unpaced`,
   `H2_BOOT_STOP_AT_PRESENT`, film export; `install_game`'s `loading_screen`). Once `load_progress` is
   not idle, a guest frame has not sealed for `QUIET` (100 ms) and a
   `Kept` exists, `Replay` plans the screen again: the host clock takes the
   place of the game clock, the share is `max(guest share, load_progress
   fraction)`, `Timers::fade_in` takes one step per guest frame length
   passed (the guest's own step, measured between its last two draws),
   the sweep starts when the fade does, and `row_phase`, `Frame::new` and
   `screen::draw` build the overlay (not the first frame).
   The browser has no such thread: `PageDraw::between` asks the same
   `loading_host::Host` between two steps
   ([web-runtime.md](../../../apps/web-runtime/web-runtime.md#the-frame)).
4. The overlay goes out as a frame of its own scene with no view, cut from
   the guest's (nothing blends toward it), whose one op is the same
   `OverlayPass` the guest's loading draw places, in the rasterizer's
   pixels. It is published to the frame owner's mailbox. The next sealed
   guest frame replaces it, and the loop rests.

The loop never writes guest memory (`write_draw_state` stays with the
guest's draw), so the guest's next loading frame finds the state its last
one left. Its own fade state is the guest's from before the stall, so
when the guest draws again the bar can step back to it from where the
host's had moved. A pass whose bitmap images are not decoded in the kept
assets is skipped with a named gap.

### The agent during a load

`session.status` is answered on the connection's thread while a load is
running (`load_progress` not idle), whatever that connection has queued,
from the state last published at a boundary (`at` is that boundary's, with
`phase` `loading`) and the load's stage as `load`. Methods registered with
`Agent::refuse_while_loading` (those that need the loaded level) are
refused at once with `LOADING`. Other core methods (`session.*` reads of
the game, `load.timeline`) run on the game thread and wait until the load
ends. Connection reads (`load.progress`, `host.*`) do not wait
([agent-api-session.md](../../../extensions/agent/agent-api-session.md#during-a-map-load)).

## Not verified

- The host-drawn loading screen on a live game: that its frames present
  during `GAME_ACTIVATE` and `finish`, that the bar advances, and how the
  hand back to the guest's frames looks.
- The load's length on a cold map.
- `load.progress` advancing through a load on a live game.

## Related

[native-renderer.md](../native-renderer.md), "Map resource lifetime";
[retire-d3d-r5.md](../../../graphics/retire-d3d-r5.md), "The sky from the plan".
