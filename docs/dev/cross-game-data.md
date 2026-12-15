# Cross-game data: facets, filled once, resolved by role

Status: Slices 0 and 1 built (the catalogue, the home table, `h2 sandbox explain`, the ladder for `unit.hud`, `weapon.hud`, `vehicle.prompts` and `vehicle.drive` for every vehicle type, both ways); slices 2 to 7 are design. "Today's patches" lists the code the later slices replace.
Code: `crates/tools/workspace/src/{facets.rs,facets.yaml}` (catalogue, ladder, report), `sandbox_source.rs` (the writers, `SandboxSource::fill`), `sandbox_source/vehicle_drive.rs` and `vehicle_drive/{wheeled,tread,lift}.rs` (`vehicle.drive`), `crates/formats/tags/src/facets.rs` (the drive readers and makers a game registers), `crates/games/h1-sim/src/drive_facets.rs` (Halo 1's), `crates/games/h1-contract/src/physics/entry.rs` (`from_halo2_points`), `level_sandbox.rs` (`ImageEntry::homes`), `crates/apps/h2-tools/src/sandbox_cmd.rs` (`h2 sandbox explain`). Later slices replace parts of `crates/tools/workspace/src/{sandbox,sandbox_source,sandbox_globals,sandbox_health}.rs`, `crates/engine/sim-objects/src/{movement,steps}.rs` and `crates/extensions/game-core/src/{hud,hud_swap}.rs`.
Tests: `crates/tools/workspace/src/{facets_tests,sandbox_unit_hud_tests,sandbox_weapon_hud_tests,sandbox_vehicle_drive_tests,sandbox_tests,level_sandbox_tests}.rs`, `crates/games/h1-sim/src/drive_facets_tests.rs`, `crates/games/h1-contract/src/physics/tests.rs`.
Switch: none.

Any game's bipeds, weapons, vehicles, HUDs and globals join any sandbox mix
through one shared description, the **facet**. A converter fills each
object's facets once. The level build finds what a mix leaves missing and
fills it from the other games' data by role.

The match's model runs each
game's own step through the seams of [multi-game.md](multi-game.md). The
rule that must hold: no code, in any crate, names two games.

```
 game A's tags ─► A's converter ─┐                      ┌─► model A's steps
 game B's tags ─► B's converter ─┼─► facets ─► resolve ─┼─► model B's steps
 game C's tags ─► C's converter ─┘   (store)   (build)  └─► Halo 2's update
      N converters, each to one shape          1 resolver        N step sets
```

| | Today | With facets |
|---|---|---|
| A new game costs | a converter, steps, and a fix for each mix that breaks | a converter, steps, a sandbox file |
| A gap in a mix is found | by playing it | by the build, listed per object |
| A gap is closed | by a field and a branch for that pair of games | by the ladder below, the same for every pair |
| Engine knows games | `MovementModel::Halo3`, `TagFormat::Halo1`, `HudStyle::Halo3`, `h3_` fields | a model word a game registers |

## Terms

| Term | Meaning |
|---|---|
| Kind | what an object is: unit, weapon, vehicle, HUD, globals |
| Facet | one need of one kind, as a typed record: a unit's HUD, a weapon's triggers |
| Model | a game's way of running a facet, named by a word its crates register (`halo2` is the host's) |
| Home | the model an object's facet was tuned for: its source game |
| Role | the sandbox table's name for a slot (`weapon.rifle.automatic`, `player.multiplayer`) |
| Axis | a part of a mix (`hud`, `weapons`, `vehicles`, `bipeds`, `gameplay`), each naming one sandbox |
| Donor | the object another sandbox has in the same role, whose facet fills a gap |

## The facet

A facet is a view over a Halo 2 tag: the Halo 2 fields that already say it,
plus extension fields for what Halo 2 has no field for, plus a home word.
Halo 2's tag stays the record, so Halo 2's systems read every object
unchanged (**Design**).

```
 facet unit.melee of a biped
 ┌──────────────────────────────┬───────────────────────────┬────────┐
 │ Halo 2 fields (the tag's own)│ extension fields          │ home   │
 │ damage, range, lunge         │ what Halo 2 lacks,        │ model  │
 │                              │ named by meaning          │ word   │
 └──────────────────────────────┴───────────────────────────┴────────┘
```

| Property of a facet | Values | Decides |
|---|---|---|
| Axis | `hud`, `weapons`, `vehicles`, `bipeds`, `gameplay` | which sandbox of the mix owns it |
| Fit | `portable`: numbers and references that do not depend on the body. `bound`: tied to the object's own model, skeleton, shapes or animations | whether a donor's value may be copied onto another object |
| Absent | `none` is a value (a weapon with no lock-on); a missing facet is a gap | whether the build must act |
| Field class | `feel` (numbers the step reads), `show` (sounds, effects, art), `link` (a tag reference) | a fill copies `feel` and `link`, never `show` |

Units are neutral: seconds, world units, radians, per second. A converter
turns its game's ticks and scales into them once, so no step converts
another game's units.

### Catalogue

The catalogue is data: `crates/tools/workspace/src/facets.yaml`, read by
`workspace::facets::catalogue`. A row there is a facet; `ladder: true`
marks the facets the build resolves by the ladder (`unit.hud`,
`weapon.hud`, `vehicle.drive`, `vehicle.prompts`); `refit: true` marks a
bound facet whose writer fits the donor's value to the object's own body,
so it climbs the ladder (`vehicle.drive`). The rest are listed by `h2 sandbox explain` with the axis
whose sandbox gives them through its own tables.

| Kind | Facet | Holds | Axis | Fit |
|---|---|---|---|---|
| unit | `unit.hud` | the HUD the unit draws (ladder) | `hud` | portable |
| | `unit.movement` | jump, landing, slopes, crouch, gravity scale | `gameplay` | portable |
| | `unit.vitality` | body and shield points, recharge, stun, the health model | `gameplay` | portable |
| | `unit.melee` | reach, lunge, damage, the empty and clash blows | `gameplay` | portable |
| | `unit.grenades` | slots, counts, throw launch | `weapons` | portable |
| | `unit.camera` | standing and crouched heights | `bipeds` | portable |
| | `unit.body` | shapes, seats, first-person arms and graphs | `bipeds` | bound |
| weapon | `weapon.hud` | the panel and crosshair it draws, the zoom pieces of a zooming weapon (a copy of the donor's HUD with another weapon's zoom pieces when the donor has none, `sandbox_zoom_hud`), and the pickup and swap prompts it shows (ladder) | `hud` | portable |
| | `weapon.triggers` | triggers, barrels, charge, heat | `weapons` | bound |
| | `weapon.aim` | aim assist, magnetism, lock-on | `weapons` | bound |
| | `weapon.melee` | the weapon's own blows | `weapons` | bound |
| vehicle | `vehicle.drive` | physics type, engine, gears, ground laws, friction points (ladder, refit: [below](#vehicledrive)) | `gameplay` | bound |
| | `vehicle.behaviour` | flight, hover, turret and detach rules | `vehicles` | bound |
| | `vehicle.seats` | seats and their weapons | `vehicles` | bound |
| HUD | `hud.parts` | named parts: shield meter, health meter, grenades, sensor frame, scoreboard | `hud` | portable |
| | `hud.sensor` | the motion sensor's centre per screen mode | `hud` | portable |
| | `hud.alarms` | warning sounds | `hud` | portable |
| globals | `globals.grenades`, `.falling`, `.water`, `.announcer`, `.materials` | the globals sheet's parts | `weapons`, `bipeds`, `bipeds`, `hud`, `gameplay` | portable |

Equipment has no facet and no fill: an `equipment.*` role stays `none` in
every sandbox. A look is not a facet: a shader stays its own game's and is
claimed by content through `ShaderFamily`
([multi-game.md](multi-game.md), "Seams"). Effects, sounds and damage tags
travel with the object that names them; a fill never swaps a `show` field.

A new facet is one row here, one definition file, and one reader. It needs
no change to a converter that has nothing to say for it: that game's
objects have the gap, and the ladder fills it.

## How a converter fills it

```mermaid
flowchart LR
  src[the game's own tag] --> read[game-tags: typed read]
  read --> fill[game-convert: facets.rs, one function per kind]
  fill --> w[tags::facets writers]
  w --> tag[Halo 2 tag + extension + home word]
  tag --> store[the tag store]
```

| Rule | Why |
|---|---|
| One module per game writes facets (`<game>-convert/src/facets.rs`), one function per kind | the only place a game's numbers become shared ones |
| It writes through the engine's writers, never to an offset | the facet's shape has one owner |
| It fills every Halo 2 field the facet covers | every converted object is a whole Halo 2 object, so the host can always run it |
| It says `none` for what the game lacks, and leaves out what it cannot read | a gap is visible to the build; a guess is not |
| It never reads another game's tags or sandbox | no pair is born in a converter |
| Extension fields are named by meaning (`charge_kind`, `dialogue_category`), not by source | two games that share a feature share its field |

A Halo 2 tag (retail, Studio's, a package's) has every facet Halo 2 has, at
home `halo2`, with no converter.

## How the build resolves a mix

The build asks each object of the target one question per ladder facet:
is its facet at home under the axis's model? The objects are the player
units, the multiplayer Elite (in a multiplayer build only, where it is
placed) and each `weapon.*` role's tag and precision tag
(`facets::subjects`). The model of the hud axis is the axis's sandbox's
`hud` word; an object's sandbox is the one whose prefix starts its path,
else the set's sandbox with no prefix (`facets::owner`). Once the steps a
game registers declare their needs (`needs(kind) -> facets`, slice 5), the
question covers the closure.

```mermaid
flowchart TD
  o[object O, facet F, axis X of the mix, model M] --> a{O's sandbox is X's,<br/>or its homes for F hold M?}
  a -- yes --> keep[1 keep O's own]
  a -- no --> fit{F portable?}
  fit -- no --> bound[5 run by the bound rule: see Runtime]
  fit -- yes --> r{X's sandbox's row for O's role?}
  r -- an object at home --> donor[2 fill from that row's object]
  r -- none --> absent[none-row: keep O's own]
  r -- no row, or borrowed --> al{an alias for the role?}
  al -- an object at home --> alias[3 fill from the alias's object]
  al -- none --> absent
  al -- no --> k{X's sandbox's donors row for the kind?}
  k -- an object at home --> kind[4 fill from the kind donor]
  k -- no --> err[gap: an error naming object, facet, axis]
```

| Rung | Source | Built for |
|---|---|---|
| 1 | the object's own facet | `unit.hud`, `weapon.hud`, `vehicle.drive` |
| 2 | the axis's sandbox, same role. A weapon prefers a direct row for its `hud_role` or a precision tag’s own row before its shared starting role | `unit.hud`, `weapon.hud`, `vehicle.drive` |
| 3 | the axis's sandbox, the role's alias | `weapon.hud` (no unit role has an alias) |
| none-row | the axis's sandbox says `none` for the role: the object's own (a `refit` facet climbs on to rung 4) | `weapon.hud` |
| 4 | the axis's sandbox's kind donor (`donors: { unit: player.multiplayer }`) | `unit.hud`; `vehicle.drive` by the vehicle's type (`donors.vehicle.type1`, found by the writer, which reads the type); later the match's movement table, `player.elite.{camera,vitality}` |
| 5 | bound: no fill (a `refit` facet climbs rungs 2 to 4 instead) | the bound facets not on the ladder |
| gap | a named error (`facets::Gap`: object, role, facet, axis, sandbox); nothing falls back in silence | every ladder facet |

A donor must itself be at home under the axis's model: an object a
sandbox borrows (Halo 3's Elite over Halo 2's `elite_mp`, outside its
prefix) is not its own role's donor, and climbs to the kind donor. An
Elite row that says `hud: donor` (Halo 1's, the campaign Elite biped with
no HUD) skips rungs 1 to 3 and takes the kind donor's. Two
sandbox rows feed the ladder:

| Row | Means | Shipped |
|---|---|---|
| `homes: { <facet>: [models] }` | the models this sandbox's objects carry the facet for; absent, its own model | each shipped sandbox supplies its own unit HUD; Halo 2's and Halo 3's vehicles carry `vehicle.drive` for `halo2` and `halo3` (both run their Halo 2 drive fields; under `halo1` they get an `h1mv` record made) |
| `donors: { <kind>: <role> }` | the role whose object fills a kind's gap (rung 4); `vehicle.type<N>`: the role whose drive a vehicle of type N takes when the role has no object | all three: `unit: player.multiplayer`, `vehicle.type0: vehicle.scorpion`, `vehicle.type1: vehicle.warthog`, `vehicle.type4: vehicle.ghost` and `vehicle.type5: vehicle.banshee` |

Worked rows, all from the one ladder:

| Mix | Object, facet | Rung | Result |
|---|---|---|---|
| `hud=halo2,bipeds=halo3` | Halo 3's Spartan, `unit.hud` | 2 | Halo 2's player unit's HUD |
| `hud=halo2,bipeds=halo1` | Halo 1's cyborg, `unit.hud` | 2 | Halo 2's Chief HUD |
| `hud=halo3,weapons=halo2` | Halo 2’s SMG and battle rifle, `weapon.hud` | 2 | the matching SMG and battle rifle panels |
| `hud=halo2,weapons=halo1` | Halo 1's assault rifle, `weapon.hud` | 2 | the SMG's panel |
| `hud=halo1,weapons=halo2` | Halo 2's carbine, `weapon.hud` | 3 | Halo 1's pistol's (Halo 1 aliases the carbine to it) |
| `hud=halo3,vehicles=halo3` | Halo 3's Mongoose, `vehicle.prompts` | none-row | its own prompts: each name carried into the HUD's string list with its stored text (`halo3\<name>`); the same under any HUD |
| `hud=halo2,vehicles=halo3` | Halo 3's Warthog, `vehicle.prompts` | 2 | each prompt whose text no stored list holds: Halo 2's Warthog's, seat by seat of a kind; the rest its own, carried |
| `hud=halo2,weapons=halo3` | Halo 3's turrets, `weapon.hud` | none-row | their own (Halo 2 says `none`) |
| `hud=halo2,bipeds=halo3` | Halo 3's Elite, `unit.hud` | 2 | Halo 2's multiplayer Elite HUD |
| `bipeds=halo2,gameplay=halo3` | Halo 2's Spartan, `unit.movement` | 2 | Halo 3's Spartan's numbers, Halo 3's step |
| the same | a Halo 2 Grunt, `unit.movement` | 4 | Halo 3's kind donor's numbers |
| `hud=halo2,gameplay=halo1` | the HUD, `hud.parts.health_meter` | 2 | the part Halo 2's sandbox declares for a model that shows health |
| `halo1` | the borrowed Elite, `unit.hud` | 4 | the multiplayer cyborg's (`unit.camera` and `unit.vitality` stay Elite row fields until slice 4) |
| `vehicles=halo2,gameplay=halo3` | Halo 2's Warthog, `vehicle.drive` | 1 | its own (Halo 2's `homes`: `halo2`, `halo3`) |
| `vehicles=halo2,gameplay=halo1` | Halo 2's Warthog, `vehicle.drive` | 2 | an `h1mv` record of its own friction points and Halo 1's Warthog's tuning ([below](#vehicledrive)) |
| `vehicles=halo1,gameplay=halo2` | Halo 1's Warthog, `vehicle.drive` | 2 | Halo 2's Warthog's drive on Halo 1's own mass points ([below](#vehicledrive)) |

A HUD part works the same way in both directions. A model declares the
parts it needs drawn (`health_meter` for a model with lasting health). A
sandbox's HUD lists the parts it has, and may list a part it only shows
when a model asks. The build selects parts by need, independently of the games involved.

`SandboxSource` resolves the ladder when it opens (a gap fails the build
there) and writes each fill into the image's copy of the tag as it reads
it, by the facet's writer (`SandboxSource::fill`: `unit.hud` copies the
donor's HUD interfaces, `unit +0x1a0`; `weapon.hud` its HUD reference and its item prompt strings (`item +0xcc..+0xf0`, `sandbox_source::WEAPON_PROMPTS`); `vehicle.prompts` each seat's entry prompt (`seats[].enter_seat_string`, `vehi +0x1c8`, `+0x84`) and the flip prompt (`vehi +0x21c`) (its own carried into the HUD's list where a stored list has the text, see [Vehicle prompts](#vehicle-prompts)); `vehicle.drive` the donor's drive refitted onto the vehicle's own ground points, or the gameplay model's record made from them, planned when the source opens ([below](#vehicledrive)),
`weap +0x2b0`). It records:

| Record | Where | Read by |
|---|---|---|
| per datum: each ladder facet's home after the build (`unit.hud` to `halo2`) | the image entry's `homes`, beside `formats` (`ImageEntry::homes`) | nothing yet: the step router reads each definition's format home (`sim_objects::bridge::model_of`, [game-capabilities.md](game-capabilities.md#the-step-router)) |
| per fill: object, facet, rung, donor (a fill whose value the object already had is left out) | `Applied::fills` | tests |
| per prompt with no stored text: vehicle, name, why | `Applied::prompt_gaps`, logged once, printed by `h2 tags build` | the owner; tests |
| the resolved rows | the image id | a changed donor is a new image |

### `vehicle.drive`

A bound facet the build fills both ways (`sandbox_source/vehicle_drive.rs`).
A vehicle whose drive is not at home under the gameplay axis's model
climbs to a donor of its type: the gameplay sandbox's vehicle of its role
or alias, else its `donors.vehicle.type<N>` row. A role or alias donor of
another type is skipped for the type row (a Mongoose aliased to Halo 1's
Ghost takes no hover words). Games register, by movement model word, a
reader of their vehicles' own drive and a maker of their own drive record
(`tags::facets::{DriveReader, DriveMaker}`). Halo 1's are
`h1_sim::drive_facets`, registered by `h1_sim::register` beside its
movement step and by `boot::install_tag_definitions`
(`boot::register_level_build`), which every binary that reads a tag calls
first: the headless host, the lab, Studio and the desktop build alike.

| Own model has a reader | Gameplay model has a maker | The build |
|---|---|---|
| yes | - | refit: the donor's Halo 2 drive onto the vehicle's own points (a converted Halo 1 vehicle under Halo 2's or Halo 3's gameplay) |
| no | yes | make: the gameplay model's record from the vehicle's own points (a Halo 2 or Halo 3 vehicle under Halo 1's gameplay) |
| no | no | a build error naming the missing reader and maker |

One writer and one maker per type (`vehicle_drive/<type>.rs`). The
donor is always of the vehicle's type; a type with no donor in the
gameplay sandbox (no role, alias or `donors.vehicle.type<N>` row of its
type) is a build error naming the vehicle and the row. A sandbox may name
a type `none` (`donors.vehicle.type3: none`, `sandbox::NO_DONOR`): it has
no vehicle to tune that type from, and a vehicle of it is left with its
own record and update, a named gap (`vehicle_drive::NO_TYPE_DONOR`).

| Type | Refit: a Halo 1 vehicle under Halo 2's or Halo 3's gameplay | Make: a Halo 2-form vehicle under Halo 1's gameplay | Rows |
|---|---|---|---|
| 0 tread | the wheeled writer's friction points, none turning (a tank steers by its treads, `control` from the donor) (`tread.rs`) | as wheeled | `vehicle.type0: vehicle.scorpion` in all three |
| 1 wheeled | friction points, front or rear turning (`wheeled.rs`) | one mass point per friction point, powered by the powered bit | `vehicle.type1: vehicle.warthog` in all three |
| 4 hover | anti-gravity points, one per own lifting point (a mass point on an antigravity powered point), the donor's tuning cycling, markers `lift_point_<n>`; friction points from its powered ground points, none turning (`lift.rs`) | one mass point per friction and anti-gravity point; an anti-gravity one takes the donor's lift points' tuning and rides its antigravity powered point, the powered point's strength scaled by the donor's lifting points over the vehicle's and, with every point lifting, the centre of mass across the ground at their middle (`entry::balance_lift`) | `vehicle.type4: vehicle.ghost` in all three |
| 5 flying | as hover; a donor with no anti-gravity or friction points (Halo 2's Banshee) gives both blocks empty, its drive holding itself up | as hover; a vehicle with no contact points of its own (Halo 2's Banshee) reads one lifting point per physics body, at its bounding sphere through its node (`OwnDrive::bodies`), and its made entry takes the donor's mass points laid out about those bodies' middle as they lie about the donor's centre of mass (one sphere is a ball it would balance on in any pose) | `vehicle.type5: vehicle.banshee` in all three |
| 3 plane (the Pelican, the Hornet) | as flying | as flying | `vehicle.type3: none` in `halo1.sandbox.yaml` (Halo 1's only plane is the Pelican dropship): a plane under Halo 1's gameplay is a named gap, its own record and Halo 2's update; none in the others, so a plane there is a build error naming `donors.vehicle.type3` |
| 2 boat | as flying | as flying | none: no sandbox has a multiplayer boat, so one under another game's gameplay is a build error naming it and `donors.vehicle.type2` |
| 6 turret | none: a turret has no drive (Halo 1's runs no type control and no powered point, Halo 2's holds no points or engine), a named claim (`vehicle_drive::TURRET`), never a gap or an error | the same claim | none needed |

Every vehicle with a `vehicle.drive` step ends refit, made, left by a
named claim (a turret; a vehicle the reader finds no own drive for, no
`h1mv` entry; a type its gameplay sandbox names no donor for) or as a build error naming it (no donor of its type and
the missing row; an unknown type word; no reader or maker); none is
skipped silently. `SandboxSource::drive_outcome` answers which, and
`every_vehicle_type_of_every_game_ends_filled_claimed_or_named` walks
every multiplayer vehicle type of the three games under each other
game's gameplay.

Refit:

| Tag | What the build writes |
|---|---|
| `vehi` | the donor's drive as one span from one donor (`DRIVE_SPAN`: type, control, speeds, turns, slides, engine, gears and the rest of `+0x1f0..+0x284` that is drive; `GROUND_SPAN`: `+0x2ac..+0x2e8`), the engine moment and gear torques scaled by own mass over the donor's |
| `vehi` friction points | one per own point the engine drives or the steering turns (a Halo 1 body mass point, neither, is left to the Havok hull), written left and right alternating, front to back; marker, radius, powered and front or rear turning from the own point; the tuning from the donor's matching point (a point ahead of the own points' middle takes the donor's front-turning points, one behind the others); region none; more than 16 is a build error (Halo 2's friction loop has results for 16) |
| `vehi` phantom (`phantom_shapes[0]`) | one wheel sphere per friction point in their order, at the own point's place and radius, eight to a set (`vehicle_drive::phantom`): Halo 2 reads friction point `i`'s ground contact from sphere `i`; the box around the spheres and each anti-gravity point's longest ray, `(1 + bank lift) * (height + radius)`, flag bit 0 set when there is either, bit 1 the donor's |
| `vehi` powered seats (`unit +0x1b8`) | the donor's; a boat, plane, hover vehicle or flier whose donor has none is a build error (their thrust and lift scale by the driver's power) |
| `mode` | a marker group per point (`drive_point_<n>`), on node 0, at the point's place, rotated from its forward and up |
| `phmo` | the converter's own bodies, the mass the vehicle's own (each body's mass and inertia scaled alike) |

Make (Halo 1's maker, `h1_sim::drive_facets::make_entry` and
`h1_contract::physics::entry::from_halo2_points`):

| Part | From |
|---|---|
| `h1mv` `phys` mass points | one per friction point, then one per anti-gravity point, in order: its marker's place in the object (through the render model's nodes), its radius; an anti-gravity point rides an antigravity powered mass point; a friction point with the powered bit takes a donor point of its half (front or back) that rides a powered mass point, and rides that one, so the back tyres steer against the front as Halo 1's do; the others none; the tuning the donor's matching mass point's (an anti-gravity point from the donor's lift points) |
| `h1mv` `phys` root | the donor's, the mass the physics model's, the centre of mass the points' middle, moments and inertial matrices scaled by the mass ratio |
| `h1mv` vehicle, unit, materials, player words | the donor's (Halo 1's Warthog by role, else `donors.vehicle.type1` in `halo1.sandbox.yaml`), whole, but the wheel circumference: the vehicle's own (`vehi` `wheel_circumference`) when above 0 |
| `h1mv` nodes, tail | the render model's node 0; the donor's flags; one suspension animation per entry of the vehicle's `jmad` `vehicle_suspension` (`hlmt +0x10`), in order: the mass point of the marker's name, else the nearest powered or lifting one, its depths below the marker taken to below the point and negated as Halo 1's are (`entry::halo1_depths`), and the graph flag set |
| `vehi` | the `H1MV` mark at `obje +0xa4` and the record's datum at `+0xa8` |

The record sits at the vehicle's path in group `h1mv`; the source serves
it with the level's tags. The reader's source (Halo 1's `h1mv`) is not
changed. A wheeled vehicle with no donor of its type is a build error
naming it, as is a friction point whose marker its render model lacks.

At play the drive follows the gameplay model, by the data each
definition carries ([physics.md](../games/h1/physics.md#which-objects)):

| Gameplay | Vehicle | Runs |
|---|---|---|
| any | a converted Halo 1 vehicle (Halo 1's format) whose definition has no complete Halo 2 body (no refit, or a turret) | Halo 1's step (pinned) |
| `halo2`, `halo3` | a converted Halo 1 vehicle the refit gave a complete Halo 2 body (`sim_objects::vehicle_body`) | Halo 2's step, its update (`sim_objects::vehicle::Halo2Step`) |
| `halo1` | a converted Halo 1 vehicle | Halo 1's step |
| `halo1` | another, naming an `h1mv` entry, native or made | Halo 1's step |
| `halo1` | another, naming none (a type the maker leaves alone) | a named gap, then Halo 2's update |
| `halo2`, `halo3` | another | Halo 2's step, its update |
| `halo2`, `halo3` | another game's record, no friction or hover points, type 0, 1 or 4 | a named gap, then Halo 2's update |

Two vehicles that share a model and need different markers or masses are
an error too. Known limits: a Halo 3 donor's friction material index is
copied as stored, not remapped to the level's globals; which step runs a
made vehicle is the engine's selection, not the build's.
### Vehicle prompts

The HUD finds a seat's entry prompt and the flip prompt by string id in
the HUD globals' string list (`hudg +0x3f8`, a `unic`). That list is
Halo 2's under every HUD model, so a prompt another game names has no row
there. `sandbox_source::prompt_text` plans every ladder vehicle's prompts
once per build:

| The prompt's name | The vehicle's field | The HUD's list |
|---|---|---|
| one a Halo 2-model sandbox's vehicle names (Halo 1's vehicles name Halo 2's, `h1-objects` `rebuild::SEAT_PROMPT_FIELDS`) | as it is | holds it |
| another's, with its text in a stored `unic` under the vehicle's sandbox prefix whose payload carries rows (`tag_writers::locales::rows_of`) | `<prefix><name>` (`halo3\mongoose_enter_driver`): no clash with a Halo 2 name or another game's | gains the row with that text |
| another's, with no stored text | the Halo 2 role donor's (`facets::facet_sandbox`, seat by seat of a kind) when the ladder fills the facet, else its own (no prompt) | unchanged; a gap in `Applied::prompt_gaps` |

```
vehicle  -> prompt_text::Plan -> vehi fields renamed
store unic rows (H1TX v1) ----^      |
hudg +0x3f8 unic + payload (H1TX v2: rows after its own range)
  -> level_sandbox::settle -> locales::place_appended:
     its English rows repeated at the table's end, the carried rows
     after them, the English range moved to the run
```

The carried rows are English: the other eight ranges of the list stay
as they are. A vehicle whose prompts are all its own is not a fill in
`Applied::fills`; `Applied::carried_prompts` counts the rows the list
gained.

### `h2 sandbox explain`

`h2 sandbox explain <sandbox|mix> [--content DIR] [--store DIR] [--campaign]`
(`h2-tools`, `sandbox_cmd.rs`) reads the sandbox files under
`content/<package>/sandboxes/`, resolves them against a store (or, with no
`--store`, as if it held every named tag), and prints `facets::Report`: the
axes, then per ladder facet one line per object (rung, role, object,
`<- donor`, `[axis: sandbox, home model]`), the gaps, and the facets still
given by an axis's own tables. A gap exits 1. `native` is the sandbox with
no prefix.

```
mix:hud=halo2,weapons=halo1,vehicles=halo2,bipeds=halo2,gameplay=halo2,campaign=halo2
axes: hud=halo2 weapons=halo1 vehicles=halo2 bipeds=halo2 gameplay=halo2

unit.hud
  1 own     player.multiplayer           objects\characters\masterchief\masterchief_mp.bipd  [hud: halo2, home halo2]
  1 own     player.campaign              objects\characters\masterchief\masterchief.bipd  [hud: halo2, home halo2]
  1 own     player.elite                 objects\characters\elite\elite_mp.bipd  [hud: halo2, home halo2]

weapon.hud
  2 role    weapon.rifle.automatic       halo1\weapons\assault rifle\assault rifle.weap <- objects\weapons\rifle\smg\smg.weap  [hud: halo2, home halo2]
  ...
```

The unit and weapon HUD tests exercise every combination of the shipped
HUD, Weapons and Bipeds choices. Multiplayer representation 3 takes its
Elite body, camera and vitality from Bipeds and the first-person hands from
Weapons. Its HUD follows the HUD axis
(`sandbox_shipped_elites_draw_the_hud_axiss_player_hud`).

### Seats and riders

Halo 2 offers a unit a seat only when the unit's own graph (`jmad` modes,
`+0x34`) has a mode named the seat's label (`vehi` seats, `+0x1c8`). Each
game names its seats (`warthog_d`, Halo 3's `mongoose_d`), so in a mixed
multiplayer sandbox every player graph (Halo 1's cyborg, Halo 2's and
Halo 3's Spartan and Elite) is made to answer every seat of every vehicle
the level can spawn, once, at level build (`SandboxSource::multiplayer_seats`):

| Step | What answers a missing label | Where |
|---|---|---|
| 1 | the mode, copied from an installed copy of the same graph with the same skeleton | `rider::complete` |
| 2 | a mode the graph has, of the seat's kind (driver, gunner, passenger), on the rider's own sandbox's vehicle of the role (row or alias) | `rider::share` |
| 3 | the same, on any vehicle whose role has the same type word | `rider::share` |
| 4 | the same, on any vehicle | `rider::share` |
| gap | nothing: listed in `Applied::seat_gaps` and logged | `SandboxSource::share_seats` |

Steps 2 to 4 add the label as a second name of the found mode
(`seat_modes::add`); no clip is copied and no existing mode changes. Details:
[asset-store.md](../games/h1/asset-store.md#mixed-sandboxes).

## Runtime: where per-game behaviour stays

A game's behaviour stays in its `<game>-sim` and `<game>-runtime` crates,
behind the seams. Only the routing question changes: a step is picked by
the facet's home, not by the tag's source format.

| Facet's home after the build | Match model M | Runs |
|---|---|---|
| M | M | M's registered step |
| another model, portable | M | cannot happen: the build filled it or failed |
| another model, bound | M | Halo 2's update on the tag's Halo 2 fields |
| any | `native` (the level's own game) | the home model's step |
| any | no step registered for the facet | a named gap, then Halo 2's update |

| Stays per game | Leaves the engine |
|---|---|
| each step's maths and its own state store | `MovementModel::{Halo1,Halo2,Halo3}`: a model is a registered word |
| each game's needs and what its HUD parts mean | `claims(format: TagFormat)` on every step trait: the registry routes by home |
| each game's shader families and frame stages | `HudStyle::{Halo1,Halo3}` and the sensor constants: `hud.sensor` is data |
| the converter | `sandbox::Game`: `health`, `hud` and `movement` are model words |

`TagFormat` stays as a tag's provenance for tools (`bipd·h3` in Studio) and
for a shader family's claim. The simulation stops reading it.

## Today's patches

| Patch | Where | Why it does not scale | Becomes |
|---|---|---|---|
| Halo 1's and Halo 2's HUDs swap at game start from a manifest | `game_core::hud_swap` | a third HUD needs a third manifest field | `unit.hud` and `weapon.hud` at build; the swap stays only for packaged maps |
| The health widget is added or removed by which game `health` is | `workspace::sandbox_health` | one widget, one game's layout | `hud.parts`, a need of the model |
| The sensor centre is a constant per HUD style | `hud_swap::Sensor`, `HALO3_SENSOR` | an enum arm per game | `hud.sensor` |
| The Elite row carries camera and vitality overrides | `sandbox::Elite`, `EliteDoc` | fields for one borrowed unit | rung 4 for a borrowed role |
| The match carries one game's movement numbers in the globals | the `matg` movement extension, `steps::MovementTable`, `movement::Data::globals` | one block per game, bipeds only | `unit.movement`, rungs 2 and 4 |
| Globals parts are four struct fields | `sandbox::GlobalSheets`, `sandbox_globals` | a new part is a new field and branch | `globals.*` facets with an axis each |
| Halo 3's materials are appended for a Halo 3 level | `SandboxSource` (`Game::Halo3.owns`) | asks which game a level is | `globals.materials`, a need of the level's tags |
| Extension areas are per source format (`h3_`, `h1_` fields) | `tag-defs-data/defs/*.txt`, [tag-definitions.md](../formats/tags/tag-definitions.md#engine-extensions) | a filled Halo 2 tag cannot hold another model's numbers; engine definitions name games | one area per facet, fields named by meaning |
| Movement and vehicle behaviour claim a definition by its format | `claims(TagFormat)` on `MovementStep`, `VehicleBehaviour`; the other step seams route by model word through one router (`sim_objects::bridge`) | two copies of one rule | the step router over the home table |

## Migration

Each slice lands alone, keeps every sandbox playable, and deletes the patch
it replaces in the same branch.

| # | Slice | Adds | Deletes | Check |
|---|---|---|---|---|
| 0 | Registry and report (built) | the facet catalogue as data (`facets.yaml`), `h2 sandbox explain <mix>`, the home table beside `formats` (`ImageEntry::homes`) | nothing | the report of today's mixes matches what the patches did, one difference named (`sandbox_the_ladder_fills_todays_mixes_as_the_patches_did`) |
| 1 | HUD references (built) | the ladder for `unit.hud` and `weapon.hud`, `homes` and `donors` in the sandbox files | `Sandbox::unit_huds`, `Sandbox::weapon_huds`, `Elite::hud` (`player.elite.hud`) | the HUD tests pass on the ladder (`sandbox_unit_hud_tests`, `sandbox_weapon_hud_tests`, the Elite HUD test in `level_sandbox_tests`) |
| 2 | HUD parts and sensor | `hud.parts`, `hud.sensor`, `hud.alarms` in the sandbox files | `sandbox_health`, the sensor constants, `HudStyle`'s game arms | `hud.render` of each mix in Studio |
| 3 | Globals | `globals.*` with axes | `GlobalSheets`' fields, the level-game test for materials | `sandbox_globals_tests` |
| 4 | Unit feel | fills for `unit.movement`, `.vitality`, `.melee`, `.camera`; `donors` in the sandbox files | the `matg` movement block, `MovementTable`, `Data::globals`, `Elite::{camera,vitality}` | the headless behaviour suite per Gameplay |
| 5 | Model words and one router: replaced by [game-capabilities.md](game-capabilities.md), "Migration" | registered models, `needs`, routing by home | the three game enums, every `claims(format)` | `cargo xtask crate-graph layers --check`, a grep for game names in engine crates |
| 6 | Fill area and promotion | the fill area, `facets.rs` per converter; a facet's own area only once two games fill the same field (decision 1c) | the promoted facet's `h3_`/`h1_` fields | the tag round trip on each game's disc |
| 7 | The mix matrix | one test: every mix of the offered sandboxes resolves | the per-pair tests | the matrix itself |

Slices 1 to 4 need no engine change. Slice 5 is the only one that touches
every seam, and it is mechanical.

## Scaling to Reach and Halo 4

| A new game adds | It never touches |
|---|---|
| `<game>-convert/src/facets.rs`: its tags to the facets | another game's crates |
| `<game>-sim`: steps with their `needs`, registered under its model word | `workspace`'s resolver |
| `content/<game>/sandboxes/<game>.sandbox.yaml`: roles, aliases, `donors`, HUD parts | the engine's routing |
| catalogue rows for what no earlier game had (armour abilities would be one, were equipment wanted) | the other sandbox files, unless it brings a role they should answer |

| Games | Pair fixes at worst | Facet converters |
|---|---|---|
| 3 | 6 | 3 |
| 5 | 20 | 5 |

A feature only the new game has (sprint, health packs) is a facet whose
other-game value is `none`, or a need its model declares. Either way the
build lists it for every mix on the day it is added.

## Rules and limits

| Rule | Checked by |
|---|---|
| No function takes two games; no branch asks whether a sandbox is a named game | review, the slice 5 grep |
| A fill happens at build, never in a running game | the home table is read-only after install |
| A portable gap with no donor is an error naming object, facet and axis | the matrix test |
| A fill copies `feel` and `link` fields only | the writers |
| The same mix gives the same image on every peer | the resolved rows are in the image id |

Known limits: a bound facet under a foreign model runs as Halo 2, not as
its own game (decision 2). A donor's numbers on another body are the
donor's feel, not a retune for that body.

## Not verified

- That every field the catalogue calls portable is free of the body. `unit.melee`'s lunge reads animation timing in at least one game; it may need to split into a portable and a bound facet.
- That a rules script's model override can move ahead of the build (decision 4). `sim_objects::movement` documents an override before the first tick; its callers were not traced.
- That packaged Halo 1 maps (not store levels) can drop `hud_swap`. They are outside the build this page changes.
- The cost of per-facet extension areas on tag size. No tag was measured.
- Vehicle and weapon routing under `native` with a filled portable facet on the same object: the table above says home wins; no case was worked through code.

## How uniform the games are

Counted from the converters' field tables (`h1-objects` `rebuild.rs`, `arsenal.rs`, `globals_sheet.rs`; `h3-convert` `arsenal.rs`, `vehicles.rs`, `player_globals.rs`, `hud.rs`), the defs (`defs/{unit,item,proj,matg,nhdt}.txt`) and the loss lines of [bipeds](../games/h3/bipeds.md), [weapons](../games/h3/weapons.md), [vehicles](../games/h3/vehicles.md), [hud](../games/h3/hud.md), [h1 physics](../games/h1/physics.md), [h1 objects](../games/h1/objects/rebuild-vehicles.md) and [h1 hud](../games/h1-runtime/hud.md). One field is one named word, reference or flag word; a HUD part counts as one.

**same** is a copy or a unit change into a Halo 2 field, **conv** a formula, enum or flag remap, **ext** a field kept in an `h1_`/`h3_` area, record or step, **lost** a named drop. Sounds, effects and art are not counted. A cell is `same / conv / ext / lost`.

| Facet | Halo 1 | Halo 3 |
|---|---|---|
| `unit.hud` | 1 / 0 / 0 / 0 | 1 / 0 / 0 / 0 |
| `unit.movement` | 35 / 2 / 1 / unknown | 37 / 1 / 18 / 3 |
| `unit.vitality` | 2 / 0 / 1 / unknown | 19 / 0 / 1 / 4 |
| `unit.melee` | 1 / 0 / 0 / unknown | 3 / 0 / 0 / 0 |
| `weapon.hud` | 5 / 3 / 4 / 4 | 1 / 3 / 1 / 1 |
| `weapon.triggers` | 33 / 0 / 0 / 1 | 54 / 12 / 9 / 7 |
| `weapon.aim` | 5 / 0 / 0 / 0 | 6 / 0 / 4 / 0 |
| `vehicle.drive` | 3 / 0 / 48 words + `phys` / 0 | 108 / 3 / 34 / 6 (+3 types) |
| `hud.parts` | 7 / 2 / 1 / 1 | 0 / 13 / 3 / 19 |
| `hud.sensor` | 0 / 0 / 1 / 3 | 0 / 0 / 1 / 3 |
| `globals.*` | 17 / 0 / about 37 / 1 | 20 / 0 / 29 / 0 |
| Total | 109 / 7 / about 93 / 10 | 249 / 32 / 100 / 43 |

Where a cell says `unknown`, the repo does not say: `unit.vitality` for Halo 1 disagrees between [objects.md](../games/h1/objects/objects.md) ("stays out") and the role audit ("uses H1 vitality"), so only the two maxima the sandbox sets are counted; Halo 1's unmapped biped flag bits, trigger flags and `unit` melee fields are not listed anywhere. Not counted for want of a source: `globals.water`, `.announcer` and `.materials` in either game, `unit.grenades`, `unit.camera`, `unit.body`, `vehicle.behaviour`, `vehicle.seats`, `weapon.melee`, `hud.alarms`. Halo 3's 18 `unit.movement` extension fields include 12 foot, root and pivot numbers the step does not read; its leap block (11 words) is not carried and not counted.

What it means:

- **Same dominates where the games share a body of rules.** Movement, triggers and barrels, aim, melee and vitality are 70 to 95 percent same or conv in both games (Halo 3: 249 same and 32 conv of 424 fields; Halo 1: 116 of about 219). The Halo 2 fields already are the facet there, so a fill that copies them is sound. Same names are not same behaviour: Halo 3's `vehicle.drive` fields copy into Halo 2's drive types, which run Halo 2's laws.
- **Mostly extension: `vehicle.drive` and `globals.*` for Halo 1, `hud.parts`, `hud.sensor` and `vehicle.drive`'s Hornet and Chopper for Halo 3.** Halo 1 keeps its whole drive and player rows verbatim in the `h1mv` record, in Halo 1's layout and units, for `h1-sim`. Halo 3's HUD is a planner, not a field map: 13 of 35 parts convert and 19 are named losses. These stay bound or per game.
- **The extensions do not meet.** Of about 193 extension fields, one meaning is in both games (gravity: Halo 1's constant in `h1_sim::gravity`, Halo 3's `gravity_scale`). Halo 3's extension fields are already named by meaning (`climb_inflection_angle`, `ground_adhesion_velocity_scale`); Halo 1's are an opaque record.
- **Verdict on decision 1: it favours c.** What is shared is Halo 2's own fields, which both options keep. The leftover is one game's, and a facet area under option a would hold one game's fields per facet and be empty for the other. Option a pays off per facet, once a second game fills the same extension field; `unit.movement`, `weapon.triggers` and `weapon.aim` are the first candidates, since Halo 3's extension there is already meaning-named. Under c, a fill still copies the Halo 2 fields and leaves a donor's per-game area off the object.

## Decisions

### 1. Where a facet's extra fields live

| Option | For | Against |
|---|---|---|
| a. In the Halo 2 tag: one extension area per facet, fields named by meaning | Studio edits it like any field; one record per object; Halo 2's systems read the tag unchanged | every extension field is renamed; a tag round-trip change per game |
| b. A side record per tag in the store, joined by the build | no tag layout change | two records to keep in step; Studio needs a second editor; a package must carry both |
| c. Keep per-source areas (`h3_`, `h1_`) and add a fill area | least work | engine definitions keep naming games; grows one area per game |

The survey ([How uniform the games are](#how-uniform-the-games-are)) covers Halo 1 and Halo 3: it favours **c**, with a promoted per facet once a second game fills the same extension field. Option a stays the end state if a third game's data shows the extension fields meeting. Chosen: **c**: per-game areas stay, a fill area is added, and a facet moves to an area of its own once two games fill the same field.

### 2. A bound facet under another game's Gameplay

A Halo 1 Warthog in a match whose Gameplay is Halo 3.

| Option | Plays as | Cost |
|---|---|---|
| a. Halo 2's update on its Halo 2 fields (today) | Halo 2's driving | none |
| b. Its home game's step, always | Halo 1's driving inside a Halo 3 match | two games' vehicle rules in one match; Gameplay no longer means one thing |
| c. The role donor's whole object (the match's own Warthog under this one's look) | Halo 3's driving | needs body and look to split; a large slice per kind |

Chosen: **a**, with `native` Gameplay giving b for players who want each object as its own game. A vehicle whose converted format has no usable Halo 2 drive requires its registered native step instead: Halo 1's `h1mv` vehicles take this path ([physics.md](../games/h1/physics.md#which-objects)). c may come later for vehicles only, if a mix is played enough to earn it.

### 3. A portable gap with no role in the donor sandbox

A Halo 2 Grunt under Halo 3 Gameplay; Halo 3's sandbox has no such role.

| Option | Result | Risk |
|---|---|---|
| a. The sandbox's kind donor (its player unit's numbers) | every unit moves by the match's game; the report lists each use | an AI unit with a player's jump |
| b. Keep the object's own numbers, run on Halo 2's update | the unit feels like its own game | two feels in one match, chosen by what a sandbox happens to list |
| c. Refuse the mix | nothing surprising | most mixes with campaign characters fail |

Chosen: **a** for `unit.*`, as the match's table does today, with a `donors` row per sandbox so the choice is data.

### Zoom pieces

Halo 2 gates a widget on the unit's zoom state in show and hide word A: `0x40` unzoomed, `0x80` level 0, `0x100` level 1. A zoom piece is a bitmap widget, text widget or screen effect (`nhdt +0x20`) shown on `0x80` or `0x100` and not shown unzoomed. A zooming weapon whose donor HUD has no zoom piece draws a copy of it, `<weapon path>_zoom_hud`, with the pieces of one weapon of the `hud` sandbox added. That weapon is the one with the fewest zoom levels apart, then the nearest magnification range, then the first in the `hud` sandbox's `zoom_donors` (Halo 2's lists the battle rifle first, so one level near 2x takes its scope).

Halo 3 also prefers the battle rifle for tied scopes. When the borrowed
scope has bitmap art at the aim point, the build hides the base reticle
on the levels covered by that art. Hide word A takes precedence even if
the primary hand's show bit matches.

A label or a screen effect alone
keeps the base reticle. The rifle scope’s mask, side marks and range ticks
leave the central aim point in place. On those zoom levels the build clears
the magnum crosshair’s zoom hide bits and preserves its weapon slot gates.

A donor HUD that has zoom pieces (the rocket launcher's, the sniper's) is shared as it is while the weapon's zoom matches its labels.

**The label.** The zoom label of a Halo 2 HUD is baked art: the sniper's `5x` and `10x` and the rocket launcher's and battle rifle's `2x` are bitmap widgets (`nhdt` `bitmap_widgets`, named for their number, sprites of `ui\hud\bitmaps\new_hud\crosshairs\hud_reticles`) gated on the zoom state words. A text widget draws a string row or a HUD input as a whole number, and no Halo 2 input carries the weapon's magnification. A foreign weapon shares its role donor's HUD, so Halo 1's sniper rifle (2x, then 8x) would draw "5x" and "10x".

| Part | Where |
|---|---|
| The input | `hud_kit_core::walk::ZOOM_INPUT` (`0x2b`): `Session::zoom`, the magnification the camera uses for the player at the unit's current zoom level, 1 unzoomed. The camera hook (`0x00187130`, `game_core::layout_glue`) publishes it per local player (`sim_objects::hud_aux::publish_zoom`) as the unit's zoomed field of view over the unzoomed one, and the walk's session reads it (`scene_extract::hud::session`) |
| The string | `render_bridge::native_hud::zoom`: a text widget whose first input byte is `0x2b` draws `walk::zoom_text` of it ("5x", "8x", "2.5x") in the engine font its own font byte names, in the HUD's colour |
| The table | the `hud` sandbox's `zoom_labels` (`halo2.sandbox.yaml`): per weapon HUD tag path, the numbers its label widgets show, in zoom order |
| The copy | `sandbox_zoom_hud::replace_labels`: for a weapon whose magnifications (`sandbox_zoom_hud::magnifications`, level `l` of `n` is `min * (max / min) ^ (l / (n - 1))`, the form the camera and aim assist use) are not the HUD's numbers to the tenth, each label widget is removed and a text widget on `0x2b` takes its place: its anchor, offsets and show and hide words, justification by the label's registration point, and the font, scale and shader of the HUD's own number text widget |

A weapon whose magnifications are its donor HUD's numbers (every Halo 2 weapon) keeps the donor HUD. A HUD with a label that `zoom_labels` does not list, or lists as other numbers, fails the build, naming the weapon and the HUD. A zooming weapon with no weapon to take pieces from fails the build, naming it, unless its row says `no_zoom_hud: true`. `Applied::zoom_huds` lists each copy: the weapon, the donor HUD, the weapon the pieces came from, the pieces added and the labels replaced.

Each replaced label becomes its own text widget with the label's gates, so the text shows on exactly the zoom levels its label did.

### Weapon icons

A weapon under another game's HUD draws the donor's panel, icon included: Halo 3's and Halo 1's assault rifle under Halo 2's HUD draw the SMG's weapon icon. The zoom copy (`weapon.hud`, [asset-store.md](../games/h1/asset-store.md#mixed-sandboxes)) leaves the icon as the donor has it. Swapping in the weapon's own icon is not built. What the store carries:

| Game | Own icon | Form |
|---|---|---|
| Halo 3 | the weapon's `<chdt>_h3_hud` (`h3_store_hud::hud`, `h3_convert::hud::plan_weapon`) has the panel's icon as a bitmap widget | a Halo 2 bitmap widget on a Halo 3 bitmap: the swap can copy that widget (bitmap, shader, sequence) over the donor panel's icon widget |
| Halo 1 | none as a bitmap: the weapon's glyph (`<data>/h1/weapon-glyphs.h1wg`, `h1_assets::glyphs`) is a font character, and a converted `wphi` draws no weapon icon (only the ammunition type icon overlay) | a text widget would need a string row in Halo 2's `unic`; a Halo 1 weapon keeps the donor's icon |

The writer needs two things the data does not name yet: which widget of a donor panel is the icon (the weapon panel's widget on the weapon's own state words and sequence, found by its role in the panel), and which widget of the Halo 3 HUD is the icon. Until a marker for each is in the tags (a widget `name`, a sequence name), the build cannot pick one without a per-weapon table. Weapons with no usable icon keep the donor's: every Halo 1 weapon, and any Halo 3 weapon whose `_h3_hud` has no icon widget.

### 4. When the gaps are filled

| Option | For | Against |
|---|---|---|
| a. At the level build, into the image | every peer has the same bytes; a gap fails before play; the running game has no resolver | a rules script that changes the model must say so before the build, as part of the mix |
| b. At game start, over the loaded tags | a late model change works | the fill runs on every start and every peer; a gap fails in a loaded game; guest tag memory is rewritten, as `hud_swap` does |

Chosen: **a**. The script's model is a part of the mix the lobby builds for.

## Evidence

| Claim | Label |
|---|---|
| The mix axes and what each takes | **Code** `vfs::level_map::Mix`, [asset-store.md](../games/h1/asset-store.md#mixed-sandboxes) |
| The ladder, its rungs and gaps; unit and weapon HUDs resolve by it | **Code** `crates/tools/workspace/src/facets.rs`, `sandbox_source.rs` (`fill`) |
| The match's movement table, and that a vehicle keeps its own numbers | **Code** `crates/engine/sim-objects/src/movement.rs`, `steps.rs` (`MovementTable`) |
| Steps claim by format and model | **Code** `crates/engine/sim-objects/src/{steps,damage_steps,grenade_steps,weapon_steps,vehicle_behaviour}.rs` |
| The Halo 1 and Halo 2 HUD swap and the sensor centres | **Code** `crates/extensions/game-core/src/hud_swap.rs`, [hud.md](../games/h3/hud.md) |
| What Halo 3's sandbox converts and loses | [sandbox-audit.md](../games/h3/sandbox-audit.md) |
| Everything under "The facet" to "Scaling" beyond slices 0 and 1 | **Design** |
