# The light bake's cutouts

Status: Built, with tests written but not yet run. The cutouts serve a custom map's bake ([gpu-lightmaps.md](gpu-lightmaps.md), "Retail is never rebaked") and the tracer bench.
Code: `crates/tools/light-bake/src/mask.rs` (`Masks`), `trace.wgsl` (`covers`, `walk`), `bvh.rs` and `flat.rs` (the CPU walks), `lib.rs` (`World::is_card`), `paths.rs`, `gpu_paths.rs` and `gpu_paths.wgsl` (`shade`), `transport.rs` (`Tracer::take`); `crates/apps/cmd-live/src/lighting/solver/scene/mask.rs` (`Materials`, `through_palette`, `Mask::grid`), `solver/scene.rs` (`GiGeometry::sampled`), `lighting.rs` (`scene_palette`); `crates/formats/tags/src/lighting.rs` (`scene_palette`). Tests: `light-bake/src/sun.rs`, `paths.rs`, `cache.rs` via `tests.rs`; `cmd-live/src/lighting/solver/scene/mask.rs`; `tags/src/lighting_tests.rs`.
Switch: none.

Alpha-tested surfaces (tree leaves, grates) let the bake's light through
where their texture is clear and stop it where it is opaque, on every ray
the bake casts. A cut-out card is a sheet with no inside: light meets it
from both sides.

## How it works

**The cutout.** The bake reads each material's depth pass (layer 10,
else layer 1) as the renderer's `native_render::cutouts::pass_cutout` reads it: its alpha test
or texkill, run by the pixel interpreter on its stage images. Tree
leaves cut out by their bump map's alpha, and the bump map is P8Bump:
one index a texel, whose colour and alpha are the device's default
palette on stages 0..2 ([native-world-materials.md](../world/native-world-materials.md),
"Palettised stage bitmaps"). The bake reads that palette from the disc's
`default.xbe` (`tags::lighting::scene_palette`: 256 words at
`0x00468848`, behind a check of the start-up call at `0x00012608`, as
Studio reads it) and expands a palettised stage image through it
(`mask::through_palette`).

**The mask.** The GPU's tracer reads a bit mask a material that repeats
every UV unit ([gpu-lightmaps.md](gpu-lightmaps.md), "Slices", slice 1's
buffers). `GiGeometry::sampled` fills it from the cutout on a grid of
one cell a texel of the alpha-test image over the repeats its texture
transform puts in a UV unit, 32 to 256 cells each way (`Mask::grid`). The
CPU reads the cutout itself.

**Any-hit.** A hit where the mask is clear is passed over and the walk
goes on, in the nearest-hit walk and in `first_hit`, on both devices:

| Ray | Where the alpha test runs |
|---|---|
| sun visibility, the shade layer's hard rays | `gpu::Tracer` (`trace.wgsl`) |
| path rays and their shadow rays | `paths.rs` through `Bvh::closest`; `gpu_paths.wgsl` through `trace.wgsl` |
| placed lights' shadow rays | `placed.rs`, `transport::light_share` (`Bvh::closest`) |
| receivers' push-out and footprints | `receivers::resolve` through the tracer |
| transport links | `gpu::Tracer` with the cutout's grid (`Cutout::sampled`); a cutout that gives none is traced as solid, then tested on the CPU and the ray sent on past ([live-gi.md](live-gi.md)) |

**Cards.** A cutout that varies is a card (`World::is_card`). A ray that
meets a card's back face lights and bounces off the side it met, in the
paths on both devices (word 6 of a triangle's entry in `gpu_paths.wgsl`'s
blob), and in the transport, which takes the card's one surfel. It is not
a leak and does not mark the texel it left buried. A solid material's
back face stays a leak.

## Rules and limits

- Without the executable, a palettised cutout casts solid on an opaque
  pass and nothing on a transparent one, each named once in the bake's
  warnings (`mask::settle`). Stage 3 holds a lightmap's palette in the
  structure's draw, so a palettised cutout there is refused.
- A texel on a card is lit from its front side alone: the receivers carry
  no material, so a leaf's texel gathers its front hemisphere and the arm
  lights it about its own normal. Halo 2's shaders carry no translucency
  for the bake to read.
- A sun or hard ray whose first hit is a card's back face shades the
  texel, near or far: a card has no inside, so the hit is neither void
  nor contact, and the receivers' push-out does not move a centre out of
  it (`gpu::Tracer::trace_two_sided`, used by `sun::visibility_pages`,
  the shade layer and `receivers::resolve_traced`). A solid's back face
  nearer than a texel stays void.
- `BAKE_VERSION` 15 and transport cache version 13 (`cache::TRACE_SINCE`)
  carry this: every bundle bakes again and every transport is traced
  again.

## Evidence

| Proof | Test |
|---|---|
| a sun through a card with a checkerboard mask lights a checkerboard on the floor, on the GPU and on the CPU; a card whose mask is clear everywhere, or of an empty material, casts no shadow | `sun::tests::a_checkerboard_card_casts_a_checkerboard_of_sun`, `sun::tests::a_clear_card_casts_no_shadow` |
| a path ray passes a card's clear texel to the sky; one that meets a card's back face is lit there and not buried; a solid's back face is | `paths::tests::a_path_passes_a_cards_clear_texel`, `paths::tests::a_cards_back_face_is_lit_not_buried` |
| a card lying just over the floor, its back to it, shades the squares it covers, not void, so they take no lit neighbour's sun | `sun::tests::a_card_back_face_beside_a_texel_shades_it` |
| a P8Bump cutout takes its alpha from the scene palette; without it, it is named; a mask's grid is its image's texels over its repeats | cli `solver::scene::mask::tests` |
| the scene palette is read only behind the retail start-up call | `tags::lighting_tests::the_scene_palette_is_read_only_behind_the_retail_setup_call` |
| the GPU's walks agree with the CPU's on invented rooms with grates and leaves | `gpu::tests::a_million_rays_hit_on_the_gpu_what_the_bvh_hits` |

## Not verified

That Coagulation's tree leaves are P8Bump cutouts on stages 0..2 and now
read as masks: the bake's warnings name any material still cast solid.
The dappled light under the trees against Retail from eye
`[80, -118, 3]`, yaw 0, pitch -0.05.

## Related

[gpu-lightmaps.md](gpu-lightmaps.md), [gpu-paths.md](gpu-paths.md),
[live-gi.md](live-gi.md), [lighting-tiers.md](lighting-tiers.md).
