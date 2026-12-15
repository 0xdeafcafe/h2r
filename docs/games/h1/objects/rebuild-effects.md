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
| locations | Halo 1's location names as the Halo 2 names that place them (**Effect locations**, below), as string IDs |
| events | loop start index, skip fraction, delay and duration bounds, with simultaneous marker bursts grouped as below |
| parts | creation medium (D: Halo 1's 1 is "air only", Halo 2's 1 skips the part underwater), location, flags, velocity, cone, angular velocity, radius modifier, scale words, `type_group`, reference |
| part references | sounds via `h1_assets::sounds` (`Converter::sound`, once per sound); projectiles and `garb` via the object converter; lights and decals (below); `jpt!` via `Converter::damage` (a projectile's own primary damage part is left to the projectile, `Converter::effect_after_detonation`); `pctl` into the event's particle systems (`effect_particle_systems`, [Particles](#particles-and-contrails-prt3-cont)); any other group is a named error |
| everything else | definition default (flags and root unknown words zero; no beams or accelerations) |

**Effect locations.** Halo 2 places a part only when its location resolves
(E `0x00178360`; a part with no location record is skipped, `0x0017a380`).
Name 0 resolves to nothing. Any other name is looked up in the creator's
list (a projectile impact, `0x001763a0`: normal, forward, backward,
reflection, gravity, up; a projectile detonation, `0x000fcbc0`: forward,
gravity, up, backward; an object effect, `0x00176330`: gravity, up), then
as an object marker (`0x000b8d30`; `root` is the origin). Halo 1 has its
own point names and gives an empty or unknown name its first, "normal"
(H1 E `0x00094c70`). `rebuild::effect_location` writes the name Halo 2
resolves to the same place:

| Halo 1 name | Halo 2 name | Why |
|---|---|---|
| incident | backward | against the shot |
| negative incident | forward | along the shot; retail Halo 2 bullet decals sit at forward, Halo 1's at negative incident (V) |
| "" in an effect of point names only | normal | Halo 1's entry 0 |
| "" in an effect naming a marker | root | an object effect (D) |
| "" in an effect with no other name | up | in both creators' lists (D) |
| "", normal or reflection in a projectile's detonation effect | up | a detonation gives no normal or reflection; up is a resting grenade's normal (D) |
| any other | unchanged | normal, reflection, gravity and markers mean the same |

`rebuild::effect_place` sorts an effect by its names. Without this, Halo 1
bullet decals (at negative incident) and every part at "" (impact sounds,
explosion lights, debris) never play. A projectile's detonation effect of
point names is its own `_detonation` copy (`Converter::effect_after_detonation`,
`rebuild::detonation_place`), so the same effect at an impact keeps
normal; with normal at a detonation, a grenade's or rocket's explosion
(frag: "", normal, gravity) plays nothing. Object attachments' particle effects
map their marker the same way (`particles::attached_particle_effect`).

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

Halo 1 copies [`ligh`](notes/2026-12-05-rebuild-effects-reference.md#lights-ligh) bit 0 to the attachment (`0x00092724`). It gates surface lighting (`0x00092cde`), independently of the flare (`0x00092e8e`).

| Source use | Halo 2 conversion |
|---|---|
| Dynamic attachment | `rebuild::light` uses the radius for diffuse and specular, times the radius modifier's upper bound (`h1::Light::shading_radius`). A cutoff below half a turn makes a frustum with that field of view, the radius as its range and unit stretch. |
| Static attachment with a flare | A sphere with both shading radii zero. The visibility bound at `+0x98` takes the larger of the source radius and flare extent (`+0x18`). The calibration lamps in a10 use this path. |
| Static attachment without a flare | Flag bit 0 makes the constructor skip allocation (`0x000c0272`). |
| Effect part | Halo 1 enables lighting unconditionally (`0x00092616`). `Converter::effect_light` caches a separate dynamic variant when a static attachment shares the definition, as with a10's door lock and Scorpion flash. |

Halo 2 links the visibility sphere (`0x000c292d`) for the flare pass (`0x000c3340`). A zero shading radius excludes it from surface ranking (`0x000c1884`). Flag bit 0 would prevent linking it (`sim_objects::lights::record::update`).

Halo 2's radius is fixed, so the radius is Halo 1's unscaled one, the modifier's upper bound; the attachment's scale drives intensity and colour ([evidence](notes/2026-12-05-rebuild-effects-reference.md#lights-ligh)). A dynamic light whose bounds differ is named in the report (`h1::Light::left_out`). All variants keep the source colours, no shadow (bit 3), duration in seconds (ticks over 30) and unity brightness. Intensity bounds 0 and 1 follow the light's weight (`0x000c0c80`). `convert_flares::light_with_flare` supplies the lens reference.

### Projectile impact effects (`foot`)

Halo 2 plays a projectile's impact effect from the `foot` at `obje +0x54`
(E `0x000fd7d0` answers no effect while the datum at `+0x58` is none; the
response's own `effect` is not read on an impact). The effect asked for is
kind `15 + response word` (`projectile_hit::impact::arms`: ids `0x0f` to
`0x14`; retail's smg foot holds 59 effects at kind 15), one element per
global material. `arsenal::projectile_foot_kinds` writes each Halo 1
material response's effect there, under the response's Halo 2 word, and
`Converter::projectile` pushes the `foot` as `<projectile>_impact` and names
it in `object.material_effects`. A projectile with no effect on any
material gets none.

The elements are per Halo 2 global material, not per Halo 1 material
(`arsenal::responses_by_h2_material`): a surface reports a Halo 2 global
material index (a Halo 2 level's own; a Halo 1 level's from the BSP
conversion), and `0xfd4c0` finds the element for it or its parent. Each
global material takes the response of the Halo 1 material of the same Halo 2
name (`h1_convert::materials::MATERIALS`), else of the closest by name from
the named table `arsenal::H2_MATERIAL_FALLBACKS` (concrete and rock to stone,
`hard_metal_solid*` to metal thick, other `hard_metal*` to metal thin, dirt
and grass to dirt, ...); `default_material` is stone's. A material the table
does not reach has no element and falls to its parent, then the default. The
proj row's response word and the foot's effect come from the same element.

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
names the converted one (`obje +0x54`, `FOOT_FIELD`).

Halo 1's "metal (hollow)" and "metal (thin)" are both Halo 2's `hard_metal_thin`; where their sounds or effects differ the second's has no element and the report names it (`arsenal::folded_foot_losses`). V (`every_foot_converts`):
137 Halo 1 feet, every index naming its string on the base, 183 rebuilt
units pointing at theirs (its element counts are to be read again with kinds
8 to 10 kept). The engine picks an
element by the surface's global material and the converted BSPs' surfaces
may name materials outside these 32 (h1-convert does not use this table),
which then find nothing; only a run shows whether steps play.

### Lens flares, debris and light fixtures (`lens`, `garb`, `lifi`)

`h1_convert::lens::rebuild` writes Halo 1's first `0x30` bytes and reflections, pairs value sets, recomputes cosines and converts the bitmap. It carries the rotation function and its scale (`+0x80`, `+0x84`) when the function is not none. It omits flags, colour bounds and animation. A reflection's brightness source (`+0x3c`) has no Halo 2 home, so the report names each reflection that sets one (`h1_convert::lens::left_out`). [Evidence and the bounds each engine uses](notes/2026-12-05-rebuild-effects-reference.md#lens-flares-debris-and-light-fixtures-lens-garb-lifi).

`Converter::build_light` sets a light's flare, `h1_convert::sky::Sky::flares` a sky light's. Shader flares have no Halo 2 equivalent. `convert_flares::garbage` writes Halo 1's `garb` as garbage (D), thrown through an `obje` part.

A converted fixture's `mach` carries Halo 1's lights at their original markers. The placement's colour and intensity select [a variant](objects.md#light-fixture-placements-built). The cone angles come from the light definition. See the [reference](notes/2026-12-05-rebuild-effects-reference.md#lens-flares-debris-and-light-fixtures-lens-garb-lifi) for layouts, engine addresses and counts.

## Weapons, equipment, projectiles and damage (`h1_objects::arsenal`)

Every Halo 1 `weap`, `eqip` and `proj`, and the `jpt!` its projectiles deal,
is written from its definition (`crates/games/h1-objects/src/arsenal.rs`,
`convert_arsenal.rs`); no template path. `proj.txt` and `jpt_.txt` are the
definitions; all 47 retail projectiles and 135 damage effects round-trip.
Building one starts from the definition default, then:

| Part | Rule |
|---|---|
| Halo 1's values | named fields below, and by offset the words carried raw ([objects.md](objects.md), S, V2): `WEAPON_WORDS` (heat; aim assist, E), `BARREL_WORDS` (rate of fire, magazine, rounds per shot, error, spread, first-person offset, heat per round), `PROJECTILE_WORDS` (radii, arming time, timer, gravity, damage ranges; speeds per tick times 30) |
| Material responses (`proj +0x19c`, `arsenal::responses`) | Halo 1's 33 responses (one per Halo 1 material type) become the response most share, for `default_material`, then one element per Halo 1 material whose response differs, for the Halo 2 global material of the same substance (`arsenal::MATERIALS`; first wins where two map to one name). The material index at `+0x10` is the name's position in the base's globals (`matg +0x150`). `arsenal::response` maps the response; one with no Halo 2 counterpart is a conversion error. A block shorter than 33 (the disc's sentinel beam 31, teleport ring 32, flame 31, index platform light 30) gives the later materials no element, so they take their parent's response; the report names that as a loss (`arsenal::short_response_loss`); a block longer than 33 is an error |
| First-person graphs | Halo 1's `first-person <action>` animations go under the one mode, class and type `any`, as every retail first-person graph has; `jmad +0x54` is the one pair (`any`, `any`) |
| Globals grenades (`h1_convert::globals::set_grenades`) | each Halo 2 grenade type of `matg +0x100` takes Halo 1's maximum and its converted equipment and projectile (Halo 1's `matg +0x128`), in campaign and multiplayer converters |
| References | converted Halo 1 tags for the model chain, first-person model and animations (two elements, as retail's Chief and Arbiter), projectiles, and every damage slot of a projectile (impact; detonation: Halo 1's attached detonation damage or the first `jpt!` its detonation effect names). A slot with nothing converted stays null; the counterpart (`Converter::counterpart`, the first `TEMPLATES` row the base holds) supplies only the Halo 2 side of the weapon's HUD pair. Slots named by the retail tags they hold (`arsenal::WEAPON_OVERHEATED`, `WEAPON_MELEE_DAMAGE`, `WEAPON_MELEE_RESPONSE`, `PROJECTILE_DETONATION_STARTED`, `PROJECTILE_AIRBORNE_DETONATION`, `PROJECTILE_DETONATION`, `PROJECTILE_SUPER_DETONATION`, `PROJECTILE_FLYBY_SOUND`) and material effects take Halo 1's converted tags, or none ([role-audit.md](role-audit.md)) |

**The blast's push.** `arsenal::damage` writes Halo 1's `jpt! +0x1f4` twice: in `h1_death_impulse` (the dialogue test) and in Halo 2's `instantaneous_acceleration` (`+0x40`). Halo 2's damage report reads `+0x40` times the victim's `acceleration_scale` (`obje +0x14`, copied from Halo 1's object) and returns before moving anything when the product is at most 0.001 (`damage::report::impulse`, `ReportHost::effect_scale`). The value is copied as Halo 1 holds it, with no unit scale: its unit against Halo 2's is not checked in a game run. Both the projectile's primary `jpt!` and the effect's impulse-only `jpt!` go through this one function. A loose Halo 1 weapon or equipment item has no `phmo` (`Converter::weapon`), so it has no rigid body for the impulse to act on.

**The screen flash.** `arsenal::damage` writes Halo 1's flash (type `+0x24`,
duration `+0x34`, fade `+0x38`, intensity `+0x44`, colour ARGB
`H1_FLASH_COLOUR` `+0x4c..+0x5c`, after a pad word that is zero on every
disc `jpt!`) into each of the three Halo 2 `player_responses`. Halo 2 gives
it only to an object its area damage lists: inside the larger of the
radius's upper bound, `ai_stun_radius` and `emp_radius`
(`damage::area`), the last two zero on a converted tag. V
(Gephyrophobia): the frag's `explosion` flash is lighten 0.7 for 1 s in
yellow (ARGB 0, 1, 1, 0), `globals\falling` red (0.5, 1, 0, 0), the plasma
grenade's `explosion` lighten 0.7 in 0, 0.008, 0.992, 0.035 within its 2
world units; its `shock wave` (3.5 to 8) has no flash. Proof:
`damage_flash_colour_is_read_after_the_pad` (`provenance.rs`). Halo 2's own reader keeps only its teal and red presets; the engine shows a converted tag's flash as written, its colour and alpha, fade and intensity ([damage-flash.md](../../../engine/sim-objects/damage-flash.md)).

**What a shot and a reload play.** Each barrel's `firing_effects` (`0x34`) holds one entry per
Halo 1 trigger entry (`+0x108`, stride `0x84`, `h1::FiringEffect`), including both shot count bounds at `+0`.
`arsenal::FIRING_EFFECT_REFS` maps Halo 1 `+0x24/+0x34/+0x44` to `firing_effect`, `misfire_effect` and
`empty_effect`. `Converter::effect` converts each `effe` with its `snd!` parts, and bare sounds such as
the plasma rifle's empty effect stay sounds (`h1_assets::sounds`).

`particles::effect_for_conversion` groups adjacent, unconditional object marker events with zero
delay and duration, preserving part and particle order. Loops and point effects keep their boundaries.
Halo 2 plays events in sequence (E `0x1792b0`) and a new shot can restart a live effect (E `0x17b160`,
`0x177310`). On b30 the assault rifle fires every two ticks, so its four simultaneous events share one
emitter tick to start the sound and both views' flashes together
(`b30_firing_sound_and_first_person_flashes_share_the_first_tick`).

A magazine's reloading effect moves from `+0x38` to `+0x34` and stays empty if absent.
`weapon_sounds_disc` checks the effect and sound slots and the damage slots (`jpt!` at
`+0x54/+0x64/+0x74`) on every map, plus firing and reload paths and sounds on Blood Gulch.

The ready, overheated, detonation, light, pickup, zoom, collision and chambering effects and
sounds come from Halo 1 where present ([objects.md](objects.md), "Weapon effects and sounds").
The first-person graphs carry its [animation sounds](models.md). The HUD pair at `+0x2b0` combines
the [converted `wphi`](../../h1-runtime/hud.md) (`Converter::weapon_hud`) and the counterpart's `nhdt`.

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

The `prt3`'s size property (`+0x3c`) multiplies the emitter's size
(`0x00224ca7`). The converter writes there what a `part` adds to its radius
(`H1PartDraw::look`):

| Halo 1 (E) | `prt3` size written |
|---|---|
| a sprite's span is its own pixels times `2 x radius x +0xa8` (`0x0005a27d`, `0x00059090`), so one smaller than the largest draws smaller | times the drawn sprite's longest side x `+0xa8`, the mean over the sequences picked, and over all their sprites with a random first frame (`particles::sprite_scale`; D: other frames stay on the first sprite, `first_sprite_frame`) |
| the radius times `+0x74 + (+0x78 - +0x74) x age / lifespan`, each tick (`0x0010dc20`) | birth and end scales over the life written (`particles::radius_scale`): input 0, the particle's age over its life (`0x00248df0`), through the identity onto the two (`particles::life_ramp`) |

A life cut short of the lifespan ([Particle life](#particle-life)) ends the
animation part way, as in Halo 1.

| Tag (V: Gephyrophobia) | Halo 1 | `prt3` size |
|---|---|---|
| `dirt animated kick` | first sprite 21 px on a 128 px sheet, `+0xa8` 1/56 | 0.375 |
| `plasma electric bolts` | animation 1..1.5, lifespan 1, shown one tick | 1 to 1.0167 |

Not carried (D): the minimum size in pixels `+0x68` (Halo 1 enlarges a
particle whose projected size is under it, `0x0005a2a1..0x0005a2b6`) and the
cull size `+0x90` (not drawn at or under it, `0x0005a255`). A `prt3` has no
projected-size test to write them to. Halo 1's particle code never reads
`+0x8c`.

Proof: `size_tests` and `look_tests` in `particles.rs`; on the disc,
`every_effect_particle_becomes_a_particle_system` and
`every_pctl_part_becomes_particle_systems`.

### Particle frame

`part` flag `0x4` starts the particle on a random sprite of its sequence
(`0x0010ec5d`); with an animation rate of 0 it stays there. The converter
writes the `prt3` frame property as the particle's own random word (input 2,
`0x00248df0`) over the sequence, with the no-blend flag `0x20` and input 2 in
the input mask. Flags `0x400` and `0x800` mirror at random on either axis
(`0x0010e9f9`, `0x0010ea10`) on any blend: `prt3` flags `0x2` and `0x4`.
Only the first frame plays (D).

V (a10) `smoke h fp` (flags `0x204`) and `smoke impact` (`0xb4`) each use a sequence of 18 sprites of different sizes.

### Particle fade

Halo 1 draws a `part` at an alpha of its age over the fade-in time `+0x40`
while the age is under it, times the time left (its lifespan less its
age) over the fade-out time `+0x44` while that is under it (`0x0005a2ba`;
a time of 0 does not fade). The converter writes it as the `prt3`'s alpha
property: input 0, the age over the life, through
a linear key through the breakpoints (`particles::alpha_fade`,
`fade_curve`). The emitter's tint alpha multiplies the curve, which ends early if the particle dies early.
Overlapping fades join at their breakpoints (D).

V (a10): `smoke impact` (the assault rifle's `impact stone`, 8 to 12 a hit)
has lifespan 1 to 2, fade-in 0 and fade-out 3.5, so it starts at 0.43 of its
tint alpha and falls in a line to nothing; with the alpha constant it
popped in at full strength and was removed at its end.

### Dies at rest

`part` flag `0x10` deletes a particle that has come to rest on the ground:
a ground normal with `z > 0.8` and a speed squared under 0.0625
(`0x0010e497`). Halo 2's `prt3` flag `0x200` is the same test
(`0x00247317`, accessor `0x002242f0`); the converter sets it from the
flag (`PartLook::dies_at_rest`). V: `bubbles` (`0x310`).

### Create in environment

A Halo 1 effect particle's `+0x0` makes it anywhere (0), only out of
liquid (1), only in liquid (2) or never (3; `0x001128bd`). Halo 2's `effe`
particle system `+0xe` has the same four modes (`0x00178c80`:
`sim_effects::particle::walk`); the converter writes it as is. A `pctl` in
an effect takes the part's `create_in` (D: Halo 1's 1 read as out of
liquid). V: the assault rifle's `fire bullet` makes `bubbles` with 2, so
they appear only under water.

### First-person copies of an object effect's systems

`0x178360` makes a location for each name from the object's marker (an
unflagged location) and, when the effect has a user, one more from the
first-person model's (a flagged location, node word bit 15). The location
walk `0x178c80` takes locations by the system's `+0x12`: 1 the flagged ones,
3 all, any other the unflagged; the view test `0x17b270` reads the same word
as the view (1 first person, 2 not, with one local player). A system with
`+0x12` of 0 therefore draws on the weapon's world model only, which the
player does not see in first person.

An effect whose locations name markers (`rebuild::effect_place` is `Object`:
a weapon's fire, a misfire) gets each of its particle systems twice
(`particles::first_person_pairs`): the system with `+0x12` 2 (the unflagged
location, any view but first person) and a copy with 1 (the flagged
location, first person). The effect particle's camera mode (`+0x4`) picks
the views: 1 keeps the first-person system only, 2 the other only, 0 and 3
both. V (a10): the assault rifle's `fire bullet` has `flash h ar` with 2,
its first-person `flash h ar center` with 1 and `smoke h fp` with 3. An effect
at points (impacts) has no first-person location and keeps one system.

### Particle systems' scale

A `pctl` system state's `+0x34` multiplies its particles' size
(`0x001107f5`), lerped across a transition (`0x0010fbb4`); with type flag
`0x2000` it is times the attachment's output too (`0x0010fc38`). The
converter multiplies the emitter's size by the state's multiplier
(`SizeScale`; a transition's event takes the mean, D) and, with `0x2000`,
sets the size's output modifier to multiply by selector 9, the effect's
primary function, as the rate does. V: the flamethrower's `defoliant
flames` (2.4).

### Particle creation physics

A `pctl` type's creation physics (`+0x54`: 0 default, 1 explosion, 2 jet)
places and launches each particle it makes, from three constants
(`+0x5c`). The converter writes the kind and constants into the emitter's
initial speed (magic `H1R1` or `H1R2`, `particles::H1ParticleBirth`), on
the systems an effect's `pctl` part makes and on attached systems alike;
`h1_runtime::h1_particle_physics` applies them to each particle born
(`apply_birth`, after `0x00249170`). With creation physics 0 the speed
stays a plain constant.

| Explosion (H1 E `0x0010f2d0`) | Value |
|---|---|
| direction | a random unit vector `d` (the table at `0x00277698`) |
| offset from the location | `(c0 d.x, c0 d.y, c1 d.z)` (`0x0010f356..0x0010f36a`) |
| velocity | the offset times `c2`, plus the system's velocity (`0x0010f3b9..0x0010f3e1`) |
| system byte `+0x54` | folds `z` up (`fabs`, `0x0010f377`); not carried (D: its source is not found) |

Jet (`0x0010f150`) mixes a random direction and the location's forward
by `c1` at `0.05 c0` (`birth_motion`).

**Frames.** Halo 1 adds the explosion's offset to the location's point
and sets its velocity unturned: world axes, `z` up. Halo 2 turns what
the birth leaves by the emitter's matrix (`emitter + 0x10`, `0x00143070`
from `0x00247c8a` and `0x00247cb3`: `x a0 + y a1 + z a2`), so the hook
writes the explosion's offset and velocity as the local vectors that
turn to them (`world_to_local`, the dots with the three axes; the emitter
instance is EBX at the hook). The jet's kick stays local, along the
location's forward. Unturned, a detonation's upward burst lay along the
floor (live 2026-12-14 on Epitaph: the frag's 35 `fire` particles in a box
0.6 by 3 by 0.4 m, a flat orange strip).

**Sprite.** A `pctl` particle is made at frame -1 (`0x0010f850`) and its
first draw picks a random sprite (`0x001108d4..0x00110910`), so the
state's `prt3` takes a random first frame (`H1ParticleState::as_particle`,
`part` flag `0x4`; [Particle frame](#particle-frame)). D: the sprite is
picked over the state's sequence; a rotational type (`+0x28` 1, every one
on the disc) counts the next sequence's sprites (`0x001108b5`) for its
rotational draw `0x00059a20`, which is not carried.

V (Gephyrophobia, the disc's `pctl` words):

| `pctl` | Type, count | Kind, constants | Halo 1 burst |
|---|---|---|---|
| frag grenade `explosion med` (the frag's and the rocket's) | `fire to smoke`, 35 | 1: 0.012, 0.08, 200 | 0.08 up or down at up to 16 a second, 0.012 out at up to 2.4, then drag (`fire explosion`) |
| plasma grenade `explosion` | `c fire`, 10 | 1: 0.02, 0.035, 250 | 0.035 up or down at up to 8.75, 0.02 out at up to 5 |

Without it every particle of the burst was made still at the grenade: the
frag's 35 `fire` sprites (span 0.72, additive) drew as one blob half
under the floor, and the explosion looked like its smoke alone (live
2026-12-14: 35 live, `particle_additive`, colour 1, 0.71, 0.46, every
particle at one point).

Proof: `a_detonation_pctl_system_keeps_its_creation_physics` in
`particles.rs`;
`explosion_birth_scales_x_y_by_the_first_z_by_the_second_speed_by_the_third`
`birth_velocity_uses_the_marker_axis_and_source_scatter` and
`explosion_scatter_is_turned_back_into_the_emitters_frame` in
`h1_particle_physics.rs`.

### Particle state sequence

A `pctl` particle moves through its type's particle states in order. It
holds each for its duration, then crossfades into the next over the
state's transition: the old state at weight `f`, the new at `1 - f`
(`0x00110a27`, `0x00110ba9`; one draw that lerps scale and colour when
both share a bitmap and sequence, `0x00110881`). The converter makes one
system per lasting state, all born together, so each state's `prt3`
shows only in its window of the particle's life
(`particles::state_windows`, by the mids of the bounds):

```
alpha  fire ────┐                  smoke  ┌────────┐
                 \                       /          \
                  \___              ____/            \___
       0      0.15   0.6        0.15   0.6       1.05   1.6 s
```

| Window | From | To |
|---|---|---|
| fade in (0 to 1) | start less the previous state's transition | start (the previous states' durations and transitions) |
| hold | start | start plus duration |
| fade out (1 to 0) | start plus duration | that plus the transition: the particle's lifespan |

The window is the `prt3`'s alpha over the particle's life
(`StateWindow::fade`, the [Particle fade](#particle-fade) curve) and its
end is the emitter's lifespan (`H1ParticleState::as_particle`). A type
whose particle states loop (flag `0x4`, D) keeps each state drawn at
once for its duration plus transition. D: the state's scale and colour
do not lerp into the next one's.

V (Gephyrophobia):

| `pctl` state | Shows | Was |
|---|---|---|
| frag `fire` | full 0 to 0.15 s, out by 0.6 | the same, under the smoke |
| frag `smoke plume` | in 0.15 to 0.6, full to 1.05, out by 1.6 | full alpha 0 to 1 s, born over the fire |
| plasma `fuelrod burst` | 1 to 0 over 0.45 s | full alpha for 0.45 s |
| plasma `c energy smoke` | in 0 to 0.45, out by 2.325 | full alpha for 1.875 s |

Without it the frag's dark `smoke plume` (alpha blend) was born at full
alpha over the 35 additive `fire` sprites, so the explosion read as a
brown-black blob with a few orange spots at its edge (live 2026-12-14,
`boom13`).

Proof: `pctl_states_show_in_turn_and_crossfade` in `particles.rs`.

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
(`Converter::point_movement`, one per `pphy`, death flags and radius at
birth and end, named `<pphy path>\movement_<flags>_<radius bits>`, with
`_<end bits>` when the radius grows or shrinks), whose collision stage
carries the values (`h1_tags::attachment::PointPhysics`) that
`h1_particle_physics` applies each tick
([objects.md](objects.md), attachments).

```mermaid
flowchart LR
  M["mass m (pphy +4) + medium mass"] -->|"x r³, always"| ME["scaled mass"]
  A["buoyancy (air +0xc, liquid +0x8)<br/>x 0.0035652 x 30²"] -->|"zero with pphy flag 0x20"| V["v.z += a dt"]
  V --> D["v += (wind - v) x clamp(dt / scaled mass x r² x drag, 0, 1)"]
  ME --> D
```

| Step | Halo 1 code |
|---|---|
| medium masses: air `0.0011 x 118613.34`, liquid `118613.34` | `0x000806f0` |
| `(m + medium) x r³` whatever the flags | `0x00080821..0x00080829` |
| `pphy` flag `0x20`: no buoyancy or gravity | `0x0008081f`, `0x0008083c` |
| acceleration added, then drag toward the medium's velocity, clamped to 0..1; a zero scaled mass with drag takes the medium's velocity | `0x00080886..0x0008092a` |
| the medium's velocity in air: the wind at the point, `pphy` flags 0x8 and 0x10 to the wind function's bits 1 and 2 | `0x00080760..0x000807ae`, `0x000571f0` |
| deleted on contact (`part` flag `0x20`), in liquid (`0x80`), in air (`0x100`) | `0x0010e3c3..0x0010e418` |

The radius `r` is the particle's radius times its radius animation
(`part +0x74..+0x78` lerped by age, `0x0010dc20`); for a `pctl` state the
collision radius scale times the type's radius. The converter writes the
radius at birth and at the end of the life Halo 2 gives the particle
(`H1PartPhysics::radius`, from the midpoint of the effect particle's
radius bounds); the end, when it differs, goes in a third collision curve
(`h1_tags::attachment::end_radius_words`, magic `H1PR`), which the native
stage never reads (it reads two, `0x002b914b`). Each tick the hook lerps
between them by the particle's age (`particle +8`, `radius_at`).

The wind is Halo 2's: `0x00211b70` computes what Halo 1's `0x000571f0` does: a
wind state's velocity (`0x004f9cc0`, 32-byte records, stepped by
`0x002118c0`) times `1 - amount` (the wind tag's `+0x10`; kept whole with
bit 1) plus noise from three rows of 64 random vectors picked by the point
and the tick (`0x00211fd0`), times `1 - the tag's +0x18` with bit 2. The
hook reads the cluster's wind index (`+0x76`, as the native particle wind
stage does at `0x002ba2c6`) from the BSP walk that finds the liquid, and
uses no wind in liquid (`wind_at`, `point_velocity_toward`). Converted
Halo 1 structures carry no wind palette, so on a Halo 1 level the air is
still.

V (Gephyrophobia): `smoke c generic` in the plasma grenade's `detonation
start` has `cold smoke puff` (flags `0x10`, mass 118.61, air buoyancy
0.0476, air drag 350) at radius 0.325. Each tick takes 14.4% of its speed;
starting at 2.5 a second it rises 0.44 units in its 0.43-second life
(1.08 with no drag). `plasma electric bolts` have `vacuum particle` (flag
`0x20`, no drag): they keep their speed. Halo 1 flags (`h1_flag`) take the
same step at radius 0.02 (`0x0009a521`).

Proof: `physics_tests` in `particles.rs`;
`scales_mass_by_radius_cubed_whatever_the_flags`,
`no_gravity_flag_drops_the_acceleration`, `zero_mass_with_drag_stops`,
`reads_the_end_radius_curve_beside_the_native_two`,
`wind_flags_and_velocity_follow_the_wind_function`,
`reads_the_wind_state_tag_and_noise_rows` and
`drag_pulls_toward_the_wind` in `h1_particle_physics.rs`; on the disc,
`every_effect_particle_becomes_a_particle_system`.

## What's left

| Item | State | Where |
|---|---|---|
| Effect sounds at markers, engine loops, part velocity factor | built; unconfirmed in a run. Halo 1 attachments name no Halo 2 function, so loops may play at a fixed level | `Converter::effect`, [vehicles](rebuild-vehicles.md#whats-left) |
| Light brightness, cone look, duration factor, decal layer and blending | built; unconfirmed in a run | `rebuild::light`, `rebuild::decal` |
| `foot` steps: converted BSP surfaces may name materials outside the 32 | open; such surfaces find no element | `rebuild::foot`, `h1-convert` materials |
| Shader lens flares (`senv`, `sotr`) | left out: no Halo 2 home, structure converter does not read lightmapper flares | `h1_convert::lens` |
| Lens flare flags, brightness sources, colour bounds, animation | not carried; named per lens in the report | `h1_convert::lens::rebuild`, `left_out` |
| Whether a flare draws at all, how bright, and its size at partial charge | unconfirmed in a run | `h1_convert::lens` |
| Light fixture placement colour, intensity, cone angles | not carried (D) | [fixtures](#lens-flares-debris-and-light-fixtures-lens-garb-lifi) |
| Debris (`garb`) stays garbage: no `bloc` or `PRTM` conversion | by design (D); falling and settling unconfirmed | `convert_flares::garbage` |
| Weapon: firing mode and magazine's other unnamed words | at definition default | `arsenal` |
| Grenade throws and bounces, powerups with Halo 1 times, first-person arms on Halo 1's nodes | unconfirmed in a run | `arsenal::responses`, `set_grenades` |
| Weapons lie detached in the world while their unit is seated | open (live play test 2026-12-05) | weapon attach to the seated unit |
| `cont` field meanings | named by position only | `cont.txt` |
| Particle shader lod `+0x6` and pass `+0x2` | vary on retail; nothing reads them | `particle_postprocess` |
| Particle point physics: radius over the life, wind, death at rest; size over the life, sprite share, creation environment, `pctl` scale | built; not yet seen in a game run | [Particle physics](#particle-physics), [Particle size](#particle-size), `h1_particle_physics` |
| Water current (`0x00057810`, the medium's velocity in liquid) | not carried: drag in liquid pulls toward rest | `h1_particle_physics` |
| Halo 1 level wind into the converted structure's wind palette | open: converted structures have none, so Halo 1 levels have still air | `h1-convert` structure |
| Particle minimum and cull sizes in pixels, sprite frame animation | not carried (D) | [Particle size](#particle-size) |
| `pctl` in an effect: the scale and colour lerp across a state transition ([Particle state sequence](#particle-state-sequence) carries the alpha), the rotational draw of the sprite (`0x00059a20`, two sequences), the rotation rate, the system instance's scale `+0xc` and colour `+0x18` multipliers (`0x00110752`, `0x001107fa`; source not found), and the system states' emission after the burst (the plasma grenade's `birth`: 15 a second for 0.25 s, then a 1 s ramp down) | not carried | `Converter::effect_particle_systems` |
| The system byte `+0x54` that folds an explosion's scatter upward | not carried; source not found | [Particle creation physics](#particle-creation-physics) |
| Maximum-blend (6) and premultiplied (7) particles: glass, goo, ice | converted on stems under `h1\transparent\` that the native particle draw has no template for: each system is refused as `template_particle_maximum` and the like, counted in `render.stats` `effects.particles.refused` and logged once with its `prt3` path | `native_particle_systems::TEMPLATES` |
| Particle explosions, muzzle flashes and impacts in a game run | built (`EMIT_FADE`, `EMIT_LOD`); not yet seen in a game run. Read `render.stats` `effects` (`systems`, `unseen`, `sorted_draws`, `particles.walks`, `particles.refused`) to see where a system is lost. Fire the scorpion at the ground and watch the shell explode | `particles::particle_system_at_rate` |
