# Halo 3 weapons, slice 4: the trigger loop and heat latch (2026-12-06)

Source: the Halo 3 XEX in the Ghidra project `disc/ghidra/h3`, read with `H3Probe.java` (`dis`, plus an `hdis` command that heals the function first, so a call to a no-return helper does not stop the listing). Read-only, no analysis pass. Design: [h3-weapons.md](../h3-weapons.md). Code: `crates/games/h3-sim/src/weapon/`, `crates/rewrites/sim-objects/src/weapon_steps.rs`, `crates/rewrites/sim-objects/src/weapon/registered.rs`.

## Addresses

| Address | What it is | Where it lands |
|---|---|---|
| `0x820fe428` | the per-weapon trigger loop | `weapon/trigger.rs` `run` |
| `0x8234c730` | the autofire input (counted presses into first shot, second shot, release) | `trigger.rs` `autofire` |
| `0x8234d358` | barrel request (sets bit 1 of the barrel's first byte) | `Cmd::Request` |
| `0x8234d3b8` | barrel unlatch (clears bit `0x40`) | `Cmd::Unlatch` |
| `0x823512d0` | the can't-fire test, refuses by heat | host `can_fire` |
| `0x82351028`, `0x82351120` | lock-on acquire and hold (states 5 and 6) | slice 5 ([the note](2026-12-07-h3-weapons-slice-5.md)) |

## The Halo 3 record

| Field | Halo 3 | Halo 2 |
|---|---|---|
| trigger state | byte `+0` | byte `+0` |
| hold counter | byte `+1` | n/a |
| minimum hold | byte `+2` | n/a |
| countdown | halfword `+4` | word `+2` |
| flags | halfword `+6` | word `+4` |
| effect handle | `+8` | `+8` |
| weapon body flags | Halo 2's `+0x16e` plus 8 | |
| barrels, triggers | `0x1b4`, `0x21c` | `0x1a4`, `0x20c` |

The weapon-wide bytes are `+0x178` (press count), `+0x179` (previous), `+0x17a` (count at the last edge), `+0x17b` (autofire phase), `+0x17c` (idle counter), and the charge amount at `+0x190` (a float).

Flag bits: 1 re-arm needed, 8 first owner shot, `0x10` second owner shot, `0x20` spewing, `0x40` a charge began on a held input, `0x80` input forced down.

## Behaviour read

- Arms 0 (barrel), 1, 2 (latch autofire), 3 and 7 (charge), 4 and 6 are read; arm 5 and the tracking cases return the lock-on gap.
- The charge ramp is `charge + drain * rate`, clamped to 1, where `rate` is the ticks per game second the step host reports (`weapon_steps::rate_of`). The countdown for a charging time is `round(seconds * rate)`.
- A charged trigger discharges on release, or at a full charge on a fresh press when bit `0x40` is clear. With bit `0x40` set the ramp holds and a release resets without a shot.
- State 4 is inert: the switch has no case 4, so nothing leaves it except a reset.
- The type-7 latch: the overheated state is not raised while a barrel is in state 1 or inside its burst and holds heat. The hold bit clears for types 3 and 7.
- `fmadds` in the XEX maps to `f32::mul_add`; the modules that use it allow `clippy::disallowed_methods` with the reason "the XEX fuses" (decision 4a).

## Left unread or unported

| Item | State |
|---|---|
| `DAT_82809564` | runtime-initialised, not read from the XEX image: the minimum-hold constant is not ported, so the byte at `+2` is carried and counted down but never set |
| `cancelled_trigger_throw` | the converter does not carry it; the definition reads 0 |
| press-count source | the owner's press count (`+0x178`) is an input the host supplies through `Facts` |
| lock-on | slice 5, done ([the note](2026-12-07-h3-weapons-slice-5.md)) |
| effects, unit events, the sword strike | issued as `Cmd` values; the host's `step_command` runs them, and the default does nothing |
| live bridge | the `WeaponCalls` host does not yet read the extension, hand over the `H3` store or fill `Facts` |
| store hooks | creating a weapon's state at spawn and removing it at delete are not wired; `weapon_mut` creates on first use |

## Reproduce

Copy `disc/ghidra/h3` to a path with no dot in it, open it read-only with `-noanalysis`, and run `H3Probe.java` with `hdis 0x820fe428` (and the other addresses above).
