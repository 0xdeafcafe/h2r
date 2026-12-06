# Halo 1 multiplayer: converting a map

The conversion of one map and the Halo 1 options. Part of [multiplayer.md](multiplayer.md).

## Converting a map (**Built**: `h1convert::convert`, `h2 h1 convert`)

A multiplayer map is converted once, by `h2 import halo1`, into the tag
store as assets, a scenario and its BSPs, and a level entry
(`<data>/tags/halo1/levels/<stem>.toml`;
[asset-store.md](../asset-store.md), [asset-store-levels.md](../asset-store-levels.md)).
No map file is written at import: the game builds the map when the level
opens, for the sandbox in force. `h1convert::convert::Prepared::level_set`
is the conversion's entry for a level (its MOPP code from
`convert::structure_mopp`, `mopp::build_structure`,
[mopp.md](../../../formats/mopp/mopp.md)); `convert::halo1::prepare_halo1`
takes the objects' converter
(`h1objects::sandbox::Objects::new`). A level's tags are written **fresh**:
every tag is rebuilt as a tree, and the base's raw resources, sound chunks
and low-detail bitmaps are copied, so nothing depends on the base's file
layout. The scenario is built from its blocks. See
[tag-schema.md](../../../formats/tags/tag-schema.md), "Fresh maps".

**The intermediate pinned set checks no file size** (`convert::apply_intermediate_checks`). `Prepared::level_set` builds a pinned set only to read its tags; the game's map is built later from the store (`level_sandbox::build_file`), and that build checks the tag memory and the cache type's file size (`map::writer::cache_size_limit`: multiplayer `0x0c800000`, slot 3's capacity, [cache-slots.md](../../../runtime/cache-slots.md#native-multiplayer-slot)). The pinned set carries the base's whole file prefix (raw data, BSP regions) beneath the level's, so its size is the base's plus the level's; Sidewinder's, the largest Halo 1 disc multiplayer map, is over retail's `0x5000000` there. Test: `intermediate_checks_tests::an_intermediate_set_skips_the_file_size_and_bsp_space_checks`.

**Pinned maps drop what nothing reaches** (`fresh::prune_pinned`, in `Prepared::assemble`; campaign levels use `fresh::prune_with`, `fresh::Keep`, [campaign.md](../campaign/campaign.md) §9). A pinned map keeps the base's metadata in place and puts built tags after it, so it would hold all of Coagulation's retail tags (546 effects, 708 bitmaps) beside the conversion's: Blood Gulch's Halo 1 sandbox would need 0x634000 of 0x62c000 tag memory (`map::Error::TagMemory` names the groups). The prune:

1. Applies the fresh build's roots and edits to the pinned set: base entries of the scenery, sound scenery, light fixture and crate palettes nulled, and in every object palette (`tags::object::OBJECT_TYPES`) each base entry no placement names (`fresh::null_unplaced`; a placement's `+0` short is its palette index). The scenario's own edits (trigger volumes parked, Halo 1's skies and ambience, light fixtures and decorators emptied) come first, so what they replace goes too.
2. Keeps a base tag in the scenario's tag list (`+0x3d8`) only when something else reaches it. Roots kept whatever references them: `fresh::KEEP_GROUPS` (`matg`, `scnr`, `ugh!`, `unic`, `mulg`, `stem`, `spas`, `vrtx`, `pmov`, `sncl`, `snmx`), `fresh::KEEP_PREFIXES` (`shaders\`, `rasterizer\`: a `stem` names `spas` passes by a word the tree doesn't hold as a reference), the precision collections and the Halo 2 HUDs. No group the engine walks on its own is confirmed in the XBE; the list is a conservative guess a game run tests.
3. Drops every other pinned base tag not reached: its slot stays empty (indices don't move) and its bytes are free for built tags (`TagSet::reuse_free_space`). The raw data stays in the file, unused.

How reach is computed (`fresh::pinned_reach`):

| Case | Rule |
|---|---|
| Tag the schema describes | Walked from its root through its blocks; names every word of the arrays it holds, so stale words no array covers (an emptied block's old elements) keep nothing |
| Array shared between tags | Retail shares identical block data (V, Coagulation: `c_turret_ap`'s model block at `0x804f4164` lies inside the wraith model). The datums in it are kept, and the tag it falls in stays whole as its holder (`fresh::Reach::Holds`, `Pruned::holders`) without being reached; each holder word naming a dropped tag is nulled. A holder's blocks in a third tag make that one a holder too. The holder must stay a tag (`tags::schema::walk`): kept as unowned metadata the bytes break the fresh build (1288 out-of-bounds references on every map) |
| Size-0 tag (alias) | Reads its root in another tag's bytes; a reached alias makes that tag its holder |
| Unreadable array (outside the metadata, implausibly long) | Skipped; the tag's words then name tags as datums only (`Pruned::partly_walked`). Only a schema block field gives an address |
| Tag the schema doesn't describe, or root unreadable | Read word by word, every word a datum and an address; metadata no tag owns that it points into is read the same way, and a base tag it points into is kept. A gap nothing points into keeps nothing |
| Built tag | Names fixups and words as datums only. The sound gestalt holds raw offsets inside Coagulation's wraith and warthog models; read as addresses they would keep every retail vehicle (`Pruned::why` names the edge) |
| Every kept tag | Each word naming a dropped tag is nulled (`Pruned::nulled_words`) |

Blood Gulch on Coagulation drops 253 tags (85 `bitm`, 50 `shad`, 15 `snd!`, 14 `mode`, 13 `hlmt`, 12 `scen`, 11 `lsnd`, ...), 25 palette entries and 21 tag list entries; all 21,471 references in the kept tags still resolve (`tests/fresh.rs`). On the fresh map it drops 510 of Coagulation's tags (0x74698 bytes, mostly three `jmad`s and retail shaders and bitmaps). The scenery palette at `+0x58` has `0x28`-byte elements with the reference at `+0` (`docs/formats/tags/tag-schema.md`, "Engine strides"). `sandbox_disc::pinned_bloodgulch_fits_its_tag_memory` prints the pinned tag memory, the largest kept base tags with what names each, and checks no kept tag names a dropped one. `Prepared::pinned_set` gives the pruned set before the build, with each kept tag's first edge (`Pruned::why`) and the word-read tags (`Pruned::word_read`). The largest tag under a base name is Halo 1's structure BSP, written into Coagulation's `sbsp` slot; it lives in the BSP region, not the metadata.

**The multiplayer globals' vehicle list** (`mulg` universal `+0x70`, 8-byte tag references like the weapon list at `+0x68`; `h1convert::globals::UNIVERSAL_VEHICLES`). V, Coagulation: 11 entries: warthog, ghost, scorpion, wraith, banshee, spectre, none, `h_turret_ap`, none, none, `c_turret_ap`. It is the only place naming every retail vehicle (**S**: a variant's vehicle-option swaps take their vehicle from it by shape; the reader is not traced), and the `mulg` is kept whole, so it keeps every retail vehicle and all each names. In the Halo 1 sandbox each entry whose vehicle the spawns place a Halo 1 vehicle of the same role for names that vehicle (`convert::halo1::halo1_vehicle_for`, `plan_vehicle_list`, written with `globals::set_universal_list` at build, as the weapon list is): the warthog's entry the plain warthog, not the rocket warthog; a role Halo 1 lacks takes the placed vehicle of its netgame type, so the wraith's entry names the scorpion. The others keep the base's and are reported (Blood Gulch: banshee, spectre, both turrets). The wraith goes too: its minigun turret names `ai\generic_turret`, which names `ai\generic`, which names every retail vehicle (V).

**Ambient sound** (`h1convert::ambience`, `h1sounds::looping`). Halo 1 keeps background sounds and sound environments in the structure (`sbsp +0x1fc`, `0x74` each; `+0x208`, `0x50` each; name and the `lsnd`/`snde` at `+0x20`); Halo 2 in the scenario (`scnr +0x250`, `0x64` each; `+0x258`, `0x48` each).

- Each looping sound converts with every `snd!` it plays (`read_looping`, then `install_looping`, which adds the sounds to the `ugh!` in one pass and reuses tags already of that path). Each environment converts with its four intensities from linear to decibels (`read_environment`). Halo 1 has no cutoff distance or interpolation speed; the values written are ones retail uses.
- The base scenario is pinned, so entries go into the base's own palette storage, as many as it holds (Coagulation 3 and 4, Beaver Creek 2 and 3; every Halo 1 multiplayer level has 1 and 1), and the count shrinks to that. Blood Gulch gets `sound\sfx\ambience\multiplayer\bloodgultch` (its one track plays `countryday2`) and `mountains`.
- Halo 1's cluster keeps its sound and environment at `+0x04`/`+0x06` (`i16` palette indices, -1 none; clusters at `sbsp +0x134`, `0x68` each); each structure leaf (`+0xe0`, `0x10` each, one per collision leaf) names its cluster at `+0x08` (`h1convert/tests/h1_clusters.rs`). Halo 2 reads the listener's cluster (its collision leaf's) and that cluster's `+0x72`/`+0x74`, indices into the structure's own palette copies (`sbsp +0xd4`/`+0xdc`, equal to the scenario's on all 160 retail structures; [structure-bsp.md](../../../formats/tags/structure-bsp.md)). `Ambience::index` maps each Halo 1 pair through the written palettes (not written, or past the engine's 64, is -1); `clusters::sound_zones` sets each converted cluster's pair and each collision leaf's cluster; `check_sound_clusters` checks the ranges on every map.
- A gestalt that gains sounds is built, not pinned; a fresh build copies its base chunks from the pinned file (`fresh::sound_gestalt`). `h1sounds/tests/looping_disc.rs`: all 734 looping sounds (829 tracks, 52 detail sounds, 1261 sounds) and 63 environments on the disc convert.

**Object lighting** (`h1convert::leaf_triangles`). An object is lit by the lightmap texel under it: a ray from its centre hits the collision, and the structure hit (`0x0014ac60`, ported in `engine::sim_lightmap::object::ray`) finds the render triangle in the run of the hit's leaf. Without a triangle every ray fails and the object keeps the default grey lighting.

| Field | Holds | Evidence |
|---|---|---|
| leaf `sbsp +0x2c`, 8 bytes | `i16` cluster, `i16` count, `u32` first entry of `+0x4c` | E `0x0014ac60`; V Coagulation 7,512 leaves, 460 with count 0 |
| `sbsp +0x4c`, 8 bytes | `u16` the triangle's first index, `u16` the triangle in the leaf's cluster's section, `i32` a 3D node (-1 none) | E: matches when the node's plane is the hit's (record `+0x54`, low 15 bits) and the hit is inside the triangle; V Coagulation and Lockout: every node is an ancestor of its leaf, its plane one of the leaf's 2D reference planes |

The converter sends each section triangle down the collision BSP, split by each plane it crosses and to both sides of a plane it lies on (within `ON_PLANE`, 0.001). Each leaf of the triangle's own cluster that it reaches below such a plane gets an entry naming the nearest node, and a triangle on no node's plane gets none (retail writes -1, which the engine never matches).

Tests: `leaf_triangles::tests`, `structure_tests::a_converted_structure_reads_back_through_halo_2s_decoders`, and `tests/real_maps.rs` `every_spawn_stands_in_a_leaf_that_lists_the_ground_under_it` (`$H1_MAP_DIR`).

**Then built from scratch (`h1convert::scratch`).**
The pruned set is a step, not the output: `fresh::from_scratch` reads
every tag by `(group, path)` through `tags::repo` (`scratch::LevelSource`:
the conversion's tags from the pinned map it wrote, the rest from the
retail base as it is on the disc), from the roots `matg`, the keep list
and every tag the built scenario and structure name, and lays them out on
a dense index of their own (`to_tag_set`); the scenario and structure are
the fresh build's, their datums renamed (`scratch::Transfer`). Equal
blocks are shared across tags, as retail does, except bitmaps and the
sound gestalt, which the readers that take one tag's bytes
(`tags::DecodedTag`, `SoundGestalt::decode`) need whole
(`scratch::SELF_CONTAINED`). If it fails, the conversion fails with
the reason (`Error::Fresh`, "not built from scratch"); the pruned set is
never written. A reference to a tag no source holds is the same
error, naming the tag, field and missing tag. Blood Gulch on Coagulation: 4,385 tags
(4,333 retail, 49 converted, 3 scenario and structure), 4,385 index
slots, 0 dangling, 25.2 MB (pinned 48.6 MB); every tag but the sounds
identical to the pinned map's by name, address- and index-free, the
scenario's 20 blocks and root, every bitmap and the 9 languages' strings
the same; 21,570 references resolve (`tests/fresh.rs`). The sound gestalt
is cut to the 1,270 kept sounds (`h1convert::compact`; campaign.md §9):
5,293 chunks to 5,054, 223 raw resources (8.1 MB) dropped, each sound
naming the same entries, import names and chunk bytes as in the pinned
map.

**The map's name and description are Halo 1's** (`h1convert::ui`). Halo
1's `ui.map` holds the map select's names (`ui\shell\main_menu\mp_map_list`)
and descriptions (`...\mp_map_select\map_data`), in one list order
(`ui::MP_ORDER`; string 9 is Blood Gulch). The converter sets the
manifest's `name` and `description`, which the map list already shows for
added maps (`boot::new_maps`). From a disc it reads the disc's `ui.map`;
from a `.map` file, a `ui.map` beside it, else the card stays the base's.
The campaign's (`ui::campaign_card`) read the same way. **The picture is
rendered from the level** (`h2 h1 cards`,
[level-cards.md](../level-cards.md)): `preview.png` in the package at
880x828, which the manifest's `image` names once it is there.

## Halo 1 options (**Built**, tests only: `boot::h1_options`, `boot::h1_options_row`)

The per-game choice is the sandbox: `game.sandbox` (`native` default,
`halo1`, `halo2`, `halo3`, `custom`) over five axes (`game.sandbox.hud`,
`.weapons`, `.vehicles`, `.bipeds`, `.gameplay`), with `game.physics` and the
campaign's own `game.sandbox.campaign`: rows on the pregame pages (the
campaign's has its Sandbox and Gameplay). The settings, the
build on load and the data table are in
[asset-store.md](../asset-store.md) ("Settings", "The sandbox table").

| Where | What |
|---|---|
| `game_core::h1_options`, `content/ui/screens/h1-options.yaml` | the options screen (`h1-options`, the shared settings dialog, `h1_options::page`): the lobby's Quick Options look, header, the Sandbox, Gameplay, HUD, Weapons, Vehicles, Bipeds and Physics rows; left or right changes one, A opens the value picker that explains the choices, B backs out |
| `game_core::h1_options_row` | the Game Setup dialog's "Sandbox..." row (squad settings, screen 23; list ctor `0x2bb4d2`, row text `0x2bb74f`, row chosen `0x2bb801`), under Quick Options, above the "Switch To:" rows; shown for every custom game map. Only custom lobbies have Change Map (action 0), so only they get the row |
| the campaign's Skulls page | "Sandbox" (its own setting, no Custom) and "Gameplay" rows under Start Level, above the skulls; it opens even with no skull collected. A opens the same value picker |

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
  [health.md](../../../extensions/h1-runtime/health.md),
  [hud.md](../../../extensions/h1-runtime/hud.md)). The precision hook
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
| Prune keep list | Conservative guess; no engine-walked group confirmed in the XBE | `fresh::KEEP_GROUPS` |
| Host's sandbox choice | Not carried to guests; each guest builds its own setting's sandbox | `game_core::sandbox` |
| Live and telemetry map probe | Sends no `MapId` for a store level | `d:\maps\<map>.map` probe |
| Ghost/Scorpion view-angle draw, island solve, detached weapons | Live gaps, see [multiplayer-vehicles.md](multiplayer-vehicles.md) | |
