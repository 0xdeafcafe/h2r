# Halo 1 sandbox objects as Halo 2 tags (`crates/games/h1-objects`)

Status: **Built.** `h1-objects` reads every Halo 1 Xbox object tag on the 13
multiplayer maps and builds Halo 1's objects (Blood Gulch's arsenal, the
campaign levels' objects) as Halo 2 tags. Built tags read back through
`crates/formats/tags` and the converted maps load in the game.
Field layouts, XBE addresses and per-map counts: [reference](notes/2026-12-05-objects-reference.md).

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
Halo 1's health is kept ([health.md](../../h1-runtime/health.md)).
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

Detail and evidence: [reference](notes/2026-12-05-objects-reference.md#source-widgets).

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

Field layouts and evidence, by group: [`obje`](notes/2026-12-05-objects-reference.md#obje-0x17c-shared), [`weap`](notes/2026-12-05-objects-reference.md#weap-root-0x508), [`proj`](notes/2026-12-05-objects-reference.md#proj-root-0x24c), [`eqip`](notes/2026-12-05-objects-reference.md#eqip-root-0x3b0), [`coll` and `phys`](notes/2026-12-05-objects-reference.md#coll-root-0x298-and-phys-root-0x80).

### Weapon effects and sounds

Every effect and sound a converted weapon plays is Halo 1's. A slot Halo 1
leaves empty stays empty (the engine skips a null datum at each read below),
never the Halo 2 counterpart's: keeping it would play the SMG's ready effect
when the assault rifle is drawn. A Halo 1 slot may name a `snd!` or an
`effe`; each converts by the group of the tag it names
(`Converter::weapon_slot`). The melee damage (`+0x1bc..+0x1f4`), firing
damage and material effects (`item +0xf4`) are the counterpart's.

A converted weapon's melee reach is Halo 1's. Halo 1's strike (`0x43af0`)
casts a 5 by 5 grid of rays from the head marker, each the aim times 0.8 plus
the grid step times 0.1 (`0x1f0bcc`, `0x1f0ac4`); the reach is code, not a
`weap` field. Halo 2's strike (`0xcf3d0`) casts the same grid from the
weapon's `damage_pyramid_angles` and `damage_pyramid_depth` (`+0x1b0`,
`+0x1b8`), so `arsenal::melee_reach` writes angles of 0.2 (half an angle is
the step) and a depth of 0.8. Left at the definition default (depth 0) every
ray is empty, and a Halo 2 unit with a Halo 1 weapon hits only a target that
already holds its start point. The magnetism and throttle words stay zero:
they pick Halo 2's lunge target, and Halo 1 has no lunge.

Detail and evidence: [reference](notes/2026-12-05-objects-reference.md#weapon-effects-and-sounds).

### Effects, particles and contrails

| Source | Becomes | How |
|---|---|---|
| `effe`, attachments | `h1::Effect`, `h1::attachments` | layout in [tag-definitions.md](../../../formats/tags/tag-definitions.md), "Effects from definitions" |
| `part` (root `0x164`) | `prt3` | `h1_objects::particles::H1Particle`, `Converter::particle`: stem by the blend function at `+0xda` (0 alpha blend, 3 additive, 6 maximum, 7 alpha-multiply-add); bitmap `+0x4` as `alpha_map_texture` with the compiled shader built from the stem ([tag-definitions.md](../../../formats/tags/tag-definitions.md), "The compiled particle shader"); sprite sequences `+0x98` first, `+0x9a`/`+0x9c` counts; effects `+0x48`, `+0x58`. Properties, input mask, vertex shader, quad and UV window are the base's static particle (white, opaque, unrotated, first sprite); the size is the first sprite's share of the particle over its radius animation, and flag 0x200 is `part` flag 0x10 (dies at rest; [rebuild-effects.md](rebuild-effects.md#particle-size)). Lifespan, fade, radius, frame animation and physics are emitter-side in Halo 2. Blend 6 takes the RGB maximum; glass breakable and glass death sample a moving secondary texture; blend 7 ice adds the tinted sprite, attenuating the scene by one minus sprite alpha x mask alpha x particle opacity x fog visibility |
| effect particle (event `+0x38`, `0xe8`) | one particle system per event emitter | `particles::effect_particles`, `particle_system`, `Converter::effect_particle_systems`; emitter slots in [effects.md](../../../formats/tags/effects.md), "Emitter" |
| `pctl` | particle systems of the event, after its own particles | `particles::particle_system_types`, `Converter::particle_system_states` |
| `cont` (root `0x144`) | `cont` | `h1_objects::particles::H1Contrail`, span for span (V: sniper, needler, plasma contrails of both games word for word, `contrail_survey`); spans `particles::CONT_SPANS`, `CONT_POINT_SPANS`; layout in [tag-definitions.md](../../../formats/tags/tag-definitions.md), "Particles and contrails" |

Effect particle, `pctl` and contrail layouts and rules: [reference](notes/2026-12-05-objects-reference.md#effects-particles-and-contrails).

### Light fixture placements (Built)

Each fixture becomes a machine with its original marker attachments. An authored colour and intensity tuple selects a rebuilt light variant, a zero tuple the fixture's own attached light. A fixture with no attached light (Death Island's `light fixture wall2`) converts as its machine, tuple unused, as Halo 1 draws it. Addresses, placement counts and checks: [reference](notes/2026-12-05-objects-reference.md#light-fixture-placements-built).

### Object attachments

Every converted object kind carries Halo 1's `obje +0x140` attachments;
Halo 2's dispatcher (`0x000bed2a`) creates lights, effects, contrails and
looping sounds. Tags and marker names are Halo 1's, scales name the
converted object functions, light fixtures use the same path, and the
change-colour selector is translated to the object's colour slots (Halo 2's
effect updater skips slot 0, `0x00179610`).

| Case | Result |
|---|---|
| source function lacks a supported curve or engine input | stays unconverted, reason in the report; H1's additive flag (`0x8c06d..0x8c088`) and a turn-off by a function whose active bit no Halo 2 handler answers (`0x8c050..0x8c06b`, `functions::turn_off_import`) are such cases |
| scale names an output with no converted function, or none | the conversion fails with attachment, marker, output and reason (`functions::primary_scale`): an empty Halo 2 scale would run it at one |
| input with no Halo 2 import | fails naming object type and source (`input 3 (unit source 7) has no Halo 2 import`, `functions::input_source`); a device change colour bound to it fails the same way |
| `pctl` attachment | Halo 2 does not dispatch it: each emitting type becomes an attached `effe` (source marker as location, optional burst, native emitter events). H1 reads emission rate per second (`pctl` state `+0x58`, E `0x0010f6a5`), H2 per tick (`0x00247100`); durations, transitions and loop mode are H1's, evaluated over native event time |

Attachment physics, the minimum-population clock and the a30 checks: [reference](notes/2026-12-05-objects-reference.md#object-attachments).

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
use h1_objects::{base::Base, convert::Converter};

let mut h2 = map::Map::from_reader(base_bytes)?;          // e.g. coagulation
let base = Base::read(&mut h2)?;
let mut conv = Converter::new(&h1-map, &base);
let weap = conv.object(h1-map.find(h1_map::Group::new(b"weap"), "weapons\\assault rifle\\assault rifle").unwrap())?;
let tree = conv.tree;                                      // tags + per-object reports
let mut set = map::build::TagSet::from_map(&mut h2)?;
let ids = tree.install_over(&mut set, &donor_slots)?;      // or tree.install(&mut set) on an unpinned set
```

| Call | Does |
|---|---|
| `h1::{Weapon, Projectile, Equipment, Unit, Collision, Physics}::read(map, tag)`, `h1::H1Object::read`, `refs::scan` | read a tag |
| `Converter::object(tag)` | converts an object and its projectiles, model, collision and animations (each once) into `Converter::tree`, a `Tree` of `(name, map::converted::Converted)` with placeholder cross references (`convert::local(k)`) |
| `coll::convert_collision(&Collision, bsp_physics)` -> `(Converted, CollisionReport)`; `coll::bsp_mopp`, `coll::bsp_box` | collision for an object, or one BSP |
| `query::{locate, ray}` (`query::Tree` over `tags::collision::Bsp` and `h1_map::bsp::CollisionBsp`) | the 3D tree's answer for a point (leaf or solid) and the first solid point along a segment, on either game's BSP |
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
| Weapons lie detached in the world while their unit is seated | open (2026-12-05 play test) | seated unit's weapon attach; [rebuild-vehicles.md](rebuild-vehicles.md) |
| Vitality and damage modifiers | no Halo 2 home: `coll` body and shield vitality stay out of vehicles (a rebuilt vehicle's model holds one damage info, body vitality 1e9 and "cannot die from damage", so `object_new` sets its health fraction to 1.0: with none Halo 2's AI behaviour `0x1bc2a0` takes riders out of a driverless vehicle, `rebuild::model_undamaged`); a biped's are written; the template's damage info stays (`hlmt` damage layout not reviewed) | `coll +08`, `+cc` |
| Unit and vehicle tuning | vehicles move by Halo 1's step from the `h1mv` entry ([physics.md](../physics.md)); seat prompts and roles are the counterpart's ([role-audit.md](role-audit.md#native-engine-fields)) | `rebuild::SEAT_COUNTERPARTS` |
| Weapon ready time, chamber time; scope masks (charging, the plasma pistol's, is converted: [firing](objects-build.md#firing-a-rebuilt-weapon)) | not converted; the weapon panel and crosshairs are in [hud.md](../../h1-runtime/hud.md#weapon-huds) | `weap +338` |
| Projectile material responses, non-health powerup and grenade type values | the template's | `proj +240`, `eqip +308` |
| Grenade throwing | the converted grenade projectiles are built; `h1_convert::globals` writes the globals' grenade block | `crates/games/h1-convert/src/globals.rs` |
| Particles and `pctl` | every state at once and still; spawn count over an event, size factor, packed tint, null `pmov`, base role words need a game run to see whether explosions read as explosions | `particles::particle_system_types` |
| Contrails | H1 spans as H2's (flags, root's zeroed `+0x3c..+0x60`), points with source `pphy` physics unverified in play | `Converter::contrail` |
| Engine accepts `hlmt` with no variants, renamed regions, template damage info naming regions the model lacks | needs a game run | `convert::region_map` |
| Borrowed `phmo`s against H1 skeletons | node counts and names differ, bodies may attach to the wrong nodes or none | `convert::TEMPLATES` |
| S offsets (heat, magazine, barrel, projectile), the per-tick to per-second factor | meaning unproven; maximum range 0 on the plasma bolt under H2 physics | tables above |
| `coll` BSP leading word as a node index; H1 material names as H2 materials | the global material table does not know them | `coll::convert_collision` |
| Havok bodies bounce off scenery; player stops at boulders and crates | scenery collision is merged into the level's ([objects-build.md](objects-build.md#collision-for-havok-bsp-physics)); the object code that adds slots-only scenery shapes (built by `0x00246c60` from `0x002122b0`) is not found | [notes/objects.md](../notes/objects.md) |
| Rebuilt shotgun and assault rifle firing, ammunition digits, cyborg hit and aim | need a play check | [objects-build.md](objects-build.md#firing-a-rebuilt-weapon) |
| Template seats, turrets (H2's warthog gunner is a separate turret vehicle), animation names against the converted `jmad` | need a game run | [rebuild-vehicles.md](rebuild-vehicles.md) |
