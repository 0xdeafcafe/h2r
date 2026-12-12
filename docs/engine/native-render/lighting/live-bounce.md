# The live sun's bounce

Status: Built; the passes measured on Coagulation and Ascension ([notes/2026-12-08-live-bounce-speed.md](../notes/2026-12-08-live-bounce-speed.md)). Water (see "Water") is built the same way: no map with water baked.
Code: `crates/formats/level-packs/src/live_bounce.rs` (file, schedule, CPU solve), `crates/tools/light-bake/src/live.rs` (`make`; `water_patches`, `water_taps`), `crates/apps/cmd-live/src/lighting/solver/scene.rs` and `scene/mask.rs` (`GiGeometry::water`, `Materials::for_gi`), `crates/apps/cmd-live/src/lighting/gi/lightmaps.rs` (`write_live_bounce`), `crates/engine/native-render/src/live_bounce.rs` and `live_bounce.wgsl` (the passes), `program.rs` (`install_bundle`), `gpu.rs` (`sun_frame`, `bounce_frame`), `game-render/src/native_world_glue.rs` (`WorldPass::sun_frame`: the bounce alone under Evolved). Tests: `level-packs/src/live_bounce/tests.rs` (`a_bundle_texel_blends_the_grid_texels_about_it` among them); `light-bake/src/tests/live_bounce.rs` (a shaft lit by a sun turned a quarter bounces onto the wall opposite the newly lit one; a sun moved every frame settles where one set there does; a texel over a surfel that gathers nothing draws its receiver's gather; texels of two facets with one shading normal draw the same bounce); the WGSL and layout tests in `native-render/src/live_bounce.rs`; `native-render/src/live_bounce/gpu_tests.rs` (the passes on a device draw each texel as `Solver` does, in each mode); the bench `native-render/examples/live_bounce_bench.rs` (a real `.h2lb`'s passes timed, and its fixed point compared with another build's); `game-core/src/hot_glue/tests.rs` (the params).
Switch: `render.param gi.bounce` (1) and `gi.bounce.view` (0), in [inspect.md](../../../apps/studio/inspect.md) "Values"; no environment variable.

The first runtime piece of [live-gi.md](live-gi.md), ahead of its G2 to
G5: with the bundle's `ambient` drawn (`Mode::Drawn`; no Lighting row value
reaches it now that Lighting offers Retail and Dynamic), the first sun's
bounce follows the live sun, which Studio drags and scripts move through `sun_live` like
`render.sun`. Nothing else is live: sky, glow, fill, the direct sun's
shade and every other sun stay baked, and Retail draws as before. The rule
that must hold: with the sun where it was baked, the drawn `ambient` is
the bundle's. Lighting Dynamic runs the same passes with every source
live and no baked `ambient` ([dynamic-live-gi.md](dynamic-live-gi.md)); this page
is the part both share.

```text
bake   transport.h2gi --light_bake::live::make--> <bundle>.h2lb  (beside the .h2lm)
frame  sun_live --> sun map --> relight --> bounce (every surfel) --> gathers --> receive (1/8 pages)
                                                                                     |
       layer 3 samples ambient' = max(0, ambient + E_live - E_ref), E over the texel's gather
```

## How it works

**The file.** `h2 lighting lightmaps` writes
`<bundle>.h2lb` (`level_packs::live_bounce`, version 5, in a zstd frame:
[gpu-lightmaps.md](gpu-lightmaps.md#on-disk)) beside each bundle:
the transport's surfels (position, normal, reflectance from the fitted
gain, and whether the first sun's sky lights the cluster), their links
without the sky senders, the sun's direction and `k` as baked, each
receiver-grid texel's gather ("Gathers"), and per page which gather each
texel reads, dilated 2 texels and cropped to the texels with one. It
carries the bundle's state hash and is refused when that differs. The
cache's `Baseline::gain` is what makes it. Each bake writes the file with these gathers and Dynamic's fields (sky visibility, lamps, glow, fill, clusters; [dynamic-live-gi.md](dynamic-live-gi.md), "Interfaces"), and each gather's smooth shading normal, which Dynamic's arm lights the live sun's facing on ([live-sun-facing.md](live-sun-facing.md), "The smooth normal").

The making takes the transport, the fit and the level alone, none of the
bake's pages. The Halo 2 bake makes the file beside its pages
(`lightmaps::make_live_bounce`, on the cores while the bake waits on the
device) and writes it once the bundle is (`lightmaps::write_live_bounce`);
the converted Halo 3 level's makes and writes it after its own pages
(`lightmaps::live_bounce_line`).

**Gathers** (`light_bake::live::gather`). A texel's light is its own
receiver's gather: the transport's links of the texel receiver, traced
from the surface about the texel's shading normal, the same gather the
offline solve gives a receiver. It joins the links of the receivers
beside it on the grid that share its chart and whose shading normal
agrees with its own by 0.9:

| Step | Rule |
|---|---|
| Join | each surfel's share is the mean, over the texel and its joined neighbours, of their links' weights to it; sky senders are left out |
| Keep | the 32 largest shares (`MAX_GATHER`); each dropped share added to the kept surfel nearest it, so the gather still sums to the whole and a far wall's light stays on it |
| Store | each a surfel and its share in 12 bits (`live_bounce::tap`) |

Each gather is summed in its thread's own work space, a slot a surfel
(`live::GatherWork`), and a dropped share's nearest kept surfel is found
by squared distance, with the roots taken for the least and for those that
could round to its length (`live::NEAR_SURE`, `live::nearest`). The shares,
their order and the surfel each dropped share lands on are those of
summing them in a tree over every root (`live::gather_tests`); the bake's
cost of them is in
[notes/2026-12-09-bake-critical-path.md](../notes/2026-12-09-bake-critical-path.md).

A texel draws `E = sum of share * R[surfel]` at the live sun, so its
bounce follows its smooth shading normal across a faceted cliff as the
bundle's `ambient` does, and a texel whose nearest surfels gather nothing
still draws what its receiver sees. A receiver's rays leave the smooth
surface over its facet, spread over its texel's footprint, and a
direction below the facet is dropped and drawn again rather than
mirrored ([live-gi.md](live-gi.md), "Normals"), so the receivers of two facets of one
smooth surface gather alike and a texel's sky openness and bent direction ([dynamic-live-gi.md](dynamic-live-gi.md)) and its shares do not
step at a facet edge.

Surfels are not read at a texel; they carry the
bounce between themselves. A surfel's normal, and the facing that keys
its cell, is the mean over its area of the smoothed shading normal
(`transport::smooth_normals`: at each corner, the area-weighted face
normals of the cluster's triangles that share the point and face within
60 degrees), so the facets of a cliff take the sun, gather and send as one
smooth surface, a cell of a cliff near 45 degrees is one surfel rather
than one a triangle, and its bounce paints no triangles on what it
lights; a wall meeting a floor keeps its edge. A surfel stands on the
surface: on the smooth surface over its cell's sub-centroid nearest the
cell's mean, from where it gathers and the sun map tests it (the mean
itself sits under a bump or a convex crease,
[notes/2026-12-07-coagulation-bounce-alone.md](../notes/2026-12-07-coagulation-bounce-alone.md)).
One over half of whose rays still meet back faces takes the mean of its
cell neighbours' links (`transport::mend_buried`), so it is no dark
sender.


**The units.** In page units (stored / 255), a surfel's direct light is
`D = k · scale · max(0, n·l) · vis`, its radiance `R = rho · (D + I)`,
and its indirect `I = Σ w · R[sender]`, the link weights the
transport's. A texel's `E = Σ share · R[surfel]` over its gather is in
`ambient`'s units, as a receiver's gathered light is
([gpu-lightmaps.md](gpu-lightmaps.md), "Units"). A texel draws its baked
`ambient` plus the change of `E` since the reference, `R_ref` kept as each
surfel's radiance at the baked sun, so with the sun as baked it draws the
bundle exactly. The baked `ambient` holds the fit's fill
([gpu-lightmaps.md](gpu-lightmaps.md), "Units"), which has no direction
and is in neither `I`: the change leaves it as baked.

**The schedule** (`level_packs::live_bounce::Schedule`, the same on the CPU
and the GPU; it counts frames, never the clock):

| Phase | Each working frame | Ends |
|---|---|---|
| Reference | 4 full passes (relight, bounce every surfel) at the baked sun | after 16 passes (`REFERENCE_PASSES`): each surfel's `R` is kept as `R_ref`, and each gather's `E_ref` (`cs_keep_gathers`) |
| Live (`Drawn`) | sun map if the direction moved; relight and bounce every surfel; receive pages `p ≡ f (mod 8)`, and every page on the last frame | 12 frames (`SETTLE_PASSES`) after the last change of sun, strength or mode |
| Settled | nothing | the next change |

Twelve passes from another sun's fixed point leave every surfel within
0.03% (Coagulation) and 0.06% (Ascension) of the new one, and the frame it
settles on receives every page, so what stays drawn is the last pass's.

A drag restarts the live phase every frame and never re-bakes or stalls:
each frame moves `I` one step towards the new sun's fixed point, which
does not depend on the path, so a sun moved every frame for N frames
settles where one set there at once does. The pages change by a bounce
a frame, so a drag shows no flicker; the bounce trails the sun by a few
frames.

**The sun map** is the solve's own: 2048² depth, orthographic over the
surfels' bounding sphere, the static world alone (`SunDepth::record_faces`),
redrawn only when the direction changes. The structure's alpha-tested
parts draw with their cutout (`world_cut`, the sun cascades' `world_cutouts`
read through the stage palettes), so leaves let the sun through where
their texture is clear. A surfel reads a 3×3 block
1.5 texels off its surface along its normal.

**The pages.** Each page with gathers gets a live ambient texture
(`Rgb9e5Ufloat`, the bundle page's size, one mip) that replaces the
bundle's `ambient` view in its layers; `cs_receive` writes the cropped
rectangle through a staging buffer. First `cs_gather` lights each
gather of the received pages once (its sum over the surfels' radiance,
less `E_ref` and with its water in the `Drawn` mode, or Dynamic's whole texel
light), one dispatch over the slice's list of gathers made at install;
then each bundle texel blends the lit gathers of the four grid texels
about its centre, bilinear (`Page::grid_taps`, the shader's `gather_at`
and `texel_light`): on a grid the page's size that is its own grid texel
alone. A gather is read once a frame, not once for each of the up to 16
bundle texels that blend it.

**A level-1 grid.** The writer lays a
level-1 grid's gathers on the page's own size first (`live::refine`):
each covered texel takes the gather of the nearest coarse texel of its
own chart among the 4 by 4 about it, and the gutter is spread from them.
Blended across charts, a coarse texel's gather crossed an atlas seam and
drew a bright or dark line along terrain triangle edges (Coagulation's
receivers are at level 1). A tap with no gather drops out and the rest
carry the whole.

One storage buffer holds the gathers' rows, their words,
every page's texels and each receive slice's list of gathers. The
surfels' radiance is kept as halves, 8 bytes a surfel (`half_bits`, by
hand: `pack2x16float` needs a capability naga's default validation
lacks), since the links and the gathers read it at random. A page with no gathers, an object and a
vertex-lit surface keep the baked ambient.

## Interfaces

**Switches** (`render.param`, [inspect.md](../../../apps/studio/inspect.md) "Values"):

| Param | Value | Draws |
|---|---|---|
| `gi.bounce` | 1 (default) | the live bounce in `ambient` |
| `gi.bounce` | 0 | the baked `ambient`, after one sweep that puts it back |
| `gi.bounce.view` | 1 | the live first-sun bounce alone in `ambient`; with `lightmap.view 5` it is the whole picture |
| `gi.water` | 1 (default) | the light water reflects onto its surroundings, under Dynamic; 0 none ("Water") |

`lighting.state` reports it as `live_bounce`: surfels, links, pages,
`reference` (`solving` or `solved`), `settled`, `mode` (`live` under
Dynamic, `drawn`, `alone`, `off`), `phase` (`reference`,
`burst`, `trickle`, `settled`; the `Drawn` mode's live phase reads `trickle`),
`passes` (full bounce passes since the install), `lamps`, `lamp_taps`,
`clusters` and `sun_maps` drawn since the install; null when no BSP holds
one.

## Water

Water takes part in the lighting two ways: it lets light through, and it
sends the sun's and the sky's reflection to what sees it. A water
material is one whose shader template sits in a `water` folder
(`scenario_edit::scene::is_water_template`).

| Part | Rule |
|---|---|
| In the trace | water is no surface a ray meets: `solver::Materials::for_gi` gives it no coverage and `GiGeometry::water` keeps its triangles apart. The bed under a river or a lake is lit by the sun and the sky and seen through the water; the transport has no surfel on water (`cache::VERSION` 13) |
| Patches | `light_bake::live::water_patches` cuts the surface into pieces of at most 1.5 world units, joins the pieces of one cell and facing into a patch at their area-weighted mean, normal up, at most `MAX_WATER` (65,536), the largest kept |
| Taps | each surfel and each gather (the receiver it comes from) keeps up to `MAX_WATER_TAPS` (6) taps to the patches that face it and that it faces, within 30 world units, by form factor `cos_r * cos_w * A / (pi d^2)`; a clear line is traced for the 12 largest (water blocks nothing). A tap is a `lamp` word (patch, form factor) and a `sky_word` direction from the patch to the receiver. A bed under the water, or a surface facing away, gets none |
| Light | `water_radiance`: the sun's glint, a lobe `(N + 1) / 2 * cos^N` (`N` 48) about the mirror direction of the sun, from the sun's irradiance on the patch (through the sun map) times Fresnel `0.02 + 0.98 (1 - cos)^5` at the sun's angle; and, under Dynamic, the sky's mirror image, the patch's cluster's flat sky times `gi.sky` times Fresnel at the view's angle |
| Where it lands | a surfel adds it to the light it reflects (`R = rho * (D + I + water) + M`), so it bounces on; the meter reads `D + I` and leaves it out. A texel adds it to its sum before the key and exposure (Dynamic), or to `ambient + E_live - E_ref` (Evolved) |

The reference's passes leave water out, so `E_ref` is the baked light and
The `Drawn` mode's `E_live - E_ref` carries the water whole: with the sun at its baked
place a texel by water draws the bundle plus what the water adds; the
bundle's pages are not re-baked. `gi.water` (1) scales it, 0 draws none
and a map with no water draws as before. The CPU reference is
`level_packs::live_bounce::water_in` and the shader's `patch_light` and
`water_in`; the tap's direction is 8 bits an axis.

Water blurs by the lobe alone: a tap's direction is fixed at the bake and
the patch is flat and still, so waves and ripples do not move the glint, and
the patches have no colour of their own (the look's tint and the bed seen
through it are not drawn into the light).

## Rules and limits

**Cost** (M1 Max, measured with the bench while another game drew on the
same GPU; [notes/2026-12-08-live-bounce-speed.md](../notes/2026-12-08-live-bounce-speed.md)):
a working frame relights every surfel (9 depth loads each), reads every
link, lights an eighth of the gathers and writes an eighth of the pages
(every gather and page in a burst and on the frame that settles), and
draws the sun map when the sun moved; a settled frame costs nothing.

| Coagulation BSP 0 (150k surfels, 2.9M links, 221k gathers, 2.8M texels) | GPU a frame | Frames to settle |
|---|---|---|
| `Drawn`, a sun change | about 2.1 ms (links 1.1, gathers 0.4, receive 0.4, relight 0.2) | 12 |
| Dynamic, a sun change | about 2.8 ms | 12 |
| Dynamic, a drag (a burst every frame) | about 4.9 ms (gathers 1.9, receive 1.7, links 1.0) | 12 after it stops |

Memory: the surfels and links once more on the GPU, the gathers (4 bytes
a word, up to 32 a receiver) and their slices' lists, 32 bytes a gather
of lit light and `E_ref`, 4 bytes a texel of each live page and its
staging buffer, and 16 MB of sun map.

- A page with no gathers, an object (`relight::ObjectLight`) and a
  vertex-lit surface keep the baked ambient.
- A texel's gather is its receiver's 256 rays, joined with up to 8
  neighbours'; a texel whose receiver saw only sky draws no sun bounce.
- The bake's log line gives the surfels, the gathers, how many meet no
  surfel and the share of their rays on surfels; the seconds it prints for
  the live bounce are the making's own, which run beside the pages' bake.
- The sun's bounce is not boosted by `glamour::sun_boost`.
- A `.h2lb` whose state hash is not the bundle's is refused by name and
  the bounce stays baked; so is a bundle with no sun.
- Dynamic's layers (`BundleBatches::layers`' live block)
  bind the live ambient; Retail binds the bundle's page. The `Drawn` mode has no
  frame of its own for the sun, so `GpuWorld::bounce_frame` records the
  passes alone (`native_world_glue.rs`, `WorldPass::sun_frame`).
- The live ambient has one mip, so far surfaces under Dynamic
  sample mip 0 of `ambient` where the bundle's chain has smaller ones.
- When Dynamic first turns on, the reference costs 4 frames
  of 4 full passes before the bounce moves.
- `render.capture` has no `gi: "converged"` yet: a capture during a drag
  shows the bounce a few frames behind the sun.

## Not verified

- The costs on another GPU than the M1 Max's, and on the Quest.
- That 2048² over the BSP's bounding sphere is fine enough for the
  largest outdoor BSPs' surfels.
- That the trail behind a drag reads well on a disc level.
- That Coagulation's cliffs under `gi.bounce.view 1` and `lightmap.view 5`
  at sun yaw 5 and 95, pitch 35 draw smooth across their triangles, and
  that its ground draws a bounce.
- That a gather of 32 joined links has noise below what a drag shows.

## Related

[live-gi.md](live-gi.md) (the transport and fit it reads),
[lighting-tiers.md](lighting-tiers.md) (row 10 of "Dynamic"),
[gpu-lightmaps.md](gpu-lightmaps.md) (the bundle it sits beside),
[dynamic-lighting.md](dynamic-lighting.md).
