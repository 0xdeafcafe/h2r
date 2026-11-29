# Native renderer: the map load

Status: Built. Sub-page of [native-renderer.md](native-renderer.md). First-person models and decorator materials still load at first draw.
Code: `crates/rewrites/render-bridge/src/map_load.rs` (`finish`, `Set`, `not_resident`). Tests: `map_load::tests`, `native_objects_glue::tests::the_map_load_waits_for_the_object_models`, `native_world_glue::tests::the_map_load_waits_for_the_whole_world`.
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
  map_load::finish_activation     on the guest thread
    poll every Set                each poll starts its load, publishes what finished
    campaign loading overlay      while sets are pending, up to 30 frames per second
    until none is Loading         180 s (map_load::LIMIT), then "map load: <sets> still loading"
    timeline::frame()             what published is resident from the first game frame
first game tick, first game view
```

`native_map_work`'s `native_map_reset` listener runs `finish_activation` after the
reset. For a campaign, the active options supply the scenario path.
The loading art animates with elapsed time
and the fraction of sets ready or idle. The renderer seals each overlay at a
host present, with the guest clock stopped.

A BSP switch or a revert
(`BSP_SWITCH`, `GAME_STATE_REVERT`) reloads the BSP through `finish`,
keeping the current game image. Each poll takes the guest's memory for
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
  ([native-renderer.md](native-renderer.md#waits)).
- Still made at draw time, and held rather than named: pipelines
  compiling, the sky's rest pose (made at the view setup after the sky
  model changes, `0x0003ea60`, and retail draws no sky that frame either),
  decorator materials (uploaded as their sets first draw) and first-person
  models (loaded as the player first holds each).

## Not verified

- Campaign wordmark animation during the native residency wait in a window
  and load duration on a cold map.

## Related

[native-renderer.md](native-renderer.md), "Map resource lifetime";
[retire-d3d-r5.md](retire-d3d-r5.md), "The sky from the plan".
