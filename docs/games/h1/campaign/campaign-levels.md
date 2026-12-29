# Halo 1 campaign: the ten levels

Scenario export and map assembly for the ten [campaign](campaign.md) levels.

## 9. Campaign scenarios from exported tags

`h2 import halo1` converts each level (`h1_campaign::convert_set`, then
`h1_convert::level::to_loose`) into the tag store as loose tags plus a level
entry `<data>/tags/halo1/levels/<stem>.toml`
([asset-store-levels.md](../asset-store-levels.md)). The game opens it as
`maps\<game>_<stem>.map` (`maps\halo1_a30.map`, the basename of the start record's scenario path, `StoreLevel::open_scenario`); the vfs level backend builds the
map on open. The scenario path is `scenarios\solo\<level>\<level>`, as the
start record names it. The picker lists a level when the store has it
(`game_core::campaigns::installed`).

### Built from scratch

Campaign and multiplayer use `h1_convert::level::new_set` to reserve the
exported gameplay keys before allocating a new scenario. For campaign,
`scenario::fresh_root` starts an empty `0x3e0` root. Each source BSP gets
a new `sbsp` and `ltmp` in Halo 1 order so that BSP switches, AI zones
and placements keep their indices.

A BSP with a cluster past one section's `u16` indices takes the wide
render path on its own: its clusters go into a render-only `wgeo` tag
for its scenario slot (the Halo 1 BSP index), the `sbsp` keeping the
part tables (`h1_campaign::structure::Prepared::write_wide`; the path is
the multiplayer converter's,
[multiplayer-structure.md](../multiplayer/multiplayer-structure.md)).
The BSP's notes say which path it took and why. A collision BSP past a
`u16` field is refused by name (`h1_convert::collision::past_u16`): the
campaign's pathfinding (`pathfind::generate`) and instanced geometry MOPP
(`Instances::level_mopp`) read the `u16` form. A multiplayer level takes
the wide form instead.

### Placed bipeds

`scenario::write_biped_placement` copies the body vitality at `+0x48`
and the dead bit at `+0x4c` into the Halo 2 biped placement at `+0x4c`
and `+0x50` bit 0. Zero vitality leaves a living unit at its default.
The dead bit applies both at map load and on scripted creation, regardless
of which sandbox supplies the body. On a30 this keeps the Marines around
the wreck and the scripted `dead_marine_1` through `dead_marine_3` dead,
while the Warthog crew spawn alive.

### Scenery across BSP switches

`scenario::scenery_origin` assigns automatic, unnamed scenery to a BSP
when the placement point falls inside exactly one structure's world bounds.
The placement keeps its scenario index. Named objects, scripted placements,
and points outside or shared by multiple bounds keep origin `-1` so that a
switch cannot remove a script target or a shared prop.

The Xbox placement passes at `0xd59f0` and `0xd5a70` use the origin at
`+0x2c` with the default placement policy at `+0x30`. The BSP pass at
`0xd57ea` checks that origin against the active structure. This leaves room
in the object pool for the player and insertion Pelican on c10 while the
second swamp and interior scenery stay unloaded. The level report test
`converted_campaign_scenarios_read_through_the_tag_definitions` checks
the six BSPs with `H1_LEVELS=c10`.

### Solid scenery

`h1_campaign::structure::scenery` builds collision-only instances in each
structure containing a permanent placement. The crashed lifepod on Halo
keeps its hull because scripts use its name only as the parent of
`objects_attach` calls. A second use as a child or a target rules it out.
Bulk creation or destruction by substring rules out every named placement.

The original starts at `pod_of_death` sit below the cabin floor. Halo 2
rejects both at its standing clearance check. The hatch also catches
the top of a standing Halo 2 biped.

For a solid pod, `scenario::hatch_start`
moves the two starts along the aisle to the open end. They retain their
order, spacing and facing in every sandbox. The hull, bodies and script
attachment points stay in place.

Other named targets, conditional placements, explicit permutation requests,
animated or movable objects,
breakable surfaces and objects with vitality or switchable damage states
stay out of the static geometry. Coincident copies of the same object
share one contact shape. Each structure loads its own instances at a BSP
switch.

`tag_writers::instances` writes a reusable collision BSP per shape, its
physics slot, the placements and the MOPP keys for the structure and
each intersecting cluster. `Pose::placement` turns the axes by yaw, pitch
and roll in that order. The collision material keeps the source substance.
Halo 1 character and vehicle movement includes these instances through
`h1_sim::structure`.

The scenario object draws the model and retains its AI pathfinding spheres.
`sim_ai::path::obstacles` uses those spheres for local steering. The
generated pathfinding has one reference per instance and keeps its sectors
on the terrain.

For single-region scenery with matching render and
collision choices, the source row selects a stable shape. The placement
names its `hlmt` variant at `+0x34` and the collision instance uses that
same permutation. The level report test with `H1_LEVELS=a50` checks both
the landing rock's query paths and the redrock variants.

### Campaign gameplay tags

`TagRepo::gameplay` selects campaign variants from the exported
`single_player_shared` resource index. `h1_objects::base::Base::from_repo`
provides the object definitions, material names and shader library for
the BSPs, sky and objects. The roster names the exported generic character
and Sentinel style by key.

`h1-campaign/src/store.rs` reads the English index and text from the
campaign globals. The exporter stores each mission string list with its
own rows. The builder places them after the chosen sandbox's existing
rows and binds the player, hands and grenade types to the gameplay globals.

### Script translation

The importer reads the builtin tables from the two disc executables.
`Scripting::from_repo` observes the script tables in every distinct
exported Halo 2 `scnr` variant to recover missing builtin and external
global names. The campaign scenario receives the translated Halo 1 scripts,
placements, palettes and trigger volumes.

### What each layer writes

See the [layer table and placement sentinels](notes/2026-12-05-campaign-levels-reference.md#what-each-layer-writes)
and the [scenario field survey](notes/2026-12-05-campaign-levels-reference.md#built-from-scratch).

### Cutscenes on all ten levels

The default policy is `Cutscenes::Play`: the compiler keeps Halo 1's skip guards, a10 wakes its cryo tutorial, and look latches, controller layout and pitch come from the converted unit builtins. `Options::cutscenes` selects shorter diagnostic paths. Capacity, per-level cutscene notes and the proof tests: [reference](notes/2026-12-05-campaign-levels-reference.md#cutscenes-on-all-ten-levels).

### Waits on stubs

`waits_on_stubs` (h1-campaign disc test) counts per level the `sleep_until` and `if` conditions that read a stubbed builtin nothing handles; what is left sits in tutorials and two branch conditions. The stub-to-reading table and the lean ladder: [reference](notes/2026-12-05-campaign-levels-reference.md#waits-on-stubs).

### Engine caps and unchecked indices

The retail engine caps squads (335) and groups (100) and indexes flags, camera points, titles, device groups and `unit_open`/`unit_close` targets unchecked, so the converter omits or stubs calls that would fault, and `vehicle_new` needs a physics model. Each cap with its XBE address and test: [reference](notes/2026-12-05-campaign-levels-reference.md#engine-caps-and-unchecked-indices).

### Proof

The ignored disc tests in `crates/games/h1-campaign/tests/` read both discs:
set `H1_ISO=disc/halo1.iso` and `H2_DISC=disc/halo2.iso`. The `level_report`
tests also read the extracted tag directory in `H2_TAGS`. Run them with
`--ignored --nocapture` and use `H1_LEVELS=a30,b40` to limit the levels.

| Test | Checks |
|---|---|
| `level_report::campaign_level_scripts_and_ai_resolve` (default b30) | converts the level as the import does (`h1_campaign::convert_set_reported`, scripts on) and prints its `Report`; no builtin or engine global compiled as missing, no call stubbed for unresolved level data, every script reference resolved, squads and zones written, and every Halo 2 builtin the compiled scripts call has a runtime body (a VM native, a Rust body in `sim_script::natives`, or a guest evaluator `engine::hs_runtime::runs_in_guest` allows), not a named gap |
| `ai_disc::campaign_ai_converts_reads_back_and_sits_on_generated_pathfinding` (a30, a10, b30) | the AI plan builds and reads back; a zone and squad group per encounter; ground firing positions on generated sectors; at most a tenth of starting locations off them; prints squads that spawn with no initial order |
| `object_sweep_is_clean_on_the_retail_base` (`tests/disc.rs`) | palette entries and AI characters resolve with data; each `hlmt` covers its render and physics model nodes; no root block retail always fills is empty |

Surveys: `tests/survey.rs`. Per-level counts: [notes/campaign.md](../notes/campaign.md).
The hunter is used on a50, b30, b40, c40, d20, d40; flood forms, carrier,
infection and monitor on c10, c20, c40, d20, d40.

## What's left

| Item | State | Where |
|---|---|---|
| Every level but a30 loading; a30 loading with relocated scenario, scenery, bipeds | unproven in game | disc tests only |
| The player as the cyborg with Halo 1 health | unproven | `h1-objects`, `game::health` |
| AI spawning (startup script, one-argument `ai_place`), actors on generated pathfinding | unproven | `h1_campaign::ai` |
| Scenery from the `scen` definition: draw at distance, lit, blocking via `coll` BSP physics | unproven | [tag-definitions.md](../../../formats/tags/tag-definitions.md) |
| Pelican, phantom-for-dropship, wraith, turret templates under Halo 1 models | unproven | `h1-objects` |
| BSPs past the third reached by `switch_bsp` and Halo 1's switch volumes | unproven | `h1_convert::structure` |
| Copied characters (hunter, flood, monitor), their sounds, lifepods flown by a30 recordings | unproven | `h1_campaign::ai` |
| Placement tail (`+0x34` on): zeros except the head | unproven | `h1_campaign::scenario` |
| Halo 2 decoders playing Halo 1 version-4 event streams; `custom_animation` binding a converted graph (node counts must match, E `0x001cb0d0`; [models-animation.md](../objects/models-animation.md), "Inheritance"); identified builtins' behaviour; dialogue sleeps lining up | unproven | cutscene disc tests |
| End-to-end sound disc audit and playback | pending | [sounds.md](../assets/sounds.md) |
| Waits left on stubs (tutorials, two branch conditions) | open | "Waits on stubs" |
