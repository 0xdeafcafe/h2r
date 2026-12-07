# Rebuilt Halo 1 objects: effects, weapons and particles

Effects, weapons, equipment, projectiles, damage, particles and contrails
from definitions, split from [rebuild.md](rebuild.md). Evidence labels: **E**
engine code, **V** checked on the disc, **D** a choice.
Halo 1 layouts, addresses, counts and proof lists: [reference](notes/2026-12-05-rebuild-effects-reference.md).

| Section |
|---|
| [Effects from definitions (`h1_objects::rebuild::effect`)](#effects-from-definitions-h1_objectsrebuildeffect) |
| [Weapons, equipment, projectiles and damage (`h1_objects::arsenal`)](#weapons-equipment-projectiles-and-damage-h1_objectsarsenal) |
| [Particles and contrails (`prt3`, `cont`)](#particles-and-contrails-prt3-cont) |
| [What's left](#whats-left) |

## Effects from definitions (`h1_objects::rebuild::effect`)

`crates/formats/tag-defs-data/defs/effe.txt` is the Halo 2 `effe` of
[effects.md](../../../formats/tags/effects.md), with `struct property` for the emitters'
sixteen-byte properties. All 805 distinct retail effects on the disc
(14,785 instances) round-trip byte-identical, no pinned values.

The Halo 2 `effe` fields checked on retail and Halo 1's `effe` layout (root, event, part, attachments): [reference](notes/2026-12-05-rebuild-effects-reference.md#effects-from-definitions-h1_objectsrebuildeffect).

`Converter::effect` writes a Halo 1 effect with no retail template:

| Part | From |
|---|---|
| locations | Halo 1's marker names as string IDs |
| events | skip fraction, delay and duration bounds |
| parts | creation medium (D: Halo 1's 1 is "air only", Halo 2's 1 skips the part underwater), location, flags, velocity, cone, angular velocity, radius modifier, scale words, `type_group`, reference |
| part references | sounds via `h1_assets::sounds` (`Converter::sound`, once per sound); projectiles and `garb` via the object converter; lights and decals (below); `jpt!` via `Converter::damage` (a projectile's own primary damage part is left to the projectile, `Converter::effect_after_detonation`); `pctl` into the event's particle systems (`effect_particle_systems`, [Particles](#particles-and-contrails-prt3-cont)); any other group is a named error |
| everything else | definition default (flags, loop event, root unknown words zero; no beams or accelerations) |

**Audio placeholders.** Converted sounds and looping sounds need the map's
sound gestalt (`ugh!`), so a `Tree` holds them apart (`Tree::sounds`,
`Tree::loops`) and tags name them by placeholders (`convert::sound(k)`,
`convert::looping(k)`). `Tree::install_audio` (called by `Tree::install`
after the tree's own tags, so they land in the slots the Halo 1 sandbox's
placements were promised) adds all or none, reusing a sound by path; a
refusal (the gestalt's 16-bit indices) is an error. `install_over` (no new
slots) refuses a tree holding source audio. A placeholder left in a tag with
no sound is a conversion error naming the map and tag, never a null reference.
For the Halo 1 sandbox import, placements name objects and collections by
datum, so sounds go in last: `ObjectTags::install` adds tags alone
(`Tree::install_tags`) and `ObjectTags::after`, run once the collections
are in, adds the sounds and points the tags at them (`Tree::install_audio_for`).

**Attachments.** A rebuilt vehicle's attachments (`obje +0x94`: type and
marker; E `0x000bed2a` builds `ligh`, `lsnd`, `effe` and `cont`) are Halo 1's
looping sounds (`h1_assets::sounds::looping`) and effects at Halo 1's
markers; its `creation_effect` (`obje +0xa0`) is Halo 1's. Lights and
contrails (`Converter::contrail`) attach too. On the ten levels: engine
loops and lights of the warthog, scorpion, banshee, pelican, dropship and
gun turret, and a30's `lifepod_entry` effect and loop. Plain lifepods carry
two lights in Halo 1 and stay quiet.

Tests, counts and what only a game run shows: [reference](notes/2026-12-05-rebuild-effects-reference.md#effects-from-definitions-h1_objectsrebuildeffect).

### Lights (`ligh`)

Halo 1's `ligh` layout (`h1::Light`, `0x160`) with value ranges: [reference](notes/2026-12-05-rebuild-effects-reference.md#lights-ligh).

`rebuild::light` writes, no template: a sphere of Halo 1's radius (radius and
specular radius), or under a half-turn cutoff a frustum (field of view the
cutoff angle, falloff and cutoff distance the radius, stretch 1); the lower
and upper colours as both diffuse and specular colours at the two intensity
bounds; flag bit 3, no shadow; the duration in seconds (ticks over 30, D);
a unity brightness multiplier (E `0x000c0dc9` interpolates colour and a
separate brightness; Halo 1 gives colour directly). The lens flare is set by
`convert_flares::light_with_flare`. All 898 lights on the disc's maps (95
cones) rebuild and read back.

### Decals (`deca`)

`crates/formats/tag-defs-data/defs/deca.txt`: all 157 retail decals round-trip. Halo 1's
`deca` (`h1::Decal`, `0x10c`; V on 270 decals of six maps) holds Halo 2's
fields in the same order: flags (`+0`, the same bits), kind (`+2`, 0 to 3),
next decal (`+8`), radius bounds (`+0x18`), two colours (`+0x34`, `+0x40`),
lifetime and decay time bounds (`+0x78`, `+0x80`, seconds), bitmap
(`+0xd8`), and 16.0 at `+0xfc` (Halo 2's `+0xa4`). Halo 1's layer (`+4`:
primary, secondary, light, alpha tested, water) and framebuffer blend
function (`+0xc0`, `h1::decal_blend`) have one Halo 2 field between them:
the layer, which is the decal's pass mode and so its blend
([native-decals.md](../../../engine/native-render/objects/native-decals.md#effective-render-state)).
`rebuild::decal` writes the fields from Halo 1, the bitmap converted by
`h1_assets::bitmaps`, the next decal converted in turn, and the layer
`rebuild::decal_layer` picks; overlap limit and optional scale take
definition defaults.

| Halo 1 layer | Halo 1 blend | Halo 2 layer (mode) | Halo PC decals (V) | Retail Halo 2 decal of the name (V, Ascension) |
|---|---|---|---|---|
| primary | double multiply | 2 double multiply | burns, chars, bullet holes (108) | `plasma_burn`, `grenade_char`, `dirt_pistol`: 2 |
| primary | multiply | 3 multiply | blood splats (30) | `blood_splat`, `blood_elite_splat`: 3 |
| primary | component max | 4 maximum | glowing blood (18) | `blood_grunt_splat`: 4 |
| primary | add | 5 add | none | |
| primary | alpha blend | 1 lit alpha blend | none | |
| secondary | add | 4 maximum | plasma inner glows (24) | `plasma_burn_inner_glow`: 4 |
| light | add | 5 add | plasma outer glows (24) | `plasma_burn_outer_glow`: 5 |
| alpha tested | any | 1 lit alpha blend | none | |

Subtract, component min, alpha-multiply add and the water layer have no
Halo 2 mode: such a decal stops the conversion with a named error. The
Halo PC maps' 204 decals use none of them; the Xbox disc's decal blends
are not surveyed (`halo1_group_word_survey` with `H1_GROUP=deca`, word
`0xc0`).

**The picture's alpha.** Halo 2's decal combiners read the texture's
alpha as coverage in every mode (`decal_material::material`): double
multiply and multiply lerp the colour to their neutral by `t0.a * tint.a`,
maximum scales the colour by it, and add writes `(1 - t0.a) * tint.a` as
the alpha its `ONE / INVSRCALPHA` blend removes from the target. Retail
Halo 2's decal pictures carry alpha 1 over the sprite (V: `plasma_burn_large`).

Halo 1's colour-only blends never read the source alpha (`h1_render::blend::state`), and its pictures
hold other values there: Gephyrophobia's `plasma burn large` (DXT3) has
alpha 0 over the scorch and 0.47 around it (V). Read as coverage, that
scorch draws nothing in mode 2, and an alpha of 0 on an add decal takes
the target to black.

So a decal whose blend is neither alpha blend nor
alpha-multiply add, drawn in modes 2 to 5 (`rebuild::decal_bitmap_opaque`;
an alpha-tested decal keeps its alpha for mode 1), takes its picture
converted with every texel opaque (`Converter::opaque_decal_bitmap`,
`<bitmap>_opaque`, `h1_assets::bitmaps::convert::convert_bitmap_opaque`);
other users keep the plain conversion. DXT1 colour-key texels stay clear
(no re-encoding): neutral in modes 2 to 4, and the mode 5 outer glows'
picture (`plasma burn outer glow`) has none (V).

Tests: `rebuilt_decal_keeps_halo_1s_fields_and_maps_its_layer`,
`halo1_decal_layer_follows_its_blend_function`,
`colour_only_halo1_decals_take_opaque_pictures` (`crates/games/h1-objects/src/tests.rs`).

Only a game run shows the lights' brightness against Halo 1's, cone look,
the duration factor, and the decals' blending against Halo 1's.

### Dialogue (`udlg`)

Halo 1's `udlg` table and the retail vocabulary: [reference](notes/2026-12-05-rebuild-effects-reference.md#dialogue-udlg).

The rebuilt `udlg` starts with one row per entry of the base's `adlg +0x00`
vocabulary (Halo 2 reads it by numeric index, `0x1144f4`).

Native rows carry
the converted Halo 1 sounds for `rebuild::DIALOGUE`'s verified event pairs;
explicit source slots follow, each with the exact sound and the slot index
in the low half of its marker at `+0x00`. A rebuilt unit with one ordinary
voice uses `hlmt +0x8c`; several voices use separate variant references at
`hlmt.variants[].+0x30` with their source selectors. H2 caches the selected
dialogue datum per unit during speech setup. Runtime lookup and the
remaining automatic events: [AI dialogue](../ai/ai.md).

### Material effects (`foot`)

Halo 2's `foot` kinds and Halo 1's `foot` layout: [reference](notes/2026-12-05-rebuild-effects-reference.md#material-effects-foot).

`Converter::foot` and `rebuild::foot` write each kind at the Halo 2 kind
`rebuild::FOOT_KINDS` gives it, each material's sound (`h1_assets::sounds`) and effect (`rebuild::effect`) under
the Halo 2 name `arsenal::MATERIALS` gives it, the first Halo 1 material
winning where two share a name, with the base's index of that name. Halo 1
has no `default_material` or coarse classes (`soft`, `tough`, `hard`), so
none is written. Every rebuilt biped and vehicle naming a Halo 1 `foot`
names the converted one (`obje +0x54`, `FOOT_FIELD`). V (`every_foot_converts`):
137 Halo 1 feet, every index naming its string on the base, 183 rebuilt
units pointing at theirs (its element counts are to be read again with kinds
8 to 10 kept). The engine picks an
element by the surface's global material and the converted BSPs' surfaces
may name materials outside these 32 (h1-convert does not use this table),
which then find nothing; only a run shows whether steps play.

### Lens flares, debris and light fixtures (`lens`, `garb`, `lifi`)

Lens flares: `h1_convert::lens::rebuild` writes Halo 1's first `0x30` bytes and reflections, paired by value sets, with the cosines recomputed and the bitmap converted; flags, scaling sources, colour bounds, animation and rotation are not carried. A light's flare is set by `Converter::light`, a sky light's by `h1_convert::sky::Sky::flares`; shader flares have no Halo 2 home and are left out. Debris: Halo 1's `garb` stays garbage (D), written by `convert_flares::garbage` and thrown through an `obje` part. Light fixtures: the converted `mach` carries Halo 1's lights as attachments at Halo 1's markers; the placement's own colour, intensity and cone angles are not carried (D). Layouts, engine addresses, counts and proof: [reference](notes/2026-12-05-rebuild-effects-reference.md#lens-flares-debris-and-light-fixtures-lens-garb-lifi).

## Weapons, equipment, projectiles and damage (`h1_objects::arsenal`)

Every Halo 1 `weap`, `eqip` and `proj`, and the `jpt!` its projectiles deal,
is written from its definition (`crates/games/h1-objects/src/arsenal.rs`,
`convert_arsenal.rs`); no template path. `proj.txt` and `jpt_.txt` are the
definitions; all 47 retail projectiles and 135 damage effects round-trip.
Building one starts from the definition default, then:

| Part | Rule |
|---|---|
| Halo 1's values | named fields below, and by offset the words carried raw ([objects.md](objects.md), S, V2): `WEAPON_WORDS` (heat; aim assist, E), `BARREL_WORDS` (rate of fire, magazine, rounds per shot, error, spread, first-person offset, heat per round), `PROJECTILE_WORDS` (radii, arming time, timer, gravity, damage ranges; speeds per tick times 30) |
| Material responses (`proj +0x19c`, `arsenal::responses`) | Halo 1's 33 responses (one per Halo 1 material type) become the response most share, for `default_material`, then one element per Halo 1 material whose response differs, for the Halo 2 global material of the same substance (`arsenal::MATERIALS`; first wins where two map to one name). The material index at `+0x10` is the name's position in the base's globals (`matg +0x150`). `arsenal::response` maps the response; one with no Halo 2 counterpart is a conversion error |
| First-person graphs | Halo 1's `first-person <action>` animations go under the one mode, class and type `any`, as every retail first-person graph has; `jmad +0x54` is the one pair (`any`, `any`) |
| Globals grenades (`h1_convert::globals::set_grenades`) | each Halo 2 grenade type of `matg +0x100` takes Halo 1's maximum and its converted equipment and projectile (Halo 1's `matg +0x128`), in campaign and multiplayer converters |
| References | converted Halo 1 tags for the model chain, first-person model and animations (two elements, as retail's Chief and Arbiter), projectiles, and every damage slot of a projectile (impact; detonation: Halo 1's attached detonation damage or the first `jpt!` its detonation effect names). A slot with nothing converted stays null; the counterpart (`Converter::counterpart`, the first `TEMPLATES` row the base holds) supplies only the Halo 2 side of the weapon's HUD pair. Slots named by the retail tags they hold (`arsenal::WEAPON_OVERHEATED`, `WEAPON_MELEE_DAMAGE`, `WEAPON_MELEE_RESPONSE`, `PROJECTILE_DETONATION_STARTED`, `PROJECTILE_AIRBORNE_DETONATION`, `PROJECTILE_DETONATION`, `PROJECTILE_SUPER_DETONATION`, `PROJECTILE_FLYBY_SOUND`) and material effects take Halo 1's converted tags, or none ([role-audit.md](role-audit.md)) |

**What a shot and a reload play.** Each barrel's `firing_effects`
(`barrels.firing_effects`, `0x34`) are its Halo 1 trigger's (`+0x108`, `0x84`:
`h1::FiringEffect`), one element per Halo 1 element; the firing, misfire and
empty effects (Halo 1 `+0x24`, `+0x34`, `+0x44`) convert with
`Converter::effect` (their `snd!` parts with `h1_assets::sounds`) into
`firing_effect`, `misfire_effect`, `empty_effect`
(`arsenal::FIRING_EFFECT_REFS`); one named as a bare `snd!` (the plasma
rifle's empty effect) converts as a sound, which retail's slots also hold.

Each magazine's reloading effect (Halo 1 `+0x38`) lands at magazine `+0x34`;
a weapon with no Halo 1 effect there plays none. V (`weapon_sounds_disc`):
Halo 1 firing effects hold `effe` or `snd!` only at `+0x24/+0x34/+0x44` and
`jpt!` only at `+0x54/+0x64/+0x74` on every map, as retail's slots do; on
Blood Gulch every built firing and reloading effect is Halo 1's by path and
plays Halo 1's sounds.

The weapon's own effects and sounds (ready,
overheated, detonation, light, pickup, zoom, collision) and the chambering
effect are Halo 1's too, or empty ([objects.md](objects.md), "Weapon effects and
sounds"); the first-person graphs carry Halo 1's animation sounds
([models.md](models.md), "Animation sounds"). The shot counts (`+0` of both
elements) are not carried: every retail element holds i16 1, 1
([notes](../notes/rebuild.md), "Weapon firing effects"). The HUD (`+0x2b0`)
is Halo 1's `wphi` converted (`Converter::weapon_hud`,
[hud.md](../../h1-runtime/hud.md)); the counterpart's `nhdt` is the Halo 2
HUD in its HUD pair.

Named fields checked against Coagulation's counterparts, and the proof counts: [reference](notes/2026-12-05-rebuild-effects-reference.md#weapons-equipment-projectiles-and-damage-h1_objectsarsenal).

## Particles and contrails (`prt3`, `cont`)

`prt3` fields are named from the engine's particle draw callback; a particle's compiled `postprocess` follows one rule from its `stem` (`h1_objects::particles::particle_postprocess`); Halo 1's `cont` spans map onto Halo 2's compacted layout. Layouts, the compile rule and the span table: [reference](notes/2026-12-05-rebuild-effects-reference.md#particles-and-contrails-prt3-cont).

Every `effe` particle system the converter writes draws at any distance,
as Halo 1's do:

| Field | Written | Evidence |
|---|---|---|
| `fade` `+0x18` (near, ramp in, 1 / ramp in) | 0, 0, 1 (`particles::EMIT_FADE`) | V: the commonest retail value, 335 systems |
| `lod` `+0x24` (far, ramp out, 1 / ramp out) | 99999, 10, 0.1 (`particles::EMIT_LOD`) | V: 53 retail systems |

E: the emission `0x00248970` (`sim_effects::particle::clock`, `Range::at`)
is zero unless the observer's distance is past `fade`'s near end and short
of `lod`'s far end. An effect location is never flagged for these
systems, so a system with both left at 0 never emits: its muzzle flash,
explosion or impact particles draw nothing. Proof:
`attached_particle_effect_uses_burst_and_emitter_states`.

### Particle size

Both games size a sprite particle by its longest side, in different units.
The converter writes the emitter's size (`+0x48`) so a particle spans what
Halo 1 draws (`h1_objects::particles`, "Particle size").

```mermaid
flowchart LR
  P["part: radius r"] -->|"2r x part +0xa8 (1 / largest sprite px)"| W["world units per pixel"]
  S["pctl state: scale +0x48"] --> W
  W -->|"x sprite px (0x00059090: x image width)"| H1["Halo 1 span"]
  H1 -->|"/ 2"| H2["Halo 2 size (span = 2 x size, 0x00224bdf)"]
```

| Source | Halo 1 span of the largest sprite (E) | Halo 2 size written |
|---|---|---|
| effect particle (`part`) | `2 x radius` (`0x0005a013..0x0005a283`) | the radius midpoint |
| `pctl` particle state | `scale x longest sprite side in px` (`0x00110747`, `0x001107f5`) | half that (`H1ParticleState::radius`) |

Numbers from the tags (V: Gephyrophobia; the effect and `pctl` words the same on the disc's Blood Gulch):

| Tag | Halo 1 | Halo 1 span | Halo 2 size |
|---|---|---|---|
| Ghost `ghost gun fire beam`: `flash c generic` | radius 0.12..0.15, sprite 98 px, `+0xa8` 1/98 | 0.27 | 0.135 |
| plasma grenade `explosion` pctl, `fuelrod burst` | scale 0.015..0.025 on 36 px sprites | 0.72 | 0.36 |

**A particle with no sprite draws nothing** in Halo 1: `0x00059550`
returns when the sequence is past the bitmap's sequences, names no image,
or has no sprite at the index (`0x0005959e..0x000595d9`). The converter
leaves such effect particles and `pctl` states out (`particles::sprite_pixels`
is `None`), and says so in the effect's report. V: the plasma grenade's
`detonation start` makes 60 `flare h stealth cannon` (radius 0.8..1.25) on
`flares weapon lens`, a 2D bitmap of one empty sequence, at sequence 3;
Halo 2 would draw each as a whole-image quad.

Not carried: a sprite smaller than the particle's largest draws at full
size (Halo 1 draws it in proportion); the radius animation (`part
+0x74..+0x78`, the radius times its lerp over the life); the minimum size
in pixels (`+0x68`) and the fade by projected size (`+0x8c`, `+0x90`).
Proof: `size_tests` in `particles.rs`; on the disc,
`every_effect_particle_becomes_a_particle_system` and
`every_pctl_part_becomes_particle_systems`.

### Particle life

A Halo 1 `part` dies at its lifespan or when its sprite sequences have
played, whichever comes first (E, `h1_objects::particles::particle_life`).
The converter writes that as the emitter's lifespan.

```mermaid
flowchart LR
  N["new: frame -1<br/>(random with flag bit 2)"] -->|"first step"| F["frame 0"]
  F -->|"1 / animation rate<br/>(one a tick with flag bit 3)"| G["next sprite"]
  G -->|"past the last sprite"| P["next phase:<br/>initial, looping, final"]
  P -->|"none left"| D["deleted"]
```

| Step | Halo 1 code |
|---|---|
| frame -1 at birth, a random one with `part` flag bit 2 | `0x0010eca0`, `0x0010ec5d` |
| a sprite per `1 / rate` (`part +0x80` bounds); none with rate 0; one a tick with flag bit 3 | `0x0010e6b0`, `0x0010eaba`, `0x0010e6ef` |
| past the last sprite: next phase, looping only while age < lifespan; nothing left deletes | `0x0010e688`, `0x0010e0a0`, `0x0010e22b` |
| deleted at its lifespan unless it has final sequences | `0x0010e82f` |

| Sequences (`+0x9a` initial, `+0x9c` looping, `+0x9e` final) | Life written |
|---|---|
| rate 0 | the lifespan |
| looping, no final | the lifespan |
| initial only | `min(lifespan, sprites / rate)`; `(sprites + 1) / 2 / rate` with a random first frame |
| final | the initial (or the lifespan, when looping) plus the final's `sprites / rate` |

Sprites are the mean count of the sequences a particle picks from.

V (Gephyrophobia): the plasma grenade's `detonation start` makes 60
`plasma electric bolts` over its 2 seconds, each one 98 by 32 sprite at
30 a second with a lifespan of 1 second. Halo 1 shows a bolt one tick
(0.27 units at its fastest, 8 a second). Written with the lifespan, each
bolt rose 5 units (the speed bounds' midpoint for a second) in a column
above the grenade. Muzzle flashes
(`flash h ar`, `flash c generic`) are one sprite each too.

### Particle orientation

Halo 1's sprite draw lays the quad by `part +0xac` (`0x0005a33c`,
`0x00059260`); Halo 2's `prt3 +4` classes are the same three
([native-particles.md](../../../engine/native-render/objects/native-particles.md#orientations)).
The converter writes it as is.

| `part +0xac` | Halo 1 | `prt3 +4` |
|---|---|---|
| 0 screen facing | the view's right and up | 0 |
| 1 parallel to direction | the sprite's width along the direction, its height across it facing the eye | 1 |
| 2 perpendicular to direction | the quad across the direction | 2 |

V: 879 of the particles in Gephyrophobia's effects are 1, among them
`plasma electric bolts`, whose 98-pixel bolt drew across the screen
rather than along its flight.

Halo 1's direction is the particle's velocity once its speed is 0.25 a
second or more (`0x0010e474`), else the direction it was made with.
Halo 2's axis is always the velocity, so an effect particle that is not
screen facing and has no speed is made at `particles::AXIS_SPEED` (D:
0.001 a second) in its direction. V: the assault rifle's and shotgun's
muzzle flashes.

### Direction and offset

Halo 1 makes an effect particle at its location plus the offset `+0x14`
in the location's frame, moving along `+0x20`, the unit vector of the
relative direction `+0xc` (yaw, pitch, radians), spread over the cone
(`0x0011250e`, `0x00111950`, `0x001125d2`). Halo 2's emitter moves by its
`translational_offset` (`+0x9c`) and turns by `euler(relative_direction)`
(`+0xa8`), whose forward is `(cos yaw cos pitch, sin yaw cos pitch, sin
pitch)` (`sim_effects::particle::emitter`). V: all 2,102 of
Gephyrophobia's effect particles store that vector for their angles; 532
point other than ahead and 196 have an offset. Both are written as they
are.

Proof: `life_tests` in `particles.rs`; on the disc,
`every_effect_particle_becomes_a_particle_system`.

### Particle physics

Halo 1 steps every free effect particle through its point physics
(`0x00080720`, called at `0x0010e2da`) with the `part`'s `pphy` (`+0x14`).
`pctl` states (attached, and one-shot in an effect) take the same step with
the state's or type's `pphy`. The converter writes a `pmov` for each
(`Converter::point_movement`, one per `pphy`, death flags and radius,
named `<pphy path>\movement_<flags>_<radius bits>`), whose collision stage
carries the values (`h1_tags::attachment::PointPhysics`) that
`h1_particle_physics` applies each tick
([objects.md](objects.md), attachments).

```mermaid
flowchart LR
  M["mass m (pphy +4) + medium mass"] -->|"x r³, always"| ME["scaled mass"]
  A["buoyancy (air +0xc, liquid +0x8)<br/>x 0.0035652 x 30²"] -->|"zero with pphy flag 0x20"| V["v.z += a dt"]
  V --> D["v *= 1 - clamp(dt / scaled mass x r² x drag, 0, 1)"]
  ME --> D
```

| Step | Halo 1 code |
|---|---|
| medium masses: air `0.0011 x 118613.34`, liquid `118613.34` | `0x000806f0` |
| `(m + medium) x r³` whatever the flags | `0x00080821..0x00080829` |
| `pphy` flag `0x20`: no buoyancy or gravity | `0x0008081f`, `0x0008083c` |
| acceleration added, then drag toward rest (no wind), clamped to 0..1; a zero scaled mass with drag stops the point | `0x00080886..0x0008092a` |
| deleted on contact (`part` flag `0x20`), in liquid (`0x80`), in air (`0x100`) | `0x0010e3c3..0x0010e418` |

The radius `r` is the particle's radius times its radius animation
(`part +0x74..+0x78` lerped by age, `0x0010dc20`); for a `pctl` state the
collision radius scale times the type's radius. The converter writes one
radius per emitter (D): the midpoint of the effect particle's radius
bounds times the animation's midpoint, the animated radius's mean over a
whole life (`H1PartPhysics::radius`).

V (Gephyrophobia): `smoke c generic` in the plasma grenade's `detonation
start` has `cold smoke puff` (flags `0x10`, mass 118.61, air buoyancy
0.0476, air drag 350) at radius 0.325. Each tick takes 14.4% of its speed;
starting at 2.5 a second it rises 0.44 units in its 0.43-second life
(1.08 with no drag). `plasma electric bolts` have `vacuum particle` (flag
`0x20`, no drag): they keep their speed. Halo 1 flags (`h1_flag`) take the
same step at radius 0.02 (`0x0009a521`).

Proof: `physics_tests` in `particles.rs`;
`scales_mass_by_radius_cubed_whatever_the_flags`,
`no_gravity_flag_drops_the_acceleration` and `zero_mass_with_drag_stops`
in `h1_particle_physics.rs`; on the disc,
`every_effect_particle_becomes_a_particle_system`.

## What's left

| Item | State | Where |
|---|---|---|
| Effect sounds at markers, engine loops, part velocity factor | built; unconfirmed in a run. Halo 1 attachments name no Halo 2 function, so loops may play at a fixed level | `Converter::effect`, [vehicles](rebuild-vehicles.md#whats-left) |
| Light brightness, cone look, duration factor, decal layer and blending | built; unconfirmed in a run | `rebuild::light`, `rebuild::decal` |
| `foot` steps: converted BSP surfaces may name materials outside the 32 | open; such surfaces find no element | `rebuild::foot`, `h1-convert` materials |
| Shader lens flares (`senv`, `sotr`) | left out: no Halo 2 home, structure converter does not read lightmapper flares | `h1_convert::lens` |
| Lens flare flags, scaling sources, colour bounds, animation, rotation function | not carried | `h1_convert::lens::rebuild` |
| Whether a flare draws at all and how bright | unconfirmed in a run | `h1_convert::lens` |
| Light fixture placement colour, intensity, cone angles | not carried (D) | [fixtures](#lens-flares-debris-and-light-fixtures-lens-garb-lifi) |
| Debris (`garb`) stays garbage: no `bloc` or `PRTM` conversion | by design (D); falling and settling unconfirmed | `convert_flares::garbage` |
| Weapon: firing mode and magazine's other unnamed words, shot counts | at definition default | `arsenal` |
| Grenade throws and bounces, powerups with Halo 1 times, first-person arms on Halo 1's nodes | unconfirmed in a run | `arsenal::responses`, `set_grenades` |
| Weapons lie detached in the world while their unit is seated | open (live play test 2026-12-05) | weapon attach to the seated unit |
| `cont` field meanings | named by position only | `cont.txt` |
| Particle shader lod `+0x6` and pass `+0x2` | vary on retail; nothing reads them | `particle_postprocess` |
| Particle point physics: radius animated per tick, the medium's velocity (wind, current; `pphy` flags 0x8 and 0x10 pick it, `0x00080760..0x000807cb`; `cold smoke puff` has 0x10), `part` flag 0x10 (dies at rest) | one radius per emitter; drag pulls toward rest; dies at rest not carried. Drag and death flags built, not yet seen in a game run | [Particle physics](#particle-physics), `h1_particle_physics` |
| Particle explosions, muzzle flashes and impacts in a game run | built (`EMIT_FADE`, `EMIT_LOD`); not yet seen in a game run. Fire the scorpion at the ground and watch the shell explode | `particles::particle_system_at_rate` |
