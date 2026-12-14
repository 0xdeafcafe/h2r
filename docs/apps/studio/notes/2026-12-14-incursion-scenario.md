# Incursion's scenario: a start pad and a play volume

Read 2026-12-14 at `7bdafc7e03`, from the code, the disassembly and the
disc's tag lists. Nothing was run: no build, test, game or Studio, so every
engine claim here is label E (read from the code) and the calls under
[Not verified](#not-verified) are what proves it.

Reproduce: `h2 graph build <iso> --db out/h2.db` for the call graph,
`h2 disasm 0x12000 1300000` for the text, `h2 tags <map>` for what a map
holds. The design is in
[editor-scenario.md](../editor-scenario.md#the-play-volume).

## Result

| Question | Answer |
|---|---|
| Does a soldier or a Warthog have a location off the built faces? | Yes, on any map `starter-map` builds: the space outside the brushes is open leaves of cluster 0 |
| What ended it at about 75 wu on `empty`? | Havok's world: the structure's world box grown by 64 wu, past which a body is deleted |
| What Incursion's template adds | `volume`, joined with the world box; `keep` and `roles`, base tags kept as closure roots |
| Volume | x -32 to 1312, y -224 to 224, z -32 to 160 (42 by 14 cells of 32 wu, 192 wu tall) |
| Base | `coagulation` for multiplayer, `05a_deltaapproach` for campaign, as `empty` |
| A location hook in the engine | not needed |

## What the engine does with no location

A location is the leaf, cluster and BSP an object's body holds (`+0x28`,
`+0x2c`, `+0x2e`). The point lookup is `0x11bed0` (entry B in
`sim-collision-bridge/src/bsp/point.rs`); a point in no leaf gives cluster
none.

| Research point | What it does with cluster none |
|---|---|
| `0xbf510` object locator | tries the bounding centre, then a volume search at the bounding radius (`0x1dde10`), then the origin; answers whether a cluster was found |
| `0xb8600` connect to map | sets body flag bit 18 (outside the map) and stores no location. An object that is not active and has flag bit 17 is deleted (`0xb8540`); otherwise it is deactivated (`0xb7300`), which for a biped, vehicle, machine, crate or creature removes the Havok body (`0x1c38a0`). Havok admission (`0x1c36f0`) and the AI's hook (`0x278f00`) run only when the cluster goes from none to valid |
| `0xb6d60` active test | false for a header cluster of none unless flag bit 1 holds |
| `0xe3700` from the biped update `0xdd360` | outside game mode 2, a biped outside the map with no player is damaged and deleted |
| `0x14d8b0` players after the tick (`sim-players/src/system/after.rs`) | skips the BSP switch volumes for a unit outside the map |
| `0x1e13f0` AI | a unit outside the map is not a valid target |
| `0x2cbf0` scene record writer, `0x31c80` dynamic lights | read bit 18 when listing what is drawn and lit |
| `0x1689b0`, `0x16b500` collision query filters | skip objects outside the map |
| `0x1d87b0`, `0x1cf520`, `0x278370` physics | choose constants and callbacks by bit 18 |

`0x11bed0` has 41 call sites and the point to leaf lookup `0x14a280` has
26 (sound, lights, visibility, effects, AI, collision queries), so a hook
that invents a location would have to answer all of them the same way.
The deactivation at `0xb8600` matches a Warthog seen with no physics
component and no entity outside a level's BSP.

Not settled by reading: what removes a multiplayer soldier outside a
level's BSP. The delete at `0xe3700` is skipped in multiplayer.

## Why a built scenario needs no hook

```
collision_build: a side with no solid is an open leaf  -> every point off the pad has a leaf
h1_convert Structure::write: every leaf in cluster 0   -> that leaf has a cluster
content_kit kit::world_box: faces + 1 wu, or `volume`  -> Havok's world is that box + 64 wu
```

| Step | Code |
|---|---|
| Open leaves reach to infinity outside the brush solids | `collision-build/src/tree.rs` |
| One cluster holds every leaf | `h1_convert::structure::Structure::write` |
| The world box is the drawn faces' box and 1 wu, joined with the play volume | `content_kit::stage::kit::world_box` |
| Havok's world is the box at `sbsp +0x1ec` grown by 64 wu; six border phantoms delete a body that enters one, except in game mode 4 | E: `0x1c2d9b`, `0x2784c0`, `0x2789f0` ([geometry.md](../../../games/h3/geometry.md#world-bounds)) |

So the limit on `empty` is the world box (x and y within 11.24, z -1.16 to
1), not the location: a body lives to about 75 wu from the origin and 65 wu
up. `volume` moves that limit.

## Volume

| Axis | Volume | Bodies live to | Why |
|---|---|---|---|
| x | -32 to 1312 | -96 to 1376 | 40 cells east of the pad for five places of 8 cells, and a cell of margin each end |
| y | -224 to 224 | -288 to 288 | a place of 6 cells to either side of the line, and a cell of margin |
| z | -32 to 160 | -96 to 224 | a patch's 128 wu of relief above the pad's plane, 32 wu of air, 32 wu below |

| Limit | Value | Binds? |
|---|---|---|
| A brush | 20.48 wu a side (`forge-shapes`) | no: no floor is built |
| A template point | finite and under 10,000 (`template::finite`) | no |
| A patch cell index | within 3,125 (`world.patch.set`) | no |
| Patches live at once | 256 | yes: 256 of the volume's 588 cells |
| Havok broadphase | 16-bit endpoints over the world and its border (`sim-havok/src/broadphase.rs`): about 0.045 wu a step in x at this size | not read as a limit |
| Leaves, clusters | one cluster, the pad's few leaves | no |

A fall off the laid ground ends at z -96, where the body is deleted; a
player respawns on the pad. A kill trigger slab (`scnr +0x230`) under the
ground would end it sooner; the template writes none. The vehicle floor and
ceiling stay 0 (none), so a flying vehicle can leave through the top and be
deleted. The cluster's own bounds stay the pad's; Forge reads those
(`forge_build::placement::world_bounds`), so a Forge session on this map
places on the pad only.

## Tags

One base a build: `content_kit::stage::map::build_over` walks the closure
of its roots over one map's tags, and a root the base lacks is an error.

| Need | From | Mechanism |
|---|---|---|
| Soldier, battle rifle, Warthog | base | the biped and the placed items are roots |
| Ghost, Scorpion | base | `multiplayer.keep` |
| The scenario's sky | base | `multiplayer.sky` |
| `ground.grass`, `ground.rock`, `cliff.rock` | base, picked by tag name | `multiplayer.roles` |
| `ground.dirt`, `ground.sand`, `ground.snow`, `road.dirt` | no shader on the base | a donor map |
| Covenant infantry with weapons | no `char` on a multiplayer map | donors, by the firefight kit |
| Phantom, Pelican, drop pods | donors `03a_oldmombasa`, `05a_deltaapproach` (`firefight-kit/src/builtin/ensure.rs`, `SHIP_DONORS`) | `firefight_kit::transplant` over the extracted tag tree (`h2 tags extract`) |
| A second and third sky | each multiplayer map holds one | a donor; the scenario's skies block holds the one the stage names |

Everything kept is in the built map: `starter_map::build::place` refuses a
map that lacks a kept tag, so nothing is looked for at run time. The base
also holds a Banshee, a Wraith and a Spectre; `keep` takes one more line
for each. `starter-map` has no donor step: a donor's tags reach a built map
only through the firefight kit's second stage
(`firefight_kit::ground::build_with`).

The role picks are by tag name alone. No code resolves a `role:` material
against `roles`; a patch names `shad:<tag path>` itself.

## Firefight

| The kit needs ([firefight.md](../../../formats/firefight/firefight.md), "The kit") | On this scenario |
|---|---|
| Sectors from walkable BSP collision (`pathfind::generate`) | the pad only |
| Five drop zones off the starts and two bases, each with a path to both bases, or `ff_drop`, `ff_base`, `ff_cover` labels (`firefight-kit/src/nav.rs`) | refused: one pad has no room for them |
| Ship paths `ff_path_NN` and pod falls `ff_fall_NN` from zone columns over BSP collision | none off the pad |

Incursion places squads at points on live ground, so it needs of the kit
only its tags (the classes, a ship, the pods), the sixteen squad slots and
the class squads, with no zones. That is a kit mode that does not exist.
AI on a patch has no sectors and no firing positions, the same gap as "No
pathfinding" for the campaign squad.

## Lighting

| Thing | Lit by | Code |
|---|---|---|
| The pad | its lightmap, from the layout's sun and fill | `content_kit::stage::light` |
| A patch | the world's sun and the objects' ambient; no fog, shadow or reflection | `instance_draw::lighting("quick", ..)` |
| An object | the lightmap triangle under its centre (`0xd1850`, `engine::sim_lightmap::object::sample`), then the sky's lights, the sky colour as the fallback | `engine/src/sim_lightmap/object.rs` |

Off the pad no lightmap triangle is under an object, so it takes the
stage sky's lights (the layout's sun) or the default.

## Proved by test

| Claim | Test |
|---|---|
| The world box is the faces' box and 1 wu, a volume widens it, a bad volume is refused | `content-kit` `the_world_box_is_the_faces_box_and_a_play_volume_widens_it` |
| The built pad's world box is the volume | `starter-map` `the_world_box_of_the_built_pad_is_the_volume` |
| The volume is on the lattice and holds five places and a patch of relief | `the_volume_is_on_the_lattice_and_holds_five_places_and_a_patch_of_relief` |
| Spawns, items, the start and the squad are on the pad | `everyone_starts_on_the_pad` |
| `keep` and `roles` are well formed, each kept once | `the_kept_tags_are_the_vehicles_the_sky_and_the_role_shaders`, `a_kept_tag_is_a_group_and_a_path_named_once` |
| A place outside the volume is refused | `a_place_outside_the_volume_and_a_volume_that_is_no_box_are_refused` |
| The other templates build and key as before | `the_other_templates_have_no_volume_and_keep_nothing` |

The tests are written and not run.

## Not verified

Each needs the game. `<id>` is the object a `sim.spawn` answers.

| Point | Call | Expect |
|---|---|---|
| The map builds and lists | `h2 studio map.templates '{}'`, `h2 studio map.new '{"name":"Front","kind":"multiplayer","template":"incursion"}'` | four starters; `holds.modes` `["slayer"]`, a `map_id` |
| It boots | `h2 agent maps.load '{"map_id":"<map_id>"}'` | a Slayer game, the player on the pad |
| Open leaves give a location (any map from `empty` shows it) | `h2 agent world.patch.set '{"patches":[{"id":"far","at":[1,0],"z0":0,"flat":0}]}'`, `h2 agent sim.spawn '{"tag":"vehi:objects\\vehicles\\warthog\\warthog","pos":[48,16,2]}'`, `h2 agent world.raw '{"id":<id>,"parts":["object","physics_component","entity"]}'` | body `+0x04` bit 18 clear, `+0x2c` cluster 0, a physics component and an entity |
| The world box is the limit (on `empty`) | the same at `at: [3,0]`, `pos: [112,16,2]` | the Warthog is deleted within a tick |
| The volume lifts it (on the incursion map) | the same at `at: [40,6]`, `pos: [1296,208,2]` and at `at: [-1,-7]`, `pos: [-16,-208,2]` | the Warthog rests on the patch with an entity |
| A soldier walks there | `h2 agent sim.state.set '{"pos":[1296,200,2],"exact":true}'` | the player stands on the patch and is not killed |
| A fall is caught at z -96 | `h2 agent sim.state.set '{"pos":[640,100,-20],"exact":true}'` with no patch under it | the unit is deleted near z -96 and the player respawns on the pad |
| Havok takes a world of 1472 by 576 by 320 wu | `h2 agent havok.bodies '{}'` after the spawns above | the bodies are listed, none in a border phantom |
| The role shaders draw on a patch | `world.patch.set` with `"materials":["shad:<a path of multiplayer.roles>"]`, then a screenshot | the patch draws with the base's ground |
| The kept tags are loaded | `h2 agent sim.spawn '{"tag":"vehi:objects\\vehicles\\scorpion\\scorpion","pos":[4,4,1]}'` | an object, no missing tag |
| The far plane shows a patch 1300 wu away | a screenshot from the pad along +x with patches at `at: [20,0]` and `at: [40,0]` | which of the two is drawn |
| Object and patch lighting off the pad | a screenshot of the Warthog on the far patch | lit by the sun, not black |
| The firefight kit on the built map | the kit's ground build over the map | refused for its drop zones |
