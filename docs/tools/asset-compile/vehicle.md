# Vehicle compiler

Status: Built. Driving and damage transitions require a game check.
Code: `crates/tools/asset-compile/src/lib.rs` (`install_with_damage`). Tests: `crates/tools/asset-compile/src/tests.rs`, `crates/tools/asset-compile/src/rig.rs` and `crates/tools/asset-compile/src/damage.rs`.
Switch: none.

| Input | Result |
|---|---|
| Vehicle document and built GLB | Render model `mode`, shot collision `coll`, solid hull `phmo` and model links `hlmt` |
| Drive, wheel, lift, balance and seat marks | Vehicle controller `vehi`, rig pivots, seat and entry markers, contact and lift phantoms |
| Vehicle of the same drive type | Controller defaults and references to its animation graph, cameras, effects, sounds and weapons |

## How it works

| Step | Code | Rule |
|---|---|---|
| Find donor | `donor::Donor::read`, `workspace::model::disc_donor` | Read a vehicle already in the level or take its closure from the local disc. The package keeps the vehicle address. |
| Fit model | `rig::prepare`, `content_kit::brought::install_rigged_variants` | Keep the donor rig's node slots. Fit authored pivots to the new mesh. Wheels are absent from the solid hull and keep shot collision. |
| Fit drive | `drive::write` | The wheel phantom's sphere order matches the friction rows. A hover vehicle casts through a box that encloses every lift ray. A whole-body flier keeps its donor's thrust. |
| Fit seats | `seats::write` | Each authored seat has its own marker and entry, and uses the label and camera of a compatible donor seat. The label must resolve to a mode with an animation in a playable rider graph. |
| Fit damage | `damage::write` | The model owns its regions and the render and shot permutations of each damage state. A part marked lost or omitted from a state has no visible or shootable faces there. |
| Attach files | `workspace::vehicle_files::resolve` | The package's sound and tag builders make the references for each authored file. |
| Check | `drive::check`, `seats::check` | Read the written blocks to check their links, markers, entries and flat-ground wheel support before keeping any tag. |

The ground plane is `z = 0` in the document's world units. The compiler
fits a positive load at every wheel, with a total of one and zero pitch and
roll moment about the centre of mass. It checks that the phantom's
compression fits the authored travel, that the hull clears the ground and
that every written axle marker puts its tyre within 2 cm of the plane.

## Interfaces

| Entry | Input and output |
|---|---|
| `asset.compile` | `{"asset":"fixture_vehicle"}` reads `assets/fixture_vehicle/asset.yaml` and its named GLB in the active package. It adds the resulting tags to the open level in one undo step. |
| `borrowed` | The source address for each borrowed slot. Tuning stored inline in the Halo 2 format comes from the donor's fields. Graphs, tracks, sound and effect tags stay references. |
| `refused` | The field or mark, the reason and the edit that can mend it. A refusal adds no vehicle tags. |
| Save | The bring patch points at one GLB containing the asset document, damage meshes, sounds and effects. The package builder runs the same compiler when it installs the patch. |

## Halo 1 movement

| Input to the drive maker | Source in the compiled tags |
|---|---|
| Vehicle type and wheel circumference | Vehicle definition |
| Wheel positions, radii, power and turning flags | Friction rows and render markers |
| Lift positions and radii | Anti-gravity rows and render markers |
| Mass and rigid bodies | New physics model |

The Halo 1 maker consumes these fields through the sandbox's
`vehicle.drive` facet. A sandbox drive subject comes from a `vehicle.*`
role's main, precision or `also` entry. The level's bring patch adds the
vehicle after the sandbox source runs, so a new package vehicle needs a
registration path that supplies its tag and a drive subject before the
maker runs. The sandbox also needs a Halo 1 drive donor of its type.

## Rules and limits

| Field | Rule |
|---|---|
| Seat moves | The donor supplies the seat flag defaults and label. Additional passengers can share a label when each has a different place and way in. |
| Wheel travel | The ground proof uses the loaded wheel and the static spring geometry. The borrowed animation graph owns its visual suspension curves. |
| Damage | An alternate mesh uses the original origin and part names. Each part uses its original rigid bone. The newest applicable state mesh stays until another succeeds it. The compound hull retains its original geometry. |
| Effects | Creation and plasma vent take an effect tag or your `.effe.yaml` description. Exhaust and headlamps can also take a light tag. Tyre dust takes a material effects tag. |
| Sounds | Engine idle takes a loop or your WAV or FLAC, which builds as a loop. The suspension and impact use a single sound. |
| Compiler limits | Horn, engine drive and skid sounds and hit and explosion effects have no compiled event. The compiler names the first unsupported binding. |

## Evidence

| Label | Evidence |
|---|---|
| Code | Vehicle contact data and limits are described in [Object update bodies and units](../../engine/sim-objects/object-update-bodies-units.md#the-vehicle-body-a-definition-needs). |
| Test | Invented wheel, track, hover and flight inputs cover read-back, failure rollback, seat duplication and contact checks. |
| Code | `reads_retail_drive_sources_when_the_disc_is_present` exercises donor records and rider animation modes when the local disc is available. |

## Not verified

Boarding and exiting, ride height after settling, slopes, steering and track
behaviour, powered lift, in-game cameras, firing, and damage transitions
require a running game. Studio preview and package reload need an editor run.
