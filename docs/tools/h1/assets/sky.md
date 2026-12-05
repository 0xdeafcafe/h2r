# Halo 1 skies and their conversion to Halo 2

Status: Built. The converter, the decoders and the disc tests are in; a10's grey slab is open ("What's left").
Code: `crates/tools/h1-assets/src/sky/` (`h1.rs`, `h2.rs`, `convert.rs`, `atmosphere.rs`, `store.rs`), `crates/tools/h1convert/src/{sky,sky_shaders}.rs`. Tests: `crates/tools/h1-assets/src/sky/{tests,disc_tests}.rs`, `crates/tools/h1convert/tests/{sky_pictures_disc,bloodgulch_ring}.rs`.
Switch: none.

```text
Halo 1 sky (map, v5) --h1::Sky--> sky::convert --> Halo 2 sky block tree + mode + shad
        |                              |
   fog A, fog B, lights          model scale, strips, edge-on drop, atmosphere element
```

`h1_assets::sky` reads Halo 1 `sky ` tags from cache files
([map-format.md](map-format.md)), decodes Halo 2 `sky ` tags, and converts
one into the other as a `map::build` block tree (the `Converted { group,
root, raw }` pattern of [models.md](../objects/models.md); the render model
comes from `h1_assets::models::model_from_map`). Field names are ours; the
disc fixes where things sit. No sky bytes are in the repository: the disc
tests read `$H1_ISO` and `$H2_ISO` at run time.

| Label | Meaning |
|---|---|
| **V** | read off the owner's discs by an ignored test: all 31 Halo 1 skies on 24 maps (`real_h1_disc_every_sky_reads`), all 91 Halo 2 identities on 28 maps (`real_h2_disc_every_sky_decodes`) |
| **E** | read from the retail Halo 2 engine; the addresses are the evidence ([lighting.md](../../../formats/tags/lighting.md), atmosphere table) |
| **Design** | a converter choice |

## The Halo 1 `sky ` tag

Root `0xd0` bytes, then its blocks: `size = 0xd0 + functions x 0x24 + lights x 0x74`
on every tag. **V**

| Offset | Field | Evidence |
|---|---|---|
| `000` | render model (`mode`); null on 6 of 31 | V |
| `010` | animation graph (`antr`); set only on the two `sky\sky_x10\space_x10` skies | V |
| `020`-`047` | zeros | V |
| `048` | 20 lighting scalars (`f32`), below | V |
| `098` | fog reference (`fog `); null on all 31 | V |
| `0b8` | shader functions block; two skies carry one `0x24` element, kept uninterpreted | V |
| `0c4` | sky lights block, `0x74` elements, 0-7 per sky | V |

Census: 31 skies on 22 of 24 maps, 25 with a model, 2 with a graph, 0 with
fog, 48 lights; `c40` carries `b40`'s sky unreferenced. Root sizes `0xd0`,
`0x144`, `0x1b8`, `0x1dc`, `0x3fc`.

### The lighting scalars (`+0x48`, `f32 x 20`)

Kept whole in `h1_assets::sky::h1::Sky`. Positions are ours; ranges **V**.

| Index | Seen as |
|---|---|
| `0-2` | RGB, the first ambient colour (also `Sky::ambient_second_rgb` reads `4-6`) |
| `3` | fraction, 0-0.55 |
| `4-11` | **fog A** (outdoor): RGB `4-6`, zeros `7, 8`, density `9` (0-1), start `10` (0-5), opaque distance `11` (8-10,000; 0 on five skies) |
| `12-19` | **fog B** (indoor): RGB `12-14`, zeros `15, 16`, density `17` (0.1-1), start `18` (0-40), opaque distance `19` (18-120) |

Both runs have the shape of Halo 2's sky fog blocks (colour, density,
start, opaque distance); padding is zero, density a fraction and start no
farther than the opaque distance on every retail sky.

#### Fog A is the outdoor fog, fog B the indoor one

A structure cluster names a sky at `+0x00` (`i16`, `-1` for none; clusters
are `0x68` bytes at `sbsp +0x134`). **V** over every BSP on the disc:

- **Fog A opaque at 0** on five skies (a10's `space` and `space_x10`, d40's
  `space_x10`, c20's `interior atmosphere`, the menu's `sky_ui`): black,
  density 1, start and opaque 0. Every cluster of those spaces names them
  and the shots are not black, so Halo 1 draws no fog there. Halo 2 would
  draw total black: `0x001301c0` raises the opaque distance to the start
  plus `0.0001` (`0x45DBDC`) and a density above `0.9999` (`0x45DC78`) to 1
  (**E**).
- **Fog B is not drawn outdoors.** Most multiplayer skies carry an untuned
  fog B (purple `0.196, 0.173, 0.329` or black, opaque at 120), and on
  those maps every cluster names the sky (Blood Gulch: 30 clusters, level
  wider than 120, `level_reach` 194) with no purple wall. c20's clusters
  name no sky and its only real fog is B (blue, density 0.1, 10 to 30). B
  is the fog of skyless clusters.

The converter writes fog A as `fog_a` when density is above zero and the
opaque distance is past the start (`Sky::outdoor_fog`), and no `fog_b`:
Halo 2 blends `fog_b` from the same skies as `fog_a` (`0x00131030`), so it
would lay the indoor fog over the outdoors.

#### Indoor fog

**Halo 1 (E).** `0x000531b0` takes the camera's leaf (`sbsp +0xe4`,
cluster at `+0x08`) and its cluster's sky; `0x000581a0` picks the fog: a
sky index takes that scenario sky's fog A (run at `sky +0x58`); `-1` takes
the **first** scenario sky's fog B.

**Halo 2 (E).** `0x0012efb0` reads cluster `+0x6f`: not `0xff`, it takes
element `[+0x6f]` of the scenario's atmosphere block (`scnr +0x340`,
`0xf4` bytes) in place of the cluster's sky fog. Offsets and addresses are
in `h1_assets::sky::atmosphere`.

| Element | Meaning | Sky counterpart |
|---|---|---|
| `+0x00` | name (string id) | |
| `+0x04` RGB | first fog colour | `fog_a` `+0x00` |
| `+0x10` | fade distance: weight is 1 - distance / this, clamped to 10; 0 or less, the engine default | sky `+0x44` |
| `+0x18`, `+0x1c`, `+0x20` | density, start, opaque distance | `fog_a` `+0x0c`..`+0x14` |
| `+0x24` RGB, `+0x34`..`+0x3c` | second fog | `fog_b` |
| `+0x44`..`+0x58` | third group, accumulated apart | |
| `+0x88`..`+0xd4` | patchy fog (`fpch` at `+0xd0`), when `+0xa4` > 0 | sky `+0x60`, `+0x64` |
| `+0xe0`..`+0xec` | when `+0xe0` > 0 | sky `+0x68`..`+0x74` |
| `+0xf0` (u16) | copied out for the camera's cluster | |

V (every Halo 2 map): 10 maps fill the block, 34 elements, clusters index
it inside its bounds (`real_h2_disc_atmosphere_fog_reads_where_the_converter_writes`).

**Conversion.** A campaign level whose first sky has a fog B gets one
element, `h1_indoor`: fog B as the first fog, fade distance 0, a null
`fpch`. Clusters naming no Halo 1 sky get `+0x6f` 0; the rest keep `0xff`.
Multiplayer levels keep the base's scenario, which has no atmosphere
block.

### Halo 2's sky fog (`+0x48`, `+0x50`, `+0x58`)

`0x00131030` (from `0x0012f673`) adds, for each sky weighted by view
coverage, element 0 of `+0x48`, `+0x50` and `+0x58` into three
accumulators; `0x0012fb1b` divides by the summed weight and writes the view
atmosphere state (`fog_a` `+0x1c..+0x30`, `fog_b` `+0x34..+0x48`, `+0x58`
`+0x4c..+0x58`). **E**: `0x18`-byte elements with RGB at `+0` and scalars
at `+0xc` (density), `+0x10` (start), `+0x14` (opaque distance); `+0x58`'s
are `0x10` bytes, RGB and one scalar. `0x001301c0` zeroes a density under a
threshold, else clamps colour to 0..1, raises opaque to at least start plus
a constant and density to at most 1. The shader that consumes the state is
not traced.

### The sky light record (`0x74` bytes)

| Offset | Field | Evidence |
|---|---|---|
| `00` | lens flare reference (`lens`), 16 bytes; often null | V |
| `10` | `u32`: `0x006e7500` on every light with a flare, else 0; not interpreted | V |
| `14-4b` | zeros | V |
| `4c` | `u32` flags, 1 or 3 | V |
| `50` | colour (RGB) | V |
| `5c` | power (0.3-1.8) | V |
| `60` | falloff distance (`50.0` on all 48) | V |
| `64` | zero | V |
| `68`, `6c` | direction yaw, pitch, radians | V |
| `70` | cutoff angle, radians (0.0035-0.35) | V |

## The Halo 2 `sky ` tag

Root `0xac` bytes; block elements follow. Read by `h1_assets::sky::h2`.

| Offset | Field | Evidence |
|---|---|---|
| `00` | render model (`mode`), 8 bytes | E `0x0003ea60`; V |
| `08` | a reference, null on every retail sky; group unknown | V |
| `10` | `u32` varying per sky (0, 2, 6, 13, 18, 34, 35, 38); not interpreted | V |
| `14` | uniform model scale | E `0x0003ebd0`; V 400.0, 1000.0 |
| `18` | camera translation scale | E `0x0003ebd0`; V -1.0, 1.0 |
| `1c` | bitmap layers, `0xc` elements: `bitm` reference + scalar; 70 of 91 have one | V |
| `34` | fallback object-lighting colour (RGB) | E `0x000d1a30`; V |
| `44` | scalar, set by one sky (5.0) | V |
| `48` | fog block A, `0x18` elements; 68 of 91 | E `0x00131030`; V |
| `50` | fog block B, same element; 13 of 91 | E `0x00131030`; V |
| `58` | block of `0x10` elements: RGB and a scalar | E `0x00131030` |
| `78` | sky lights block, `0x34` elements | E `0x0003eec0`, `0x000d1a30`; V |
| `80` | rotation angle, radians (0.0 on 90 of 91) | E `0x0003ebd0`, `0x0003eec0`; V |

Zeros on retail at `24-33` and `60-77`. Three retail skies point their
lights block into another `sky ` tag's payload; the reader resolves
elements by address through the map.

Light record (`0x34`): `0c` yaw, `10` pitch (E `0x0003eec0`), `14` `lens`
reference (8 bytes), `2c` parameters block (one `0x28` element), zeros at
`00-0b` and `1c-2b` (V).

Light parameters (`0x28`): `00` flags (15 on 49 of 71 lights; 12, 13, 0
also), `08` colour, `14` power, `18` falloff (50.0, 80.0), `24` cutoff
radians (0.035-0.35), zeros at `04`, `1c`, `20` (V).

Census: 91 identities on 28 maps, 71 lights (67 skies with one, two with
two, 22 with none), 13 with fog B.

## The conversion

`h1_assets::sky::convert` builds the Halo 2 root as a block tree.

| Halo 1 | Halo 2 | Rule |
|---|---|---|
| model | `+00` | `model_from_map`'s output, installed in the same set; null stays null |
| first ambient colour (`+48`) | `+34` | copied |
| light yaw/pitch (`+68/+6c`) | light `+0c/+10` | copied (the pairing is **Design**) |
| light colour, power, falloff, cutoff | params `+08/+14/+18/+24` | copied |
| - | params flags `+00` | **Design:** `15`; Halo 1's flags (1/3) mean something unknown |
| - | model scale `+14` | **Design:** "The model scale" |
| - | camera translation scale `+18` | **Design:** `1.0`, the sky box stays centred on the camera |
| fog A (`4-11`) | `+48` `fog_a` | one element, when density > 0 and opaque past start |
| fog B (`12-19`) | scenario atmosphere element 0 | the first sky's only, when density > 0 ("Indoor fog") |
| lens flare (`+00`) | light `+14` | the converted `lens` (`h1convert::lens`); null if it does not install |
| - | `+10`, layers, `+58`, `+44`, rotation | **Design:** `0`, empty, `0`, `0.0` |

No Halo 2 home, kept readable on the Halo 1 side: the animation graph
(Halo 2's `+08` is null everywhere), the `fog ` reference, fog B of every
sky but the first, the shader-function elements, the first ambient
colour's fraction (scalar `3`), each light's `0x006e7500` word and flags.

### The model scale

Halo 1 sky models are authored full size (5,600 to 98,000 units out) but
some have surfaces near the camera: a30's ground is 68 units below it, d20's
100, d40's 138, Damnation's 54. Halo 1 draws the sky first so they never
show over the level. Halo 2 draws the sky after layers 1 to 6
(`0x0003ede0` at `0x0002c0bc`), depth-tested, centred on the camera at
translation scale 1 (E `0x0003ebd0`), so a30's ground cut through the level.

`model_scale` takes `nearest_surface` (the least distance from the
model's origin to any triangle, skipping triangles whose plane passes
within one unit of the origin) and `level_reach` (the diagonal of the box
around every structure BSP's bounds) and returns `reach / nearest`, or 1
when already that far. Scaling about the camera leaves the picture
unchanged. 10 of the 25 skies with a model are scaled (a30's two 7.5 and
12.2, a50's `skynight1` 3.0, d20's 3.0 and 4.0, d40's four 17.9,
Damnation's 1.5); the largest reaches about a million units, retail Halo 2
reaches 2.8 million. `real_h1_disc_every_sky_stays_behind_its_level`
checks every sky.

### Strips

The sky pass draws every part of the model as a triangle strip whatever
the part's flags: `0x0004c690` (from `0x0003ede0`) pushes primitive 6 at
`0x0004c974` with the part's first index (`+6`) and count (`+8`). **E**.
Object models go through another draw that honours the list flag `0x8`
([map-format.md](../../../formats/map/map-format.md), "Render-model geometry").

Written as lists, the ring's long triangles would join into white slabs
and streaks over the level. A sky's model is converted with
`ModelOptions::strips`: each part is Halo 1's strip behind one repeat of
its first index (`h1_assets::models::h1::h2_strip`). Halo 1's strips have
the opposite parity to Halo 2's ([models.md](../objects/models.md),
"Strips"); the repeat shifts every window by one, so Halo 2 reads Halo 1's
triangles in order and wound alike. Each strip part keeps an empty
placeholder subpart, as retail's do. `bloodgulch_ring.rs` checks the
ring's material and that every sky part is a strip.

### Edge-on triangles

`drop_edge_on` removes the triangles `nearest_surface` skips. In Halo 1
they are lines on screen. In Halo 2 the eye is never exactly on their
plane (the sky is moved to the camera and the view origin differs in the
last bits), so one that spans the nearest point becomes a wall in front of
the level. Dropping them moves no nearest surface, so no model scale.
a50's `skynight0` has 12, b30's clear afternoon 20, Damnation's dusk 1;
a10's skies none (every surface is 6,829+ units out).

### The model's shaders

Material `k` of the converted model is Halo 1's model shader `k`.
`h1convert::sky_shaders` rebuilds its `shad` from the tag definition with
the source bitmaps and UV transforms. Halo 1's sky shaders are `schi`
(transparent chicago), `sotr` (transparent generic) and `swat` (water):

| Field | `schi` | `sotr` |
|---|---|---|
| framebuffer blend, u16 (0 alpha blend, 3 add) | `+0x2c` | `+0x2c` |
| maps block (count, address) | `+0x54` | `+0x54` |
| map element size | `0xdc` | `0x64` |
| map's bitmap reference | `+0x6c` | `+0x1c` |
| map's u and v scale, f32 | `+0x54`, `+0x58` | `+0x04`, `+0x08` |

A `swat` sky shader is its base map (`+0x4c`) at scale 1. All three draw
through the base's sky shaders (Coagulation's):

| Halo 1 shader | Halo 2 template | Bitmaps |
|---|---|---|
| additive (galaxy, x10's space, d20's canyons) | `one_add_illum_detail` | least tiled map on stage 1, `color_white` on stage 2, tint white |
| `schi`, two maps, a 1x1 mask then a tiled one (cloud layers) | `two_alpha_clouds` | mask on stage 1, tile on stage 2 |
| anything else | `sky_one_alpha_env` | least tiled map on stage 3 |

When a base lacks `two_alpha_clouds`, the converter installs one shared
`stem` and `spas` from their definitions (Coagulation and Beaver Creek
have the layer-15 pass; Delta Approach has its
`transparent_generic_reflection` vertex shader). The program binds the
mask to stage 1 and c[20:22], the tile to stage 2 and c[22:24], multiplies
RGB and alpha, and blends by that alpha with depth writes off; the H2 draw
reads layer and pass ranges at `0x00016bf4` and bindings at `0x00016f60`,
`0x00017000`. The existing cloud transform scrolls the tile.

The sky's picture is the **least tiled map**: every multi-map sky shader on
the disc has one map at 1x1 (the dusk, night and clear-day domes, the
horizon land); the rest tile detail over it (stars 8 to 18x, ground 12 to
30x). Halo 1's `A8` cloud masks sample white with their alpha, so
`two_alpha_clouds`' `rgb = t1 x t2` keeps the tile's colour.

A `schi` map's `u16` pair at `+0x2c` says how the next map combines with
the maps before, colour then alpha: 0 keeps, 1 takes the next, 2 multiplies,
3 doubles a multiply, 4 adds (our names, from every `schi` sky shader on
the disc).

Every dome stacks star layers then the picture, alpha function 0,
so its alpha is the first star map's (opaque), `sky_shaders::alpha_reach`.
Blood Gulch's and b30's `sky clear blue` picture is A8R8G8B8 with a star
mask as alpha (mean 53 of 255), and `sky_one_alpha_env` draws `t3.rgb x
t3.a`, so the sky drew black. A dome picture whose alpha is not the
shader's is drawn opaque (`H1SkyShader::opaque_picture`) through a copy
named `<bitmap> opaque` (`h1convert::sky::opaque_name`) with alpha set to
255 (`h1_assets::bitmaps::convert::force_opaque`: DXT3 explicit alpha,
DXT5 endpoints, or the alpha byte, nibble or bit). Pictures whose alpha is
the shader's keep it: planets and rings (`sotr`), the horizon land cut-out
(alpha function 1), single-map clouds. `sky_pictures_disc` checks every sky.

UV vectors come in pairs `[su,0,0,0]`, `[0,sv,0,0]`; pair `p` scales
bitmap parameter `p`. The copies set each swapped parameter's pair to
Halo 1's scale; `sky_one_alpha_env`'s three pairs all take the picture's.
Not carried over: the masked star layers of the night and dusk domes,
Halo 1's per-map colour functions and `schi` animation. Only bitmaps a
copy draws are added (`SkyTemplates::drawn`); a dome's star detail map is
left out.

## Commands

No CLI: the crate is a step of the campaign import
([campaign.md](../campaign/campaign.md) §3 step 3).

```sh
cargo xtask test -p h1-assets                  # invented bytes
H1_ISO=<iso> H2_ISO=<iso> cargo xtask test --disc -p h1-assets
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1convert
```

`real_h1_disc_a30_bloodgulch_round_trip` converts both skies with models,
builds each into a v8 map and decodes it through `h1_assets::sky::h2`:
every field Halo 2 has comes back equal.

## What's left

| Item | State | Where |
|---|---|---|
| a10's grey slab: `sky\space\space` drawn over walls 5-10 units away when the cryo bay's clusters are forced to sky 0 | open; not what a player sees. The sky's W-buffered, depth-clamped fragments store w under 1,000 from triangles with a vertex behind the eye; hypothesis: host guard-band problem near w = 0, bounded by `CLIP_DISTANCES` clip planes. Measurements: [notes/sky.md](../notes/sky.md) | renderer, clamped draws ([shaders.md](../../../formats/shaders/shaders.md)) |
| the shader that consumes Halo 2's blended fog view state | not traced | `0x0012fb1b` consumers |
| masked star layers of night and dusk domes, per-map colour functions, `schi` animation | not carried over | `h1convert::sky_shaders` |
| Halo 1 sky light flags (1/3), the `0x006e7500` word | meaning unknown; flags written as 15 | `sky::convert` |
| animation graph on the two `space_x10` skies | no Halo 2 slot; not written | `sky::convert` |
