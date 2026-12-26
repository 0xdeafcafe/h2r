# Halo 3 multiplayer sandbox: what converts and what is lost

Status: Partly built. Every weapon, vehicle and player biped Halo 3's multiplayer maps hold has a decision below; the deployable equipment converts and has its rules in `h3-sim` ([equipment.md](equipment.md)), called by the host (`crates/engine/sim-bridge/src/sim_item.rs`). No converted item has been fired, driven or played in a game.
Code: `content/halo3/sandboxes/halo3.sandbox.yaml`, `crates/games/h3-convert/src/arsenal.rs`, `vehicles.rs`, `characters.rs`, `effects.rs`, `crates/games/h3-import/src/h3_store_level.rs` (`item_step`, `character_step`). Tests: as [weapons.md](weapons.md), [vehicles.md](vehicles.md), [animation.md](animation.md). Inventory: `cargo xtask probe h3-sandbox-inventory`.
Switch: none. A level takes the `halo3` sandbox through the `game.sandbox` setting ([asset-store.md](../h1/asset-store.md)).

One row per item a player meets on the 11 multiplayer maps of the retail disc ([notes/2026-12-06-sandbox-inventory.md](notes/2026-12-06-sandbox-inventory.md) has every tag, its maps, placements and Forge listing). "Converts" is the `h2 import halo3` step that writes it; "Placed" is what a build for the `halo3` sandbox puts where a level places the role; "Usable" is what a player can do with it; "Lost" is named in the import's report.

## Spawn and movement check

Run `scripts/agent-drive h3-mp-check SOCKET` against a dedicated `h2 serve` with disposable settings. It loads all 11 Halo 3 multiplayer scenarios plus Blood Gulch and Lockout in all three sandboxes.

Use `scripts/agent-drive h3-mp-check --first-person --captures DIR SOCKET halo3:halo3/guardian` for a standing first-person check. It requires complete Halo 3 arm and held-model draws, and checks each transform axis within 1% of unit length. The check reads the active level’s `matg` through `edit.get` and verifies a 15–45 second idle range and a 75% skip chance.

Use free-for-all Slayer for the multiplayer check. It compares the primary
colour of every arm part with the live player's palette entry, allowing one
byte of rounding per channel. Held models and campaign use their own colours.

The PNG and JSON preserve the spawn view and pre-interpolation transforms even on failure. Check the image separately for grip alignment, projection and lighting.

Use `--ledges --captures DIR SOCKET` to compare a walk and a forward jump
on the two south ledges on Last Resort. Both rise 1.037 world units.
Each trial starts 1.38 units from the lip and uses six ticks of forward
movement before the jump input or its walking control.

Only the initial position and facing are set. The walk must stop at the lip.

The jump must finish on the upper surface and remain grounded there for
eight ticks. Both traces and final views are saved for each ledge.

Use `scripts/agent-drive h3-mp-check --gate SOCKET` to check Last Resort in each sandbox. Append `halo1:halo3/zanzibar` to check just the Halo 1 player. The probe places the player on the upper walkway and aims from the measured eye at the switch. It requires the player’s interaction record to select `house_gate_control` before holding X for 45 ticks.

The one-use `gate` group drives `house_gate` and `zan_barricade`. Both live machines must travel from zero to one and the switch must stop offering the action. The check reads the animated device positions through `world.query`. It does not test vehicle clearance through the opening.

The same two readings check Last Resort’s independent turbine.
Machine 0 (`big_wheel`) takes 25 seconds per turn at full power.
The check compares travel with elapsed map ticks across a wrap and checks
the root node against the five keys in its `device:position` overlay.

Use Play to see this motion and its collision in Studio. In
[Edit](../../apps/studio/game-view.md#the-game-at-rest) the game holds
the device, its collision and any occupants at the same simulation tick.
The time-of-day bar controls the environment.

With `--captures DIR`, the probe saves the switch view and `<sandbox>-last-resort-gate.json` with the interaction, input and machine readings. A failed check keeps the readings collected so far.

Use `--jump` on an open spawn to measure a standing jump before walking. The check requires a rise of at least half a world unit and a grounded return within 0.1 units of the start height.

For Halo 3, the movement probe’s `store.h3` must show a grounded start, an airborne transition with `since_jump = 0` and a grounded finish. The guest flag alone does not report this motor’s jump state. The capture includes the 80-tick trajectory even when the check fails.

Use `scripts/agent-drive h3-mp-check --launchers SOCKET` to load only Guardian in each sandbox. After walking, the probe places the player in each man cannon and the main lift for 90 ticks with no input. It checks upward travel and the direction of each cannon, saving the traces with `--captures DIR`.

For a shared map name, qualify the source game separately from the sandbox. For example, `halo3:halo2/zanzibar` checks Halo 2’s Zanzibar with Halo 3 gameplay.

Each case verifies the loaded scenario tag against the requested game and map. It also checks the Slayer script, live player, biped tag, starting weapon and movement model. The capture records eye height relative to the player.

Use `--captures DIR` to record the first-person load state, camera pose, player and frame before moving. If models or pipelines are still loading, the script takes a second reading after 180 ticks. The frame and readings stay available if a subsequent check fails.

The `arm_colours` record comes from `player.appearance`. Compare its configured and live primary and secondary colours before evaluating the lighting on the arms. A missing live look is recorded as `null`.

Campaign checks set both the base and campaign sandboxes to the requested
game. They reset all six campaign overrides to Follow Sandbox so a prior
mixed case cannot change which map the verifier builds.

For an installed campaign opening, use `scripts/agent-drive h3-mp-check --campaign --captures DIR SOCKET halo1:halo3/010_jungle`. This checks the campaign mode and the live player's biped tag in place of the Slayer script. It checks the scenario and movement independently. The command centre in Crow’s Nest starts unarmed, as both slots in the opening profile are empty.

A spawn check covers the opening only.

Use `--crows-nest-route --captures DIR SOCKET halo3:halo3/020_base` to
check the command centre, delayed initial objective, Cave A, Highway A and Hangar A.
The 60-tick opening probe walks for five ticks to stay clear of Cave A
until it samples the command centre.

The probe places the player on navigation sectors 153 and 231, then
sector 1537 inside the Cave A Marine wait. From there it walks across
switch 153 to sector 1730. Direct placement inside an outgoing switch
is refused by the game.

The walk must carry the same grounded player from section 0 to 1 before
the Highway A placement on sector 121. The verifier checks terrain and
instanced collision before and after each move. A placement refusal or
checkpoint revert ends the run.

The probe requires the initial objective from `obj_init_set`,
control 20 before the automatic structure change, control 30 after it,
four save requests and a new checkpoint.

For Hangar A, the probe checks both outgoing switch rows and walks from
sector 245 into start volume 2 and switch 155. Section 2 must be active
and loaded with control 40 before the entrance. The entrance requires a
fresh checkpoint and the ordered save, regroup and door calls.

Further placements check positions 1, 2 and 3 and capture the final frame.
If the Phantom attack globals are linked, the probe checks initial squad
and command dispatch, and records vehicle load and unload calls. These
calls alone cannot establish a successful drop, combat clearance or return.

Use `--tsavo-route --captures DIR SOCKET halo3:halo3/030_outskirts` for Tsavo Highway. The probe checks the elevator controls, save request and scripted entrance button. It requires eight cavern controls and a new checkpoint at both the first and fifth cavern gates. The title save alone cannot satisfy these checks.

The co-op placement routine rejects positions inside an outgoing switch
box. The probe approaches volumes 1, 2 and 4 from navigation sectors
1388, 445 and 1112. It walks across each boundary with forward pad input
and verifies the automatic switch before placing the player farther inside.
The first walk enters `bc` before the seventh cavern objective.

The route JSON records the walk, both cluster switches, floor samples,
player contact, script faults and any refused placement. The same unit must
remain grounded at both ends of each walk. A refused placement stops the run.

Continuous driving, combat and onward progression are separate checks.

Use `--workertown-route --captures DIR SOCKET halo3:halo3/050_floodvoi` for the Floodgate opening. The check exercises 14 volume waits, 13 objective updates and five save requests. It requires a newly valid checkpoint. Most gates use controlled placements.

The player walks from gate 9 through Warehouse switch 4 into gate 10. The check requires the same live unit to reach the retained floor in section 1, matching floor rays in both sections and no script faults. The route file records movement and collision results. This checks one physical crossing.

A failed walk stops the route and records the error under
`warehouse_switch.failure`. If the connection responds, the verifier
adds the player, sections, objective, script faults and checkpoint with
a short deadline per read. These observations cannot replace a missing
movement trace.

Use `--warehouse-route` to continue the same probe through the Floodship entry checkpoint. The verifier checks 13 Warehouse objectives, seven Transition A objectives and ten Lakebed B objectives. It requires eight Warehouse save requests, seven Lakebed B save requests and a new checkpoint write in each encounter.

The verifier checks the automatic switch boxes from `campaign.route`.
At Warehouse 11, Transition A 4, Lakebed B 10, Factory Arm B 5 and Lakebed A 6,
it places the player outside the outgoing switch and walks across with
`probe.move`. Floor rays include instances so they can see the Warehouse
catwalk. The same unit must land on the retained floor in the next section.

The route file records the movement model, samples, collision hits and
refusals. The landing in section 4 can trigger the first Factory save.
The verifier compares it with the checkpoint before the walk.

Factory Arm B adds seven objectives and seven save requests. Its last two triggers can activate Lakebed A before the Factory Arm thread completes. The verifier checks the door commands, a fresh Factory Arm checkpoint, nine Lakebed A objectives and both independent safety-gated save requests. It rejects script faults.

The last three Lakebed A objective centres overlap switch volume 18. The verifier accepts a forward transition there. Both the switch and the Floodship entry box have centres in solid rock, so the probe uses points above the collision floors on structures 5 and 6. It requires the automatic change into slot 7, the last door to close and a fresh Floodship checkpoint.

Use `--floodgate-exit --captures DIR SOCKET halo3:halo3/050_floodvoi` with both Floodgate and The Ark installed. The verifier continues from the Warehouse route and positions the player facing the Cortana switch, verifies that the game selected that control and holds X through `input.pad`.

The mission must read a positive device group after the press, call `game_won` and load `070_waste` on its own. The verifier checks the scenario, live player and sandbox and saves both frames and the script calls.

Use `--covenant-route --captures DIR SOCKET halo3:halo3/100_citadel` to check the beach and first tower. The verifier checks the six source switch rows, then places the player over the collision floors in volumes 170 and 1 with a stop in the shared cluster between them. It compares the structure floor height before and after each automatic change, checks for a grounded live player and records all three views. These placements test the handoffs separately from walking between them or operating the lift.

Use `--sierra-route --captures DIR SOCKET halo1:halo3/010_jungle` for a controlled script check. The probe places the player near exported trigger centres, checks objective globals and live squads, and records save calls and checkpoint state. It skips a placement when overlapping triggers have already advanced that objective.

A failed first crater save leaves the route check failed while allowing the later gates to run. This tests the script gates separately from walking the route, completing combat or reverting a save.

Add `--sierra-revert` to request a [checkpoint restore](../../extensions/agent/agent-api-sim.md#campaignrevert) after the second Crater objective. The probe requires a completed first save, a changed revert stamp, restored objectives and a player position within one world unit of the saved position. It then checks that the second objective advances again.

The route checks the six directed alliances at startup through `hs.calls`.
It checks the live actors' teams through `world.ai` at spawn and Jungle
Walk 03. The scenario's default squad team alone cannot verify allegiance.

With Halo 3 movement, the probe also saves the encounter's `world.object`
ground readings. It requires a clear single structure contact under at
least one enemy. Each such contact must match the recorded surface and
point. The AI sector can still be empty until a navigation query runs.

On the Halo 3 sandbox the Jungle Walk 03 sample resolves the live Brute’s
`world.ai` character through `edit.tags`. Both difficulty branches require
one Captain Major from the source encounter. The probe reads the same
unit through `object.markers` and checks armor, body and helmet against
the source model’s permutations (1, 0, 1). It saves the character table,
actor data and model readings before checking each result.

At the Jungle Walk 03 trigger, the probe traces two world units down
through the structure, then includes instances. Both rays must hit.
The combined query may hit an instance sooner but must never pass
through the floor found by the structure query.

For a mixed spawn, use `--campaign --first-person --captures DIR SOCKET halo1:halo3/010_jungle`.
The draw must contain both Halo 1 arms and a Halo 1 held model, with all parts submitted and unit-scale transforms.
The verifier checks the model paths as well as the renderer family because translated models share a renderer.

For a visual regression, check `halo3:halo3/guardian` and `halo3:halo2/zanzibar` first. Inspect the shield, counts, motion tracker, first-person textures and level geometry before running the full set. A passing movement check says nothing about those pixels.

## Players

| Item | Halo 3 tag | Converts | Placed | Usable | Lost |
|---|---|---|---|---|---|
| Spartan | `mp_masterchief` | yes, over `masterchief_mp` | globals element 2 (`player.multiplayer`) | walks, holds every converted weapon with Halo 3's first-person graphs | Halo 3's character shapes (Halo 2's player's); the step that reads Halo 3's carried movement, shield and damage numbers ([h3-bipeds.md](bipeds.md), slices 6 to 10); the armour permutation a player picks |
| Elite | `mp_elite` | yes, over `elite_mp` | globals element 3 (`player.elite.unit`, `player.elite.arms`) | as the Spartan, with the Arbiter's first-person graphs (`dervish\fp\weapons`) | as the Spartan |
| Monitor (Forge) | `monitor_editor` | no | | | Forge is not played |

## Weapons

Every weapon below converts with Halo 3's tuning, model, projectiles, damage, effects and sounds ([weapons.md](weapons.md)); an effect's decals (bullet holes, scorch) convert as Halo 2 `deca` close to Halo 3's, not exact; its lights and a projectile's material effects convert ([weapons.md](weapons.md), "Effects and sounds"), and its particle systems convert close to Halo 3's, not exact (white, no gravity, the first frame of a sheet: [weapons.md](weapons.md), "Particles"). The Halo 3 kinds Halo 2 lacks (the Spartan laser's weapon type and charge trigger, the flamethrower's spew-charge, the energy blade's type and sword charge, lock-on times, the empty and clang melee, the spike and firebomb projectile blocks) are kept in the engine extension of the converted tags ([weapons.md](weapons.md), "Halo 3 fields"); the game runs them as [h3-weapons.md](weapon-sim.md)'s later slices land, and a weapon of those kinds fires as Halo 2's nearest kind until then.

| Item | Halo 3 tag | Row | Lost beyond the common |
|---|---|---|---|
| Assault rifle | `assault_rifle` | `weapon.rifle.automatic` | |
| SMG | `smg` | `weapon.smg` (its own weapon, dual-wieldable: Halo 3's dual wield flags are kept; Halo 2 and Halo 1 alias it to their automatic rifle) | |
| Battle rifle, carbine, magnum, plasma pistol, plasma rifle, needler, sniper, shotgun, rocket launcher, brute shot | their own | their own | |
| Mauler, Spartan laser | `excavator`, `spartan_laser` | Halo 2 and Halo 1 alias `weapon.mauler` and `weapon.spartan.laser` to the shotgun and rocket launcher; every sandbox has a row for each of these and the Spiker and Gravity Hammer (`h3_store_level_tests::the_mauler_spiker_hammer_and_laser_have_a_row_in_every_sandbox`). | |
| Gravity Hammer | `gravity_hammer` | [Dedicated multiplayer collection](scenario.md#items-the-sandbox-rows) for complete exports. Halo 2 uses the energy sword. Halo 1 prefers the Halo 3 Gravity Hammer with an energy sword fallback. | Incomplete exports place the shared energy-sword collection. |
| Spiker | `spike_rifle` | [Dedicated multiplayer collection](scenario.md#items-the-sandbox-rows) for complete exports. Halo 2 uses the plasma rifle. Halo 1 prefers the Halo 3 Spiker with a Needler fallback. | Incomplete exports place the shared plasma-rifle collection. |
| Energy sword | `energy_blade` | `weapon.energy.sword` | |
| Flamethrower | `flamethrower` | `weapon.flamethrower` | |
| Beam rifle, fuel rod, sentinel beam | `beam_rifle`, `flak_cannon`, `sentinel_gun` | their own | |
| Missile pod | `missile_pod` | `weapon.missile.pod` | |
| Detached machine gun and plasma cannon | `machinegun_turret`, `plasma_cannon` (`weap`) | `weapon.turret.machinegun`, `weapon.turret.plasma` (converted as weapons; `none` under Halo 2 and Halo 1) | tearing a turret off in a running game: the rule is `h3_sim::detach` ([vehicles.md](vehicles.md), "Detaching a turret"), the trigger is wired (`unit_update::detach`, action bit 21 read from the XBE's control update, button identity unconfirmed); the seat exit is held back to the release for a detachable turret and a tap still exits ([vehicles.md](vehicles.md)); not yet played |
| Flag, ball, bomb | `flag`, `ball`, `assault_bomb` | no | Halo 2's game engine places its own objective items |

Vehicle guns convert as unit weapons with their vehicle ([vehicles.md](vehicles.md)).

## Grenades and equipment

| Item | Halo 3 tag | Decision |
|---|---|---|
| Frag, plasma grenade | `frag_grenade`, `plasma_grenade` | converts as a grenade pickup with Halo 2's own pickup sound and detonation effect; the globals sheet names the thrown grenades (slots 0 and 1, also in Halo 2's block) |
| Spike, firebomb grenade | `claymore_grenade`, `firebomb_grenade` | converted through the globals sheet's four-slot table (slots 2 and 3: pickup as grenade type 2 and 3, projectile with its brute-grenade or fire-bomb block, throwing effect); not placed by a sandbox row, whose role Halo 2 has no kind for |
| Overshield, camouflage | `powerup_red`, `powerup_blue` | converts as Halo 2's powerup and draws Halo 2's own over shield and active camouflage models, with Halo 2's camouflage pickup sound; a unit shows Halo 2's camouflage and overshield looks ([equipment.md](equipment.md#halo-2s-own-tags)) |
| Custom powerup | `powerup_yellow` | converts as Halo 2's over shield with kind 9; the variant's traits are not read ([equipment.md](equipment.md)) |
| Bubble shield, trip mine, power drain, regenerator, radar jammer, flare, grav lift, deployable cover | `*_equipment` | converts as Halo 3's own kind and places under `halo3` through its own collection; rules in `h3_sim::equipment`, host wiring pending ([equipment.md](equipment.md)). Each has a role (`equipment.regenerator`, `.jammer`, ...); halo2 and halo1 rows are `none` |
| Invincibility, ammunition | `invincibility_equipment`, `*_ammo` | never placed on a multiplayer map: no row |

## Vehicles

| Item | Halo 3 tag | Row | Converts over | Lost beyond the template's HUD, camera, damage and engine sounds |
|---|---|---|---|---|
| Warthog (chaingun, gauss, troop) | `warthog`, its turrets; `warthog_gauss` | `vehicle.warthog`, `.rocket` (variant `gauss`, `also` `warthog_gauss`), `.troop` | `warthog`, its turrets | |
| Mongoose | `mongoose` | `vehicle.mongoose` | `warthog` | |
| Ghost, Banshee, Scorpion, Wraith | their own | their own | Halo 2's own | the Banshee's roll and loop are Halo 2's type 5's (`f4800`), not Halo 3's tag times |
| Machine-gun turret | `machinegun_turret` | `vehicle.turret.machinegun` | `h_turret_ap` | |
| Shade | `shade` | `vehicle.turret.shade` | `c_turret_ap` | |
| Plasma cannon | `plasma_cannon` | `vehicle.turret.plasma` | `c_turret_ap` | |
| Prowler | `mauler` | `vehicle.prowler` | `ghost` (scout); its turret the Wraith's minigun | yaw torque (turning stays the Ghost's); speeds, thrust and drag are Halo 3's ([vehicles.md](vehicles.md)) |
| Elephant | `shrine\behemoth` | `vehicle.elephant` | `scorpion` (tank); its turret the warthog chaingun | the tank's forward arc, turn scales and differentials (turning stays the Scorpion's); engine, gears, mass are Halo 3's; Halo 2 and Halo 1 drop it |
| Chopper | `brute_chopper` | `vehicle.chopper` | `warthog` (jeep), with the `vehi` engine extension | magic turning and the lean, kept in the extension, not run |
| Hornet | `hornet` | `vehicle.hornet` | `pelican` (dropship), with the `vehi` engine extension | rise target (kept per tick), up acceleration, self-righting and rotor damping run; the yaw is type 3's own at the converted `turn_rate`; drag is type 3's terminal speeds; lift arms and propellers are model-function only |
| Covenant defender | `snowbound\cov_defender` | `vehicle.turret.defender` | `c_turret_ap` | the map's turret AI: a manned turret; Halo 2 and Halo 1 alias it to the Shade |
| Automated turrets | `shrine_defender`, `security_camera` | `vehicle.turret.shrine`, `vehicle.camera.security` | `c_turret_ap` (the defender), none (the camera) | the map's turret AI: manned turrets; the camera is dropped under Halo 2 and Halo 1 |

## Rules and limits

- A Halo 3 tag a level places with no row in `halo3.sandbox.yaml` is a named error of the level's import, never a quiet drop.
- The halo2 and halo1 sandboxes alias Halo 3's own roles to the nearest of theirs ([weapons.md](weapons.md), [vehicles.md](vehicles.md)).

## Not verified

- The rows above are code read and disc data inventoried; the disc tests of [weapons.md](weapons.md), [vehicles.md](vehicles.md) and [animation.md](animation.md) are written, not run.
- No item has been used in a game: firing, sounds, driving and the Elite's first-person view need a round under the `halo3` sandbox.

## Seeing it in game

`scripts/h3-showcase.sh` (driver `scripts/agent-drive h3-showcase`, Go in `scripts/agentdrive/showcase.go`) runs the sandbox's items through `h2 agent` on a headless `h2 serve` under `game.sandbox=halo3`: on Guardian the nine weapons (assault rifle, battle rifle, Spartan laser charge and fire, shotgun, mauler, spiker, brute shot, gravity hammer melee, needler), the rocket launcher's lock-on at a warthog, the four grenades and walk, jump and crouch; on Riverworld each of warthog, mongoose, ghost, banshee, scorpion, hornet and chopper, boarded with X and driven or flown 150 ticks. It uses existing methods only (`sim.give`, `sim.spawn`, `sim.state.set`, `probe.weapon`, `probe.move`, `input.pad`, `sim.interaction`, `world.object`, `render.capture`).

```sh
H2_DISC=disc/halo2.iso H2_IMAGE=<image dir> scripts/h3-showcase.sh [guardian|riverworld|all]
SHOWCASE_SOCKET=<socket> scripts/h3-showcase.sh guardian   # a serve you already run
```

Each step takes a frame (`~/Library/Caches/h2recomp/frames/capture-*.png`) and keeps its probe report as JSON. `summary-<phase>.md` is the one page: pass or fail per step, judged by ammo or heat dropped, a projectile in the probe's `shots`, the laser's charge state, a rocket lock, the grenade count falling and a `release` command, the biped's walk, airborne and crouch state, and the boarded vehicle's `world.object` position moving. A failed boarding keeps `sim.interaction`'s answer. Pad buttons follow the default layout (`rt` fire, `b` melee, `rs` zoom, `white` grenade switch, `lt` throw, `ls` crouch, `x` board); spike and firebomb grenades are picked up from a spawned `eqip`. Written without a run: the first run may need button or tag fixes.

## Related

- [weapons.md](weapons.md), [vehicles.md](vehicles.md), [animation.md](animation.md), [scenario.md](scenario.md), [import.md](import.md)
- [notes/2026-12-06-sandbox-inventory.md](notes/2026-12-06-sandbox-inventory.md)
