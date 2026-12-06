# Halo 3 weapons, slice 5: lock-on (2026-12-07)

Source: the Halo 3 XEX in the Ghidra project `disc/ghidra/h3`, read with `H3Probe.java` (`dec`, `dis`, `xrefs`, `words`), as in [the slice 4 note](2026-12-06-h3-weapons-slice-4.md). Design: [h3-weapons.md](../h3-weapons.md#lock-on). Code: `crates/games/h3-sim/src/weapon/trigger.rs`, `state.rs`, `def.rs`; `crates/rewrites/sim-objects/src/weapon_steps.rs`.

## Addresses

| Address | What it is | Where it lands |
|---|---|---|
| `0x8234e510` | state 6 (locked): countdown is `lock_on_hold_time` (def `+0x84`) in ticks by `fmadds(rate, s, 0.5)`; owner indicator on | `Run::lock_state` |
| `0x8234e608` | state 5 (acquiring): countdown is `lock_on_acquire_time` (`+0x88`) | `Run::lock_state` |
| `0x8234e498` | state 3 (tracking): countdown 0; owner indicator on (tail call to `0x82324878(unit, 1)`) | `Run::begin_track` |
| `0x82351028(unit)` | the unit's tracked target (`+0x218` handle, `+0x21c` marker index, `+0x220` float of at least 1.0) when the target's model has that marker with flag bit 0 | `LockFacts::from_holder`, `from_owner` |
| `0x82351120(weapon)` | the weapon's lock still held: game time less body `+0x26c` under the tick rate, `+0x1a4` names an object; answers `+0x1a4` and `+0x17e` | `Run::held` |
| `0x8234bb00` | the holder (the parent unit, or a vehicle's seat occupant) | the unit for `from_holder` |
| `0x8234bac8` | the owner unit (`+0x16c` when `+0x161` is set) | the unit for `from_owner` |
| `0x82322390` | warns the target and its children: the target player's byte `+0x2a6` (mode 2) or `+0x2a7` (mode 4) set to a tick count | `Cmd::TargetWarn` |
| `0x82324878` | the owner's tracking indicator, on or off | `Cmd::TrackIndicator` |
| `0x820ac748` | object by handle and type mask | `TargetNow::exists` |

Constants: `0x820221fc` is 1.0, `0x82022dc0` is 0.5, `0x8202251c` is 0.0.

## Behaviour read

- The holder's `+0x17c` is its player index: lock-on runs for a player only. A holder that is not a player makes arm 5 fire the second barrel (the zoom arm's fallthrough), and the track action's second shot go straight to state 6.
- Weapon body: `+0x1a4` the locked handle, `+0x17e` its marker. At the top of the update the handle is cleared when `0x820ac748` finds no object or its flag word's bit 2 (`+0x114`) is set.
- Trigger record: byte `+1` is the lock hold counter, the flag halfword `+6` bit `0x100` a lock press and `0x200` the grace started.
- Arm 1 with weapon tracking type 1 (human) and a player holder: after the latch, a target from `0x82351028` on the holder is taken and state 6 starts. The update's result byte is set for it.
- Arm 5: a press with bit 0 and barrel 0 (the literal 0, not the trigger's barrel) ready starts the grace (`lock_on_grace_time` in ticks, a byte, saturating at 255) and counts it down while held; a player with a held lock goes to state 5 and clears bit `0x100`; a non-player fires the second barrel. A release fires barrel `+8` when bit `0x100` is set, the grace byte is non-zero and the holder is a player, clears `0x300` and sets bit 0, and unlatches both barrels.
- States 3 and 7: released, barrel `+8` fires on the rocket arm or an unexpired grace (state 7 never does), then the trigger resets; otherwise the grace counts down and a held lock starts state 5. State 7 has no setter in the update.
- State 5: the same release; held, the hold byte counts down, a lost lock idles the trigger (state 0, countdown 0, no reset effect), the countdown reaching 0 starts state 6, and the target is warned with mode 2.
- State 6: a latch trigger keeps its barrel and unlatch; any other trigger fires the second barrel `+0xa` and resets on release. While held, a new lock from `0x82351028` on the owner restarts the hold time; the target is warned with mode 4; no handle or a dead target idles the trigger; a player's countdown at 0 clears the lock.
- `Run::target` answers an object's facts from the host's snapshot at the tick start (the stored handle's, and the two acquired ones); a handle changed inside the tick that matches none is read as no object.

## Not ported

| Item | State |
|---|---|
| host side | the live bridge passes no `LockFacts`; until it does, the step names the lock-on gap and Halo 2's loop runs a lock-on weapon |
| the lock's refresh | body `+0x26c` and the unit's aim target (`+0x218..+0x220`) are written elsewhere; not located |
| `+0x161` and `+0x16c` | `Cmd::TrackIndicator` is issued whenever the trigger changes state; the host runs it only when the owner is set (name S for `+0x161`) |
| indicator off | the overheat path calls `0x82324878(unit, 0)`; the slice 4 loop does not emit it |
| `0x82322390` | the children walk and the per-player byte writes are the host's |

## Reproduce

As the slice 4 note: copy `disc/ghidra/h3` to a path with no dot, open read-only with `-noanalysis`, run `H3Probe.java` with `dec 0x82351028`, `dec 0x82351120`, `dec 0x8234e510`, `dec 0x8234e608`, `dec 0x8234e498`, `dec 0x820fe428`.
