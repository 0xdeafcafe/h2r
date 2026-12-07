# Halo 1 multiplayer maps in the Halo 2 engine (design)

Status: **Partly built.** The owner has confirmed converted maps in the game. Each section marks what is **Built** and what is design only. `h2 import halo1` converts each map's assets and level into the tag store; the game builds the level for the sandbox in force when it loads ([asset-store.md](../asset-store.md)). The rules are those of [campaign.md](../campaign/campaign.md): Halo 2's engine runs physics, AI, rendering and game types; Halo 1's health bar and shield model come with Halo 1's sandbox. Both sandboxes keep Halo 1's health packs, overshields and active camouflage.

The import reads the user's own disc (`disc/halo1.iso`). No map bytes, tag dumps or extracted assets are in the repository; tests use invented data, or read real maps at run time in `#[ignore]` tests (`H1_MAP_DIR`, a folder of maps as stored on the disc).

## Goal

- Halo 1's multiplayer maps appear in Halo 2's multiplayer map list and
  play with Halo 2's game types.
- **Setting `game.sandbox`: Native (the map's own, Halo 1) / Halo 1 /
  Halo 2 / Halo 3 / Custom (HUD, weapons, vehicles and bipeds one by one)** ([asset-store.md](../asset-store.md), "Settings").
  - **Halo 2:** Halo 2's weapons, vehicles, bipeds, health and shields.
    Halo 1's weapon and vehicle spawns take their roles' Halo 2 rows
    (`content/core/sandboxes/halo2.sandbox.yaml`).
  - **Halo 1:** Halo 1's weapons, vehicles and biped, converted to Halo 2
    tags and running on Halo 2's physics, with a health bar and health
    packs from the health subsystem ([campaign.md](../campaign/campaign.md) §6).
- It is chosen per game, on the pregame screen next to the map and game
  type options, and applies at the map's next load with no restart.

## Pipeline

```
disc/halo1.iso ─▶ <mp map>.map (cache v5, zlib)
                    │  h1-map: header, index, scenario MP parts, sbsp
                    ▼
            Halo 1 data (in memory)
                    │  h1-convert, h1-objects, h1-assets: per part, Halo 1 → Halo 2 tags
                    ▼
   tag store: halo1\ assets + the level's scenario and BSPs, <store>/halo1/levels/<map>.toml
                    │  on load: closure through the sandbox table, build (level_sandbox)
                    ▼
   image for (level, sandbox) ─▶ the vfs level backend ─▶ guest content offer
```

## Halo 1 data read (**Built**)

`crates/games/h1-map`, verified on beavercreek and carousel
([map-format.md](../assets/map-format.md) has every layout and its
evidence): the scenario's skies, player starting locations, netgame flags,
netgame equipment, vehicle placements and palette; item collections; each
BSP region's header and `sbsp` root; the collision BSP; and the render
geometry (lightmaps, materials, compressed vertices, triangles).

## Collision (**Built**)

`h1_convert::collision::convert` turns the Halo 1 structure collision BSP into Halo 2's (`tags::collision::Bsp`). Planes and vertices are copied bit for bit and every index re-encoded; an index that doesn't fit, a surface ring over 64 edges, a 3D tree deeper than 128 nodes or a 3D node with two parents is refused by name (`collision::check_bounds`). Each scenery placement there from the start whose object has a collision model is merged into the level's BSP (`h1_convert::scenery_collision`): each level leaf the piece's solid reaches gets its own copy of the piece's tree cut to that leaf's cell, so the level stays a tree.

A copied leaf keeps only the references its cell needs: one whose 2D tree reaches surfaces the cell does not gets a reference straight to each surface it does (at most `scenery_collision::DIRECT_MAX`). The placed object's bounding centre is kept open in a 0.1-unit cube (`scenery_collision::POCKET`), so the engine finds its location there (`0x000bf510`) instead of with the volume search at its bounding radius. A level whose objects with a solid centre would still make more than `collision::MAX_PLACEMENT_SURFACE_TESTS` surface tests in those searches is refused, naming the worst placement (`convert::halo1::check_placement_searches`, modelled by `collision::sphere_walk`). The structure's MOPP is built over the result (`structure_mopp`).

Halo 2's `sbsp+0x14` layout, the round-trip proof, the merge (moving a BSP, gate boxes, room, limits) and its tests: [reference](notes/2026-12-05-multiplayer-reference.md#collision-built).

## Halo 2 sandbox rows (`content/core/sandboxes/halo2.sandbox.yaml`)

A Halo 1 placement takes its role's row in the Halo 2 sandbox file
([asset-store.md](../asset-store.md), "The sandbox table"):

| Halo 1 | Halo 2 | Why |
|---|---|---|
| Assault rifle | SMG; the battle rifle in precision variants | The user's rule, below |
| Pistol | Magnum | Same slot; the user's choice |
| Plasma pistol | Plasma pistol | |
| Plasma rifle | Plasma rifle | |
| Needler | Needler | |
| Sniper rifle | Sniper rifle | |
| Rocket launcher | Rocket launcher | |
| Fuel rod gun (plasma cannon) | Rocket launcher | Halo 2's multiplayer has no fuel rod |
| Shotgun | Shotgun | |
| Flamethrower | Shotgun | Close-range role; Halo 2 has none |
| Frag grenade, plasma grenade | Same | |
| Overshield, active camouflage | Halo 1's, converted | Native Halo 2 powerup types |
| Warthog, Ghost, Scorpion, Banshee | Same | ([Vehicles](#vehicles)) |
| Rocket warthog | Gauss warthog | The user's decision |
| Health pack | Halo 1's, converted | The engine has a native health pickup (type 5) |
| Ammo pickups | Dropped | Halo 2 has no ammo pickups |
| Double speed, full-spectrum vision | Dropped | Unused on Xbox maps |

**Precision variants (the user's rule).** A Halo 1 assault rifle spawn is
the SMG by default and the battle rifle when the game variant is a
precision one: its primary starting weapon is the battle rifle, carbine or
sniper rifle. The sandbox file holds it as a `when: precision` row.

`boot::precision` swaps the items at game start, in guest memory only, from the package manifests' `precision = [{ from, to }]` table. Activation address and details: [reference](notes/2026-12-05-multiplayer-reference.md#precision-swap-at-game-start).

## Bot shotgun range (Built)

The Halo 1 sandbox carries over the first barrel's projectile damage range, which the bot reads through its weapon profile reader; the Halo 2 sandbox uses Coagulation's shotgun. The same round gate applies to both sandboxes and retail Halo 2 maps ([Bots](../../../live/bots/bots.md#multiplayer-round-start-built)). Figures and the `weapon_range_disc` test: [reference](notes/2026-12-05-multiplayer-reference.md#bot-shotgun-range-built).

## Placements plan (**Built** as `h1_convert::placements`)

`plan_map` turns a Halo 1 map's multiplayer parts into Halo 2 sandbox
records, and lists everything it leaves out:

| Halo 1 | Halo 2 |
|---|---|
| Player starting location | Starting location: position, facing, team. Halo 1's per-spawn game types are dropped (Halo 2 has no field for them; decided) |
| CTF flag (per team) | CTF flag spawn and CTF flag return at the same place (Halo 1 uses one point for both) |
| Oddball | Oddball spawn |
| Teleporter from / to | Teleporter source / destination, channel in the team field |
| Hill flag | Hill marker (hill number in the team field) |
| Race track | Race checkpoint (flag type 6), its index in the team field; an index past 31 is dropped ([race.md](race.md)) |
| Race and CTF vehicle points, Vegas bank | Dropped: no Halo 2 flag reads them |
| Netgame equipment | Item spawn of the item collection's first item's Halo 2 role (table above), with its respawn time and its game types as Halo 2 slots ([Game-type slots](multiplayer-vehicles.md#vehicles)) |
| Vehicle placement | Vehicle spawn by its palette entry's role, in the game types its map places it ([Game-type slots](multiplayer-vehicles.md#vehicles)) |

`resolve` picks the base map's item collection (`itmc`) or vehicle
collection (`vehc`) for a role by the words in its name. **V:** on
beavercreek and carousel every spawn is placed and every item spawn is
either placed or one of the known gaps (health packs, ammo,
`the_halo_2_sandbox_plan_of_each_map`).

## Placements onto the base (**Built** as `h1_convert::apply`)

`apply` writes a plan into a base map's scenario through `scenario-edit`
(without its egui panel): it removes the base level's object placements
(scenery, vehicles, equipment, weapons, machines, sound scenery, crates),
replaces every starting location, netgame flag and netgame equipment entry
with the plan's (each a copy of the base's first entry, so unset fields
keep retail values), and reports item roles the base has no collection
for. `scenario_edit::save::write_patched` then writes the map; blocks that
grow go to the end of the metadata. Item and vehicle spawns share the
netgame equipment block, which the engine holds to 255 entries (retail
100; [netgame-equipment.md](../../../engine/engine/netgame-equipment.md)): a level
with more is refused before its objects convert, naming the block, both
counts and the limit (`convert::halo1::spawn_room`). Ice Fields' 106 items and 24 vehicles
fit. Proof, the netgame flag kinds, trigger volumes, light fixtures, the emptied lights and decals: [reference](notes/2026-12-05-multiplayer-reference.md#applying-the-plan-proof-flags-triggers-lights-decals).

## The converted structure BSP (**Built** as `h1_convert::structure`)

Moved to [Halo 1 multiplayer: the converted structure BSP](multiplayer-structure.md#the-converted-structure-bsp-built-as-h1_convertstructure).

## What the engine reads

Static reading of the retail XBE (every load of the active BSP pointer `[0x4e0348]` and lightmap `[0x4e0344]`). Three results matter:

- **The structure needs Havok MOPP code at `sbsp+0x1e0`.** An empty block faults at BSP activation, and nothing builds one at run time, so `mopp::build_structure(&bsp)` writes it offline ([mopp.md](../../../formats/mopp/mopp.md)).
- **Every other root block the engine indexes unchecked needs minimal content** (one element, or the converter's real data): collision materials, leaves, visibility, sound clusters, audibility and others.
- **The `ltmp` must exist**: the structure renderer reads it with no null check.

Per-field minimal content with its XBE evidence, the MOPP code layout and the lightmap minimum: [reference](notes/2026-12-05-multiplayer-reference.md#what-the-engine-reads).

## Converting a map (**Built**: `h1_convert::convert`, `h2 h1 convert`)

Moved to [Halo 1 multiplayer: converting a map](multiplayer-convert.md#converting-a-map-built-h1_convertconvert-h2-h1-convert).

## Halo 1 options (**Built**, tests only: `boot::h1_options`, `boot::h1_options_row`)

The "Sandbox" row and `game.sandbox`: [asset-store.md](../asset-store.md), "Settings".

## Vehicles

Moved to [Halo 1 multiplayer: vehicles and what is not placed](multiplayer-vehicles.md#vehicles).

## What isn't placed, and why

Moved to [Halo 1 multiplayer: vehicles and what is not placed](multiplayer-vehicles.md#what-isnt-placed-and-why).

## Open items

- **Root blocks the engine read doesn't settle.** Every multiplayer map uses blocks the converter writes empty at `+0x4c` and `+0x1d0`; the disc survey of all 12 maps is in the [reference](notes/2026-12-05-multiplayer-reference.md#open-items-root-blocks-the-engine-read-does-not-settle).

- **Precision variants.** A game run should show the battle rifle on Blood
  Gulch's assault rifle spawns in a BR-start variant and the SMG in Slayer.
- **Predicted resources on converted object models.** Prediction only prefetches; a converted object keeps its template's list, so the cost is a possible first-frame hitch, not a missing model. Addresses: [reference](notes/2026-12-05-multiplayer-reference.md#open-items-predicted-resources-on-converted-object-models).

## Importing (**Built**: `h2 import halo1`)

Every Halo 1 multiplayer map on the disc goes into the tag store through
`h2 import halo1`, and through `h2 play` itself when the disc is there
([asset-store.md](../asset-store.md), "Import CLI"):

1. Put your Halo: Combat Evolved disc image next to the Halo 2 one as
   `halo1.iso` (`disc/halo1.iso` beside `disc/halo2.iso`).
2. `cargo h2 play disc/halo2.iso`. The first start imports the disc:
   assets once, then each level's entry under `<data>/tags/halo1/levels/`.
3. Each multiplayer level is one map in the list, named by its scenario
   (`bloodgulch`). `game.sandbox` picks the sandbox it is built for; the
   pregame screen changes it per game, from the map's next load.

`--no-halo1` and `H2_HALO1=0` skip the import before boot.

## On the stats site and in the viewers (**Built**: `cli::live_halo1`)

`h2 live assets extract` (and `h2 play --live-local`) draws every converted
map, multiplayer and campaign, like a Halo 2 map: geometry, sky, the five
views and a preview, keyed by the name the game reports (`h1_<map>`, or
the campaign level's), so live games and recordings on them plot on their
map ([live-art.md](../../../live/live-server/art/live-art-viewer-packs.md#halo-1-maps)). The manifest marks
them `"game": "halo1"`; the site labels them Halo 1, names them from the
manifest, and does not call a converted map "modded" or its geometry
changed.

## The setting and the map list (**Built**)

- **Rows:** `game.sandbox` (the preset: `native` / `halo1` / `halo2` /
  `halo3` / `custom`), `game.sandbox.hud`, `.weapons`, `.vehicles`,
  `.bipeds` and `.gameplay` (each `native` / `halo1` / `halo2` / `halo3`),
  each a `settings::Def` in `game_core::setting_defs`, on the "Sandbox" page
  the Game Setup dialog opens ([asset-store.md](../asset-store.md), "Settings").
- **Packaging:** `game_core::new_maps` registers one content offer per
  multiplayer level of the store with a `patch.lvl` record for 1.0, and
  its path with the vfs level backend (`sandbox::level_paths`).
- **Where the choice happens:** the setting selects the sandbox at boot;
  the pregame screen can change it, and the level backend builds for it on
  the map's next open.
- **Names:** a level's map is its scenario's basename (`bloodgulch`), listed
  under that name. A name a disc map has (Halo 1's
  `beavercreek`, Halo 2's Beaver Creek) stays the disc's: that level is
  left out of the list.
- **In the map select:** a store level's offer is listed under **Halo: CE**
  ([map-select.md](../../../extensions/game/map-select.md)).
- **Identity:** one list ID per level, from its stem; the image's
  `LevelId` differs per sandbox.

## Halo 1 sandbox (**Built**: `convert::halo1`, `h1_objects::sandbox`)

Moved to [Halo 1 multiplayer: sandbox and converted structure](multiplayer-sandbox.md#halo-1-sandbox-built-converthalo1-h1_objectssandbox).

## What only a game run can prove

- that the engine loads a converted `sbsp`/`ltmp` and the player stands on
  the converted collision;
- that spawn points, flags and weapons land where the Halo 1 map had them;
- that the map is listed and starts from the multiplayer lobby.

## What's left

| Item | State | Where |
|---|---|---|
| Per-map collision maxima | Not measured over the disc | `collision::check_bounds` |
| Netgame flag kind names (`H2Flag::raw`) | Fit the disc, not confirmed from engine code | `h1-convert/tests/h2_scenario.rs` |
| Root blocks `+0x4c`, `+0x1d0` | Written empty; no engine reader found | `structure.rs` |
| Precision variants | BR on assault-rifle spawns in BR-start variants, SMG in Slayer: needs a game run | `boot::precision` |
| Game-run proof | Converted `sbsp`/`ltmp` loads, spawns land, map listed and starts from the lobby | game run |
| Live Blood Gulch gaps | Scorpion/Ghost view-angle draw, island solve, detached weapons | [multiplayer-vehicles.md](multiplayer-vehicles.md) |
