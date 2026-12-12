# Halo 3 bipeds: ground from contacts, collision (2026-12-06)

Readings for [h3-bipeds.md](../bipeds.md), slice 8. Read on 2026-12-06 from
the `h3` project (read-only copy, no analysis) with the probe
(`dec`, `dis`, `words`, `scantxt`) and the steps of the
[research note's Reproduce paragraph](2026-12-06-h3-bipeds-research.md). The base
commit is the merge of slices 6 and 7. `in` is the input record
(`0x820e1640`), `phys` the output record.

## Ground from contacts (`0x820e7498`)

| Item | Reading |
|---|---|
| Called by | `0x820e7118` when the input has no ground object (`in +0x14` is `-1`): `phys +0..+8` (the ground velocity) is zeroed, then `0x820e7498(phys, in, &zero, &frame)`; its answer only sets whether the ground object's frame is used |
| Contact points | the physics instance at `object +0xa0`; its rigid bodies are `0x48` bytes (`+0` the points, `+4` their count), the points `0x44` bytes: `+0x10` the other object's handle, `+0x14` its parent, `+0x20` height, `+0x24..+0x2c` normal, `+0x3e` flags (halfword), `+0x42` the other body's index |
| Iterator | `0x820e7880` (next) and `0x820e7990` (the end test): over bodies then points; with its byte argument 0 (`0x820e7498` passes 0) a point whose flag bit 1 is **set** is skipped, with it non-zero none is |
| Limit | `limit = fsubs(fadds(def.radius, in +0x100), 0.001)`: `def` is the physics definition `in +8` (`bipd +0x38c`), `def +0xc` is `bipd +0x398`, the radius; `in +0x100` is the object's height; `0.001` is `0x8203aa78` |
| Choice | a point is taken when `height < limit`, `alignment > 0.866025` (`0x82022160`, `0x3f5db3d7`) and `alignment > best` (`best` starts at `-FLT_MAX`, `0x82022024`); strict compares, so the first of equal alignments stays; a NaN compare is false |
| Alignment | `fmuls` (`in +0x98`, `n.z`), `fmadds` (`in +0x94`, `n.y`, that), `fmadds` (`in +0x90`, `n.x`, that): `in +0x90..+0x98` is the reference vector |
| After the choice | the chosen point's other object (`+0x10`) and body index (`+0x42`) go to `phys +0x1c` and `+0x20`, its parent (`+0x14`) to `phys +0x5c`, and the other object's placement (`0x34` bytes) to `phys +0x24`; when the object and index equal the ones in `in +0x54`, `+0x58` the ground object's frame change is computed (`0x820f25a0`, `0x8209d1a0`, `0x82113f00`) and returned. None of this is the contact's normal |
| Returns | 1 when the ground object is the previous one (a frame was computed), else 0; with no point chosen 0 and `phys +0x1c` stays `-1` |

Fused sites placed: three in the alignment (above), none in the limit. The
port is `h3_sim::contact`.

## What the contact's normal is not

The chosen contact's normal is never written to `phys` or `in`; only the
other object's identity and placement leave `0x820e7498`. The solve
`0x820e7a38` reads its ground normal from `in +0x90..+0x98`, the same vector
the choice measures alignment against. The writer of `in +0x90` is not found:
the input builder `0x820e1640` (`0x820e1650..0x820e1a60` disassembled), the
ground build `0x820e6e60` (first 400 instructions) and the common builder
`0x8236df68` (first 700) store at `+0x54`, `+0x58`, `+0x5c` (`0x34` bytes),
`+0xec`, `+0xf8`, `+0x104`, `+0x110`, `+0x128`, `+0x134`, `+0x14c..+0x168`,
but none at `+0x90..+0x98`, so a copy routine or a record copied whole sets
it. **Unsettled.** The port keeps `Motion::ground_normal` as
that vector: a contact the rule picks replaces it, with none picked it is the
host's, kept from the tick that had one. This is what the earlier slices did
with the move's contacts; whether Halo 3's own `in +0x90` is the chosen
contact's normal, the biped's up, or the previous tick's choice is the open
question.

## Ground-mode transitions

| Item | Reading |
|---|---|
| No ground in the ground mode | the solve runs unchanged (its flag bit 0 is the mode's, not the contacts'): `0x820e7118` calls `0x820e7a38` whether or not a point was chosen; the port runs the solve on the kept normal, and answers `biped::NO_CONTACT` when none is kept |
| Order | After landing (`0x82385230`), the jump gate (`0x82385110`) calls the launch (`0x82384e48`). Success immediately enters air. Only a failed or absent jump reaches the leave test (`0x82385420`). Either transition clears the retained ground normal ([air note](2026-12-06-h3-bipeds-air-and-dead.md#gravity)). |
| Ground-loss count | the motor byte `+0x1d`, which the leave test reads; the port counts one up to `0x7f` while no point is chosen and clears it when one is (**S**: the counting site, `+0x4c0` bit 1, was not traced; the clear on ground found is the natural reading) |
| Jump timer | the motor byte `+0x1e`, which the gate counts; `enter_ground` sets it to 127 (the doc comment of slice 7), a launch to 0 |
| Launch conditions | the gate, the motor's class not hard (`+0x20` is not 1), the physics mode 1; a player's cooldown byte is set to 9 on a launch |

## The move

Halo 3 has no routine that sweeps the pills (the research note); Havok's
world step does. The port's move is `sim_collision::pill`: a pill (two
sphere centres, a radius, the `bipd`'s `radius` and standing or crouching
height: `Pill::upright`) swept against the convex hulls of
`sim_collision::hulls`, slid along the faces it meets (`slide`) and its
contacts with them (`contacts`: the point of the pill nearest a face and the
face's normal, for every hull within `TOUCH`, `0.001`, the tolerance of a
resting Havok contact). A face contact is exact in the pill's extent along the
face normal. The hull's edges and corners are not tested: a pill meeting one
is stopped a little early and reports the face's normal, where Havok's
contact would carry the edge's.

The step sees the contacts through `sim_objects::steps::{Contact, Contacts,
StepHost::contacts}` (height, normal, the skip flag, the object's height and the
reference vector), not `sim-collision`: the engine's host builds them
from a move and maps `Contact::height` from the contact point's z.

## Not settled, each a named answer

| Item | Answer |
|---|---|
| The steep case (the solve's branch at `in +0x98 <= 0.001`, which reads `in +0x128..+0x130` and `climb_inflection_angle` through `0x8209b278`, `0x82081428`, `0x82081358`) | `ground::STEEP`, an `Unported` by name; with the normal a contact the rule picks (within 30° of the reference) it is out of reach, only a kept normal reaches it |
| Moving ground (`0x8225a478`, `0x820e83c0`) | `ground::carry_cap`, fed by `Motion::ground_carry` (the host fills it not yet) |
| The landing speed of an airborne biped (the object's `+0x538`, from the move's landing report `0x8210b210`) | the host's `Motion::landing_speed`, as slice 7 |
| The airborne facing, the about-to-land ray (`0x8209d600`) | not ported (slice 7); the ray is a `sim_collision::hulls::segment` when it is |
| The dead mode's velocity | `biped::DEAD_VELOCITY` |
| The writer of `in +0x90` | above |
| That the jump launch is declined, not just its cooldown, when the motor's class is hard or the mode is not 1 | read from the launch's entry test (`0x82384e9c..0x82384eb0`, slice 7) |

## Reproduce

Copy `disc/ghidra/h3` to a dot-free path and run
`$RUSH_KEEP/ghidra/H3Probe.java` through `analyzeHeadless ... -process
default.xex -readOnly -noanalysis` with `dec 820e7498`, `dis 820e7498 200`,
`dec 820e7880`, `dec 820e7990`, `dec 820e7118`, `words 82022024 1`,
`words 8203aa78 1`, `words 82022160 1`.
