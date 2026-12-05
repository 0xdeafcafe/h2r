# Halo 3 scenario as a Halo 2 level

Status: Partly built. The scenario, the level entry, discovery and the authored fog are built; the disc tier has not been run, and sky, decals, scenery, instance physics and materials are later slices ([import.md](import.md), "Slices").
Code: `crates/tools/h3convert/src/scenario.rs` (`read`, `convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`level`). Tests: `crates/tools/h3convert/src/scenario_tests.rs`, `crates/apps/cmd-h1/src/h3_store_level_tests.rs`, `crates/apps/cmd-h1/src/h3_store_import_tests.rs`.
Switch: none. The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

`h2 import halo3` writes a Halo 3 multiplayer map's scenario as a Halo 2 `scnr` under `halo3\` and enters the level in `<store>/halo3/levels/<stem>.toml`. The game lists it and builds it on load under the `halo2` and `halo1` sandboxes, as it builds a Halo 1 level. The level's native sandbox is `halo2`: its items are Halo 2 tags, and a `halo1` build swaps them by role. Nothing is dropped quietly: every placement or field the conversion does not write is a named error under its Halo 3 tag's key.

## How it works

```mermaid
flowchart LR
  scnr[Halo 3 scnr] --> read[scenario::read: starts, placements + palette tag + mp fields]
  read --> convert[scenario::convert]
  rows[sandbox rows: halo3 -> role -> halo2] --> convert
  bases[beavercreek's first start, flag, item] --> convert
  fog[content/halo3/levels/stem.toml fog] --> convert
  bsps[structure step: sbsp, ltmp, centroids] --> convert
  convert --> put[halo3\ scnr in the store]
  convert --> errors[unmapped: named errors]
  put --> entry[halo3/levels/stem.toml, sandbox halo2]
```

### What a placement becomes

`scenario::read` takes each placement of the object blocks with its palette entry's tag and its multiplayer fields (`game_engine_flags`, team, spawn order, spawn time, abandonment time, boundary shape, teleporter channel). `convert` writes a fresh Halo 2 root (`scenario::fresh_root`, scenario type 1) and these blocks:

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
| weapon, equipment, vehicle | netgame equipment `+0x120` | game-type slots from the mode bits (`item_slots`), respawn and abandon time, position, orientation, the item the rows name |

Each element starts as a copy of the first element of its block in a retail Halo 2 level (`base`, default `beavercreek`), so the bytes no Halo 3 field fills hold retail values. `read_bases` refuses a base element that names a tag (other than the item reference the conversion writes) or a block, and keeps its string IDs. The starting location's game and spawn types follow the public layout; the engine reads only position, facing and player type.

One retail objective, traced: Guardian's red CTF flag spawn is crate placement with team 0 whose palette entry is `objects\multi\ctf\ctf_flag_spawn_point`. It becomes a netgame flag of type 0, team 0, at the placement's position and yaw.

### Items: the sandbox rows

| Step | File |
|---|---|
| Halo 3 tag to role | `content/halo3/sandboxes/halo3.sandbox.yaml`: each row a full `halo3\` path; an `also` covers a second tag of the role (the SMG under the automatic rifle) |
| role to the Halo 2 tag placed | `content/core/sandboxes/halo2.sandbox.yaml` (`Sandbox::role_row`: the row or its alias) |
| Halo 2 tag to the Halo 1 tag a `halo1` build places | `content/halo1/sandboxes/halo1.sandbox.yaml`, by the first Halo 2 row naming the tag, as `workspace::sandbox::resolve` keys it |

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
| other scenery, devices, props, bipeds | slice 8 |
| an item whose role Halo 2 lacks | no row, or `none`, in `halo2.sandbox.yaml` |
| an item in no Halo 2 mode, or in more than four | the four game-type slots |
| a team other than red, blue, neutral | no checked Halo 2 value |
| fields a written placement loses | `symmetric_placement`, `unique_spawn`, `not_initially_placed`, remapping policy, teleporter channel, a flag's mode bits, an item's boundary shape |

Each is recorded under its Halo 3 tag's key and the level's stem (`h2 h1 store errors` lists them), one line per key with the counts. The level does not reach those keys, so they refuse nothing.

### Fog and the structure

The level's fog is authored, not read from Halo 3's sky: `content/halo3/levels/<stem>.toml` gives `base` and `[fog]` (`color`, `density`, `start`, `opaque`). It becomes the scenario's atmosphere element 0 (`h1_assets::sky::atmosphere::element`), named `<stem>_authored_fog`, and every cluster of the structure BSP names element 0 at cluster `+0x6f` (`h3convert::structure::ATMOSPHERE_ELEMENT`).

The BSP descriptors, cluster data and BSP points take one element per structure BSP, as the Halo 1 campaign writes them, with one centroid per Halo 2 cluster (the middle of its bounds) and the BSP's checksum.

## The import's level step

`h3_store_level::level` runs after the structure step, per map:

1. Read the scenario (`halo3\<scenario path>.scnr`), the level content, the three sandbox files and the bases. Halo 2 must be extracted into the store (`h2 tags extract`).
2. Put a copy of `shaders\invalid` under each material key the structure BSPs name (`halo3\<render method path>.shad`), until the material families of slice 11.
3. Convert and put the scenario; record the unmapped entries.
4. Enter the level (`Store::add_level`, sandbox `halo2`). A closure key the store lacks or that errored refuses the level, named.

A step that cannot run refuses the level with a named error under the scenario's key. Level discovery reads every game's folder (`h1store::LevelEntry::{find, list}`, `Game::ALL`), so `workspace::level_sandbox::level_ref`, the map list (`game_core::sandbox::store_levels`) and the custom map packages find a Halo 3 level. An image of a Halo 3 level records the Halo 3 store's revision (`level_sandbox::revision_of`).

## Tests

| Test | Tier |
|---|---|
| `scenario_tests.rs`: starts, flags, items, unmapped names, hill corners, item slots, the root | unit |
| `h3_store_level_tests.rs`: level content, the rows of every Guardian item, the bases | unit |
| `scenario_tests::disc_guardian_s_scenario_converts_with_its_starts_flags_and_items` | disc (`$H3_ISO`) |
| `h3_store_import_tests::disc_guardian_imports_into_a_temp_store` (refused with no Halo 2) | disc |
| `h3_store_import_tests::disc_guardian_enters_and_builds_under_both_sandboxes` | disc, with a store holding Halo 2 extracted and Halo 1 imported (`$H2_TAGS`, default `<data>/tags`), linked into a temporary store |

## Not verified

- A round on Guardian in each sandbox: spawn, pick up a mapped weapon, score an objective, respawn.
- That the engine takes a netgame equipment entry naming a weapon or equipment tag directly with respawn time as written.
- Whether `beavercreek`'s first elements carry values Guardian should not have.

## Related

[import.md](import.md), [geometry.md](geometry.md), [asset-store.md](../h1/asset-store.md), [asset-store-levels.md](../h1/asset-store-levels.md).
