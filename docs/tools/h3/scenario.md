# Halo 3 scenario as a Halo 2 level

Status: Built (slice 6 of [import.md](import.md)). Guardian enters, builds and plays under the `halo1` and `halo2` sandboxes: spawns, Slayer, items, HUD. Scoring an objective and a respawn are not recorded as checked. The disc tier has not been run in full.
Code: `crates/tools/h3convert/src/scenario.rs` (`read`, `convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`level`). Tests: `crates/tools/h3convert/src/scenario_tests.rs`, `crates/apps/cmd-h1/src/h3_store_level_tests.rs`, `crates/apps/cmd-h1/src/h3_store_import_tests.rs`.
Switch: none. The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

`h2 import halo3` writes a Halo 3 multiplayer map's scenario as a Halo 2 `scnr` under `halo3\` and enters the level in `<store>/halo3/levels/<stem>.toml`. The game lists it and builds it on load under the `halo2` and `halo1` sandboxes, as it builds a Halo 1 level. The level's native sandbox is `halo2`: its items are Halo 2 tags, spawned through Halo 2's multiplayer collections, and a `halo1` build swaps them by role. The level reads the Halo 2 tags it shares with the retail maps (globals, multiplayer globals, the player and its HUD, sounds) as its base map holds them.

Nothing is dropped quietly: every placement or field the conversion does not write is a named error under its Halo 3 tag's key.

## How it works

```mermaid
flowchart LR
  scnr[Halo 3 scnr] --> read[scenario::read: starts, placements + palette tag + mp fields]
  read --> convert[scenario::convert]
  rows[sandbox rows: halo3 -> role -> halo2] --> colls[Halo 2 tag -> multiplayer collection]
  colls --> convert
  bases[beavercreek's first start, flag, item] --> convert
  fog[content/halo3/levels/stem.toml fog] --> convert
  objects[object step: scenery, devices, crates, sky] --> convert
  bsps[structure step: sbsp, ltmp, centroids] --> convert
  convert --> put[halo3\ scnr in the store]
  convert --> errors[unmapped: named errors]
  put --> entry[halo3/levels/stem.toml, sandbox halo2, beavercreek's variants]
```

### What a placement becomes

`scenario::read` takes each placement of the object blocks with its palette entry's tag and its multiplayer fields (`game_engine_flags`, team, spawn order, spawn time, abandonment time, boundary shape, teleporter channel), and each `player_starting_profile` (primary and secondary weapon, grenade counts). `convert` writes a fresh Halo 2 root (`scenario::fresh_root`, scenario type 1) and these blocks:

| Halo 3 | Halo 2 | Fields written |
|---|---|---|
| `player_starting_locations` | starting location `+0x100` | position, facing, BSP; team neutral |
| scenery `objects\multi\...\respawn_point`, `respawn_point_invisible` | starting location | position, facing, team, BSP |
| scenery `<mode>_initial_spawn_point` | starting location | as above, game type the mode's, spawn type initial only |
| crate `ctf_flag_spawn_point`, `ctf_flag_return_area` | netgame flag `+0x118` type 0, 1 | position, facing, team |
| crate `assault_bomb_spawn_point`, `assault_bomb_goal_area` | flag type 2, 3 | position, facing, team |
| crate `oddball_ball_spawn_point` | flag type 4 | position, facing, team |
| crate `territory_static` | flag type 10 | identifier = spawn order |
| crate `koth_hill_static` | flag type 11 + hill (0 to 7), one per corner | a box's 4 corners, a round hill's 8 on its radius |
| weapon, equipment, vehicle | netgame equipment `+0x120` | game-type slots from the mode bits (`item_slots`), respawn and abandon time, position, orientation, the collection of the item the rows name |
| scenery outside `objects\multi\`, machines, controls, crates outside `objects\multi\` | scenery `+0x50`, machines `+0xa8`, crates `+0x328`, with their palettes | the converted object ([objects.md](objects.md), "Placements") |
| `skies` | skies `+0x08` | the converted `sky ` ([objects.md](objects.md), "The sky") |
| the first `player_starting_profile` | starting equipment `+0x128`, one entry | game-type slots all 12 (every engine), the primary weapon's collection at `+0x3c`, the secondary's at `+0x44`, the other three slots a null `itmc` (`scenario::starting`); no entry when neither weapon has a collection |

Each element starts as a copy of the first element of its block in a retail Halo 2 level (`base`, default `beavercreek`), so the bytes no Halo 3 field fills hold retail values. `read_bases` refuses a base element that names a tag (other than the item reference the conversion writes) or a block, and keeps its string IDs. The starting location's game and spawn types follow the public layout; the engine reads only position, facing and player type.

One retail objective, traced: Guardian's red CTF flag spawn is crate placement with team 0 whose palette entry is `objects\multi\ctf\ctf_flag_spawn_point`. It becomes a netgame flag of type 0, team 0, at the placement's position and yaw.

### Items: the sandbox rows

| Step | File |
|---|---|
| Halo 3 tag to role | `content/halo3/sandboxes/halo3.sandbox.yaml`: each row a full `halo3\` path; an `also` covers a second tag of the role (the SMG under the automatic rifle) |
| role to the Halo 2 tag placed | `content/core/sandboxes/halo2.sandbox.yaml` (`Sandbox::role_row`: the row or its alias) |
| Halo 2 tag to the Halo 1 tag a `halo1` build places | `content/halo1/sandboxes/halo1.sandbox.yaml`, by the first Halo 2 row naming the tag, as `workspace::sandbox::resolve` keys it |

The tag placed is not the item itself but a collection (`itmc`, `vehc` for a vehicle). The netgame equipment spawner `0x0015aad0` places something only when the entry's reference at `+0x58` is an `itmc` or `vehc`: for any other group it leaves the definition -1 and places nothing (E `0x0015ab03` to `0x0015ab46`, the same check the Halo 1 import learned, `h1convert::convert::halo1`). The starting equipment's references are collections too (E `0x0019ef40` rolls them; retail Lockout's one entry names `multiplayer\single_weapons\smg`). `h3_store_level::Collections` indexes the store's collections under `multiplayer\` that hold one entry, by that entry's tag, and an item names the one holding its Halo 2 tag alone:

| Halo 2 tag | Collection |
|---|---|
| `objects\weapons\rifle\smg\smg` | `multiplayer\single_weapons\smg` |
| `objects\weapons\grenade\frag_grenade\frag_grenade` | `multiplayer\single_weapons\frag_grenades` |
| `objects\powerups\over_shield\over_shield` | `multiplayer\powerups\powerup_super_shield` |
| `objects\powerups\active_camouflage\active_camouflage` | `multiplayer\powerups\powerup_invisibility` |

A tag no such collection holds, or more than one holds (the warthog: `single_vehicles\warthog` and `warthog_gauss`), is a named error and the item is not placed. A `halo1` build swaps each collection's entry by role, as it swaps any `itmc` (`workspace::sandbox_source`).

The import prints one `row` line per Halo 3 item tag placed: its role, its Halo 2 tag and its Halo 1 tag. The Halo 2 file maps the flamethrower to the shotgun, so a `halo1` build places Halo 1's shotgun there. No package offers the Halo 3 file as a sandbox: the store holds no Halo 3 weapon until slice 13.

| Halo 3 role Halo 2 lacks | Halo 3 tag |
|---|---|
| `weapon.mauler` | `excavator` |
| `weapon.spiker` | `spike_rifle` |
| `weapon.gravity.hammer` | `gravity_hammer` |
| `weapon.spartan.laser` | `spartan_laser` |
| `equipment.grenade.spike`, `.firebomb` | `claymore_grenade`, `firebomb_grenade` |
| `equipment.custom.powerup` | `powerup_yellow` |
| `equipment.bubble.shield`, `.trip.mine`, `.power.drain`, `.instant.cover`, `.grav.lift`, `.flare` | the `objects\equipment\*_equipment` tags |

Their placements are not placed and each is named.

### Unmapped entries

| Left out | Why it is named |
|---|---|
| `*_respawn_zone` scenery | Halo 2 weighs starting locations by position and has no spawn zones |
| Juggernaut, VIP and Infection goals | no Halo 2 netgame flag or mode |
| an objective of asymmetric games only (`symmetric_placement` 2; Guardian has a second set of five territories) | Halo 2's modes read one objective set; the symmetric one is written |
| sound scenery, giants and bipeds, effect scenery | each named with its reason; bipeds are slice 13, sound slice 9 |
| an item whose role Halo 2 lacks | no row, or `none`, in `halo2.sandbox.yaml` |
| an item whose Halo 2 tag no multiplayer collection holds alone, or several do | the spawner places only from a collection |
| a starting weapon with no collection | its slot is left empty |
| a second starting profile | Halo 2's multiplayer maps hold one starting equipment entry; the first is written |
| starting grenade counts | Halo 2's starting equipment holds no counts; the game variant gives grenades |
| an item in no Halo 2 mode, or in more than four | the four game-type slots |
| a team other than red, blue, neutral | no checked Halo 2 value |
| fields a written placement loses | `symmetric_placement`, `unique_spawn`, `not_initially_placed`, remapping policy, teleporter channel, a flag's mode bits, an item's boundary shape |

Each is recorded under its Halo 3 tag's key and the level's stem (`h2 h1 store errors` lists them), one line per key with the counts. The level does not reach those keys, so they refuse nothing.

### The base map's copies

The store keeps one main file per key, the first map's copy in extraction order, and the shared caches come first: the main file of a key `mainmenu` holds is the menu's copy ([tag-repo.md](../../formats/tags/tag-repo.md), "Variants"). For the keys a multiplayer level reads those are stubs:

| Key | `mainmenu`'s main file | a multiplayer map's copy |
|---|---|---|
| `multiplayer\multiplayer_globals.mulg` | 487 bytes: no runtime block | 83 KB |
| `globals\globals.matg` | the menu's globals | the multiplayer globals (`ef44da291b5e` on `beavercreek`) |
| `ui\hud\masterchief.nhdt` | 128 bytes: no widgets | 2.4 KB |
| `objects\characters\masterchief\masterchief_mp.bipd`, the sounds, `sound\sound_gestalt` | the menu's | the map's own, indexing its own gestalt |

A level built from the main files loads, but its game never starts: no biped, no item, the game engine is not the authority (`rules: idle`), and `hud_kit` finds no text widget in `ui\hud\masterchief` and no `ui\hud\scoreboard`. So the level's entry names, as its variants, every key the base map (`base`, `beavercreek`) holds as a variant, then the import's own, which win (`h3_store_level::entry_variants`); the build on load reads each named variant in place of the main file (`h1store::View`), as it reads the import's own. Guardian's entry names 2,159 of `beavercreek`'s variants. A re-import writes them again from the store's current manifests.

The base's sound gestalt names its extra infos' resources in `shared.map`: `SoundGestalt::from_block` reads such an external pointer as the word the map holds, as it reads a chunk's (`h1_assets::sounds::gestalt`).

### Fog and the structure

The level's fog is authored, not read from Halo 3's atmosphere: `content/halo3/levels/<stem>.toml` gives `base`, `[fog]` (`color`, `density`, `start`, `opaque`) and `[sky]` (`fallback_color`, the sky's object-lighting colour). It becomes the scenario's atmosphere element 0 (`h1_assets::sky::atmosphere::element`), named `<stem>_authored_fog`, and every cluster of the structure BSP names element 0 at cluster `+0x6f` (`h3convert::structure::ATMOSPHERE_ELEMENT`).

The BSP descriptors, cluster data and BSP points take one element per structure BSP, as the Halo 1 campaign writes them, with one centroid per Halo 2 cluster (the middle of its bounds) and the BSP's checksum. Each cluster's background sound and sound environment (cluster data `+0x08`, `+0x10`) and the palettes (`+0x250`, `+0x258`) come from the BSP's acoustics ([sound.md](sound.md), "Clusters").

## The import's level step

`h3_store_level::level` runs after the structure step, per map:

1. Read the scenario (`halo3\<scenario path>.scnr`), the level content, the three sandbox files, the bases and the store's multiplayer collections. Halo 2 must be extracted into the store (`h2 tags extract`).
2. Convert and put every object a scenery, machine or control placement names, and the sky ([objects.md](objects.md)).
3. Put a copy of `shaders\invalid` under each material key the structure BSPs and the objects' render models name (`halo3\<render method path>.shad`), until the material families of slice 11.
4. Convert and put the scenario; record the unmapped entries. An entry on a key the object step put goes under `halo3\<scenario path>\objects.scnr` (`losses_key`), since the level reaches that key.
5. Enter the level (`Store::add_level`, sandbox `halo2`), its variants the base map's and the import's ("The base map's copies"). A closure key the store lacks or that errored refuses the level, named; so does a base the store has no manifest of.

A step that cannot run refuses the level with a named error under the scenario's key. Level discovery reads every game's folder (`h1store::LevelEntry::{find, list}`, `Game::ALL`), so `workspace::level_sandbox::level_ref`, the map list (`game_core::sandbox::store_levels`) and the custom map packages find a Halo 3 level. An image of a Halo 3 level records the Halo 3 store's revision (`level_sandbox::revision_of`).

## Tests

| Test | Tier |
|---|---|
| `scenario_tests.rs`: starts, flags, items, the starting equipment (`the_first_starting_profile_is_the_starting_equipment`), scenery and machine placements, the skies block, decals named, unmapped names, hill corners, item slots, the root | unit |
| `objects_tests.rs`, `model_tests.rs`: the object, `hlmt`, `coll`, `sky ` and `mode` layouts | unit |
| `h3_store_level_tests.rs`: level content (`[sky]` included), `losses_key`, the rows of every Guardian item, the bases, the entry's variants (`the_entry_reads_the_base_map_s_copies_not_the_menu_s_main_files`), the collections (`an_item_names_the_multiplayer_collection_that_holds_it_alone`) | unit |
| `h1_assets::sounds::tests::an_extra_info_in_a_shared_cache_reads_back_as_its_word` | unit |
| `scenario_tests::disc_guardian_s_scenario_converts_with_its_starts_flags_and_items` | disc (`$H3_ISO`) |
| `h3_store_import_tests::disc_guardian_imports_into_a_temp_store` (refused with no Halo 2) | disc |
| `h3_store_import_tests::disc_guardian_enters_and_builds_under_both_sandboxes`: the entry names `beavercreek`'s globals, one sky and scenery placed, the objects' losses under `losses_key`, each build reaches `ui\hud\scoreboard` | disc, with a store holding Halo 2 extracted and Halo 1 imported (`$H2_TAGS`, default `<data>/tags`), linked into a temporary store |

## Not verified

Rolled up in [import.md](import.md), "What's left".

- A full round on Guardian in each sandbox: spawn, pick up a mapped weapon, score an objective, respawn. A headless boot of a hand-made equivalent of the entry and items (`beavercreek`'s variants but its sounds, items naming the collections) reaches gameplay with the biped spawned, the HUD joined (142 widgets, 2 HUDs), the rules running and 13 weapons and 10 equipment placed ([notes/2026-12-05-guardian-game-start.md](notes/2026-12-05-guardian-game-start.md)).
- A build on `beavercreek`'s sound gestalt and sounds.
- What Guardian's `player_starting_profile` holds, so whether it writes a starting equipment entry; with none, a player starts with no weapon on a variant that leaves the map's default.
- Whether `beavercreek`'s first elements carry values Guardian should not have.
- An unmapped guest read at pc `0x00318c10` (and `0x001ee43d` under `halo1`) reading `0xd3`; its cause is not known.

## Related

[import.md](import.md), [geometry.md](geometry.md), [asset-store.md](../h1/asset-store.md), [asset-store-levels.md](../h1/asset-store-levels.md).
