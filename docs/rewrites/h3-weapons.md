# Halo 3 weapon kinds

Status: Design. Nothing is built: the converter maps the Spartan laser to a rocket launcher type, folds the spike and firebomb grenades into the plasma grenade, and drops the fields listed in [Data read from Halo 3](#data-read-from-halo-3) ([weapons.md](../tools/h3/weapons.md), [sandbox-audit.md](../tools/h3/sandbox-audit.md)). The slices at the end are the build order.
Code: `crates/rewrites/sim-h3/` (the system, shared with [h3-bipeds.md](h3-bipeds.md); new: `weapon/`, `grenade/`), `crates/rewrites/sim-objects/src/weapon/triggers.rs`, `src/unit_update/state.rs`, `src/kinds/unit.rs` (the branches), `crates/formats/tags/src/defs/item.txt`, `proj.txt`, `matg.txt` (the `weap`, `proj` and `matg` extensions), `crates/tools/h3convert/src/arsenal.rs` (the writer), `crates/rewrites/sim-net/src/events.rs` (events 14 and 22). Tests: `crates/rewrites/sim-h3/tests/`.
Switch: none. A weapon, projectile or globals tag carries the Halo 3 marker or it does not ([Which objects](#which-objects)).
Research: [notes/2026-12-06-h3-weapons-research.md](notes/2026-12-06-h3-weapons-research.md).

```text
 halo3.iso                    tag store                                   sim tick, 30 Hz
 ─────────                    ─────────                                   ───────────────
 weap (H3)  ──┐               spartan_laser.weap     retail bytes: the     weapon::update trigger loop
 proj (H3)  ──┼─ h3convert ─► same-meaning fields    ─────────────────────► (Halo 2's, sim-objects)
 matg (H3)  ──┘               extension past retail:                         │ weap·h3 and an H3-only kind?
 chgd, chdt ─► nhdt           H3-only fields; marker weap·h3                 ├─ no ──► Halo 2's arms, unchanged
                                                                             └─ yes ─► sim_h3::weapon::*
 unit control ─ throw, switch grenade ───────────────────────────────────►  sim_h3::grenade (four slots)
```

Halo 3's weapon kinds that Halo 2 lacks run Halo 3's behaviour, ported by hand to Rust from the Xbox 360 `default.xex` and written as systems of the native sim: the Spartan laser's charge trigger (`spew_charge`, weapon type 7), the sword charge (`sword_charge`), the spike and firebomb grenades with their projectile blocks, and the lock-on timing. No Halo 3 code is lifted. Their data rides in an engine extension of the converted tags (the `vehi` scheme), not in the nearest Halo 2 field. A weapon of an ordinary kind (a rifle) keeps Halo 2's update on its retail fields.

## Which objects

| Object | Halo 3 behaviour | Rule |
|---|---|---|
| `weap` with trigger behaviour 6 or 7, or weapon type 7 | charge, discharge, heat latch ([The trigger arms](#the-trigger-arms)) | runs `sim_h3::weapon` when the tag is `weap·h3` and carries the extension |
| `weap` with lock-on times | hold, acquire and grace ([Lock-on](#lock-on)) | the same |
| `weap` with the Halo 3 melee fields | combo, lunge, clang (choice 8) | carried now, run by a later slice |
| `proj` with `brute_grenade`, `fire_bomb_grenade` or `conical_spread` | spike attach, firebomb spread ([Grenade projectiles](#grenade-projectiles)) | `proj·h3` |
| `matg` | four grenade slots, each with throw effect, pickup and projectile | `matg·h3`; read for the unit's slots |
| `bipd`/`unit` holding grenades | counts and selection for four types | `sim_h3::grenade` when the match's globals are `matg·h3` |
| everything else (rifles, rockets, the sword's held model) | Halo 2's update on the converted retail fields | unchanged |

Without the extension a marked tag logs a named gap once per definition and runs Halo 2's arm ([h3-bipeds.md](h3-bipeds.md), "Which objects"). The match's `movement` model does not gate these kinds: Halo 2 has no behaviour of them to fall back to, and the converter already refuses them under the `halo1` and `halo2` sandboxes (aliases in `halo2.sandbox.yaml`).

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
| Grenades | `matg +0x11c` (four elements), `bipd +0x284/+0x286`, unit actions `0x82396790` and `0x82396930` | type and count; the unit's throw and equipment modes; selection and the throw spawn are not yet traced |

The Spartan laser is one trigger (behaviour 6) with two barrels: barrel 0 a tracer fired while charging, barrel 1 the beam, whose heat per round fills the meter in one burst. Retail multiplayer maps use behaviours 0, 1, 2, 4 and 6 only; 3, 5 and 7 are unused there ([the note](notes/2026-12-06-h3-weapons-research.md#retail-weapon-data)).

## Data read from Halo 3

The converter reads Halo 3's tags through `h3map`'s definitions (`weap.txt`, `proj.txt`, `eqip.txt`, plus a full `matg` grenade block). A field with a Halo 2 twin of the same meaning goes to that retail byte; the rest goes to the extension.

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

Not read: `deployed_vehicle`, `tossed_weapon`, power-on and power-off effects, secondary and crate projectiles (no multiplayer weapon sets them), `material_effects` (an effects concern, [h3-particles.md](native-render/h3-particles.md)), `magazine_equipment` (the ammunition equipment is never placed), the custom powerup and the deployable equipment.

## The extension bytes

The scheme is the `vehi` one ([tag-definitions.md](../formats/tags/tag-definitions.md), "Engine extensions"): bytes past the retail root, opened by the `h2ex` signature, `retail=` on the group line, `beside=` per field, read only when the tag is `·h3` and the root is the full size (`StructDef::extension_present`). A retail Halo 2 `weap`, `proj` or `matg` keeps its root and round trips byte for byte.

| Group | Retail root | Extension fields (**Design**; offsets fixed in the layout slice) | Shown beside |
|---|---|---|---|
| `weap` | `0x31c` | `extension_signature`; `h3_weapon_type` (the `+0x406` enum); `h3_flags` (the `weapon_secondary_flags`, the `weapon_flags` bits 28 to 31 Halo 2's byte lacks); `h3_reporting_type` bases; melee combo, lunge, empty and clang slots (references and the effect); the sidecar block `h3_triggers`, one element per trigger | `weapon_type`, `secondary_trigger_mode`, `player_melee_damage` |
| `weap` sidecar element | per trigger | `behavior_h3` (0 to 7); `charging_continuous_damage_response`; `charged_drain_rate`; `discharge_effect`, `discharge_damage_effect`; `lock_on_hold_time`, `lock_on_acquire_time`, `lock_on_grace_time` | `behavior`, `charging_time` |
| `weap` sidecar block `h3_barrels` | per barrel | `h3_barrel_flags` (bits above 13), `age_per_round`, look-pitch error rates | `flags` |
| `proj` | root | `brute_grenade` (12 floats), `fire_bomb_projection_offset`, `conical_spread` (yaw count, pitch count, exponent, spread) | `flags`, `detonation` |
| `matg` | root | block `h3_grenades`, four elements: maximum count, throwing effect, pickup `eqip`, projectile | `grenades` |

Halo 2's trigger and barrel blocks are fixed-stride elements of the retail root, so the sidecar blocks are indexed by element number (choice 2). The signature word is the same `h2ex` the `vehi` extension uses (`defs::EXTENSION_SIGNATURE`).

## How it works

### The trigger arms

```mermaid
flowchart TD
  A[weapon::update, trigger loop: the state byte] --> B{weap·h3 and sidecar trigger behaviour 6 or 7, or type 7?}
  B -- no --> C[Halo 2's arm]
  B -- yes --> D[sim_h3::weapon::trigger]
  D --> E[idle: press with can_fire and bit 0: begin charge, state 1]
  E --> F[charging: countdown charging_time; tracer barrel runs]
  F --> G{released first?}
  G -- yes --> H[cancel: reset, barrels stopped]
  G -- no --> I[state 2: charge amount ramps by charged_drain_rate]
  I --> J[overcharged_action or release]
  J --> K[discharge: discharge effect, spew_time or start the beam barrel]
  K --> L[heat latch: overheated deferred while the beam burst runs]
```

The branch sits inside `weapon/triggers.rs` at the state dispatch and the idle arm: for a trigger whose sidecar `behavior_h3` is 6 or 7 the iteration calls into `sim-h3`, and Halo 2's arms 0 to 5 run on every other trigger. The walk adds the `H3` store to the weapon update's declared write set. Halo 2 already runs states 1, 2, 3, 5, 6 and 7 for its own charge and lock-on behaviours; the port reuses those states' storage and calls, and adds what Halo 3's arms add (the table above). Slice 1 traces the per-arm difference of 0 to 5 before slice 4 decides what is a branch and what is Halo 2's code.

### The heat latch

Weapon type 7 changes the overheat rule: the update does not raise the overheated state while a barrel that generates heat is inside its burst, and the can't-fire test (`0x823512d0`) refuses by heat. The latch is the extension's `h3_weapon_type` read in `sim_h3::weapon::heat`, a branch of Halo 2's overheat handling in the weapon update (`weapon/state.rs`, `weapon/mod.rs`), taken only for type 7.

### Lock-on

States 5 and 6 acquire and hold a target (`0x82351028`, `0x82351120`); the hold, acquire and grace times come from the trigger sidecar. Halo 2 has the tracking type (`weap +0x294`) and no times; `sim_h3::weapon::lock` supplies the timers and Halo 2's target pick stays. The missile pod and the Hornet missile use it; no weapon uses behaviour 5.

### Grenade slots

```text
 unit: slot 0 frag  slot 1 plasma  slot 2 spike  slot 3 firebomb
 counts: slots 0 and 1 in the unit body (retail bytes 0x112..0x113), slots 2 and 3 in the H3 store
 select: cycle over slots whose count > 0 and whose matg element is filled
 throw : animation mode 0x22 (event 14 starts it), release (event 22) spawns the slot's projectile
```

`sim_h3::grenade` owns the slot cycle, the counts for all four and the throw. The unit's `grenade_index` and `grenade_want` bytes (`unit_part.rs`) widen to four values; `kinds::unit::grenade_pick` (`cbec0`) becomes the branch point: for a `matg·h3` match it asks `sim_h3::grenade::pick`. Pickups give the slot the converted `eqip` names; a unit's start loadout is the bipd's type and count (`unit +0x1b4/+0x1b6`) plus the variant's. The throw reads the slot's `h3_grenades` element: throwing effect, projectile, and the unit's `grenade_velocity`. The select, count decrement and release timing in Halo 3's code are not traced yet (slice 1).

### Grenade projectiles

The spike grenade (`brute_grenade` block) spins, drags and attaches to what it touches, accelerating toward the attach point; the firebomb (`fire_bomb_grenade`, `conical_spread`) spawns a spread of fire projectiles in a cone of yaw and pitch counts on detonation. Both are branches of `sim_objects::projectile_step` taken for `proj·h3` with the extension, ported by `sim_h3::projectile`. Halo 2's plasma grenade sticks (`proj.txt`, attach responses) but has no spin, drag law or cone; they are not mapped onto it.

### The beam

The laser's beam barrel fires a projectile named a "beam" in the plugin. How it hits and damages (instant trace, a projectile of its own, a contrail) is not traced; slice 1 reads the projectile's flags and its update before slice 9 chooses (choice 7).

## HUD

Halo 3's HUD already lays four grenade anchors (`grenade_human`, `_plasma`, `_brute`, `_fire`, 53 pixels apart, [hud.md](../tools/h3/hud.md)) and the converter drops the last two. The design carries all four.

| Piece | Design |
|---|---|
| Widgets | the HUD step writes `nhdt` widgets for the four grenade collections (human, plasma, brute, fire; `spike_grenade`, `fire_grenade` classes), each at its anchor `53 k` |
| Count inputs | Halo 2's counts are inputs 20 and 21 (`nhdt.txt`, E `0x0013ad48`); spike and firebomb take two new input bytes read from the H3 store (fixed in slice 8 after reading the input dispatch) |
| Selected state | Halo 2's `frag_selected` and `plasma_selected` gate bits (`show_when_a`, bits 2 and 3); two more for the spike and the firebomb, read for `nhdt·h3` only |
| Pickup flash | the pickup flags 0 to 3 of `chdt` map to the four slots |
| Laser heat | the laser's meter reads the heat input (`0x31`) as any heat weapon |
| Held inputs | `hud.inputs.set` ([hud_held.rs](../../crates/rewrites/render-bridge/src/hud_held.rs)) learns the two names so a HUD bench can show four counts |

## What stays Halo 2's

| Part | Why |
|---|---|
| Barrel and projectile launch, the magazine, reload, ammunition | the converted retail fields already carry Halo 3's numbers |
| Halo 3 damage effects (`jpt!`) | the `jpt!` extension of [h3-bipeds.md](h3-bipeds.md) (choice 3) |
| Effects and sounds of each slot | the converter's effect and sound conversion ([weapons.md](../tools/h3/weapons.md)) |
| First person, the weapon's animation graph | the converted `jmad` through Halo 2's unit animation |
| The melee blow of ordinary weapons | Halo 2's player melee until choice 8 runs |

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
| Formula | charge: the countdown is `charging_time × 30 + 0.5` ticks, the ramp is `charged_drain_rate` per second clamped to 1; the overcharge fires at the countdown; the heat latch defers the overheated state for the burst; lock-on: hold, then acquire, then a grace that survives a lost target; the grenade cycle skips empty slots; counts never go below 0 | `sim-h3` tests |
| Layout | `h3map` reads every `weap`, `proj` and `matg` of the multiplayer maps through the definitions; a converted `weap·h3` carries the extension and round trips; a retail `weap` round trips at `0x31c` | `h3map`, `tags` and `h3convert` tests |
| Branch | a weapon without the extension, or an ordinary kind with it, runs Halo 2's arms byte-equal over a recorded tick series; a laser with the extension never reaches the Halo 2 idle arm for behaviour 6 | `sim-objects` tests |
| Save | save, load, run 600 ticks: `sim.hashes` equal | `sim-h3` tests |
| Run | Guardian under the `halo3` sandbox, headless: spawn the laser, hold the trigger 150 ticks with `session.step`, read the weapon (`probe.weapon`, slice 10): state 1 then 2, the tracer barrel running, the charge amount, the discharge and the heat; a grenade cycle through four slots with counts; a spike grenade attached to a wall; a firebomb detonation's spawn count | agent API |

## Rules and limits

- A weapon of a kind Halo 2 lacks never runs a Halo 2 arm in its place; without its data it names the gap and runs Halo 2's arm for that trigger (**Design**).
- No executable constant is typed in beyond the named constants the port needs; reference numbers stay on the owner's disc.
- The tick is 30 Hz; Halo 3's times are seconds and its trigger countdowns are `seconds × tick rate + 0.5` truncated (`0x8234e700`, `0x8234cfa8`).

## Risks

| Risk | Guard |
|---|---|
| The H3 trigger arms 0 to 5 differ from Halo 2's in ways the note does not list | slice 1 diffs the arms before slice 4; a differing arm becomes a branch, not a mapped value |
| The names of states 3 to 7 are inferred from calls, not from a trace | formula tests on closed forms of the tag numbers; the run tier on the laser and the missile pod |
| Four grenade slots touch Halo 2's unit body bytes and the net events | the counts stay in the body for slots 0 and 1; the new slots live in the H3 store; event widening is its own slice |
| The beam is untraced | slice 1 reads it; slice 9 waits for it |
| `h3_triggers` and `h3_barrels` sidecars are indexed, not nested | a layout test asserts element counts equal the retail blocks' |
| HUD input bytes `22+` may be used by Halo 2 | the layout slice reads the input dispatch at E `0x0013ad48` and picks unused bytes |

## Open choices

Recommendations only; the owner decides.

| # | Choice | Options | Recommendation |
|---|---|---|---|
| 1 | What gates Halo 3's behaviour | A: the tag's `·h3` marker with the extension alone. B: also the sandbox `movement` field | A: Halo 2 has no behaviour of these kinds to switch back to; the sandbox aliases already cover `halo1` and `halo2` |
| 2 | Where per-trigger and per-barrel extras live (Halo 2's blocks have fixed element strides) | A: widen the elements (needs `retail=` on a struct). B: a sidecar block in the root extension indexed by element | B: the extension scheme and `defs::check_extension` are group-level today; a block in the root costs no new rule |
| 3 | How much of Halo 3's trigger loop to port | A: only the new arms (6, 7), the charge ramp, lock-on and the heat latch. B: the whole loop for `·h3` weapons | A, after slice 1 shows arms 0 to 5 behave as Halo 2's; any arm that differs becomes a branch |
| 4 | Where the grenade table lives | A: the sandbox globals sheet, as the bipeds' numbers. B: a `matg` extension block | B: each slot holds tag references (projectile, pickup, effect) that must travel as tag dependencies, which a yaml sheet does not carry |
| 5 | Grenade counts for slots 2 and 3 | A: widen Halo 2's object body. B: the H3 store, slots 0 and 1 stay in the retail bytes | B: the body layout is a retail contract with the oracle and saves |
| 6 | Events 14 and 22 (one bit) | A: widen `w0` to two bits for every match. B: new event kinds for `halo3` matches only. C: keep one bit, derive the slot from host state | A: pre-launch, no compatibility to keep, and one codec |
| 7 | How the laser beam hits | A: a Halo 2 projectile at beam speed. B: a trace with a damage ray in `sim_h3::projectile`. C: wait for the trace | C then B if the retail beam is a trace; A only if the retail projectile is a real projectile |
| 8 | The melee combo, lunge and clang | A: carry the fields now, run them after the bipeds' dash (their slice 10). B: port with this system. C: leave out | A: the fields are on nearly every multiplayer weapon, the behaviour needs the biped and the animation lane |
| 9 | Lock-on times | A: port (missile pod, Hornet missile). B: Halo 2's fixed lock | A: small, and the times are data we already convert |
| 10 | Ammunition equipment, weapon aging, `material_effects`, power-on effects | A: leave out, named. B: carry and run | A: no multiplayer map places or sets them; impact effects are the effects lane's |
| 11 | HUD input bytes and gate bits for the spike and firebomb | A: new bytes and bits read from the H3 store, `nhdt·h3` only. B: draw the two slots outside the widget system | A: the HUD keeps one pipeline; the bytes are fixed after reading the input dispatch |
| 12 | `weapon_type` value 7 | A: store it in the retail byte (Halo 2 code ignores unknown values). B: the extension only | B: the Halo 2 reader of `+0x292` is not proven to ignore 7 |

## Slices

Each slice is one lane. Accept is the test named, plus `cargo xtask test -p <crates>`. Sizes are Rust lines with tests.

| # | Slice | Ports and accept | Needs | Size |
|---|---|---|---|---|
| 0 | Format markers | `weap·h3`, `proj·h3`, `matg·h3` in the header (another lane, with `bipd·h3`) | - | - |
| 1 | XEX map, part 2 | note only: the arm diff 0 to 5, states 3 to 7, the grenade select, throw and spawn, the beam, the projectile blocks, the melee combo | - | research |
| 2 | Layouts | `weap`, `proj`, `matg` extensions in `defs`, the `sim-tags` reader, `h3map` `matg` grenade block; retail tags round trip | 0 | ~450 |
| 3 | Converter | `arsenal.rs` writes the extension, the grenades and the marker; the losses it clears leave `sandbox-audit.md`; disc test on the laser, plasma pistol, missile pod | 0, 2 | ~600 |
| 4 | Charge trigger and heat latch | `sim-h3` weapon shell, `H3` store, arms 6 and 7, the ramp, discharge, the type-7 latch; formula and branch tests | 1, 2 | ~800 |
| 5 | Lock-on | the trigger sidecar timers into states 5 and 6; formula tests | 4 | ~300 |
| 6 | Grenade slots | four slots: cycle, counts, pickup, throw, loadout; events widened (choice 6); formula and run tests | 1, 2, 3 | ~1000 |
| 7 | Grenade projectiles | spike attach and drag, firebomb cone; `projectile_step` branches; formula tests | 1, 6 | ~900 |
| 8 | HUD | four grenade widgets and inputs, the laser heat; HUD bench states ([hud.md](../tools/h3/hud.md) loses "not planned") | 3, 6 | ~450 |
| 9 | The beam | the laser's beam by choice 7; run test | 1, 4 | ~600 |
| 10 | Agent API `probe.weapon` | method, params, result, tests, [agent-api.md](../extensions/agent/agent-api.md) | - | ~300 |
| 11 | Runs and docs | the run tier on Guardian; [weapons.md](../tools/h3/weapons.md) and [sandbox-audit.md](../tools/h3/sandbox-audit.md) lose the aliased kinds | 4 to 10 | ~200 |

## Not verified

- Every state name and trigger arm above is read from code and calls, not run; slice 1 traces the rest.
- The grenade throw, the beam, the projectile blocks and the combo are not traced.
- The retail census covers 11 multiplayer maps.
- No weapon has been fired in a game.

## Related

- [h3-bipeds.md](h3-bipeds.md) (the shared system, markers and `jpt!` extension), [weapons.md](../tools/h3/weapons.md), [sandbox-audit.md](../tools/h3/sandbox-audit.md), [hud.md](../tools/h3/hud.md)
- [object-update-bodies-units.md](sim-objects/object-update-bodies-units.md) (Halo 2's weapon update), [tag-definitions.md](../formats/tags/tag-definitions.md), [source-formats.md](../formats/tags/source-formats.md)
- [notes/2026-12-06-h3-weapons-research.md](notes/2026-12-06-h3-weapons-research.md)
