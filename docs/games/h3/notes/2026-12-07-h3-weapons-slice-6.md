# Halo 3 weapons, slice 6: the grenade slots (2026-12-07)

Source: the slice 1 findings ([the research note](2026-12-06-h3-weapons-research.md#the-units-grenade-state)); no new XEX read. Written without compiling; the coordinator builds and tests. Design: [h3-weapons.md](../weapon-sim.md#grenade-slots). Code: `crates/games/h3-sim/src/grenade/` (`slots.rs`, `state.rs`, `mod.rs`, `tests.rs`), `crates/engine/sim-objects/src/grenade_steps.rs`, `crates/engine/sim-objects/src/unit_update/state.rs` (`registered_pick`), `crates/engine/sim-net/src/events.rs`.

## What is built

| Piece | Where | Decision |
|---|---|---|
| the rules: cycle, pickup, throw start and release, death drop, loadout | `grenade/slots.rs`, plain functions over `Slots` and a `Table` of the globals' `h3_grenades` block | 4 |
| counts of slots 2 and 3, the throw in flight | `H3Store` (`GrenadeState`, store version 4); slots 0 and 1, selected and wanted stay in the unit body | 5 |
| the seam | `sim_objects::grenade_steps` (`GrenadeStep`, `GrenadeStepHost`, `GrenadeSteps`, `Route` shared with `weapon_steps`) | multi-game |
| the live branch | `unit_update/state.rs` `registered_pick` asks the step for `cbec0`'s slot; no step, a Halo 2 match or a model that does not enable it runs `kinds::unit::grenade_pick`; the gap is logged once | 1 |
| events 14 and 22 | the slot is two bits for every match | 6 |

## Rules and what backs each

| Rule | Backing |
|---|---|
| counts are signed bytes, slot `n` at `+0x28c + n`; selected `+0x28a`, wanted `+0x28b` | E, [research](2026-12-06-h3-weapons-research.md#the-units-grenade-state) |
| pickup: slot by the equipment reference, refused at the maximum, unit flag `0x4000000` | E (`0x82327fa0`) |
| death drop: per slot, one item per count | E (`0x8232a7f8`) |
| creation `count[type] = count`; loadout copies four counts clamped to `min(variant, definition)`; the first slot with a count is selected when nothing is wanted | E (`0x820a1fd8`, `0x821df5d8`, `0x8227b018`) |
| throw: mode `0x22`, `0x70` with two weapons, fallback state `0x8a` for weapon modes 0 and 7 | E (`0x82396790`) |
| the cycle over four slots, skipping a slot with no count or no filled element | D, `cbec0`'s walk (`kinds/unit.rs`) over a ring of four |
| a pickup into an empty selection selects its slot | D |
| the count falls at the release, not the start | D |
| an emptied selected slot hands the selection to the next slot with a count, else stays | D |
| a release needs the start of the same slot; a new start replaces a throw that never released | D |
| a variant's counts replace the counts the biped's type and count set (the research reads "copies four counts") | D |

## Left unread or unported

| What | Why |
|---|---|
| the switch-grenade input's own path to `+0x28a`/`+0x28b` | not found by the scans (slice 1); the cycle's `third` argument is the port's |
| the decrement, the release spawn, the throw velocity and the projectile's start position | not found; the step names the slot's `throwing_effect` and `projectile`, and the host spawns from the release event's position and direction with the unit's `grenade_velocity` |
| the live pick | `sim-bridge` `UnitCalls` answers the seam: `grenade_format` (the globals' format by the tag index, not walked with no step registered), `grenade_host` (the H3 store through `steps::take_stores`, given back at `finish`, and the globals' `h3_grenades` table read through `CxTags`). A `halo3` match with converted globals asks the step for `cbec0`'s slot |
| throw start and pickup | moved: `sim-bridge` `sim_grenade.rs` replaces `e7730` and `ccba0` (points `UNIT_GRENADE_START`, `UNIT_GRENADE_PICKUP`); the decision is `sim_objects::grenade_steps::begin` (tests in `grenade_steps.rs`); written, not run. A throw's start runs the step's `start` and `release` together; slots 2 and 3 use the step's projectile, since Halo 2's grenade block has two rows |
| spawn loadout and death drop | moved: `sim_grenade.rs` replaces `cce00` (point `UNIT_PROFILE_APPLY`, read at its address with the XBE: the starting profile's weapons, shield values and two count bytes) and runs the step's `loadout` for the counts of a `halo3` match; `sim_grenade::destroyed` runs the step's `drops` and `forget` from `e6460` (`sim_damage_appliers`). Halo 2 has no grenade drop to port (the only readers of the counts are the pick, the pickup, the throw, the profile, the HUD, the AI's grenade decision and the net apply). Written, not run; the `cce00` differential is `sim_grenade/tests.rs`. Open: a unit deleted by `b8540` called directly neither drops nor forgets; the biped definition's grenade type and count are unapplied |
| release `e7900` | still the guest's code (it detaches the object the start made) |
| the unlimited-grenades setting | `ThrowCtx::of_match` reads `grenade_steps::unlimited()`, which `game-core` `skulls_custom` sets each tick from the variant's flag (a multiplayer match, never a guest); the engine reads no variant. Nothing builds a `ThrowCtx` live until the throw is moved |
| HUD, projectiles | slices 7 and 8 |
| the differential tests of events 14 and 22 | the lifted encoders send one bit; the four tests in `sim-bridge` `net_diff/events.rs` are removed and `sim-net`'s own cover the two-bit field |

## Tests (written, not run)

`cargo xtask test -p h3-sim -p sim-objects -p sim-net -p sim-bridge`

| Test | Shows |
|---|---|
| `grenade/tests.rs` cycle, pickup, drop, throw, release, loadout | the rules above, with hand-worked values; counts never below 0 |
| `grenade/tests.rs` `a_unit_picks_up_throws_and_runs_out_through_the_step_and_its_store` | the run: loadout, pickup of a frag grenade, the cycle across slots 0 and 2, a spike throw, the selection handing over, the last throw refused after |
| `grenade/tests.rs` `every_type_of_grenade_spends_one_of_its_own_...` | the engine's throw (`grenade_steps::begin`) for frag, plasma, spike and firebomb: one of that slot only, its own projectile, the store and body counts agree |
| `grenade/tests.rs` save tests | the section round trips and its hash covers the grenade states; out of order, a slot past 3 and a negative count are refused |
| `grenade_steps.rs` | the registry routes by format and model like the weapons' |
| `unit_update/tests.rs` `state_asks_a_registered_grenade_step_...` | the unit update takes the step's slot (3) where Halo 2's walk finds none, and keeps Halo 2's walk for a Halo 2 match or another model |
| `sim-net` `events.rs` | events 14 and 22 round trip four slots in two bits |

The save-format change (version 4) appended a grenade section after the weapons; the existing section tests in `h3-sim` gain an empty one. Another lane that also appends to the section must merge the layout and the version.

## What to look at in a game

Only the pick is live: a `halo3` match with converted globals logs no grenade gap and the unit's selected byte follows `cbec0` through the step. The count in the H3 store falling at a release waits for the throw to leave the guest (above).
