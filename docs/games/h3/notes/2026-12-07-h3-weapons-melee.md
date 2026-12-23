# Halo 3 weapons, melee blows and clang (2026-12-07)

Design page: [weapon-sim.md](../weapon-sim.md#melee). Written without a build; the tests are not run. Reproduce: `cargo xtask test -p h3-sim -p sim-objects -p sim-bridge -p sim-tags` (tests `weapon/melee_tests.rs`, `weapon_steps.rs`, `melee_hook.rs`, `sim_melee.rs`).

| Piece | State |
|---|---|
| Blow choice (prevent, clang, lunge, empty, combo, player) | `h3_sim::weapon::melee::MeleeDef::strike`; order is this port's (D) |
| Clang pair rule | `melee::clangs`; the caller asks both weapons |
| Seam | `WeaponStep::melee` with a default that answers a gap |
| Caller | `sim_bridge::sim_melee`: one before hook at `points::UNIT_MELEE_TARGET` (`0xcf954`); `sim_objects::melee_hook::decide` (route, then the step's answer) and `swap` |
| Lunge | Halo 2's, with Halo 3's `lunge_melee_damage` in the retail slot (the sword's lunge blow); no dash code, so the lunge's reach is Halo 2's |
| Area blow | a chosen damage effect with a `jpt!` radius (the hammer's) queues `melee_hook::PendingArea`; `WeaponHost::step_area_damage` (`sim_weapon`) calls `0xd6660` then `0xd6c80(record, target)` at the next weapon update. Tests: `melee_hook.rs`, `weapon/tests.rs`, `sim_melee.rs` (`strike_area`) |
| Brute shot blade | its own `player_melee_damage` through the same choice; no code |
| Combo | the `Weap` reader names `n1st_hit_melee_damage` .. `n3rd_hit_melee_response` (`+0x1bc`..`+0x1e4`, datum at `+4`); the kind picks the hit |

## The hit test (retail `0xcf3d0`)

The routine casts nine rays (a 3 by 3 pyramid, `0x1697c0`) from the unit origin along `+0x168` by the weapon's reach (`+0x1b8`), keeps the nearest unit in `[esp+0x18]`, then (`0xcf808`) maps the damage kind in `[esp+0x194]` to a block of the weapon definition: `0xc000073`, `0x500000a`, `0xe000607..0xe00060a` to `+0x1bc`; `0xc000075` to `+0x1cc`; `0xc000077` to `+0x1dc`; `0xb0005b2`, `0x140005b3` to `+0x1ec` (the lunge). A block's damage datum is `+4` and response `+0xc` from the block; an unset one falls back to `+0x190`/`+0x198`.

At `0xcf954` `ebp` is the damage datum, `[esp+0x1c]` the response, `ecx` the target object. The routine then applies the damage (`0xa76b0`, `0xa9260`, `0xcfc90`). With `ecx` `-1` and the word `[esp+0x2c]` `0xffff` it jumps to `0xcfa70` and applies nothing, which is how the hook cancels a hit.

## Decisions

- The hook is at `0xcf954`, a new instruction entry of the lift (`points::image_entries`); the old before and after hooks on the function start, with the definition swap, are gone. A built image must be lifted again for the entry to exist; without it the site's feature is off with a log line, and melee is Halo 2's.
- The hook calls no guest function; the clang effect's guest calls (`0x175fa0`, `0x1763a0`) are the weapon update's (`sim_weapon::GUEST_CALLS`), both already in the live-in table for other callers, so the table needs a regeneration only if its caller tags are listed per module.
- `struck_in_melee`: the target is a biped (object type 0) whose physics mode `+0x3dc` is `MODE_MELEE` (the field is "likely" in `guest_layout::unit`), or it struck this unit within three ticks (`sim_melee::WINDOW`). A clang is remembered, so the struck unit's own hit test on the first unit is cancelled as well.

Left:

- The area blow is written without a build or a run. The owner words are read from the striker's body `+0xc4`/`+0xc8`/`+0xc2` as the projectile burst reads its own; a unit with none there owns its blow (`owner[1]` = the unit). Watch the first hammer swing: the damage owner and the impulse on a vehicle. The area plays one tick late, at the target, and only when the swing finds a target. A hammer swing at the ground lands nothing.

- The clang effect is played, one tick late and at the units' midpoint (`sim_melee::meeting_point`), by `WeaponHost::step_effect_at` (`sim_weapon`, `0x175fa0` from a descriptor with the chain point `0x1763a0`, laid out as the projectile chain-point loop in `sim_objects::projectile_detonate::material_effects` lays it: flags 0, effect at `+4`, no object, marker or node, chain point at `+0x1c`, the two colours, full intensity and lift). Written without a build or a run: the descriptor's meaning of flags 0 (not the surface's) is read from the projectile hit's effect array (`projectile_hit/effects.rs`); the first clang in a game should be watched.
- When neither unit is known to be meleeing at the first of two hit tests (the target's mode is not the melee mode and it has not struck yet), the first blow lands and the second clangs. Whether Halo 2's melee start puts the biped in the melee mode for every swing, not only lunges, is untested.
- Written without a build or a game run; the frame offsets (`[esp+0x190]` unit, `[esp+0x194]` kind, `[esp+0x1c]` response, `[esp+0x2c]` target word), the object type byte `+0xaa`, the unit `+0x212`/`+0x218`, weapon magazine `+0x22c` are read from the code at `0xcf3d0..0xcfa70`, not run. The hook writes `EBP` and `ECX`; the first run should confirm the lift takes the register writes at an instruction entry.
- The combo's timing window is unread (slice 1); the kind picks the hit, so a chain is Halo 2's.
- `MeleeIn::empty` is magazine 0's rounds at zero.
