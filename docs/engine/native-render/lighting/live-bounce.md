# The live sun's bounce

Status: Built, with tests written but not yet run, and no cost measured.
Code: `crates/formats/level-packs/src/live_bounce.rs` (file, schedule, CPU solve), `crates/tools/light-bake/src/live.rs` (`make`), `crates/apps/cmd-live/src/lighting/gi/lightmaps.rs` (`write_live_bounce`), `crates/engine/native-render/src/live_bounce.rs` and `live_bounce.wgsl` (the passes), `program.rs` (`install_bundle`), `gpu.rs` (`sun_frame`). Tests: `content/src/live_bounce/tests.rs`; `light-bake/src/tests/live_bounce.rs` (a shaft lit by a sun turned a quarter bounces onto the wall opposite the newly lit one; a sun moved every frame settles where one set there does; texels either side of a 12° crease whose face normals fall in different facings read the same bounce); the WGSL and layout tests in `native-render/src/live_bounce.rs`; `game-core/src/hot_glue/tests.rs` (the params).
Switch: `render.param gi.bounce` (1) and `gi.bounce.view` (0), in [inspect.md](../../../apps/studio/inspect.md) "Values"; no environment variable.

The first runtime piece of [live-gi.md](live-gi.md), ahead of its G2 to
G5: under Lighting Dynamic with Lightmaps Rebaked, the first sun's bounce
follows the live sun, which Studio drags and scripts move through
`sun_live` like `render.sun`. Nothing else is live: sky, glow, fill and
every other sun stay baked, and Retail, Standard and Vibey draw as
before. The rule that must hold: with the sun where it was baked, the
drawn `ambient` is the bundle's.

```text
bake   transport.h2gi --light_bake::live::make--> <bundle>.h2lb  (beside the .h2lm)
frame  sun_live --> sun map --> relight --> bounce (1/4) --> receive (1/8 pages)
                                                               |
       layer 3 samples ambient' = max(0, ambient + I_live - I_ref) at the texel's taps
```

## How it works

**The file.** `h2 lighting lightmaps` writes
`<bundle>.h2lb` (`level_packs::live_bounce`, version 1) beside each bundle:
the transport's surfels (position, normal, reflectance from the fitted
gain, and whether the first sun's sky lights the cluster), their links
without the sky senders, the sun's direction and `k` as baked, and per
page up to 4 surfel taps a receiver-grid texel ("Taps"), dilated 2
texels and cropped to the taps. It carries the
bundle's state hash and is refused when that differs. The cache's
`Baseline::gain` (cache version 10 and later) is what makes it: a version 9
cache keeps its trace and is fitted again. `BAKE_VERSION` 11 re-bakes
bundles so each gets its file with these taps.

**Taps** (`light_bake::live::taps`). A texel reads the surfels of its
cluster in every facing cell within 1.5 cells whose normal is within 60°
of its shading normal:

| Step | Rule |
|---|---|
| Share | `(1 - d/reach) · ramp`, `ramp` 0 at a normal 60° off, 1 at the texel's own |
| Keep | the 4 largest, each less the 5th largest's share |
| Weight | the kept shares over their sum (the 4 raw shares when they tie at 0) |
| None near | the texel's own surfel alone |

Every share falls to 0 where a surfel enters or leaves the taps, and the
texel's position and shading normal are both continuous over a
triangle's edge, so the bounce is continuous there too. A surfel's cell
holds one surfel per facing (the normal's major axis and sign), so two
triangles of one cliff whose face normals straddle 45° fall in different
facings: taps picked by the triangle's face normal read two different
surfel sets on either side of the edge, and each triangle draws flat at
its own brightness. Only "None near" uses the face normal, to find the texel's own surfel.

**The units.** In page units (stored / 255), a surfel's direct light is
`D = k · scale · max(0, n·l) · vis`, its radiance `R = rho · (D + I)`,
and its indirect `I = Σ w · R[sender]`, the link weights the
transport's. A texel draws its baked `ambient` plus the change of `I`
at its taps since the reference, so with the sun as baked it draws the
bundle exactly. The baked `ambient` holds the fit's fill
([gpu-lightmaps.md](gpu-lightmaps.md), "Units"), which has no direction
and is in neither `I`: the change leaves it as baked.

**The schedule** (`level_packs::live_bounce::Schedule`, the same on the CPU
and the GPU; it counts frames, never the clock):

| Phase | Each working frame | Ends |
|---|---|---|
| Reference | 4 full passes (relight, bounce every surfel) at the baked sun | after 48 passes: `I` is kept as `I_ref` |
| Live | sun map if the direction moved; relight every surfel; bounce surfels `i ≡ f (mod 4)`; receive pages `p ≡ f (mod 8)` | 192 frames after the last change of sun, strength or mode |
| Settled | nothing | the next change |

A drag restarts the live phase every frame and never re-bakes or stalls:
each frame moves `I` one step towards the new sun's fixed point, which
does not depend on the path, so a sun moved every frame for N frames
settles where one set there at once does. The pages change by part of
a bounce a frame, so a drag shows no flicker; the bounce trails the sun
by a few frames.

**The sun map** is the solve's own: 2048² depth, orthographic over the
surfels' bounding sphere, the static world alone (`SunDepth::record_faces`),
redrawn only when the direction changes. A surfel reads a 3×3 block
1.5 texels off its surface along its normal.

**The pages.** Each page with taps gets a live ambient texture
(`Rgb9e5Ufloat`, the bundle page's size, one mip) that replaces the
bundle's `ambient` view in its layers; `cs_receive` writes the cropped
rectangle through a staging buffer. A page with no taps, an object and a
vertex-lit surface keep the baked ambient.

## Interfaces

**Switches** (`render.param`, [inspect.md](../../../apps/studio/inspect.md) "Values"):

| Param | Value | Draws |
|---|---|---|
| `gi.bounce` | 1 (default) | the live bounce in `ambient` |
| `gi.bounce` | 0 | the baked `ambient`, after one sweep that puts it back |
| `gi.bounce.view` | 1 | the live first-sun bounce alone in `ambient`; with `lightmap.view 5` it is the whole picture |

`lighting.state` reports it as `live_bounce`: surfels, links, pages,
`reference` (`solving` or `solved`), `settled`, `mode` (`drawn`,
`alone`, `off`) and `sun_maps` drawn since the install; null when no
BSP holds one.

## Rules and limits

**Cost** (**Estimate**, M1 Max, unmeasured): a working frame relights
every surfel (9 depth loads each), reads a quarter of the links, writes
an eighth of the pages and draws the sun map when the sun moved; a
settled frame costs nothing. On a BSP of 150,000 surfels and 7 million
links that is about 0.1 to 0.3 ms. Memory: the surfels and links once
more on the GPU, 4 bytes a texel of each live page and its staging
buffer, and 16 MB of sun map.

- A page with no taps, an object (`relight::ObjectLight`) and a
  vertex-lit surface keep the baked ambient.
- Only the Dynamic layers (`BundleBatches`' live block) bind the live
  ambient; the other rows bind the bundle's page.
- The live ambient has one mip, so far surfaces under Dynamic sample
  mip 0 of `ambient` where the bundle's chain has smaller ones.
- The sun's bounce is not boosted by `glamour::sun_boost`.
- A `.h2lb` whose state hash is not the bundle's is refused by name and
  the bounce stays baked; so is a bundle with no sun.
- When Dynamic first turns on, the reference costs 12 frames of 4 full
  passes before the bounce moves.
- `render.capture` has no `gi: "converged"` yet: a capture during a drag
  shows the bounce a few frames behind the sun.

## Not verified

- Every cost and the memory on this page; nothing has run on a GPU.
- That 2048² over the BSP's bounding sphere is fine enough for the
  largest outdoor BSPs' surfels.
- That the trail behind a drag reads well on a disc level.
- That Coagulation's cliffs under `gi.bounce.view 1` at sun yaw 95,
  pitch 35 draw smooth across their triangles.

## Related

[live-gi.md](live-gi.md) (the transport and fit it reads),
[lighting-tiers.md](lighting-tiers.md) (row 10 of "Dynamic"),
[gpu-lightmaps.md](gpu-lightmaps.md) (the bundle it sits beside),
[dynamic-lighting.md](dynamic-lighting.md).
