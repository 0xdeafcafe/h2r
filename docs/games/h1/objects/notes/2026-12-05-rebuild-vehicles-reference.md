# Rebuilt Halo 1 objects: vehicles and bipeds, reference

Reference for [rebuild-vehicles](../rebuild-vehicles.md). Commit 6cfb99a77e.

### Seats

**Flags and boarding** (`+0`; `rebuild::seat_flags`). The engine's
enter-seat search (`0x000c8bb0`) works through these checks:

| Check | Engine |
|---|---|
| seat closed to the rider: bit 16 (unit with a player), bit 17 (any other) | skipped |
| bit 9 and the vehicle has no driver | skipped |
| bit 11 (boarding seat) | entered only to take the seat `+0x3e` names (`0x000c92c0`) |
| entry marker `+0xc` (`0x000c6fb0`) and rider marker `+8` (`0x000c7160`) on the model | via `0x000b8d30`: an empty name is the object's origin, a missing one fails |
| rider within the seat's distances and angles (`+0x98`, `+0x9c`, `+0xa0`, `+0xa4`; `0x000c9040`) | zero admits no one |
| rider's graph has the label as a mode with `enter` or `enter_a`..`enter_d` | `0x0010f9b0`, string IDs at `0x00467430` |

A seat's flags are Halo 1's bits 0..10 and nothing else: no boarding bit,
no bit 15, 16 or 17, no player-gunner bit. A marker the model lacks is
written empty, the origin (a10's fighterbomber and dropships name a
`driver` their models lack). V: on 05a bit 11 is set on exactly the retail
seats labelled `_b_`; Halo 1 sets no bit above 10; on the eight pairs Halo
1's bits 0..10 equal the counterpart's on most seats and the driver bit on
every one (`seat_flags_match_halo_2s_counterparts`).
`every_seat_passes_the_engines_boarding_rule` applies the rule to every seat
of every vehicle on the ten campaign levels and both sandboxes, for the
converted Halo 1 player and, on the sandboxes, Halo 2's `masterchief_mp`
(Halo 2's graph has no mode for the scorpion's side seats: listed, not failed).

**Who fires.** `0x000cc810` makes the seat with bit 2 the driver (`+0x248`)
and bit 3 the gunner (`+0x24c`), or one with bit 18 (`SEAT_PLAYER_GUNNER`)
when its rider has a player (`+0x13c` != -1). The retail warthog's driver
seat is `0x48014`: bit 18 makes a player driver its gunner, and its own
weapon is its horn (the gun is a turret vehicle with a seat of its own). A
rebuilt seat never takes bit 18, so only Halo 1's gunner bit makes a
gunner (`a_rebuilt_seat_s_gunner_is_halo_1_s_alone`,
`the_warthog_gun_is_held_and_only_its_gunner_fires`).

**Bit 15** (`rebuild::SEAT_OPENS`). E: entering a seat tests bit 15
(`0x000d12b0`, test at `0x000d1302`; from the seat change at `0x000ea979`,
`0x000eab64`, `0x000eb1ff`) and, set, sends vehicle unit action `0x17`;
leaving (`0x000d1360`, test at `0x000d13b2`; from `0x000ea7a5`,
`0x000ea8ba`) sends `0x18`. The action table at `0x004677c8` gives them
`0x000e9370` and `0x000e9500`, which start animation state `0x0700005c` or
`0x0700005d` (seven-character string IDs, D: `opening` and `closing` by
length) on the vehicle and its attached objects. No other read of bit 15
was found (every `vehi +0x1cc` load followed by a bit 15 test, over the
whole `.text`). The retail ghost driver holds it (`0x801c`); Halo 1 has no
such flag and its graphs no such state, so a rebuilt seat never takes it.

Bit 15 is not a grenade switch: a rider throws when its seat mode holds
`throw_grenade` ([models-animation reference](2026-12-05-models-animation-reference.md#unit-graphs),
"No throw from a seat").

### Boarding

Read from the Halo 1 disc's `default.xbe` (addresses are its virtual
addresses; `.text` at `0x11000`) and Blood Gulch's tags, worktree commit
after f933e887eb.

**Halo 1's seat search** (E):

| Step | Halo 1 code |
|---|---|
| The player's action test for a vehicle (`0x000f5520`): the vehicle upright (up z against `cos(pi/2 - x)`), the rider's speed squared under 0.01 (0.1 a tick, 3 a second), the vehicle's object `+0x3c` vector (D: its spin) squared under 0.01, then the seat search | `0x000f5560..0x000f5619` |
| Per seat, `0x0003ea70`: the rider's graph has the seat's label as a unit mode with slot 7 (`enter`) set, else the seat is skipped | `0x0003eb06..0x0003eb5e` (`0x0001ce81` compares the label) |
| Point B: the seat marker's world position (`0x0008d650` on seat `+0x24`; a missing marker is the object's origin) | `0x0003eb83`, out at `[esp+0xd8]` |
| Point A: the rider's model posed at the `enter` animation's first frame (`0x000a4ce0`), its root's rotation and translation (`0x000b5f60`) put on the seat marker's world matrix (`0x000b5b40`) | `0x0003eb94..0x0003ebdc`, out at `[esp+0x6c]` |
| `<marker> enter-hint` (string at `0x001f75f8`) for a fifth output the player's search passes null | `0x0003ebfa..0x0003ec3b` |
| The search (`0x0003f490`): the smaller of the distances from the rider's bounding centre (object `+0x50`) to A and to B, under 1.0 (`[0x1f0a78]`) | `0x0003f561..0x0003f5ed` |
| Seat bit 9 and no driver: skipped; an empty label: skipped | `0x0003f5f3..0x0003f613` |
| Nearest wins; a non-driver seat's distance counts 1.5 times against a driver seat already found | `0x0003f690..0x0003f6e4` (`[0x1f0bd8]` 1.5) |

No look or facing test anywhere in it, and no read of a `<marker> enter`
marker: the XBE holds no ` enter` string apart from ` enter-hint`.

**Halo 2's test** (`0x000c9040`) takes one entry point per seat: the eye to
the marker under `+0x98`, the aim within `+0xa0`, the marker's facing
within `+0x9c`, the relative speed within `+0xa4`. The rebuilt seat holds
A as its entry marker, 1.0, pi and pi, and the counterpart's `+0xa4`.
Halo 1 measures from the rider's bounding centre (the cyborg's bounding
offset is zero, so its origin) and Halo 2 from its eye, which stands higher.

**The cyborg's `enter` roots** (frame 0, node 0; V, Blood Gulch and b30):

| Mode | Root translation | Seat marker | A on the model | Model's `<marker> enter` |
|---|---|---|---|---|
| `G-driver` | (-0.008, -0.317, -0.003) | `driver`, node 4, (-0.259, 0, 0.014), no rotation | node 4 (-0.267, -0.317, 0.011) | none |
| `W-driver` | (0.017, 0.382, 0.001) | `driver`, node 0, (-0.024, 0.166, -0.029), half a turn about y | (-0.041, 0.548, -0.030) | (-0.025, 0.600, -0.420) |
| `scorpion-driver` | (-0.077, 0.860, -0.157) | `driver`, (0.121, 0.189, 0.054) | (0.044, 1.049, -0.103) | (0.161, 1.174, -0.387) |
| `B-driver` | (-0.434, 0, -0.310) | `driver`, (-0.071, 0, 0.376) | (-0.505, 0, 0.066) | (-1.066, 0, -0.044) |

Where a model has its own `<marker> enter` it lies under A (warthog,
scorpion: within 0.06 to 0.17 across, on the ground) or behind it
(banshee, 0.56); the rebuilt seat keeps the model's. The ghost's added
marker sits 0.32 to its right at seat height. Ghost node rotations are
taken as at rest. Reproduce: `default.xbe` and `bloodgulch.map` off the
Halo 1 disc, disassembled at the addresses above; the roots from
`h1_assets::models::h1::Graph::read` of `characters\cyborg\cyborg`.

Test: `a_seat_with_no_enter_marker_gets_halo_1s_entry_point`,
`each_seat_gets_its_own_entry_role` (`h1-objects/src/tests.rs`).

### Look rates

2026-12-06, master 3fdbecc45f, `to_store::CONVERTER` 9, asset converter 6.

**Seen.** Agent API on converted Blood Gulch: on foot, right stick
`[1, 0]` for 20 ticks turned the player's yaw 200.1 to 72.6. In the
warthog's driver seat, left `[0, 1]` and right `[1, 0]` for 60 ticks: yaw
313.1 throughout, the warthog drove straight (heading -46.9 to -50.2).
The same in the scorpion.

**Halo 2 (E, `h2 disasm 185c6c 140`).** The bound controller's read
`0x00185be0` loads the port's yaw and pitch rates (`0x51ea18 + port *
0x1c`) times `0x45dc54` (`0x3c8efa35`, pi/180). For a unit in a seat
(`+0x1fc` not -1) it takes the parent's definition's seats (`+0x1cc`,
`0xb0` each) and:

| Address | Step |
|---|---|
| `0x00185d77`..`0x00185d89` | span = `+0x58` - `+0x54`; not above 0 jumps to `0x00185f3a`, `t` = 0 |
| `0x00185dad`..`0x00185dd0` | else `t` = (speed of `+0x88` - lo) / span, clamped to 0..1 (`0x00185f23`) |
| `0x00185de2`..`0x00185e07` | `+0x5c` not 0: `t = pow(t, +0x5c)` |
| `0x00185e11`..`0x00185e40` | `+0x44` or `+0x48` above 0: yaw rate = (`+0x44` + (`+0x48` - `+0x44`) * `t`) * pi/180 |
| `0x00185e46`..`0x00185e75` | the same for pitch from `+0x4c`, `+0x50` |

The native port is `engine::sim_seats::device::vehicle`. The rebuilt
seats held speed range 0 to 0, exponent 0 and the pair `(0, rate)`, so
`t` = 0 and the rate 0 + rate * 0 = 0: the look never turned, and with it
the look-to-steer vehicles. Halo 1's pitch 0 (scorpion, ghost, warthog
gunner) gave `(0, 0)`, which keeps the player's rate.

**Halo 1 (E, `h2 disasm disc/halo1.iso f987f 120`).** The player's look
update loads the player's rates (`0x2e4684`, `0x2e4694`) times
`0x1f0b40` (`0x3c8efa35`, pi/180) and `0x1f0aac` (`0x3d088889`, 1/30).
For a unit with a parent (`+0xcc`) and a seat (`+0x2a0` not -1) it reads
the parent's seat (`+0x2e8`, `0x11c` each): `+0x7c` at `0x000f99bc` and
`+0x80` at `0x000f99e2`, each compared with `0x1f0a68` (0.0) and, above
it, scaled the same way in place of the player's rate. The units are
degrees a second in both games; Halo 1 has no speed term.

**Every seat field, driver seats** (stored tags read from
`<data>/tags/tags`: the converted `halo1\vehicles\warthog\warthog.vehi~575065fe15ca`,
`scorpion\scorpion_mp.vehi~b993c6a75822`, `ghost\ghost_mp.vehi~1ac1fbafc389`,
the newest of each; retail `objects\vehicles\...`):

| Field | warthog converted | warthog retail | scorpion converted | scorpion retail | ghost converted | ghost retail |
|---|---|---|---|---|---|---|
| flags | `0x14` | `0x48014` | `0x1c` | `0x8801c` | `0x1c` | `0x801c` |
| turnover time | 0 | 0.65 | 0 | 1.0 | 0 | 0.5 |
| acceleration range | 0, 0, 0 | 0.05, 0.05, 0.0357 | 0, 0, 0 | 0.111, 0.111, 0.0556 | 0, 0, 0 | 0.0667, 0.0667, 0.05 |
| action, attachment accel. scale | 0, 0 | 1, 0 | 0, 0 | 0, 0 | 0, 0 | 1, 0 |
| listener blend | 0 | 0.6 | 0 | 0.5 | 0 | 0.05 |
| yaw rate pair | **(0, 60)** | (60, 20) | **(0, 50)** | (40, 40) | **(0, 80)** | (60, 5) |
| pitch rate pair | **(0, 30)** | (30, 30) | (0, 0) | (36, 36) | (0, 0) | (30, 30) |
| speed range, exponent | 0, 0, 0 | 5.5, 9, 1.6 | 0, 0, 0 | 0, 0, 0 | 0, 0, 0 | 4.5, 8.5, 1.6 |
| pitch auto-level, range (rad) | -0.31, -0.52..0.26 | 0, -0.79..0.79 | -0.31, -0.52..0.61 | 0, -0.26..1.31 | -0.09, -0.52..0.52 | 0, -0.79..0.79 |
| yaw range | 0, 0 | 0, 0 | 0, 0 | 0, 0 | 0, 0 | 0, 0 |
| camera tracks, HUD | 1, 1 | 1, 1 | 1, 0 | 1, 0 | 1, 0 | 1, 0 |

Bold: the pairs that froze the look. The flags differ in bits 15 and 18
and above, which the rebuilt seat leaves out on purpose
([Seats](#seats)); the speed-free retail scorpion (40, 40) is the shape the
rebuilt pairs take. The yaw range (0, 0) is retail's on every driver seat.
Reproduce: a reader of the loose tag format
(`tags::repo::format`) printing seat element `+0x0..+0xb0`.

Test: `seats_have_prompts_and_turn_rates`,
`a_seated_player_turns_at_halo_1s_seat_rate` (`h1-objects/src/tests.rs`).

### Friction and hover points (`+0x2f0`, `+0x2e8`)

| Rule | Detail |
|---|---|
| Node | every point rides the root node (0) at its Halo 1 position. A wheel's or tread's own node turns and rises with the spin and suspension animations, and a hover point on a node other than 0 gives no lift: the engine's lift reads the marker's node ([notes](../../notes/rebuild.md), "Hover points on another node"). V: every friction and hover marker on coagulation, beavercreek and 05a_deltaapproach is on node 0 (`every_powered_point_rides_the_root_node`) |
| Region | a gripping point's is the root node's collision region, any other's its own node's. One marker instance per permutation of the model's first region (D) |
| Rotation | none. V: the retail warthog's tire markers are on node 0, 0.23 below it (wheel centres, 0.19 above the origin, where Halo 1's tire points are), facing out along their axles; the scorpion's tread markers are on node 0, unrotated. The axle rotation is not taken: one rule would give the scorpion's gripping treads it too, and no run has shown it helping |
| Halo 2 point | names the marker (`+0`) and the collision region of the collision node named as the model node (friction `+0x44`, hover `+0x34`: the warthog's `tire`; the ghost's collision has one region, `__unnamed`). Friction material (`+0x3c`) stays null |
| Steering | friction flags `+4`, the counterpart point's of the same index (V: retail warthog front pair `0x26`, back pair `0x32`; every scorpion point `0x2`). E: the wheel update `0xf1f80` turns a point with bit 2 by the steering angle (object `+0x35c`, halved into a quaternion about z at `0xf1faf`; `0xf2111`) and one with bit 3 by its negative (`0xf2178`) |
| Order | points are written left and right alternating, front to back, left first (`rebuild::friction_order`), and the phantom's spheres (the physics element's first multisphere, count at `+0x6c`, centres from `+0x70`, `0x10` each) in the same order (`write_vehicle_phantom`). E: friction point `i`'s suspension compression comes from phantom sphere `i` (loop at `0x2067dd`; `0x207ab0` writes the radius less the sphere's ground distance, clamped to the radius), so they pair by index. E: the tread update `0xf1cd0` gives each point its tread speed by index parity (`0xf1e70..0xf1e8b`, `test al, 1`, into the point's `+0x8c`) |
| Region index `+0x48` | the region's own index among the `hlmt` regions, -1 for none (V: the retail warthog's 4, 7, 3, 6, its four wheel regions; the scorpion's -1). E: `0x205fd1` turns a point off once that region's damage state reaches `+0x42` |

**Wheels and treads** (`convert::wheel_nodes`: the gripping points' nodes
and every node under them) follow the source vehicle type. A wheeled
vehicle (`vehicle_type == 0`, `PhysicsKind::Vehicle { wheels }`) has its body
hold them above the hull's lowest point, each wheel node's cells cut there
and enclosed in one piece (`convert::held_wheels`); otherwise they stay
out. Halo 2 holds a vehicle on its friction-point springs and keeps its
body clear of the ground either way.

V, coagulation: the retail scorpion's
`phmo` has two tread shapes reaching 1.13 either side where its hull reaches
0.53, from 0.22 above the origin where the hull's lowest point is 0.25; the
retail warthog's has no wheel shape (a hull on node 0 whose lowest point is
0.18 above the origin, and a bumper box).

The warthog's four friction points
name wheel regions (`lf_wheel` ...; hlmt regions 4, 7, 3, 6) its `phmo`
(regions `bumper`, `hull`; bodies on nodes `hull` and `bumper`) does not
have; the scorpion's twelve name none, its `phmo` one region, `hull`, two
bodies on no node. Every friction marker of both hangs from node 0, so
marker nodes cannot tell wheels from hull.

The converted scorpion holds its
treads and the converted warthog leaves its tires out, as retail.

A biped
meets a vehicle through its `phmo` (inferred from a run where a player
walked through scorpion treads the `coll` carried; the engine path was not
traced, [notes](../../notes/rebuild.md), "Vehicle runs on converted Blood
Gulch").

Tires whole in the body would sink into the ground at spawn and
depenetration would throw the warthog about (same note). Proof
(`tests/vehicle_rebuild_disc.rs`): `wheels_and_treads_are_solid_above_the_hull`
and `held_wheels_keep_what_is_above_the_floor`.

### The physics element's phantom (`+0x2f8`)

E, the XBE (`h2 disasm`):

| Address | What it does |
|---|---|
| `0x1d5837` | at physics creation: with a phantom element whose flags (`+0x3c`) have bit 1, or else when `0xf1320` is false (it is true for a type 5 vehicle, or type 4 with `specific_type` 1, of an object with `+0x10a` bit 2), it calls `0x205510` |
| `0x205510` | returns false unless the element count (`+0x2f8`) is non-zero and flags bit 0 is set; then it copies the box (`+0x48..+0x5c`: x, y, z minimum and maximum) |
| `0x1d58ff` | builds the phantom (`0x30b480`, `0x90` bytes) over the box and stores it at physics record `+0x9c` |
| `0x206029` | the vehicle action's set-up (`0x205be0`) moves the phantom to the box, turned by the object's transform (`0x1cfb90`) |
| `0x2063e6` | in the hover loop (`0x206154`, `vehi +0x2e8` points): a null `+0x9c` skips the point's lift (`0x20665f`) |
| `0x20631d..0x20634c` | the ray: straight down (`[0x4687bc]` is (0, 0, -1)), length `f * height + f * radius` (point `+0x10`, `+0x20`), `f = 1 + anti_gravity_bank_lift * c` with `c` clamped to -1..1 (`0x45dbcc` -1.0, `0x45dbc0` 1.0) |
| `0x182800` | casts the ray against the phantom, clipping its ends to the phantom's world box (`+0x60`, `+0x70`) |

V, coagulation, read live (`h2 agent edit.get`, `phantom_shapes[0]`):

| Vehicle | Flags | Spheres | Box x, y, z |
|---|---|---|---|
| ghost (hover, 3 points) | `0x1` | 0 | -1.51..1.79, -1.51..1.51, -1.14..1.34 |
| wraith (hover, 6) | `0x3` | 0 | -2.09..1.42, -1.89..1.89, -0.70..1.20 |
| spectre (hover, 4) | `0x3` | 0 | -2.29..1.03, -1.80..1.80, -1.00..1.50 |
| warthog (4 friction) | `0x3` | 4 | -0.99..1.03, -0.75..0.75, -0.17..0.55 |
| scorpion (12 friction) | `0x3` | 8 + 4 | -1.90..2.03, -1.42..1.42, -0.31..0.79 |
| banshee (flier) | 0 | 0 | none |

The retail boxes are hand-set; the converted box is a rule (D): every hover
point's cube of half side `(1 + bank_lift) * (height + radius)`, which holds
the whole ray in any lean. The retail ghost's back point (height 0.5, radius
0.2, bank lift 0.7) reaches 1.19, close to its box's 1.14 below the origin.

Game run, converted Blood Gulch, converter version 4 (`71253b83d1`): the
converted ghost's element had flags 0 and a zero box (`TURRET_PHYSICS_ROLE`,
written to every vehicle without friction points), so it
had no phantom. Boarded and driven with the stick forward 120 ticks, it lay
on its hull at z 0.34 and did not move, while the warthog drove at 3 to 5.
Fixed in converter version 5 (`write_hover_phantom`). Tests:
`ghost_drive_is_the_counterparts_and_the_rest_halo_1s` (bit 0, no spheres,
the box exactly the points' cubes), `banshee_drive_is_the_counterparts_and_the_rest_halo_1s`
(no phantom), and on the discs `powered_mass_points_become_friction_and_hover_points`
(the b30 ghost's box holds each Halo 1 mass point's ray).

### Powered seats (`unit +0x1b8`)

E, the XBE (`h2 disasm`):

| Address | What it does |
|---|---|
| `0xc5f47..0xc608a` | the unit update's powered seats (`c5eb0`): for each element of `+0x1b8` (8 bytes: rise time, fall time), seat 0 is powered while the object has a driver (`+0x248`) or `+0x134` bit 1, seat 1 while it has a gunner (`+0x24c`); the power at object `+0x25c + 4n` moves toward 1 or 0 by one tick over the time, or jumps when the time is not above 0. Object `+0x10a` bit 2 powers it down |
| `0xf0078` | the vehicle update's type physics by `vehicle_type`: 0 `0xf1cd0`, 1 `0xf1f80`, 3 `0xf2360`, 4 `0xf3010`, 5 `0xf4800`, 6 the solver alone |
| `0xf3055` | `0xf3010` (type 4, hover) reads the driver's power |
| `0xf401e` | scales the thrust and steering vectors by it |
| `0xf40ea` | writes it as each hover point's lift scale (gather buffer `+0x12c + 0xa8 i`); `0xf4116` writes the point's lift error from its damage region's state (`+0x32`, `+0x38 + 4 * state`) |
| `0x206559` | the hover lift loop multiplies the point's lift by that scale (`[edi+4Ch]`) |
| `0xf51cf`, `0xf5a91` | `0xf4800` (type 5, flier) multiplies by it too |

No reader in `0xf1cd0` or `0xf1f80`: the warthog and the scorpion drive
without power.

V: the retail ghost, warthog, scorpion and banshee each hold one element
(`h2 object coagulation <tag> vehi`, `0x1b8`).

Game run, converted Blood Gulch, converter version 5 (`daf3b797c8`), read
with `h2 agent edit.get`: the converted ghost (`0xe683050f`) held
`powered_seats` count 0 and the retail ghost (`0xe2ae013a`) count 1. Every
other drive field, the three hover points' tuning and the phantom (flags
bit 0, a box near retail's) matched; the hover markers are on node 0.
Boarded and driven with the stick forward 150 ticks, it stayed at z 0.34
at about 0.01 a second; its body read `inactive` in `havok.bodies`.

Fixed in converter version 6 (`copy_drive` writes the counterpart's powered
seats). Tests: the drive tests (`ghost_drive_is_the_counterparts_and_the_rest_halo_1s`
and the scorpion's, banshee's, warthog's and rocket warthog's) check the
block is the counterpart's.

### Control, gears, contacts

| Item | Rule |
|---|---|
| Control (`+0x1f2`, the 16 bits after `vehicle_type`, `rebuild::VEHI_CONTROL`) | H2 selects the differential controller for mode 2 at `0xef747`. V: the field is 2 on the scorpion (the only type 0, tank) and its two cannon turrets (type 6), 0 on every other vehicle (warthog 1; pelican, phantom, gravity throne, sentinel enforcer 3; ghost, wraith, spectre, creep 4; banshee 5; the other 23 turrets 6). So type 0 takes 2, every other type 0 (`control_follows_vehicle_type`). A scorpion written with 0 creeps at 0.05 units a second with the stick held forward and drives at 2.5 with 2 ([notes](../../notes/rebuild.md), "Control field") |
| Engine gears (`+0x268`, stride `0x44`) | two inline six-float torque curves. The XBE interpolates them at `0xf15d0`, blends at `0xf1540`, reads the speed ratio at `0xf152c` and selects the next gear at `0xf18aa`. A converted vehicle holds its Halo 2 counterpart's gears ([role-audit.md](../role-audit.md)) |
| Contact points | friction and hover points in H1 mass-point order, each with the counterpart point's tuning ([Drive counterparts](../role-audit.md#native-engine-fields)). H2 reads up to sixteen friction contacts (`0x20678d`); each inline phantom shape holds eight spheres; the loader initializes active shapes at `0x205550` |

### Camera tracks (seat `+0x74`, `rebuild::SEAT_CAMERA_TRACKS`)

E: the following
camera (`0x23cbb0`) bisects the track (`0x23c980`, sampling `0x23c300`) for
the point whose forward axis's elevation matches the look pitch, assuming
elevation rises along the track. V: every retail track rises from -90 to +90
degrees; Halo 1's, read unconjugated, fall, so the search would end on the
first point, the top one, 3.5 above the warthog's camera marker whatever the
pitch (`retail_tracks_rise_halo_1s_fall`). Halo 2's default unit track is a
byte copy of Halo 1's and falls too, so a seat Halo 1 gives no track takes
the unit's (`unit +0x1f4`), else Halo 1's `globals\default unit camera
track`, converted. Not checked by eye in a game run.

### Named fields

| Field | Evidence |
|---|---|
| `vehi +0x1ec` `vehicle_flags` (`u32`) | E: [objects.md](../objects.md) (vehicle code tests bits here, `0x000efb8c`). V: the low half equals Halo 1's `vehi +0x2f0` on five of eight pairs (warthog, scorpion, wraith, banshee, Covenant gun turret); the ghost differs in bit 8, the pelican and dropship in bits Halo 2's fliers add |
| `unit +0x1c0` `weapons` (`weapon`, `tagref weap`) | V: every element of every vehicle on 05a and Coagulation that has one names a `weap` |
| Halo 1 `vehi +0x2f4` vehicle type | V: equal to Halo 2's `vehicle_type` on all eight pairs |

Halo 1's speeds carry as seconds-based values (speeds times 30,
accelerations times 900). On the eight pairs no Halo 1 word agrees with a
Halo 2 driving word on more than one pair: the warthog's Halo 1 `+0x2fc`,
`+0x300`, `+0x304` times 30, 900 and 900 are Halo 2's `+0x1f8`, `+0x1fc`,
`+0x200` exactly; every other vehicle was retuned for Havok.

### Proof

- `vehicle_type_and_flags_match_halo_2s_counterparts`: type 8 of 8 pairs,
  flags low half 5 of 8, camera 8 of 8.
- `every_vehicle_rebuilds_from_its_definition`: every distinct vehicle of
  the ten campaign levels (05a) and of Coagulation and Beaver Creek rebuilds;
  `vehi`, `hlmt` and `phmo` read back, write the same, pin nothing, hold no
  template bytes; type, flags, camera, bounds, seat labels and markers are
  Halo 1's.
- `powered_mass_points_become_friction_and_hover_points`: the warthog has 4
  friction points and gears, the ghost 3 hover points; each names a marker
  of the converted `mode` and a region of Halo 1's collision.
  `ghost_keeps_its_source_hover_points` checks the ghost's markers and radii
  against Halo 1's `phys`;
  `blood_gulch_vehicles_take_their_counterparts_drive_on_both_bases` that
  each vehicle's drive is its counterpart's.

### Character shapes and physics model

**Character shapes** (E, V):

| Field | Evidence |
|---|---|
| `bipd +0x268`, `+0x26c`, `+0x270` (`rebuild::BIPD_SIZE`): standing and crouching collision height, collision radius | V: every retail biped of the base with shapes derives them from these three; Halo 1 holds them at `bipd +0x424`, `+0x428`, `+0x42c` (`h1::BIPED_SIZE`): the cyborg's 0.7, 0.5, 0.2 against the Chief's 0.725, 0.5, 0.175 |
| `bipd +0x284` spheres (`0x80`), `+0x28c` pills (`0x50`), `+0x294` spheres | E: the `bipd` post-process `0x001c2390` (tag load dispatch `0x0011c840`, on `bipd +0x264`) writes each sphere's Havok header at element `+0x20` and a transform's at `+0x30` with the sphere as child (`+0x3c`), each pill's at `+0x20`; `0x001c2460` returns pill `i` (standing 0, crouching 1) as the character's shape, else sphere `i` of `+0x294`. V: a pill runs from (0, 0, radius) to (0, 0, height - radius), the radius in both ends' `w` and at `+0x2c`; the three `+0x284` spheres have radii 1, 1.35 and 1.7 times the collision radius, each resting on the ground (`+0x78` its radius); `+4` and `+0x1e` hold `0xffff` |

`rebuild::biped_shapes` writes Halo 1's size and builds both blocks (runtime
words zero). A biped whose Halo 1 heights are zero (the pilot, engineer,
flood infection forms, monitor, sentinel) has no pills and takes two
character spheres (`usable_size` false) sized from its radius or bounding
radius, and the three `+0x284` probe spheres.

**Physics model.** One rigid body per Halo 1 collision node with solid
cells, on the model node of that name (`PhysicsKind::Biped`), with the
rigid body words `+0x1a` 2 and `+0x1e` 1 that every retail biped body on
the base holds (`rebuild::BIPED_BODY`, 80 bodies). Retail's are ragdolls:
ten bodies of pills and a box joined by node edges (`phmo +0x30`), four
limited hinges (`+0xe8`) and five ragdoll joints (`+0xb8`)
([collision.md](../../../../formats/tags/collision.md), "Constraints").

A built biped's
bodies are joined the same way (`h1_objects::ragdoll`,
`convert::biped_ragdoll`): each body to the body of its nearest ancestor
node, knees and elbows as limited hinges, every other joint (hips,
shoulders, head, spine, feet, hands) a ragdoll joint, frames from Halo 1's
rest pose (child's frame on its origin, the parent's the same frame carried
by the child's rest transform, as retail's), limits our own inside retail's
range, one edge per constraint with friction 0.25. A skeleton that does not
map (under three bodies, more than one body with no ancestor body, or no hip
and knee by name) keeps unjoined bodies and the report says so. A biped
with no Halo 1 collision (a10 pilot, d40 cinematic Johnson) gets none, as
retail's cinematic characters (miranda, regret_holo).

### Words, flags and fields

| Field | Evidence |
|---|---|
| `unit +0xcc` `camera_field_of_view` (`f32`, radians) | V: 70 degrees on every Halo 2 biped and turret with a Halo 1 counterpart, equal to Halo 1's `unit +0x1a0` on five pairs (cyborg and masterchief, marine_armored and marine, elite, grunt, jackal). Name D; no reader found |

**Words.** `rebuild::BIPED_WORDS` carries turning, landing time, camera
height, slope, flying and aim assist (`autoaim_width`, `bipd +0x458`) from
Halo 1 as they are. Halo 2's gravity stays, so Halo 1's jump apex and fall
heights are kept by scaling speeds with `rebuild::gravity_speed_factor`
(sqrt(1 / `GRAVITY_RATIO`), 1.14): `jump_velocity` (`BIPED_RATES`, per tick
times 30 times the factor; the cyborg's 0.07 becomes 2.394 world units per
second, apex 0.687) and the three landing velocities (`BIPED_LANDING`, Halo
1's value times the factor, no tick factor). Pairs agree within 1 % on the
five pairs above; the crewman's distinct cutoff and falloff angles on a30
and 05a_deltaapproach tell the slope fields apart, and the c20 monitor and
its 04b counterpart agree on the three flying accelerations after
conversion to seconds. Words that hold angles in radians and small ratios
of unestablished meaning stay unknown spans carried raw.

**Flags.** Halo 1's `bipd +0x2f4` is carried by name
(`BIPED_FLAG_BITS`, `BIPED_PHYSICS_BITS`): turns without animating (bit 0),
passes through other bipeds (5) and immune to falling damage (7) set the
Halo 2 `flags` bits of those names; physics centred at the origin (3),
spherical (4) and climbs any surface (6) set bits 0, 1 and 3 of the
character physics word (`bipd +0x264`), beside the player bit and the
flying pair already there. A converted sentinel keeps the retail aggressor
pair (`flags` `0xe00`, physics `0x13`) over these. Other Halo 1 bits have no
Halo 2 counterpart and set nothing.

**Words with no Halo 1 source** are never left at the definition's zero.
`death_hard_landing_velocity` is Halo 1's `+0x3e8`, in `BIPED_WORDS`. The
pelvis, head and physics control node indices are the converted model's
`bip01 pelvis` and `bip01 head` nodes (`BIPED_NODES`), -1 without them.
`BIPED_DECLARED` gives the rest a value and reason: global material names
null and indices -1 (Halo 1 names a material per collision region),
headshot scale 1, stun duration 0 (Halo 1 bipeds are not stunned), no
contact points, zero acceleration range and gaze limits (a player's look
follows the controller). Chosen, not read from a Halo 2 biped.

### Biped proof

- `biped_words_match_halo_2s_counterparts`: camera and words, Halo 1
  against Halo 2, on the five pairs.
- `jump_reaches_halo1s_apex_under_halo2_gravity`,
  `landing_thresholds_keep_halo1s_fall_heights` (lib), and
  `the_converted_cyborgs_physics_against_the_chiefs`: jump apex and fall
  heights under Halo 2's gravity equal Halo 1's.
- `converted_bipeds_have_autoaim_width`: cyborg, elite and grunt hold Halo
  1's non-zero aim assist width.
- `biped_shapes_follow_the_collision_size`: the shape rule on the retail
  bipeds with shapes, and `BIPED_BODY` on their 80 rigid bodies.
- `bipeds_rebuilt_from_the_source_unit`: every Halo 1 biped on the ten
  levels rebuilds; reads back, writes the same, pins nothing, holds no
  template bytes; type, bounding radius, model chain, camera, words, size
  and shapes are Halo 1's, camera tracks match, every reference resolves, a
  physics model is built wherever Halo 1 has collision, and the player's HUD
  interfaces are the converted unit HUD.

