# Halo 3 weapons, melee blows and clang (2026-12-07)

Design page: [weapon-sim.md](../weapon-sim.md#melee). Written without a build; the tests are not run. Reproduce: `cargo xtask test -p h3-sim -p sim-objects -p sim-bridge` (tests `weapon/melee_tests.rs`, `weapon_steps.rs`, `melee_hook.rs`, `sim_melee.rs`).

| Piece | State |
|---|---|
| Blow choice (prevent, clang, lunge, empty, player) | `h3_sim::weapon::melee::MeleeDef::strike`; order is this port's (D) |
| Clang pair rule | `melee::clangs` |
| Seam | `WeaponStep::melee` with a default that answers a gap |
| Caller | `sim_bridge::sim_melee`: before and after hooks on the hit test `0xcf3d0` (`points::UNIT_MELEE_HIT`); `sim_objects::melee_hook::decide` (route, then the step's answer) and `swap` |
| Lunge | Halo 2's, with Halo 3's `lunge_melee_damage` in the retail slot; no dash code |

Left:

- The hit test `0xcf3d0` finds its target after the hook runs, so `MeleeIn::struck_in_melee` and `lunging` are asked as false: the sword clang is never chosen, and a named clang effect only logs a gap. Reading the target needs the hit test's result (a hook after its ray cast, or a native port of it). A blow replaces `player_melee_damage` by writing the definition's `+0x190`/`+0x198` for the call and restoring them after; the lunge blocks (`+0x1bc`..`+0x1ec`) keep their own datums.
- Written without a build; the offsets (`unit +0x212`/`+0x218`, weapon magazine `+0x22c`, definition `+0x190`/`+0x198`, the object and tag tables at `0x4e0300`, `0x4e3b44`) are read from the retail code at `0xcf3d0`, not run.
- The three combo hits (`ref_1bc..ref_1e4` in `item.txt`) are unnamed there, so the generated `Weap` reader omits them. Naming them means changing the converter's `MELEE_DAMAGE` paths and running `cargo xtask tags-gen`. The combo's timing window is also unread (slice 1).
- `MeleeIn::empty` is magazine 0's rounds at zero; `lunging` and `struck_in_melee` are open (above).
