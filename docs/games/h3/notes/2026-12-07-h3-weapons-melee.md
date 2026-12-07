# Halo 3 weapons, melee blows and clang (2026-12-07)

Design page: [weapon-sim.md](../weapon-sim.md#melee). Written without a build; the tests are not run. Reproduce: `cargo xtask test -p h3-sim -p sim-objects` (tests `weapon/melee_tests.rs`, `weapon_steps.rs`).

| Piece | State |
|---|---|
| Blow choice (prevent, clang, lunge, empty, player) | `h3_sim::weapon::melee::MeleeDef::strike`; order is this port's (D) |
| Clang pair rule | `melee::clangs` |
| Seam | `WeaponStep::melee` with a default that answers a gap |
| Lunge | Halo 2's, with Halo 3's `lunge_melee_damage` in the retail slot; no dash code |

Left:

- No caller. Halo 2's melee start and hit test run in the guest; a native hook there would call `weapon_steps` `melee` with `MeleeIn` and apply `MeleeOut` (the blow replaces `player_melee_damage`; a clang plays the effect and drops both blows). Until then the sword clang is a named gap.
- The three combo hits (`ref_1bc..ref_1e4` in `item.txt`) are unnamed there, so the generated `Weap` reader omits them. Naming them means changing the converter's `MELEE_DAMAGE` paths and running `cargo xtask tags-gen`. The combo's timing window is also unread (slice 1).
- `MeleeIn::struck_in_melee` and `empty` are facts the caller must supply.
