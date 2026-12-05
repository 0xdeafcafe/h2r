# Halo 1 sources for rebuilt object tags

The converter starts from a Halo 2 tag definition and writes the Halo 1
object and its dependencies into it. A field with no source mapping keeps
the definition default; the role audit reports those. The disc tests are
ignored tests that read both discs ("Running the audit"); this page records
what they check, not a pass count or a play result.

```mermaid
flowchart LR
    H1[Halo 1 tag] --> C[h1objects / h1convert]
    D[Halo 2 definition] --> C
    C --> T[rebuilt H2 tag]
    T --> A[role_audit_disc]
    A -->|value still from base| F[fail unless classified]
```

## What each area takes from Halo 1

| Area | Source (all built) |
| --- | --- |
| Items and weapons | Item layer: flags, pickup order, collision sound, material and detonation effects, damage and delay bounds. Weapon ready and flashlight times, magazine flags, chamber time, ammunition objects and firing-effect shot ranges come from their own records; each trigger names its own effect and damage. H2 caches ten inverse barrel times: Coagulation's retail barrels use 1000 for instantaneous changes, six come from H1, the second spread profile repeats H1's two error times, the two gun-climb times are instantaneous. `arsenal.rs`, `weapon_rebuild_disc.rs`. |
| Weapon HUD | Inherited `wphi` entries become native `nhdt` bitmap and text definitions. Magazine meters keep their byte transfer; sniper readouts use the acquired target; trigger, grenade, battery and reload warnings use the owner's thresholds and per-user clock (H1 `0xda70a`, `0xdbd15`, `0xe213a`). Census: 1,497 authored entries in 360 interfaces on 23 maps. See [Weapon HUDs](../../../extensions/h1-runtime/hud.md#weapon-huds). |
| Projectiles and damage | Projectiles carry flags, their own impact and attached damage, and the primary damage part of the normal or super-detonation event; the event's other parts stay in its effect so each fires once. A damage tag carries radius, cutoff, bounds, impulse, camera shake, sound, screen flash and motor fades (each motor with its own duration and transition; H2 response selectors share H1's feedback). Blood Gulch's needle and plasma grenade distinguish the normal and attached slots. |
| Object functions, attachments | Scenery, bipeds, vehicles, projectiles, weapons, equipment and debris resolve the creation effect, attachment and marker, and bind primary scales to the converted functions' output names. Acceleration scale moves from H1 `+0x20` to H2 `+0x14` (the ball carries 2 in both). |
| Bipeds | Camera tracks, HUD interfaces, weapon lists, integrated light, melee damage, dialogue, blood and material effects follow the unit and collision references. Camera and acceleration parameters, landing and slope limits, jump and crouch rates and flying motion are H1's (a30 crewman: cutoff and falloff angles; c20 monitor and 04b sentinel: flying physics). Standing and crouching use the collision dimensions, or a pair of spheres for sphere-only characters (`0x001c2460`, `0x001d6dd6`); the alternate three sphere sizes stay available to the engine. |
| Vitality and shields | The model's damage record uses H1 body and shield vitality and global materials, stun and recharge times, the reciprocal recharge rate and the shield damaged, depleted and recharging effects. Cyborg and elite `coll +0x198` name their depletion effects (H2 models: `+0xac` in the damage element). The ordinary shield uses the source modifier shader. |
| Vehicles | H1 ground vehicles and fliers keep model, collision, seats, camera tracks, sounds, effects, and each powered mass point's marker, region and radius. The drive is the matching H2 vehicle's ("Native engine fields"). A prop an animation moves, a scripted set piece, a dropship and a turret take no counterpart and keep H1's speeds and turn limits. |
| Lights, decals, particles | Light radius, cone, duration and colours are H1's with a unity brightness multiplier (`0x000c0dc9`). H1 decal layers 0, 1, 2, 3 select H2 layers 2, 4, 5, 1; overlap limit and optional scale keep definition defaults (placement branches: `docs/formats/tags/effects.md`). Particle properties use functions with neutral multipliers and the emitter's H1 values; shader constants use identity UV scale and zero offset, the second vertex vector is the homogeneous origin; the compiled stem supplies the bindings (`0x00017000`, `0x00017170`), checked against Coagulation's single-bitmap particle instances. |

## Native engine fields

| Field | How it is set |
| --- | --- |
| Drive counterparts | `rebuild::DRIVE_COUNTERPARTS`: warthog and rocket warthog from the warthog, ghost from the ghost, scorpion from the scorpion, banshee from the banshee. `rebuild::copy_drive` copies the counterpart's control, speed and turn envelope, steering and slide laws, size class, damping, engine, flight, seat-acceleration, drag and thrust scales, ground and anti-gravity laws (`rebuild::DRIVE_SPANS`) and gears; the vehicle type must match. `rebuild::copy_point_tuning` gives each powered mass point the counterpart's tuning (its own when counts match, else the one at the same fraction of the list). Marker, region, region index and radius stay H1's; mass is shared equally when counts differ. A counterpart with no points of the kind (the banshee) takes none of H1's. No counterpart is a named conversion error unless the vehicle is a prop an animation moves (`rebuild::DRIVE_EXEMPT`), a scripted set piece, a dropship or a turret. |
| Gear format | At H2 `0xf1540` throttle blends two inline torque profiles: torque at rest, peak torque, fraction of redline at the peak, falloff exponent, torques at redline and twice redline (`0xf15d0`). The other five floats are upshift delay and threshold, speed ratio, downshift delay and threshold (`0xf152c`, `0xf18aa`). Engine inertia divides net torque before integration (`0xf1c02`). The counterpart supplies torque, inertia, redline and shift schedule; a zero redline bypasses native gear selection and torque integration (`0xf17b1`, `0xf1981`). The steering curve's reference angle and exponent are at `+0x250/+0x254`; `0xeee7c` substitutes one for either zero, and exponent one is a linear angle. |
| Impulses | Both extra rider impulse gains at H2 `0xe538c` come from the counterpart (`seat_entrance_acceleration_scale`, `seat_exit_acceleration_scale`). |
| Vehicle priority | H2's AI ram decision compares two vehicle ranks (`0x1ab48a`); H1's driving decisions (`0x16f954`, `0x16fbc1`) read distances from the acting vehicle. Every vehicle gets equal rank; H2 AI still chooses when to ram. |
| Aircraft | The banshee flies on H2's banshee flier controller and tuning. A scripted flier (lifepod, fighter-bomber) keeps H1's speeds and turn limits as the H2 limits; H2 supplies contact geometry and rigid-body integration. |
| Seat entry | The entry test needs positive distance and angle limits (`0xc9040`). `+0x258` and `+0x2e4` keep definition defaults; neither has an identified read in the ground or hover drive equations. |
| Biped shield data | Biped models other than the H1 player keep the native damage section array that `object_new` indexes at damage info `+0xbc` and native overshield shaders at `+0xe8/+0xf0`. The source modifier supplies both ordinary shield views at `+0x7c/+0x84`. The camouflage shader is H2-specific (H1 does camouflage through its globals). |
| Native rendering | The optional H2 side of the paired HUD, HUD drawing shaders, particle and material shader templates, default texture inputs, the scope effect's screen vertex shader and the player emblem's draw program and atlas are native dependencies. The primary HUD and source bitmap slots use converted H1 tags. |

## Models that used the marine head shader

A model with an H1 `soso` whose base, detail and reflection datums are null
gets its own H2 `shad`. On the campaign disc, 15 of the 21 model records
that referenced `objects\characters\marine\marine_female\shaders\head_female`
on 05a_deltaapproach meet this condition; 14 have all four bitmaps null and
the shield charger has a multipurpose bitmap.

The H1 model setup (`0x70433..0x70561`) binds the images. The null-datum
branch (`0x8036a`) picks the bitmap for the texture kind from the rasterizer
globals (`0x803c3..0x8041e`; image records 0x30 apart). Values read on a10:

| Slot | Reference / datum | Rasterizer bitmap | Image | RGB |
| --- | --- | --- | ---: | --- |
| Base | `+0xa4 / +0xb0` | `default 2d` | 1 | white |
| Detail | `+0xdc / +0xe8` | `default 2d` | 2 | 128, 128, 128 |
| Multipurpose | `+0xbc / +0xc8` | `default 2d` | 1 | white |
| Reflection | `+0x164 / +0x170` | `default cube map` | 0 | black |

**Emission.**

- At `0x705dc..0x7064a` the XBE interpolates the RGB at `+0x78` and `+0x84` by the waveform at `+0x72` and time over the period at `+0x74`; bit 0 at `+0x6c` synchronises the phase, else the phase is object-seeded.
- Function 0 returns one (`0x173f20`).
- Every affected shader either selects a constant endpoint or has identical endpoints (the rocks have a varying wave but both endpoints are black), so emission does not depend on time.
- A custom map with two different endpoints and a varying wave is a conversion error.
- H1 multiplies emission by the object colour at `+0x70` and picks the diffuse object colour at `+0x4c` (`0x7064f..0x7068e`).
- The model combiner (`0x6f4df..0x6f58f`) lets multipurpose green mask the emission added to the lit surface and multipurpose blue interpolate white to the diffuse object colour; the null cube contributes black.
- The charger uses green from its real `levels\a10\bitmaps\light` bitmap.

`h1convert::shad::program::model_defaults` builds the instance, template and
passes through the H2 definitions: white base, flat normal and neutral detail
for the opaque inputs; H2 scene layer 7 adds emission and layer 2 multiplies
the destination after dynamic lights (`0x2c034..0x2c05b`). The native
four-change-colour pass supplies the object vector selectors. The alert light
emits fixed red, the door lock uses object colour A for emission and diffuse,
the signal light uses A for emission and B for diffuse, and the waterfall
emitter and rocks need only the white lit surface.

Affected `mode` tags (slots are zero-based; the inventory compares all ten
converted campaign maps with the shader references in the H1 disc maps):

| Levels | Render model tag | Slot | Source shader |
| --- | --- | ---: | --- |
| a10, d40 | `levels\a10\devices\alert_light\alert_light` | 1 | `soso light siren` |
| a10, d40 | `levels\a10\devices\doors\door blast closed\door blast closed` | 2 | `soso obj-light lock` |
| a10, d40 | `levels\a10\devices\doors\door blast half\door blast half` | 2 | `soso obj-light lock` |
| a10, d40 | `levels\a10\devices\doors\door blast\door blast` | 6 | `soso obj-light lock` |
| a10, d40 | `levels\a10\devices\doors\door jeff tube\door jeff tube` | 3 | `soso obj-light lock` |
| a10 | `levels\a10\devices\shield charge\shield charge` | 4 | `soso obj-shield charge` |
| d40 | `levels\a10\devices\signal light\signal light` | 0 | `soso light signal` |
| a30 | `scenery\waterfalls\waterfall_emitter\waterfall_emitter` | 0 | `soso invisible` |
| b30, d20 | `scenery\debris\rocks_smoldering\rocks_smoldering` | 0 | `soso rocks_smoldering` |
| a50, d20 | `levels\a50\devices\small door\small door` | 1 | `schi door lock symbols` |
| c10, c20, c40, d40 | `characters\sentinel\sentinel` | 1 | `spla sentinel_shield` |

### a10 shield charging station

Slot 4 (`obj-shield charge`) uses the green channel of its 16x16 DXT1 `light`
bitmap. Its illumination waveform is constant one and selects the upper RGB
(255, 255, 183); UV functions are constant and neither diffuse nor emission
selects an object colour.

Slot 5 is `shield charge force`, an additive generic transparent shader whose
four maps share one 128x128 DXT3 bitmap. Per draw the XBE (`0x56ff0..0x57057`)
adds a phase in seconds before dividing by the signed period; offsets in
texture repeats:

| Sample | U offset | V offset |
| --- | --- | --- |
| 0 | fixed | (t + 1) / 3 |
| 1 | fixed | (t + 1) / -4.78 |
| 2 | t / -0.5 | (t + 1) / 3 |
| 3 | t / -1 | (t + 1) / -4.78 |

The stage decoder (`0x62d14`, input table `0x1e0b68`) builds the first sum
from samples 0 and 1 weighted by alpha from samples 2 and 3; stage 1 adds
the product of samples 0 and 1; later stages multiply RGB by object change
colours A and B (`0x6796e..0x679d2`). The model vertex program (`0x1e5ac0`)
uses the absolute normal-camera-forward dot and fog visibility; the final
combiner scales RGB by that factor. The draw adds RGB on both faces with
depth writes off.

The H2 rebuild defines its own vertex program, four-stage pixel program, pass,
template and instance, with one UV pair per texture stage. H2's scroll is
continuous between repeats where H1 interpolates byte-valued slide samples
(`0x173f20`), so intermediate coordinates can differ slightly. Fog and device
power follow H2's scene and machine state.

Both colours come from the machine. H1 output A is power times ten clamped to
one; B switches on strictly above half power; C is power itself (audio). The
machine interpolates black to white by A and white to (1, 0.443137,
0.443137) by B (H1 `0x8bea4`, `0x8bfad`, updated at `0x8c142`; H2 reads the
named colour functions at `0xbe9a7`, `0xbea15`). The disc regression
`a10_shield_charger_keeps_its_lamp_four_scrolls_and_power_colours` follows the
two slots, texture payloads, scrolls and power curves.

### Small door

- Both caches name the same `schi` in material 1 and use no `scex`.
- Its block at `+0x54` has one 0xdc-byte stage: colour and alpha functions select the current map (0), scale (1, 1), constant U, V and rotation functions, null bitmap datum, no extra layers, additive framebuffer blend (3).
- The draw (`0x67c43..0x67cd8`) requests a 2D texture, image zero; the null branch (`0x803c3`) reads the rasterizer bitmap at `+0xb8`, which in both maps is `globals\globals` block `+0x134`, reference `+0xac`, `rasterizer\default 2d`.
- Image zero is 4x4 opaque black.
- The instance binds that converted bitmap to H2's additive `one_add_illum` template: the stage adds zero RGB and leaves depth intact.
- The floor-symbol material beside it on d20 has four source images, and its cutout bump keeps the alpha mask for every image and mip.

### Sentinel

All four caches bind one H1 bitmap to both noise inputs (`+0xd4`, `+0x11c`):
a swizzled 32x32x32 A8Y8 volume with five lower mips, linear filtering and
U/V/W wrap (`0x6d546..0x6d628`). The position transform before each lookup
(XBE `0x6d73f..0x6d867`; time in seconds):

| Stage | Scale | Translation |
| --- | ---: | --- |
| 0 | 2 | (2, 0, -0.3) x time / 2.1 |
| 1 | 1 | (0, 2, 0.5) x time / 3.2 |

The H2 instance writes the XYZ coefficients and animates the W components at
the same rates, modulo one texture repeat. The H1 combiner (`0x6d8ed..0x6d99f`)
takes two differences biased by one half, Y0-Y1 and A1-A0; the first selects
which to square and multiply by four. With that saturated result `s`, the
bright core is `max(2s-1, 0)^2` and output RGB is `s^2 x saturate(s x tint +
core/2)`. Source alpha is fog visibility x angle-interpolated brightness x
object output A. H1 sets source-alpha/one blend, RGB writes and read-only
depth (`0x6d633..0x6d6e5`).

The authored perpendicular RGBA is about (0.17647, 1, 0.98039, 1) and the
parallel (0.06275, 0, 0.31765, 1). The XBE uploads perpendicular minus
parallel in c[-83] and parallel in c[-82] (`0x6d867..0x6d8da`); plasma vertex
instructions 37-38 compute `c[-83] + dot(normal, eye) x c[-82]`. The facing
endpoint is the perpendicular; the grazing endpoint is about (0.11373, 1,
0.66274, **0**). H2's two vertex attributes receive those effective endpoints;
displacement is zero. `shield glow source` maps recent shield damage through a
fourth root (H1 `0x8bf9e`, table 2 at `0x173c65`); the converted biped exports
the same curve as `a_out` from H2's `current_shield_damage`.

The layer-15 `stem`, `spas` and `shad` are authored from the definitions.
H2's retail plasma shield on 05a_deltaapproach establishes the two native 3D
stages and the `transparent_generic_offset` vertex program, which supplies the
model vertex format, skinning, view direction and fog; the rebuilt pass uses
the H1 noise channels, colour equation and blend. Differences that remain:

| Difference | H1 | H2 |
| --- | --- | --- |
| Volume coordinate source | input position, before skinning | posed position, so animation can move noise over a deforming surface |
| Negative normal-eye dot | signed dot used before output clamp (`0x1e2c70` normalises the normal), so back faces can tint differently | clamped to zero |
| Fog, recent-damage value | H1 engine | H2 engine |

### Conversion errors

- Model materials require a rebuilt shader.
- An unsupported source fails with its map, group and tag path; a missing datum names the referring object, material slot and datum.
- The object tree keeps its first material error so a caller that collects placement errors cannot install an incomplete map.
- The campaign lean ladder keeps model materials at every step.
- The audit accepts the native player emblem only in an appended slot; every original slot must name its converted H1 shader or a permutation-specific numeric shader in the same tree.

## Retail fallback inventory

The survey read the ten campaign and thirteen multiplayer maps on the Halo 1
Xbox disc, and the tag tables, structure palettes and sky models of
05a_deltaapproach, Coagulation and Beaver Creek on the Halo 2 disc: 35,510
rows (map, group, source path, parent or BSP index, destination base,
fallback candidate or disposition, code site). Counts are distinct map,
parent and source-use combinations; a tag present on disc is a candidate, not
a runtime draw. Every row below is built.

| Fallback and code site | Retail rows and what the fallback would pick | Handling |
| --- | --- | --- |
| BSP render shaders, `textures::plan_bsp` | 1,981 BSP/shader rows; a word matcher would pick the closest or first opaque base | Material records name the rebuilt source shader; its recipe and images must convert. Illumination-only `levels\a10\shaders\monitor glow` (a10, d40, putput) uses its own illumination texture at `+0x254` and UV scale `+0x250`. |
| BSP collision, `textures::Retexture::install`, `Structure::write` | 1,295 BSP/shader/material rows; would pick `tower_metal_dirty`, `tower_metal_trim_g`, `shaders\invalid` (Delta Approach), `coag_rocks` (Coagulation), `bc_forerunner_lightgray` (Beaver Creek) | Each palette entry keeps its shader and maps its substance (`+0x22`) to the destination globals material index. Collision-only shaders enter the graph; merged scenery surfaces use their object's substance (H1 object collision materials have no shader). |
| Model materials, `Converter::model_shader` | would pick `head_female` (Delta Approach) or `objects\multi\2way_teleporter\shaders\2way_teleporter` (both multiplayer bases); seven distinct diffuse-null `soso` paths, 17 map/model/shader rows | A missing recipe, map or program reports the source shader and map. Null-base, Chicago and volume-plasma programs are built (above). |
| Sky materials, `Sky::from_map/install` | 135 sky/material rows; would pick `deltatemple\shaders\ring_afternoon` or `coagulation\shaders\coag_ring` | Source references and bitmaps are required; missing recipes and flares fail. The scenario records the real number of skies. |
| Bitmap, sound, flare reuse, `TagSet::converted` | six `bitm` paths collide on every map (`rasterizer\glow` and five `ui\hud\bitmaps` images); no `snd!`, `lsnd`, `snde`, `lens` namesakes on the three bases | Reuse needs an installed conversion with the same group, name and live datum; the slot may receive rebuilt data. Loop tracks, details, sound environments and authored sounds propagate failures. |
| Objects, units, placements, AI: `Converter::model`, `roster::prepare/install`, `ai_control_characters::resolve` | 265 map/unit rows, 217 map/actor-palette entries, nine more map/variant pairs in script references; would inherit native H2 Marine, Grunt or Elite roots | The H1 sandbox builds object and model definitions and actor variant unit, weapon and major variant links. A vehicle without a solid hull uses its mass points or fails. The H2 sandbox can select an H2 asset explicitly. |
| Script atoms, cinematic animation: `h1campaign::scenario`, `cutscenes` | 910 map/reference pairs over eleven source groups | The scenario resolves typed converted datums and explicit H2 asset aliases. Script-only effect, damage and object roots are rebuilt. First- and third-person animation sound events resolve their sounds. |
| Effects, projectiles, devices: `effect_uncached`, `arsenal::responses`, `device` | 10,102 effect-part rows (338 damage), 7,115 projectile material/effect rows, 137 device transitions (127 effects, 10 sounds) | Every event keeps its damage parts except that a projectile's detonation effect hands its primary part to the projectile (H2 dispatches damage at `0x17a8a0`). Material responses resolve normal, potential and detonation effects; device transitions use the source reference's group; cycles resolve to the eventual datum. |
| Source widgets, `Converter::native_widgets`, `object_attachments` | 27 retail paths, 262 owner/map rows, plus the a10 beam attachment | Antennas, light volumes, lightning, cloth and glow bind to their owners; the ignored disc test checks each binding. See [objects.md](objects.md#source-widgets). |
| Contrails, `Converter::contrail` | 265 map/contrail/physics rows would emit a null `pphy` | The H2 definition gets source flags, mass, air/liquid buoyancy, density, drag, friction, restitution; each contrail point names its own converted physics tag. |
| Starting equipment, `halo1::plan_starting_equipment` | both H2 bases carry one `multiplayer\single_weapons\smg` collection; Blood Gulch CTF names assault rifle and pistol; Wizard has three game-type rows | The H1 sandbox rebuilds source rows, selector words, collections, weapons and weights; a native selector with no H1 weapon or vehicle stays unassigned. |
| Ordinary biped shields, `biped_rebuilt` | 55 biped/modifier rows name three `spla` tags (H2 Chief `masterchief_plasma_shield_change_color_fp` and `..._change_color`; Elite `elite_plasma_shield_fp` and `elite_plasma_shield`) | Both views bind the source modifier through the model-material converter; all three source shaders use the Elite shield noise volume twice, drawn by the volume-plasma rebuild. |

### Sky clouds, unit voices, sounds and fixtures

| Item | Behaviour |
| --- | --- |
| Sky clouds | The two-input sky pass uses the retail cloud equation on bases without the stem; mask and tiled texture are separate inputs (Coagulation, Beaver Creek; 05a vertex shader supplies the two transforms). See [sky.md](../assets/sky.md#the-models-shaders). |
| Unit voices | One unit selects among all its voices. H1 `0x468d0` defines selector matching and alternatives; H2 `0x114ec0` binds a model variant's dialogue to the unit. The table uses native vocalisation indices and `vocalize` commands resolve source slots on that unit ([ai-conversion.md](../ai/ai-conversion.md#command-execution)). |
| `udlg` slots | Every authored slot has an automatic event (zero unbound rows across the 23 retail maps' biped voices). Source-only automatic lines use H2 notifications or boot hooks. Three slots H1's scheduler never selects stay available by exact source index. A slot with no rule fails naming sound, voice and unit. |
| Script sounds | Every named script sound is installed with no count budget (H1 datum lookup `0xf2e53`, `0x2b9f6`; 570 map/sound pairs: [campaign.md](../campaign/campaign.md#script-sound-capacity)). |
| Player emblem | Built from the H2 `shad` as an appended part (H1 part shader selection `0xa2449..0xa246d`; the cyborg has no emblem slot; H2 named inputs at `0x22ace7`). See [models-animation.md](models-animation.md#the-emblem-built). |
| Impulse promotion | H1 `0x24ea0` compares decaying mixer credit with the authored count and duration; the converted sound appends that rule and references the rebuilt target by datum, and the boot hook routes the impulse or applies the rate limit ([sounds.md](../assets/sounds.md#impulse-promotion-built)). |
| Fixture lighting | The constructor (`0x118e00`) copies the placement's RGB and intensity; campaign and multiplayer keep fixture machines and marker lights. Each of b30's 42 placements binds a light with that tuple ([objects.md](objects.md#light-fixture-placements-built)). |
| Donor promotions | H2 `0x218f10` returns the rule's pitch range within the donor sound; `0x219070` adds its relocated first range. Donor transplantation and gestalt compaction share the merge that carries rules and timers in the rebuilt range order; invalid rules and incompatible reuse name sound and map ([sounds.md](../assets/sounds.md#merging-a-moved-sound-h1_assetssoundsmerge_sound)). |

### Dependencies kept from Halo 2

- The base map supplies engine globals, global material indices, the sound gestalt and native scenario infrastructure; the conversion writes H1 entries into these containers.
- Material and HUD rendering need native shader programs, vertex shaders and default inputs, which H1 has no tags for.
- The HUD's optional H2 view and the multiplayer player emblem are explicit features.
- The generic AI behaviour parent and the Sentinel behaviour style supply H2 engine behaviour;
- H1 actor variants supply the character.
- H2 asset mode keeps its native units, weapons and vehicles, including donor-map assets.

`h1map` and the `h1-assets` modules `bitmaps`, `models` and `sky` read source
data or write caller-supplied datums. `h1_assets::text` extends the
destination locale table to keep IDs engine tags already reference. The HUD
converter is `h1objects::h1hud` (it builds the primary `nhdt` and binds the
drawing programs). `h1campaign::scripts` emits relocation requests that
campaign resolves against the selected sandbox before installing the scenario.

### Rebuilt surface and particle draws

| Draw | Evidence and rule |
| --- | --- |
| Textureless environment and glass | d40 `burnt flourescent off` is an opaque lightmapped `senv`; H1 selects white for the absent base and grey for detail (`0x774a2`, `0x77500`), and H2's opaque program uses its white, neutral-detail and flat-normal bitmaps. On a50 and d20 `covenant glass floor` is an `sgla` with white tint and zero reflection, drawn ZERO/SRC_COLOR/ADD (`0x68383..0x683db`); the layer-15 pass multiplies destination RGB by white and keeps depth, depending natively only on H2's transparent mesh vertex declaration and transform. |
| Maximum-blend particles | `part +0xda = 6` selects ONE/ONE/MAX (`0x7f4e0`; tables `0x1e9c0c`, `0x1e9c30`, `0x1e9c54`). Source RGB is sprite x vertex tint, optional secondary-map RGB, particle opacity and fog visibility (`0x66e45..0x67060`); only RGB is written. 47 source map/tag pairs: glass breakable uses sprite UVs for its moving mask and aligns to velocity (`0x59291`), glass death uses clip XY/W, glowingdrip goo has one sampler and clamps both sequence phases to the bitmap's only sprite (`0x10e217`). Vertex programs use H2 billboard declarations 7 and 8; mirror flags (`0x10e9f9`, `0x10ea10`) select H2's random U/V mirrors; the single-sampler variant uses H2's particle vertex program; mask motion follows `0x56ff0` through H2's periodic evaluator. |
| Premultiplied ice | All 23 retail maps carry `effects\particles\solid\ice`; `particle_alpha_multiply_add` is absent from Beaver Creek (11 source maps) and Coagulation (2). H1 blend table entry 7 selects ONE, ONE_MINUS_SRC_ALPHA, ADD; the pixel branch (`0x67039`) scales RGB and alpha by opacity and fog. The pass adds source RGB to destination RGB scaled by one minus source alpha, keeping destination alpha. |
| Model bitmap permutations | The geometry part picks its model shader entry including the signed permutation at entry `+0x10` (`0xa2449..0xa246d`); a nonzero object override replaces it (`0xa25d1..0xa25ef`); the binder (`0x8038b`) takes the remainder per sampler. On b30 the five wall and ceiling fixtures draw image zero and both floor fixtures image one; each derived base includes the red reflection mask from the matching multipurpose image. |

Survey totals over all 23 maps: 2,301 particle tags hold 47 maximum-blend and
23 premultiplied draws; 629 states in 199 particle systems hold neither. Glass
breakable uses sprite coordinates, waveform 2, four-second period; glass death
and ice use screen coordinates, waveform 6, one-second period; each has
sprite sequences 0-3, and the single unmasked goo uses sequence 0. All 12
fully textureless environment or glass shaders match the rebuilt layouts. Of
3,618 model material entries referencing environment or model shaders, 92
select multi-image bases across seven materials, and all selected images
satisfy the draw guards.

### Retail gaps that stop conversion

No retail gap is open: the sky cloud and `udlg` rows
([above](#sky-clouds-unit-voices-sounds-and-fixtures)), the textureless and
glass draws, maximum-blend particles and source widgets are all built. The
survey reads input data and does not establish a pass.

## Running the audit

`role_audit_disc.rs` walks built records and their references. A value taken
from the base is recorded by field path and reported when still present in
the output; an unclassified entry fails the test. The campaign scan covers
all supported object roots and their rebuilt dependencies on
05a_deltaapproach, including objects reachable only by script.

```sh
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso H1_MAPS=all \
  cargo xtask test --disc -p h1objects -- role_audit_disc::
```

| Variable | Meaning |
| --- | --- |
| `H1_MAPS` | `multiplayer`, `campaign` (a10 to d40), `all`, or comma-separated map names; default `bloodgulch` |
| `ROLE_AUDIT_OUT` | optional Markdown output file |

The test is `role_audit_disc` in `crates/tools/h1objects/tests/it.rs`. The
shader regressions (combiner equations, named conversion errors, all 21
affected slots, the a10 charger's scrolls and power colours) are the
`weapon_counter` and ignored `model_shaders_disc` modules of the same `it`
binary plus the `h1-assets` and `h1convert` library tests:
`cargo xtask test -p h1-assets -p h1convert -p h1objects`.

## What's left

| Item | State | Where |
| --- | --- | --- |
| Single test converting all 23 maps in both sandboxes | no named test exists; `role_audit_disc` with `H1_MAPS=all` is the nearest | `crates/tools/h1objects/tests/role_audit_disc.rs` |
| Drive fields `+0x258`, `+0x2e4` | keep definition defaults; no read found in the drive equations | [Native engine fields](#native-engine-fields) |
| Vehicle ram priority | every vehicle has equal rank | H2 `0x1ab48a` |
| Multi-endpoint varying-wave emission | conversion error, not rebuilt | [marine head shader](#models-that-used-the-marine-head-shader) |
