# Halo 1 skies and their conversion to Halo 2

Status: Built. The converter, the decoders and the disc tests are in; a10's grey slab is open ("What's left"). The cloud layer ("Clouds") is built with unit tests written and not yet run; it has not run on the disc or in a game.
Code: `crates/games/h1-assets/src/sky/` (`h1.rs`, `convert.rs`, `atmosphere.rs`, `store.rs`), `crates/formats/tag-writers/src/sky.rs` (stored model scale), `crates/games/h1-convert/src/{sky,sky_shaders,sky_clouds}.rs`, `crates/games/h1-import/src/import.rs` (the clouds' write), `crates/formats/level-store/src/level.rs` (`clouds_path`). Tests: `sky_clouds::tests`, `a_levels_clouds_are_kept_in_its_folder_and_found_by_its_map_name` (`crates/games/h1-store/tests/it.rs`), `crates/games/h1-assets/src/sky/{tests,disc_tests}.rs`, `crates/games/h1-convert/tests/{sky_pictures_disc,bloodgulch_ring}.rs`.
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

Root `0xd0` bytes, then a shader functions block and a sky lights block (`0x74` elements, 0-7 per sky). 31 skies on 22 of 24 maps. Root offsets, census and the light record: [reference](notes/2026-12-05-sky-reference.md#the-halo-1-sky--tag).

### The lighting scalars (`+0x48`, `f32 x 20`)

Twenty floats kept whole in `h1_assets::sky::h1::Sky`: the first ambient colour (`0-2`), a fraction (`3`), **fog A** (`4-11`) and **fog B** (`12-19`), each colour, density, start and opaque distance, the shape of Halo 2's sky fog blocks. Ranges: [The lighting scalars (`+0x48`, `f32 x 20`)](notes/2026-12-05-sky-reference.md#the-lighting-scalars-0x48-f32-x-20).

#### Fog A is the outdoor fog, fog B the indoor one

A cluster names a sky at `+0x00`. Fog A is drawn outdoors (opaque 0 means Halo 1 draws no fog; Halo 2 would draw black, so the converter drops it); fog B is the fog of skyless clusters and is not drawn outdoors. The converter writes fog A as `fog_a` when density is above zero and the opaque distance is past the start (`Sky::outdoor_fog`), and no `fog_b`, because Halo 2 blends `fog_b` from the same skies as `fog_a` (`0x00131030`). Evidence: [Fog A is the outdoor fog, fog B the indoor one](notes/2026-12-05-sky-reference.md#fog-a-is-the-outdoor-fog-fog-b-the-indoor-one).

#### Indoor fog

Halo 1 picks fog A of a cluster's sky, or fog B of the first scenario sky for `-1` (`0x000531b0`, `0x000581a0`). Halo 2 replaces a cluster's sky fog with element `[+0x6f]` of the scenario's atmosphere block (`scnr +0x340`, `0xf4` bytes; `h1_assets::sky::atmosphere`). A campaign level whose first sky has a fog B gets one element, `h1_indoor`: fog B as the first fog, fade distance 0, a null `fpch`.

Clusters naming no Halo 1 sky get `+0x6f` 0, the rest `0xff`. Multiplayer levels keep the base's scenario, which has no atmosphere block. Element layout and addresses: [Indoor fog](notes/2026-12-05-sky-reference.md#indoor-fog).

### Halo 2's sky fog (`+0x48`, `+0x50`, `+0x58`)

`0x00131030` adds element 0 of each of the three blocks, weighted by view coverage, into accumulators that `0x0012fb1b` divides and writes as the view atmosphere state. The view's fog ramps `c[12..17]` (`0x00025a10`) and the screen fog pass (`0x00025d50`) read it; `h2::Sky` decodes all three blocks (`gradients_a`, `gradients_b`, `tints`), and the Studio viewport builds the state from them ([editor-scenario.md](../../../apps/studio/editor-scenario.md), "The screen fog"). Layouts: [Halo 2's sky fog (`+0x48`, `+0x50`, `+0x58`)](notes/2026-12-05-sky-reference.md#halo-2s-sky-fog-0x48-0x50-0x58).

### The sky light record (`0x74` bytes)

Lens flare reference at `00`, flags `4c`, colour `50`, power `5c`, falloff `60`, yaw and pitch `68`/`6c`, cutoff `70`. Offsets and ranges: [The sky light record (`0x74` bytes)](notes/2026-12-05-sky-reference.md#the-sky-light-record-0x74-bytes).

## The Halo 2 `sky ` tag

Root `0xac` bytes; read by `map::sky`. 91 identities on 28 maps, 71 lights, 13 with fog B. Field offsets, light records and census: [reference](notes/2026-12-05-sky-reference.md#the-halo-2-sky--tag).

## The conversion

`h1_assets::sky::convert` builds the Halo 2 root as a block tree.

| Halo 1 | Halo 2 | Rule |
|---|---|---|
| model | `+00` | `model_from_map`'s output, installed in the same set; null stays null |
| first ambient colour (`+48`) | `+34` | copied |
| light yaw/pitch (`+68/+6c`) | light `+0c/+10` | copied (the pairing is **Design**) |
| light colour, power, falloff, cutoff | params `+04/+10/+14/+24` | copied |
| - | params flags `+00` | **Design:** `15`; Halo 1's flags (1/3) mean something unknown |
| - | model scale `+14` | **Design:** "The model scale" |
| - | camera translation scale `+18` | **Design:** `1.0`, the sky box stays centred on the camera |
| fog A (`4-11`) | `+48` `fog_a` | one element, when density > 0 and opaque past start |
| fog B (`12-19`) | scenario atmosphere element 0 | the first sky's only, when density > 0 ("Indoor fog") |
| lens flare (`+00`) | light `+14` | the converted `lens` (`h1_convert::lens`); null if it does not install |
| - | `+10`, layers, `+58`, `+44`, rotation | **Design:** `0`, empty, `0`, `0.0` |

No Halo 2 home, kept readable on the Halo 1 side: the animation graph
(Halo 2's `+08` is null everywhere), the `fog ` reference, fog B of every
sky but the first, the shader-function elements, the first ambient
colour's fraction (scalar `3`), each light's `0x006e7500` word and flags.

### The model scale

Halo 1 sky models are authored full size but some have surfaces near the camera (a30's ground is 68 units below it). Halo 1 draws the sky first so they never show; Halo 2 draws it after layers 1 to 6, depth-tested, so they would cut through the level. `model_scale` takes `nearest_surface` and `level_reach` (the diagonal of the box around every structure BSP's bounds) and returns `reach / nearest`, or 1 when already that far. Scaling about the camera leaves the picture unchanged. 10 of the 25 skies with a model are scaled. `real_h1_disc_every_sky_stays_behind_its_level` checks every sky. Figures and addresses: [The model scale](notes/2026-12-05-sky-reference.md#the-model-scale).

### Strips

The Halo 2 sky pass draws every part as a triangle strip whatever the part's flags (`0x0004c690`). A sky's model is converted with `ModelOptions::strips`: each part is Halo 1's strip behind one repeat of its first index (`h1_assets::models::h1::h2_strip`), with an empty placeholder subpart. `bloodgulch_ring.rs` checks the ring's material and that every sky part is a strip. Evidence: [Strips](notes/2026-12-05-sky-reference.md#strips).

### Edge-on triangles

`drop_edge_on` removes the triangles `nearest_surface` skips: in Halo 2 one that spans the nearest point becomes a wall in front of the level. Dropping them moves no nearest surface, so no model scale. Counts per sky: [Edge-on triangles](notes/2026-12-05-sky-reference.md#edge-on-triangles).

### The model's shaders

Material `k` of the converted model is Halo 1's model shader `k`. `h1_convert::sky_shaders` rebuilds its `shad` from the tag definition with the source bitmaps and UV transforms. The `schi`, `sotr` and `swat` materials use the following programs.

| Halo 1 shader | Halo 2 template | Bitmaps |
|---|---|---|
| additive (galaxy, x10's space, d20's canyons) | `one_add_illum_detail` | least tiled map on stage 1, `color_white` on stage 2, tint white |
| `schi`, two maps, a 1x1 mask then a tiled one (cloud layers) | `two_alpha_clouds` | mask on stage 1, tile on stage 2 |
| `schi`, colour functions 2, 2, 4, 0 | generated masked dome | mask × twinkle × stars + picture |
| `schi`, colour functions 2, 4, 0 | generated dome | twinkle × stars + picture |
| anything else | `sky_one_alpha_env` | least tiled map on stage 3 |

The sky's picture is the least tiled map. A dome picture whose alpha is not the shader's is drawn opaque (`H1SkyShader::opaque_picture`) through a copy named `<bitmap> opaque` with alpha set to 255 (`h1_assets::bitmaps::convert::force_opaque`); `sky_pictures_disc` checks every sky. When a base lacks `two_alpha_clouds`, the converter installs one shared `stem` and `spas`.

`h1_convert::shad::program::sky` matches the colour operations and requires every alpha function to keep the first sample. It writes a layer-15 pass with the shared four-UV vertex program, independent texture scales and game-time slides. The first map supplies source alpha, even when the picture stores a separate mask. Loose imports store `vrtx`, `spas` and `stem` beside the `shad`.

| Dome | Mask | Twinkle | Stars | Picture | U slide |
|---|---:|---:|---:|---:|---:|
| a50 night | 2× | 6× | 7× | 1× | 18 s |
| a30 dusk | 3× | 8× | 18× | 1× | 18 s |
| b30 clear | none | 12× | 8× | 1× | 10 s |

`disc_sky_domes_bind_every_map_and_scroll_the_authored_twinkle` checks both conversion paths on the Xbox disc. See [The model's shaders](notes/2026-12-05-sky-reference.md#the-models-shaders) for the field offsets and UV layout.

## Clouds

Halo 1 paints its clouds on the sky model: a `schi` of two maps, a cloud
mask drawn once over the dome, then a cloud picture tiled over it
(`Recipe::Clouds`), the tile scrolled by a slide. The import reads that
shader on the level's first sky (the sky every converted cluster draws) and
writes a `sky-clouds` document (`SkyClouds` as YAML;
[clouds.md](../../../engine/native-render/post/clouds.md), "The cloud
tag") to `<data>/tags/halo1/levels/<stem>/clouds.yaml`
(`h1_convert::sky_clouds::document`, `h1_store::Store::put_level_clouds`).
A sky without such a shader gets no file, and the level draws no
volumetric clouds. The game loads the file at the map's first BSP when the
map has no `clds` tag (`game_core::sandbox::level_clouds`,
`game_render::sky_tags::ensure`); `h2 agent render.clouds` shows which layer is
in force and where it came from.

The layer is Halo 1's painted layer with depth
([clouds.md](../../../engine/native-render/post/clouds.md#the-halo-1-sheet)):
one thin, flat, soft veil at the scale of the cloud picture's mottling,
half see-through at its fullest so the sky and its stars show through, no
crisp rims or strands, coloured by the sun's and the sky's light
(`sky_clouds::sheet`).

```text
 sky 0 ─ model shaders ─ schi: mask (1x1, A8) + tile (NxN, slide) ─┐
 sky 0 ─ light 0: yaw, pitch, colour ──────────────────────────────┤──▶ clouds.yaml
 structure BSPs ─ world bounds ────────────────────────────────────┘
```

| Field | From | Rule (`h1_convert::sky_clouds`) |
|---|---|---|
| `coverage` | the level's look | `sky_clouds::VIBE_COVERAGE`, judged once per level by its look (**Design**, the owner's call): Blood Gulch 5%, interiors and space none. A level not in the table (a community map) takes the mask's mean alpha inside its inscribed circle |
| `ambient` | the tile | its alpha-weighted mean colour times 0.75 (`AMBIENT_SHARE`, **Design**) |
| `wind` | the tile's slide | the mask spans the dome horizon to horizon (half a turn) and the tile `1/scale` of it: the slide's arc a second at the base's height over the ground. Map u is world x, v world y; a rising offset moves the picture to minus u (**Design**: the model's axes are not traced) |
| `stretch` | the tile's u and v scale | the larger over the smaller |
| `sun_azimuth_deg`, `sun_elevation_deg`, `sun_tint` | the sky's first light | yaw and pitch in degrees; the colour over its largest channel |
| `altitude` | every BSP's world bounds | the base `max(250, level reach)` over the level's top (`CLEARANCE`, **Design**) |
| `thickness` | the base's height over the ground | 0.2 of it (`SHEET_DEPTH`, **Design**): a sheet, not a body |
| `shape_size`, `detail_size` | the base's height over the ground | the shape's tile as wide as it (`SHEET_TILE` 1, **Design**: a soft patch about 14° overhead, the picture's broad mottling), the detail a sixth of that |
| `sun_strength` | the tile's mean colour | `sheet_sun`: a puff's lit rim at the tile's own brightness, held to 0.2 to 1.2 |
| `weather_size`, `max_distance` | the defaults | scaled by `(altitude - ground) / 600` |
| `deck`, `opacity`, `softness`, `thin`, `detail`, `style`, `cloud_type`, `curl`, `edge`, `multi`, `silver`, `bounce`, `sky_strength`, `ambient_bottom`, `powder`, `shafts`, `paint`, `contrast` | the sheet's look | `sheet`: all deck (1), a fullest column half opaque (`opacity` 0.5), a soft shell (`softness` 0.65, `thin` 0.6), few strands (`detail` 0.3, `style` 0, `curl` 0.3, `edge` 0.2), a glow towards the sun (`silver` 0.65, `shafts` 0.6, `multi` 0.55), the horizon lighting it from below (`bounce` 0.75), no grade |

Of several cloud shaders on one sky, the one covering most of the sky is
drawn. Everything else keeps `SkyClouds::default`. The file's header names
each layer's shader, mask, tile and coverage.

Blood Gulch (**V**, the disc's `sky\clear afternoon\shaders\clouds puffy
light`): mask `cloud mask` (A8, 256², mean alpha 0.209 over the square),
tile `clouds puffy light` (DXT1, 256², mean colour 0.774, 0.791, 0.823) at
6x6, u sliding one tile every 30 s; light 0 at yaw 10°, pitch 40°, colour
0.906, 0.894, 0.796; BSP bounds x 5.9 to 131.9, y -190.2 to -45.1, z -0.35
to 26.2. The mask's mean alpha inside its circle is 0.266; the level's judged
coverage is 0.05. A base at 276.2, 33.2 deep, a shape tile of 165.9, a sun
strength of 0.69, wind about 4.8 units a second along minus x. Read with `h2 h1 bitmap` and the cache file's bytes; the
converter's own output on the disc is not yet read back.

## Commands

No CLI: the crate is a step of the campaign import
([campaign.md](../campaign/campaign.md) §3 step 3).

```sh
cargo xtask test -p h1-assets                  # invented bytes
H1_ISO=<iso> H2_ISO=<iso> cargo xtask test --disc -p h1-assets
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1-convert
```

`real_h1_disc_a30_bloodgulch_round_trip` converts both skies with models,
builds each into a v8 map and decodes it through `map::sky`:
every field Halo 2 has comes back equal.

## What's left

| Item | State | Where |
|---|---|---|
| a10's grey slab: `sky\space\space` drawn over walls 5-10 units away when the cryo bay's clusters are forced to sky 0 | open; not what a player sees. The sky's W-buffered, depth-clamped fragments store w under 1,000 from triangles with a vertex behind the eye; hypothesis: host guard-band problem near w = 0, bounded by `CLIP_DISTANCES` clip planes. Measurements: [notes/sky.md](../notes/sky.md) | renderer, clamped draws ([shaders.md](../../../formats/shaders/shaders.md)) |
| the shader that consumes Halo 2's blended fog view state | not traced | `0x0012fb1b` consumers |
| other per-map colour functions, rotation and non-slide animation | outside the supported dome combinations | `h1_convert::sky_shaders` |
| Halo 1 sky light flags (1/3), the `0x006e7500` word | meaning unknown; flags written as 15 | `sky::convert` |
| animation graph on the two `space_x10` skies | no Halo 2 slot; not written | `sky::convert` |
| clouds on the other 23 maps: which skies have a two-map cloud `schi`, which paint clouds on a single-map shader (not detected), and each converted layer's look in a game | census and game run not done; Blood Gulch's inputs read off the disc | `h1_convert::sky_clouds` |
| the mask as the cloud layer's weather map (where the clouds are, not only how many) | not built: the layer's own noise places them | `sky_clouds`, `native_render::clouds` |
| the sky model's u and v axes in the world (the wind's direction) | **Design**: u is x | `sky_clouds::wind` |
