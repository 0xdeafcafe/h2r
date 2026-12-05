# Halo 1 sandbox objects as Halo 2 tags (`crates/tools/h1objects`)

Status: **Built.** `h1objects` reads every Halo 1 Xbox object tag on the 13
multiplayer maps and builds Halo 1's objects (Blood Gulch's arsenal, the
campaign levels' objects) as Halo 2 tags. Built tags read back through
`crates/formats/tags` and the converted maps load in the game.

```mermaid
flowchart LR
    H1[Halo 1 object tag<br/>obje family] --> R[h1::* readers<br/>refs::scan]
    R --> C[Converter::object]
    C --> T[Tree: tags + ObjectReport]
    T -->|install / install_over| S[TagSet of the base map]
    M[models.md<br/>mode, jmad, coll] --> C
```

The Halo 1 sandbox of [multiplayer.md](../multiplayer/multiplayer.md) and the
object step of [campaign.md](../campaign/campaign.md) §2. Physics is Halo 2's;
Halo 1's health is kept ([health.md](../../../extensions/h1-runtime/health.md)).
Models and animations come from [models.md](models.md); the Halo 2 object
family is [objects.md](../../../formats/tags/objects.md), collision
[collision.md](../../../formats/tags/collision.md). Building the tags is
[objects-build.md](objects-build.md) and
[objects-build-weapons.md](objects-build-weapons.md); tests are
[objects-tests.md](objects-tests.md). No map bytes, tag dumps or extracted
assets are in the repository: unit tests use invented data, the `#[ignore]`
tests read the discs and print counts, names and values only.

## Evidence labels

| Label | Meaning |
|---|---|
| **V1** | checked on every object tag of the 13 Halo 1 Xbox multiplayer maps by `every_object_tag_on_every_multiplayer_map_reads`: 195 `weap`, 208 `proj`, 182 `eqip`, 26 `bipd`, 39 `vehi`, 364 `coll`, 39 `phys`, and the references of 4,137 `effe`, 858 `jpt!`, 4,110 `snd!`, 104 `cont`, 391 `ligh` (type matches group, reference groups, `CollisionBsp::validate`, indices in range, sane masses and radii) |
| **V2** | the value pattern on retail Halo 2 tags (Coagulation): the field is nonzero exactly where the SMG, magnum, plasma rifle or grenades need it |
| **S** | field order and meaning unverified, placed by the data |
| **E** | engine code ([objects.md](../../../formats/tags/objects.md)) |
| **Design** | a choice made here |

## Source widgets

51 antenna, 175 light-volume, 15 lightning, 13 cloth and 8 sword-glow
references, and one volume on a10's beam emitter. The ignored
`every_retail_widget_reaches_its_owner` follows each source occurrence
through the converter to its destination block, tag, group and marker.

| Widget | Halo 1 | Halo 2 target | How it is built |
|---|---|---|---|
| Antenna | three vehicle antennas, same vertex layout on both discs | `ant!` from object `+0x9c` (table `0x467498`, creation `0x115da0`) | relocates marker, bitmap, point physics and every vertex; 20-segment limit leaves room for the terminal joint |
| Light volume | spacing, then axial distance, radius, colour, opacity (`0x97d10..0x97e6a`) | `MGS2` queued after the owner's marker and primary scale (`0x41a24..0x41b91`) | sample coordinates and curves written into the definition; a null source image selects the glow bitmap (H1 `0x64495`) |
| Sword glow | five markers ordered by forward alignment (`0x99420`); sprites placed by `0x98ac0`, `0x98ce0`, `0x98340` | one volume attachment per glow, naming its marker group and sprite bitmap; marker queue `0x1e392` | the context-only glow hook at the volume submission (`0x4f792`) reads consecutive marker frames and writes the orbiting sprites into the sample array; the random sequence uses the owner and tag datums |
| Lightning | `elec` | `tdtl` widget, one layer per bolt, one attachment per marker, in order (queue `0x429a0`, ribbon `0x51648`) | displacement curve carries jitter, width, colour, break flag, subdivision depth; the renderer interpolates endpoints over recursively displaced midpoints (H1 `0x96de0..0x97332`); blend equation from H1 `0x7f4e0` |
| Multiplayer flag | 16 x 13 cloth grid, two mast pins | two `clwd` panels of 112 vertices sharing the middle 16 (H2 holds 128 per datum; pins at `0x1171a0..0x1173ae`; solve and normals `0x1168a0`) | panels share seam positions, velocities, normals; integration uses H1 point mass, buoyancy, drag and the three-impact sweep (`0x9a56d`, `0x80970..0x80b5a`); friction at `+0x24`, restitution at `+0x2c`; shader chosen by objective team (`0x116ac0`, H1 `0x9a92e`) |

## Reading Halo 1

References are 16 bytes (group, name address, name length, datum); blocks
are 12 (count, address, unused). A group's root size is where its first
child block starts (V1).

**`refs::scan`** reads references without a layout: a 16-byte run is a
reference when its datum names a tag of that group (or a child group) and
its name address is that tag's name, or when it is a null reference of a
group the map uses. It reads `effe`, `jpt!`, `snd!`, `cont` and `ligh`
(references only). Many null references in cache files have a zero group
word and are not found; the typed readers read nulls by offset.

### `obje` (`0x17c`), shared

| Offset | Field | Evidence |
|---|---|---|
| `00` | u16 object type: bipd, vehi, weap, eqip, garb, proj, scen, mach, ctrl, lifi, plac, ssce | V1 |
| `02` | u16 flags | S |
| `04` / `08` | f32 bounding radius / f32x3 offset | S, V1 |
| `28` / `38` / `70` / `80` | `mode` / `antr` / `coll` / `phys` | V1 |
| `90` / `a0` | modifier shader / creation effect | S |
| `140` `14c` `158` `164` `170` | attachments (`0x48`, reference at `+0`), widgets (`0x20`), functions, change colours, predicted resources | S, V1 |

`item` (`0x17c..0x308`): `248` material effects, `258` collision sound,
`2e8` detonating effect, `2f8` detonation effect (V1: groups).

### `weap` (root `0x508`)

| Offset | Field | Evidence |
|---|---|---|
| `308` / `30c` | u32 flags / label `char[32]`, the weapon type the units' graphs animate it by (`ar` `hp` `sg` `pr` `rl` `sr` `pp` `ne` `ft`; `cg` `cannon` `gun` on vehicle guns) | S; V1 |
| `330`..`336` | u16 A to D: 2 primary ammunition, 12 illumination, 14 integrated light | Design (assault rifle 14, 2, 12, 0) |
| `338` / `33c` | f32 ready time / ready effect | S, V1 |
| `34c`..`360` | heat recovery threshold, overheated threshold, detonation threshold, detonation fraction, heat loss per second, illumination | S; V1 (plasma rifle set, assault rifle zero) |
| `374` `384` | overheated, detonation effects | S |
| `394` `3a4` | melee damage, melee response (`jpt!`) | V1 |
| `3bc` | actor firing parameters (`actv`) | V1 |
| `3da` / `3dc` | i16 magnification levels / f32x2 range | V1 (zooming weapons only) |
| `3e4`..`3f4` | `cone_angle`, `cone_range`, `pull_angle`, `pull_range`, `bend_angle` (H2 `weap +0x208..+0x218` order) | S, V1 |
| `418` `41c` `420` `430` | light power on/off time and effects | S, V1 |
| `45c` `46c` | first-person model, its animations | V1 |
| `480` / `490` `4a0` `4b0` | HUD (`wphi`) / pickup, zoom in, zoom out sounds | V1 |
| `4e2` | i16 weapon type | S |
| `4e4` `4f0` `4fc` | predicted resources, magazines (`0x70`), triggers (`0x114`) | V1 |

**Magazine (`0x70`):** `04` i16 rounds recharged, `06` total initial, `08`
total maximum, `0a` loaded maximum, `14` f32 reload time, `18` i16 rounds
reloaded, `1c` f32 chamber time, `38` reloading effect, `48` chambering
effect, `64` magazine objects (`0x1c`: i16 rounds, `+0xc` `eqip`). V1.

**Trigger (`0x114`):** `04` f32x2 rounds per second, `0c`/`10`
acceleration and deceleration time, `20` i16 magazine, `22` rounds per
shot, `24` minimum rounds loaded, `26` rounds between tracers, `2e` firing
noise, `38`/`3c` error acceleration and deceleration time, `50` charging
effect, `6c` i16 distribution function, `6e` i16 projectiles per shot,
`70` distribution angle, `78` minimum error, `7c` f32x2 error angle, `84`
first-person offset, `94` projectile (V1: a `proj` on every trigger with
one), `b8` heat per round, `108` firing effects (`0x84`). S otherwise.

**Firing effect (`0x84`, `h1::FiringEffect`):** `00`/`02` i16 shot count
lower and upper, `24` firing, `34` misfire, `44` empty effect (an `effe`, or
a bare `snd!`: the plasma rifle's on a10), `54` firing, `64` misfire, `74`
empty damage (`jpt!`). V on every map
(`weapon_sounds_disc::halo1_firing_effect_layout`), names S. A `snd!` stays a
sound in Halo 2's slot, which takes either group. A shot plays the firing
effect, whose `snd!` parts are the fire sound; the converted weapon names
Halo 1's ([tag-definitions.md](../../../formats/tags/tag-definitions.md),
"What a shot and a reload play").

### Weapon effects and sounds

Every effect and sound a converted weapon plays is Halo 1's. A slot Halo 1
leaves empty stays empty (the engine skips a null datum at each read below),
never the Halo 2 counterpart's: keeping it would play the SMG's ready effect
when the assault rifle is drawn. A Halo 1 slot may name a `snd!` or an
`effe`; each converts by the group of the tag it names
(`Converter::weapon_slot`). The melee damage (`+0x1bc..+0x1f4`), firing
damage and material effects (`item +0xf4`) are the counterpart's.

Halo 2 offsets are V from the groups and names on every retail weapon of
Coagulation (`h2 object coagulation <weapon>`), E where an engine read is
cited. Every root and item offset is typed in `tags::object::layouts`
(`ITEM`, `WEAP`) as a reference of its group, checked on every disc map, so
S rows are S for the name only. The schema found only the slots some retail
weapon fills; the rest (`+0x17c`, `+0x244`, `+0x24c`, the item's three, the
magazine's `+0x44`) are references by `infer::ENGINE_REFS`, so a converted
tag in them is moved as a tag, not bytes
([tag-schema.md](../../../formats/tags/tag-schema.md), step 10).

| Halo 2 | Halo 1 | Field | Evidence |
|---|---|---|---|
| `weap +0x140` | `+0x33c` | ready effect | V: `needler\ready`, `energy_blade\blade_activate_fp` |
| `weap +0x16c` | `+0x374` | overheated effect | V: plasma pistol, plasma rifle, ghost; E `0x000cf12c` reads `+0x170` when the overheated bit is set |
| `weap +0x17c` | `+0x384` | detonation effect | S: `effe` group words, then `jpt!` at `+0x184`; E `0x000cf19f` reads `+0x180` |
| `weap +0x244`, `+0x24c` | `+0x420`, `+0x430` | light power-on, power-off effect | S: `effe` group words, Halo 1's order |
| `weap +0x264` | `+0x490` | pickup sound | V: `smg_ammo`, `magnum_ammo`, ...; E `0x000a009a` plays `+0x268` (via `0x001896c0`) when the picked-up object is a weapon |
| `weap +0x26c`, `+0x274` | `+0x4a0`, `+0x4b0` | zoom in, zoom out sound | V: `sniper_rifle\zoom_in`, `zoom_out`; E `0x000c5ba8` (`+0x270`), `0x000c5ba0` (`+0x278`), by magnification levels (`+0x1fe`); without a weapon definition the globals' zoom sounds play |
| `item +0xfc` | `item +0x258` | collision sound | S: `snd!` group words |
| `item +0x11c`, `+0x124` | `+0x2e8`, `+0x2f8` | detonating, detonation effect | S: `effe` group words |
| magazine `+0x34`, `+0x44` | magazine `+0x38`, `+0x48` | reloading, chambering effect | V (`+0x34`, the SMG's); S (`+0x44`, between two `jpt!` group words) |

Halo 1's reload, ready and other first-person sounds are on the animations,
not the weapon ([models.md](models.md), "Animation sounds").

### `proj` (root `0x24c`)

| Offset | Field | Evidence |
|---|---|---|
| `17c` / `180` / `182` | u32 flags / i16 detonation timer starts / impact noise | S |
| `18c` / `1ac` | super detonation / effect | V1 |
| `19c`..`1a8` | AI perception radius, collision radius, arming time, danger radius | S, V1 (grenades) |
| `1bc` | f32x2 timer | S |
| `1c4` / `1c8` | minimum velocity / maximum range | S, V1 (equal to the H2 template's on bullets) |
| `1cc` `1d0` `1d8` `1dc` | air gravity scale, air damage range, water gravity scale, water damage range | S, V1. Both gravity scales are written times `GRAVITY_RATIO` (`arsenal::PROJECTILE_GRAVITY`), so arcs and bullet drop are Halo 1's under Halo 2's gravity (`projectile_gravity_keeps_halo1s_arc`) |
| `1e4` `1e8` `1ec` | initial velocity, final velocity, guided angular velocity, **per tick** | S; V1 (bullet values are a thirtieth of a plausible per-second speed) |
| `1f0` `1f4` `204` `214` `224` | i16 detonation noise, detonation started, flyby sound, attached detonation damage, impact damage | V1 |
| `240` | material responses (`0xa0`, 33 on every projectile) | V1 |

### `eqip` (root `0x3b0`)

`308` i16 powerup type (0 none, 1 double speed, 2 overshield, 3 active
camouflage, 4 full-spectrum vision, **5 health**, 6 grenade), `30a` i16
grenade type, `30c` f32 powerup time, `310` pickup sound. V1 (health pack is
type 5 with a positive time; grenades are type 6).

### `coll` (root `0x298`) and `phys` (root `0x80`)

| Offset | Field | Evidence |
|---|---|---|
| `coll 08` / `cc` | f32 maximum body / shield vitality | V1 (cyborg) |
| `234` | materials (`0x48`: name at `+0`, u16 type at `+0x24`, an index in `arsenal::MATERIALS` order) | V1 (Blood Gulch: boulders stone 2, trees wood 4, cyborg armor 21, warthog rubber 8, metal 7, glass 9) |
| `240` | regions (`0x54`): name, `+0x38` destroyed effect, `+0x48` permutations (`0x20`, a name) | V1 |
| `24c` | modifiers (`0x34`), counted only | S |
| `280` | pathfinding spheres (`0x20`): i16 node, `+0x10` centre, `+0x1c` radius | V1 |
| `28c` | nodes (`0x40`): name, `+0x20` i16 region, `+0x22` parent, `+0x24` next sibling, `+0x26` first child, `+0x34` BSPs (`0x60`) | V1 (every BSP validates) |
| `phys 08` `0c` `18` `1c` | mass, centre of mass, density, gravity scale | V1 |
| `50` `5c` `68` `74` | moments, inertia matrices (2 x `0x24`), powered mass points (`0x80`), mass points (`0x80`: name, `+0x20` powered point, `+0x22` model node, `+0x2c` mass, `+0x34` density, `+0x38` position, `+0x68` radius) | V1 |

A node's BSP `i` belongs to permutation `i` of its region (V1).
`bipd`, `vehi` and `scen` are read as the `obje` header plus every reference
(`refs::scan`); their tuning is under "What's left".

### Effects, particles and contrails

| Source | Becomes | How |
|---|---|---|
| `effe`, attachments | `h1::Effect`, `h1::attachments` | layout in [tag-definitions.md](../../../formats/tags/tag-definitions.md), "Effects from definitions" |
| `part` (root `0x164`) | `prt3` | `h1objects::particles::H1Particle`, `Converter::particle`: stem by the blend function at `+0xda` (0 alpha blend, 3 additive, 6 maximum, 7 alpha-multiply-add); bitmap `+0x4` as `alpha_map_texture` with the compiled shader built from the stem ([tag-definitions.md](../../../formats/tags/tag-definitions.md), "The compiled particle shader"); sprite sequences `+0x98` first, `+0x9a`/`+0x9c` counts; effects `+0x48`, `+0x58`. Properties, input mask, vertex shader, quad and UV window are the base's static particle (white, opaque, unit size, unrotated, first sprite). Lifespan, fade, radius, frame animation and physics are emitter-side in Halo 2. Blend 6 takes the RGB maximum; glass breakable and glass death sample a moving secondary texture; blend 7 ice adds the tinted sprite, attenuating the scene by one minus sprite alpha x mask alpha x particle opacity x fog visibility |
| effect particle (event `+0x38`, `0xe8`) | one particle system per event emitter | `particles::effect_particles`, `particle_system`, `Converter::effect_particle_systems`; emitter slots in [effects.md](../../../formats/tags/effects.md), "Emitter" |
| `pctl` | particle systems of the event, after its own particles | `particles::particle_system_types`, `Converter::particle_system_states` |
| `cont` (root `0x144`) | `cont` | `h1objects::particles::H1Contrail`, span for span (V: sniper, needler, plasma contrails of both games word for word, `contrail_survey`); spans `particles::CONT_SPANS`, `CONT_POINT_SPANS`; layout in [tag-definitions.md](../../../formats/tags/tag-definitions.md), "Particles and contrails" |

**Effect particle record** (V, `halo1_effect_particle_survey`): `+0x8`
location, `+0x54` the `part`, `+0x6c`/`+0x6e` count bounds, `+0x70`
distribution radius, `+0x84` velocity bounds, `+0x8c` velocity cone
(radians), `+0x90` angular velocity bounds, `+0xa0` radius bounds,
`+0xb0`/`+0xc0` tint bounds (alpha, red, green, blue), `+0xe0`/`+0xe4`
scale words.

- Count: the engine spawns `rate x 30 x dt` per step (E, tick length
  `[0x510c54]+4` cut to the event's remaining time), so the rate is Halo 1's
  count over 30 times the event's duration, floored at a tick. Halo 1
  creates the count at once; over a longer event Halo 2 spreads it.
- Lifespan (the `part`'s), speed, cone (degrees), size (twice the radius,
  unproven), tint (packed ARGB, unproven) and alpha are Halo 1's midpoints,
  as constants. Words no slot names are the base's most common
  (`EmitterRole`).
- Not carried: distribution radius, relative direction and offset, angular
  velocity, the `part`'s physics (`pmov` null), the scale words. A particle
  whose collision or death effect leads back to the effect being converted
  is left out.

**`pctl` layout** (V, all 28 distinct tags, `halo1_pctl_structure_survey`):
`0x68` root (`+0x38` point physics, `+0x48` update physics, `+0x50` 4-byte
constants, `+0x5c` particle types of `0x80`). A type: `+0x0` name, `+0x24`
initial count, `+0x2c` radius, `+0x54` creation physics (0, 1, 2), `+0x5c`
its constants, `+0x68` system states (`0xc0`), `+0x74` particle states
(`0x178`). A particle state: `+0x0` name, `+0x20` duration, `+0x28`
transition bounds, `+0x30` bitmap, `+0x40` sequence index, `+0x48` radius
bounds, `+0x58` rotation rate bounds, `+0x60`/`+0x70` colour bounds, `+0x84`
point physics, from `+0xdc` the `part`'s shader words (`+0xe2` blend: 298
fire states 3, 104 smoke states 0). Each lasting particle state becomes its
own system (`prt3` built as from a `part`), all created with the part: the
type's initial count, duration plus transition as lifespan, its radius and
colour. Halo 1 moves each particle through the states in order; here every
state's particles appear at once, still, at the part's location. Not
carried: state sequence, creation physics and constants (no proven meaning),
system states, rotation rate.

**Contrails.** Halo 2 effect parts never name a `cont` (the part groups on
the disc are `deca`, `snd!`, `obje`, `ligh`, `lens`, `jpt!`, `MGS2`,
`tdtl`), so contrails are object attachments: a Halo 1 attachment naming one
converts it (`Converter::contrail`), on vehicles with the other attachments
and on rebuilt projectiles, whose attachment block is replaced by Halo 1's
when any converts. A point's authored physics reference names its rebuilt
`pphy`, carrying flags, mass, buoyancy, density, drag, friction and
restitution.

### Light fixture placements (Built)

H1's fixture descriptor (`0x1fca28`) selects scenario `+0x2c4`, stride
`0x58`; its constructor (`0x118e00`) copies placement RGB at `+0x30` and
intensity at `+0x3c` into the live fixture. Each fixture becomes a machine
with its original marker attachments. An authored tuple selects a rebuilt
light variant with that RGB at both colour endpoints and that intensity at
both brightness endpoints (Halo 2's `0xc0dc9` reads those fields); a zero
tuple uses the fixture's own attached light. The retail maps hold 886
placements: b30 has all 42 authored tuples, Carousel, Damnation and Rat Race
add 46 multiplayer placements, and both multiplayer asset variants install
their fixture machines and palette into the fresh scenario. Checked by
`flares_disc::every_flare_debris_and_fixture_converts` and
`model_shaders_disc::b30_fixtures_select_their_own_base_and_reflection_mask`.

### Object attachments

Every converted object kind carries Halo 1's `obje +0x140` attachments;
Halo 2's dispatcher (`0x000bed2a`) creates lights, effects, contrails and
looping sounds. Tags and marker names are Halo 1's, scales name the
converted object functions, light fixtures use the same path, and the
change-colour selector is translated to the object's colour slots (Halo 2's
effect updater skips slot 0, `0x00179610`).

| Case | Result |
|---|---|
| source function lacks a supported curve or engine input | stays unconverted, reason in the report; H1's additive flag (`0x8c06d..0x8c088`) and a turn-off by an unconverted function (`0x8c050..0x8c06b`) are such cases |
| scale names an output with no converted function, or none | the conversion fails with attachment, marker, output and reason (`functions::primary_scale`): an empty Halo 2 scale would run it at one |
| input with no Halo 2 import | fails naming object type and source (`input 3 (unit source 7) has no Halo 2 import`, `functions::input_source`); a device change colour bound to it fails the same way |
| `pctl` attachment | Halo 2 does not dispatch it: each emitting type becomes an attached `effe` (source marker as location, optional burst, native emitter events). H1 reads emission rate per second (`pctl` state `+0x58`, E `0x0010f6a5`), H2 per tick (`0x00247100`); durations, transitions and loop mode are H1's, evaluated over native event time |

Attachment physics: the native emitter inherits the owner's motion; its
birth hook (`0x00249170`) uses the source's radial scatter or directional
kick (H1 `0x0010f2d0`, `0x0010f150`). Each state's `pphy` supplies mass,
collision radius scale, air and liquid drag, buoyancy, friction and rebound.
A marked native `pmov` stage keeps Halo 2's collision sweep and bounce
(`0x002b9060`); the movement hook applies H1's point forces first
(`0x00080720`), choosing coefficients from the active BSP's liquid plane,
and applies the type's death flags.

Minimum-population clock: each native phase carries the source minimum
(including transition endpoints and the attachment-scale flag). After Halo 2
steps its emitters (`0x00179020`), the clock shortens the remaining phase
time to 30% when the live count is below it, as H1 does at `0x0010f928`. The
hook counts the largest surviving stream per phase plus surviving streams of
earlier phases, so the count can differ from H1's sequential particles.

Checks: on a30 the entry pod's `burn` marker carries `burning big debris`,
starting at zero and emitting 30 per second (V);
`effects_disc::entry_lifepod_burns_at_its_halo1_marker_and_rate` checks
marker, loop, states, rate, minimum population and collision curves;
`placed_object_builders_keep_halo1_attachments` checks paths across kinds.

## Building Halo 2 tags

The build sections live in [objects-build.md](objects-build.md) and
[objects-build-weapons.md](objects-build-weapons.md); the headings below are
cited by code comments.

### Building Halo 2 tags (Design)

[objects-build.md](objects-build.md#building-halo-2-tags-design): templates,
vehicles, functions, model chain, collision.

### Collision for Havok

[objects-build.md](objects-build.md#collision-for-havok-bsp-physics): BSP
physics slots, shared blocks, scenery merged into the level's collision.

### Firing a rebuilt weapon

[objects-build.md](objects-build.md#firing-a-rebuilt-weapon): barrels,
spread, projectile speed.

### Weapon class and type

[objects-build-weapons.md](objects-build-weapons.md#weapon-class-and-type-weap-0x288-0x28c-built).

### Change colours

[objects-build-weapons.md](objects-build-weapons.md#change-colours-obje-0xac-built).

### Cut-out model shaders

[objects-build-weapons.md](objects-build-weapons.md#cut-out-model-shaders-built).

## API

```rust
use h1objects::{base::Base, convert::Converter};

let mut h2 = map::Map::from_reader(base_bytes)?;          // e.g. coagulation
let base = Base::read(&mut h2)?;
let mut conv = Converter::new(&h1_map, &base);
let weap = conv.object(h1_map.find(h1map::Group::new(b"weap"), "weapons\\assault rifle\\assault rifle").unwrap())?;
let tree = conv.tree;                                      // tags + per-object reports
let mut set = map::build::TagSet::from_map(&mut h2)?;
let ids = tree.install_over(&mut set, &donor_slots)?;      // or tree.install(&mut set) on an unpinned set
```

| Call | Does |
|---|---|
| `h1::{Weapon, Projectile, Equipment, Unit, Collision, Physics}::read(map, tag)`, `h1::H1Object::read`, `refs::scan` | read a tag |
| `Converter::object(tag)` | converts an object and its projectiles, model, collision and animations (each once) into `Converter::tree`, a `Tree` of `(name, h1_assets::models::Converted)` with placeholder cross references (`convert::local(k)`) |
| `coll::convert_collision(&Collision, bsp_physics)` -> `(Converted, CollisionReport)`; `coll::bsp_mopp`, `coll::bsp_box` | collision for an object, or one BSP |
| `query::{locate, ray}` (`query::Tree` over `tags::collision::Bsp` and `h1map::bsp::CollisionBsp`) | the 3D tree's answer for a point (leaf or solid) and the first solid point along a segment, on either game's BSP |
| `Tree::install(set)` | adds slots (fine on a `TagSet::new`) |
| `Tree::install_over(set, donors)` | reuses existing slots: a pinned base cannot grow its tag index (`TagSet::build` refuses), so tags take over slots the converted map no longer uses; a pinned donor's bytes stay as unowned metadata so shared blocks stay valid. The proof uses Coagulation's 86 `scenarios\` bitmaps for its 52 tags |

Stopgap references (a retail effect, sound, damage effect, HUD or `phmo`
kept from a template) are listed per object in `ObjectReport::stopgaps`.
Campaign bases have no multiplayer biped or powerups: each Halo 1 tag tries
every matching template row in table order (`template_candidates`) and takes
the first the base holds, so the biped falls back to
`objects\characters\masterchief\masterchief` and the health pack to the frag
grenade (powerup type and time stay Halo 1's;
[campaign.md](../campaign/campaign.md) §9 converts a30 onto Delta Halo this
way).

Tests: [objects-tests.md](objects-tests.md#tests).

## What's left

| Item | State | Where |
|---|---|---|
| Ghost seat has no entry marker | entry is the vehicle origin with H2's 60 degree / 1.25 m limits; H1 boards from the side | `rebuild::TURRET_SEAT_ROLE`, `SEAT_ENTRY_FIELDS`; [objects-build.md](objects-build.md#building-halo-2-tags-design) |
| Weapons lie detached in the world while their unit is seated | open (2026-12-05 play test) | seated unit's weapon attach; [rebuild-vehicles.md](rebuild-vehicles.md) |
| Vitality and damage modifiers | no Halo 2 home: `coll` body and shield vitality stay out; the template's damage info stays (`hlmt` damage layout not reviewed) | `coll +08`, `+cc` |
| Unit and vehicle tuning | vehicles use H1 seat data and mass points on the counterpart's drive ([role-audit.md](role-audit.md#native-engine-fields)); `bipd` tuning not read | `rebuild::DRIVE_COUNTERPARTS` |
| Weapon ready time, chamber time, charging (plasma pistol); scope masks | not converted; the weapon panel and crosshairs are in [hud.md](../../../extensions/h1-runtime/hud.md#weapon-huds) | `weap +338` |
| Projectile material responses, non-health powerup and grenade type values | the template's | `proj +240`, `eqip +308` |
| Grenade throwing | the converted grenade projectiles are built; `h1convert::globals` writes the globals' grenade block | `crates/tools/h1convert/src/globals.rs` |
| Particles and `pctl` | every state at once and still; spawn count over an event, size factor, packed tint, null `pmov`, base role words need a game run to see whether explosions read as explosions | `particles::particle_system_types` |
| Contrails | H1 spans as H2's (flags, root's zeroed `+0x3c..+0x60`), points with source `pphy` physics unverified in play | `Converter::contrail` |
| Engine accepts `hlmt` with no variants, renamed regions, template damage info naming regions the model lacks | needs a game run | `convert::region_map` |
| Borrowed `phmo`s against H1 skeletons | node counts and names differ, bodies may attach to the wrong nodes or none | `convert::TEMPLATES` |
| S offsets (heat, magazine, barrel, projectile), the per-tick to per-second factor | meaning unproven; maximum range 0 on the plasma bolt under H2 physics | tables above |
| `coll` BSP leading word as a node index; H1 material names as H2 materials | the global material table does not know them | `coll::convert_collision` |
| Havok bodies bounce off scenery; player stops at boulders and crates | scenery collision is merged into the level's ([objects-build.md](objects-build.md#collision-for-havok-bsp-physics)); the object code that adds slots-only scenery shapes (built by `0x00246c60` from `0x002122b0`) is not found | [notes/objects.md](../notes/objects.md) |
| Rebuilt shotgun and assault rifle firing, ammunition digits, cyborg hit and aim | need a play check | [objects-build.md](objects-build.md#firing-a-rebuilt-weapon) |
| Template seats, turrets (H2's warthog gunner is a separate turret vehicle), animation names against the converted `jmad` | need a game run | [rebuild-vehicles.md](rebuild-vehicles.md) |
