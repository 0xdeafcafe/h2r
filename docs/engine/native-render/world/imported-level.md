# An imported level's own materials

Status: Partly built. Halo 3's draw, in the game and in Studio with no game. [What is left out](#rules-and-limits) with no game is listed.
Code: `crates/extensions/level-imported/src/` (`looks.rs` `Looks`, `packs.rs` `Structure`, `halo3.rs` `Halo3`, `alone.rs` `Read` and `Drawn`), `crates/extensions/game-render/src/native_world_glue.rs` (the game's load), `crates/apps/level-view/src/imported.rs` (Studio's layers), `crates/extensions/level-objects/src/host/imported.rs` (objects and the sky with no game). Tests: beside each.
Switch: none.

A level converted from Halo 3 keeps its own materials: its structure's shaders are `rmsh` tags, which no Halo 2 pass draws. The conversion writes their light, pictures and water beside the map, in the data folder. This crate finds them and binds them to the world, for the running game and for a process that has no game. One rule holds: what is not drawn, or is drawn with a stand-in, is named.

## How it works

```text
 a BSP's materials ─> Looks ─────────────────────┐
 the scenario's atmospheres ─> SourceFog ────────┼─> Halo3 ─> ProgramSet, and InLevel for the objects
 <data>/lightmaps, <data>/materials ─> Structure ┘

 the game   native_world_glue: with Halo 2's materials of the same BSP, in the game's own passes
 no game    Read::of ─> Drawn::new ─> World, Water, SeenThrough
```

| Step | Does |
|---|---|
| `Looks::take` | reads a material's stored shader as Halo 3's or as Halo 1's. A material that is neither is left to the caller, one that is refused is kept in `Looks::left` with its reason |
| `Structure` | names a BSP by its index and its structure's checksum. The files are found by those, since a cache slot can serve a renamed map |
| `SourceFog::read` | whether the materials take Halo 3's atmosphere or Halo 2's fog ([scenario.md](../../../games/h3/scenario.md)) |
| `Halo3::install` | binds the materials, the light and the pictures to the world's batches (`h3_render::world::install_in`) |
| `InLevel::show` | makes this BSP's light and air what object parts and camera-following materials draw in |

### With no game

`Read::of` reads one BSP on any thread, and answers nothing for one whose materials are all Halo 2's. `Drawn::new` uploads it. Its stages are its solid parts and the debug views (`World`), its own water (`Water`) and its glass, the farthest first (`SeenThrough`).

Studio draws the solid parts before what stands on them. The water goes over the sky and the glass with the other see-through parts, so they are a layer of their own ([level-view.md](../../../apps/studio/level-view.md#an-imported-level)). The water keeps its own settings: no graphics option changes it.

The parts of objects and of the sky model are drawn by the same two game crates, as in the game. An object of Halo 2 in a Halo 3 level is lit by the level's own light (`h3_render`'s `LevelObjectLight`).

### Halo 1

A Halo 1 level's structure is converted to Halo 2 shaders and is drawn by Halo 2's passes. Only its plasma (`spla`) keeps a Halo 1 material, and that is on objects. With no game it is drawn by `level-objects`, without the object's function values.

## Interfaces

| File, under the data folder | Holds | Without it |
|---|---|---|
| `lightmaps/<map>-bsp<N>/` | the baked light | the level draws in plain light |
| `materials/<map>-bsp<N>/textures.h2tp`, its pixels in `tags/raw` | the pictures | each material draws with stand-in pictures |
| `materials/<map>-bsp<N>/water.h2wp` | the water | there is none |

`Drawn::gaps` names each of these that is missing, each material that is not drawn, and each whose pictures the pack lacks. In Studio they are the lines of `game.status` `level_view.gaps` that start with `imported world`.

## Rules and limits

- `h3_render::objects` and `h3_render::camera_atmosphere` hold one level for the process. `InLevel::show` is called for each frame, and `hide` for a level with none.
- A frame's objects are lit by the BSP the eye is in, though more are drawn.

With no game these are left out:

| Left out | What it needs |
|---|---|
| The clustered lights of the Dynamic look | the cluster constants the game builds |
| Water placed by a package joined to the level's own | `game_render::native_water_authored`; the level view draws placed water by its own layer |
| A style chosen for the level's own water | the same join. `level_view.gaps` names the water |
| Mirrors in lakes, and the fog under water | the game's camera stack |

## Not verified

- **S** Any of it in Studio: a run of the steps `61-games-pressed`, feature 2, would show it.
- **S** The game draws a Halo 3 level as it did before this crate was made: a picture of Guardian before and after would.
- **S** No material of the three levels is refused: `an_imported_halo_3_level_leaves_nothing_undrawn` asks, with the discs and an imported data folder.

## Related

[level-world.md](level-world.md), [materials.md](../../../games/h3/materials.md), [lighting.md](../../../games/h3/lighting.md), [water.md](../water.md), [game-import.md](../../../dev/game-import.md).
