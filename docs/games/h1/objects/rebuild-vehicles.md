# Rebuilt Halo 1 objects: vehicles and bipeds

Vehicles and bipeds from definitions, split from [rebuild.md](rebuild.md).
Evidence labels: **E** engine code, **V** checked on the disc, **D** a choice.

| Section |
|---|
| [Every vehicle from definitions (`h1_objects::rebuild::vehicle`)](#every-vehicle-from-definitions-h1_objectsrebuildvehicle) |
| [Bipeds from definitions (`h1_objects::rebuild::biped`)](#bipeds-from-definitions-h1_objectsrebuildbiped) |
| [What's left](#whats-left) |

## Every vehicle from definitions (`h1_objects::rebuild::vehicle`)

`rebuild::vehicle` writes every Halo 1 vehicle from the `vehi` definition;
`convert::TEMPLATES` has no `vehi` row.

| From Halo 1 | Rule |
|---|---|
| Header, physics | object header (type, bounds, model chain, predicted resources); physics model from Halo 1's collision ([rebuild.md](rebuild.md#physics-models-from-halo-1-h1_objectsphysics-rebuildphysics_model)); camera field of view |
| Type, flags | vehicle type (Halo 1 `vehi +0x2f4`, `u16`); flags' low half (Halo 1 `+0x2f0`) |
| Movement | none in the `vehi`: Halo 1's step moves it from its `h1mv` entry ([physics.md](../physics.md)); under another game's gameplay the level build refits a Halo 2 drive and body into it, and Halo 2's update drives it; see "Movement" below |
| Model damage info | one element: maximum body vitality 1e9, flag "cannot die from damage" (`rebuild::model_undamaged`, **E** `0xb81e1`..`0xb8227`: no damage info or a vitality of 0 gives the object a health fraction of 0.0, and **E** AI behaviour `0x1bc2a0` at `0x1bc3c9` makes the riders of a vehicle with no driver and no actor, under 0.1, leave it by unit action `0x1d`). Halo 1's own vitality is not ported |
| Seats, weapons | seats (prompts from the counterpart's, `rebuild::vehicle_with_counterpart`), unit weapons |
| References | unit weapons are the converted Halo 1 weapons, whose barrels spend no rounds ([objects-build-weapons.md](objects-build-weapons.md#vehicle-weapons-built)); attachments and creation effect are Halo 1's ([objects.md](objects.md#object-attachments)); HUD (`unhi`) and damage stay null (no converted Halo 1 tag) |

### Seats

One per Halo 1 seat (`rebuild::seat_names`). The label is the rider's
animation mode, Halo 1's label as the converted biped graphs name it
(`h1_assets::models::names::mode_name`: `W-driver` is `warthog_d`,
`GT-gunner` `guntower_d`, an unlisted label lower case with `-` as `_`).
The marker (`+8`), entry marker (`+0xc`, `<marker> enter`) and camera
marker (`+0x60`) are the converted `mode`'s marker names (Halo 1's, spaces
included). Scripts keep Halo 1's text: `h1_campaign::scripts::seats` matches
a label equal to the text's mode.

#### Boarding (`+0xc`, `+0x98..+0xa4`)

Halo 1 boards a seat when the rider's centre is under 1.0 from either of
two points: the seat marker, or where the rider's root sits at the first
frame of its `<label>` `enter` animation, placed on that marker. It checks
no aim and no marker facing. A Halo 2 seat checks one entry point, so the
rebuilt seat checks the second, the one outside the hull:

| Field | Rebuilt seat |
|---|---|
| entry marker `+0xc` | the model's `<marker> enter`; a model without one gets it (`rebuild::entry_markers`): the seat marker's instances moved by the player graph's (`characters\cyborg\cyborg`) `enter` root (`rebuild::enter_root`), one instance for every region (-1) where they differ only by region and permutation |
| reach `+0x98` | 1.0 (`rebuild::H1_ENTRY_RADIUS`) |
| facing `+0x9c`, look `+0xa0` | pi: no test |
| relative speed `+0xa4` | the counterpart seat's, or the retail turret seat's (`SEAT_ENTRY_FIELDS`, `TURRET_SEAT_ROLE`) |

Both the asset stage and the object converter add the markers
(`convert::vehicle_model_markers`, `Converter::entry_markers`).

Every vehicle seat of Blood Gulch and the a10, a50, b30, c10, c20, d20 and
d40 levels:

| Vehicle (Halo 1) | Seat | Entry marker |
|---|---|---|
| ghost, ghost_mp | `G-driver` | added: 0.32 to the right of `driver` |
| c gun turret | `GT-gunner` | added from `gunner` |
| pelican (all three) | `P-riderLF`, `P-riderRF` | added |
| warthog | driver, passenger, gunner | the model's `driver enter`, `passenger enter`, `gunner enter` |
| scorpion (all three) | driver, four passengers | the model's |
| banshee (all three) | `B-driver` | the model's `driver enter` |
| wraith, lifepod, pelican | driver | the model's |
| ghost | `G-driver elite` | none: the player has no such mode, so Halo 1 seats no player there |
| pelican, dropship, a10 chairs and cryotube | the other seats | none, for the same reason, or no seat marker on the model |

The Halo 1 seat-entry code and the numbers:
[reference](notes/2026-12-05-rebuild-vehicles-reference.md#boarding).

A seat's flags are Halo 1's bits 0..10 (`rebuild::seat_flags`) and nothing
else: no boarding bit and no bit 15 to 18. A marker the model lacks is written
empty, which is the object's origin. Only Halo 1's gunner bit makes a gunner,
and bit 15 (the open and close animation state) is never set, because Halo 1
has no such state. The engine's enter-seat checks, who fires, bit 15 and the
tests: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#seats).

Halo 1's warthog seats (V: PC `mp_warthog`): driver `0x14` (driver, third
person camera), passenger `0x60`, gunner `0x198` (gunner, third person camera,
first person camera slaved to the gun). Only the gunner seat fires the
vehicle's gun; the driver's seat holds neither bit 3 nor bit 18. The chase
camera follows from bit 4: Halo 2 installs its following camera for a rider
whose seat holds it (E: `classify_seat`, `0x00155810`), and takes the focus
from the vehicle's centre for a driver seat (bits 2 and 4). A converted seat
that leaves Halo 1 data to a default says so once in the conversion report
(`rebuild::seat_gaps`): a marker the model lacks, a third-person seat with no
camera track of its own, and weapons no gunner seat fires.

#### Look rates (`+0x44..+0x5c`)

A seated player's look turns at the seat's rate, not the player's, when
the seat names one. Halo 1 and Halo 2 read it differently:

| Game | Rule (E) |
|---|---|
| Halo 1 (`0x000f99bc`) | seat yaw rate `+0x7c`, pitch rate `+0x80`, degrees a second; above zero replaces the player's rate, zero keeps it |
| Halo 2 (`0x00185d77`..`0x00185e75`) | `t = clamp((speed - lo) / (hi - lo), 0, 1)` (0 when `hi - lo` is not above zero), raised to `+0x5c` unless 0; a pair `(a, b)` with either end above zero turns at `a + (b - a) * t` degrees a second, else the player's rate |

The rebuilt seat holds speed range 0 to 0 and exponent 0, so `t` is 0,
and each pair is Halo 1's rate at both ends (`rebuild::seat_rate_bounds`):
Halo 1's rate at any speed, or the player's where Halo 1's is zero.

| Seat (Blood Gulch) | Halo 1 yaw, pitch | Written yaw pair, pitch pair |
|---|---|---|
| warthog driver | 60, 30 | (60, 60), (30, 30) |
| warthog gunner | 60, 0 | (60, 60), (0, 0) |
| scorpion driver | 50, 0 | (50, 50), (0, 0) |
| ghost driver | 80, 0 | (80, 80), (0, 0) |
| passengers | 0, 0 | (0, 0), (0, 0) |

Retail's driver seats against these, every other seat field, and the
proof: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#look-rates).

### Movement

A converted vehicle moves by Halo 1's step, from the `h1mv` entry its mark
names (`Converter::movement_entry`); a vehicle the step cannot run fails to
convert (`Converter::unit`). So the stored `vehi` holds no drive of its
own; under Halo 2's or Halo 3's gameplay the level build refits one into
the image's copy ([cross-game-data.md](../../../dev/cross-game-data.md#vehicledrive)).
The stored `vehi`:

| Field | Written |
|---|---|
| Maximum forward and reverse speed, wheel circumference | Halo 1's (`+0x2f8`, `+0x2fc` times 30, `+0x310`; `rebuild::VEHI_POSE_WORDS`): the divisors Halo 2's vehicle pose weighs the step's pose words by ([physics.md](../physics.md#outputs-to-animation-and-effects)); they drive nothing |
| Accelerations, steering, engine, ground and gravity words | the definition's defaults |
| Friction points (`+0x2f0`), hover points (`+0x2e8`), powered seats (`unit +0x1b8`), control | none |
| Physics elements (`+0x2f8`) | one, the turret's role (`TURRET_PHYSICS_ROLE`): flags 0, no phantom box or spheres |
| Gears | two coasting gears for a wheeled or tread vehicle (types 0 and 1): Halo 2's update reads gear 0 or 1 (`0xef40d`, `0xf152c`) when the type control is a named gap ([physics.md](../physics.md#whats-left)) |
| Flight words | a scripted flier's 11 (`rebuild::scripted_flight`), so recorded controls play through Halo 2's flying update until the flying slice |

Halo 1's powered mass points become markers of the converted model on node 0
at their Halo 1 positions (`convert::powered_markers`, added before the
`mode` converts; the asset stage adds the same markers to the stored `mode`,
[asset-store.md](../asset-store.md#assets-into-the-store)). V: Halo 1's mass
point positions are in object space. The converted graph's suspension names
them (`GraphOptions::mass_point_markers`). The Havok body holds every
collision node, its wheel and tread nodes (`convert::wheel_nodes`) cut at
the hull's lowest point (`convert::held_wheels`): object contacts are
Havok's, and on Halo 2's update its friction points' springs hold the
hull clear of the ground.

The counterpart (`rebuild::SEAT_COUNTERPARTS`, `seat_counterpart`) gives the
seats' prompts, HUD, AI role, built-in gunner and entry speed, and nothing
else.

### Camera tracks (seat `+0x74`, `rebuild::SEAT_CAMERA_TRACKS`)

Each seat's first Halo 1 camera track (seat `+0xd0`, `0x1c` each; the
warthog driver's loose one) converts to a `trak` with the same control
points (`rebuild::camera_track`; `tag-defs-data/defs/trak.txt`). The layouts
match: Halo 2's `globals\default_unit_camera_track` holds Halo 1's default
unit track's nine points value for value (`tests/vehicle_camera_disc.rs`).

Each point's orientation is written conjugated (`h1_assets::models::h1::h2_rotation`):
Halo 1 stores rotations as the conjugate of Halo 2's.

Halo 2's following camera bisects the track assuming elevation rises along
it; Halo 1's tracks fall, so unconjugated they would end on the first point
whatever the pitch (`retail_tracks_rise_halo_1s_fall`). A seat Halo 1 gives no
track takes the unit's, else Halo 1's default unit track. Not checked by eye in
a game run. Evidence: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#camera-tracks-seat-0x74-rebuildseat_camera_tracks).

### Named fields

`vehi +0x1ec` flags, `unit +0x1c0` weapons and the vehicle type are named from
retail pairs; speeds carry times 30 and accelerations times 900, and only the
warthog's three driving words agree with Halo 2's exactly. Evidence:
[reference](notes/2026-12-05-rebuild-vehicles-reference.md#named-fields).

### Proof

`crates/games/h1-objects/tests/vehicle_rebuild_disc.rs`, lib test
`rebuilt_vehicle_is_the_definition_with_seats_and_the_turret_role`:

Test names and what each checks: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#proof).

Only a game run shows: standing on the Halo 1 collision hull, boarding
(seat labels as modes, entry markers) and rider poses. Driving is Halo 1's
step, or Halo 2's update on the refit body ([physics.md](../physics.md),
"Which objects").

## Bipeds from definitions (`h1_objects::rebuild::biped`)

`rebuild::biped` (`Converter::biped_rebuilt`) writes every Halo 1 biped from
the `bipd` definition, no Halo 2 template read.

| Source | Fields |
|---|---|
| Halo 1 | object type (0), bounding sphere, model chain (`hlmt` from the definition, as scenery), predicted resources (render model, then bitmaps), change colours, camera field of view, unit and biped words (`UNIT_WORDS`, `BIPED_WORDS` as they are, `BIPED_RATES` per tick to per second), camera tracks, weapons, integrated light, melee damage, blood effect, attachments, functions, collision size and the character shapes sized to it, a physics model built from the collision. Unit marker names (`UNIT_MARKERS`) when the converted model has them. Fields with no Halo 1 source keep the definition default |
| Counterpart (`rebuild::COUNTERPARTS`, `Converter::biped_counterpart`: the nearest Halo 2 biped in the base: masterchief, elite, grunt, jackal, bugger, hunter, marine, crewman; read via `Base::record`) | the model's camouflage shader (`active_camo_shader`); the damage block's native overshield shaders and damage sections (`tagref_e8`, `tagref_f0`, `block_bc`; the player takes no damage sections); the player's HUD interfaces for the switchable Halo 2 view. Halo 2 engine dependencies with no Halo 1 source, recorded by `Tree::note_roles` and audited in [role-audit.md](role-audit.md) |
| Player (`health_hud::is_player_biped`) | the converted Halo 1 unit HUD for every interface the counterpart has, the counterpart's as the paired Halo 2 view ([health.md](../../h1-runtime/health.md)) |
| Not carried | `unhi` HUDs and `actv` (no converter). Halo 2's `bipd` holds no seats (`+0x1c8`) and null `char` references (`+0x300`, `+0x308`) on every base biped: an AI's character is the scenario's (h1ai) |

`rebuild::biped_shapes` writes Halo 1's size and builds the character shape
blocks (pills and probe spheres; a biped whose Halo 1 heights are zero takes
two spheres). The physics model is one rigid body per solid collision node,
joined as a ragdoll (`h1_objects::ragdoll`, `convert::biped_ragdoll`): knees and
elbows as limited hinges, every other joint a ragdoll joint. Fields,
addresses and joint rules: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#character-shapes-and-physics-model).

`rebuild::BIPED_WORDS` carries turning, landing time, camera height, slope,
flying and aim assist from Halo 1; jump and landing speeds are Halo 1's,
the jump per tick times 30, and Halo 1's gravity is applied at run time
([physics.md](../physics.md#gravity)). Flags carry by name (`BIPED_FLAG_BITS`,
`BIPED_PHYSICS_BITS`), and a field with no Halo 1 source is never left at the
definition's zero (`BIPED_DECLARED`, `BIPED_NODES`). Rules and figures:
[reference](notes/2026-12-05-rebuild-vehicles-reference.md#words-flags-and-fields).

Proof (`crates/games/h1-objects/tests/unit_rebuild_disc.rs`; lib tests
`biped_carries_each_source_word_and_leaves_unmapped_fields_at_default`,
`biped_flags_carry_halo1s_named_bits`,
`no_converted_biped_field_is_left_at_definition_zero`,
`rebuilt_biped_uses_source_shapes_tracks_weapons_and_hud`):

Test names and what each checks: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#biped-proof).

Suspects if a rebuilt biped misbehaves: the character shapes are Halo 1's
size (a marine's radius 0.18 where Halo 2's is 0.12), and a human takes the
marine's shield shader and damage sections.

## What's left

| Item | State | Where |
|---|---|---|
| Scorpion and Ghost draw partly depending on view angle | open, being fixed in the renderer | native render; vehicle `mode` and markers here |
| Large vehicle islands fall back with "LIFO block does not fit" | open, see [rebuild.md](rebuild.md#whats-left) | `crates/engine/sim-havok/src/island_solve.rs` |
| Seat bit 15 (open/close animation state) never set | not built; no Halo 1 source | `rebuild::SEAT_OPENS` |
| Camera tracks | built, not checked by eye | `rebuild::camera_track` |
| A seated player's look turning (and so look-to-steer) in a game run | built (`seat_rate_bounds`), not yet seen in a game run (re-import, then board the warthog, scorpion and ghost and turn with the right stick) | `rebuild::seat_rate_bounds` |
| Seat rider sway and listener: `turnover_time`, `acceleration_range`, `seat_action_acceleration_scale`, `listener_blend` | 0 on every rebuilt seat; the retail warthog driver holds 0.65, (0.05, 0.05, 0.0357), 1.0, 0.6. They feed the rider's acceleration pose (`0x000d1080`), not the look | `rebuild::vehicle` |
| AI riders' grenade throw | the marine, elite and grunt graphs still bind `throw_grenade` in their seat modes; the player's cyborg does not | `h1_assets::models::jmad` |
| The ghost's `specific_type` (`+0x218`) and `vehicle_flags` bit 20 | the converted ghost holds 0 and Halo 1's low half; the retail ghost holds 1 and bit 20. `0xf1320` gates a type 4 with `specific_type` 1 when the object's `+0x10a` bit 2 is set; bit 20 is read at `0x115676` | `rebuild::vehicle` |
| Engine loops and attachments scaled by Halo 2 functions the rebuilt vehicles lack | may play at a fixed level | [rebuild-effects.md](rebuild-effects.md) |
| Seat HUD, unit HUD, damage | null: no converted Halo 1 tag. A seat that holds the vehicle's weapon draws that weapon's seated HUD ([vehicle weapons](objects-build-weapons.md#vehicle-weapons-built)) | `rebuild::vehicle` |
| Biped `unhi` HUDs, `actv` | not carried | `rebuild::biped` |
| Camera field of view name | D; no reader found | `unit +0xcc` |
