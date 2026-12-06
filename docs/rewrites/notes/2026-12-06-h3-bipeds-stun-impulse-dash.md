# Halo 3 bipeds: stun, impulse and the dash (2026-12-06)

Research for [h3-bipeds.md](../h3-bipeds.md), slice 10. Read on 2026-12-06
from the `h3` project (read-only copy, no analysis, the `scripts` probe
`dis`, `dec` and a linear `disl`, which disassembles each address it
passes, since the project's code recovery has holes where the register
save stubs split a routine). It settles the `S` marks of the
[research note](2026-12-06-h3-bipeds-research.md) on these three and
corrects two of its readings. Marks: **E** read from the disassembly,
**S** inferred.

## Two stuns that share a word

| | The biped's task count | A player's movement stun |
|---|---|---|
| Fields | `object +0x492`, a byte | `object +0x390`, a float (the term), `+0x394`, a halfword (its ticks) |
| Set by | the `biped_stun` task, `0x82395740` | the damage aftermath, `0x82326710..0x82326840` |
| Counts down | once a tick, `0x820e5950` (**E**) | not found: nothing in the recovered code writes `+0x390` or `+0x394` besides the hit |
| Read by | the ground input's lateral damping (`0x8236df68`, `0x820e6e60`), the unit's idle gates (`0x820bda28`, `0x82388cf0`) | the speed scale (`0x8236e12c`), the jump (`0x82384f20`) |

The research note's "`stun = dt × +0x492 / stun_duration` feeds `+0x390`"
was wrong in its last half: the fraction feeds the input's `+0x9c`, the
lateral damping, not `+0x390`.

### `biped_stun` (`0x82395740`)

```text
ticks = trunc(fmadds(bipd.stun_duration (+0x334), ticks_per_second, 0.5))     0x823957b4, fused
object +0x492 = ticks < 255 ? ticks : 255                                     byte
animation 0x15 (0x82352f98)
if +0x492 > 1 and bipd +0x310 bit 10 (dead_physics_when_stunned) and physics mode (+0x4c2) != 3:
    half = +0x492 >> 1
    seed = seed × 0x19660d + 0x3c6ef35f           the shared stream (**E**: the amount's too)
    +0x492 += ((seed >> 16) × half) >> 16          a byte sum: it wraps
    0x820e2f78(object, 0)                          clears the fixed-velocity flag (+0xac bit 9), wakes the physics
    0x8236d508(motor, object, 2)                   the motor goes to mode 2, the dead mode
```

The task's trigger (an EMP on a `stunned_by_emp_damage` biped, **S**) is
not traced. Retail's `stun_duration` is `1.7`: a count of 51, and 56 with
the stream at 0. `bipd +0x310` bit 10 is Halo 3's `biped_flags` bit 10;
Halo 2's `flags` holds it at bit 11 (`h3-bipeds.md`, "The converter").

### The count's effect (`0x8236df68`, `0x820e6e60`)

`0x8236dff8..0x8236e074`: `f31 = (dt × (float)(+0x492)) / bipd.stun_duration`
(`fmuls`, `fdivs`, not fused; `dt` is the game time's `+8`). `0x8236e28c`
sets the input's flag bit 5 (lateral damping) when `f31 > 0`, and
`0x820e6ef0` stores `f31` at `in +0x9c`. The ground solve scales the
horizontal change by `1 − in +0x9c` (the slice 6 note). So a stunned
biped's ground change fades in over the stun and back out as the count
runs down; the airborne branch does not read it. The count's countdown
(`0x820e5950`, at the first block that reads `+0xa0`) is before the motor
runs, **S**: the body shows no motor call before it.

### A player's hit stun (`0x82326710..0x82326840`)

`r19` is the `jpt!`, `r31` the aftermath record (`0x82339c80` builds
`record +0x30 = dd +0x5c × dd +0x54`), `r20` the victim. Gates (**E**): the
victim has a player (`+0x17c`), `jpt +0x34` (`stun`) is above 0, and the
game options' mode word (`+0x10`) is 2 (**S**: the word the damage code
reads as the game mode).

```text
gain = record.+0x30 × jpt.stun (+0x34), a negative gain is 0               fmuls
cap  = jpt.maximum_stun (+0x38) × record.+0x30, clamped to 0 .. 1          a NaN cap is 1 (the compare's branch)
if object.+0x390 < cap: object.+0x390 += gain; if it is above cap: = cap
add = int16(fmadds(jpt.stun_time (+0x3c), tps, 0.5))                       three fused, each truncated to a halfword
min = int16(fmadds(pi +0x40, tps, 0.5)); max = int16(fmadds(pi +0x44, tps, 0.5))
if object.+0x394 < min: = min;  += add;  if above max: = max
```

`pi` is `matg player_information[0]` (`matg +0x15c` in the game's
pointer); its `+0x40` and `+0x44` are `minimum_stun_time` and
`maximum_stun_time`. This is the "`jpt!` Halo 3 stun lives in Halo 2's
`stun` and `maximum_stun`" pick: the hit reads `jpt +0x34`, `+0x38`,
`+0x3c`, which `h3convert` writes there. The speed scale and the jump
penalty read the term `+0x390` (`fnmsubs(term, pi +0x34, 1)` at
`0x8236e12c`; `fnmsubs(pi +0x38, term, 1)` at `0x82384f2c`).

## Impulse (`0x82339fb0`)

```text
a = acceleration_scale(victim)                  0x82339f48: the definition's +0x14 of the first object up the
                                                parent chain whose flags (+0xac bit 7 or bit 4) stop the walk,
                                                or of the last
return unless a > 0.001 and the caller's byte
f = jpt.instantaneous_acceleration (+0x40) × a                             fmuls
return if the caller's stack byte +0x57, or f <= 0.001
0x820f53b0(victim, hit position, 0)             stores the position at object +0xc0 (the "marked" outcome)
kind = object byte +0x9a;  g = kind in {0, 1, 12} ? ~(object +0x174) bit 18 : 1;  return unless g
explosive = amount > 0.5 and jpt.damage_flags bit 5;  bit22 = jpt.damage_flags bit 22
if game mode == 1 and options +0x158 bit 2:                                (campaign)
    unless kind in {0, 1, 12} and (the victim has a player or 0x8233bfa8(victim, 1, 1, -1, 0, 0)): f ×= 2
v = direction × f                                                          fmuls ×3
if kind in the set 0x1cdf: return unless f > (kind 0 ? 0.3 : 0.05)         0x8273d40c, 0x8273d314
0x8233d9d8(victim, caller byte, r5, explosive, bit22, r9, v)               queue
```

The queue (`0x8233d9d8`) writes a `0x20`-byte record (the vector, the
object, the flag halfword: bit 0 the caller's byte, bit 1 explosive, bit
2 bit 22) into 64 slots at the globals' `+0x158`, or runs it at once
through `0x8233d7f8` when the queue is full or off. The flush applies it
to the rigid bodies, which is the physics model's. `biped_accelerate`
(`0x82396160` → `0x82395d50`) is a biped's own body of it (a spin on a
random axis for a ragdoll, `0x82318d78` the impulse on the bodies): not
ported, a named gap. The port answers the vector and the flags
(`h3_sim::impulse::plan`); the host applies them.

## The dash (`0x82346220`, physics mode 6)

The start (**E**):

```text
return if the physics mode is 6, the target is none or self, or the target's kind is not 0
return unless forced or 0x8236f0d0(...)          unread
v = object velocity (0x82129c18), capped to 1.5 (0x820e83c0, over the squared length)
0x822b1610(mode, 6): flags 0, +0x4d0 target -1, +0x4d4 -1, the vectors 0   (the mode switch)
flags: bit 0 forced, bit 1 the target has a player, bit 4 own +0x174 bit 22 clear, bit 8
+0x4d0 target, +0x4d4 the third argument, +0x4d8 object +0x1a8.., +0x4e4 v
```

Each tick (`0x822f4c48` → `0x822f50e0`), settled:

| Item | Reading |
|---|---|
| Speed (`0x822f4910`) | `thr = forced ? 0.15 : 0.1`; `ceiling = dt × 12`; `spread = n > 1 and d > thr ? ((d − thr) × 2) / (n − 1) : 0`; `spread = max(spread, 1.5 d)`; `min(max(spread, 0.001), ceiling)`. `n` is the delay (`mode +0xc`), not a tick count |
| Tick budget | `min(30, trunc((base + x) + 0.5))`, `base` 2 or 6 (forced); `x` is the tracker's second output at the start (`0x822f5278`) and the distance at the refresh (`0x822f5498`); stored at `mode +0x60` |
| Delay (`0x822f5940`) | a positive `mode +0xc` loses one, 0 becomes −1 |
| Counter | `mode +0x5c` gains one a tick |
| End test | `5 < distance (+0x50)`, steering off (flag bit 2), arrived (bit 7), `mode +0x58 < 1`, or `budget + 6 <= counter` |
| End limit (`0x822f4ac8`) | see below; applied when the dash ends |

The end limit, with fused sites in order: `|v|` (`y²`, `fmadds` x, z); `cap
= |start| + 0.8`; a longer `v` is scaled by `cap / |v|`; `d = start − v`,
normalised (`0x8209b308`), `len > 1.2` pulls `v` by `min(len − 1.2, −(v·d))`
(`v·d` as `z`, `fmadds` x, `fnmadds` y) as `fmadds(d, pull, v)`; the vertical
speed may not rise over the start's by more than `0.3`. The research
note's "when the target is beyond 5, on arrival, or after budget + 6
ticks" holds; its "budgets ticks: 2, or 6 when forced, plus distance over
speed" is wrong: that is the speed function and the tick budget above,
which are two routines.

Constants: `0x82026484` 1.5, `0x82024264` 5, `0x82022518` 0.3,
`0x82022510` 0.8, `0x8202b128` 1.2, `0x8202b100` 12, `0x827c6054` 1.5,
`0x82022dbc` 0.1, `0x8202b10c` 0.15, `0x820242d8` 2, `0x82022dc0` 0.5,
`0x8203aa78` 0.001, `0x8273d40c` 0.3, `0x8273d314` 0.05.

### Not settled: a named gap

| Item | Lead |
|---|---|
| The target tracker `0x822f4d98` with `0x822f5008` (it calls the speed function) | the disassembly is read to `0x822f50d8`, not written up: it yields the distance (`0x78`), a second float (`0x80`), a unit direction and the target's position and velocity |
| The steering `0x822f5500..0x822f5940` | 29 fused operations, an arrival planner on ticks and distances, `0x820d1468` (a clamp to −1..1 and an `acos`) and `0x820eded8` (a floor) |
| What starts a dash | `0x82385610` calls `0x82346220`; the callers of that task and of `melee` (`0x82396a78`) are not traced, nor how `weap +0x1b0` bit 2 `non_lunge_melee_dash_disabled` gates it |
| `0x8236f0d0` | the unforced start's test |
| The dash's exit | `0x822f49e0`: the object's velocity is taken, limited, and set (`0x820e2b70`), and bit 14 of the object's `+0x448` set for a biped |

## Other readings

| Item | Reading |
|---|---|
| `biped_accelerate` | `0x82396160(task, record)` calls `0x82395d50(object, record + 0xc)`; see the impulse section |
| `melee` (`0x82396a78`) | animation `0x13`; for a record with byte `+0x19` clear, zeroes `+0x68`, `+0x6c`, `+0x72` of the motor's block and calls `0x820e2c20`; returns 2 |
| Object `+0x390`/`+0x394` in `0x8236ec9c`, `0x8210b5a8` | the `bipd`'s heights at `+0x390`, `+0x394` of the definition, not the stun |

## Slice 10 part 2 (2026-12-07)

Owner decision: close enough, not exact. The lunge and the impulse run as
Halo 2's, with Halo 3's numbers; Halo 3's tracker, steering and Havok half
are not ported.

| Finding | Address | Status |
|---|---|---|
| The player hit stun counts down once a tick: ticks `+0x394` lose one, the term `+0x390` clears at 0 (`stun::decay`) | `0x82323978`, from the unit update `0x820d7830` | E |
| The dead mode exits when the count is 1, the physics is dead, `dead_physics_when_stunned` is set and the unit is not dead (`stun::leaves_dead`), to the ground home mode via `0x8236d598` | `0x823892b0..0x82389398` | E; unwired (our dead mode has no velocity) |
| The hit stun's game-mode gate: mode 2 is multiplayer | the impulse reads 1 as the campaign | S, by consistency |
| The countdowns run before the motor update | dispatcher untraced | S |
| The `biped_stun` trigger | not found | gap; the aftermath starts it for an EMP on a `stunned_by_emp_damage` biped (design reading) |

The aftermath seam: `sim_objects::damage_steps::DamageStep::aftermath`
runs after a struck instance; `H3Store::hit_stun` applies the hit to the
victim's state (store version 4 adds the term, its ticks and the penalty).
The matg numbers are read from the loaded map's Halo 3 `matg`
(`+0x2b0`, `+0x2bc`, `+0x2c0`).
