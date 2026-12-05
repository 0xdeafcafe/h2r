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
| References | unit weapons are the converted Halo 1 weapons, whose barrels spend no rounds ([objects-build-weapons.md](objects-build-weapons.md#vehicle-weapons-built)); attachments and creation effect are Halo 1's ([objects.md](objects.md#object-attachments)); HUD (`unhi`) and damage stay null (no converted Halo 1 tag) |

### Seats

One per Halo 1 seat (`rebuild::seat_names`). The label is the rider's
animation mode, Halo 1's label as the converted biped graphs name it
(`h1_assets::models::names::mode_name`: `W-driver` is `warthog_d`,
`GT-gunner` `guntower_d`, an unlisted label lower case with `-` as `_`).
The marker (`+8`), entry marker (`+0xc`, `<marker> enter`) and camera
marker (`+0x60`) are the converted `mode`'s marker names (Halo 1's, spaces
included). Scripts keep Halo 1's text: `h1campaign::scripts::seats` matches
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

### Friction and hover points (`+0x2f0`, `+0x2e8`)

Halo 1's counterparts are the `phys` mass points with a powered mass point:
the warthog's four tires, the ghost's hull and two wings, matching the
Halo 2 warthog's four friction points and ghost's three hover points. Each
becomes a marker of the converted model (`Converter::powered_points`, added
before the `mode` converts; the asset stage adds the same markers to the
stored `mode`, [asset-store.md](../asset-store.md#assets-into-the-store)),
named as the mass point (`tire_front_left`), at its position in its node's
space. V: Halo 1's mass point positions are in object space.

Powered mass points become markers of the converted model (`Converter::powered_points`)
and friction or hover points. Every point rides node 0 at its Halo 1 position
with no rotation; a gripping point takes the root node's collision region.
Friction points are written in the engine's order (`rebuild::friction_order`):
left and right alternating, front to back, left first, and each takes the
counterpart point of its index's tuning.

| Engine (E) | Reads the order as | Halo 1's own order gave |
|---|---|---|
| wheel update `0xf1f80` (warthog) | each point's flags: bit 2 steers it, bit 3 counter-steers; the retail front pair holds bit 2 | the back tires (listed first) the steering pair's flags, the front ones the hand brake's |
| tread update `0xf1cd0` (scorpion) | index parity: even points one tread, odd the other; retail even points are left | two points of each side on each tread: no turn |

A wheeled vehicle's body holds its wheel
nodes above the hull's lowest point (`convert::held_wheels`), the converted
scorpion holds its treads and the converted warthog leaves its tires out, as
retail. Rules, retail measurements and the proof tests:
[reference](notes/2026-12-05-rebuild-vehicles-reference.md#friction-and-hover-points-0x2f0-0x2e8).

#### The physics element's phantom (`+0x2f8`)

The engine builds a vehicle's phantom only when the physics element's flags
(`+0x3c`) have bit 0, and a hover point lifts only through that phantom: its
ray is cast down from the point and clipped to the phantom's box (`+0x48`).

| Vehicle | Phantom the converter writes |
|---|---|
| Friction points | bits 0 and 1 (`0x3`, as the retail warthog and scorpion); one sphere per point in Halo 1's order, the box around them (`write_vehicle_phantom`) |
| Hover points | the counterpart's flags with bit 0; no spheres; the box holds every point's cube of half side its longest ray, `(1 + bank_lift) * (height + radius)` (`rebuild::hover_reach`, `write_hover_phantom`), so the ray stays inside however the vehicle leans |
| Neither (a flier, a turret) | none: flags 0, shape indices -1 (`TURRET_PHYSICS_ROLE`) |

Engine addresses and retail boxes:
[reference](notes/2026-12-05-rebuild-vehicles-reference.md#the-physics-elements-phantom-0x2f8).

### Control, gears, contacts

Control mode 2 selects Halo 2's differential controller; engine gears are two
six-float torque curves; contact points come in Halo 1 mass-point order with
the counterpart point's tuning ([Drive counterparts](role-audit.md#native-engine-fields)).
Rows and addresses: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#control-gears-contacts).

### Powered seats (`unit +0x1b8`)

A vehicle takes its counterpart's powered seats (`rebuild::UNIT_POWERED_SEATS`,
copied by `copy_drive`). The unit update raises the driver's power (object
`+0x25c`) toward 1 over the seat's rise time while the vehicle has a
driver, and lowers it over the fall time when it has none.

```
powered seat ─▶ driver power +0x25c ─┬▶ hover thrust   (0xf3010)
                                     ├▶ hover lift     (point scale, 0x206559)
                                     └▶ banshee flight (0xf4800)
```

With no element the power stays 0: a hover vehicle neither lifts nor
thrusts, whoever drives it. Every retail counterpart holds one element.
Addresses: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#powered-seats-unit-0x1b8).

### Camera tracks (seat `+0x74`, `rebuild::SEAT_CAMERA_TRACKS`)

Each seat's first Halo 1 camera track (seat `+0xd0`, `0x1c` each; the
warthog driver's loose one) converts to a `trak` with the same control
points (`rebuild::camera_track`; `tags/src/defs/trak.txt`). The layouts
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

`crates/tools/h1objects/tests/vehicle_rebuild_disc.rs`, lib test
`rebuilt_vehicle_is_the_definition_with_seats_and_the_turret_role`:

Test names and what each checks: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#proof).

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

`rebuild::biped_shapes` writes Halo 1's size and builds the character shape
blocks (pills and probe spheres; a biped whose Halo 1 heights are zero takes
two spheres). The physics model is one rigid body per solid collision node,
joined as a ragdoll (`h1objects::ragdoll`, `convert::biped_ragdoll`): knees and
elbows as limited hinges, every other joint a ragdoll joint. Fields,
addresses and joint rules: [reference](notes/2026-12-05-rebuild-vehicles-reference.md#character-shapes-and-physics-model).

`rebuild::BIPED_WORDS` carries turning, landing time, camera height, slope,
flying and aim assist from Halo 1; jump and landing speeds are scaled by
`rebuild::gravity_speed_factor` (1.14) so Halo 1's apex and fall heights hold
under Halo 2's gravity. Flags carry by name (`BIPED_FLAG_BITS`,
`BIPED_PHYSICS_BITS`), and a field with no Halo 1 source is never left at the
definition's zero (`BIPED_DECLARED`, `BIPED_NODES`). Rules and figures:
[reference](notes/2026-12-05-rebuild-vehicles-reference.md#words-flags-and-fields).

Proof (`crates/tools/h1objects/tests/unit_rebuild_disc.rs`; lib tests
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
| Large vehicle islands fall back with "LIFO block does not fit" | open, see [rebuild.md](rebuild.md#whats-left) | `crates/rewrites/sim-havok/src/island_solve.rs` |
| Seat bit 15 (open/close animation state) never set | not built; no Halo 1 source | `rebuild::SEAT_OPENS` |
| Camera tracks | built, not checked by eye | `rebuild::camera_track` |
| Ghost hovering and driving on the hover phantom and the driver's power | built, not yet seen in a game run (re-import, then board and drive) | `rebuild::write_hover_phantom`, `rebuild::UNIT_POWERED_SEATS` |
| Halo 1's own powered seats | not read; the counterpart's are written | `rebuild::copy_drive` |
| A seated player's look turning (and so look-to-steer) in a game run | built (`seat_rate_bounds`), not yet seen in a game run (re-import, then board the warthog, scorpion and ghost and turn with the right stick) | `rebuild::seat_rate_bounds` |
| Seat rider sway and listener: `turnover_time`, `acceleration_range`, `seat_action_acceleration_scale`, `listener_blend` | 0 on every rebuilt seat; the retail warthog driver holds 0.65, (0.05, 0.05, 0.0357), 1.0, 0.6. They feed the rider's acceleration pose (`0x000d1080`), not the look | `rebuild::vehicle` |
| Warthog and scorpion steering in a game run | built (`friction_order`), not yet seen in a game run (re-import, then drive and turn both) | `rebuild::friction_order` |
| `vehicle_flags` high half | Halo 1's low half only: the retail warthog adds bits 17 and 20, the scorpion 19 and 20. Bit 17 lets the hand-brake state (`+0x348` bit 5, `0xef4f0`) set, which the friction points' hand-brake bit (bit 4) needs (`0x205be0`) | `rebuild::vehicle` |
| AI riders' grenade throw | the marine, elite and grunt graphs still bind `throw_grenade` in their seat modes; the player's cyborg does not | `h1_assets::models::jmad` |
| The ghost's `specific_type` (`+0x218`) and `vehicle_flags` bit 20 | the converted ghost holds 0 and Halo 1's low half; the retail ghost holds 1 and bit 20. `0xf1320` gates a type 4 with `specific_type` 1 when the object's `+0x10a` bit 2 is set; bit 20 is read at `0x115676` | `rebuild::vehicle` |
| Converted hover box against retail's | a rule (D) where retail's boxes are hand-set; the converted ghost's box is not measured against the retail ghost's | `rebuild::hover_reach` |
| Engine loops and attachments scaled by Halo 2 functions the rebuilt vehicles lack | may play at a fixed level | [rebuild-effects.md](rebuild-effects.md) |
| Seat HUD, unit HUD, damage | null: no converted Halo 1 tag. A seat that holds the vehicle's weapon draws that weapon's seated HUD ([vehicle weapons](objects-build-weapons.md#vehicle-weapons-built)) | `rebuild::vehicle` |
| Biped `unhi` HUDs, `actv` | not carried | `rebuild::biped` |
| Camera field of view name | D; no reader found | `unit +0xcc` |
