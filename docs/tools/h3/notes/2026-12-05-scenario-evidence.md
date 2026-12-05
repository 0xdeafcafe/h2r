# Scenario tests and evidence

Evidence and measurements for [scenario.md](../scenario.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3convert` (the rows that name a `disc_*` test), or the script named in the row.

| Key | `mainmenu`'s main file | a multiplayer map's copy |
|---|---|---|
| `multiplayer\multiplayer_globals.mulg` | 487 bytes: no runtime block | 83 KB |
| `globals\globals.matg` | the menu's globals | the multiplayer globals (`ef44da291b5e` on `beavercreek`) |
| `ui\hud\masterchief.nhdt` | 128 bytes: no widgets | 2.4 KB |
| `objects\characters\masterchief\masterchief_mp.bipd`, the sounds, `sound\sound_gestalt` | the menu's | the map's own, indexing its own gestalt |

### Tests

| Test | Tier |
|---|---|
| `scenario_tests.rs`: starts, flags, items, the starting equipment (`the_first_starting_profile_is_the_starting_equipment`), scenery and machine placements, the skies block, decals named, unmapped names, hill corners, item slots, the root | unit |
| `objects_tests.rs`, `model_tests.rs`: the object, `hlmt`, `coll`, `sky ` and `mode` layouts | unit |
| `h3_store_level_tests.rs`: level content (`[sky]` included), `losses_key`, the rows of every Guardian item, the bases, the entry's variants (`the_entry_reads_the_base_map_s_copies_not_the_menu_s_main_files`), the collections (`an_item_names_the_multiplayer_collection_that_holds_it_alone`) | unit |
| `h1_assets::sounds::tests::an_extra_info_in_a_shared_cache_reads_back_as_its_word` | unit |
| `scenario_tests::disc_guardian_s_scenario_converts_with_its_starts_flags_and_items` | disc (`$H3_ISO`) |
| `h3_store_import_tests::disc_guardian_imports_into_a_temp_store` (refused with no Halo 2) | disc |
| `h3_store_import_tests::disc_guardian_enters_and_builds_under_both_sandboxes`: the entry names `beavercreek`'s globals, one sky and scenery placed, the objects' losses under `losses_key`, each build reaches `ui\hud\scoreboard` | disc, with a store holding Halo 2 extracted and Halo 1 imported (`$H2_TAGS`, default `<data>/tags`), linked into a temporary store |

#### Unmapped entries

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
