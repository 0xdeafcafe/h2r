# Halo 3 weapon kinds

Status: Layouts and converter built (slices 0, 2 and 3: the `weap`, `proj` and `matg` extensions, the readers, the converter writing them; disc tests written, not run). The behaviour is Design: the converter maps the Spartan laser to a rocket launcher type, folds the spike and firebomb grenades into the plasma grenade, and drops the fields listed in [Data read from Halo 3](#data-read-from-halo-3) ([weapons.md](weapons.md), [sandbox-audit.md](sandbox-audit.md)). The slices at the end are the build order.
Code: `crates/games/h3-sim/` (the system, shared with [h3-bipeds.md](bipeds.md); new: `weapon/`, `grenade/`), `crates/engine/sim-objects/src/weapon_steps.rs` (the seam), `src/weapon/registered.rs` (the hook), `src/weapon/triggers.rs`, `src/grenade_steps.rs` (the grenade seam), `src/unit_update/state.rs`, `src/kinds/unit.rs` (the branches), `crates/formats/tag-defs-data/defs/item.txt`, `proj.txt`, `matg.txt` (the `weap`, `proj` and `matg` extensions), `crates/engine/sim-tags/src/grenade.rs` (the slot reader), `crates/games/h3-map/src/weapon.rs` (the Halo 3 readers), `crates/games/h3-convert/src/arsenal.rs` (the writer), `crates/engine/sim-net/src/events.rs` (events 14 and 22). Tests: `crates/games/h3-sim/src/weapon/tests.rs`, `melee_tests.rs`, `src/grenade/`, `src/projectile/tests.rs`.
Switch: none. A weapon, projectile or globals tag carries the Halo 3 marker or it does not ([Which objects](#which-objects)).
Research: [notes/2026-12-06-h3-weapons-research.md](notes/2026-12-06-h3-weapons-research.md).

```text
 halo3.iso                    tag store                                   sim tick, 30 Hz
 ─────────                    ─────────                                   ───────────────
 weap (H3)  ──┐               spartan_laser.weap     retail bytes: the     weapon::update trigger loop
 proj (H3)  ──┼─ h3-convert ─► same-meaning fields    ─────────────────────► (Halo 2's, sim-objects)
 matg (H3)  ──┘               extension past retail:                         │ weap·h3 and an H3-only kind?
 chgd, chdt ─► nhdt           H3-only fields; marker weap·h3                 ├─ no ──► Halo 2's arms, unchanged
                                                                             └─ yes ─► h3_sim::weapon::*
 unit control ─ throw, switch grenade ───────────────────────────────────►  h3_sim::grenade (four slots)
```

Halo 3's weapon kinds that Halo 2 lacks run Halo 3's behaviour, ported by hand to Rust from the Xbox 360 `default.xex` and written as systems of the native sim: the Spartan laser's charge trigger (`spew_charge`, weapon type 7), the sword charge (`sword_charge`), the spike and firebomb grenades with their projectile blocks, and the lock-on timing. No Halo 3 code is lifted. Their data rides in an engine extension of the converted tags (the `vehi` scheme), not in the nearest Halo 2 field. A weapon of an ordinary kind (a rifle) keeps Halo 2's update on its retail fields.

## Which objects

| Object | Halo 3 behaviour | Rule |
|---|---|---|
| `weap` with trigger behaviour 6 or 7, or weapon type 7 | charge, discharge, heat latch ([The trigger arms](#the-trigger-arms)) | runs `h3_sim::weapon` when the tag is `weap·h3` and carries the extension |
| `weap` with lock-on times | hold, acquire and grace ([Lock-on](#lock-on)) | the same |
| `weap` with the Halo 3 melee fields | combo, lunge, clang (choice 8) | the blows and the clang are chosen by `h3_sim::weapon::melee` ([Melee](#melee)); the hit test's hook calls it |
| `proj` with `brute_grenade`, `fire_bomb_grenade` or `conical_spread` | spike attach, firebomb spread ([Grenade projectiles](#grenade-projectiles)) | `proj·h3` |
| `matg` | four grenade slots, each with throw effect, pickup and projectile | `matg·h3`; read for the unit's slots |
| `bipd`/`unit` holding grenades | counts and selection for four types | `h3_sim::grenade` when the match's globals are `matg·h3` |
| everything else (rifles, rockets, the sword's held model) | Halo 2's update on the converted retail fields | unchanged |

Without the extension a marked tag logs a named gap once per definition and runs Halo 2's arm ([h3-bipeds.md](bipeds.md), "Which objects"). The match's `movement` model does not gate these kinds: Halo 2 has no behaviour of them to fall back to, and the converter already refuses them under the `halo1` and `halo2` sandboxes (aliases in `halo2.sandbox.yaml`).

## What Halo 3 does

Halo 3's weapon update (`0x820fe428`, the `weapon` record's `+0x3c` slot at `0x8273d620`) runs the same eight-state trigger loop as Halo 2's (`weapon/triggers.rs`, `fe5ff..fefee`): trigger state at body `+0x21c + 12 i`, barrels at `+0x1b4 + 0x34 i`. Halo 3's definition trigger is `0x90` bytes against Halo 2's `0x40`. The additions, read from the XEX ([the note](notes/2026-12-06-h3-weapons-research.md#trigger-loop-0x820fe428-body-of-the-update)):

| Piece | Where (XEX) | Does |
|---|---|---|
| Idle arm 6 `spew_charge` | `0x820fe428` | like charge (3) but a fresh press is required (bit 0); the charge begins at `0x8234e700`; releasing stops barrels `+8` and `+0xa` |
| Idle arm 7 `sword_charge` | same arm as 3 | charges as 3; at discharge builds a 0x3c-byte melee damage request for the holder's target (`0x8234d090` calling `0x820edff8`) |
| State 1 charging | `0x8234e700`, `0x8234cfa8` | countdown of `charging_time`; at zero state 2 with a countdown of `charged_time`, unit event `0xd` |
| State 2 charged | `0x820fe428` | `charged_drain_rate` added to the charge amount (`+0x190`), clamped to 1; `overcharged_action` at the countdown (explode `0x8234e9d8`, discharge `0x8234d090`); early release cancels or fires by `cancelled_trigger_throw` |
| Discharge | `0x8234d090` | stops the charging effect, plays the discharge effect and damage, with `spew_time` goes to state 4, else starts barrel `+0xa` (the laser's beam) |
| Weapon type 7 | `0x820fe428`, `0x8234e2f8`, `0x823512d0` | the overheat latch: while a heat-generating barrel burst runs the overheated state is deferred; reset sends unit event 0; the can't-fire test refuses by heat |
| Lock-on | trigger `+0x84..+0x8c`, states 5 and 6 | hold, acquire and grace times; the target handle at weapon `+0x1a4` |
| Grenades | `matg +0x11c` (four elements), `bipd +0x284/+0x286`, unit body `+0x28a..+0x28f`, unit actions `0x82396790` and `0x82396930` | type and count; the unit's throw (animation mode `0x22`) and equipment modes; the select, decrement and spawn are not located ([the note](notes/2026-12-06-h3-weapons-research.md#the-units-grenade-state)) |

The Spartan laser is one trigger (behaviour 6) with two barrels: barrel 0 a tracer fired while charging, barrel 1 the beam, whose heat per round fills the meter in one burst. Retail multiplayer maps use behaviours 0, 1, 2, 4 and 6 only; 3, 5 and 7 are unused there ([the note](notes/2026-12-06-h3-weapons-research.md#retail-weapon-data)).

## Data read from Halo 3

The converter reads Halo 3's tags through `h3-map`'s definitions (`weap.txt`, `proj.txt`, `eqip.txt`, plus a full `matg` grenade block). A field with a Halo 2 twin of the same meaning goes to that retail byte; the rest goes to the extension.

| Halo 3 source | Fields the system reads | Lands in |
|---|---|---|
| `weap +0x406` weapon type | 7 (`splaser`), 3 | retail `weap +0x292` carries 0 to 5 as today; the Halo 3 value in the extension (choice 2) |
| `weap` trigger `+0x6` behaviour | 6, 7 | the sidecar block (choice 2), as the value; the retail byte keeps the nearest retail value |
| `weap` trigger `+0x28..+0x2c`, `+0x1c..+0x24` | charging time, charged time, overcharged action, cancelled throw, spew time | retail trigger fields (same meaning) |
| `weap` trigger `+0x50`, `+0x60`, `+0x64`, `+0x74` | continuous damage response, `charged_drain_rate`, discharge effect and damage | the trigger sidecar |
| `weap` trigger `+0x84..+0x8c` | lock-on hold, acquire, grace | the trigger sidecar |
| `weap` barrel flags above bit 13, `+0x48..+0x50` look-pitch error, `+0xe8` age per round, damage reporting type values above Halo 2's | beam follow, one effect per burst, aim error, weapon aging, stat names | the weapon extension |
| `weap` melee `+0x26c..+0x31c`, `+0x32c` | three combo hits, lunge, empty, clang and its effect | the weapon extension (carried, run by choice 8) |
| `proj +0x27c`, `+0x288`, `+0x294` | brute grenade (attach, drag, spin), firebomb offset, conical spread | the projectile extension |
| `matg +0x11c` grenades | four elements: maximum count, throwing effect, pickup equipment, projectile | the `matg` extension (choice 4) |
| `bipd +0x280..+0x286` | grenade velocity, type, count | retail `unit +0x1b0..+0x1b6`; type values 2 and 3 are Halo 3's spike and firebomb |
| `chgd +0x9c..+0xcc`, `chdt` | four grenade switch tags, widget kinds 6 to 9, pickup flags, inputs `0xc`, `0xd` | the HUD step, see [HUD](#hud) |

Not read: `deployed_vehicle`, `tossed_weapon`, power-on and power-off effects, secondary and crate projectiles (no multiplayer weapon sets them), `material_effects` (an effects concern, [h3-particles.md](../../engine/native-render/h3-particles.md)), `magazine_equipment` (the ammunition equipment is never placed), the custom powerup and the deployable equipment.

## The extension bytes

The scheme is the `vehi` one ([tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine extensions"): bytes past the retail root, opened by the `h2ex` signature, `retail=` on the group line, `beside=` per field, read only when the tag is `·h3` and the root is the full size (`StructDef::extension_present`). A retail Halo 2 `weap`, `proj` or `matg` keeps its root and round trips byte for byte.

| Group | Retail root | Extension fields (`defs`; the offsets are the `.txt` files') | Shown beside |
|---|---|---|---|
| `weap` | `0x31c`, to `0x364` | `extension_signature` (`0x31c`); `h3_weapon_flags` (`weapon_flags` whole, Halo 2's bits 18, 20, 21 and 28 mean other things), `h3_secondary_flags`; `h3_weapon_type` (the `+0x406` enum, 7 the laser); `h3_melee_damage_reporting_type`; `empty_melee_damage` and `_response`, `clang_melee_damage` and `_response`, `clang_effect`; blocks `h3_triggers` and `h3_barrels` | `weapon_flags`, `weapon_type`, `melee_damage_reporting_type`, `lunge_melee_response`, `triggers`, `barrels` |
| `weap` `h3_triggers` element (`0x2c`) | per trigger | `behavior_h3` (0 to 7); `charging_continuous_damage_response`; `charged_drain_rate`; `discharge_effect`, `discharge_damage_effect`; `lock_on_hold_time`, `lock_on_acquire_time`, `lock_on_grace_time` | the block |
| `weap` `h3_barrels` element (`0x14`) | per barrel | `h3_barrel_flags` (whole word, bits 14 and up are Halo 3's); `minimum_error_look_pitch_rate`, `full_error_look_pitch_rate`, `look_pitch_error_power`; `h3_damage_effect_reporting_type` | the block |
| `proj` | `0x1a4`, to `0x1ec` | `extension_signature`; `h3_blocks` (which of the three blocks the source had); the 12 `brute_grenade_*` floats; `fire_bomb_projection_offset`; `conical_spread_yaw_count`, `_pitch_count`, `_distribution_exponent`, `_angle` | `flags`, `detonation_damage`, `maximum_range` |
| `matg` | `0x284`, to `0x2fc` (after the bipeds' `0x284..0x2f4`) | block `h3_grenades` (`0x1c` each, two elements: slots 2 and 3, spike and firebomb): `maximum_count`, `throwing_effect`, `equipment` (the pickup `eqip`), `projectile`; every reference is a dependency. Slots 0 and 1 are Halo 2's own `grenades` block (`+0x100`, `0x2c` each: `maximum_count`, `throwing_effect`, `equipment`, `projectile`), which the converter fills and `sim_tags::grenade::Grenades` reads ahead of the extension | `grenades` |

A Halo 3 field with a Halo 2 twin of the same meaning goes in Halo 2's field and has no extension field: the three combo hits and the lunge (`ref_1bc..ref_1e4`, `lunge_melee_*`), `age_generated_per_round`, `heat_generated_per_round` and the trigger's charge, spew and cancel fields. `weapon_type` keeps Halo 2's value range; type 7 lives in `h3_weapon_type` only (choice 12).

Halo 2's trigger and barrel blocks are fixed-stride elements of the retail root, so the sidecar blocks are indexed by element number (choice 2). The signature word is the same `h2ex` the `vehi` extension uses (`defs::EXTENSION_SIGNATURE`).

## How it works

### The trigger arms

```mermaid
flowchart TD
  A[weapon::update, trigger loop: the state byte] --> B{weap·h3 and sidecar trigger behaviour 6 or 7, or type 7?}
  B -- no --> C[Halo 2's arm]
  B -- yes --> D[h3_sim::weapon::trigger]
  D --> E[idle: press with can_fire and bit 0: begin charge, state 1]
  E --> F[charging: countdown charging_time; tracer barrel runs]
  F --> G{released first?}
  G -- yes --> H[cancel: reset, barrels stopped]
  G -- no --> I[state 2: charge amount ramps by charged_drain_rate]
  I --> J[overcharged_action or release]
  J --> K[discharge: discharge effect, spew_time or start the beam barrel]
  K --> L[heat latch: overheated deferred while the beam burst runs]
```

The hook is `weapon/registered.rs`, called at the top of `weapon/triggers.rs` `run`. It asks the game-neutral seam `sim_objects::weapon_steps` (a registry like `steps.rs` and `damage_steps.rs`) whether a step claims the weapon's format and the session's movement model enables it. If so, `h3_sim::weapon::Halo3Weapon` runs the whole loop on the Halo 3 record (countdown `+4`, flags `+6`), kept in the `H3` store (`weapon_mut`), and the host executes the commands it returns (barrel request and unlatch against the Halo 2 body, the rest through `WeaponHost::step_command`). Otherwise, or when the step answers a named gap (lock-on with a host that answers no lock facts), Halo 2's loop runs. The Halo 3 loop is the whole loop, not arm by arm, because the record layout differs; the arms that match Halo 2's are written once in `h3_sim::weapon::trigger`. The gate is the movement key; no separate weapons axis exists yet.

### The heat latch

Weapon type 7 changes the overheat rule: the update does not raise the overheated state while a barrel that generates heat is inside its burst, and the can't-fire test (`0x823512d0`) refuses by heat. `h3_sim::weapon::heat::rule` answers it from `h3_weapon_type` and the barrels; `weapon/state.rs` `heat()` in `sim-objects` skips the overheat start and the cooling while the rule says latched. Source: [the slice 4 note](notes/2026-12-06-h3-weapons-slice-4.md).

### Lock-on

```text
 trigger state 0 --press--> arm 5 (grace byte, held lock?) --> 5 acquiring (acquire time)
 tracking latch (arm 1) ----------------------------------+--> 6 locked   (hold time)
 track action (arm 2) --> 3 tracking --held lock--> 5      |     a player's countdown at 0 drops the lock
 release in 3, 5: fire barrel 0 on the rocket arm or an unexpired grace, reset
```

States 3, 5, 6 and 7 and arm 5 acquire and hold a target (`0x82351028`, `0x82351120`, entries `0x8234e510` for state 6, `0x8234e608` for 5, `0x8234e498` for 3); the hold, acquire and grace times come from the trigger sidecar (`lock_on_hold_time`, `lock_on_acquire_time`, `lock_on_grace_time`, in ticks by the same fused multiply-add as the charge times). `h3_sim::weapon::trigger` runs them on the Halo 3 trigger record; the weapon's lock handle and marker (`+0x1a4`, `+0x17e`) are in `WeaponState` (store version 4).

The world's side comes in as `TriggerTick::lock` (`LockFacts`): whether the holder is a player, whether the lock was refreshed this second, the target's state, and what `0x82351028` finds on the holder and on the owner. The lock sets two commands: `Cmd::TrackIndicator` (the owner unit's indicator, `0x82324878`) and `Cmd::TargetWarn` (the target is told it is tracked, mode 2, or locked, mode 4, `0x82322390`).

The facts are Halo 2's own lock-on, not a second targeting system: `weapon/registered.rs` `lock_facts` calls Halo 2's `106280` and `1061c0` for a player's weapon ([the slice 5 note](notes/2026-12-07-h3-weapons-slice-5.md#where-the-facts-come-from-halo-2s-lock-on) lists the differences). The step's lock states (3, 5, 6, 7 and their countdowns, `TriggerOut::mirror`) are written to Halo 2's own trigger record (body `+20c`, 12 bytes a trigger, state byte and countdown word) after each tick, so Halo 2's readers of a trigger's tracking state (the unit's tracking indicator, the HUD's lock reticle) see the lock the step holds; a trigger not in a lock state is written 0. A host that answers none makes the step name the gap once and Halo 2's loop run. The two commands have no Halo 2 counterpart and are named gaps in the bridge.

The missile pod and the Hornet missile use it; no weapon uses behaviour 5. Source: [the slice 5 note](notes/2026-12-07-h3-weapons-slice-5.md).

### Grenade slots

```text
 unit: slot 0 frag  slot 1 plasma  slot 2 spike  slot 3 firebomb
 counts: slots 0 and 1 in the unit body (retail bytes 0x112..0x113), slots 2 and 3 in the H3 store
 select: cycle over slots whose count > 0 and whose matg element is filled
 throw : animation mode 0x22 (event 14 starts it), release (event 22) spawns the slot's projectile
```

`h3_sim::grenade` owns the slot rules and the counts of slots 2 and 3. The unit's `grenade_index` and `grenade_want` bytes (`unit_part.rs`) take values 0 to 3; `unit_update/state.rs` `registered_pick` is the branch point for `cbec0`'s question: for a `matg·h3` match under the `halo3` key it asks the registered [`sim_objects::grenade_steps::GrenadeStep`], otherwise `kinds::unit::grenade_pick` answers over Halo 2's two slots. The step answers plain data (`Held`: the body's selected, wanted and two counts; `Slots`: all four counts back) and the host writes the body's bytes. Its methods:

| Method | Rule | Mark |
|---|---|---|
| `pick` | `cbec0`'s walk over a ring of four, taking a slot with a count and a filled `matg` element (a maximum above 0 and a projectile) | D, from Halo 2's walk |
| `pickup` | the slot whose equipment (Halo 2's block for slots 0 and 1, `h3_grenades` for 2 and 3) names the item; refused at the slot's maximum; else the count rises, the unit flag `0x4000000` is set and the item consumed; an empty selection selects the slot | E for the rule and the flag, D for the selection |
| `start` | refused with nothing selected, nothing left, or a held weapon with `prevents_grenade_throwing`; else animation mode `0x22` (`0x70` with two weapons), falling back to mode `0x22` with state `0x8a` for weapon modes 0 and 7; the slot is recorded as the throw in flight | E for the modes and the fallback, D for the rest |
| `release` | only for the slot that started; the count falls (unless the match's grenades are unlimited), the slot's `throwing_effect` and `projectile` are named for the host to spawn; an emptied selected slot moves the selection to the next with a count | D |
| `drops` | per slot in order, one equipment item per count, each count to 0 | E |
| `loadout` | the biped's type and count fill their slot, then the variant's four counts replace the counts, each clamped to the slot's maximum; with nothing wanted the first slot with a count is selected | E for the clamp and the selection, D for the order of the two |

Slots 0 and 1, the selected byte and the wanted byte stay in the Halo 2 unit body; slots 2 and 3 and the throw in flight live in the `H3` store (`GrenadeState`, store version 4), so the net capture of the body's word (`sim-bridge` `net_world/capture.rs`) is unchanged. Events 14 and 22 carry the slot in two bits for every match (`sim-net` `events.rs`; Halo 2's retail encoders send one, so those two have no differential test against the lifted code). The throw reads the slot's table element (throwing effect, projectile; Halo 2's block for slots 0 and 1, `h3_grenades` for 2 and 3) and the unit's `grenade_velocity`. The step still runs the throw for all four slots of a `halo3` match: Halo 2's start `e7730` is replaced whole there, so slots 0 and 1 are not left to the retail throw (a per-slot hand-back would be a new split of `grenade_steps::begin`, not a deletion).

Live today: the pick, the throw's start, the pickup, the spawn loadout and the death drop. `sim-bridge` `UnitCalls` answers the seam for the pick (the H3 store, the globals' table, the format). `sim_grenade` (`sim-bridge`) replaces Halo 2's throw start `e7730` and pickup `ccba0`, the two functions that index the body's count bytes by slot. For a `halo3` match with converted globals both run the step: the start asks `grenade_steps::begin` (the step's `start` and `release` together, because Halo 2 makes the grenade object and takes the count when the throw starts, and the step takes it at its release), makes the object from the projectile the step names (`b7930`, `b7b40`, hand marker `b8d30`, link `b93b0`) and writes the body's selected, wanted and two counts back; the pickup asks the step's `pickup`. Every other match runs Halo 2's own logic in the same functions. The release `e7900` is typed too (below). The spawn loadout is `cce00`, the starting profile (`UNIT_PROFILE_APPLY`; the profile index in `ax`, the unit, a fresh flag and the weapons' mode on the stack), ported whole in `sim_grenade`: Halo 2's weapons, shield values and two count bytes are kept; for a `halo3` match with converted globals the profile's two counts go through the step's `loadout` (a fresh unit takes them as slots 0 and 1 and empties slots 2 and 3 and the throw in flight; a top-up adds to slots 0 and 1 one slot at a time). The biped definition's own grenade type and count are not applied: Halo 2's creation reads none (no guest function indexes the counts from the definition), so `Loadout.kind` is only the top-up's slot. The death drop is `sim_grenade::destroyed`, called from the unit's destruction `e6460` (`sim_damage_appliers`, both its own entry and the inline call in `d6bc0`): the step's `drops` names one equipment item per count, each is made at the unit's position (`b7930`, `b7b40`) and the counts, selection and throw are cleared; then the step's `forget` removes the unit's store state. Halo 2 has no grenade drop (its actor upkeep `1e2a90` only clears an AI unit's counts), so a Halo 2 match runs nothing there.

The release (`sim_grenade::release`, point `UNIT_GRENADE_RELEASE`) is Halo 2's `e7900` ported whole: the grenade made at the start leaves the hand (`b9a90`) and flies. A remote player's throw goes over the network (`a91c0`); a blocked throw, or one the eye cannot see (`bc1d0`), deletes the grenade; a seat with flag bit 11 hangs it on the seat's marker (`b8d30`, `fd560`).

An actor's velocity is the AI's (`1ff360`); a player's grenade is placed from the eye by the globals' player information `+0x60..+0x68` (`b75a0`); the velocity is the unit definition's `+0x1b0` along the aim, a drop at the throw state's `+0xe` of `+0xf` blends in a draw of 0.6 to 1.4 (`259d0`), the support velocity is added (`109e00`) and the change applied (`fa820`).

A unit with no actor whose definition a registered `grenade_steps::LaunchStep` claims (`launch_for`, by the definition's format; Halo 1's `h1_sim::grenade::Halo1Launch`) gets the step's placement and velocity in place of the player, velocity, drop and support rows. The host fills its `Throwing` from the body (position `+0x64`, aim `+0x168`, crouch `+0x2c4`, player `+0x13c`, parent `+0x14`, the grenade's velocity `+0x88`) and, for a throw cut short under a full share, a `DropShare` with one `259d0` draw from 0 to 1.

Open: the XEX's own select, decrement and release spawn were not located (slice 1), so every rule marked D is this port's, built from the retail data and Halo 2's walk. The drop and `forget` run only for a unit destroyed through `e6460`: the corpse's own deletion (`b8540` called directly, as the AI's and the garbage collector's paths do) reaches neither, and no named point exists for a unit's death by vitality, so a unit that dies and is deleted that way drops nothing and keeps its store state until its datum's next fresh loadout empties it. The profile's top-up adds a signed sum with no clamp of Halo 2's own. The step's `release` is called at the start, so its recorded throw never stays in flight. All four types (frag, plasma, spike, firebomb) take this path: the count of the selected slot alone falls and the slot's own projectile is made (`h3-sim` `grenade/tests.rs`, `every_type_of_grenade_spends_one_of_its_own_...`); the XEX's own release was not read, so that rule stays D. A pickup the slot's maximum refuses skips `1e9070`, which Halo 2 calls first. `ThrowCtx::of_match` takes the unlimited setting from `grenade_steps::unlimited()`, set by `game-core` from the variant ([the slice 6 note](notes/2026-12-07-h3-weapons-slice-6.md#left-unread-or-unported)).

### Grenade projectiles

The spike grenade (`brute_grenade` block: spin, angular damping, drag, attach sample radius and acceleration) spins, drags and attaches to what it touches, accelerating toward the attach point. The firebomb carries `fire_bomb_grenade` (`projection_offset` 1.0) and fire children (`primary_impact` to `tertiary_impact`) that its detonation effect spawns; it has no cone. Both are branches of `sim_objects::projectile_step` taken for `proj·h3` with the extension, ported by `h3_sim::projectile`. A spike stuck to an object keeps its position and its settling direction (`ProjectileState::target`) in that object's frame (`local_in`, `local_dir`), and `follow` and `settle` turn them to the world by the frame's present axes, so the stuck spike moves and turns with what it hit. Halo 2's plasma grenade sticks (`proj.txt`, attach responses) but has no spin or drag law; they are not mapped onto it. `conical_spread` is the shotgun's and the mauler's pellet fan (3 by 5 rays at 7.5 degrees, instantaneous projectiles), not a grenade block: it belongs to [The beam](#the-beam)'s instantaneous path ([the note](notes/2026-12-06-h3-weapons-research.md#spike-and-firebomb-grenade-projectiles-the-conical-spread)).

### The beam

The beam barrel fires the projectile `spartan_laser_beam`: flags `travels_instantaneously`, `overpenetration_detonation` and `rc1_overpenetration_fixes`, range 120, speed 4000, collision radius 0.15, nine material rows (overpenetrate on units, chance 1.0, `only_against_units_except_giants`), and a `detonation_damage` effect (radius 0 to 0.6, damage 20, spike radius 0.15, spike bump 94). The tracer is the same flag with no damage. Halo 3's step (`0x823400d8`) moves such a projectile along its whole velocity in the tick it is created, which is Halo 2's own instantaneous path (definition `+0xbc` bit 5, `weapon_fire/shots.rs`). The beam is therefore a projectile on that path, with Halo 3's response fields and `jpt!` spike fields added, and no ray system (choice 7; [the note](notes/2026-12-06-h3-weapons-research.md#the-spartan-lasers-beam-decides-choice-7)). The same path runs the pellet fan (`conical_spread`): `barrel::spawn` multiplies the barrel's projectiles by the tag's `yaw * pitch` (`weapon_fire::fan`, read from the extension of a tag whose format is not Halo 2's) and turns each ray's direction by one cell of the grid, after Halo 2's own cone and pattern.

### Melee

Close enough, not Halo 3 exact (owner, 2026-12-07). Halo 2's melee path keeps the strike, the lunge's strike (the dash is Halo 3's `WeaponStep::lunge`, [bipeds.md](bipeds.md) choice 6) and the hit test; Halo 3's numbers reach it through the converted tag: the player blow, the three combo hits (`n1st_hit_melee_damage` .. `n3rd_hit_melee_response`, Halo 2's `+0x1bc`..`+0x1e4`) and the lunge blow in Halo 2's fields, the empty and clang blows and the clang effect in the weapon extension. `WeaponStep::melee` (`weapon_steps.rs`: `MeleeIn`, `MeleeOut`, `Blow`; the default answers a gap) is the seam; `h3_sim::weapon::melee::MeleeDef::strike` picks in this order (**D**, the XEX's hit selection is not located):

| Order | When | Lands |
|---|---|---|
| 1 | `prevents_melee_attack` | nothing |
| 2 | the struck unit is meleeing with a weapon of the same kind and this weapon has a clang blow | the clang: neither blow lands, the clang effect plays |
| 3 | a lunge, and a lunge blow | the lunge blow |
| 4 | no rounds, `use_empty_melee_on_empty`, an empty blow | the empty blow |
| 5 | hit 1, 2 or 3 of the combo, and the weapon names that hit | the combo blow |
| 6 | otherwise | `player_melee_damage` |

`melee::clangs` is the pair's rule: two weapons meeting clang when each has a clang blow and neither prevents melee. The caller is `sim_bridge::sim_melee`: one hook at `UNIT_MELEE_TARGET` (`0xcf954`, an instruction entry of the lift, inside the hit test `0xcf3d0`), after the test has found its target and chosen the damage effect (`ebp`, response `[esp+0x1c]`, target `ecx`, unit `[esp+0x190]`, kind `[esp+0x194]`). It reads the unit's held weapon (slot `+0x212`, handles from `+0x218`) and the facts: `lunging` and `combo` from the kind (the table at `0xcf808` picks the `+0x1bc`/`+0x1cc`/`+0x1dc` block or the lunge's `+0x1ec`), `struck_in_melee` from the target (a biped in the melee physics mode, or one that struck this unit within three ticks), then asks `sim_objects::melee_hook::decide`. For a weapon the match's step runs it writes the blow's datums to `ebp` and `[esp+0x1c]`; a prevented melee or a clang sets the target to none so no hit lands. A clang is remembered for three ticks, so the struck unit's own hit test on this unit is cancelled too. Every other weapon runs Halo 2's code unchanged. The clang effect is queued by the hook (`melee_hook::queue_effect`, at the point halfway between the two units, the direction between them as its forward; an instruction entry cannot call the guest) and played by the next weapon update (`weapon::update` drains the queue into `WeaponHost::step_effect_at`; `sim_weapon` builds the `0x60`-byte descriptor, the chain point `0x1763a0` from the point and direction, and calls Halo 2's effect spawn `0x175fa0`, the one the projectile's effects use). It plays one tick late, at the units' midpoint rather than the hit test's contact point. Open: when neither unit is known to be meleeing at the first of two hit tests, that first blow lands.

**Area blows (the gravity hammer).** A blow a step runs whose damage effect has a radius (`jpt!` `radius`, upper bound above 0; the converter copies it, `DAMAGE_FIELDS`) also lands as an area damage. The hook queues a `melee_hook::PendingArea` (the effect, the striker's owner words from its body `+0xc4`/`+0xc8`/`+0xc2` as a projectile's burst copies them, the struck object, the target's position, the direction from the striker); the next weapon update plays it through `WeaponHost::step_area_damage` (`sim_weapon`): the damage init `0xd6660`, the owner, position and direction written over the record (the layout of `sim_effects::damage::record`), then `0xd6c80(record, target)`, the call a projectile's burst makes. The struck object is excepted: it takes Halo 2's direct hit, so everything else in the radius takes the damage and the impulse, vehicles included. It lands one tick late and only when the swing finds a target (a swing at empty air or ground has none, as in Halo 2's hit test). The lunge's damage, the sword's, and a weapon's own blow (the Brute shot's blade) are the weapon's `jpt!` through the same choice, so no other code is needed for them; the lunge's reach is Halo 2's and its dash is `WeaponStep::lunge` (`h3_sim::dash::lunge`), written to the striker's velocity by the same hook when the strike lands ([bipeds.md](bipeds.md) choice 6). Source: [the note](notes/2026-12-07-h3-weapons-melee.md).

## HUD

Halo 3's HUD lays four grenade anchors (`grenade_human`, `_plasma`, `_brute`, `_fire`, 53 pixels apart, [hud.md](hud.md)) and the converter carries all four (slice 8; [hud.md](hud.md#grenade-slots-past-halo-2s-two) for what is built). The table is the design; the built version uses the seam in place of `nhdt` gate bits 4 and 5 and a store read.

| Piece | Design |
|---|---|
| Widgets | the HUD step writes `nhdt` widgets for the four grenade collections (human, plasma, brute, fire; `spike_grenade`, `fire_grenade` classes), each at its anchor `53 k` |
| Count inputs | Halo 2's counts are inputs 20 and 21 (`nhdt.txt`, E `0x0013ad48`); inputs 22 and 24 are Halo 2's too. Spike and firebomb counts take the free bytes `0x28` and `0x29`, read from the H3 store. Halo 3 picks the slot by the widget's kind (6 to 9), not by the selected slot (`0x821364b0`) |
| Selected state | Halo 2's `frag_selected` and `plasma_selected` gate bits (`show_when_a`, bits 2 and 3); bits 4 and 5 (free in `nhdt.txt`) for the spike and the firebomb, read for `nhdt·h3` only. Halo 3's rule is bit `slot + 2` when the slot is selected with a count |
| Pickup flash | the pickup flags 0 to 3 of `chdt` map to the four slots |
| Laser heat | the laser's meter reads the heat input (`0x31`) as any heat weapon |
| Held inputs | `hud.inputs.set` ([hud_held.rs](../../../crates/engine/render-bridge/src/hud_held.rs)) learns the two names so a HUD bench can show four counts |

## What stays Halo 2's

| Part | Why |
|---|---|
| Barrel and projectile launch, the magazine, reload, ammunition | the converted retail fields already carry Halo 3's numbers |
| Halo 3 damage effects (`jpt!`) | the `jpt!` extension of [h3-bipeds.md](bipeds.md) (choice 3) |
| Effects and sounds of each slot | the converter's effect and sound conversion ([weapons.md](weapons.md)) |
| First person, the weapon's animation graph | the converted `jmad` through Halo 2's unit animation |
| The melee strike, hit test and lunge | Halo 2's (guest code, hooked at `0xcf954` inside `0xcf3d0`); only the blow chosen is Halo 3's ([Melee](#melee)) |

## Saves, networking and determinism

| Concern | Design |
|---|---|
| State | an `H3` store of `sim-world` (the bipeds' store, a new section per owner kind): per weapon the charge amount, lock timers and the heat latch bit; per unit the counts and selection of slots 2 and 3 |
| `World::save`, `sim_hash` | the section is saved and hashed; a save without it starts weapons uncharged and units at their loadout |
| Arithmetic | f32 per op as the bipeds page: `mul_add` where the XEX fuses (`fmadds` in `0x820fe428`'s ramps) |
| Events 14 and 22 | one bit `w0` today (`events.rs`: valid 0 or 1), which cannot name four types; choice 6 |
| Charge, lock and heat | replicated from the host as the bipeds' state is (their choice 8); a client's prediction runs the same step |
| Held trigger input | the unit control record's trigger bits are unchanged; the laser needs only the held bit |

## Tests

There is no Halo 3 oracle: the recompiler runs x86. The port is checked by formulas and by runs.

| Tier | What | Where |
|---|---|---|
| Formula | charge: the countdown is `charging_time × 30 + 0.5` ticks, the ramp is `charged_drain_rate` per second clamped to 1; the overcharge fires at the countdown; the heat latch defers the overheated state for the burst; lock-on: hold, then acquire, then a grace that survives a lost target; the grenade cycle skips empty slots; counts never go below 0 | `h3-sim` tests |
| Layout | `h3-map` reads every `weap`, `proj` and `matg` of the multiplayer maps through the definitions; a converted `weap·h3` carries the extension and round trips; a retail `weap` round trips at `0x31c` | `h3-map`, `tags` and `h3-convert` tests |
| Branch | a weapon without the extension, or an ordinary kind with it, runs Halo 2's arms byte-equal over a recorded tick series; a laser with the extension never reaches the Halo 2 idle arm for behaviour 6 | `sim-objects` tests |
| Save | save, load, run 600 ticks: `sim.hashes` equal | `h3-sim` tests |
| Run | Guardian under the `halo3` sandbox, headless: spawn the laser, hold the trigger 150 ticks with `session.step`, read the weapon (`probe.weapon`, slice 10): state 1 then 2, the tracer barrel running, the charge amount, the discharge and the heat; a grenade cycle through four slots with counts; a spike grenade attached to a wall; a firebomb detonation's spawn count | agent API |

## Rules and limits

- A weapon of a kind Halo 2 lacks never runs a Halo 2 arm in its place; without its data it names the gap and runs Halo 2's arm for that trigger (**Design**).
- No executable constant is typed in beyond the named constants the port needs; reference numbers stay on the owner's disc.
- The tick is 30 Hz; Halo 3's times are seconds and its trigger countdowns are `seconds × tick rate + 0.5` truncated (`0x8234e700`, `0x8234cfa8`).

## Risks

| Risk | Guard |
|---|---|
| The H3 trigger arms 0 to 5 differ from Halo 2's (arms 0, 1, 2, 3 and 5 do; 4 matches) and the trigger state record differs (countdown at `+4`, flags at `+6`) | the Halo 3 loop is its own port with Halo 2's start, stop and fire as host methods; formula tests per arm |
| The names of states 3 to 7 are inferred from calls, not from a trace | formula tests on closed forms of the tag numbers; the run tier on the laser and the missile pod |
| Four grenade slots touch Halo 2's unit body bytes and the net events | the counts stay in the body for slots 0 and 1; the new slots live in the H3 store; event widening is its own slice |
| The grenade select, decrement and release are untraced in the XEX | slice 6 builds them from the retail data (counts, `matg`) and Halo 2's walk, marks each rule D, names the live wiring as a gap, and tests a pickup, a throw and a run-out through the step ([the note](notes/2026-12-07-h3-weapons-slice-6.md)) |
| `h3_triggers` and `h3_barrels` sidecars are indexed, not nested | a layout test asserts element counts equal the retail blocks' |
| Halo 2 uses HUD input bytes 22 and 24 | read at `0x0013ad48`: the new inputs take `0x28` and `0x29`, which Halo 2 answers 0 |

## Decisions

| # | Choice | Decided |
|---|---|---|
| 1 | What gates Halo 3's behaviour | the weapon has it (the `·h3` marker with the extension) and the match enables it: a session setting like the bipeds' `movement` (the sandbox's weapons axis, a rules capability may override it before the first tick). Off, a `·h3` weapon runs Halo 2's trigger loop and the gap is named once per definition |
| 2 | Per-trigger and per-barrel extras | a sidecar block in the weapon's root extension, one element per trigger or barrel |
| 3 | How much of the trigger loop | the new arms (6, 7), the charge ramp, lock-on and the heat latch; an arm among 0 to 5 that differs from Halo 2's is its own branch |
| 4 | The four-slot grenade table | a `matg` extension block, so its tag references travel as dependencies |
| 5 | Counts for slots 2 and 3 | the H3 store; slots 0 and 1 stay in the retail bytes |
| 6 | Events 14 and 22 | `w0` widened to two bits for every match |
| 7 | The laser beam | a projectile on the instantaneous path (`travels_instantaneously`), with Halo 3's response and `jpt!` fields; no ray system (slice 1, [the note](notes/2026-12-06-h3-weapons-research.md#the-spartan-lasers-beam-decides-choice-7)) |
| 8 | Melee combo, lunge and clang | Halo 3's blows on Halo 2's melee path through `WeaponStep::melee`; the dash is `WeaponStep::lunge` ([Melee](#melee)) |
| 9 | Lock-on times | ported |
| 10 | Ammunition equipment, aging, `material_effects`, power-on effects | left out, each named |
| 11 | Spike and firebomb on the HUD | input bytes `0x28` and `0x29` and gate bits 4 and 5 read from the H3 store, `nhdt·h3` only (22 and 24 are used by Halo 2; slice 1) |
| 12 | Weapon type 7 | in the extension only |

## Slices

Each slice is one lane. Accept is the test named, plus `cargo xtask test -p <crates>`. Sizes are Rust lines with tests.

| # | Slice | Ports and accept | Needs | Size |
|---|---|---|---|---|
| 0 | Format markers | `weap·h3`, `proj·h3`, `matg·h3` in the header: the marker is the tag's format code (`TagFormat::Halo3`), not a per-group list, so a group with an extension for the format needs no marker code ([source-formats.md](../../formats/tags/source-formats.md)) | - | done |
| 1 | XEX map, part 2 | note only: the arm diff 0 to 5, the beam, the projectile blocks, the melee data and the HUD dispatch are read; the grenade select, decrement and release spawn, the spike's attach code and the melee hit selection are not located | - | done, with gaps ([the note](notes/2026-12-06-h3-weapons-research.md#slice-1-findings-second-pass-2026-12-06)) |
| 2 | Layouts | `weap`, `proj`, `matg` extensions in `defs`, the `sim-tags` reader, `h3-map` `matg` grenade block; retail tags round trip | 0 | done: `defs` tests (extension per format, sidecar blocks), `sim-tags` `grenade` reader (the `weap` and `proj` readers are generated: run `cargo xtask tags-gen`), `h3-map` `weapon` readers and Guardian disc tests |
| 3 | Converter | `arsenal.rs` writes the extension, the grenades and the marker; the losses it clears leave `sandbox-audit.md`; disc test on the laser, plasma pistol, missile pod | 0, 2 | done: `weapon_extension`, `trigger_extension`, `barrel_extension`, `projectile_extension` and `convert_grenades` in `arsenal.rs`, the `h3_grenades` table in `player_globals.rs` (`CONVERTER` 68); unit tests on invented data (`a_weapon_s_halo_3_fields_land_in_the_extension`, `a_projectile_s_grenade_blocks_land_in_the_extension`, `the_grenade_table_fills_the_retail_block_and_the_extension`); disc tests `disc_the_spartan_laser_carries_its_halo_3_kinds`, `disc_the_plasma_pistol_charges_in_halo_2_s_fields`, `disc_the_missile_pod_carries_its_lock_on_times`, `disc_the_grenade_table_converts_on_guardian_and_valhalla` (written, not run) |
| 4 | Charge trigger and heat latch | `h3-sim` weapon shell, `H3` store, the Halo 3 trigger record (countdown `+4`, flags `+6`), arms 0 to 3, 5, 6 and 7 where they differ, the ramp, discharge, the type-7 latch; formula and branch tests | 1, 2 | done: `h3_sim::weapon` (`def`, `state`, `trigger`, `heat`), `H3Store` weapon states (store version 3), `sim_objects::weapon_steps`; tests in `weapon/tests.rs` of both crates; the live bridge wiring and the minimum-hold constant are open ([the note](notes/2026-12-06-h3-weapons-slice-4.md#left-unread-or-unported)) |
| 5 | Lock-on | the trigger sidecar timers into states 5 and 6; formula tests | 4 | done: arm 5, the tracking latch, the `track` action and states 3, 5, 6, 7 in `weapon/trigger.rs`, the lock handle and marker in `WeaponState` (store version 4), `LockFacts`, `Cmd::TrackIndicator` and `Cmd::TargetWarn` in `weapon_steps`; tests `the_rocket_launcher_arm_*`, `acquiring_*`, `a_locked_latch_*`, `tracking_waits_*`, `the_track_action_*` (written, not run). The host fills `LockFacts` from Halo 2's lock-on (`lock_facts`, test `the_lock_facts_are_halo_2_s_*`; written, not run); the refresh and the aim are Halo 2's. Not ported: the indicator and the target warning (named gaps), the indicator's off switch ([the note](notes/2026-12-07-h3-weapons-slice-5.md#not-ported)) |
| 6 | Grenade slots | four slots: cycle, counts (unit `+0x28a..+0x28f`), pickup and drop rules, throw by animation mode `0x22`, loadout; events widened (choice 6); formula and run tests | 1, 2, 3 | done in the rules and the seam, with gaps: `h3_sim::grenade` (`slots`, `state`, `Halo3Grenade`), `sim_objects::grenade_steps` and its one live branch (`unit_update/state.rs` `registered_pick`), events 14 and 22 widened to two bits in `sim-net`, `H3Store` grenade states (store version 4); tests in `grenade/tests.rs`, `grenade_steps.rs`, `unit_update/tests.rs` and `sim-net` `events.rs` (written, not run); the bridge answers the seam for the pick (`UnitCalls`); the throw's start, the pickup, the spawn loadout (`cce00`) and the death drop with `forget` (at `e6460`) run through the step (`sim-bridge` `sim_grenade`); the release stays the guest's and the drop and `forget` miss a unit deleted by `b8540` directly ([the note](notes/2026-12-07-h3-weapons-slice-6.md)) |
| 7 | Grenade projectiles | spike attach and drag, firebomb children and `projection_offset`; `projectile_step` branches; formula tests | 1, 6 | done in the rules and the seam, with gaps: `sim_objects::projectile_steps` (the seam: `drag`, `stick`, `detonation`, `fuse`, `follow`, `settle`) called from `projectile_step/run.rs` through default `StepHost` methods, `h3_sim::projectile` (`Spike`, `Firebomb`, `Halo3Projectile`); the spike sticks by Halo 2's hold (flags bit 3) and follows the object it hit by position (`follow`: the hit object from the collision record, the offset kept in the object's frame; `protected` still false), the firebomb's children are Halo 2's detonation moved to the `projection_offset` point; tests in `projectile/tests.rs` and `projectile_steps.rs` (written, not run); the bridge's `StepHost` answers are open ([the note](notes/2026-12-07-h3-weapons-slice-7.md)) |
| 8 | HUD | four grenade widgets and inputs, the laser heat; HUD bench states ([hud.md](hud.md) loses "not planned") | 3, 6 | done, smallest version, written and not run: the plan writes the spike and firebomb collections (`h3-convert` `hud.rs`: `HIGH_GRENADE_COUNT`, `HIGH_GRENADE_STATES`), `sim_objects::hud_aux` carries slots 2 and 3 out of the store, `native_hud::grenades` answers the counts and highlights through the walk's seam; the laser's heat is the ordinary heat input. Left: the laser's charge amount, the pickup flash, `hud.inputs.set` names for the two counts, a run on Guardian |
| 9 | The beam and the pellet fan | the laser's instantaneous projectile (choice 7: response and `jpt!` fields, overpenetration), `conical_spread` for the shotgun and mauler; run test | 1, 4 | done, smallest version: the beam needs no engine code (the converter writes the `travels_instantaneously` bit, the nine response rows with `potential_response`, `potential_flags` and `chance`, and the `jpt!` spike fields in `h3_area_of_effect_spike_*`, which `h3_sim::damage` adds as the spike bump); the fan is `weapon_fire::fan` (`Fan`, `fan::of`, `turn_at`), called from `barrel::spawn`; tests in `fan.rs` (written, not run). Gaps: the response flags' bit 0 and 1 are read by Halo 2's potential-response code as it is, not checked against retail's meaning; the laser's charging `drdf` stays a named gap; the fan's grid (edge to edge, exponent as a power on the offset) is close enough, not the XEX's ray placement; the beam's and the fan's run on Guardian are not done |
| 10 | Agent API `probe.weapon` | method, params, result, tests, [agent-api.md](../../extensions/agent/agent-api.md) | - | done: `probe.weapon` (the existing pad-script capture) gains per-tick trigger and barrel bytes, the holder's four grenade slots, `store` (the `h3_weapon` and `h3_grenade` reports in `h3_sim::report_weapon`, beside `report.rs`, registered in `seam.rs`), `commands` (`sim_objects::steps::trace`, recorded where the weapon update runs a registered step's commands and in `Halo3Grenade`'s answers), and `model` and `gaps` (weapon and grenade `Unported` answers join `steps::unported`, kinds `weapon` and `grenade`); tests in `report_weapon.rs`, `probe/weapon.rs` and `steps.rs` (written, not run). `register_report` keys by kind and name so one store has several readings. The grenade rows appear only once the host calls the grenade step (the bridge wiring, open) |
| 12 | Melee (choice 8) | blow choice and clang on Halo 2's melee path | 3, 4 | done in the rules and the seam, with gaps: `WeaponStep::melee`, `h3_sim::weapon::melee` (`MeleeDef`, `clangs`); tests in `weapon/melee_tests.rs` and `weapon_steps.rs` (written, not run); a before hook on the hit test (`sim_melee`, `melee_hook`) as caller, but no clang (the target is unknown before the hit test) and no combo (the hit refs are unnamed in `Weap`), both named ([the note](notes/2026-12-07-h3-weapons-melee.md)) |
| 11 | Runs and docs | the run tier on Guardian; [weapons.md](weapons.md) and [sandbox-audit.md](sandbox-audit.md) lose the aliased kinds | 4 to 10 | ~200 |

## Not verified

- Every state name and trigger arm above is read from code and calls, not run.
- The grenade select, decrement and release spawn, the spike's attach code, the firebomb's effect and the melee hit selection are not located in the XEX.
- The retail census covers 11 multiplayer maps.
- No weapon has been fired in a game.

## Related

- [h3-bipeds.md](bipeds.md) (the shared system, markers and `jpt!` extension), [weapons.md](weapons.md), [sandbox-audit.md](sandbox-audit.md), [hud.md](hud.md)
- [object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md) (Halo 2's weapon update), [tag-definitions.md](../../formats/tags/tag-definitions.md), [source-formats.md](../../formats/tags/source-formats.md)
- [notes/2026-12-06-h3-weapons-research.md](notes/2026-12-06-h3-weapons-research.md)
