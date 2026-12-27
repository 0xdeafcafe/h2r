# Halo 1 object lighting against Halo 2's record

Supports [h1-shaders.md](../h1-shaders.md), "Gaps" (the object lighting
row). How Halo 1 Xbox lights an object, and what Halo 2's object pass
makes of a converted level's sample.

## 2026-12-06

How: Halo 1's `default.xbe` from `disc/halo1.iso`
(`h2 extract-xbe disc/halo1.iso <out>`), read with
`h2 disasm <out> <address> <count>`; constants read from the image at their
addresses. Halo 2's side: `h2 tags`/`h2 shader` on `coagulation`
(`objects\vehicles\warthog\shaders\chassis`, implementation 2) and the
image constants `light::build` names. Commit `cddd7d0c69`. Nothing was run
live.

### Halo 1: the routines

| Address | Does | Label |
|---|---|---|
| `0x5aa10` | an object's lighting record (`0x100` bytes): `0x93420` fills the target at `+0x88`, `0x92120` adds point lights, the drawn copy at `+0x14` steps toward the target by `0.03` a tick (`0x5a5e0`, `0x5a6d0`) | **E** |
| `0x93420` | the object's lighting: one sample at its centre (body `+0x50`), then four at `centre ± 0.7071 × radius` (body `+0x5c`) on x and y; the successes summed, divided by their count, directions renormalised (`0x11120`). Body flag `0x4000` stops after the centre | **E** |
| `0x930c0` | one sample: the default lighting is the structure's (`sbsp +0x2c`, 0x74 bytes) when its ambient red is not 0, else the image's (`0x1e9c90`); a ray 10 units down (`0x1e9d04`), or along four horizontal ones (`0x1e9d10`) for body flag bit 15, through `0x523d0`; only a surface whose shader is an environment (`+0x24` = 3) with a lightmap is sampled | **E** |
| `0x12150` | the lightmap page's texel under the hit: the lightmap vertices' coordinates (`i16 × 2 + 1` over `0x1f0adc`) by the hit's weights, nearest texel of mip 0 (`0x1254f0`, last argument 1.0), unpacked over 255 (`0x125870`) | **E** |
| `0x12280` | the environment shader's base map (`+0x94`, the lightmap material's permutation) at the vertices' texture coordinates, `0x1254f0` with 0.3 (a mip 70 % down the chain) | **E** |
| `0x91660` | the lighting from the two samples: below | **E** |
| `0x7e420` | uploads the lighting: point lights `c[17..22]`, distant light 0 direction and colour `c[23]`, `c[24]`, light 1 `c[25]`, `c[26]`, ambient `c[27]` (`0x183f90`, register `-0x4f`) | **E** |
| vertex program `0x0a` (table `0x1f91e4`) | `oD0 = c[27] + max(N·-c[23]) c[24] + max(N·-c[25]) c[26] +` point lights; no scale | **E** |

`0x91660`, with `C` the lightmap texel, `A` the base map texel, `I` the
incident direction (lightmap vertices, interpolated, unit), `N` the
surface normal under the hit and `lum = 0.299 r + 0.587 g + 0.114 b`:

| Lighting field | Value | Constants |
|---|---|---|
| ambient `+0x00` | `0.4 C + 0.03` | `0x1fcbf8`, `0x1fcbf4` |
| distant light count `+0x0c` | 2 | |
| light 0 colour, direction `+0x10`, `+0x1c` | `C`, `-I` | |
| light 1 colour, direction `+0x28`, `+0x34` | `A × lum(C)`, `N` (light going up: the ground's bounce) | `0x1fcbfc` = 1.0 |
| reflection tint, shadow vector, shadow colour `+0x4c..+0x74` | from `C`, `A`, `I` and the incident length | |

No routine on the path reads the `sky ` tag: Halo 1 lights an object
from its lightmap texel (and point lights), never from the sky's lights
or ambient. The `soso` combiner draws `base × light` with no scale
([reference](2026-12-05-h1-shaders-reference.md#soso-model)).

### Halo 2: the pass and the default arm

The dynamic object pass (implementation 2 of `tex_bump_shiny`, vertex
shader `lightmap_dynamic_tex_detail`) draws
`2 × albedo × (ambient · n.z + primary · n·L1 + secondary · n·L2)`
(stages 2, 5 and 6, the last `x2`). The record comes from `0x000d4080`'s
default arm (`scnr +0x338` is null on converted and retail maps,
[graphics notes](../../../games/h1/notes/graphics.md)), with `b` the
sampled page texel, `a` the base map clamped to `0.25..0.75`, `l` the
sample vector's length:

| Field | Default arm | Constants |
|---|---|---|
| ambient | `b × (0.4 - 0.1 l) × (0.7 + 0.48 lum(b))` for kinds 0 to 2 (`0.7 + 0.05 lum(b)` for the rest) | `0x45dc68`, `0x44ae8c`, `0x45e2bc`, `0x45dd1c` |
| primary | `b × (0.4 + 0.05 l)`, along the incident pulled into a 15° cone | `0x45dd30`, `0x45dc1c`, `0x467484` |
| secondary | `((1 - l²) b + l² sat(2 a b)) × (0.4 - 0.05 l)`, the opposite way, turned 5° about z | `0x45dc0c` = 2.0, `0x467494` |

### The comparison

A converted page holds `b = C / 2`
([multiplayer structure](../../../games/h1/multiplayer/notes/2026-12-05-multiplayer-structure-reference.md)).
Halo 2's `x2` makes Halo 1's look a record of half Halo 1's lighting:

| Field | Halo 1 ÷ 2 (the target) | Default arm, `l = 1` |
|---|---|---|
| ambient | `0.4 b + 0.015` | `0.3 b × (0.7 + 0.48 lum)`, 0.21 to 0.35 `b` |
| primary | `b` | `0.45 b` |
| secondary | `A × lum(b)`, upward | about `0.35 × sat(2 a b)` |

A top face in full sun (`C = 1`, `n·L = 0.8`) draws `base × 1.0` on Halo 1
(the vertex colour saturates) and about `base × 0.65` from the default
arm (`2 × (0.14 + 0.225 × 0.8)`). So the default arm, not the page scale
and not the sky, makes converted objects darker. Doubling the sample
would bring the primary to 0.9 of Halo 1's but draw the ambient up to
`0.71 C` against `0.43 C`, unsaturated; writing sky lights changes nothing
a lightmap sample reaches.

The live record of Blood Gulch's Warthog (ambient `0.13, 0.12, 0.11`,
primary `0.27, 0.25, 0.22`, secondary `0.27, 0.18, 0.12`) fits the default
arm with `b ≈ (0.57, 0.53, 0.46)`, `l ≈ 1.5` and `a ≈ (0.6, 0.51, 0.46)`
(**S**: solved from the three colours, not read). `l` above 1 is not a
Halo 1 incident length (at most 1): where the sample vector's length
comes from on a converted level is open.

Correction, 2026-12-27: the default arm is not what lights these maps. The
scenario's `gldf` is null and the globals' (`matg +0x180`) is not, so the
build takes that tag's entry
([native-objects-host.md](../objects/native-objects-host.md#the-light-over-a-floor)).
The fit above is of the wrong rule. It has not been made again with the
right one.

### Not done

Matching needs Halo 1's `0x91660` in place of the default arm on a
converted level (ambient, primary, secondary as the target column; the
secondary's direction is the ground's normal, which Halo 2's sample does
not carry). Two ways: the engine builds the record Halo 1's way when the
level is a Halo 1 conversion (needs a marker the engine can read), or the
converter writes a `gldf` whose entry (`0x000d37f0`) approximates it
(primary exact: offset 0, clamps 0..1, cone 0, function 1; the ambient
keeps the arm's `(0.4 - 0.1 l)`; `gldf` is unreviewed,
[lighting.md](../../../formats/tags/lighting.md)). Halo 1's five-point
average is not reproduced by either.

### Halo 1's arm (built)

The engine way is built: `engine::render::object_lighting::light::build`
takes `light::halo1` when `light::halo1_level` finds `h1lm` at the active
`ltmp`'s `+0x38` (written by `h1_convert::structure`, `LEVEL_CONVERTER`
13). The default arm still runs first, so the record's other words
(`+0xc..+0x1c`) are what it leaves; the arm then writes ambient, primary,
the primary's direction (the sample vector negated and normalised; kept
when the vector is zero) and the secondary with direction `(0, 0, 1)`.
`render.object`'s lighting stage reports it as `arm` (`halo1` or
`default`).

The sample's direction length: the vector is stream `0x30`, the converted
incident direction, decoded `(2n + 1) / (2^bits - 1)` per axis, the same
scale as Halo 1's normpacked3, so its length is at most 1. `l ≈ 1.5`
above was solved, not read, and cannot be a lightmap sample's; a primary
of 0.27 needs `b` of at least 0.6 from the default arm, above the half
page's 0.5. So the Warthog's sample likely came from somewhere other than
the page texel (the relit bundle, `engine::sim_lightmap::bundle::light`,
or a model hit); `ray[].light` in `render.object` shows which.

Expected record on Blood Gulch's Warthog with `b` read from
`ray[].light`: ambient `0.4 b + 0.015`, primary `b`, secondary
`A × lum(b)`. With the solved `b ≈ (0.57, 0.53, 0.46)` and
`A ≈ (0.6, 0.51, 0.46)`: ambient `(0.243, 0.227, 0.199)`, primary
`(0.57, 0.53, 0.46)`, secondary `(0.32, 0.27, 0.25)`
(`light/tests.rs`, `halo1_builds_halo_1s_record_at_half_range`). A
half-page texel in full sun (`b = 0.5`) gives ambient 0.215 and primary
0.5.

### The sampled light on Blood Gulch (no blue)

Live, the Warthog's `ray[].light` was `(0.5176, 0.5098, 0.0)`: R5G6B5
`0x8400`, Halo 1's yellow checker (`0xffe0`) halved. Halo 1's Blood Gulch
pages hold the checker between charts (`0xffe0` and `0xf800` in equal
counts on every page, read from the disc); the converter copied chart
rectangles with it, so converted pages carried `0x8400` and `0x8000` (pages
2, 6, 13, 19, 22, 29 of the 30, read from the converted level's image,
`LEVEL_CONVERTER` 13). From `LEVEL_CONVERTER` 15 the converter fills every
texel no lit triangle covers from its nearest covered texel
(`h1_assets::bitmaps::atlas::fill_uncovered`): Blood Gulch's 9,909
padding texels all lie outside the charts and none is left
([multiplayer structure](../../../games/h1/multiplayer/notes/2026-12-05-multiplayer-structure-reference.md#lightmap)).

The decode is right (`0x840e` decodes to `0x848273`). The texel was the
wrong one: the lock (`0x0001d2f0`) sets flags 1 or `0x10`, never 8
(`0x0001d375`), and `0x00136140` deswizzles only under flag 8
(`0x00136257`), so Halo 2 reads a locked page row by row while the page is
swizzled (retail's P8 pages too, flags `0x1209`). On a retail page that is
another texel of the same cluster's page; on a converted page built
before the fill (about 40 % black and part checker) it was often black or
no blue. Halo 1's sampler
(`0x12150`) reads the texel at the coordinates, so on a marked level the
lock keeps flag 8 (`sim_lightmap::sample::texture`, tests
`a_converted_halo_1_page_reads_the_texel_at_its_coordinates` and
`a_retail_level_reads_a_locked_page_row_by_row`, which yields exactly the
live `0x848200`).

