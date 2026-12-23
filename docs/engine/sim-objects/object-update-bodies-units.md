# Object update bodies: units, weapons, vehicles and bipeds

Status: Built (native only). The bodies of slices 6a, 9, 10, 6c, 7a and 7b: the unit update, the weapon, the vehicle and the biped. Contract page for [sim-rewrite-objects.md](sim-rewrite-objects.md) phase 3; entries are in [object-update.md](object-update.md).

## Slice 6a bodies

On the look path of `cba50`, `sim_objects::unit::look_up` completes
`frame_up × aim` and evaluates `aim × left` in packed binary32 lanes.
The adapter reconstructs the six XMM outputs at the normaliser call.
The scalar SSE path handles exceptional operands, out-of-range
intermediates and float environments outside the packed path’s proof.

Each is **C** for its control flow and accesses: read at its address
with `h2 disasm`, and compared with the lifted original by the typed entries' tests
(`sim_bridge::lifted_diff`). Field names are ours and **L**. `unit.rs`'s header records each
body's frame and the registers it keeps across calls.

**Transfers.** The eight integer registers, the `xmm` registers, MXCSR
and the x87 state are retail's at every call and return. Flags are left
undefined at every transfer of `cba50` and `c85c0`: no caller
and no callee reads them before writing them (`cargo xtask probe sim-liveness`).
`c6b30` and `c7840` reproduce them, as the ports they come from do. x87
sequences (the `_ftol2` arguments, the six "moved" tests, the clamp's
`fpatan`, `fsqrt`, `fsin` and `fcos`) run through `x87::abi` on the
guest's x87 state, with the last instruction and data pointers retail's
last x87 instruction leaves.

**Shell `c6b30`.** Calls `c49b0`, `c58f0` and `c60c0` with the unit on
the stack, then `c5eb0`, `c6740`, `114c60`, `c6990`, `c6810` and `c50a0`
with it in `eax`; `al` is the OR of the first five answers. `c60c0`,
`c49b0`, `c58f0` and `c5eb0` ("Slice 6b bodies") and slice 6c's `c6740`,
`114c60`, `c6990`, `c6810` and `c50a0` are bodies (fused). The port it
comes from (`sim_physics::objects::unit`) is an oracle.

**Movement `c60c0`.** Typed (`sim_objects::unit_update::movement`, with `clamp` and `aim`); no register body remains. Returns 0 at once when definition `+bc` bit 10 or
body `+10a` bit 2 is set. Otherwise it moves the aim (body `+168`)
toward the desired aim (`+15c`) and the look (`+18c`) toward the desired
look (`+180`).

With both of a pair's rates zero (definition `+144`,
`+148`; `+150`, `+154`; times `+14c` when body `+1bc` is 1) the
direction is copied and clamped (`cba50`, typed; for the aim only when
`c4970` answers) and its velocity (`+174`, `+198`) set from `[4687a4]`.
Otherwise `c7840` (typed, with `c7300`, `c75d0` and `c7750`) turns it in the unit's frame (`b9fc0`) when
the limits record's (body `+ [body+33e]`) bit 5 (aim) or 6 (look) is
set, or `11f0d0` turns it in the world (all typed in `unit_update::world`). The aim's two rate fractions
(`11ce20`, `1201a0`, clamped to 0..1) become the bytes at `+243` and
`+1f8` through `_ftol2` (`322b0c`), which pops the x87 stack. When any
of the six components moved by more than `[45dbdc]` the unit is woken
for the post walk (`bba20`, fused) and `al` is 1.

**Clamp `cba50`.** Returns 0 when the limits record's bit for the
direction (5, or 6 for the look) is clear. Otherwise it takes the unit's
frame (`b9fc0`; for the look re-based on the aim, normalised by `30bf0`
and `11d000`), builds a matrix from it (`1420f0`), takes the direction's
yaw and pitch in it and clamps them to the record's ranges (`+4..+10`,
or `+14..+20` for the look). When either clamped it writes the direction
back from the clamped angles. The x87 compare of the yaw against its
minimum leaves the x87 status and pointers that a later x87 user sees.

**Idle test `c85c0`.** 0 when the unit has a parent (body `+14`), when
bit 26 or 27 of its record word (body `+ [body+346] + 4`) is set, or when
any of seven `e6fe0(unit, n)` tests answers; then 0 when a held weapon
(the two index bytes at body `+212` into the handles at `+218`) answers
`100880`. Else 1. The result is also stored in the top byte of the
caller's `ecx`, saved and restored in the frame, so `ecx` returns with
it.

**Aim `c7840`.** `sim_physics::unit_aim::step` computes joint-space
direction and velocity with scalar SSE and x87. It returns a call or
return to its driver. The object update can fuse the step when it owns
aim.

With the animation subsystem selected, the object update emits the
call and `sim_anim::unit_aim` plans and commits the segment. Both
drivers use the guest frame across all nine return sites.

### Not verified for slice 6a

- Captures from Waterworks and a campaign level: registers and RAM at
  the n-th call of `c6b30`, `c60c0`, `cba50`, `c85c0` and `c7840`,
  compared with the lifted build. The harness covers
  synthetic pools only.
- The harness compares the eight integer registers, the flags, memory,
  `xmm` and the x87 state at callouts. `_ftol2`'s stub pops the x87
  stack without storing the truncation, so the `+243` and `+1f8` bytes
  are checked only against stub answers.
- That the x87 crate's transcendentals do not depend on the rounding
  mode is read from its source, not checked in a test.

## Slice 9 body

**C** for its control flow and accesses: read at `fdfb0` with
`h2 disasm` (`fdfb0..ff576`, 77 calls, five jump tables). Typed Rust
since slice K5: `sim_objects::weapon::update` over `WeaponHost`,
installed as a typed entry by `sim_bridge::sim_weapon`.
`weapon_update_typed` in `tests/sim_objects_differential.rs` runs it
against the lifted original over the weapon dressing (two triggers and
two barrels in every state the tables reach). Field names are ours and
**L**.

**One kernel, three files** (`sim-objects/src/weapon/`). `update` runs
three state groups in retail's order: `state.rs` (`fdfb0..fe5ff`: the
owner, the animation block, the timers, the charge toward body `+190`,
the heat at `+180..+188`, the effect at `+244`, the definition's `+2c0`
entries), `triggers.rs` (`fe5ff..fefee`: the trigger loop, states 0 to 7;
the jump tables are `match`es) and `barrels.rs` (`fefee..ff576`: the
barrel loop, heat, spin and the return). Each file's header records its
fields and callees. The body is a working copy the host writes out before
each callout and reads back after; the retail frame's flag bytes and
out words are a `Frame` at retail's offsets, which the host copies to the
scratch around the callouts that take a pointer into it.

**Frame.** `sub esp, 38`, then `ebx`, `ebp`, `esi`, `edi`. With `S` the
`esp` after the pushes: `[S+13]` the result, `[S+24]` the header offset,
`[S+28]` the trigger or barrel index, `[S+2c]` the definition, `[S+30]`
the owner's handle, `[S+34]` the body pointer as read at entry,
`[S+38]` `d1490`'s answer, the object at `[S+4c]`. The barrel loop
indexes the body through `[S+34]` even after a callee moved the body,
as retail does; the state group and the trigger loop re-read it through
the header (`[S+24]`) where retail does.

**Floating point.** Scalar SSE through `sim_objects::sse`; no XMM value
is live across a call. Two x87 sequences run on the guest's x87 state
through `x87::abi`: the heat value `fld; fadd; fmul` left in `st(0)`
for `_ftol2` `322b0c` (FIP `ff404`), and the spin clamps `fld qword;
fld dword; fcomip; fstp st(0); fld; fstp dword` (the stores at
`ff46b` and `ff508`, into `[esi+20]`). `fcomip` sets ZF,
PF and CF and clears OF, SF and AF, as the `jbe` after it reads.

**Callees**, every one a callout, with the bytes `ret` pops and the
register arguments retail passes: `101690` (4), `d1490` (0; `eax`,
`esi`, answers in `xmm0`), `101fb0` (0; `eax`), `badc0` (4; `eax`),
`105e80` (4), `1daea0` (4; `edx`), `1cb710` (`14`), `105740` (0; `eax`),
`105800` (0; `ecx`), `10d4e0` (0; `edx`), `105840` (0; `ecx`), `1039a0`
(`c`; `eax`, `ecx`), `101f20` (0; `eax`), `c86e0` (4), `105fa0` (4), `1685a6`
(8; `ecx`), `103a60` (0; `eax`), `177610` (0; `eax`), `177260` (4;
`edi`), `fdd50` (8); in the trigger loop `102540` (`c`), `102f70` (0;
`eax`, `cx`), `106280` (8; `eax`), `103c40` (4; `eax`), `103a90` (4;
`eax`), `103ce0` (4; `ecx`), `1027b0` (`c`; `ecx`), `103b10`, `103bd0`
and `103b70` (4; `eax`), `102d60` (0; `eax`, `ecx`), `102e10` and
`102f10` (0; `eax`, `edx`), `1061c0` (8; `eax`); in the barrel loop
`1023d0` (4), `103e60` (4; `eax`), `102100` (`c`; `eax`), `102fb0` (8),
`103f60` (8), `103dd0` (4; `eax`), `ba7f0` (`10`) and `322b0c` (0;
`st(0)`, answers in `edx:eax`). Each is a `WeaponHost` method; none is
a body.

### Not verified for slice 9

- Captures (the slice's testable result): registers and RAM at the n-th
  call of `WEAPON_UPDATE` from a Waterworks match (charging and
  overheating weapons, dual wielding, a vehicle turret) and from a
  campaign level, compared with the lifted build. The
  harness covers synthetic pools only.
- The x87 state at callouts: the harness compares integer registers,
  flags, XMM and memory, not `st(0)`. `_ftol2` takes its argument
  there, so a wrong heat value shows only in what `322b0c` answers into
  body `+175` in a real run.
- Callee `ret` sizes are read from the pushes at each call site and the
  callee's first `ret`.
- The register-liveness tables below do not cover this body's sites
  (`cargo xtask probe sim-liveness` lists slices 1 to 5); the body keeps all
  eight registers exact, so it does not rely on them.

## Slice 10 body

The vehicle update is typed Rust: `sim_objects::vehicle::{update, gate,
reset_contacts}` over `VehicleHost`, installed as typed entries by
`sim_bridge::sim_vehicle` (`sim_vehicle::REPLACED`; "Typed guest
callouts" in object-update.md). The kernel's module doc has the table of
each callee's registers and stack. The kind part of the body is
`VehiclePart`, a `record!` (offsets from `+12c`; its untyped bytes are
bounded in `sim-bridge/untyped-bytes.toml`). `vehicle_update_typed`
(`tests/sim_objects_differential.rs`) runs the kernel over a host on the
harness guest against the lifted `efde0` over `dress_vehicle`'s cases: the
callees in order, `eax` and all memory outside the dead stack at the end
are equal (the float state is not compared). `a_parented_vehicle_makes_the_callouts_with_their_registers`
and its neighbours (`sim_bridge::sim_vehicle::tests`) pin each callout's
registers.

**Pose channels.** `f0760` and its callback `f06e0` are typed too:
`sim_objects::vehicle_pose::{channels, sample}` over `PoseHost` and
`SampleHost`, installed by `sim_bridge::sim_vehicle::pose`. The frame is a
`Scratch` at retail's offsets (the root velocity at `+18`, the list
channel's record at `+2c`, the main record at `+4c`, the graph iterator at
`+6c`); the callback is the one callee `f06e0`, which the entry asserts.
Each `1c6470` bind takes the manager's current graph datum (`+68`) in
`ecx` and writes it beside the clip key in the channel record. The
callback resolves the clip through that record's graph datum.
`vehicle_pose_channels_typed` runs both kernels against the lifted
originals over `dress_channels` and `dress_channel_callback`; `pose_fold`
folds the weights, ids and samples' arguments into the state both end with.

**Frame.** Retail's `efde0` makes a `1984`-byte frame through the stack
probe. The typed entry keeps the slots a callee reads or writes through a
pointer in a `Scratch` of that size, at retail's offsets: the cell
`ef4f0` writes at `+14`, the velocity change at `+20`, the node matrix at
`+48`, the damage record at `+7c` and the contact buffer at `+104`. Every
call reserves it.

**Leaves in Rust.** Four callees of the tree are no guest call:
`efc30` is `vehicle::decay_inputs` (a destroyed vehicle's six inputs run
down), `cc380` is `vehicle::carrier_word_set` (the carrier's word `+12c`
is not none), `d6660` is `sim_effects::damage::initial_record` written
where the call was (the vehicle's and the item's hosts), and `f6010` is a
dispatch in the host on definition `+1f0` to `vehicle_effects::type3`
(`f6060`) or `type4` (`f62f0`). `sim_bridge::sim_vehicle::leaf_tests` runs each against the
lifted original over one memory.

**Bodies in Rust** (`sim_objects::vehicle_leaves`, run by `body_tests`):
`efb60` is `inputs_live` (any input the definition's `+1ec` flags name is
non-zero); `f6bd0` is `contact_counters` (the saturating counters `+34c`,
`+34f`, `+34b` over the contact buffer's flag bytes and the component's
word `+8c`); `ba3d0` is `clear_marks` (three bytes of the animation
record, then `b7360`); `b77d0` is `impulse` (`b7740` and `1c4b00` on the
two optional vectors, then the wake `b9b90`, `b7360`, `bba20` over the
`45dbdc` threshold); `ef870` is `impulse_tick` (the scripted impulse:
`ba1d0`, the axis and spin cross products, the clamp by `+23c..+240`,
the type-0 projection, `b77d0`; `fistp` is round to nearest even); and
`ef4f0` is `attach` (the attach state byte `+348`, the globals' vectors,
`eec90` or `ef070` by definition `+1f2`, the `+3dc` slide through
`2053c0`, the animation vector into `+3e4` and `+3f0`). `ef070` is
`vehicle_steer::steer` (the steering follow: the heading, the velocity's
frame and the default direction `[[468778]]` normalised under the x87
length test `45dbdc`, two `fpatan` angles on the x87 model
(`Fpu::patan`), the clamped angle's rate and the `+358` slide through
`slide`, then `+38b` and bit 1 of `+349`; no guest call, its differential
is `body_tests::the_steering_matches_the_lifted_ef070`). `2053c0` is
`vehicle_leaves::slide`: the x87 products at 53-bit precision (`f64`)
stored as `f32`, the lean moved by the two rates and floored or capped by
the limits. `eec90` is `vehicle_follow::follow` (the attach follow: the
signed angle between the body's axis and the cross of its two vectors by
`fpatan` on the x87 model, clamped to `45df50..45dddc`; the CRT `pow`
`372d48` answered as the 80-bit `st(0)` through `FollowHost::pow_st0` and
multiplied on the x87 before it is stored as `f32`; the input cells `+354`
and `+358` approach zero (`2054b0`, over `f42f0` and the import fraction
`d1210`) or the limits scaled by `+1b0` and `+1b4`; the follow cell `+35c`
approaches the value at the definition's rate; its one guest call is `pow`,
and its differential is `body_tests::the_attach_matches_the_lifted_ef4f0`
with the lifted `eec90` running on the oracle side). The callees
`b7740`, `1c4b00`, `b9b90` and `ba1d0` are guest calls through
`ImpulseHost`; the differentials place the scratch slots at retail's
stack addresses.

**Body.** The kernel works on a copy of the object's body
(`ObjectRecord`). The live host writes the bytes the kernel changed
before each callout and reads the whole body after it.

**Floats.** `f32` in retail's operand order. The x87 work is `fabs` and
a compare (exact in `f32`), `fsqrt` stored as `f32`, and the CRT's `pow`
`372d48`, a callout with its two operands on the x87 stack and its answer
in `st(0)` (`sim_objects::x80` converts the 80-bit form). From the mean
of the contacts' floats to the end of `efde0`, `xmm2` is zero, and the
callees of that stretch leave it so; the kernel uses `0.0`.

**The type physics.** Definition `+1f0` (`i16`) selects, through the
seven-entry table at `f069c` (read from the image by the host),
`f1cd0` (`VEHICLE_TREAD_UPDATE`, `ebx` the object), `f1f80`
(`VEHICLE_WHEEL_UPDATE`), nothing, `f2360`, `f3010` (with the cell),
`f4800` or `2056e0` (`VEHICLE_CONTACT_SOLVE`); above 6 none. A table
word that is none of these is a named panic. The modules are named for
the vehicle types: `human_tank` (0, `f1cd0`), `human_jeep` (1, `f1f80`),
`human_plane` (3, `f2360`), `alien_scout` (4, `f3010`) and `alien_fighter`
(5, `f4800`).

`f2360` is a typed kernel
(`sim_objects::vehicle_physics::human_plane`, named values on
`sim_objects::sse::Sse` and `Fpu` in the style of
[kernel-style.md](kernel-style.md): its frame a `layout!` with the two
orientations as `Matrix`, body, tag and contact buffer fields named;
`Xmm` only across the root velocity call; the slide `2053c0` as `vehicle_leaves::slide`, the
orientation leaves `141590`, `142a60`, `141f60` and `11d790` as callouts,
the solver called as its kernel; checked by `sim_vehicle::physics_tests`).
`f3010` is a typed kernel too (`sim_objects::vehicle_physics::alien_scout`:
retail's `xmm0..xmm7` as `Xmm` over structured control flow, each branch
the comparison retail makes, its frame a `layout!` and body, tag and contact
buffer fields named; the normaliser `2b400` and the clamp
`a75d0` are `vehicle_physics::leaves`; the root velocity `ba1d0`, `d1210`,
`30bf0` stay callouts and the solver is called as its kernel; checked by
`sim_vehicle::type_tests`).

`f4800` is a typed kernel too (`sim_objects::vehicle_physics::alien_fighter`, over its
guest callees; `sim_vehicle::type_tests`). Its first sixteen blocks (the attach
counter and timer, the heading and tilt, the unit scale, the root velocity, the
drive vector, the attach ratio and the two `f1380` differences, the zero-reach
push, the cell flips, the attach ramp, the speed blend; `0xf4800` to `0xf51ad`) are
named values on `sim_objects::sse::Sse` and `Fpu` like `f2360`, with `Xmm` only
across the calls that leave `xmm3..xmm7` live. From `0xf51ad` (the lean forces
and the contact solver's push) it keeps retail's `xmm0..xmm7` (`Xmm`, which the
matrix callees see) over structured control flow, each branch the comparison
retail makes; its frame is a `layout!` and body, tag and contact buffer fields
are named.

The fighter passes the object in `eax` to the trick start at `f4360`.
That call and the notification at `a9120` keep the header table in
`ebx` and the slot's byte offset in `edi`. The notification also keeps
the object in `esi` and takes the object and timer on the stack.

`f1cd0`, `f1f80` and `2056e0` are typed kernels too
(`sim_objects::vehicle_physics::{human_tank, human_jeep, solve}`, named values on `Sse`
and `Fpu` in retail's operand order, each frame at retail's address because
the callees take pointers into it) and typed entries marked `replaces_guest`
(`sim_bridge::sim_vehicle`: `tread_entry`, `wheel_entry`, `solve_entry`). The
host and every type kernel call the solver kernel directly at the `ESP`
retail's call gives it (`a - 0x18` in `f1cd0`, `f1f80` and `f2360`, the entry
less `0x9c` in `f3010` and `0x100` in `f4800`), so no guest call to the three
is left. Their guest callees: `f1740`, `f1950` (the engine), `f14f0` (the gear
power), `f5e00` (the fraction), `f1c80`, `f5ee0` and the CRT `fmod` `373b6a`
(an x87 call: `sim-objects` has no `fmod` of its own) in both types; `f5bf0`,
the steering matrix `141e10` and `142a60` in the wheels; the root velocity
`ba1d0`, the rigid body's transform virtual (`[vtable + 34h]`), `142eb0`,
`142b80` and the impulse `b77d0` in the solver.

The solver's head, the contact forces `206090`, is a typed kernel as well
(`sim_objects::vehicle_physics::forces`, split by phase into `antigravity`,
`friction` and `hold`; typed entry `sim_bridge::sim_vehicle_forces`), entered
by the solver at the `ESP` retail's call gives it. Its contact setup `207ab0`
is a Rust leaf. Its guest callees: the root velocity `ba1d0`, the ripple
noise `17c900`, the anti-gravity probe `182800`, the contact records `1821d0`,
the rigid body's motion type virtual (`[vtable + 18h]`), the push `1d1010`,
and the holds: feed `2078f0`, release `2079f0`, lookup `227990`, run `2294a0`
and end `22a4b0`.

`sim_vehicle::solve_tests` and `sim_vehicle::forces_tests` check each against
its lifted body under `lifted_diff::check_balanced` (the x87 stack and `MXCSR`
come back as they went in).

The contact gather `205be0` (`vehicle_gather`), the contact
effects `f6060`, `f62f0` (`vehicle_effects`) and the contact sound `f6670`
(`vehicle_contact_sound`, over the `1dceb0` iterator, `b8d30`, `11f470`,
`189060`, `182800`, `168f40`) are typed kernels over the retail frames, each
checked against the lifted body by a differential in `sim_vehicle`.

**Not ported.** `d7b80` (the child damage apply, 530 instructions) stays
guest. `VEHICLE_UPDATE` stays an entry whose `replaces_guest` holds, but that
callee is still guest code.

### Vehicle contact effects

`vehicle_effects::type3` (`f6060`) and `type4` (`f62f0`) place the contact
effects through the marker lookup `b8d30`, the sweep `1697c0`, the face
`1201a0`, the chain point `1763a0` and the spawn `175fa0`.
The spawn takes the effect descriptor on the stack. EBX points into the
current marker row at the position (`+0x60`) for type 3 and the end of
the direction (`+0x44`) for type 4.

`vehicle_contact_sound::contact_sound` (`f6670`) walks the contacts with the
`1dceb0` iterator, samples the ground under each contact point, keeps each
point's smoothed level in `VehiclePart::ANALOG` and plays the definition's
suspension sound by the largest slip. Each runs over the retail frame in
guest memory, with the guest callees as callouts; the contact sound names
its frame, fields and callees ([kernel-style.md](kernel-style.md)).

### Vehicle contact gather

`vehicle_gather::gather` (`205be0`) collects the contact rows into the
caller's buffer, through `ba1d0`, `1d0b20`, `1d0bb0`, `ba160`, `30bf0`,
`b8d30`, `1cfac0` and `1cfb90`.

### The vehicle body a definition needs

Halo 2's update drives a vehicle on what its `vehi` holds beside the
drive words. `sim_objects::vehicle_body::Halo2Body` reads those counts
from the definition and `complete` says whether they are enough; the
vehicle update (`MovementSteps::vehicle_model`), Halo 1's contact filter
and the agent API's `drive.body` all ask it.

| Halo 2 reads | Where (E) | Without it |
|---|---|---|
| the wheel phantom, one sphere per friction point, sphere `i` for point `i` | physics creation builds it from `phantom_shapes[0]` (`+0x38` sets of `+0x60 + 0x90 n`, each `+0xc` spheres, up to eight; `0x1d5776..0x1d5808`) at the component's `+0x98`; the loader `0x205550` fills the shape headers from `+0x38`; the friction loop casts it once (`0x1821d0`, called at `0x2067b8`) and reads result `i` for point `i` (`0x2067dd`, `0x207ab0`: compression = radius less the sphere's ground distance) | every result stays "no contact" (`0x182229`): no point touches the ground, no spring and no grip, and the body rests on its hull |
| the lift box, for anti-gravity points | `0x205510` copies `phantom_shapes[0]`'s box (`+0x48..+0x5c`) when flags bit 0 is set; `0x1d58ff` builds the phantom at the component's `+0x9c` | the hover loop skips each point's lift (`0x2063e6`) |
| a powered seat (`unit +0x1b8`) | the unit update raises the driver's power at body `+0x25c` (`0xc5f85`); the hover type scales thrust and lift by it (`0xf3055`, `0xf401e`, `0xf40ea`), the fighter its thrust (`0xf51cf`, `0xf5a91`) | the power stays 0 |
| at most 16 friction points | the loop's result buffer holds 16 (`0x206786..0x20679b`) | the cast writes past it |

`complete`: a tread or wheeled vehicle (0, 1) has friction points and a
sphere for each; a boat, plane, hover vehicle or flier (2 to 5) has a
powered seat, a sphere for each friction point and, with anti-gravity
points, the box; a turret has no drive and never is. Retail's warthog
(four points, one set of four, flags 3), scorpion (twelve, sets of eight
and four), ghost (three lift points, flags 1) and banshee (no points)
each are. Tests: `vehicle_body::tests`.

### Biped impact

`biped::impact::fall_impact` (`e4d90`) and `impact_effects` (`188180`) play
the landing effect and sound at the marker position. The search over the
tag's name table for the entry named `0x060005ba` is dead in retail (its
result is overwritten before use) and is not run.

### Halo 3 behaviours

A `vehi` in Halo 3's format, with the engine extension
([objects.md](../../formats/tags/objects.md), "Engine extension: vehi"),
gets Halo 3 behaviours on top of its type's physics. `ground_path` calls
`VehicleHost::game_behaviour` after `f6bd0`, with the vehicle's game:
`movement::vehicle_game` of the match's model (the sandbox's Gameplay), or
the game of the definition's format when Gameplay is the level's own game
(`movement::own_game`). The default does nothing; the live host
(`sim_bridge::sim_vehicle`) asks the definition's format of the loaded
map's format table (`sim_tags::formats::of`, by the definition's datum) and
the `VehicleBehaviour` registry (`sim_objects::vehicle_behaviour`,
`VehicleBehaviours::for_vehicle`) for that game's behaviour, when it claims
the format; `h3-sim` registers `Halo3Vehicle`, which claims a Halo 3
definition and reads the extension (`h3_sim::vehicle::Extension::read`).
For one with a behaviour bit set the host takes the root's linear and
angular velocity (`ba1d0`), runs `h3_sim::vehicle::step` and sets both
through `b77d0`. The rest have the retail update:

| Gameplay | A Halo 3 vehicle | A Halo 2 or Halo 1 vehicle |
|---|---|---|
| Halo 2 | the retail update on its converted Halo 2 fields | the retail update |
| Halo 3 | the behaviours | the retail update |
| Halo 1 | the retail update | Halo 1's step for a Halo 1 one ([physics.md](../../games/h1/physics.md), "Which objects"), else the retail update |
| its own game | the behaviours | as the vehicle's own format |

A Halo 3 vehicle with neither bit has the retail update under every
Gameplay.

| Bit | Type it runs on | Applied each tick | Ported and tested, not applied |
|---|---|---|---|
| vtol (the Hornet) | 3, `f2360` | self-righting (`0x82375b18` step 7), rotor damping (`0x82376c58`), the hover: rise target (step 2, kept per object between ticks, `hover_from`) and up acceleration (`0x82377118`) as a vertical-speed change past gravity (`h3_sim::vehicle::hover`) | drag (step 6): the converter writes it as type 3's terminal speeds, so it is not run twice |
| chopper (the Chopper) | 1, `f1f80` | boost push (`0x82378a28`) while body `+348` bit 4 is set, gyroscope (`0x82378af8`) on the roll, magic turning (`0x82377618`) about up and the bank (`h3_sim::vehicle::bank_target`: the larger of the slide's and the turn's lean, at the bank rate on the roll; a stand-in for `0x82577f38`), the leaning side's friction loss as a drift toward the lean (`bank_slip`: `bank_fraction * lean^2` of the forward speed a second, `lean` the sine of the tilt) | the loss per friction point |

A jeep that boosts (bit 3, the Mongoose on type 1) gets Halo 2's boost as a forward speed limit (`h3_sim::vehicle::jeep_boost`) while body `+348` bit 4 is set.

The Banshee (type 5) has no Halo 3 behaviour: `f4800` already rolls and
loops (mode `+350`, counter `+351`, `f4360` starts, `f44a0` runs,
[vehicles.md](../../games/h3/vehicles.md), "The Banshee's trick and every
vehicle's boost"). `Tick::object` keys the Hornet's rise target.

The Halo 3 addresses are `default.xex`'s
([the research note](../../games/h3/notes/2026-12-06-hornet-chopper-research.md)).
Type 3 already flies at the speeds the converter derives from the
Hornet's thrust and drag and lifts on its slide rates, so drag on top
would count twice. The hover adds only the thrust the rise target wants
beyond gravity: nothing at rest on the target, a push while the lift
input (`body +1b8`) is held and a brake when it is released.

Magic turning
and the bank run from the driver's aim (the Hornet's yaw is type 3's own, `ef070`, at the tag's turn rate): the host flattens the
body's `desired_aim` (`UnitPart`) onto the plane across its up and gives the
signed angle from its forward as `Tick::aim` (`vehicle_behaviour::aim_error`,
positive turning left); no aim, or one with no direction there, runs neither. The Hornet's pitch is not used: its rise already reads the aim's pitch.

Approximations, until a kernel replaces them:

| Input | Halo 3 | Here |
|---|---|---|
| Power | `object +0x2ac` | 1 |
| Rise target | vehicle state `+8` | kept per object in `h3-sim` (`Tick::object`), lost on a save or rollback; with no kept target the body's height (`Tick::rise`) |
| Gravity | the world's | Halo 2's 4.1712 world units a second squared (`GRAVITY` in `sim_vehicle`) |
| Boost fraction | `0x820da2e8` | 1 while boosting |
| Engine speed (gyroscope) | the engine state | forward speed times 2π over the wheel circumference, at most the engine's maximum |

### Not verified for slice 10

- Captures from a match with vehicles (the slice's testable result):
  registers and RAM at the n-th call of `VEHICLE_UPDATE`, one per
  vehicle type the table dispatches (tread, wheel, the flier types,
  turrets), on the ground and woken by an early mover, compared with the lifted build. The harness covers synthetic pools,
  with stubbed callees.
- The harness does not compare x87 state at callouts. `372d48` takes
  its two operands on the x87 stack and returns in `st(0)`; the body's
  x87 sequences are checked only through what they store.
- Callee `ret` sizes are read from each callee's first `ret` (`ba3d0`
  from the `ret` of `b7360`, which it tail-jumps to).

## Slice 6c bodies

Each is **C** for its control flow and accesses: read at its address
with `h2 disasm`, and compared with the lifted original by the typed entries' tests
(`sim_bridge::lifted_diff`). Field names are ours and **L**.
The seat iterator, idle test, direction clamp and import fraction are
typed entries (`sim_bridge::sim_units::leaves`). The header of
`unit_anim.rs` records its body's frame, the registers it keeps across calls and the order of its calls;
this section records what a caller or a later lane relies on.

**Transfers.** The eight integer registers, the `xmm` registers, MXCSR
and the x87 state are retail's at every call and return, and every
store retail makes is made, stack slots included. Flags are left
undefined at every transfer: no entry and no call site of these bodies
reads them (`cargo xtask probe sim-liveness 0xc6740 0x114c60 0xc6990
0xd0620 0xd0690 0xc6810 0xc50a0 0x111650`). Scalar SSE runs through
`sse.rs` on the guest's registers. The x87 work is three `fld`/`fistp`
pairs (`114cce`, `c5214`, `c5281`) under the guest's control word, with
the last-instruction pointers the `fistp` leaves. `111650` touches no
x87 state.

**Timers `c6740`.** Counts down body `+2e8` (zeroing `+2e4` at 0) and
`+2ca` (at 0, the deferred injury notice `1c9c80(unit, +2c8, +2cc, 0,
1)`, then `+2c8` = 0, `+2d0` = none, `+2cc` = 0); either running makes
`al` 1. Then the byte `+1f4`: at 0, `cffc0` (`edi` the unit); while it
runs `al` is 1.

**Dialogue `114c60`.** The dialogue block is body `+ [body+342]`. Its
timer `+3c` is refilled from the tick rate (game time `+2`) through
`fld`/`fistp` when `+3e` is left; `+42`, `+40`, `+4e`, `+4c` (clearing
the handle `+54`) and `+50` count down. While a line plays (`+c`
positive) it starts once (`+48`: `20b140` without a sound `+1c`,
`1891d0` with the record `[E+c..18]` for the handle `+54`, `20d220`),
calls `20d570` once before and once after (`+49`), `20fd50` with a
sound, and clears `+c`. Last, body `+208` moves toward zero by a step
clamped between two constants. The Halo 1 search dialogue hooks this
point (`before`), so the body is guarded under Halo 1.

**Team `c6990`, seats `d0620` and `d0690`.** Unless body `+10a` bit 2,
the team word `+138` is the player's (`+13c`; `i8` at `+c0` of its
`21c`-byte record), else the actor's (`+12c`; `+24` of its `888`-byte
record), else for a vehicle (`+aa` 1) the seated units' teams through
the seat iterator in the frame (`E+4..1c`): a unit whose seat record
(vehicle definition `+1cc`, `b0` bytes, bit 11) is flagged gives one
candidate, the others another; the team is that one when they agree or
the flagged one is none, else none. `d0620` climbs from the unit to its
top biped or vehicle ancestor (while body `+4` bit 26 is set), storing
the 1 it shifts over its saved `ecx`; `d0690` walks that ancestor's
children (siblings `+c`, children `+10`, entering a biped or vehicle
with bit 26) and stores the next biped or vehicle (`+10`), its seat
(`+14`, body `+1fc`) and its parent (`+c`). Its found byte is the top
byte of its saved `ecx`, so `ecx` returns it. Both are leaves: no call.

**Camouflage `c6810`.** In the campaign with the Assassins skull, an AI
unit whose team is none, outside `0..10`, or not friendly to the local
player's (`bfe60`, `al`) gets body `+134` bit 3. Outside the campaign the
body passes the mode test only where `engine::skull_gate` answers it for
Assassins (a Firefight host, [skulls.md](../../extensions/game/skulls-modes.md#the-campaign-gate)),
as the lifted code does with the hook at its `jne` (`c683f`). The level `+2b0` moves
by `+2b8` times the tick toward 1 (bit 3) or 0, clamped; reaching 1 with
an effect at `+d4` calls `b58c0(+d4, mask)`. The level `+2b4` moves by
the tick times a constant toward 1 (bit 4) or 0, clamped.

**Light `c50a0`.** For a player's unit, in every game mode: retail's
body returns at once outside the campaign, and `unit_update::light` lifts
that gate so a multiplayer or System Link player has the flashlight.
A feature that hooks this point keeps the guest body (`keep_guest_body`),
and `unit_update::update` runs that body through the hook chain; outside
the campaign the body does nothing, so the kernel runs after it
(`unit_update/tests.rs`, `a_kept_guest_light_body_leaves_the_multiplayer_flashlight`).
Halo 1's scope and flashlight hooks are on every map, so without that the
multiplayer flashlight was lost on all of them.

The toggle is a control flag (bit 2, beside jump's bit 1), so it travels
with the player's input as any control does. In the campaign, without
the player record's flag `+88` and without the Envy skull, the toggle
(body `+148` bit 2) switches `+134` bit 29 with `c5890(4)` or
`c5890(5)` (the latter starting the timer `+268`); the timer counts
down by the tick, and bit 29 clears when the unit has a parent, is
dying (`+10a` bit 2), or the timer ran out while the game runs
(`[[5107e8]]`). The level `+264` then moves toward 1 or 0 by one tick
over a tick-rate-scaled time.

With the flag or Envy (the campaign only): the camouflage
toggle through `c5740(unit, 1)` and `+134` bit 15, and the timer `+2be`
ending in `c5890(3)` (`+2bc` 2, then cleared) or `c5740(unit, 0)`
(`+2bc` 1). The Halo 1 flashlight and scope hook this point
(`before`), so the body is guarded under Halo 1.

**Animation state `111650`.** It picks two animation names: A (against
the animation block's `+70`) and B (against `+7c`), from the record
argument (`+0`, `+4`, each unless none or 0; with B its byte `+8`),
else from defaults: with no parent, a name `10eef0` gives (`dl` the
record's byte `+9`), fixed names for a dying unit (`+10a` bit 2) or one
whose byte `+1f4` runs, and the limits block's (`body + [body+33e]`)
`+2c` when set. When the animation block (`body + [body+12a]`) plays
(`+0`, `+6` not none) it calls `1cb710`, `e6a20` and `1c6440` (whose
answer's word `+14` must exceed 1), then `e6b00` for the names, and a
signed `cmp` ladder on B before chooses the seat vector (`bfc90`,
`1c7380`, `10eea0`, `10ee70`, `13e420`, `ba160`, `1c73a0`, `142570`,
`b8bd0`, then `e5840`), the three channel marks (`or byte [ebp+11|31|51],
1`), `e4300`, `11b710`, or the kill test (`10f5f0`, `a7670`, `d6bc0`).

The two calls to `11b710` pass the unit in `eax` and the name on the
stack. At `111b52`, `ecx` holds the name. At `111ef8`, it holds the
channel flag word shifted right by 14. The differential checks both.

The low byte of `111010` decides whether to restart. With a parent,
`111bf4` passes the full result in `eax` to `c7070` before testing seat flags.

A change of names restarts them (`1103a0` unless given, `10f430`,
`1ccba0`, `10ee20`); otherwise once in 16 ticks per unit (the counter
`[55e70c]`) `1ce180` and `1060a0` for each held weapon (`+218..224`).
The limits block's three channels (`+dc`, `+9c`, `+bc`) each get
`1c68c0`, `e6a20`, `11b710`, `e6b00`, `110fc0`, `1c63f0`, `114330` and
`ba350` as their flags ask. `al` is the OR of `113910`'s, `10dc70`'s and
`10eaf0`'s answers and a channel playing. The string IDs it compares and
stores, and the `imm32` arguments it pushes, are read from the
instructions that carry them.

**Callees**, every one a callout, with the bytes `ret` pops: `cffc0`,
`c5890`, `20fd50`, `113910`, `1c6440`, `bfc90`, `1c7380`, `10eea0`,
`10ee70`, `e4300`, `10f5f0`, `a7670`, `111010`, `c7070`, `1ccba0`,
`10ee20`, `1060a0`, `1c63f0`, `114330`, `110fc0`, `10dc70`, `10eaf0`
(0); `bfe60`, `c5740`, `1891d0`, `10eef0`, `142570`, `b8bd0`, `e5840`,
`11b710`, `ba160`, `d6bc0`, `ba350` (4); `b58c0`, `20b140`, `20d570`,
`e6a20`, `13e420`, `1c73a0` (8); `20d220`, `e6b00`, `1103a0`, `1ce180`,
`1c68c0` (`c`); `1c9c80` (`10`); `1cb710` (`14`); `10f430` (`1c`).

### Not verified for slice 6c

- Captures from Waterworks and a campaign level (the slice's testable
  result): registers and RAM at the n-th call of each body, compared
  compared with the lifted build. The harness covers synthetic
  pools with stubbed callees; the player, actor, skull and dialogue
  paths are reached only with dressed fields.
- `111650`'s field names and what its callees do are read from data
  flow, not from the callees. Its callees' `ret` sizes come from each
  callee's own `ret`.
- That the stub answers reach every arm: `111650`'s ladder is driven by
  the names read from the image, so which arm a case reaches depends on
  their order, which the test does not assert.

## Slice 7a bodies

Bipeds and vehicles share the unit action update at `e6830`. The signed
offset at unit `+346` locates the action record. Its bitmap starts at
`+4`. The body visits set bits in ascending order and calls descriptor
slot `+4` with the object and action index.

On return at `e6890`,
a zero result clears that action in the current word. The scan then
reads the bitmap again so it sees changes the callback made to later
actions. The high byte of saved ECX records whether any callback
returned nonzero, and AL returns that result.

**C** for the control flow and accesses: read at each entry with
`h2 disasm`, and compared with the lifted original by the typed entries' tests
(`sim_bridge::lifted_diff`). Field names
are ours and **L**. The biped update `dd360` is typed
(`sim_objects::biped::update` over `BipedHost`, entered through
`sim_bridge::sim_biped::update`): the biped's body is an `ObjectRecord` the
host holds in an `ObjectTable` (typed through `BipedPart`, the unit part and
the core); its module doc records the order of the calls and the record and
out block it keeps in a guest frame at retail's offsets, and `sim-bridge/tests/unit_differential.rs`
(`the_biped_update_matches_lifted`) compares it with the lifted original.

The test host in `sim-bridge/tests/unit_differential/biped_update.rs`
gives both sides the same seeded responses at the facing, movement input,
movement step, state 3 step and fall impact calls. It compares the impact
slot, object, kind and weight. The four movement differentials below and
`sim_biped::impact_tests` compare the bodies of those calls separately.

The bodies below are the leaves the register-level trees still fuse
(`sim_objects::biped`); each body's doc comment records its own.

**Flags and floats.** Every body reproduces the arithmetic flags at
every transfer from the last instruction that sets them (rule 3),
through `sse.rs` and `alu.rs`, as slices 10 and 11 do; `lahf` writes `ah`
on the two `ucomiss` tests (`dd572`, `e4cc5`). Scalar SSE runs on the
guest's `xmm` registers. Three `fld`/`fistp` pairs (`dd476`, `e409a`,
`146a0a`) run on the guest's x87 state under its control word and leave
the `fistp`'s last-instruction and data pointers.

**Stores that look dead.** `1469f0` stores the product over its
argument slot and the integer over its saved `ecx`, so `ecx` returns
the integer. `e4c50` stores its float argument over its saved `ecx`
slot, so `ecx` returns that float on the paths that call `e4d90`.
`de190` reads `[U+9c..a4]`, which only `b8d30` writes: when neither
marker is found the values are whatever earlier frames left there, and
the bodies make every stack store retail makes so they match.

**Callees** of the typed update that stay host callouts (`BipedHost`), with
the bytes `ret` pops: `30bf0` (0); `e01d0`, `dc5c0`, `b58c0`, `111650`,
`10f340` (8); `e4d90` (`c`); the notice's `1cd070` (`14`),
`113740` (0), `1cc0a0` (0), `ba350` (4), `113410` (4); `1e54d0` (4: the
movement state change) and the shared `1e5af0` (4), `b8d30` (`c`); the
action handlers (8, called through the descriptor table). `bba20`,
`ba1d0`, `cba50` and `111650` are bodies elsewhere in the tree. Typed in
`sim_objects::biped` with no guest call left: the pose unwake `bfa40`
(`local_pose::local_pose`: the body's local pose array rebuilt from its
node matrices, each composed with the inverse of its parent node; its
leaves `b8bd0` (`node_matrix_addr`), `141f60` (`matrix_to_quat`: the
quaternion on the x87 model at 53 bits) and `142360`
(`frame_to_element`) are Rust, and the root transform `bdc40`, the
inverse `141590` and the composition `142a60` are frame callouts through
`FrameHost`, each answered by its Rust port; the differentials for the
two quaternion leaves are `sim_biped::local_pose_tests`), the look gate `10f820`
(`look::look_blocked`), the timer's state-two block `1faf30`
(`state::timer_block`), the timer begin `e5930` with `e5980`, `e5750` and
`e5790` (`state::timer_begin`: the state change `1e54d0` stays a callout,
the landing test `e4050` is `post::landing_test`), the action request
`e6900` with its answer log `1e77c0` and `1e6980` (`request::request`: the
wake, the handler the descriptor `[[4677c8 + kind * 4]]` names, then the
log entry), the look basis `de080` (`look::basis`: the length is the x87
square root at 53-bit precision, stored as `f32`; a short aim takes the
node's vector, flipped above the horizon, then `[[468778]]`) and the
walking move `e4450` (`walk::walk_move`: the landing's phase and ticks,
the impact `e4d90` kind 5, and the animation name through `10f340`), the
animation notice `10f430` (`notice::notice`: the flags the block's names
set, the request's two probes, the speed `1137b0` as `notice::speed`, its flag the change byte retail
writes over `a1`, and the five callouts above; the unit notice
`unit_update::anim_notice` runs the same over a callout host) the airborne move `e40d0` with the channel name `10f8f0`
(`airborne::airborne_move`: the image's generator, the strength and the
angle's cosine and sine on the x87 model at 53 bits, the cross vector
normalised through `30bf0`), and the state 3 move `e3c90`
(`state3::state3_move`: the wake, the notice with `eax` `210`, the request
record's words and the movement vectors `1e5af0`).

**A split block.** Function discovery takes `de336`, the look update's
third clamp step, for a function start (`h2 analyze --explain de336`:
"found by TailCall", from the `jmp short` at `de32c` and `de331`), so
the lifter marks those jumps as tail calls. The body runs it as its own
block; the harness's lifted side steps on through it (`SPLITS`).

**Movement.** The seat aim `df380` remains a guest call. The seat update
`e3380`, the fall test `e3700` (`biped::seat`), the state 3 turn `e3910`
(`biped::turn`) and the post state `113e40` (`biped::queries`) are kernels
the live host runs in place of its `BipedHost` callouts, over the retail
frame; their entries (`sim_bridge::sim_biped::callees`) answer the unit and
vehicle ports' guest calls. The facing update `e01d0` is `biped::facing_update`,
the movement input `dc5c0` is `biped::movement_input` and the movement
step `e24f0` is `biped::movement_step`. They use the retail frame. The
input runs the crouch gate `dfa60` and vectors `e59e0`, and the step the
crouch walk `e0c70` and state record `e2e90`, as kernels
(`biped::movement_callees`) at retail's `ESP` for each call, handing them
its SSE registers; the state 3 step `e0ef0` runs the animation start
`e16b0`, periodic `e1a80` and tick `e0e00` (`biped::state1`) the same way.

The input's six movement states select five finishes, with states 4 and 5
sharing a finish. An out-of-range state is a named gap.

#### The movement block

The input builds its out block in Rust (`biped::movement_block`): the prepare
`1e5bb0` and the finishers `1e6120`, `1e6360`, `1e67a0`, `1e67f0` and
`1e6850`. The one guest callee under them is the animation's root motion
`1cd6c0`, asked by the prepare when the animation part plays and, under the
debug byte `46fcc4`, by `1e6360`.

When its yaw rate is at least `[45dbdc]`
the prepare turns the velocity `+f4` about the up vector `+100` by the rate
times the tick, on the x87 model's `fsin` and `fcos`; a turn across the
body's `+150` takes `+150` itself and sets flag `20` at `+14`. The kernels
leave `xmm3..xmm7` as retail does. The creature update calls the same guest
functions as lifted code.

`unit_differential`'s `movement_block` runs the typed input against the
lifted `dc5c0` with these builders lifted, and compares all of RAM but the
dead stack.

The movement kernels read the live body for forced crouch `e0dc0`
(`post::crouch_at`) and the landing test `e4050` (`post::landing_at`).
The crouch walk receives all three shifted flag bits. The held test
`ddfb0` (`movement_step::held_at`) uses the unit flags, movement state,
throttle length squared at 53-bit precision and landing test. The step
classifies the original request word with `biped_leaves::animation_kind`
(`dd300`), using the image operands read by the outer update.

`sim_biped::movement_input_tests`, `sim_biped::movement_step_tests` and
`sim_biped::state3_step_tests` run the corresponding lifted checks as
part of their reference bodies. `sim_biped::facing_update_tests` covers
the facing update.

The step's frame (`0xd0` bytes of locals) keeps the `1e55d0` block at `+30`, the
position it integrates at `+18` and the two `141710`/`1427f0` blocks at `+a0`
and `+ac`. The early exit returns the byte from `ddfb0`. The full step
returns 1.

The state 3 step `e0ef0` is `biped::state3_step`, a typed kernel over the
retail frame. The state byte `+34b` selects the entry, periodic or fallback
path. The entry uses `post::landing_at` and the random range `259d0`
returns its answer in `st(0)`.

The fall impact `e4d90` and its effect spawner `188180` are
`biped::impact`, a typed kernel over the retail frames (the spawns go
through `1883e0`, `1765e0`, `188dd0` and `189400`). Each other body is a later
lane's; the segments keep every frame slot and register they read.

### Not verified for slice 7a

- Captures from a match and a campaign level (the slice's testable
  result): registers and RAM at the n-th call of `BIPED_UPDATE`, for a
  biped on foot, airborne, seated in a vehicle and riding a biped,
  compared with the lifted build. The harness covers
  synthetic pools, with stubbed callees.
- `1469f0` has callers outside the biped update (one returns to
  `167507`), and the leaves may have others; the bodies run there too
  when the switch is on. The harness enters them only as roots and from
  `dd360`.
- Callee `ret` sizes are read from each callee's last `ret` before its
  padding.

## Slice 7b bodies

**C** for the control flow and accesses: read at each entry with
`h2 disasm`, and compared with the lifted original by the typed entries' tests
(`sim_bridge::lifted_diff`). Field and
point names are ours and **L**. The module doc
(`sim_objects::biped::post`) records `dd990`'s frame, the
registers kept across calls and the order of the calls; each body's doc
comment records its own.

**Frame of `dd990`.** `sub esp, b8`, then `ebp`, `esi`, `edi` pushed;
`ebx` is pushed only once the biped has a physics component (body `+b4`),
so the early return pops three registers (`ddf46`) and the rest four
(`ddf45`, or the bit 0 exit after `ddf16`). `[S+18]` holds the crouch
step as a float, then its low byte the jump update's answer, and the
whole dword is pushed to `dd0d0`; `[S+14]` holds the crouch height's out
float, then the contact record. The output `1e5a60` writes at `[S+20..28]`
overlays the root velocity at `[S+1c..24]`.

**The contact switch.** The output's index is checked against the
component's count `+8c` with `jle`, so an index equal to the count reads
the record past the last; a negative index compares the count with 0.
The record's word `+4` is none, or a kind in bits 29 to 31: 1 a surface
index alone, 4 an object through the per-index table `[51e9cc]` and its
model's part surfaces (`1efb40`, then the shape `1efd80` answers), 5 a
structure surface through `[4e0348]` `+144` and `+13c`; any other kind,
and none, take the record's own object `+18` when it is in the world
(body `+4` bit 22). Each kind stores the five contact words `+354..364`
in retail's order.

**Flags and floats.** Every body reproduces the arithmetic flags at
every transfer from the last instruction that sets them (rule 3),
through `sse.rs` and `alu.rs`; the `inc`, `neg` and `cmp` idioms the
slice adds are in the module (`inc` keeps CF). The crouch height's
`ucomiss` takes its parity branch as retail does. Scalar SSE runs on the
guest's `xmm` registers; `e4330` takes its speed in `xmm2` and the
post-update hands it `[+45c]`, plus the component's `+14` when `1cfdf0`
answers. Five `fld`/`fistp` pairs (`e441a`, `e46e2`, `e2ffa`, `e30a5`,
`e3314`) run on the guest's x87 state under its control word and leave
the `fistp`'s last-instruction and data pointers.

**Read from the image.** The `.rdata` constants (`45dbc0`, `45dbd8`,
`45dbdc`, `45dbbc`, `45dbfc`, `45dc0c`, `45dc68`, `45dd30`, `45dd74`,
`44ae90`, `43ff08`), the down vector `[4687bc]`, `1201a0`'s `[4687b0]`,
the probe's animation name, time and collision flags (the immediates at
`e314e`, `e3159`, `e3237`, `e323e`), and `dd0d0`'s jump table `dd2e4`,
read by the state less 1. The table has no bounds check: a state of 0 or
above 6 jumps through whatever follows it in retail, and the body
returns an unowned fault there instead. The harness keeps the state in
1 to 6.

**Jump.** `sim_objects::biped::jump::launch` implements `e4770` after
the input and cooldown checks at `e4680`. Both Chief definitions in
`shared.map` set `bipd +1f8` to 3.08 world units/s. At `e47f3..e481b`
a player scales this speed by `1 − player_control[+7c] × body[+2e4]`.

At `e4887..e48fb` the game projects velocity relative to the moving
support (`109e00`) onto the biped's up vector. It adds the shortfall
along that axis if the projection is below the requested speed.
`e57e0` sets body `+348` bit 0 and seeds the airborne count `+399` to
the threshold used by `e4050`. Launch clears cooldown `+39c` and
publishes the velocity to both the object and rigid body.

**Air control.** For the player in physics state 1, `dc953` supplies
`e4050`'s airborne result to `1e5bb0` (input `+14` bit 2).
`1e62bf` takes the air acceleration from the player control record
(`[matg +134] +4c`), 1.05 world units/s² on Ascension.
`1f0a45..1f0ae2` limits the horizontal velocity change towards the
stick target to 1.05 × 1/30 = 0.035 units/s per tick there.

`1f0ae7..1f0afd` subtracts gravity times the same tick length
from vertical velocity. Input `+130` comes from `[[51e9c4]]` (`dc8a8`,
`1e5c86`). The standard gravity loaded at `1eb584` from `4455d8`
is 4.1712594 world units/s², a loss of 0.139042 units/s per 30 Hz tick.

The disc test `biped_launch_and_free_flight_match_lifted_through_the_apex`
compares `e4770` and 32 unconstrained Havok steps on separate motion
states. It checks all three position and velocity components each tick.
Player steering and contact constraints run outside this fixture.

**Ground contact.** In `biped/post/input.rs`, `dd0d0` gives `ba160` a
52-byte world matrix. At `dd1fb` the translation at matrix `+28` goes to
`1e68a0`, which copies all three coordinates into physics record `+1c`.
These writes fill the contact input without changing the rigid body origin.
The next vector at record `+28` comes from matrix `+4` when definition
`+bc` bit 11 is set, and body `+168` otherwise.

**Stores that look dead.** `e4330` stores body `+348` bit 6 at
`[E+3]`, which nothing reads. `dd990` sets the damage packet's word at
`[S+bc]` and its byte at `[S+c4]` before `d66d0`, and `dd0d0` reuses the
object's argument slot `[S+58]` for three flag bytes in turn and then the
early mover; the bodies make every stack store retail makes.

**Callees** that stay callouts, with the bytes `ret` pops: `1ec500`,
`1d1c10`, `1e5a60`, `1cfdf0`, `1201a0`, `1c9c00`, `1e20b0` (answers in
`xmm0`), `1d0870` (0); `d6660`, `b9b90`, `ba160`, `badc0`, `1efb40`,
`25aad0`, `1fb6f0` (4); `d66d0`, `1c4b00`, `1efd80` (8);
`114b60` (`c`); `d7b80`, `1697c0` (`18`); `1e68a0` (`28`). Fused bodies
in the tree: `baf80`, `b7360`, `bba20` (slice 1), `ba1d0`, `b7740`,
`b9dd0` (slice 4), `1469f0`, `e4050` (slice 7a). None reaches `bd090`, so
no root is in `FLOAT_OPT_OUT`. Function discovery finds no start inside
any of the ten (`h2 analyze --functions`), so none needs `SPLITS`.

**Not ported.** The AI hooks `1ec500` and `1e5a60`, the damage packet
`d6660`, `d66d0` and `d7b80`, the physics step
`1e68a0` and the queries below the contact switch and the probe. Each is
a later lane's body; the segments keep every frame slot and register they
read.

### Not verified for slice 7b

- Captures from a match and a campaign level (the slice's testable
  result): registers and RAM at the n-th call of `BIPED_POST_UPDATE`, for
  a biped standing, crouching, jumping, landing and on each contact kind,
  compared with the lifted build. The harness covers
  synthetic pools, with stubbed callees.
- The leaves and segments may have callers outside the post-update; the
  bodies run there too when the switch is on. The harness enters them
  only as roots and from `dd990`.
- The `fistp`s assume the guest's control word masks the precision
  exception, as in slice 7a.
- Callee `ret` sizes are read from each callee's last `ret` before its
  padding.
