# Rebuilt Halo 1 objects: vehicles and bipeds

Vehicles and bipeds from definitions, split from [rebuild.md](rebuild.md).
Evidence labels: **E** engine code, **V** checked on the disc, **D** a choice.

| Section |
|---|
| [Every vehicle from definitions (`h1objects::rebuild::vehicle`)](#every-vehicle-from-definitions-h1objectsrebuildvehicle) |
| [Bipeds from definitions (`h1objects::rebuild::biped`)](#bipeds-from-definitions-h1objectsrebuildbiped) |
| [What's left](#whats-left) |

## Every vehicle from definitions (`h1objects::rebuild::vehicle`)

`rebuild::vehicle` writes every Halo 1 vehicle from the `vehi` definition;
`convert::TEMPLATES` has no `vehi` row.

| From Halo 1 | Rule |
|---|---|
| Header, physics | object header (type, bounds, model chain, predicted resources); physics model from Halo 1's collision ([rebuild.md](rebuild.md#physics-models-from-halo-1-h1objectsphysics-rebuildphysics_model)); camera field of view |
| Type, flags | vehicle type (Halo 1 `vehi +0x2f4`, `u16`); flags' low half (Halo 1 `+0x2f0`) |
| Drive | seats, unit weapons, powered mass points, speeds and accelerations (cache values per tick times 30 and 900 into seconds, `rebuild::vehicle_with_tuning`), ground contact, gravity and slope words of Halo 1's `phys` |
| References | unit weapons are the converted Halo 1 weapons; attachments and creation effect are Halo 1's ([objects.md](objects.md#object-attachments)); HUD (`unhi`) and damage stay null (no converted Halo 1 tag) |

### Seats

One per Halo 1 seat (`rebuild::seat_names`). The label is the rider's
animation mode, Halo 1's label as the converted biped graphs name it
(`h1_assets::models::names::mode_name`: `W-driver` is `warthog_d`,
`GT-gunner` `guntower_d`, an unlisted label lower case with `-` as `_`).
The marker (`+8`), entry marker (`+0xc`, `<marker> enter` when the model has
one) and camera marker (`+0x60`) are the converted `mode`'s marker names
(Halo 1's, spaces included). Scripts keep Halo 1's text:
`h1campaign::scripts::seats` matches a label equal to the text's mode.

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
It is not a grenade switch: the converted ghost driver throwing grenades is
unexplained.

### Friction and hover points (`+0x2f0`, `+0x2e8`)

Halo 1's counterparts are the `phys` mass points with a powered mass point:
the warthog's four tires, the ghost's hull and two wings, matching the
Halo 2 warthog's four friction points and ghost's three hover points. Each
becomes a marker of the converted model (`Converter::powered_points`, added
before the `mode` converts; the asset stage adds the same markers to the
stored `mode`, [asset-store.md](../asset-store.md#assets-into-the-store)),
named as the mass point (`tire_front_left`), at its position in its node's
space. V: Halo 1's mass point positions are in object space.

| Rule | Detail |
|---|---|
| Node | every point rides the root node (0) at its Halo 1 position. A wheel's or tread's own node turns and rises with the spin and suspension animations, and a hover point on a node other than 0 gives no lift: the engine's lift reads the marker's node ([notes](../notes/rebuild.md), "Hover points on another node"). V: every friction and hover marker on coagulation, beavercreek and 05a_deltaapproach is on node 0 (`every_powered_point_rides_the_root_node`) |
| Region | a gripping point's is the root node's collision region, any other's its own node's. One marker instance per permutation of the model's first region (D) |
| Rotation | none. V: the retail warthog's tire markers are on node 0, 0.23 below it (wheel centres, 0.19 above the origin, where Halo 1's tire points are), facing out along their axles; the scorpion's tread markers are on node 0, unrotated. The axle rotation is not taken: one rule would give the scorpion's gripping treads it too, and no run has shown it helping |
| Halo 2 point | names the marker (`+0`) and the collision region of the collision node named as the model node (friction `+0x44`, hover `+0x34`: the warthog's `tire`; the ghost's collision has one region, `__unnamed`). Friction material (`+0x3c`) stays null |
| Steering | friction flags `+4` bit 2 (V: retail warthog front pair `0x26`, back pair `0x32`): Halo 1's first powered group steers, the second takes bit 3 on a jeep |
| Order | points are written in Halo 1's mass-point order, and the phantom's spheres (the physics element's first multisphere, count at `+0x6c`, centres from `+0x70`, `0x10` each) in the same order (`write_vehicle_phantom`). E: friction point `i`'s suspension compression comes from phantom sphere `i` (loop at `0x2067dd`; `0x207ab0` writes the radius less the sphere's ground distance, clamped to the radius), so they pair by index |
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
traced, [notes](../notes/rebuild.md), "Vehicle runs on converted Blood
Gulch").

Tires whole in the body would sink into the ground at spawn and
depenetration would throw the warthog about (same note). Proof
(`tests/vehicle_rebuild_disc.rs`): `wheels_and_treads_are_solid_above_the_hull`
and `held_wheels_keep_what_is_above_the_floor`.

### Control, gears, contacts

| Item | Rule |
|---|---|
| Control (`+0x1f2`, the 16 bits after `vehicle_type`, `rebuild::VEHI_CONTROL`) | H2 selects the differential controller for mode 2 at `0xef747`. V: the field is 2 on the scorpion (the only type 0, tank) and its two cannon turrets (type 6), 0 on every other vehicle (warthog 1; pelican, phantom, gravity throne, sentinel enforcer 3; ghost, wraith, spectre, creep 4; banshee 5; the other 23 turrets 6). So type 0 takes 2, every other type 0 (`control_follows_vehicle_type`). A scorpion written with 0 creeps at 0.05 units a second with the stick held forward and drives at 2.5 with 2 ([notes](../notes/rebuild.md), "Control field") |
| Engine gears (`+0x268`, stride `0x44`) | two inline six-float torque curves. The XBE interpolates them at `0xf15d0`, blends at `0xf1540`, reads the speed ratio at `0xf152c` and selects the next gear at `0xf18aa`. A converted vehicle holds its Halo 2 counterpart's gears ([role-audit.md](role-audit.md)) |
| Contact points | friction and hover points in H1 mass-point order, each with the counterpart point's tuning ([Drive counterparts](role-audit.md#native-engine-fields)). H2 reads up to sixteen friction contacts (`0x20678d`); each inline phantom shape holds eight spheres; the loader initializes active shapes at `0x205550` |

### Camera tracks (seat `+0x74`, `rebuild::SEAT_CAMERA_TRACKS`)

Each seat's first Halo 1 camera track (seat `+0xd0`, `0x1c` each; the
warthog driver's loose one) converts to a `trak` with the same control
points (`rebuild::camera_track`; `tags/src/defs/trak.txt`). The layouts
match: Halo 2's `globals\default_unit_camera_track` holds Halo 1's default
unit track's nine points value for value (`tests/vehicle_camera_disc.rs`).

Each point's orientation is written conjugated (`h1_assets::models::h1::h2_rotation`):
Halo 1 stores rotations as the conjugate of Halo 2's.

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
| `vehi +0x1ec` `vehicle_flags` (`u32`) | E: [objects.md](objects.md) (vehicle code tests bits here, `0x000efb8c`). V: the low half equals Halo 1's `vehi +0x2f0` on five of eight pairs (warthog, scorpion, wraith, banshee, Covenant gun turret); the ghost differs in bit 8, the pelican and dropship in bits Halo 2's fliers add |
| `unit +0x1c0` `weapons` (`weapon`, `tagref weap`) | V: every element of every vehicle on 05a and Coagulation that has one names a `weap` |
| Halo 1 `vehi +0x2f4` vehicle type | V: equal to Halo 2's `vehicle_type` on all eight pairs |

Halo 1's speeds carry as seconds-based values (speeds times 30,
accelerations times 900). On the eight pairs no Halo 1 word agrees with a
Halo 2 driving word on more than one pair: the warthog's Halo 1 `+0x2fc`,
`+0x300`, `+0x304` times 30, 900 and 900 are Halo 2's `+0x1f8`, `+0x1fc`,
`+0x200` exactly; every other vehicle was retuned for Havok.

### Proof

`crates/tools/h1objects/tests/vehicle_rebuild_disc.rs`, lib test
`rebuilt_vehicle_is_the_definition_with_seats_and_the_turret_role`:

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

Only a game run shows: driving, hovering, flying, standing on the Halo 1
collision hull, boarding (seat labels as modes, entry markers) and rider
poses. If driving fails, suspect the marker instances' region and
permutation bytes and the friction material.

## Bipeds from definitions (`h1objects::rebuild::biped`)

`rebuild::biped` (`Converter::biped_rebuilt`) writes every Halo 1 biped from
the `bipd` definition, no Halo 2 template read.

| Source | Fields |
|---|---|
| Halo 1 | object type (0), bounding sphere, model chain (`hlmt` from the definition, as scenery), predicted resources (render model, then bitmaps), change colours, camera field of view, unit and biped words (`UNIT_WORDS`, `BIPED_WORDS` as they are, `BIPED_RATES` per tick to per second), camera tracks, weapons, integrated light, melee damage, blood effect, attachments, functions, collision size and the character shapes sized to it, a physics model built from the collision. Unit marker names (`UNIT_MARKERS`) when the converted model has them. Fields with no Halo 1 source keep the definition default |
| Counterpart (`rebuild::COUNTERPARTS`, `Converter::biped_counterpart`: the nearest Halo 2 biped in the base: masterchief, elite, grunt, jackal, bugger, hunter, marine, crewman; read via `Base::record`) | the model's shield shader (`shad_ref_94`); the damage block's native overshield shaders and damage sections (`tagref_e8`, `tagref_f0`, `block_bc`; the player takes no damage sections); the player's HUD interfaces for the switchable Halo 2 view. Halo 2 engine dependencies with no Halo 1 source, recorded by `Tree::note_roles` and audited in [role-audit.md](role-audit.md) |
| Player (`health_hud::is_player_biped`) | the converted Halo 1 unit HUD for every interface the counterpart has, the counterpart's as the paired Halo 2 view ([health.md](../../../extensions/h1-runtime/health.md)) |
| Not carried | `unhi` HUDs and `actv` (no converter). Halo 2's `bipd` holds no seats (`+0x1c8`) and null `char` references (`+0x300`, `+0x308`) on every base biped: an AI's character is the scenario's (h1ai) |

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
([collision.md](../../../formats/tags/collision.md), "Constraints").

A built biped's
bodies are joined the same way (`h1objects::ragdoll`,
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

Proof (`crates/tools/h1objects/tests/unit_rebuild_disc.rs`; lib tests
`biped_carries_each_source_word_and_leaves_unmapped_fields_at_default`,
`biped_flags_carry_halo1s_named_bits`,
`no_converted_biped_field_is_left_at_definition_zero`,
`rebuilt_biped_uses_source_shapes_tracks_weapons_and_hud`):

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

Suspects if a rebuilt biped misbehaves: the character shapes are Halo 1's
size (a marine's radius 0.18 where Halo 2's is 0.12), and a human takes the
marine's shield shader and damage sections.

## What's left

| Item | State | Where |
|---|---|---|
| Scorpion and Ghost draw partly depending on view angle | open, being fixed in the renderer | native render; vehicle `mode` and markers here |
| Ghost seat has no entry marker, so its entry is the vehicle origin with H2's 60 degree and 1.25 m limits (H1 boards from the side) | open | `rebuild::seat_flags`, `TURRET_SEAT_ROLE`; seat entry `+0xc`, limits `+0x98..+0xa4` |
| Large vehicle islands fall back with "LIFO block does not fit" | open, see [rebuild.md](rebuild.md#whats-left) | `crates/rewrites/sim-havok/src/island_solve.rs` |
| Seat bit 15 (open/close animation state) never set | not built; no Halo 1 source | `rebuild::SEAT_OPENS` |
| Camera tracks | built, not checked by eye | `rebuild::camera_track` |
| Engine loops and attachments scaled by Halo 2 functions the rebuilt vehicles lack | may play at a fixed level | [rebuild-effects.md](rebuild-effects.md) |
| Seat HUD, unit HUD, damage | null: no converted Halo 1 tag | `rebuild::vehicle` |
| Biped `unhi` HUDs, `actv` | not carried | `rebuild::biped` |
| Camera field of view name | D; no reader found | `unit +0xcc` |
