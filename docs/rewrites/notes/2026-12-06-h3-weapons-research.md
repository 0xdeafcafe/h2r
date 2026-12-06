# Halo 3 weapons: research (2026-12-06)

Research for [h3-weapons.md](../h3-weapons.md). Base commit `f5c2830703`.

Sources: Halo 3's `default.xex` in the `h3` Ghidra project (no symbols, addresses as Ghidra loads them); Assembly's retail Halo 3 plugins `weap`, `matg`, `bipd`, `chgd`, `chdt` (`weap`, `eqip`, `proj`, `jpt!` already live as `crates/tools/h3map/src/defs/*.txt`); this repository's Halo 2 definitions (`crates/formats/tags/src/defs/item.txt`, `unit.txt`, `proj.txt`, `matg.txt`, `nhdt.txt`) and native sim (`crates/rewrites/sim-objects/src/weapon/`, `unit_update/`, `kinds/unit.rs`, `crates/rewrites/sim-net/src/events.rs`). Nothing from `summers-aaron/halo-3` or blam-tags' Xbox 360 code.

Reproduce: copy `disc/ghidra/h3` to a folder whose path has no dot-prefixed part, open the copy with `analyzeHeadless ... h3 -process default.xex -readOnly -noanalysis` and a probe script (the shape of the one in [the bipeds note](2026-12-06-h3-bipeds-research.md): clear the no-return flag on the register helpers `0x8258dc00..0x8258e800`, then `dec`, `words`, `find32`, `scanoff`). The shared project was not written. Retail tag data: a scratch Python reader over `scripts/h3-sandbox-inventory.py`'s map reader (`disc/halo3.iso`, the 11 multiplayer maps that open (19 map names tried)), printing the `weap` triggers, barrels and magazines and the `matg` grenade block through the `weap`/`matg` layouts; not committed.

Marks: **E** read from decompiled code or retail bytes; **S** inferred, not proved.

## Weapon object

| Fact | Where | Mark |
|---|---|---|
| The `weapon` type record is at `0x8273d620` (name `weapon`, group `weap`); parents `object` `0x8273d030`, `item` `0x8273d518` (listed at `+0xbc..+0xc4`) | memory | E |
| Its slots: `+0x28` init `0x82349a08`, `+0x2c` `0x82349958` (sets item flags, adds a constant to a timer), `+0x3c` update `0x820fe428`, `+0x4c` `0x821009f0` | memory | E for the addresses, S for "init/update" |
| `0x82349a08` (init): sets the power ramp words (`+0x19c`, `+0x1a0`) to the constant at `0x8202251c`, clears the charge amount, copies each magazine's loaded and inventory counts from the definition (magazine body `+0x23a`, stride `0x18`), sets every trigger's lock handle (`+0x224 + 12 i`) to none, every barrel's marker byte to `0x7f` (`+0x1b4 + 0x34 i`), all by the definition's `+0x444/0x450/0x45c` counts | decompile | E |
| Body layout read by the update: flags word `+0x174`/`+0x176` (bit 1 overheated, bit 2 cooling, bit 3 spew, bit 4 power-on pending, bit 5 power-off), heat `+0x18c` (word 99), trigger state `+0x21c + 12 i` (`+0` state byte, `+1` counter byte, `+2` countdown short, `+4` flags short, `+8` effect handle), barrel `+0x1b4 + 0x34 i` (`+1` state byte, `+4` flags short with bit 0 "fire requested", `+6`/`+8`..), target handle `+0x1a4`, charge amount `+0x190` | `0x820fe428` | E for the offsets, S for the names |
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

`crates/rewrites/sim-objects/src/weapon/triggers.rs` (`fe5ff..fefee`) runs the same eight-state shape: trigger state byte at body `+0x20c + 12 i`, barrels at `+0x1a4 + 0x34 i`, idle arms by `+6` for 0 to 5, states 1, 2, 3 and 7, 5, 6, calls `102540` (start), `102f70` (stop), `103a90..106280`. Halo 3's definition trigger is `0x90` bytes (Halo 2's `0x40`: `item.txt` stops at `charging_damage_effect`); a Halo 3 tag reference is 16 bytes, Halo 2's 8. The arms of 6 and 7, the charge-amount ramp from `charged_drain_rate`, the discharge and lock-on fields, and weapon type 7's overheat latch have no Halo 2 counterpart. The per-arm diff of 0 to 5 is not traced (see [Not traced](#not-traced)).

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
| Halo 2 network events 14 (grenade throw starts, payload 2, one bit `w0`, valid 0 or 1) and 22 (grenade release, `w0` one bit, position, direction; valid 0 or 1) | `crates/rewrites/sim-net/src/events.rs` | E |
| `proj` blocks the importer drops: `brute_grenade` (`+0x27c`, 12 floats: angular velocity bounds, spin, damping, drag angle, speed and exponent, attach sample radius, attach acceleration k, s, e, damping), `fire_bomb_grenade` (`+0x288`, `projection_offset`), `conical_spread` (`+0x294`, yaw and pitch counts, distribution exponent, spread) | `h3map` `defs/proj.txt` | E |
| The converter's stand-in: a Halo 3 grenade pickup becomes a Halo 2 grenade of its role's type, thrown by the globals' (Halo 2's) grenade; spike and firebomb grenades are not converted | `arsenal.rs` (`EquipmentKind::Grenade`), [weapons.md](../../tools/h3/weapons.md) | Code |

## What the importer drops

From `rg -n 'not converted|no Halo 2' crates/tools/h3convert/src/arsenal.rs` and [sandbox-audit.md](../../tools/h3/sandbox-audit.md), sorted by whether a multiplayer tag sets the field (the retail table above):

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

## Not traced

- The per-arm difference between Halo 2's idle arms 0 to 5 and Halo 3's (the table above names the new arms only).
- State 3 and 7, 4, 5 and 6 beyond the calls named.
- The grenade select, throw start, release and projectile spawn.
- How the beam projectile (`spartan_laser_beam`) is built and damages: whether it is instantaneous, a contrail with a line trace, or a `proj` flag; the HUD's heat gauge for weapon type 7.
- The projectile update's use of the brute-grenade, firebomb and conical-spread blocks.
- The melee combo's selection (which hit number, timers) and the sword's clang.
- Weapon aging.

These are the research slices of [h3-weapons.md](../h3-weapons.md).
