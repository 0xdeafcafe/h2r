# Halo 3 weapons: research (2026-12-06)

Research for [h3-weapons.md](../weapon-sim.md). Base commit `f5c2830703`.

Sources: Halo 3's `default.xex` in the `h3` Ghidra project (no symbols, addresses as Ghidra loads them); Assembly's retail Halo 3 plugins `weap`, `matg`, `bipd`, `chgd`, `chdt` (`weap`, `eqip`, `proj`, `jpt!` already live as `crates/games/h3-map/src/defs/*.txt`); this repository's Halo 2 definitions (`crates/formats/tag-defs-data/defs/item.txt`, `unit.txt`, `proj.txt`, `matg.txt`, `nhdt.txt`) and native sim (`crates/engine/sim-objects/src/weapon/`, `unit_update/`, `kinds/unit.rs`, `crates/engine/sim-net/src/events.rs`). Nothing from `summers-aaron/halo-3` or blam-tags' Xbox 360 code.

Reproduce: copy `disc/ghidra/h3` to a folder whose path has no dot-prefixed part, open the copy with `analyzeHeadless ... h3 -process default.xex -readOnly -noanalysis` and a probe script (the shape of the one in [the bipeds note](2026-12-06-h3-bipeds-research.md): clear the no-return flag on the register helpers `0x8258dc00..0x8258e800`, then `dec`, `words`, `find32`, `scanoff`). The shared project was not written. Retail tag data: a scratch Python reader over `scripts/h3-sandbox-inventory.py`'s map reader (`disc/halo3.iso`, the 11 multiplayer maps that open (19 map names tried)), printing the `weap` triggers, barrels and magazines and the `matg` grenade block through the `weap`/`matg` layouts; not committed.

Marks: **E** read from decompiled code or retail bytes; **S** inferred, not proved.

## Weapon object

| Fact | Where | Mark |
|---|---|---|
| The `weapon` type record is at `0x8273d620` (name `weapon`, group `weap`); parents `object` `0x8273d030`, `item` `0x8273d518` (listed at `+0xbc..+0xc4`) | memory | E |
| Its slots: `+0x28` init `0x82349a08`, `+0x2c` `0x82349958` (sets item flags, adds a constant to a timer), `+0x3c` update `0x820fe428`, `+0x4c` `0x821009f0` | memory | E for the addresses, S for "init/update" |
| `0x82349a08` (init): sets the power ramp words (`+0x19c`, `+0x1a0`) to the constant at `0x8202251c`, clears the charge amount, copies each magazine's loaded and inventory counts from the definition (magazine body `+0x23a`, stride `0x18`), sets every trigger's lock handle (`+0x224 + 12 i`) to none, every barrel's marker byte to `0x7f` (`+0x1b4 + 0x34 i`), all by the definition's `+0x444/0x450/0x45c` counts | decompile | E |
| Body layout read by the update: flags word `+0x174`/`+0x176` (bit 1 overheated, bit 2 cooling, bit 3 spew, bit 4 power-on pending, bit 5 power-off), heat `+0x18c` (word 99), trigger state `+0x21c + 12 i` (`+0` state byte, then as corrected under [Idle arms 0 to 5](#idle-arms-0-to-5-against-halo-2s): countdown short at `+4`, flags short at `+6`, `+8` effect handle), barrel `+0x1b4 + 0x34 i` (`+1` state byte, `+4` flags short with bit 0 "fire requested", `+6`/`+8`..), target handle `+0x1a4`, charge amount `+0x190` | `0x820fe428` | E for the offsets, S for the names |
| The definition fields the update reads: weapon flags `+0x1ac`, weapon type `+0x406`, tracking type `+0x408`, heat thresholds `+0x1e4..+0x1fc`, power-on and power-off velocities `+0x468/+0x46c`, trigger block `+0x450` (stride `0x90`), barrel block `+0x45c` (`0x134`), magazine block `+0x444` (`0x80`) | `0x820fe428` | E |

## Trigger loop (`0x820fe428`, body of the update)

For trigger `i` with definition `d = triggers[i]`: the countdown short is decremented, the down and held inputs read by `d +4` (the frame bytes `abStack_126` for down and `abStack_122` for held), then by state byte:

| State | Meaning (names S) | Seen |
|---|---|---|
| 0 idle | arm by `d +6` (below) | |
| 1 charging | the countdown runs; at zero `0x8234cfa8` enters state 2. Input released first: barrel `d +8` stopped (`0x8234d358`) unless flag `0x40`, flag bit 0 re-armed, `0x8234e2f8` resets | E |
| 2 charged | `d +0x60` (`charged_drain_rate`) added to the charge amount `+0x190` each tick, clamped 0 to 1, unless `0x82350f90`; at full charge with the can't-fire test (`0x823512d0`) true the trigger fires (`0x8234d090`); input released: fires if the held count beats `cancelled_trigger_throw` (`d +0x26`), else cancels; countdown zero: `overcharged_action` `d +0x24` (1 `0x8234e9d8`, 2 `0x8234d090`) | E |
| 3, 7 | shared arm: fire-and-continue; 7 does not stop the primary barrel on release | E for the shared case labels, S for the reading |
| 4 | post-fire spew: the countdown from `d +0x2c` (`spew_time`) | S |
| 5, 6 | lock-on: target acquisition `0x82351028`, `0x82351120`, lock set `0x8234e510`, `0x8234e608`; the lock handle in `+0x224 + 12 i` | E for the calls, S for the names |

Idle arm by `d +6` (`behavior`): 0 spew; 1 latch; 2 latch_autofire; 3 and 7 together: start the charge (`0x8234e700`) when input is down or held and `0x8234e3d8` allows it (it refuses when the secondary barrel is still firing); 4 latch_zoom; 5 latch_rocketlauncher (lock-on with `d +0x8c`, the lock-on grace); 6 spew_charge: like 3 but the charge needs a fresh press (bit 0), releases stop barrels `d +8` and `d +0xa` and stop the secondary barrel (`+0xa`) with `0x8234d358`. The retail enum has 0 to 5 shared with Halo 2 (`item.txt` triggers `+6`).

| Function | Role (names S) | Reads |
|---|---|---|
| `0x8234e700` | begin charge: state byte 1; countdown `d +0x1c` × tick rate + 0.5; charging effect `d +0x3c` (`0x8234e188`) and charging damage effect `d +0x4c` (`0x82337350`); tells the holder (`0x82324878(unit, 1)`) | E |
| `0x8234cfa8` | charge complete: state byte 2; countdown `d +0x20` (`charged_time`) × tick rate + 0.5; `0x823503e8(weapon, trigger + 7, 1)`; unit event `0xd` (`0x821302f0`) | E |
| `0x8234e2f8` | trigger reset: state 0, countdown 0; for weapon type 7 unit event `0` (`0x821302f0`); clears the flag bits `0x18`; ends the effect handle | E |
| `0x8234d090` | trigger discharge: effects `d +0x70` (discharge) and `d +0x80` (discharge damage); `spew_time` > 0 enters state 4; else starts the secondary barrel `d +0xa` (`0x8234d358`); behaviour 7 (sword_charge): packs a 0x3c-byte damage request (a melee kind) for the holder's target `+0x16c` and submits it (`0x820edff8`), range tested by `0x8209a080` against a squared constant (`0x82058c2c`); then reset | E |
| `0x8234e9d8` | overcharge explode: effect `+0x22c` and damage effect `+0x23c` of the weapon, then `0x820fc560` | E, S for the name |
| `0x8234d3b8` | clears barrel `n`'s "fire requested" bit 6 (not when the barrel's state byte is 1), n 0 or 1 | E |
| `0x823512d0` | the can't-fire test: heat fraction (`0x82351268`) at or above 1; weapon type 7: false while a barrel with state `+0x1ba` set has `heat_generated_per_round` > 0 | E |

Weapon type `+0x406` special cases: 7 (`splaser`) at `0x820fe428` (the overheat latch: while a heat-generating barrel burst runs, the overheated state is deferred; the "cooling" bit `2`, the effects at `+0x1e8`), `0x8234e2f8` (unit event 0 on reset) and `0x823512d0`; 3 (`plasma pistol`) at the heat update and in state 2 (`cooling` allowed while held). No other type value is read in this function.

## Halo 2's loop, for the delta

`crates/engine/sim-objects/src/weapon/triggers.rs` (`fe5ff..fefee`) runs the same eight-state shape: trigger state byte at body `+0x20c + 12 i`, barrels at `+0x1a4 + 0x34 i`, idle arms by `+6` for 0 to 5, states 1, 2, 3 and 7, 5, 6, calls `102540` (start), `102f70` (stop), `103a90..106280`. Halo 3's definition trigger is `0x90` bytes (Halo 2's `0x40`: `item.txt` stops at `charging_damage_effect`); a Halo 3 tag reference is 16 bytes, Halo 2's 8. The arms of 6 and 7, the charge-amount ramp from `charged_drain_rate`, the discharge and lock-on fields, and weapon type 7's overheat latch have no Halo 2 counterpart. The per-arm diff of 0 to 5 is in [Idle arms 0 to 5 against Halo 2's](#idle-arms-0-to-5-against-halo-2s).

## Retail weapon data

Read from every weapon of the 11 multiplayer maps that open (19 map names tried) (Guardian, Riverworld and the rest; eight of the 26 names tried are not on the disc). Counts are of tags.

| Fact | Result | Mark |
|---|---|---|
| Trigger behaviours used | 0 (spew), 1 (latch), 2 (latch_autofire: plasma pistol, security camera), 4 (latch_zoom: battle rifle, carbine), 6 (spew_charge: Spartan laser only). Behaviours 3, 5 and 7 are not used by any weapon of these maps. Energy blade, gravity hammer and the useless energy blade have no triggers at all | E |
| Spartan laser (type 7, tracking 1) | one trigger, behaviour 6, charging time 2.5 s, charged time 0, overcharged action 2 (discharge), barrels 0 and 1, prediction 2 (charge). Barrel 0: projectile `spartan_laser_tracer`, 20 per second, flag bit 18 (`beam_follows_child_marker`), no heat. Barrel 1: projectile `spartan_laser_beam`, 30 per second, flags bits 15 and 18, heat 1.0 per round (one burst fills the meter). Weapon flags `0x80000800`, secondary flags 1 (`magnitizes_only_when_zoomed`), heat: recovery threshold 0.1, overheated 1.0, overheated loss 1.0 per second, no magazine | E |
| Plasma pistol (type 3, tracking 2) | behaviour 2, charging time 0.8 s, `charged_drain_rate` 0.03, barrel 1 flags bits 14, 2, 0 and heat 1.0 per round, continuous damage response set | E |
| Lock-on | `missile_pod` (tracking 1, behaviour 1): lock-on hold 3.0 s, acquire 0, grace 1.0 s. `hornet_missile`: hold 1.5 s. No weapon uses behaviour 5 | E |
| Tracking types | 1 on gravity hammer, missile pod, hornet missile, Spartan laser; 2 on the plasma pistol | E |
| Weapon types in use | 1 shotgun, 2 needler, 3 plasma pistol, 4 plasma rifle, 5 rocket launcher, 6 energy blade, 7 Spartan laser; 8 shield and 9 Scarab gun not on a multiplayer map | E |
| Dropped fields a multiplayer weapon sets (count by tag name) | `first_hit_melee` (nearly all), `second_hit_melee`, `third_hit_melee` (assault rifle, battle rifle, carbine, beam rifle, gravity hammer, needler, plasma rifle, shotgun, SMG, magnum, sniper), `lunge_melee` (energy blade, gravity hammer, sniper), `empty_melee` (energy blade, gravity hammer), `clang_melee` and `clang_effect` (energy blade), `aged_weapon` (energy blade), `material_effects` (all), `magazine_equipment` (battle rifle, magnum, needler, rocket launcher, shotgun, SMG, sniper: the ammunition equipment), `age_generated_per_round` (laser, plasma pistol, plasma rifle, beam rifle, sentinel gun, flamethrower and turrets), `look_pitch_error` (flamethrower, missile pod, shotgun, turrets), trigger `continuous_damage_response` (plasma pistol, Spartan laser), trigger `charged_drain_rate` (plasma pistol), trigger lock-on (missile pod, hornet missile), barrel flag bits above 13 (laser, sentinel gun, plasma pistol, Hornet missile, minelayer) | E |
| Never set on a multiplayer map | `deployed_vehicle`, `tossed_weapon`, `power_on/off_effect`, secondary and crate projectiles, `secondary_firing_effect`, discharge effect and damage, trigger charging effect | E (a census of 11 maps, not of the disc) |

## Grenades

| Fact | Where | Mark |
|---|---|---|
| `matg +0x11c`, block `grenades`, stride `0x44`, four elements on Guardian: maximum count (`+0`), throwing effect (`+4`), equipment (`+0x24`), projectile (`+0x34`); order frag, plasma, spike (`claymore`), firebomb. Maximum count is 2 for all four | Assembly `matg.xml` (`Grenades`), retail bytes | E |
| Halo 2's `matg` block is `0x2c` per element, two elements (`matg.txt` `+0x100`) | Code | E |
| `bipd +0x280` grenade velocity, `+0x284` type (enum 0 to 7 in the plugin, names `Grenade Type 4..7`), `+0x286` count (`unit.txt +0x1b0..+0x1b6` in Halo 2) | Assembly `bipd.xml` | E |
| The unit creation `0x820a1fd8` reads the type and count | [bipeds note](2026-12-06-h3-bipeds-research.md) | S |
| The unit's action table holds `grenade` (handler `0x82396790`) and `equipment` (`0x82396930`) at `0x8273bba0..0x8273bbd4`. Both ask the animation graph for a mode (`0x22` grenade, `0x23` equipment; `0x70` and `0x8a` seen) through `0x823577d8`, refuse unless the unit's current weapon mode (`+0x166`) is 0 or 7, and if the unit has no held object (`+0x10 == -1`) call `0x82354a18` | decompile | E for the calls, S for the names |
| Unit fields `+0x284` and `+0x288` (object and index of a held equipment or grenade) are cleared together by `0x823508a0` unless the index is one of `0x249`, `0x24a`, `0x24b`, `0x71` | decompile | E |
| The throw itself (select, count decrement, spawn at release, the type's projectile and throwing effect, pickup into a slot) was not traced | | gap |
| HUD (`chgd`): four switch tag references (frag `+0x9c`, plasma `+0xac`, claymore `+0xbc`, firebomb `+0xcc`), `grenade_anchor_offset` `+0x1e8`. HUD (`chdt`): pickup flags 0 to 3 (human, plasma, brute, fire), grenade widget kinds 6 to 9 (human, plasma, brute, fire), inputs `0xc` (grenade selected) and `0xd` (grenade count), collections `spike_grenade` and `fire_grenade` | Assembly `chgd.xml`, `chdt.xml` | E |
| Halo 2's per-unit grenade state: `grenade_index @0x110`, `grenade_want @0x111`, `grenade_counts @0x112: [i8; 2]` (`unit_part.rs`); `grenade_pick` `cbec0` (`kinds/unit.rs`); Halo 2 HUD inputs 20 and 21 (`nhdt.txt`), `show_when_a` bits `frag_selected`, `plasma_selected` | Code | E |
| Halo 2 network events 14 (grenade throw starts, payload 2, one bit `w0`, valid 0 or 1) and 22 (grenade release, `w0` one bit, position, direction; valid 0 or 1) | `crates/engine/sim-net/src/events.rs` | E |
| `proj` blocks the importer drops: `brute_grenade` (`+0x27c`, 12 floats: angular velocity bounds, spin, damping, drag angle, speed and exponent, attach sample radius, attach acceleration k, s, e, damping), `fire_bomb_grenade` (`+0x288`, `projection_offset`), `conical_spread` (`+0x294`, yaw and pitch counts, distribution exponent, spread) | `h3-map` `defs/proj.txt` | E |
| The converter's stand-in: a Halo 3 grenade pickup becomes a Halo 2 grenade of its role's type, thrown by the globals' (Halo 2's) grenade; spike and firebomb grenades are not converted | `arsenal.rs` (`EquipmentKind::Grenade`), [weapons.md](../weapons.md) | Code |

## What the importer drops

From `rg -n 'not converted|no Halo 2' crates/games/h3-convert/src/arsenal.rs` and [sandbox-audit.md](../sandbox-audit.md), sorted by whether a multiplayer tag sets the field (the retail table above):

| Dropped | Set on a multiplayer map | Behaviour it drives |
|---|---|---|
| Trigger behaviours 6 and 7 (`spew-charge`, `sword-charge`), weapon type 7 | 6 and 7 (laser) | the laser's charge and burst |
| Trigger charge extras: `charging_continuous_damage_response`, `charged_drain_rate`, discharge effect and damage | continuous response and drain rate | the charging screen response; the pistol's ramp |
| Trigger lock-on times | missile pod, Hornet missile | lock-on hold, acquire, grace |
| Barrel flag bits above 13, look-pitch error, age per round | yes | beam follow, one effect per burst; aim error while looking; weapon aging |
| `first/second/third_hit_melee`, `lunge`, `empty`, `clang` melee and `clang_effect` | yes | the melee combo; the sword clang; empty swings |
| `magazine_equipment` (ammunition equipment) | yes | picking ammunition up from the equipment |
| `material_effects` | all | impact effects by surface |
| Spike and firebomb grenade types; `brute_grenade`, `fire_bomb_grenade` and `conical_spread` projectile blocks | yes (matg) | the third and fourth grenade |
| `deployed_vehicle`, `tossed_weapon`, `aged_weapon`, `age_effect`, power-on and power-off effects, secondary and crate projectiles, secondary firing effect | no | detaching turrets, aging, powered weapons |
| Custom powerup (`powerup_yellow`), deployable equipment | placed by variants only | not weapons: out of scope |

## Slice 1 findings (second pass, 2026-12-06)

Same sources and method as above. The probe gained `fns`, `callers`, `scantxt` and `scanset` (read-only). The no-symbol XEX has function entries only where a `bl` names them, so a call graph from `callers` is partial and a miss is not a proof. Retail tag data was read with the `h3-map` layouts (`proj`, `weap`, `jpt!`) through a scratch reader on Guardian only (the other map names did not open); not committed. Marks as above.

### The unit's grenade state

| Fact | Where | Mark |
|---|---|---|
| Unit body: `+0x28a` selected slot (byte, `-1` none), `+0x28b` the wanted slot (byte), `+0x28c..+0x28f` counts for slots 0 to 3 (signed bytes), `+0x290` another byte the HUD reads, `+0x280` object and `+0x284` time stamp of a held pickup | `0x8212db38`, `0x821df5d8`, `0x82327fa0`, `0x82328108` | E |
| Creation: `bipd +0x284` (type, 0 to 3) and `+0x286` (count) set `body[+0x28c + type]` (`0x820a1fd8`). A loadout load (`0x821df5d8`) copies four counts and sets `+0x28a` and `+0x28b` to the first slot with a positive count when `+0x28b` is `-1`. A spawn clamp (`0x8227b018`) writes `min(variant, definition)` per slot with the same rule | decompile | E |
| Pickup (`0x82327fa0`): the slot is the `matg` element whose equipment reference matches the item (`0x8221a0c0` compares element `+0x30`, the identifier inside the `+0x24` reference); refused when `count >= element +0` (maximum); else `count += 1`, the unit's flag word set (`0x820a8988(unit, 0x4000000)`) and the pickup consumed | decompile | E |
| Death drop (`0x8232a7f8`): for each of the four slots, while `count > 0`, create the slot's equipment object (`0x82318f30`, `0x823195b0` from element `+0x30`), attach it (`0x8235c440`, `0x8235cda0`, `0x8232a060`), `count -= 1` | decompile | E |
| Action `grenade` (`0x82396790`): asks the animation graph for mode `0x70` first when two weapons are held (marker `0x1e6`), else mode `0x22`; if refused and the unit's weapon mode (`+0x166`) is 0 or 7, mode `0x22` with fallback state `0x8a`; with no held object it aims the throw (`0x82354a18`). Returns 2 when a mode started. It does not read the slot or the count | decompile | E |
| Aim (`0x82354a18`): for weapon modes 7 and 8 builds the throw's right and up vectors from the unit's aim (`+0x6c..+0x74`) and the request's vector into `+0x60..+0x68`; other modes call `0x82354b38` | decompile | E |
| `equipment` (`0x82396930`) is the same shape with mode `0x23`; `melee` (`0x82396a78`) asks mode `0x13` with the message words `+8` and `+0xc` | decompile | E |
| Slot select: the only stores to `+0x28a` and `+0x28b` in `0x82000000..0x82600000` are the three load and spawn paths above (every `0x28a(rN)`, `0x28b(rN)` and `addi ,0x28a` form scanned). The switch-grenade input reaches the byte through a path the scan could not name | scan | gap |
| The count decrement on a throw and the projectile spawn at the release: no decrementing store to `+0x28c..` and no read of `matg element +0x40` (the projectile identifier) was found, and none of the unit action handlers in the table at `0x8273bb40` (`unit_die`, `weapon_animation`, `grenade`, `equipment`, `melee`, `ping`, `biped_stun`, ...) spawns | scan | gap |

Fixed by this: the slot layout (four count bytes, a selected byte and a wanted byte), the pickup rule, the drop rule, and that a throw is an animation mode (`0x22`, or `0x70` dual wielding) whose release is a frame event of that animation (`jmad` `frame_events`, `defs/jmad.txt`). Open: select, decrement, release and spawn.

### The Spartan laser's beam (decides choice 7)

Retail bytes (`proj`, Guardian):

| Field | `spartan_laser_tracer` | `spartan_laser_beam` | Mark |
|---|---|---|---|
| `projectile_flags` (`+0xf8`) | `0x20` `travels_instantaneously` | `0xa0820`: `travels_instantaneously`, `expensive_chubby_test`, `overpenetration_detonation`, `rc1_overpenetration_fixes` | E |
| `maximum_range` (`+0x118`) | 120 | 120 | E |
| `initial_velocity`, `final_velocity` (`+0x23c`, `+0x240`) | 4000, 4000 | 4000, 4000 | E |
| `collision_radius` (`+0x100`) | 0 | 0.15 | E |
| Damage | none (detonation effects `tracer_impact`) | `detonation_damage` `spartan_laser_beam`: radius 0 to 0.6, core radius 0.15, `damage_upper_bound` 20, `area_of_effect_spike_radius` 0.15, `area_of_effect_spike_damage_bump` 94, flags `detonates_explosives`, `transfer_damage_always_uses_minimum`, `enables_special_death`, category plasma | E |
| `material_responses` | 3 rows, default `overpenetrate` on two | 9 rows, default `overpenetrate` on six; two rows `potential_response` overpenetrate, chance 1.0, `only_against_units_except_giants` | E |

Code: the projectile type record is at `0x8273d820` (name `projectile`; init slot `0x8233e888`, object update `0x820f35b8`). The projectile step is `0x8233f130`: a sub-step loop over the velocity (body `+0x78..+0x80`) limited by `maximum_range` (`+0x118`) and `bounce_maximum_range` (`+0x11c`), with the velocities (`+0x23c`, `+0x240`) and gravity scales (`+0x224`, `+0x230`). `0x823400d8` tests the definition flag `+0xf8` bit 5 (`travels_instantaneously`); when set it steps the projectile along its whole velocity vector (`0x8233f130` on `body +0x78..`), and when the definition's conical-spread count (`+0x294`) is nonzero it copies the projectile body (`0x1f8` bytes) first, for the pellet fan below. E for the flag test, the calls and the loop's range terms; S for "one step along the whole vector".

**Verdict: the beam is a projectile, not a ray.** It is a projectile with `travels_instantaneously`, stepped through its range in the tick it is created: Halo 2's own mechanism (definition `+0xbc` bit 5, `fa100` stepping `f8eb0`, `weapon_fire/shots.rs`), with Halo 3's overpenetration responses and an area damage at the hit. Slice 9 needs no new ray system: it reuses the instantaneous path and adds the Halo 3 response fields (`only_against_units_except_giants`, chance) and the `jpt!` spike fields. The tracer (barrel 0) is the same flag with no damage, fired while charging.

### Spike and firebomb grenade projectiles; the conical spread

| Fact | Mark |
|---|---|
| Spike (`claymore_grenade`): flags `0x18406` (ballistic aiming, detonation max time if attached, phantom volumes, dangerous when inactive, AI stimulus when attached), timer starts when at rest, timer 0.65 s, arming 1.3 s, danger radius 1.0, 11 material rows with `attach` (never against wuss players) on four. `brute_grenade` block, one element: angular velocity min and max 20.944 rad/s (1200 degrees/s), spin -2.618, angular damping 10, drag angle k 6, drag speed k -3, drag exponent 1, attach sample radius 0.05, attach acceleration k 24, s 80, e 1, damping 20. Explosion `jpt!`: radius 0.5 to 1.0, damage 50, category grenade | E |
| Firebomb (`firebomb_grenade\projectiles\firebomb_grenade`): flags `0x403` (oriented along velocity, ballistic aiming, phantom volumes), timer starts after the first bounce off any surface, timer 0.05 s, `minimum_velocity` 100, collision radius 0.2, `impact_damage` `firebomb_grenade_impact`, no `detonation_damage`, `fire_bomb_grenade` one element `projection_offset` 1.0. Sibling projectiles: `primary_impact`, `secondary_impact`, `tertiary_impact_spawn`, `tertiary_impact`; none has a cone block | E for the data; the detonation `effe` spawns them (read 2026-12-07, [slice 7](2026-12-07-h3-weapons-slice-7.md)) |
| `conical_spread` is not a grenade block: only `shotgun_bullet` and `excavator_shard` set it (yaw count 3, pitch count 5, exponent 1.0, spread 0.1309 rad = 7.5 degrees; both `travels_instantaneously`, range 6 and 8): the pellet fan, 15 rays. The step wrapper `0x823400d8` branches on its count | E |
| No reader of `brute_grenade` or `fire_bomb_grenade` was located; the spike's attach and drag code is unread | gap |

### Melee data the weapon carries

| Fact | Mark |
|---|---|
| `weap` fields (tag references to a damage effect and a response, one enum): `player_melee` `+0x240`/`+0x250`, first, second and third hit `+0x26c/+0x27c`, `+0x28c/+0x29c`, `+0x2ac/+0x2bc`, `lunge` `+0x2cc/+0x2dc`, `empty` `+0x2ec/+0x2fc`, `clang` `+0x30c/+0x31c`, `clang_effect` `+0x32c`, `melee_damage_reporting_type` `+0x33c`, `damage_pyramid_depth` | E |
| Retail: assault rifle, battle rifle and the like set first, second and third hit to `strike_melee`, `strike_melee`, `smash_melee` with response `globals\trigger_melee`. Energy blade: first hit and `lunge` `dash_melee` (lunge response `globals\trigger_lunge`), `empty` `strike_melee`, `clang` `clang_melee`, `clang_effect` `sword_clash`, `aged_weapon` `energy_blade_useless`; flags `melee_only`, `allows_unaimed_lunge`, `use_empty_melee_on_empty`, `weapon_ages_with_each_kill`, `cannot_fire_at_maximum_age`. Gravity hammer: first to third `smash_melee`, `lunge` `crush_melee`, `empty` `smash_melee`; flags `melee_only`, `allows_unaimed_lunge`, `use_empty_melee_on_empty` | E |
| The melee action starts animation mode `0x13`. Which hit it is lives in the animation graph's state chain, not in a counter on the weapon; the weapon supplies the damage effect by hit index. The reader of the weapon's six melee fields was not located (the scans found no function reading two of them) | S, gap |
| Clang: the clash trigger was not located | gap |

### Idle arms 0 to 5 against Halo 2's

Read from `0x820fe428` (state 0, by `d +6`) against `weapon/triggers.rs`. The trigger state at body `+0x21c + 12 i` is: `+0` state, `+1` byte (lock-on hold counter, arm 5), `+2` byte (a minimum-hold countdown set by arm 0), `+4` short (the countdown), `+6` flags short (bit 0 re-arm, `0x8` and `0x10` first and second owner shot, `0x20` spewing, `0x40` fired by held input, `0x100` and `0x200` lock-on), `+8` effect handle. The first-pass table above says `+2` countdown and `+4` flags: that misread a `puVar + 1` index; the countdown is the short at `+4` and the flags the short at `+6` (E: `*(short *)(p + 1)` and `*(ushort *)(p + 6)`). Halo 2's body has a word countdown at `+2` and flags at `+4`, so the two records differ and the Halo 3 trigger state is its own record.

| Arm | Halo 2 (`triggers.rs`) | Halo 3 | Same? |
|---|---|---|---|
| 0 spew | start barrel `+8` while input down or held; bit `0x20`; stop on release | same start and stop; the first start also sets the byte at `+2` to `seconds * tick + 0.5` (clamped to `0xff`), decremented by the loop: a minimum hold | differs: the hold byte |
| 1 latch | not down: set bit 0 and stop; down with bit 0: start and clear | same; plus, for tracking type 1 (`weap +0x408`) with a target, acquires (`0x82351028`) and sets a lock (`0x8234e510`) | differs: lock-on |
| 2 latch_autofire | the owner's two shots by `+0x18` and `+0x1a` (0 begin barrel, 1 fire, 2 owner fire, 3 other barrel); not-ready reset of three body bytes | same table; action 1 means charge (`0x8234e3d8`, `0x8234e700`), action 2 means track (`0x8234e498`, `0x8234e510`); guard bytes `+0x178..+0x17b`; release clears bits `0x18` | differs: actions 1 and 2 |
| 3 | fire while an input is on (`can_fire`, `fire`) | start a charge (state 1) when down or held and `0x8234e3d8` allows; shared with 7 | differs in meaning (`charge`) |
| 4 latch_zoom | not down: set bit 0, release both barrels; down with bit 0: barrel by a body flag (bit 6), start | same shape; the barrel by weapon flag word `+0x176` bit 7 | same, H3's flag word |
| 5 latch_rocketlauncher | owner test and owner set, else second barrel | adds a hold timer from `d +0x8c`, lock acquire (`0x82351120`) and set (`0x8234e608`), bits `0x100`, `0x200` | differs: lock-on |

Arms 0, 1, 2, 3 and 5 differ; 4 matches. The Halo 3 loop is its own port that calls Halo 2's start, stop and fire helpers as host methods, not a patch into `triggers.rs`.

### The HUD input dispatch (decides choice 11)

Halo 3's input function is `0x821364b0(default, user_state, input, anchor, widget_kind)`. Input `0xc` (grenade selected): widget kinds 6 to 9 (human, plasma, brute, fire) return 1 when `kind - 6` equals the selected slot (`state[0x10e]`), else 0; any other kind returns the default. Input `0xd` (grenade count) returns `state[0x10f + (kind - 6)]`: the count of the widget's own slot, not of the selected one. The user state is built at `0x8212db38`: `[0x10e]` is the unit's `+0x28a`, `[0x10f..0x112]` the four counts, and the gate flags short at `+0x41a` gets bit `selected + 2` when the selected slot's count is positive (`0x8212ef8c`), so bits 2 to 5 are "human, plasma, brute, fire selected with a count" (E).

Halo 2's dispatch (`0x0013ad48`, read in the `h2` project): the input byte `+0x04` selects 0, 1, 2, 3, 16 to 19, 20 (frag count, `+0x38`), 21 (plasma count, `+0x3a`), 22 (a time value), 24 (one minus a gauge), `0x30` to `0x38`; every other value, including 23, 25 to 31 and `0x28` to `0x2f`, yields 0 (E, compare chain `0x0013ad75..0x0013af2a`). "Bytes 22 and above may be free" is wrong for 22 and 24.

Recommendation: slots 0 and 1 keep Halo 2's inputs 20 and 21 and gate bits 2 and 3; slots 2 and 3 take the free input bytes `0x28` and `0x29` (counts) and the free gate bits 4 and 5 of `show_when_a` and `hide_when_a` (`nhdt.txt` marks them `_`), the same `slot + 2` rule Halo 3 uses. The widget's slot picks the input, as in Halo 3.

## Not traced

- The grenade select (switch input), the count decrement on a throw and the projectile spawn at the release keyframe: the scans did not find them.
- The spike's attach and drag code (the data is read, its consumer is not); the firebomb's detonation `effe` and the fire projectiles' own update.
- The melee hit-number selection and the sword clang trigger: the weapon fields are read, their reader is not.
- States 3 to 7 beyond the calls named; weapon aging.

These are the research slices of [h3-weapons.md](../weapon-sim.md).
