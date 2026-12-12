# Halo 1 multiplayer: converting a map

The conversion of one map and the Halo 1 options. Part of [multiplayer.md](multiplayer.md).

## Converting a map (**Built**: `h1_convert::convert`, `h2 h1 convert`)

A multiplayer map is converted once, by `h2 import halo1`, into the tag
store as assets, a scenario and its BSPs, and a level entry
(`<data>/tags/halo1/levels/<stem>.toml`;
[asset-store.md](../asset-store.md), [asset-store-levels.md](../asset-store-levels.md)).
The game builds the map on load for the selected sandbox.
`h1_convert::convert::multiplayer::level_set` builds the level trees directly
from the source scenario and the exported Halo 2 gameplay tags.

| Input | What the level uses |
|---|---|
| Halo 1 scenario | Spawns, flags, starting equipment, objects, light fixtures and skies |
| Halo 1 structure | Collision, geometry, lightmap pages, sound palettes and clusters |
| `h1_objects::base::Base::from_repo` | Shared gameplay templates, global material indices and shader programs |
| `h1_objects::sandbox::Objects::for_store` | Object and collection references by key, including the objects' sounds |

`convert::structure_mopp` builds the MOPP over the final collision, including
placed scenery ([mopp.md](../../../formats/mopp/mopp.md)).
`level::to_loose` writes the level's tags and replaces temporary datums
with keys. The map builder resolves those keys from the selected sandbox
and fills the structure descriptor when it lays out the BSP.
`convert::halo1::prepare_halo1` and `Prepared::pinned_set` serve stand-alone
cache comparison tests. The store import uses neither.

**The multiplayer globals' vehicle list** (`mulg` universal `+0x70`, 8-byte tag references like the weapon list at `+0x68`; `h1_convert::globals::UNIVERSAL_VEHICLES`). V, Coagulation: 11 entries: warthog, ghost, scorpion, wraith, banshee, spectre, none, `h_turret_ap`, none, none, `c_turret_ap`. It is the only place naming every retail vehicle (**S**: a variant's vehicle-option swaps take their vehicle from it by shape; the reader is not traced), and the `mulg` is kept whole, so it keeps every retail vehicle and all each names. In the Halo 1 sandbox each entry whose vehicle the spawns place a Halo 1 vehicle of the same role for names that vehicle (`convert::halo1::halo1_vehicle_for`, `plan_vehicle_list`, written with `globals::set_universal_list` at build, as the weapon list is): the warthog's entry the plain warthog, not the rocket warthog; a role Halo 1 lacks takes the placed vehicle of its netgame type, so the wraith's entry names the scorpion. The others keep the base's and are reported (Blood Gulch: banshee, spectre, both turrets). The wraith goes too: its minigun turret names `ai\generic_turret`, which names `ai\generic`, which names every retail vehicle (V).

**Ambient sound** (`h1_convert::ambience`, `h1sounds::looping`). Halo 1 keeps background sounds and sound environments in the structure (`sbsp +0x1fc`, `0x74` each; `+0x208`, `0x50` each; name and the `lsnd`/`snde` at `+0x20`); Halo 2 in the scenario (`scnr +0x250`, `0x64` each; `+0x258`, `0x48` each).

- The asset stage converts looping sounds and environments. The scenario and BSP name the same stored tags. Halo 1 has no cutoff distance or interpolation speed, so the converted palettes use Halo 2 values.
- Both palettes hold up to 64 entries (`ambience::MAX_PALETTE`). The converter refuses any excess by name. Blood Gulch names `sound\sfx\ambience\multiplayer\bloodgultch` and `mountains`.
- Halo 1's cluster keeps its sound and environment at `+0x04`/`+0x06` (`i16` palette indices, -1 none; clusters at `sbsp +0x134`, `0x68` each); each structure leaf (`+0xe0`, `0x10` each, one per collision leaf) names its cluster at `+0x08` (`h1-convert/tests/h1_clusters.rs`). Halo 2 reads the listener's cluster (its collision leaf's) and that cluster's `+0x72`/`+0x74`, indices into the structure's own palette copies (`sbsp +0xd4`/`+0xdc`, equal to the scenario's on all 160 retail structures; [structure-bsp.md](../../../formats/tags/structure-bsp.md)). `Ambience::index` maps each Halo 1 pair through the written palettes (not written, or past the engine's 64, is -1); `clusters::sound_zones` sets each converted cluster's pair and each collision leaf's cluster; `check_sound_clusters` checks the ranges on every map.
- The map builder constructs the sound gestalt from the sounds reached by the level and its sandbox.

**Object lighting** (`h1_convert::leaf_triangles`). An object is lit by the lightmap texel under it: a ray from its centre hits the collision, and the structure hit (`0x0014ac60`, ported in `engine::sim_lightmap::object::ray`) finds the render triangle in the run of the hit's leaf. Without a triangle every ray fails and the object keeps the default grey lighting.

| Field | Holds | Evidence |
|---|---|---|
| leaf `sbsp +0x2c`, 8 bytes | `i16` cluster, `i16` count, `u32` first entry of `+0x4c` | E `0x0014ac60`; V Coagulation 7,512 leaves, 460 with count 0 |
| `sbsp +0x4c`, 8 bytes | `u16` the triangle's first index, `u16` the triangle in the leaf's cluster's section, `i32` a 3D node (-1 none) | E: matches when the node's plane is the hit's (record `+0x54`, low 15 bits) and the hit is inside the triangle; V Coagulation and Lockout: every node is an ancestor of its leaf, its plane one of the leaf's 2D reference planes |

The converter sends each section triangle down the collision BSP, split by each plane it crosses and to both sides of a plane it lies on (within `ON_PLANE`, 0.001). Each leaf of the triangle's own cluster that it reaches below such a plane gets an entry naming the nearest node, and a triangle on no node's plane gets none (retail writes -1, which the engine never matches).

Tests: `leaf_triangles::tests`, `structure_tests::a_converted_structure_reads_back_through_halo_2s_decoders`, and `tests/real_maps.rs` `every_spawn_stands_in_a_leaf_that_lists_the_ground_under_it` (`$H1_MAP_DIR`).

**The map's name and description are Halo 1's** (`h1_convert::ui`). Halo
1's `ui.map` holds the map select's names (`ui\shell\main_menu\mp_map_list`)
and descriptions (`...\mp_map_select\map_data`), in one list order
(`ui::MP_ORDER`; string 9 is Blood Gulch). The converter sets the
manifest's `name` and `description`, which the map list already shows for
added maps (`boot::new_maps`). From a disc it reads the disc's `ui.map`;
from a `.map` file, a `ui.map` beside it, otherwise the card has no menu text.
The campaign's (`ui::campaign_card`) read the same way. **The picture is
rendered from the level** (`h2 h1 cards`,
[level-cards.md](../level-cards.md)): `preview.png` in the package at
880x828, which the manifest's `image` names once it is there.

## Halo 1 options (**Built**, tests only: `boot::h1_options`, `boot::h1_options_row`)

The per-game choice is the sandbox: `game.sandbox` (`native` default,
`halo1`, `halo2`, `halo3`, `custom`) over five axes (`game.sandbox.hud`,
`.weapons`, `.vehicles`, `.bipeds`, `.gameplay`), with the
campaign's own `game.sandbox.campaign`: rows on the pregame pages (the
campaign's has its Sandbox and Gameplay). The settings, the
build on load and the data table are in
[asset-store.md](../asset-store.md) ("Settings", "The sandbox table").

| Where | What |
|---|---|
| `game_core::h1_options`, `content/ui/screens/h1-options.yaml` | the options screen (`h1-options`, the shared settings dialog, `h1_options::page`): the lobby's Quick Options look, header, the Sandbox, Gameplay, HUD, Weapons, Vehicles and Bipeds rows; left or right changes one, A opens the value picker that explains the choices, B backs out |
| `game_core::h1_options_row` | the Game Setup dialog's "Sandbox..." row (squad settings, screen 23; list ctor `0x2bb4d2`, row text `0x2bb74f`, row chosen `0x2bb801`), under Quick Options, above the "Switch To:" rows; shown for every custom game map. Only custom lobbies have Change Map (action 0), so only they get the row |
| Mission Setup | Sandbox (its own setting, no Custom), Gameplay and AI Characters appear below Review Mission and above the skulls. A opens the value picker. Review Mission shows the choices before Start Level |

The choice is saved to `settings.toml` at once and applies from the
level's next load; `--set game.sandbox=<id>` sets it for one run of
`h2 play` or `serve`.

**Serving the chosen sandbox.** 1.0 opens a new map from its content
package, `T:\$c\<offer>\<map>.map` ([map-pack.md](../../../formats/content/map-pack.md),
"Loading"); the vfs level backend (`vfs::LevelMapBackend`,
`crates/runtime/vfs/src/level_map.rs`) answers that path and
`d:\maps\<map>.map` for a store level, building the image for (level,
sandbox) on open. Over the data partition, `boot::map_slots` reads content
package slots (`t:\$c\<offer>\<map>.map`, `map_slots::slot_file`); the
game's cached copy of a level whose sandbox changed is dropped
(`Backend::map_changed`) and the next load copies the new image.

- Health and the HUD follow the entry of the image the level was served
  from (`game_core::sandbox::record`, `loaded`;
  [health.md](../../h1-runtime/health.md),
  [hud.md](../../h1-runtime/hud.md)). The precision hook
  (`boot::precision`) is the chosen sandbox's.
- The map probe the Live advertisement and telemetry use asks for
  `d:\maps\<map>.map`; a store level has no retail `MapId`, so they send
  none for it. A guest builds its own setting's sandbox: the host's choice
  is not carried to guests (not solved).

**One list entry per level.** `game_core::new_maps` offers one content
entry per multiplayer level of the store (`Report::levels`), named by its game and stem
(`halo1_<stem>`, [asset-store.md](../asset-store.md#map-names)).

## What's left

| Item | State | Where |
|---|---|---|
| Host's sandbox choice | Not carried to guests; each guest builds its own setting's sandbox | `game_core::sandbox` |
| Live and telemetry map probe | Sends no `MapId` for a store level | `d:\maps\<map>.map` probe |
| Ghost/Scorpion view-angle draw, island solve, detached weapons | Live gaps, see [multiplayer-vehicles.md](multiplayer-vehicles.md) | |
