# Native renderer: the map load

Status: Built. Sub-page of [native-renderer.md](../native-renderer.md). First-person models and decorator materials still load at first draw.
Code: `crates/rewrites/render-bridge/src/map_load.rs` (`finish`, `Set`, `not_resident`), `crates/rewrites/render-bridge/src/load_progress.rs`. Tests: `map_load::tests`, `load_progress::tests`, `native_objects_glue::tests::the_map_load_waits_for_the_object_models`, `native_world_glue::tests::the_map_load_waits_for_the_whole_world`.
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
reset. A BSP switch or a revert (`BSP_SWITCH`, `GAME_STATE_REVERT`)
reloads the BSP and runs it again. Each poll takes the guest's memory for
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
render thread  loading frames ........................................ | game frames
agent conns    connection reads (load.progress, host.*) answered throughout
```

Loading frames drawn by the render thread while the guest frame runs are
not built yet. Until they are, the window keeps the last loading frame up.
The design:

1. `loading::draw_art` keeps everything its plan needs, none of it in
   guest memory: the bitmaps, the tint, the rectangle, `Timers`, the
   screen's start time and clock, the offset, and the menu assets that
   `hud_overlay::place_menu` resolved for the draw.
2. Once no guest frame has sealed for a display interval and
   `load_progress` is not idle, a host loop plans the screen again
   (`Timers::fade_in`, `row_phase`, `loading::Frame::new`,
   `loading::screen::draw`). The host clock takes the place of the game
   clock, and the share is `max(guest share, snapshot().fraction)`. The
   loop publishes a frame that holds only the overlay pass to the frame
   owner's mailbox.
3. The next sealed guest frame replaces it and the loop stops.

The loop never writes guest memory (`write_draw_state` stays with the
guest's draw), so the guest's next loading frame finds the state its last
one left.

The agent's core methods (`session.*`, `load.timeline`) run on the game
thread and wait until the frame ends. Connection reads do not wait.

## Not verified

- The loading screen's last frame staying up in a window while `finish`
  waits, and the load's length on a cold map.
- `load.progress` advancing through a load on a live game.

## Related

[native-renderer.md](../native-renderer.md), "Map resource lifetime";
[retire-d3d-r5.md](../../../graphics/retire-d3d-r5.md), "The sky from the plan".
