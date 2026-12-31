# Halo 3 scenario as a Halo 2 level

Status: Built (slice 6 of [import.md](import.md)). `h2 import halo3` writes the scenario as a Halo 2 `scnr` under `halo3\` and enters the level in `<store>/halo3/levels/<stem>.toml`. Guardian builds and plays under the `halo1` and `halo2` sandboxes (spawns, Slayer, items, HUD); scoring an objective and a respawn are not recorded as checked. Disc tier not run in full.
Code: `crates/games/h3-convert/src/scenario.rs` (`read`, `convert`), `crates/games/h3-import/src/h3_store_level.rs` (`level`). Tests: `h3-convert/src/scenario_tests.rs`, `cmd-h1/src/{h3_store_level_tests,h3_store_import_tests}.rs` (list: [notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md)).
Switch: none. The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

The multiplayer level's native sandbox is `halo2`. Items are Halo 2 tags spawned through multiplayer collections, and a `halo1` build swaps them by role. The gameplay tags come from the exported multiplayer set. Each placement or field omitted during multiplayer conversion is a named error under its Halo 3 tag's key.

```mermaid
flowchart LR
  scnr[Halo 3 scnr] --> read[scenario::read: starts, placements + palette tag + mp fields]
  read --> convert[scenario::convert]
  rows[sandbox rows: halo3 -> role -> halo2] --> colls[Halo 2 tag -> multiplayer collection]
  colls --> convert
  layout[Halo 2 record layouts] --> convert
  fog[content/halo3/levels/stem.toml fog] --> convert
  objects[object step: scenery, devices, crates, sky] --> convert
  bsps[structure step: sbsp, ltmp, centroids] --> convert
  convert --> put[halo3\ scnr in the store]
  convert --> errors[unmapped: named errors]
  put --> entry[halo3/levels/stem.toml, sandbox halo2, converted tag variants]
```

## Campaign insertions

The [campaign converter](campaign.md) builds a type-0 scenario from the selected insertion and its active structures. It links the source triggers, placements and script actions against the exported tags. The [mission descriptions](campaign.md#campaign-insertions) list which encounters and transitions are available.

Co-op keeps the four player starts (types 0, 1, 4, 4: Chief, Arbiter, two Elites). `campaign::write_starts` refuses an opening with fewer. Each start carries the converter's own co-op binding (`scenario::coop_start`): the signed word at `+0x2e`, after `player_type`, is the index of the scenario starting profile its seat applies (seat 0 the `chief_coop_initial` row, the others `-1`). One scripting point per seat in the `set_chief_crater` set names its role (`coop0_chief`, `coop1_arbiter`, `coop2_elite`, `coop3_elite`). `characters::h3_coop_seat_key` gives each seat's biped (Chief, the player Arbiter `dervish`, `mp_elite`).

At run time `h3_sim::coop_roster` registers a roster provider with the engine's co-op roster seam (`game_core::coop_roster`): a seat of a campaign level whose map holds those bipeds spawns as that biped, and the spawn and every respawn replace the profile passed to `UNIT_PROFILE_APPLY` with the start's bound one, read from the loaded scenario's starting locations (`+0x100`) and checked against its profile count (`+0xf8`). A map without the Halo 3 bipeds is left to the stock roster.

`squads::placed` checks the player count. The AI Arbiter squad appears only in solo play because seat 1 plays him in co-op. The Marines appear for at most two players. The encounter script checks difficulty separately.

### Sky parents and camera visibility

`scenario/sky_attachments.rs` joins automatic scenery to the sky's object
name. Both source indices include empty rows. Each binding requires one
unambiguous parent, matching active BSPs and a supported marker transform.

The object step confirms a binding only after the composed sky is stored.
Only those confirmed scenery indices leave the ordinary placement block.
Rows created or referenced by scripts and failed bindings stay on the
placement path.

Campaign scenarios compact the skies active anywhere along the route.
For each zone, the importer maps the PVS `visible_sky_indices` through
that same palette in source BSP and cluster order.

A skyless cluster keeps `-1`. Extra render clusters inherit their source cluster's camera sky.
The Halo 2 structure writer stores that index at cluster `+0x6e`.

## What a placement becomes

`scenario::read` takes each placement with its palette tag and multiplayer fields (`game_engine_flags`, team, spawn order and time, abandonment time, boundary shape, teleporter channel) and each `player_starting_profile`. `convert` writes a fresh root (`scenario::fresh_root`, type 1) and:

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `player_starting_locations` | starting location `+0x100` | only on a level that places no respawn point: position, facing, BSP; team neutral. Halo 3's matches spawn at the placed points, and the list is left over from before the level was finished (Construct's stand in its walls) |
| scenery `objects\multi\...\respawn_point`, `respawn_point_invisible` | starting location | position, facing, team, BSP; teams 0 to 7 and neutral are kept, by colour (below) |
| scenery `<mode>_initial_spawn_point` | starting location | as above; the mode's game type; initial spawn only |
| crate `ctf_flag_spawn_point`, `ctf_flag_return_area` | netgame flag `+0x118` type 0, 1 | position, facing, team |
| crate `assault_bomb_spawn_point`, `assault_bomb_goal_area` | flag type 2, 3 | same |
| crate `oddball_ball_spawn_point` | flag type 4 | same |
| crate `territory_static` | flag type 10 | identifier = spawn order |
| crate `koth_hill_static` | flag type 11 + hill (0 to 7), one per corner | box 4 corners; round hill 8 on its radius |
| weapon, equipment, vehicle | netgame equipment `+0x120` | game-type slots from mode bits (`item_slots`), respawn and abandon time, pose, the item's collection |
| scenery, crates outside `objects\multi\`; machines, controls | scenery `+0x50`, crates `+0x328`, machines `+0xa8`, controls `+0xb8`, with palettes | the converted object ([objects.md](objects.md), "Placements") |
| each structure BSP's `environment_objects` (`scenario::read_environment_objects`, `h3_store_level::environment_objects`) | scenery, crates, machines or controls, by the palette definition's group | as the scenario's own; the quaternion becomes yaw, pitch and roll (`scenario::euler_of`); any other group (a weapon, a vehicle) is a named loss. One whose `unique_id` a scenario placement carries is that placement, made from it by the editor, and is not read again: all 1,997 on the disc are |
| sound scenery | sound scenery `+0xd8`, palette `+0xe0` | the converted `ssce`; volume, height, distance and cone bounds by Halo 3's override rule ([sound.md](sound.md), "Sound scenery") |
| `skies` | skies `+0x08` | the converted `sky ` ([objects.md](objects.md), "The sky") |
| first `player_starting_profile` | starting equipment `+0x128`, one entry | all 12 game-type slots; primary collection `+0x3c`, secondary `+0x44`, other three a null `itmc` (`scenario::starting`); none when neither weapon has a collection |

Starts, flags and items start as zeroed records of the size in `map::scenario_layout`. The converter writes the scenario's positions, directions and teams. Each item's collection determines its equipment class at `+0x14`.

A generic respawn with a zero mode mask admits all games. A restricted mask becomes groups of up to four starting-location types at the same position, with each mode in exactly one group. For example, High Ground’s mask 0x3fd excludes Slayer. Target training has no corresponding type, so the converter reports a target-training-only location as dropped.

The [rules host](../../formats/rules/rules-engine-host.md) checks each initial spawn’s game type and phase on a standard mode pick. A Slayer start and an Oddball start at nearly the same position remain separate records.

Guardian's red CTF flag spawn is a team 0 crate with palette `objects\multi\ctf\ctf_flag_spawn_point`; it becomes a type 0, team 0 netgame flag at its position and yaw.

Teams: Halo 3 numbers its teams red, blue, green, orange, purple, yellow, brown, pink and neutral (8); Halo 2's starting locations and netgame flags take red, blue, yellow, green, purple, orange, brown, pink and neutral (8). `scenario::h2_team` keeps each team's colour (green 2 to 3, orange 3 to 5, yellow 5 to 2; the rest the same number), so a free-for-all level's eight initial spawns, a territory's teams 2 and 3 and the like are kept. Only a number past 8 is a named error. The order is the repo's Halo 2 team order ([gametype-markers.md](../../formats/game-markers/gametype-markers.md), "Colours"); it has not been read off a retail scenario.

### Items: the sandbox rows

| Step | File |
|---|---|
| Halo 3 tag to role | `content/halo3/sandboxes/halo3.sandbox.yaml` (full `halo3\` path; `also` covers a second tag, the SMG under the automatic rifle) |
| role to Halo 2 tag placed | `content/core/sandboxes/halo2.sandbox.yaml` (`Sandbox::role_row`) |
| Shared Halo 2 collection to Halo 1 tag (`halo1` build) | `content/halo1/sandboxes/halo1.sandbox.yaml`, first Halo 2 row naming it (`workspace::sandbox::resolve`) |

The tag placed is a collection (`itmc`; `vehc` for a vehicle): the netgame equipment spawner `0x0015aad0` places only when the reference at `+0x58` is an `itmc` or `vehc` (E `0x0015ab03` to `0x0015ab46`, as `h1_convert::convert::halo1`), and starting equipment rolls collections (E `0x0019ef40`; retail Lockout's names `multiplayer\single_weapons\smg`). `h3_store_level::Collections` indexes the store's one-entry `multiplayer\` collections by entry tag; an item names the one holding its Halo 2 tag alone:

| Halo 2 tag | Collection |
|---|---|
| `objects\weapons\rifle\smg\smg` | `multiplayer\single_weapons\smg` |
| `objects\weapons\grenade\frag_grenade\frag_grenade` | `multiplayer\single_weapons\frag_grenades` |
| `objects\powerups\over_shield\over_shield` | `multiplayer\powerups\powerup_super_shield` |
| `objects\powerups\active_camouflage\active_camouflage` | `multiplayer\powerups\powerup_invisibility` |

Several collections can hold one tag when their entry's variant differs (the warthog: `single_vehicles\warthog` with no variant, `warthog_gauss` with `gauss`): `Collections::of` takes the sandbox row's variant (`Rows::halo2_variant`; the rocket warthog row names `gauss`) and picks the collection whose entry carries it, with no variant the one with none, else the one named for the tag's folder. The chaingun and troop warthogs place `single_vehicles\warthog` (the troop role is an alias of the warthog row), the gauss warthog `warthog_gauss`. A tag no collection holds, or several still hold after that, is a named error and the item is not placed.

A `halo1` build swaps each collection's entry by role, the entry's variant picking the role among those naming its tag (`workspace::sandbox_source` `swap_collection`, `Resolved::object_variant`), so the gauss collection's entry becomes Halo 1's rocket warthog and the plain warthog's the plain one; the swapped entry takes the Halo 1 row's variant, none. The import prints a `row` per item tag: role, Halo 2 tag, Halo 1 tag (the flamethrower maps to the shotgun). The `halo3` package offers the Halo 3 file as a sandbox: the import converts its weapons, equipment and vehicles, and a `halo3` build swaps each collection's entry to them by role ([weapons.md](weapons.md), [vehicles.md](vehicles.md)).

For multiplayer Spiker and Gravity Hammer pickups and starting equipment, `h3_store_level::check_weapon_port` checks the map's own export and variants. Each needs its world model, HUD, both first-person models and animation graphs, and every referenced tag and raw resource. The Spiker also needs its projectile. The Hammer needs the Halo 3 format marker, three hit effects and lunge damage.

Each complete export gets its own `halo3\multiplayer\single_weapons\` collection (`spike_rifle.itmc` or `gravity_hammer.itmc`). The entry names the Halo 3 weapon, so sandbox selection can distinguish it from a plasma rifle or energy sword.

A failed or incomplete export keeps Halo 2's shared plasma-rifle or energy-sword collection and its role, even when another map supplied a complete export. Reimport older multiplayer levels to generate the distinct collections.

| Halo 3 role Halo 2 lacks | Halo 3 tag | Under `halo2` and `halo1` |
|---|---|---|
| `weapon.mauler`, `.spartan.laser` | `excavator`, `spartan_laser` | shotgun, rocket launcher |
| `weapon.gravity.hammer` | `gravity_hammer` | Halo 2 uses the energy sword. Halo 1 prefers the Halo 3 Gravity Hammer with an energy sword fallback. |
| `weapon.spiker` | `spike_rifle` | Halo 2 uses the plasma rifle. Halo 1 prefers the Halo 3 Spiker and uses the Needler as its role fallback. |
| `equipment.grenade.spike`, `.firebomb` | `claymore_grenade`, `firebomb_grenade` | plasma grenade; the item step converts each as a grenade pickup of slot 2 or 3 (powerup type 6, grenade type 2 or 3, [weapon-sim.md](weapon-sim.md) choice 4) with a one-entry collection (`halo3\multiplayer\equipment\<leaf>`) the level names, which a `halo2` or `halo1` build swaps back to the plasma grenade and a `halo3` build places |
| `equipment.custom.powerup` | `powerup_yellow` | overshield (converted with kind 9, [equipment.md](equipment.md)) |
| `equipment.bubble.shield`, `.trip.mine`, `.power.drain`, `.instant.cover`, `.grav.lift`, `.flare`, `.jammer`, `.regenerator` | `objects\equipment\*_equipment` | `none`: a `halo2` or `halo1` build drops the placement; the level names the one-entry collection the import wrote (`halo3\multiplayer\equipment\<leaf>`, [equipment.md](equipment.md)) and a `halo3` build places it |
| `vehicle.turret.defender` | Snowbound's `cov_defender` | alias: `vehicle.turret.shade` |
| `vehicle.turret.shrine` | Shrine's `shrine_defender` | alias: `vehicle.turret.shade` |
| `vehicle.camera.security` | Cyberdyne's `security_camera` | `none` |

A vehicle whose Halo 2 tag no retail collection holds alone (the Covenant turret `c_turret_ap`, which every turret role resolves to) is placed through a one-entry `vehc` the import writes at `halo3\multiplayer\vehicles\<leaf>` (`arsenal::vehicle_collection`, called from `h3_store_level` before the collections are read). Every such turret is placed 0.05 units above its Halo 3 height (`scenario::stands`): Halo 2 seats a player only when nothing lies on the line from their middle to the vehicle's (`0xc92c0`), and Halo 3 sets the feet of Valhalla's and Avalanche's turrets just under the ground.

### Characters

A `char` describes an AI unit and its behaviour. A squad references the character palette through fireteam defaults or individual starting locations. Sierra’s [opening squads](campaign.md#opening-ally-squads) use the mission’s converted character definitions.

The `characters` rows of `halo3.sandbox.yaml` supply [converted bipeds](animation.md#campaign-units) to other campaigns. Their existing squads keep their AI.

Multiplayer keeps the palette references and squad counts in `CharacterUse`. The converter reports each unplaced character under its own key through `scenario::character_loss`. Creature flocks use a separate palette.

### Creatures and flocks

A `crea` is an AI-free creature: a sentinel, a bird, a butterfly or a fish. A flock (`flocks`) releases boids of one (`creature_palette_index`, an entry of `creatures_palette`) from its `sources` toward its `sinks`, steered by a `flck` tag (`flock_palette_index`). Halo 3 holds a flock in three tags; Halo 2 holds it in the scenario's `flocks` element alone (`scnr+0x350`, `0x84` bytes), which carries the `flck`'s numbers itself and names a `crea`. The scenario's `creatures` block places a creature too, by palette index.

| Part | Read | Becomes |
|---|---|---|
| `flocks` element + its `flck` | `Flock`, `Params` (`flocks.rs`) | one Halo 2 flock element ([`flocks::element`](../../../crates/games/h3-convert/src/flocks.rs)) |
| `creatures_palette` entry (`crea`) a flock names | `CreatureUse`, then `Creature` | a Halo 2 `crea` at its path, through `objects::convert_object_with` (`flocks::apply_creature`) |
| `trigger_volumes` a flock names | `Volume` | the same element in Halo 2's `trigger_volumes` (`+0x108`, same `0x44` layout), reindexed |
| `creatures` block | its count (the first word of the raw span `creatures_block` in `scnr.txt`) | one named loss when the count is not zero (`scenario::creature_placements_loss`) |

The Halo 2 flock element (the retail campaign's 31 flocks, in 03a, 03b, 04b, 05a, 05b, 06a, 06b and 07a, were read for it; `tag-defs-data` names only `+0x0`, `+0x1c` and `+0x32`, which the flock step reads, E `0x293b82`, `0x293b30`, `0x293bc0`):

| `+` | Field | From |
|---|---|---|
| `0x00` | `i16` structure BSP; the flock step runs a flock only when it equals the loaded BSP's index | `bsp_index` when it names a converted BSP, else 0 (`flocks::bsp_index`; a named loss) |
| `0x04` | `i16` bounding trigger volume | `bounding_trigger_volume_index`, the volume rewritten at its new index; `-1` when it names none |
| `0x06` | `u16` flags | Halo 3's `hard_boundaries_on_volume` (bit 1) as bit 0 and `flock_initially_stopped` (bit 2) as bit 1 (`flocks::halo2_flags`): Halo 2's two flags carry these names, and the retail values 0, 1 and 2 are the two bits. What the game does by each: [creatures-document.md](../../tools/scenario-edit/creatures-document.md#the-file) |
| `0x08` | `f32` ecology margin | `ecology_margin` |
| `0x0c` | sources, `0x1c` each: position, yaw, pitch, radius, weight | `sources` |
| `0x14` | sinks, `0x10` each: position, radius | `sinks` |
| `0x1c` | `f32` production frequency | mean of `production_frequency_bounds` |
| `0x20` | two `f32` scale | `scale` |
| `0x28` | `crea` reference | the creature's converted `crea` |
| `0x30` | two `i16` boid count; the second is the most objects | `boid_count` |
| `0x34` | 19 `f32` of steering: neighbourhood radius, avoidance radius, forward scale, alignment scale, avoidance scale, leveling force scale, sink scale, perception angle, average throttle, maximum throttle, position scale, position minimum radius, position maximum radius, movement weight threshold, danger radius, danger scale, random offset scale, random offset period (two) | the `flck` (`Params::halo2`) |
| `0x80` | string ID name | `name` |

The roles of the `0x34` numbers follow the order of the same parameters in Halo 3's `flck`, and are what Halo 2's flock step reads each for ([creatures-document.md](../../tools/scenario-edit/creatures-document.md#what-the-game-does-with-a-flock), E `0x294380`). It does not read a source's pitch, and nothing was found that reads the first of the two counts. The `crea` and `flck` layouts (`h3-map` `defs/crea.txt`, `flck.txt`) come from Assembly's Halo 3 plugins and are not proved on retail by a read beyond the disc test below.

A Halo 3 `crea` becomes a Halo 2 `crea` the way a scenery's chain does (`hlmt`, `mode`, `coll`, graph: [objects.md](objects.md)), its header object type 12, and `flocks::apply_creature` writes its body: flags and physics flags (the same bits in both games, `0x4c` and `0x33` on every retail flyer), team, motion sensor blip, turning, autoaim width, heights, radius, mass, the 12 ground and 11 flying numbers (same order, `+0x10c` and `+0x13c`), destroy-after-death time, and the living and dead global material by name with the index from the global materials. A spherical creature gets the sphere shapes every retail flyer holds (6 of 6): two living of the radius, three dead of 1, 1.35 and 1.7 times it, in the shape's `0x80` bytes with the runtime pointers zero.

The runtime runs flocks: `sim-ai` steps each flock of the scenario (`flocks::flock_update`, spawn rate at `+0x1c`, most objects at `+0x32`) and the guest functions behind it make and steer the boids.

Named losses, each under the tag or scenario it comes from (`h2 h1 store errors`):

- A flock whose creature did not convert, or whose `flck` did not read, is left out, naming the reason; the creature's own loss names why it did not convert.
- Flock flags `not_initially_created`, `flock_initially_perched`, `one_creature_per_source` and `scared_by_ai` (Halo 2's two flags are the ones above); `production_frequency_bounds` when its two ends differ (the mean is written); `enemy_flock_index`, `source_scale_to_0_radius`, `sink_scale_to_0_radius`, a source's `ground_source` flag, `bsp_index` and `cluster_index` (Halo 2's source has none).
- A flock's `bsp_index` that names no structure BSP of the converted level (negative, or past the last): written 0, because Halo 2's flock step skips a flock whose BSP is not the loaded one, so it would never spawn.
- A `flck`'s target numbers (`target_scale`, `target_distance`, `target_delay_time`, `target_kill_chance`) when set: Halo 2's flock has no target to chase.
- A trigger volume attached to an object (`object_name_index`, an `object_names` element whose type and placement index find the placement) is written in world space: its forward, up and position composed with the placement's position and yaw, pitch and roll (`flocks::ObjectFrame`, `Source::object_frame`), which is where it is while the object stays put. Named: an object of a kind that moves (biped, vehicle, weapon, equipment, machine, control); a volume on a node (the node's offset in the model is not applied); a tilted object (the yaw, pitch, roll order is not proved on a tilted placement); an object name that names no placement (the stored frame is written as it is). An object name of -1 is no attachment: the volume is in the world as stored, whatever node it names, and nothing is named. A volume index that names none is written `-1`.
- A `crea`'s team above Halo 2's sentinel (heretic, prophet, guilty), the suppress-ground-planes physics flag, flying flags, `climb_inflection_angle`, `airborne_reaction_time_scale`, `gravity_scale` (other than 1), impact damage, the metagame bucket, a material name that names no global material, and the shapes of a creature that is not spherical (Halo 3's pills).
- The `creatures` block's placements: its element layout is in neither our definition nor Assembly's plugin (three raw words) and no disc map has an element in it.

`scenario::read` (`read_creatures`) keeps the palettes with their uses, the flocks and the volumes; `read_flock_params` reads each `flck`; `convert` (`flock_blocks`) writes the flocks. The disc's flock maps: Construct (8 flocks of `fly_to_sink`, sentinels), Cyberdyne (4, cockatoo and other birds), Deadlock (1, elephantnose fish), Guardian (6, quadwing, glowbug, glowfly), Isolation (5, sentinels), Riverworld (6, butterflies, fish), Salvation (3, quadwing) and Zanzibar (5, seagulls); the other multiplayer maps have none. Disc test: `disc_creatures_and_flocks_are_read_and_named` (`h3-convert`, ignored, `$H3_ISO`) reads every `crea` and `flck` and writes it back to its bytes, then converts each map's flocks.

Whether the converted flocks fly in a Halo 2 build is not checked here; the flock step (`sim-ai` `flocks::flock_update`) spawns only when the flock's BSP is the loaded one, its definition has a spawn rate and a most-objects count, and a spawn timer and room allow it, and `flock_start`/`flock_stop` (script builtins) toggle the record's running byte. Halo 3's flags for a flock not initially created, perched, one creature per source and scared by AI are not mapped, so every flock is created. The jmad `z_position` loss is the skeleton node's Halo 3 pose helper and does not stop a bird from moving.

### Unmapped entries

Each is recorded under its Halo 3 tag's key and the level's stem (`h2 h1 store errors` lists them); the level does not reach those keys, so they refuse nothing. The list: [notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md), "Unmapped entries".

Direct campaign bipeds use the unit exported by this mission’s actor step: its squads’ units, then each Marine, Grunt, Brute, Jackal, Elite and Monitor it places by hand (`characters::placed_actors`).
The writer requires the matching `bipd`, writes the `0x60` placements and
`0x68` palette, and carries the variant, colours, vitality, dead flag and
player entry restriction. It reports other unit flags as losses.

For campaign placements, `scenario/campaign_objects.rs` keeps bits 0 to 3, 6 and 8.
The report names the omitted bits from the source scenario definition, keeps their
hex mask and identifies the destination group.

The environment locks (bits 4, 5, 7),
`store_orientations` (9) and `pvs_bound` (10) are a separate, by-design loss
(`BY_DESIGN_BITS`). Any other omitted bit is an error. A source `bloc` can appear here
as a `scen` when its collision has no solid cell. The placement keeps its
position, rotation and scale.

`node_orientations` holds the pose the editor's physics left an object in: one rotation
for each flagged node. The `store_orientations` flag alone does not establish that
rotations are present. A pose of the first node alone, turned by nothing, says what the
placement's rotation says and loses nothing (1,290 of the disc's 1,863). A pose that
turns a joint is a by-design loss with its node count (`POSE_WHY`).

### By-design differences

`h3_store_losses::is_by_design` identifies fields, zones and modes that have no counterpart in Halo 2. These differences appear in `losses.txt` and with `--verbose`. They do not add errors to `errors.txt`.

| Halo 3 | Why Halo 2 has none |
|---|---|
| respawn zone (`*_respawn_zone`, a spawn influence volume) | the spawn chooser weighs starting locations by position |
| `symmetric_placement`, and the asymmetric-only objectives | one objective set, the symmetric one |
| Juggernaut destination, VIP destination, Infection haven (`*_destination_static`, `infection_haven_static`) | no netgame flag type is mapped for them |
| starting grenade counts of the first `player_starting_profile` | starting equipment holds no counts |
| `production_frequency_bounds` of a flock | one rate; the mean is written |
| `placement_flags` bits past bit 0 (difficulty, environment locks, `create_at_rest`, `startup`), `spawn_flags` `unique_spawn` | no such fields |
| a campaign placement's environment locks (`lock_type`, `lock_transform`, `lock_name_to_environment_object`), `store_orientations` and `pvs_bound` | the locks bind the editor's copy to a BSP environment object whose type, transform and name the placement already holds; `store_orientations` only applies `node_orientations` (a loss of its own when it turns a joint); `pvs_bound` lists the object in its cluster's `pvs_bound_object_references`, and Halo 2 activates and draws each object by its own cluster |
| a placement's stored joint pose (`node_orientations`): 413 dead bodies, some hinged crates | a placement holds a place and a turn. A body lies as its own ragdoll falls, and a jointed crate starts in its model's pose |
| `objects\multi\box_*` and `wall_*` (sizes `m` to `xxxl`): `an invisible multiplayer area marker (...)` | on a multiplayer map, invisible boxes and walls Halo 3's game types attach rules to; no object or flag (`scenario::area_marker`). A campaign level's stop the player and are placed as crates (`scenario::is_unseen_wall`) |
| a projectile's physics model | it flies as a point |
| a skeleton node's `z_position` (`jmad`), a mesh's PRT stream (`Halo 2 has no PRT lighting`) | no Halo 2 animation reads a node's z; Halo 2's lightmaps are baked |
| a flock's target numbers, a flock source's `bsp_index` and `cluster_index` | Halo 2's flock has no target, and a source's position finds its BSP and cluster |
| a sound scenery `pill` volume | placed as a sphere, Halo 2's nearest |
| a placement that names no tag | an empty placement |
| a machine's dynamic rigid bodies, a creature's physics model | a machine moves by its device and its animation, a creature's body is its `crea` spheres |
| a beam's thickness or alpha along its length, a cross or n-gon profile | a contrail point's width and alpha follow its age; a viewer-facing ribbon shows the same from every side |
| a contrail's or beam's profile fields (self acceleration, offset, rotation, secondary alpha, black point, palette gradient, intensity, fades, level of detail, functions of age), the beam's second location, a blend with no Halo 2 form (`add_src_times_dstalpha`, `inv_alpha_blend`, `pre_multiplied_alpha`) | Halo 2's `cont` has no such fields and its effect part names one location and a projectile to trail; its framebuffer blends are the eight of `cont.txt` |
| a biped's physics model | the biped ragdolls and dies on Halo 2's physics model, built from its collision model |
| a physics model's spring or position motors and powered chains (a plant's sway) | Halo 2's physics model has no motor |
| a phantom's flag bits and orbit terms | Halo 2's phantom type has none |
| `remapping_policy`, and a netgame flag's `game_engine_flags` | no such field; a netgame flag's type decides the modes that use it |
| a sandbox role the sandbox file lists as `none` (`vehicle.elephant`, `vehicle.camera.security`, the deployable equipment, the detached turrets) | the file says why beside each row |
| a muffin, a leaf system | Halo 2 has no model attachment that grows from a marker and no leaf system |
| an effect scenery's marker | Halo 3's effect scenery is a null object with no marker of that name, so its effect plays at the origin there too |
| an effect authored with no part and no particle system | it plays nothing in Halo 3 either |
| the water values a vehicle or object keeps in the engine extension | kept, nothing lost: Halo 2's tag has no water fields |
| a texture-pack image no map of the disc holds pixels for | the retail game finds the pixels in no map either ([bitmaps.md](bitmaps.md), "Empty resource rows") |

Unresolved placements remain errors. These include a crate or unit that fails to convert and placed effect scenery without a playable effect. A standalone library effect with no playable part is a named loss.

### Gameplay tags

The store keeps one main file per key. A menu copy may be a stub, so the builder selects the multiplayer variants of the exported Halo 2 tags with `TagRepo::gameplay_manifest`. The scenario entry records its own converted variants. Those take priority when the builder resolves a reference.

The build starts from the scenario and globals. It includes the sound gestalt because a sound header names rows by index. External resources in shared caches keep their offsets (`h1_assets::sounds::gestalt`).

### Fog and the structure

The map supplies the atmosphere unless overridden. The optional `content/halo3/levels/<stem>.toml` may give `[fog]` (`color`, `density`, `start`, `opaque`), gives `[sky]` (`fallback_color`, object-lighting colour), and may give `[clouds]`: a layer of clouds with depth, the fields of a `sky-clouds` document ([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag"), for a level whose sky has no clouds of its own. No level gives one. The entry also carries the level's `[info]`: its names and descriptions from the disc and its teams per game type from this conversion ([level-info.md](level-info.md)). The level step writes that layer beside the level's entry (`h1_store::CLOUDS_FILE`, `h3_store_level::clouds_document`) with its fallback sun set to the sun the sky names ([dynamic-lighting.md](dynamic-lighting.md#the-sun)); a level with no `[clouds]` has no layer (Guardian).

It may give `[world]`: the fields of a `wrld` document (`kind`, and the angles that kind takes, `sky_light::world::SkyWorld`), which the level step writes beside the entry as `world.yaml` (`h1_store::WORLD_FILE`), the level's world for the day cycle ([day-night.md](../../engine/native-render/lighting/day-night.md), "Other games"); every level's content names one.

An authored `[fog]` becomes atmosphere element 0 (`h1_assets::sky::atmosphere::element`, `<stem>_authored_fog`), named by every cluster at `+0x6f` (`h3_convert::structure::ATMOSPHERE_ELEMENT`), and Halo 2's fog screen pass draws it. Without `[fog]` the scenario has no atmosphere block and every cluster names none (`0xff`, `structure::NO_ATMOSPHERE`; `Converted::fogged`, which the import sets from the content before it converts the BSPs): the converted sky has no fog, so Halo 2 draws none, and the level's surfaces draw under their materials' Halo 3 atmosphere ([materials.md](materials.md), "The atmosphere"). A level without `[fog]` whose structure BSPs' atmosphere palettes name several settings writes one marked element per camera atmosphere slot instead (`BspRef::camera_slots`), and each cluster names its slot (`Converted::cluster_atmospheres`, `h3_convert::atmosphere::cluster_slot`).

| Level | `[fog]` | Its surfaces under |
|---|---|---|
| Guardian, Valhalla (`riverworld`), The Pit (`cyberdyne`), Sandtrap (`shrine`) | authored | Halo 2's fog |
| a level whose content drops `[fog]` | none | Halo 3's atmosphere (setting 0: Guardian's `forest_base`, Valhalla's `haze_level`) |
 BSP descriptors, cluster data and BSP points take one element per BSP as the Halo 1 campaign writes them, one centroid per cluster (middle of its bounds) and the BSP checksum. Cluster background sound and environment (cluster data `+0x08`, `+0x10`) and palettes (`+0x250`, `+0x258`) come from [sound.md](sound.md), "Clusters".

#### Why the camera atmosphere stays Halo 3's

Halo 2's atmosphere element cannot carry a `skya` setting, so the camera-cluster path (`h3_render::camera_atmosphere`, `atmosphere.wgsl` `h3_scatter`) stays part of the Halo 3 look. What an element holds (`h1_assets::sky::atmosphere::layout`, `crates/games/h1-assets/src/sky/atmosphere.rs`) against what `h3_scatter` reads:

| Halo 3 setting | Halo 2 element field |
|---|---|
| distance bias, max thickness (`c233.w`, `c234.w`) | none exact: the ramp's start (`FOG_START`) and opaque distance (`FOG_OPAQUE`) are the nearest, and a linear ramp is not `exp2(-tau)` |
| fog colour | one colour (`FOG_COLOR`); Halo 3 has a colour per channel in the extinction (`beta_m`, `beta_p`) and a separate inscatter colour (the sun's colour times the phase terms) |
| density | `FOG_DENSITY`, a cap on the ramp, not a rate per unit distance |
| Rayleigh and Mie height falloff (`c236.w`, `c237.w`, `c238.w`: sea level, two scale heights, Valhalla 150 and 6 units) | none: the element has no height term |
| sun direction and phase (`c233.xyz`, `c15.x`, `c235.w`) | none: Halo 2's fog does not depend on the view direction |
| fog on a sky part | not an element: the sky stage draws its material's setting either way |
| a draw's own setting (`shader_flags`, `custom_fog_setting_index`) | none: an element is per cluster, not per material |

One setting fitted to a colour, start and opaque distance would lose the height falloff, the sun-facing haze and the per-channel extinction, which are the look: Valhalla's `haze_level` is a 6-unit Mie layer under a 150-unit Rayleigh one. Halo 2's own fog block is already what picks the slot (the marked elements above), so the selection is Halo 2's and only the maths is Halo 3's. Nothing is written differently; `[fog]` stays the way to give a level Halo 2's fog.

Halo 3's `skya` is read for each material's atmosphere ([objects.md](objects.md), "The sky's atmosphere"). Guardian's and Valhalla's clusters name no atmosphere, so retail draws every surface without its own setting under setting 0 (Guardian's `forest_base`, Valhalla's `haze_level`), as a level without `[fog]` does here. A change to `[fog]` takes `h2 import halo3 --force`: the import skips a map whose disc bytes and converter are unchanged.

## The import's level step

`h3_store_level::level` runs after the structure step, per map:

| # | Step |
|---|---|
| 1 | Read the scenario (`halo3\<scenario path>.scnr`), level content, three sandbox files, the store's multiplayer collections. Halo 2 must be extracted (`h2 tags extract`) |
| 2 | Convert and put every object a scenery, machine or control placement names, and the sky ([objects.md](objects.md)); then each weapon and equipment row of `halo3.sandbox.yaml` the map holds (`item_step`, [weapons.md](weapons.md)), its losses under the original tag keys in `losses.txt` |
| 3 | Put the stored shader or a copy of `shaders\invalid` under each material key the BSPs and render models name (`halo3\<render method path>.shad`; [materials.md](materials.md), "The stored material") |
| 4 | Convert and put the scenario; record unmapped entries. An unresolved placement whose key the object step put goes under `halo3\<scenario path>\objects.scnr` (`losses_key`) since the level reaches it |
| 5 | Enter the level (`Store::add_level`, sandbox `halo2`) with the import's variants. A missing or errored key stops the build and appears in the report |

A step that cannot run refuses the level with a named error under the scenario's key. Discovery reads every game's folder (`level_store::LevelEntry::{find, list}`, `Game::all()`), so `workspace::level_sandbox::level_ref`, `game_core::sandbox::store_levels` and custom map packages find a Halo 3 level; an image records the Halo 3 store's revision (`level_sandbox::revision_of`).

## Tests

[notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md) lists each test and tier.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- A full round in each sandbox: spawn, pick up a mapped weapon, score, respawn. A headless boot of a hand-made equivalent reaches gameplay: biped, HUD (142 widgets, 2 HUDs), rules running, 13 weapons and 10 equipment ([notes/2026-12-05-guardian-game-start.md](notes/2026-12-05-guardian-game-start.md)).
- What Guardian's `player_starting_profile` holds, so whether a starting equipment entry is written.
- An unmapped guest read at pc `0x00318c10` (and `0x001ee43d` under `halo1`) reading `0xd3`; cause unknown.

## Related

[import.md](import.md), [geometry.md](geometry.md), [asset-store.md](../h1/asset-store.md), [asset-store-levels.md](../h1/asset-store-levels.md).
