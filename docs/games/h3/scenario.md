# Halo 3 scenario as a Halo 2 level

Status: Built (slice 6 of [import.md](import.md)). `h2 import halo3` writes the scenario as a Halo 2 `scnr` under `halo3\` and enters the level in `<store>/halo3/levels/<stem>.toml`. Guardian builds and plays under the `halo1` and `halo2` sandboxes (spawns, Slayer, items, HUD); scoring an objective and a respawn are not recorded as checked. Disc tier not run in full.
Code: `crates/games/h3-convert/src/scenario.rs` (`read`, `convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`level`). Tests: `h3-convert/src/scenario_tests.rs`, `cmd-h1/src/{h3_store_level_tests,h3_store_import_tests}.rs` (list: [notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md)).
Switch: none. The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

The level's native sandbox is `halo2`: items are Halo 2 tags spawned through Halo 2's multiplayer collections, and a `halo1` build swaps them by role. It reads the Halo 2 tags shared with retail maps (globals, multiplayer globals, player, HUD, sounds) as its base map holds them. Nothing is dropped quietly: each placement or field not written is a named error under its Halo 3 tag's key.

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

## What a placement becomes

`scenario::read` takes each placement with its palette tag and multiplayer fields (`game_engine_flags`, team, spawn order and time, abandonment time, boundary shape, teleporter channel) and each `player_starting_profile`. `convert` writes a fresh root (`scenario::fresh_root`, type 1) and:

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `player_starting_locations` | starting location `+0x100` | position, facing, BSP; team neutral |
| scenery `objects\multi\...\respawn_point`, `respawn_point_invisible` | starting location | position, facing, team, BSP; teams 0 to 7 and neutral are kept, by colour (below) |
| scenery `<mode>_initial_spawn_point` | starting location | as above; the mode's game type; initial spawn only |
| crate `ctf_flag_spawn_point`, `ctf_flag_return_area` | netgame flag `+0x118` type 0, 1 | position, facing, team |
| crate `assault_bomb_spawn_point`, `assault_bomb_goal_area` | flag type 2, 3 | same |
| crate `oddball_ball_spawn_point` | flag type 4 | same |
| crate `territory_static` | flag type 10 | identifier = spawn order |
| crate `koth_hill_static` | flag type 11 + hill (0 to 7), one per corner | box 4 corners; round hill 8 on its radius |
| weapon, equipment, vehicle | netgame equipment `+0x120` | game-type slots from mode bits (`item_slots`), respawn and abandon time, pose, the item's collection |
| scenery, crates outside `objects\multi\`; machines, controls | scenery `+0x50`, crates `+0x328`, machines `+0xa8`, with palettes | the converted object ([objects.md](objects.md), "Placements") |
| each structure BSP's `environment_objects` (`scenario::read_environment_objects`, `h3_store_level::environment_objects`) | scenery, crates, machines or controls, by the palette definition's group | as the scenario's own; the quaternion becomes yaw, pitch and roll (`scenario::euler_of`); any other group (a weapon, a vehicle) is a named loss |
| sound scenery | sound scenery `+0xd8`, palette `+0xe0` | the converted `ssce`; volume, height, distance and cone bounds by Halo 3's override rule ([sound.md](sound.md), "Sound scenery") |
| `skies` | skies `+0x08` | the converted `sky ` ([objects.md](objects.md), "The sky") |
| first `player_starting_profile` | starting equipment `+0x128`, one entry | all 12 game-type slots; primary collection `+0x3c`, secondary `+0x44`, other three a null `itmc` (`scenario::starting`); none when neither weapon has a collection |

Each element starts as a copy of the first element of its block in a retail Halo 2 level (`base`, default `beavercreek`); `read_bases` refuses one naming a tag (other than the item reference) or a block, and keeps string IDs. The engine reads only a start's position, facing and player type. Example: Guardian's red CTF flag spawn is a team 0 crate with palette `objects\multi\ctf\ctf_flag_spawn_point`; it becomes a type 0, team 0 netgame flag at its position and yaw.

Teams: Halo 3 numbers its teams red, blue, green, orange, purple, yellow, brown, pink and neutral (8); Halo 2's starting locations and netgame flags take red, blue, yellow, green, purple, orange, brown, pink and neutral (8). `scenario::h2_team` keeps each team's colour (green 2 to 3, orange 3 to 5, yellow 5 to 2; the rest the same number), so a free-for-all level's eight initial spawns, a territory's teams 2 and 3 and the like are kept. Only a number past 8 is a named error. The order is the repo's Halo 2 team order ([gametype-markers.md](../../formats/game-markers/gametype-markers.md), "Colours"); it has not been read off a retail scenario.

A level's `base` names the retail Halo 2 map whose first elements it copies; each level of `content/halo3/levels/` names one that fits it (Guardian, Riverworld, Sandtrap and The Pit: Beaver Creek; Narrows, Epitaph, Snowbound: Lockout; Construct, Isolation: Coagulation; High Ground: Beaver Creek; Last Resort: Zanzibar) and each must be extracted into the store.

### Items: the sandbox rows

| Step | File |
|---|---|
| Halo 3 tag to role | `content/halo3/sandboxes/halo3.sandbox.yaml` (full `halo3\` path; `also` covers a second tag, the SMG under the automatic rifle) |
| role to Halo 2 tag placed | `content/core/sandboxes/halo2.sandbox.yaml` (`Sandbox::role_row`) |
| Halo 2 tag to Halo 1 tag (`halo1` build) | `content/halo1/sandboxes/halo1.sandbox.yaml`, first Halo 2 row naming it (`workspace::sandbox::resolve`) |

The tag placed is a collection (`itmc`; `vehc` for a vehicle): the netgame equipment spawner `0x0015aad0` places only when the reference at `+0x58` is an `itmc` or `vehc` (E `0x0015ab03` to `0x0015ab46`, as `h1_convert::convert::halo1`), and starting equipment rolls collections (E `0x0019ef40`; retail Lockout's names `multiplayer\single_weapons\smg`). `h3_store_level::Collections` indexes the store's one-entry `multiplayer\` collections by entry tag; an item names the one holding its Halo 2 tag alone:

| Halo 2 tag | Collection |
|---|---|
| `objects\weapons\rifle\smg\smg` | `multiplayer\single_weapons\smg` |
| `objects\weapons\grenade\frag_grenade\frag_grenade` | `multiplayer\single_weapons\frag_grenades` |
| `objects\powerups\over_shield\over_shield` | `multiplayer\powerups\powerup_super_shield` |
| `objects\powerups\active_camouflage\active_camouflage` | `multiplayer\powerups\powerup_invisibility` |

Several collections can hold one tag when their entry's variant differs (the warthog: `single_vehicles\warthog` with no variant, `warthog_gauss` with `gauss`): `Collections::of` takes the sandbox row's variant (`Rows::halo2_variant`; the rocket warthog row names `gauss`) and picks the collection whose entry carries it, with no variant the one with none, else the one named for the tag's folder. The chaingun and troop warthogs place `single_vehicles\warthog` (the troop role is an alias of the warthog row), the gauss warthog `warthog_gauss`. A tag no collection holds, or several still hold after that, is a named error and the item is not placed. A `halo1` build swaps each collection's entry by role, the entry's variant picking the role among those naming its tag (`workspace::sandbox_source` `swap_collection`, `Resolved::object_variant`), so the gauss collection's entry becomes Halo 1's rocket warthog and the plain warthog's the plain one; the swapped entry takes the Halo 1 row's variant, none. The import prints a `row` per item tag: role, Halo 2 tag, Halo 1 tag (the flamethrower maps to the shotgun). The `halo3` package offers the Halo 3 file as a sandbox: the import converts its weapons, equipment and vehicles, and a `halo3` build swaps each collection's entry to them by role ([weapons.md](weapons.md), [vehicles.md](vehicles.md)).

| Halo 3 role Halo 2 lacks | Halo 3 tag | Under `halo2` and `halo1` |
|---|---|---|
| `weapon.mauler`, `.spiker`, `.gravity.hammer`, `.spartan.laser` | `excavator`, `spike_rifle`, `gravity_hammer`, `spartan_laser` | shotgun, plasma rifle, energy sword, rocket launcher |
| `equipment.grenade.spike`, `.firebomb` | `claymore_grenade`, `firebomb_grenade` | plasma grenade |
| `equipment.custom.powerup` | `powerup_yellow` | overshield |
| `equipment.bubble.shield`, `.trip.mine`, `.power.drain`, `.instant.cover`, `.grav.lift`, `.flare`, `.jammer`, `.regenerator` | `objects\equipment\*_equipment` | `none`: not placed |
| `vehicle.turret.defender` | Snowbound's `cov_defender` | alias: `vehicle.turret.shade` |

### Characters

A `char` is an AI character: a unit with its perception, firing and `styl` behaviour styles. The scenario reaches one only through its `character_palette`, named by a fire team's `character_type_index` or one of that fire team's starting locations', inside a `squads` element that holds the AI's activity, patrol points and tasks (`scnr.txt`). No other block places a `char`: the AI-free creatures (sentinels, birds, fish) are `crea` tags in the scenario's creature blocks (`creatures_palette`, with the flocks that release them: "Creatures and flocks" below), and the units a player drives are `bipd`s. So a `char` has no placement without an AI squad, and Halo 3's AI is not converted (the `characters:` rows of `halo3.sandbox.yaml` are `none`).

`scenario::read` keeps each palette entry with the fire teams and starting locations naming it (`CharacterUse`) and the squad count; `convert` names each as not placed (`scenario::character_loss`) under its `char` key, so a level that has them (Isolation's two) says so in `h2 h1 store errors` instead of passing them in silence. They stay a loss until the AI is ported: [import.md](import.md), "What's left".

### Creatures and flocks

A `crea` is an AI-free creature: a sentinel, a bird, a butterfly or a fish. The scenario reaches one two ways: its `creatures` block places one by `creatures_palette` index, and a flock (`flocks`, with its `flock_palette` entry, a `flck` tag) releases boids of one by `creature_palette_index` from its `sources` toward its `sinks`.

| Part | Read | Becomes |
|---|---|---|
| `creatures_palette` entry (`crea`) | the tag and the flocks naming it (`CreatureUse`) | named loss (`scenario::creature_loss`) |
| `flock_palette` entry (`flck`) | the tag, the flocks using it with their sources, sinks, largest boid counts and creatures (`FlockUse`) | named loss (`scenario::flock_loss`) |
| `creatures` block | its count (the first word of the raw span `creatures_block` in `scnr.txt`) | one named loss when the count is not zero (`scenario::creature_placements_loss`) |

None is placed:

- A Halo 3 `crea` has no definition in `h3-map` and no converter in `h3-convert`; Halo 2's `crea` is a different tag, so there is no creature tag to place from a converted object. The level would name a Halo 2 `crea` the store does not hold.
- Halo 2's scenario has a `flocks` block, but `tag-defs-data`'s layout of it is mostly unnamed and no Halo 3 `flck` is converted to Halo 2's flock tag, so no flock is written.
- The `creatures` block's element layout is in neither our definition nor Assembly's Halo 3 plugin (both hold three raw words), and no disc map has an element in it: every flock's creature is released by a flock, not placed. Its count is read so a future map that places creatures names them; the layout is to be read from such a map.

`scenario::read` (`read_creatures`) keeps the palettes with their uses; `convert` names each tag under its own key (`bird_quadwing.crea`, `fly_to_sink.flck`), so `h2 h1 store errors` lists them. The disc's flock maps: Construct (8 flocks of `fly_to_sink`, sentinels), Cyberdyne (4, cockatoo and other birds), Deadlock (1, elephantnose fish), Guardian (6, quadwing, glowbug, glowfly), Isolation (5, sentinels), Riverworld (6, butterflies, fish), Salvation (3, quadwing) and Zanzibar (5, seagulls); the other multiplayer maps have none. They stay a loss until a Halo 3 `crea` and `flck` convert: [import.md](import.md), "What's left".

### Unmapped entries

Each is recorded under its Halo 3 tag's key and the level's stem (`h2 h1 store errors` lists them); the level does not reach those keys, so they refuse nothing. The list: [notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md), "Unmapped entries".

### The base map's copies

The store keeps one main file per key, the first map's copy, with shared caches first: for a key `mainmenu` holds, that is the menu's copy ([tag-repo.md](../../formats/tags/tag-repo.md), "Variants"). The keys a multiplayer level reads (`multiplayer\multiplayer_globals.mulg`, `globals\globals.matg`, `ui\hud\masterchief.nhdt`, the player biped, sounds, `sound\sound_gestalt`) are stubs there ([notes/2026-12-05-guardian-game-start.md](notes/2026-12-05-guardian-game-start.md)). Built from main files the game never starts: no biped or item, `rules: idle`, `hud_kit` finds no text widget or scoreboard.

So the entry names as variants every key the base map holds as a variant, then the import's own, which win (`h3_store_level::entry_variants`); the build reads each in place of the main file (`h1_store::View`). Guardian's entry names 2,159 of `beavercreek`'s; a re-import rewrites them from current manifests. The base's gestalt names extra-info resources in `shared.map`: `SoundGestalt::from_block` reads such an external pointer as the word the map holds (`h1_assets::sounds::gestalt`).

### Fog and the structure

Fog is authored or Halo 3's: `content/halo3/levels/<stem>.toml` gives `base`, may give `[fog]` (`color`, `density`, `start`, `opaque`), gives `[sky]` (`fallback_color`, object-lighting colour), and may give `[clouds]`: the level's volumetric cloud layer, the fields of a `sky-clouds` document ([clouds.md](../../engine/native-render/post/clouds.md), "The content item"). The entry also carries the level's `[info]`: its names and descriptions from the disc and its teams per game type from this conversion ([level-info.md](level-info.md)). The level step writes that layer beside the level's entry (`h1_store::CLOUDS_FILE`, `h3_store_level::clouds_document`) with its fallback sun set to the sun the sky names ([dynamic-lighting.md](dynamic-lighting.md#the-sun)); a level with no `[clouds]` has no layer (Guardian).

An authored `[fog]` becomes atmosphere element 0 (`h1_assets::sky::atmosphere::element`, `<stem>_authored_fog`), named by every cluster at `+0x6f` (`h3_convert::structure::ATMOSPHERE_ELEMENT`), and Halo 2's fog screen pass draws it. Without `[fog]` the scenario has no atmosphere block and every cluster names none (`0xff`, `structure::NO_ATMOSPHERE`; `Converted::fogged`, which the import sets from the content before it converts the BSPs): the converted sky has no fog, so Halo 2 draws none, and the level's surfaces draw under their materials' Halo 3 atmosphere ([materials.md](materials.md), "The atmosphere").

| Level | `[fog]` | Its surfaces under |
|---|---|---|
| Guardian, Valhalla (`riverworld`), The Pit (`cyberdyne`), Sandtrap (`shrine`) | authored | Halo 2's fog |
| a level whose content drops `[fog]` | none | Halo 3's atmosphere (setting 0: Guardian's `forest_base`, Valhalla's `haze_level`) |
 BSP descriptors, cluster data and BSP points take one element per BSP as the Halo 1 campaign writes them, one centroid per cluster (middle of its bounds) and the BSP checksum. Cluster background sound and environment (cluster data `+0x08`, `+0x10`) and palettes (`+0x250`, `+0x258`) come from [sound.md](sound.md), "Clusters".

Halo 3's `skya` is read for each material's atmosphere ([objects.md](objects.md), "The sky's atmosphere"). Guardian's and Valhalla's clusters name no atmosphere, so retail draws every surface without its own setting under setting 0 (Guardian's `forest_base`, Valhalla's `haze_level`), as a level without `[fog]` does here. A change to `[fog]` takes `h2 import halo3 --force`: the import skips a map whose disc bytes and converter are unchanged.

## The import's level step

`h3_store_level::level` runs after the structure step, per map:

| # | Step |
|---|---|
| 1 | Read the scenario (`halo3\<scenario path>.scnr`), level content, three sandbox files, bases, the store's multiplayer collections. Halo 2 must be extracted (`h2 tags extract`) |
| 2 | Convert and put every object a scenery, machine or control placement names, and the sky ([objects.md](objects.md)); then each weapon and equipment row of `halo3.sandbox.yaml` the map holds (`item_step`, [weapons.md](weapons.md)), its losses under `halo3\<scenario path>\items.scnr` (`items_key`) |
| 3 | Put the stored shader or a copy of `shaders\invalid` under each material key the BSPs and render models name (`halo3\<render method path>.shad`; [materials.md](materials.md), "The stored material") |
| 4 | Convert and put the scenario; record unmapped entries. A key the object step put goes under `halo3\<scenario path>\objects.scnr` (`losses_key`) since the level reaches it |
| 5 | Enter the level (`Store::add_level`, sandbox `halo2`) with the base map's and the import's variants. A missing or errored closure key, or a base with no manifest, refuses the level, named |

A step that cannot run refuses the level with a named error under the scenario's key. Discovery reads every game's folder (`h1_store::LevelEntry::{find, list}`, `Game::ALL`), so `workspace::level_sandbox::level_ref`, `game_core::sandbox::store_levels` and custom map packages find a Halo 3 level; an image records the Halo 3 store's revision (`level_sandbox::revision_of`).

## Tests

[notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md) lists each test and tier.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- A full round in each sandbox: spawn, pick up a mapped weapon, score, respawn. A headless boot of a hand-made equivalent reaches gameplay: biped, HUD (142 widgets, 2 HUDs), rules running, 13 weapons and 10 equipment ([notes/2026-12-05-guardian-game-start.md](notes/2026-12-05-guardian-game-start.md)).
- A build on `beavercreek`'s sound gestalt and sounds.
- What Guardian's `player_starting_profile` holds, so whether a starting equipment entry is written.
- Whether `beavercreek`'s first elements carry values Guardian should not have.
- An unmapped guest read at pc `0x00318c10` (and `0x001ee43d` under `halo1`) reading `0xd3`; cause unknown.

## Related

[import.md](import.md), [geometry.md](geometry.md), [asset-store.md](../h1/asset-store.md), [asset-store-levels.md](../h1/asset-store-levels.md).
