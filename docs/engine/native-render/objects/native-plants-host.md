# Plants with no guest

Status: Built, not verified on a device ([below](#not-verified)).
Code: `crates/extensions/level-objects/src/plants.rs` (`HostPlants`, `PlantConstants`), `crates/formats/tags/src/decorators.rs` (`PlantGrid::drawn`, `baked`), `crates/formats/tags/src/decorators/look.rs` (`read_look_at`), `crates/apps/level-view/src/plants.rs` (the layer), `crates/apps/level-view/src/state.rs` (`Shared::plants`), `crates/apps/studio/src/play/level_view/plants.rs` (`Laid`). Tests: `level_objects::plants::tests`, `tags::decorators::tests`, `level_view::state::tests::a_levels_plants_come_a_set_at_a_time`, `studio::play::level_view::plants::tests`.
Switch: none.

A host with no game draws a level's decorators from the map file: those its
structures ship with, and those a person is laying, which no build has put in
a structure. A laid plant goes through the same quads, light and variant as
the build gives it, so it looks the same before and after.

```text
 sbsp +0x234 ── PlantGrid::drawn ───────────────┐
                   │ light of the nearest plant  ├─> rows, quads ─┐
 plants given ─ tags::decorators::baked ────────┘                │
                                                                  v
 DECR shaders ── native_render::decorators_load ─> passes ─> PlantPass ─> frame
```

## How it works

| Class kind | Drawn from | Vertex classification | Layers | Slot |
|---|---|---|---|---|
| 0, model | The set's mesh, five registers an instance | 1 | 3 | `Slot::Opaque` |
| 1, decal | A baked quad, stream type `0x35` | 0 | 3, 15 | `Slot::Transparents` |
| 4, standing | A baked quad that turns to the camera, `0x37` | 8 | 3, 15 | `Slot::Transparents` |

1. `HostPlants::load` reads the scenario's decorator palette, each set, and
   every pass its shaders draw with. It reads each structure's groups and
   puts them on the device.
2. `set_plants` takes the laid plants, a list for each set. Only a list that
   changed is baked again.
3. `set_built` takes the plants the level may have been built with. Its own
   are put on the device again without those.
4. `stages` gives a frame's stages for one camera. Groups out of view are left
   out, and quads that blend draw from the furthest group to the nearest.

A decal has a polygon offset of -1 unit, and a slope of the executable's value
at `0x0045dc20`, negated. `PlantConstants::read` takes that and the instance's
constants from the executable's image. The angle step has no value in the
file: it is read at `0x0043f17c`, where start-up copies it from.

## From Studio

```text
 document's plants ─┐
 stroke in hand ────┼─ level.plants {serial, sets: [{tag, held, built, file}]} ─> Wanted.plants
 as it opened ──────┘          only the sets that changed                         Wanted.built
                                              Status.plants <─ HostPlants::drawn
```

- `held` marks the stroke in hand. It is a list beside the set's laid plants,
  so a drag sends its own plants and not the set's whole list.
- `built` marks the document's plants as it opened. A map built with that
  document has them of its own, which are not drawn: the laid list has them,
  or they were taken off.
- A file is 36 bytes a plant (`wire::PLANT_BYTES`). A set with no file has no
  plants any more.
- When a stroke ends, its plants and the laid list go in one call, so no plant
  is seen twice or missing.
- Studio puts no dot on a plant of a set in `Status.plants`. The eraser still
  marks in red what it takes.

## Rules and limits

- No plant fades. The game fades one out within 8, 16 or 24 units by its
  detail level; an editor's camera is further than that.
- Every plant draws at the first detail level.
- A set the open level does not have is a gap (`HostPlants::gaps`), and its
  plants keep their dots. A set brought from another map is one until the
  level is built with it.
- A plant with none of the level's near it is lit by middle grey.
- A pass still compiling is left out of the frame. `is_compiling` says that a
  later frame draws more, for a minute after the last change.

## Not verified

- Nothing here has drawn on a device.
- Whether the slope and the order of blended quads look as the game's do.

## Related

[native-decorators.md](native-decorators.md) (the game's own draw),
[decorator-cache.md](../../../formats/tags/decorator-cache.md) (the block and
its quads), [native-objects-host.md](native-objects-host.md) (placed objects
with no guest), [editor-scenario.md](../../../apps/studio/editor-scenario.md#plants)
(the brush).
