# Halo 3 equipment

Status: Written and unit-tested, not yet run in a game. The deployables (bubble shield, power drain, regenerator, trip mine, grav lift, flare, jammer, instant cover) and the custom powerup convert and place under the `halo3` sandbox (the instant cover's crate converts with it); a unit takes a deployable into an equipment slot, uses it with the flashlight button, and the host ticks the deployed item and applies what it asks ([The host](#the-host)). What is still missing is under [Gaps](#gaps).
Code: `crates/games/h3-convert/src/arsenal.rs` (`Deployable`, `deployable_extension`, `collection_key`), `crates/games/h3-sim/src/equipment/` (the step and the slot), `crates/engine/sim-objects/src/equipment_steps.rs` (the seam), `crates/engine/sim-objects/src/equipment_use.rs` (the use as a plan, the commit, the actions' arithmetic), `crates/engine/sim-bridge/src/sim_equipment.rs` (the host on the guest's objects), `crates/games/h3-sim/src/report_equipment.rs` (the agent API's reading), `crates/formats/tag-defs-data/defs/item.txt` (the `eqip` extension), `crates/games/h3-import/src/h3_store_level.rs` (`item_kind`, the placement's collection), `crates/engine/render-bridge/src/native_hud/sensor.rs` (the jammed tracker). Tests: `h3-convert/src/arsenal_tests.rs`, `h3-sim/src/equipment/tests.rs`, `h3-sim/src/report_equipment.rs`, `sim-objects` `equipment_steps` and `equipment_use` tests, `render-bridge` `native_hud::sensor` tests, `h3-import/src/h3_store_level_tests.rs`.
Switch: none. An `eqip` carries a Halo 3 kind or it does not ([Which objects](#which-objects)).

Halo 2 has no equipment a unit carries and uses: its `eqip` is a powerup or a grenade pickup. A Halo 3 deployable is converted as a Halo 2 `eqip` (model, collision, ground scales, detonation damage) with an engine extension that names its kind and holds the tag's numbers; the step in `h3-sim` runs the kind.

```text
 halo3.iso        sandbox role                    tag store                              sim tick, 30 Hz
 ─────────        ────────────                    ─────────                              ───────────────
 eqip (H3) ──► equipment.trip.mine ──► h3_convert ──► eqip, extension past 0x13c:        equipment_steps (seam)
 (bubble,         (halo3.sandbox.yaml)    arsenal      h3_equipment_kind + the numbers    │ definition in Halo 3's format
  mine, ...)                                          itmc halo3\multiplayer\equipment\   │  and the halo3 model?
                                                      <leaf>: one entry, that eqip        ├─ no ──► nothing (Halo 2 has none)
                                                                                          └─ yes ─► h3_sim::equipment
                                                                                               deploy, tick -> actions
```

## Which objects

| Role | Halo 3 tag | Kind code | Deployed |
|---|---|---|---|
| `equipment.bubble.shield` | `bubbleshield_equipment` | 1 | yes |
| `equipment.power.drain` | `powerdrain_equipment` | 2 | yes |
| `equipment.regenerator` | `regenerator_equipment` | 3 | yes |
| `equipment.trip.mine` | `tripmine_equipment` | 4 | yes |
| `equipment.grav.lift` | `gravlift_equipment` | 5 | yes |
| `equipment.flare` | `superflare_equipment` | 6 | yes |
| `equipment.jammer` | `jammer_equipment` | 7 | yes |
| `equipment.instant.cover` | `instantcover_equipment` and `instantcover_equipment_mp` | 8 | yes |
| `equipment.custom.powerup` | `powerup_yellow` | 9 | no: picked up |

The role decides the kind, as it decides a grenade's type ([weapons.md](weapons.md#equipment)); the tag decides the numbers. The step claims a definition whose format is Halo 3's and whose `h3_equipment_kind` is set; a Halo 3 grenade or red or blue powerup has kind 0 and is left to Halo 2's pickup.

## The converted tag

`h3_convert::arsenal::equipment` writes the item as for a grenade (type 3, the model chain, the item layer, the water values), with powerup type 6 and grenade type 0 for a deployable (`DEPLOYABLE_PICKUP`: Halo 2's grenade pickup is what reaches it, [Pickup](#the-host)), and `deployable_extension` writes these fields of the Halo 3 extension (`eqip +0x17c..0x1c8`, each beside `powerup_type`):

| Field | Halo 3 source | Read by |
|---|---|---|
| `h3_equipment_kind` | the role ([Which objects](#which-objects)) | every kind |
| `h3_charges`, `h3_duration`, `h3_danger_radius`, `h3_minimum_deployment_distance`, `h3_awareness_time`, `h3_equipment_flags` | `eqip` `charges`, `duration`, `danger_radius`, `minimum_deployment_distance`, `awareness_time`, `equipment_flags` | the use, the lifetime, the reach |
| `h3_arm_time`, `h3_self_destruct_time`, `h3_trigger_time`, `h3_trigger_velocity` | `proximity_mine` | the trip mine |
| `h3_noise_radius`, `h3_flash_radius` | `motion_tracker_noise` | jammer, flare |
| `h3_shield_recharge_delay_scale`, `h3_shield_recharge_rate_scale`, `h3_shield_ceiling_scale` | `super_shield` | bubble shield |
| `h3_spawn_radius`, `h3_spawn_velocity` | `spawner` | instant cover |
| `h3_spawned_object` (a tag reference) | `spawner` `spawned_object`, converted as a level's object of its group is ([`objects::convert_object_with`](objects.md): a crate, or scenery when it has no collision; the spawned object of every deployable is itself an `eqip`, which converts as scenery, its model, collision and phantom volumes) and stored with the item | instant cover |

`item.detonation_damage_effect` is the tag's `detonation_damage_effect`, or the mine's `explosion_damage_effect` when the tag names none; the damage effect converts with the item ([weapons.md](weapons.md#effects-and-sounds)). A block the tag leaves empty writes zeros, and the step takes its own default for a zero ([What each kind does](#what-each-kind-does)). A spawned object that does not convert is a named loss on the tag and leaves the reference null.

The custom powerup converts as a Halo 2 over shield (powerup type 2, 60 seconds) with kind 9: Halo 3 keeps its traits in the game variant, which the converter does not read (named loss on the tag).

### Halo 2's own tags

Where Halo 2 has the same pickup, the `eqip` names Halo 2's retail tags and not a conversion of Halo 3's (`arsenal::halo2_stand`, `halo2_model`; the keys carry no import prefix):

| Pickup | Model (`hlmt`, `mode`) | Pickup sound | Detonation effect |
|---|---|---|---|
| frag grenade | Halo 3's | `sound\weapons\frag_grenade\frag_ammo` | `effects\impact\explosion_small\frag_grenade\airborne_detonation` |
| plasma grenade | Halo 3's | `sound\weapons\plasma_grenade\grenade_plas_ammo` | `effects\impact\explosion_small\plasma_grenade\equipment_detonation` |
| red powerup | `objects\powerups\over_shield\over_shield` | Halo 3's (Halo 2's over shield has none) | none |
| blue powerup | `objects\powerups\active_camouflage\active_camouflage` | `sound\game_sfx\multiplayer\pickup_invis` | none |
| spike, firebomb, custom powerup, deployables | Halo 3's | Halo 3's | Halo 3's |

A slot with no Halo 2 tag is Halo 3's own `snd!` or `effe`, converted when it converts (`Cx::effect_slot`) and named when not (the import runs without a sound store only in tests). `collision_sound` and `detonating_effect` convert the same way (`EQUIPMENT_EFFECTS`). Halo 3's `activation_effect`, `active_effect` and `deactivation_effect` have no slot in Halo 2's `eqip` and stay named losses. The pickup's bounding radius is Halo 3's.

What a unit shows while camouflaged or overshielded is Halo 2's own too: a converted player's `hlmt` names the retail `active_camo` shader (`hlmt +0x94`), and, in its damage information, the shield-hit and overshield shaders (first and third person) and the shield damaged, depleted and recharging effects of Halo 2's `masterchief_mp` or `elite_mp` (`characters::SPARTAN_LOOKS`, `ELITE_LOOKS`, `apply_shield_looks`). Vehicles carry none.

## Placement

A Halo 3 level places items through a Halo 2 collection (`itmc`) of one entry ([scenario.md](scenario.md#items-the-sandbox-rows)). A deployable has no Halo 2 tag, so the item step writes the collection itself, `halo3\multiplayer\equipment\<leaf>`, holding the converted `eqip` (`arsenal::collection_key`), and the level's placement names it when the role's `halo2` row is `none` and the role is a deployable (`h3_store_level::Rows::deployable`; `Collections::read` reads `halo3\multiplayer\` beside the retail folder). A `halo3` build keeps the entry (the swap by role maps the `eqip` to its own row); a `halo2` or `halo1` build drops it, as both rows are `none`. No import error is logged for it.

## What each kind does

`h3_sim::equipment::rules` is pure: a use answers where the item lands, a tick answers the actions the host applies. The tag's number is used where it has one; otherwise the constant below, which is this port's (D: Halo 3 keeps the volume or the effect in tags the converter does not read). Lengths are world units (ten feet), a tick is 1/30 s.

| Kind | Use | Each tick | Default constants (D) |
|---|---|---|---|
| Bubble shield | lands in front of the unit, lasts `duration` | an enemy projectile within the radius is stopped (`Stop`); an ally in it has its shield recharge scaled by the tag's three scales when any is set (`ScaleRecharge`, the same action the regenerator asks for) | 15 s, radius 0.9 |
| Power drain | as above | each enemy unit in the radius with a shield loses a fraction of it (`DrainShield`) | 10 s, radius 1.5, 0.5 of a shield a second |
| Regenerator | as above | each ally in the radius below full body gains (`Heal`); with the tag's recharge scales set, each ally below a full shield has its shield recharge scaled by them (`ScaleRecharge`), otherwise the shield also gains by `Heal` | 10 s, radius 1.5, shield 1.0 and body 0.2 of full a second (without scales) |
| Trip mine | needs a surface within the aim's reach (a wall, a floor or a ceiling, [The host](#the-host)); sticks to it, up is the surface normal; lasts until it blasts | armed after `arm_time`; an enemy unit in the radius moving at least `trigger_velocity` starts a countdown of `trigger_time`, then the item's detonation (`Detonate`); `self_destruct_time` blasts it regardless | radius 0.4 |
| Grav lift | as the bubble | every unit in the column (radius across, 2.5 along its up) gains up to 12 a second a second along up, to 4 a second (`Impulse`) | 15 s, radius 0.5 |
| Flare | as the bubble | one second after landing it flashes once: each unit within `flash_radius` whose aim is within about 100 degrees of the flare is whitened for up to 4 s, by its nearness (`Blind`); the item goes after its duration (3 s afterglow) | radius 5 |
| Jammer | as the bubble | each enemy unit in `noise_radius` has its motion tracker blanked for 15 ticks, renewed each tick (`Jam`); the HUD draws no blip for a jammed user ([The host](#the-host)) | 15 s, radius 4 |
| Instant cover | as the bubble | the first tick asks the host to spawn the cover (`SpawnCover`: the tag's converted object, its spawn velocity); the item goes after its duration | 20 s |
| Custom powerup | not deployed (`Refused::NotDeployable`) | nothing | |

Every deployed kind whose tag names a spawned object (`h3_spawned_object`, the converted `scen`) asks the host for it once, on the item's first tick (`Attach`): the bubble's dome, the power drain's, regenerator's and grav lift's volumes, the mine's body, the flare's and jammer's props. The object stands where the item does, facing as it does, lives as long as the item (its duration, the mine's blast, the flare's afterglow) and is deleted with it (`EquipmentStep::children`, then `forget`).

The effect of each kind stays the step's reach and rates above; the spawned object adds its model and its collision, so the dome blocks movement and shots by its own physics, and its phantom volumes are not read (by design). The instant cover's `SpawnCover` object is kept the same way and goes when the item expires. A tag with no spawned object attaches nothing.

`allied` is the host's: the owner, or a unit on the owner's team in a team match. A use with no charge left is refused (`NoCharges`); a charge is spent per use (`Deploy::charges`).

The unit's slot is in the same section ([The slot](#the-slot)).

The step's state per deployed item (kind, owner, age, a mine's countdown, whether a one-shot went, the handle of the object it spawned) is in the `H3` store's equipment section ([bipeds.md](bipeds.md), "Saves, networking and determinism"; store version 10), saved and hashed with the rest, and dropped when the item is deleted (`forget`).

## The seam

`sim_objects::equipment_steps::EquipmentStep` is the seam, routed by the shared router (`sim_objects::bridge`, `unit.equipment`) by the definition's model word and the sandbox `MovementModel`, as the weapon, grenade and projectile seams are (`step_for`: nothing for Halo 2's items, whose game answers off; a gap when the data is Halo 3's and the model is not). It takes the definition's root as a word reader, as the vehicle and water extensions are read, so the engine names no Halo 3 field. `h3_sim::register` registers `Halo3Equipment`.

| Call | Answers |
|---|---|
| `deploy(format, word, Use, host)` | the item's place, up, lifetime in ticks and the unit's charges after, or `Refused` |
| `deployed(format, word, Item, host)` | starts the item's state once the host has made the object |
| `tick(format, word, Item, host)` | the `Action`s of the tick; an item that never deployed (a pickup on the ground) answers none |
| `forget(item, host)` | drops the state |
| host `near(owner, center, radius)` | the units and projectiles in reach, each with `allied`, velocity, aim, shield and body fractions |

The actions are `Heal`, `DrainShield`, `ScaleRecharge`, `Impulse`, `Stop`, `Blind`, `Jam`, `Detonate`, `SpawnCover`, `Attach` and `Expire`. A host that cannot apply one calls `equipment_steps::note_host_gap(action, why)`, which logs once and carries on; a step that cannot run (no `H3` store) answers `Unported` and `equipment_steps::ran` logs it once. Neither panics.

## The slot

A unit holds at most one piece of equipment: the equipment's definition and the charges left (`h3_sim::equipment::Slot`), in the `H3` store's section beside the unit's grenade slots 2 and 3 ([weapon-sim.md](weapon-sim.md#grenade-slots); store version 10), saved and hashed with the rest. The step's `pickup` fills it (the tag's `charges`, at least one), `held` reads it and `spent` writes the charges a use leaves; no charge empties it. The unit's destruction and `forget` clear it. The unit's body and Halo 2's net capture are unchanged.

## The host

`sim_bridge::sim_equipment` is the host over the guest's objects, for a match whose movement model enables a registered equipment step (Halo 2's registry is empty: nothing here runs).

```text
 walk over the item        flashlight button            each item update, 30 Hz
 ───────────────────       ─────────────────            ───────────────────────
 ccba0 (sim_grenade)       unit update c6b30            10b4d0 (sim_item), after its own
  └ sim_equipment::pickup   └ equipment_use (UnitHost)    └ sim_equipment::tick
     step.pickup: slot        └ sim_equipment::use_held      step.tick (near from the table)
     item deleted                step.held -> step.deploy      └ apply each Action
                                 b7930 + b7b40 makes the item
                                 step.deployed, step.spent
```

| Piece | Does |
|---|---|
| Pickup | A deployable item (the step's `deployable`) goes into the unit's slot when the unit touches it, as a grenade does, through `ccba0`; the item is deleted. A unit already holding one leaves it on the ground. A grenade or a Halo 2 pickup never reaches the step. Halo 3's own press-to-take is not modelled |
| Use | The use button is the flashlight's toggle bit in the unit's control flags (`unit_update::light::TOGGLE`, the left bumper's slot on the default layout), on a player's unit. The step answers the deploy ([What each kind does](#what-each-kind-does)); the host makes an object of the equipment's own definition at the unit's feet (`b7930` placement with the owner record of a thrown grenade, then `b7b40`), facing the unit's aim along the item's up, and starts the step's state. Before it asks the step, the host casts the aim as a collision ray from the eye (`equipment_use::surface_ray`: 0.62 up, 1.0 long) through the query `1697c0` over the structure and the objects, the unit ignored (`sim_equipment::aim_surface`); the hit is the use's `surface` (the point stood 0.01 off it, the plane's normal turned to face the ray, `equipment_use::surface_hit`), so a trip mine sticks to a wall, a floor or a ceiling by the normal it meets, and a use that meets nothing in reach is refused for a mine (`NoSurface`) |
| `near` | Every live biped and vehicle (not dead) and every projectile within the radius, read from the arena's table. `allied` is the owner, or the same team in a team-play variant; a projectile is its shooter's side |
| Heal, drain | Write the body's shield and health vitality (`+0xf0`, `+0xec`), capped at full; an overshield is left alone |
| Recharge scale | The unit's shield (`+0xf0`) and shield stun (`+0x104`, the damage body's, which the guest's `d5de0` counts down and recharges after): the stun runs out `1 / delay` times as fast, and once it has the shield gains the rate scale's excess over 1 of 0.2 of full a second (D, the damage information's rate is not read) on top of the guest's own recharge, up to the ceiling scale and never past full (`equipment_use::recharged`). A scale of zero is unset, and a rate under 1 cannot slow the guest's recharge |
| Impulse | Adds to the object's velocity (`+0x88`) |
| Stop | Deletes the projectile (`b8540`) |
| Blind | The player's local screen record's flash (`engine::players_seam::fade::flash`), as the death fade's whiteout, for the ticks asked; a unit with no local player has no screen |
| Jam | `equipment_steps::jam(unit, until)`, a flag the HUD reads with `equipment_steps::jammed(unit, tick)`; process state, not saved. The motion sensor's plan (`native_hud::sensor::plan`) asks it for the HUD's local user's unit (`sensor::jammed`, through the user's player record) and draws the tracker's frame and composite with no blips while it holds |
| SpawnCover | Makes an object of the tag's spawned definition at the item's position and facing (`b7930` and `b7b40` as a use, with no unit and no owner), moving at the spawn velocity along the item's up (`+0x88`). A tag that names none is logged once (`note_host_gap`) and nothing spawns |
| Attach | The same placement as SpawnCover with no velocity, for the item's own spawned object; the step keeps the handle (`attached`), and the host deletes it when the item ends: `Expire`, or the item's deletion by the guest (a mine's blast), seen at the item's next tick (`sim_equipment::end_item`). A tag that names none asks nothing |
| Detonate | Sets the item's own timer (`+0x12e`) to 1: its update deletes it next tick and plays its detonation damage effect |
| Expire | Deletes the item and its state |

The equipment's items the step started are cleared when an item or unit is deleted by the host's own paths (`Expire`, the unit's destruction); an item the guest deletes otherwise loses its state at its next update.

The agent API reads it with `probe.weapon`'s `store` object: `store.unit.h3_equipment` has `held_definition`, `charges`, `deployed` and `last_item` for a unit, and a deployed item's own handle reads `item_kind`, `item_owner`, `item_age`, `item_trigger` and `item_fired` ([agent-api.md](../../extensions/agent/agent-api.md)).

## Gaps

Each is named; the converter, the step and the host's calls are done.

| Gap | What is missing | Where |
|---|---|---|
| Recharge rate | the guest's own recharge rate is the damage information's (`d5b60`), which the host does not read; the rate scale adds to it by a constant | `equipment_use::BASE_RECHARGE_PER_SECOND` |
| The jammed tracker's look | a jammed tracker shows no blips; Halo 3 draws noise on it | `native_hud::sensor::plan` |
| Mine placement reach | the ray's reach (1.0) and eye height (0.62) are this port's; Halo 3 keeps the placement's reach in the equipment's own use | `equipment_use::SURFACE_REACH` |
| Picking up | walking over a deployable takes it; Halo 3's press-to-take and swap are not modelled | `sim_equipment::pickup` |
| The deployed object's volumes | the bubble's dome, the lift's column and the regenerator's field are phantom volumes in the spawned object's physics model, which convert with it; what they do is the step's reach and rates (by design: Halo 2 has no volume that heals, drains or lifts), the spawned object is placed by every deployed kind (`Attach`, the cover's `SpawnCover`) and its volumes' own effects are not run | `h3_convert::arsenal` (left out, named on each tag) |
| The cover's spread | the spawner's area radius, z offset and type are not read: one cover object spawns at the item, not over an area along the aim | `h3_convert::arsenal::deployable_extension`, `sim_equipment::spawn_cover` |
| Custom powerup traits | the variant's traits are not read | `arsenal::CUSTOM_POWERUP` |
| A dying unit's equipment | the slot is cleared, not dropped | `sim_grenade::destroyed` |
| Campaign | the use button is also the flashlight's toggle; a Halo 3 campaign unit toggles its light as well | `unit_update::equipment` |

Written against the guest's layouts and the unit tests; not run in a game. The first run checks the pickup (the grenade pickup reaching a deployable), the use's placement and the surface ray's hit record (`+4` fraction, `+0x28` plane), the cover's placement call with no unit, the shield stun's offset and the flash's slot index.
