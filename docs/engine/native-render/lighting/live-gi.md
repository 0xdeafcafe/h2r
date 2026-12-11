# Live GI: the bounce computed every frame

Status: Partly built. G0's census and G1 (the offline transport, CPU solve, fit, fill and report) have implementations and unit tests on invented rooms, and its first disc run (03a BSP 0) explains 61.8% with a 41.9% median held-out error ([note](../notes/2026-12-05-gi-checkpoint-03a.md)); `gilab` and G0's M3 numbers are not built, and no runtime slice (G2 on) is. The live sun's bounce ([live-bounce.md](live-bounce.md)) is built, with tests written but not yet run nor measured. The checkpoint is met on explained share and not on error.
Code: `crates/tools/light-bake/src/` (`transport.rs` the trace and products, `bvh.rs`, `solve.rs` the CPU solve, `fit.rs` calibration and fill, `cache.rs` the file), `crates/apps/cmd-live/src/lighting/gi/` (`disc.rs` the BSP's inputs, `bake.rs` the verb), `crates/apps/cmd-live/src/lighting/solver/gi_inputs.rs` (receivers), `solver/scene.rs` (`gi_geometry`), `solver/lamp.rs` (`baked`), the census in `crates/apps/cmd-live/src/lighting/census.rs`. Tests: `light-bake/src/tests.rs`, and the unit tests in `light-bake/src/bvh.rs`, `light-bake/src/transport.rs`, `gi/disc.rs` and `census.rs`.
Switch: none. It is what the `dynamic` value of the Lighting row (`H2_LIGHTING`, listed in [switches.md](../../../runtime/switches.md)) computes for indirect light.

The indirect light of the opt-in `dynamic` lighting mode, solved every
sim tick from the live sun, sky, lights and glowing materials instead of
read from Halo 2's baked lightmaps. [dynamic-lighting.md](dynamic-lighting.md)
designs the mode's direct sun over a baked indirect term `I`; this page
replaces `I` with a live one and keeps that page's cascades, layer-3
composition and setting. Retail lighting stays the default. The rule that
must hold: the solve is a function of the scenes drawn since the last
cut, with no random number and no clock in it, so a frame at `alpha = 1`
is the 30 fps frame of that tick and the simulation cannot tell the mode
is on.

Written from the code and docs on master, the `wgpu` 30.0.2 sources the
workspace builds, and public sources. No leaked build or archive was
opened, and none may be for this work. Evidence labels are those of
[dynamic-lighting.md](dynamic-lighting.md) ("Evidence labels"), with one
more: **Guess**, a cost with no measurement of anyone's behind it.

```mermaid
flowchart LR
  subgraph Offline["Offline, once per BSP"]
    T[CPU BVH trace] --> C[(transport cache: links, surfels, receivers, probes)]
    T --> F[fit to retail lightmap, fill]
  end
  subgraph Tick["Every scene"]
    L[live sun, sky, lights, glow] --> R[relight, bounce, receive, probes]
    C --> R
    R --> P[live lightmap pages]
  end
  P --> W[layer 3 samples the page]
```

## Summary

- **Technique: relit transport.** A level's geometry never changes, so
  what each surface sees is traced once per BSP, offline, and cached. At
  run time nothing is traced: compute passes light a set of surface
  samples from the live sources and gather their light through the
  cached links into pages laid out as the retail lightmap is.
- **Cost:** 0.6 to 1.3 ms of GPU time per display frame at 60 fps, half
  that at 120, the same at every render scale (**Estimate**, "Budget").
  The world's indirect light costs no more per pixel than retail's: one
  fetch of a page. The sun's cascades add the 2 to 3.5 ms
  dynamic-lighting.md gives them. Nothing here is measured on an M3.
- **Mood** is kept by a fit, per BSP, of the sources' strengths to the
  retail lightmap, and by keeping the light no source on the disc
  explains as a static fill.
- **It cannot** see geometry that moves: a closed door passes bounce
  until slice G7, and a vehicle neither blocks nor reflects it.
- **Go or stop** after G1, which needs no renderer work: the offline
  solve must reproduce three retail levels' lightmaps from the disc's
  own sources ("The checkpoint").

## Technique choice

| Technique | GPU ms at 4x and 60 fps | Verdict |
|---|---|---|
| DDGI probes (ray queries or a compute BVH) | 5 to 10 with lookup | No. Over budget before the sun; probes interpolate across Halo's thin walls (dynamic-lighting.md, approach b2) |
| Distance fields or voxels, in software | 8 to 20 | No. Final gather grows with the pixels |
| Surfel GI from the screen | 3 to 8 | No. Needs ray queries each frame and a temporal filter |
| Radiance cascades | 4 to 10 | No. The screen-space form loses light from behind the camera |
| Screen-space GI | 1.5 to 4 | Not as the base. The renderer has no motion vectors |
| Light propagation volumes | 0.3 to 1 | No. Nothing occludes inside the volume |
| **Relit transport** (this page) | **0.6 to 1.3**, no added per-pixel work | **Yes** |

All figures are **Estimate** or **Guess**, priced at 0.09 ms per million
texture taps on a base M3; the bases, the published numbers and the
sources are in [notes/live-gi-technique.md](../notes/live-gi-technique.md).
Probes are kept for objects only, relit by the same solve. A
screen-space pass stays an option for contact shade under objects
("Risks and open choices").

Why relit transport fits this game:

- **The level is small and static.** Zanzibar's BSP is 12,462 cluster
  triangles and 3,727 in instance definitions (**V**,
  [notes/vibey-lighting.md](../notes/vibey-lighting.md)). Tracing it once is
  cheap, with a CPU BVH of the structure geometry that this design
  depends on and does not build.
- **4x pixels are the scarce thing.** Every per-pixel technique pays
  4.92 M times. This one pays per surface sample and per lightmap texel,
  and the frame samples the result as retail samples its lightmap.
- **Nothing is stochastic at run time**, so there is no noise to filter,
  no hysteresis and no flicker.
- **No interpolation across walls for the world.** Each texel's links
  were traced from that texel against the real triangles.
- Shipped precomputed-transfer systems work this way: lightmap pixels
  with stored sample points and weights relit by a runtime solve
  (Enlighten), and probes holding a small G-buffer of surfels relit each
  frame (The Division).

Ray queries on Metal are usable for an experiment and are not a
dependency: `wgpu` 30.0.2 gates them behind macOS 15 and an `unsafe`
experimental-features device, rebuilds an acceleration structure whole
every frame, and returns no hit vertices. Everything the design runs is
core WebGPU: compute passes over storage buffers and buffer-to-texture
copies. Slice G0 times ray queries on the M3 in a lab tool, so the "No"
above rests on a number.

## How it works

The offline half ("Transport, offline", "Calibration and the fill") is
built as slice G1 describes, with the choices named in "The bake's
choices"; the rest is the design, in the present tense.

### Transport, offline

`h2 lighting bake <map> --bsp N --out DIR` reads the owner's disc and
writes one transport cache per BSP (`transport.h2gi`, keyed by map, map
checksum, BSP, structure checksum and bake version, `light_bake::cache::VERSION`, 17),
with `fit.json` and `report.md`, to a directory outside Git; slice G3
installs it into the cache directory.

A change to the fit alone needs no trace: `--from DIR` reads an earlier
run's `transport.h2gi` (refused when its key or receiver count differ, or
its version is older than `cache::TRACE_SINCE`, 17) and runs the solve and fit,
about a minute against four. A cache version that changes the fit's
layout and not the trace keeps the older trace readable: `cache::read`
gives its transport and no baseline, and `h2 lighting lightmaps` and the
game's bake fit it again rather than trace it. A change to which sky a
cluster sends its escaping rays to changes the trace, and moves
`TRACE_SINCE` with `VERSION` (9: the lighting selector; 10 adds the fitted gain to the baseline, 11 the fill kept apart, `Baseline::fill`, and 12 the placed lights' fitted scales, `Baseline::lights`, all keeping 9's trace; 13 changes the trace again, water no longer a surface a ray meets; 14 the fit's tints on 13's trace; 15 changes the trace again, rays from the smooth surface; 16 changes it again, rays from the facet; 17 changes the links, a dropped sender folded by direction, so `TRACE_SINCE` is 17).
`--gains A,B,..` sets the fit's gain grid (`fit::Config::gains`).

It traces the level's render geometry (clusters and placements, each
material's alpha test applied at the hit). With a GPU device
(`transport::Inputs::gpu`) the rays go through the compute tracer
(`gpu::Tracer`) a million at a time, one batch in flight (`submit`,
`collect`) or, when no cutout is tested on the CPU, kept on the device
(`submit_resident`): the CPU readies run `r + 1` while the device traces
and folds run `r` (below). A run's rays go sorted by direction (8 by 8 octahedral
bins, stable), which changes no ray. A material whose cutout is uniform is
traced as solid or empty (`Cutout::uniform`), one whose cutout varies with
the grid the cutout gives (`Cutout::sampled`, the grid the main bake's tracer
tests), so the alpha test runs in the trace and no ray is sent on. A cutout
that gives no grid has its varying materials traced as solid; the CPU tests a
hit on one with the cutout, and a ray let through is sent on past the hit on
the device (`flat::Ray::after`, up to `transport::SEND_ON_ROUNDS`), then on
the CPU BVH. The points go 4,096 at a
time (`transport::GATHER_RUN`), each folded into links: on the device
(below) or by its worker on the CPU. Under 128 MiB held (`transport::run_bytes`). `transport::Phases` (from
`build_timed`) is printed after each BSP's transport line; `resolve` (nothing but that fallback) splits
into the cutout's tests at hits and the rays traced on the CPU. The line also times
`smooth` (the triangles' corner normals), `points` (the gathers' points and rows made), `group` (each batch's rays put in the walk's order, `Tracer::group`, made while the device traces the batch before), `upload` and `dispatch` (the rays put on the device, and the dispatch bound, recorded and submitted: `Tracer::submit_grouped`), `release` (a batch's buffers dropped), `fold` (hits merged into links on the CPU, the remainder) and `fold (gpu)` (the fold's slots uploaded and dispatched, and its rows waited for and read back), `sink` (each folded point's rows appended on the calling thread), `assemble` (the result put together and the working buffers dropped), `index`, `mend`, `probe grid` (the probe grid laid out),
the whole (`total`) and what the phases leave out (`left over`). The surfel grid is counted per size and summed once, by run, on every core and merged by shard (`transport::count_cells`, `surfel_cells`); a size over the cap is refused on its count alone. The probe grid is cut into runs of rows on every core, and a spacing over the cap stops once the count passes it (`transport::probe_grid`). The fold is on the device unless `transport::build_timed_on` is given `FoldOn::Cpu` (the reference, `transport::par_fold`: a run's folds go over every core, a worker clearing one sender map between its points; its links are the fresh map's, `tests::the_fold_by_runs_is_the_serial_fold`). A point's rays are taken in three passes (`Tracer::take_all`: cells and distances, every surfel lookup, the senders merged), a sky ray's bin is read from a grid over the octahedral map where one bin is nearest to the whole cell and scanned elsewhere (`transport::SkyTable`, `tests::the_sky_table_is_the_scan`); the links are `take`'s per ray (`tests::take_all_is_take_per_ray`). The CPU's fold reads a point's
256 records in one pass before it takes any (`Gathered`'s map is sized for a point's
senders), so the cache misses of the direction-ordered read-back overlap.

On the device the fold is `gpu_fold.rs` and `gpu_fold.wgsl`, which do what `Gathered::fold` does, one workgroup
a point and one invocation a ray of its 256, after the trace on the same
queue. A run's hits stay in the tracer's buffers (`Tracer::submit_resident`,
`with_resident`); the CPU uploads only each ray's slot (where the batch's
direction grouping and the transport's own ordering put it) and each
point's sky, and reads back the folded rows: per point 20 words of meta (back,
lost, link count, 16 mean distances), 48 links and, for probes, 48
directions. No run's hits are read back.

Per ray the shader maps the hit to its sender as `take_all` does: a miss to
the sky bin (the octahedral grid, scanned where the grid holds none), a back
face to a back count, a front face to the surfel of its cell by the smoothed
normal's facing (`Tracer::hit_facing`; the mixed triangles' corner normals
are in the tables), the cell found in an open-addressing hash table of the
surfels (`gpu_fold::hash`) and else the nearest surfel of the 27 cells round
it by distance, ties to the lower index. The point's keys (sender, ray) are
sorted in the workgroup (bitonic), so a sender's rays lie together in ray
order and every sum (a sender's direction sum, a distance bin's mean) is
taken in the order the CPU's map takes it, whatever the device's schedule:
the same run gives the same rows. Senders are ranked by count then sender;
the top `MAX_LINKS` are kept and one invocation gives each dropped sender's
count and direction to the kept sender of its kind nearest it in direction,
in rank order, each seeing the directions the ones before it moved (as
`Gathered::links_to`). The units are the counts (the largest-remainder step of
the CPU's fold is the identity once every dropped sender is given away).

The CPU's fold stays the reference: `tests::the_device_fold_gives_the_cpu_folds_links`
builds the transport twice on the device, folding on each, and holds the
links, back and lost rays, mean distances and probe directions to the
CPU's. They part only where the device's arithmetic puts a hit's point in
the next surfel cell (a unit a ray) or ties two directions. A cutout tested
on the CPU (no grid) reads the run's hits back for the send-on rounds, then
uploads the resolved records for the device's fold (`Folder::start_uploaded`);
a paced share (`pace`) does the same, and with no device the fold is the
CPU's.

The fit prints its
own line, `fit phases` (`fit::Fitted::timings`): the groups' direct light and bounce solves run
together (`par_each`), and `solve::converge` tests convergence by chunks on the workers.
The scale passes (`fit::scales_joint`) sum the normal equations over chunks of
`ROW_CHUNK` fit rows on every core, added in chunk order (the sums do not
depend on the core count), and the residuals and their weights are made on
every core. Three bars end work early, each a named const in `fit.rs`:
`IRLS_BAR` stops a combination's reweighted passes once no group's strength
moves by more than that share of the largest; `GAIN_BAR` stops the gain rounds
once a round lowers the best held-out median by less than it (the median over
the gains is a bowl, so the gains after the bottom are not tried); `FILL_BAR`
stops the fill's passes once no receiver's term moves by more than that share
of the largest gap. The fill's owner lookup, means and low-pass run on every
core, and its first, dead solve is not made. The result equals the full run
within the bars (`tests::the_sparse_passes_equal_the_dense_ones_within_the_bar`).

The page receivers do not read the transport or the fit, so the verb resolves
them into the receivers' cache on a thread of its own while the transport and
fit run (`light_bake::prepare_receivers`, called in `gi/lightmaps.rs`): the
wall time of the two is the longer, and the bake that follows finds the
cache. A failure there leaves the bake to resolve them itself.

`Bvh::new` cuts each node by the surface area heuristic (16 centroid bins on
each axis, a traversal costed as one triangle test, leaves of up to 8) and
builds the top levels on threads. Below depth 24 it halves at the median, so
no leaf is over `bvh::MAX_DEPTH` (52) deep and the walk's stack of 64
(`bvh::STACK`, `trace.wgsl`) cannot overflow. The tree is deterministic and
the closest hit does not depend on it. `rooms::tests` count nodes and
triangles per ray against `Bvh::median` (the old build, test-only) and
compare hits.

The links are then the CPU's but for a ray Metal's fast math parts at an
edge (`tests::the_gpu_transport_gives_the_cpus_links`: under 1% of the
link units). With no device the CPU BVH traces every ray, the same on
every host. A ray that meets a back face is dark, but a card's (`World::is_card`)
takes its surfel; a ray that leaves the level is sky.

| Product | What it is | Size (**Design** caps; G0 counts the levels) |
|---|---|---|
| **Surfels** | Senders: one sample per occupied cell of a 0.3 world unit grid (coarser where a BSP would be over 150,000; the transport keeps the size, `transport.rs` `surfels`), per facing of the smoothed shading normal and cluster, over all static surfaces. Position (on the smooth surface over the cell's sub-centroid nearest its mean), normal, area, albedo, emission group, cluster | at most 150,000 a BSP; 03a BSP 0 needs a 0.42 unit grid |
| **Receivers** | Where the result is read: the retail lightmap pages' covered texels (level 1 of a page when the BSP is over the cap), and the vertices lit per vertex (streams `2e`, `2f`). Position and normal from rasterising each lit triangle in lightmap space, as the split's step 1 does | at most 500,000 |
| **Probes** | For objects: a 1 world unit grid inside each cluster's bounds, less those in solid ([collision.md](../../../formats/tags/collision.md)) or seeing mostly back faces. Nine SH coefficients per channel, the basis the retail probes use ([lighting.md](../../../formats/tags/lighting.md)), and a small map of mean hit distance | at most 8,000 |
| **Links** | For each surfel, receiver and probe: 256 cosine-weighted rays, their hits merged by the surfel hit, the weakest dropped. A link is a sender index, a weight and a gate in 32 bits; probe links add a direction | 32 to 48 a receiver; 64 MB a BSP resident |
| **Sky senders** | 32 directions that rays leaving the level are binned to | fixed |
| **Light footprints** | Per placed light, the surfels it reaches and how much of it each sees | small |
| **Gates** | Up to 15 doors per BSP whose closed pose blocks links ("Dynamic objects") | 4 bits a link |
| **Baseline** | The converged solve with the fitted static sources, and the fill ("Calibration") | one value per surfel, receiver and probe |

Tracing is about 170 M rays for a BSP at the caps. On the CPU BVH it
took 69.5 s for 01a_tutorial BSP 0 on the lab Mac (job 0030); on the
device the rays are seconds and the CPU's share is making the rays and
merging the hits, over every core.

### The bake's choices

How `crates/tools/light-bake` makes each product, and what it
does not do yet:

| Part | Choice | Not done |
|---|---|---|
| Rays | 256 a point, Hammersley, turned by a hash of the point's index: no random number, the same on every host. Cosine-weighted for surfels and receivers, uniform for probes. A surfel's and a receiver's rays leave the smooth surface over their facet; a texel receiver's spread over 16 footprint points; a direction below the facet is dropped and the next candidate drawn ("Normals") | |
| Links | merged by sender, the strongest 48 kept (`MAX_LINKS`); each dropped sender's rays go to the kept sender of its kind (surfel or sky) nearest it in direction (`Gathered::links`), so a point's weights still sum to the rays that found a sender and a far wall's light stays on it | |
| Bounce colour | each material's base map mean, from its smallest 2D level, luminance held in 0.05 to 0.85 | the mean over each surfel's footprint, and the tint of a pass that multiplies one |
| Emission | `shad +0x0c`: colour times the self-illumination map's mean, times `lightmap_emission` when set | |
| Sky senders | 32 per sky at unit radiance; the fit gives each sky one colour | the sky model's map |
| Sun at points | a shadow ray per surfel and receiver, standing in for the level sun map | |
| Probes | 1 unit grid of cell centres in each cluster's bounds, kept where the collision BSP names that cluster and under half the rays meet a back face; the grid widens until under 8,000 | |
| Receivers | every covered texel of each bound page's level 0, and every vertex lit per vertex, each in the cluster the collision BSP names a hundredth of a unit off its surface | page level 1 when over the cap, made by halving level 0 (a 2 by 2 mean) where the map holds none, flagging the texels whose taps disagree (`gi_inputs.rs`, `halve`) |
| Fit | the three channels in one solve, a sun or a sky one unknown a channel and a glow or a placed light definition one unknown for all three ([fit-tints.md](fit-tints.md)), projected coordinate descent on the normal equations inside 8 reweighted passes, each channel's residuals weighed by its own median; gains 0.5, 0.7, 0.85, 1.0 and 1.15 and over-costs 1, 2 and 4; the held-out median picks gain, over-cost and transfer. Each gain's group solves run their passes over every core (`transport::par_map`), and its transfers and over-costs fit at once (`transport::par_each`), each over a sparse design per channel (8 bytes an entry: the group and the solve's `f32`) that skips the groups that light a row nothing (a zero adds nothing to the normal equations, so the scales are the dense sums' bit for bit: `fit::tests::the_sparse_passes_equal_the_dense_ones`); texels with a neighbour of another chart, flagged halved texels (taps spread over half their mean luminance) and receivers with link weights under 0.5 are left out (`fit.rs`; the report counts them) | the split's `k` in the report |
| Fill | the gap less the fill's own bounce at receivers, the mean of a surfel's receivers emitted by it, low-passed over its 26 neighbour cells; 4 passes | the sun's edge bands |
| Baseline | per receiver the fitted light less the sun's direct term, plus the fill; surfels and probes the same | |
| Gates, footprints | gates are written as 0; a footprint per baked placed light, sphere or frustum (`solver::lamp::baked`, shapes in "Light sources") | doors (G7) |

### The solve, once per scene

| Pass | Reads | Writes |
|---|---|---|
| 1 Relight | sun map, light footprints and cubes, last indirect | radiance out per surfel |
| 2 Bounce | links | indirect per surfel |
| 3 Receive | links of visible receivers | colour and dominant direction |
| 4 Probes | probe links | nine SH terms per probe |
| 5 Commit | receivers, probes | page copies, vertex streams |

The solve advances when the render thread takes a new scene, on that
scene's lights, and never per display frame. Its passes, all compute:

1. **Relight.** For every surfel, the direct light arriving: the sun
   through the level sun map, each live light through its footprint or
   its cube ("Light sources"), times the surfel's facing. Radiance out is
   `albedo · (direct + indirect of the last solve) + emission`.
2. **Bounce.** For every surfel, the weighted sum of its links' senders:
   its indirect light for the next relight. One pass adds one bounce, so
   a change reaches its second bounce a tick later. On a cut the pass
   runs four times.
3. **Receive.** For every receiver in the clusters the views can see
   (the union over views and over both blended scenes), the weighted sum
   of its links, written as a colour and a dominant direction. Receivers
   out of sight are not computed; they are not drawn.
4. **Probes.** Every probe's links projected onto the nine SH terms.
5. **Commit.** One buffer-to-texture copy per visible page and its mip
   levels; the colours of receivers that are vertices, and the lighting
   vectors, written to their vertex streams ("The frame").

Sky senders hold the sky's radiance and are never relit. The solve does
not depend on the view: split screen adds receivers, not solves, and a
camera cut costs only the receivers that come into sight.

### The frame

1. The solve's passes for scene `B` are spread over the display frames
   of `B`'s interval (one at 30 fps, two at 60, four at 120) and commit
   before the frame at `alpha = 1`. Frames before it show the last
   commit.
2. Shadow tiles and the sun's cascades, at the start of the view's
   stage, as dynamic-lighting.md and [vibey-lighting.md](vibey-lighting.md)
   place them.
3. **Layer 3** is the game's own pass. The stage bound to the lightmap
   (engine texture source 11, [shader-instances.md](../../../formats/tags/shader-instances.md))
   samples the live page: its colour is the indirect light `I`, its alpha
   the sun's unshadowed facing term, and the fetch returns
   `I + sun · alpha · S` with `S` the cascade lookup, the pixel
   translator option dynamic-lighting.md adds. A live page has the retail
   page's size and coordinates (`native_render::world::LightmapKey`), as
   `Rgba16Float` clamped to retail's range when sampled.
4. **The lighting vector.** The pass dots its bump map with a per-vertex
   incident vector whose length says how directional the light is
   ([native-world.md](../world/native-world.md), "What a world pass reads"). The
   commit writes that vector from the receivers' dominant direction and
   the sun's share at the vertex, as the packed word the program reads,
   into a vertex buffer of its own bound to `v5`
   (`native_render::program::INPUTS`). The translated vertex programs do
   not change.
5. Objects draw with lighting constants built from the probes
   ("Dynamic objects"). Lights, self-illumination, environment maps, sky,
   transparents, fog and post are retail's.

### Placed light shapes

`solver::lamp::baked` turns each placement into a sphere or a frustum, or
refuses it by name and reason in the bake's warnings (`not a bake source`).

| Part | Rule | Source |
|---|---|---|
| Shape | Placement flag bit 0 (`+0x3e`) takes the type (`+0x3c`) and the shape fields (`+0x58` to `+0x68`) from the placement; otherwise the definition's (`ligh +4`, `+0x18`, `+0x20` to `+0x30`) | **E** `light_gather::volume::pose` (`0x000c19f0`) |
| Sphere | Radius times the placement scale. A custom sphere's radius is the placement's `+0x68`. Strength is `1 - d / radius` | radius **E**; the linear fall is **S** |
| Frustum | Half extent across a unit of depth `z` from the light is `tan(fov / 2) * z + near_width` across, times the height stretch up; lit from the light out to the cutoff times scale | **E** `pose` (`0x000c1a80`) |
| Frustum strength | Facing times 1 to the falloff distance, then a linear fade to zero at the cutoff. Retail draws it from an attenuation volume, so the fade is the hypothesis the fit tests | **S** |
| Facing | The placement's forward from its yaw, pitch and roll (`+0x14`, `geometry::rotation`); the target point (`+0x4c`) when set and ahead of forward | rotation **V** (placements); target as this placement's **S** |
| Gel | A frustum's gel (`ligh +0x78`, image 0, level 0) projects through the frustum: `u = 0.5 + 0.5 x / extent`, `v = 0.5 - 0.5 y / extent` over the cross-section at the receiver's depth (`Cone::gel_uv`). Retail's frame block holds those rows as `(axis cross / extent + forward) * half` over `forward` (`0x000497a0`, stage 3 of `lightaccum_frustum_*_gel_tex`). The share is times the gel's luminance (a definition's colour is its tag's, [fit-tints.md](fit-tints.md), so a gel's tint is lost). P8 gels have no palette offline: logged by name, lit flat. Animated gels (several images) take frame 0, logged. A sphere's gel is ignored (its stage 3 is the volume), logged | rows **E**; axis signs and luminance **S** |
| Refused, logged | Orthogonal and pyramid shapes, a dynamic-only light, and a frustum with a non-finite or empty field | |

The transport cache holds the footprints, so a cache from spheres only
is rebaked.

### Light sources

| Source | From | In the solve | Lost or unknown |
|---|---|---|---|
| Sun | The sky light's yaw and pitch (**E**), colour and power (**V**, `crates/formats/tag-defs-data/defs/sky_.txt`). Each cluster's sky is its lighting sky (0x00130f60: its first sky field `6c`, else its drawn sky `6e`, else the BSP's; [structure-bsp.md](../../../formats/tags/structure-bsp.md), `solver::bsp_sky_lights`), the one selector for the receivers, the transport and the fit; a surfel takes its cluster's | Direct onto surfels through a level sun map: one depth map of the whole BSP's static geometry along each sky light, drawn when that light moves. Onto pixels through the cascades | How the bake scaled colour and power; the four flag values (**S**: where the light applies in the bake). 22 of 91 skies have no light (**V**) |
| Sky | The sky's model drawn once into a small map and averaged per sender direction; `sky +34`'s fallback colour where there is no model | The 32 sky senders | The bake shot sky photons from sky quads in the level (**P**, c20 materials). Those faces are not in the render geometry (**S**), so a ray that leaves is taken as sky |
| Glowing materials | The `shad +0x0c` block's self-illumination map and colour, on 239 of 2,288 tags (**V**, `crates/formats/tag-defs-data/defs/shad.txt`) | Emission per surfel: colour times the map's mean over the surfel | That the block is the bake's input is **S**. The tools' per-material power, half-life and diffuse scale (**P**, c20) are not known to be on the disc |
| Placed lights | `ligh` and the scenario's 428 placements (**V**, [effects.md](../../../formats/tags/effects.md)), as the scene's live lights | Onto surfels through the traced footprint, at the live colour and intensity. Their direct light on pixels stays retail's own per-light passes. Shapes: see "Placed light shapes" | Whether the bake counted them (**S**; the fit tests it) |
| Attached and timed lights | Flashlights, headlights, projectiles, muzzle flashes, explosions: the live light array, 350 records ([vibey-lighting.md](vibey-lighting.md), "The light record") | The four strongest by retail's weight get a cube of 128-texel depth faces of the static world; the rest reach only surfels in clusters their own cluster can see, facing them, inside their radius | Lights past the four can light a floor behind a wall inside their radius |
| Bake-only emitters | The tools' "lightmap only" material emits in the lightmapper and is otherwise absent (**P**, c20) | Not sources. Their light is the fill | Gone from the disc |

Only indirect light is written to the pages for lights that retail draws
per pixel, so nothing is counted twice. The sky and glowing surfaces
reach the pages through the links, direct light and bounce together.

### Calibration and the fill

The solve is linear in each source's strength, so the bake solves once
per source group at unit strength (each sky light, each sky, each
glowing material, each light definition) and fits their scales to the
retail lightmap, texel for texel in its own units (base times lightmap
times two, no gamma step; dynamic-lighting.md, "The split"):

1. **Fit.** Non-negative least squares over texels and colour channels
   away from chart edges, with outlier-resistant weights and with light over
   retail's costing 1, 2 or 4 times light under it (**Design**). Three
   more parameters by search: one gain on every albedo, that over-cost,
   and the transfer between the solve's linear light and the lightmap's
   stored value (linear or a 2.2 power; whichever fits, **S**). Left out
   of the fit and of every reported error: halved texels whose 2 by 2
   taps spread by more than half their mean luminance (retail's value
   there is not one light), and receivers whose link weights sum under
   0.5 (texels under geometry, where the model is near 0). The fill still
   covers both. Glows and lamps keep their colour ([fit-tints.md](fit-tints.md)).
2. **Hold out.** A third of the charts give the reported error, not the fit.
3. **Fill.** Where the fitted solve is under retail, the bake finds the
   static direct term whose light plus its own bounce closes the gap,
   low-passed, with the sun's edge bands filled from both sides as the
   split's step 5 does. It is added to the pages and emitted by the
   surfels, so it bounces and reaches objects. This is the light of the
   emitters the disc lacks, kept as what they were: static and unseen.
4. **Report**, per BSP and per cluster: each scale, the *explained
   share* (the part of the retail lightmap's energy the fitted sources
   give without the fill), median and 90th centile luminance error,
   colour error, and the fit against the split's `k` for the sun.

With every source at its authored state and the fill on, the pages are
retail's wherever the fit was under it. No exposure step is known in
retail's post chain (**S**; [native-post-hud.md](../post/native-post-hud.md)
has none), so a level's exposure is the scale of its lightmap, which the
fit sets. A cluster's explained share says how live it is. A BSP below the
checkpoint's share is refused by name and draws the hybrid of
dynamic-lighting.md or retail.

The fit is in stored units, 0 to 255; the bundle takes its scales over
255, and the solve's sky, surfels and emission, which are exitance, over
`255 pi` as the paths' radiance ([gpu-lightmaps.md](gpu-lightmaps.md), "Units").

### Albedo and normals

- **The picture needs no albedo.** Layer 3 multiplies the game's own
  base and detail maps by the page, as retail does, so shading painted
  into a base map shows exactly as it does under the retail lightmap.
- **The bounce needs one colour per surfel**: the base map's mean over
  the surfel's footprint, read from the mip level whose texel is the
  surfel's size, times the material's tint where its pass multiplies one
  (**S**), with luminance held between 0.05 and 0.85. Painted shadow
  darkens it a little; the fitted gain takes the average of that out.
  If the fit shows albedo to be its largest error, the exact route is to
  draw each chart with the material's own layer-3 pass under a constant
  lightmap and average that.
- **Alpha-tested materials** let rays through where the map says so.
  A P8 or P8Bump alpha bitmap is read through the device's default
  palette, from the disc's executable
  ([bake-cutouts.md](bake-cutouts.md)). A material whose coverage cannot be decoded casts as solid
  on an opaque pass (never empty, so rays do not escape through ground
  and walls) and as nothing on a transparent one; the bake logs the
  material, its tag id and the reason once (`scene/mask.rs`, `settle`).
- **Normals.** A receiver's shading normal is the structure's vertex
  normal (the tangent-frame stream the renderer draws with, decoded by
  `tags::geometry`) interpolated at the texel and normalised; it sets the
  cosine lobe and the sun's and lights' facing. A surfel's normal and its cell's facing are the smoothed normal of its facets (`transport::smooth_normals`), as is a hit's.
  Rays leave a point on the facet, lifted by `crate::offset` (`origins` in `transport.rs`): a direction below the facet is dropped, so the smooth surface would only lift rays over shade a low stone or a ledge casts on a large bent triangle (lighting-tiers.md, "Smooth normals"). A surfel sits on its facet too. a receiver finds its facet with one short ray down its winding normal (`receiver_anchors`, on the device), and a texel receiver's 256 rays leave its 16 footprint points in turn (`footprints_of`).
  A direction below the facet under its origin is dropped and the next of up to 1,024 candidates drawn (`Tracer::shoot`): never mirrored, so a facet's rays have no bias that steps at its edges.
  A surfel over half of whose rays meet back faces takes its cell neighbours' mean links (`mend_buried`). Instances'
  normals are rotated by their placement. A triangle whose part has no
  normals, or whose interpolated normal faces away from its winding,
  shades with the winding normal, and the bake's report counts those in
  its warnings. The report splits back-facing rays by origin (surfels,
  receivers, probes). The GPU bake's mesh carries the same vertex normals
  and tangent frames built on them. Bump maps play no part in transport
  and keep their part in the picture through the live lighting vector.
- **Objects send nothing**, so their materials are not read.

### Dynamic objects

- **Receive.** An object samples the eight probes around it, without
  those in a cluster its own cannot see and those whose distance map
  says a wall is between. The renderer builds the object's lighting
  constants from that sample in place of `Instance::lighting`'s. What
  each input of the record means is not read
  ([native-objects.md](../objects/native-objects.md), "Object lighting"); slice G6
  reads it first. Until then objects keep retail's record.
- **Shadow.** Under the sun, the cascades. Elsewhere retail's own
  object-shadow chain, its direction taken from the probe.
- **Contribute.** The lights an object carries bounce: a plasma bolt
  lights the corridor it flies down. An object's body neither blocks nor
  reflects.
- **Doors.** A device that closes a portal is a gate: the bake traces
  with it shut, marks the links it cuts, and the solve scales those by
  how far it is open, which the scene carries.
- **First person** takes the probe sample at the camera.

### Stability, leaks and caches

- **60 and 120 fps.** Between commits the indirect light holds; direct
  light, shadows and objects move at the display rate. The solve is
  keyed to scenes, so in locked hand-off, where every scene is drawn
  ([framescene.md](../../frame-scene/frame-scene.md), section 6), two runs give the same
  pages. In paced play a dropped scene shifts convergence by a tick.
- **Lag.** Direct light is immediate. Its first bounce is one tick
  behind, each further bounce one more.
- **Leaks.** World surfaces have none by interpolation. Receivers buried
  in geometry are found by their back-face share and filled from their
  chart. Objects are guarded by cluster and by the distance maps. The
  leaks left are named in "Light sources" and "Dynamic objects".
- **BSP switches and loads.** The cache is per BSP and loads with the
  world. The solve starts from the cached baseline, so the first frame
  after a switch, a revert or a `state.load` (`Cut` in
  `crates/engine/frame-scene/src/scene.rs`) is already lit, and the
  four bounce passes of a cut bring in the live lights. Only the active
  BSP's cache is resident.
- **No cache.** The level draws retail lighting, says so once by name,
  and the bake runs in the background.

## Interfaces

- **FrameScene.** It uses what dynamic-lighting.md and vibey-lighting.md
  ask of the scene (typed lights, the casters beyond the view, the
  view's sky index) and adds two things (**Design**). Every live light
  once per scene, not only those that can reach a view: a light behind
  the camera bounces into it. The gates' positions, for the doors the
  cache names. The mode is not in the scene: it is a parameter of the
  render thread, so the scene's hash is the same with it on and off.
- **Loaders.** The transport cache, the fit and the fill are level data,
  read at BSP load beside the retail pages.
- **Stages.** The solve's compute passes come first in a frame; the rest
  is "The frame".
- **Agent API** ([agent-api.md](../../../extensions/agent/agent-api.md)). Each addition
  is needed by every slice here and by Vibey's:
  - `render.capture` takes `lighting` (vibey-lighting.md) and, with
    `dynamic`, `gi: "converged"`: the solve is run to convergence for
    that one scene, so a capture depends on the scene alone.
  - `render.gi {page?}` (new, read): the cache's counts, each cluster's
    explained share and the last solve's work; with `page`, that live
    page as a PNG under the cache directory, to compare with the bake's.
  - `render.frame` lists `gi.relight`, `gi.bounce`, `gi.receive`,
    `gi.probes`, `gi.sunmap` and `gi.cubes` with GPU time, and
    `render.stats` counts surfels, links read, receivers computed,
    lights bounced and lights over the cap.

### One engine with Vibey lighting

| Parameter | `retail` | `dynamic` | `vibey` |
|---|---|---|---|
| Indirect light | the retail page | live pages, fill on | live pages, fill and indirect gain turned down for its dark shade |
| Sun | baked | cascades, soft | cascades and caster tiles, sharp |
| Lights drawn | the guest's choice | the guest's choice | the renderer's 16 |
| Lights that bounce | none | all | all |
| Edge | retail | soft | sharp |

The transport, the sun map, the cascades, the caster gather and the
light list are shared. The same pages answer Vibey's lightmap problem (its
target look, item 9): with the sun out of the pages, the level's own
shadows are as sharp as the mode's edge.

## Budget

Base M3, per display frame at 60 fps. All **Estimate**: a link read is
priced as a texture tap, 0.09 ms per million. Whether a read from a
storage buffer costs that is the first thing G0 measures.

| Part | Work per scene | GPU ms per frame |
|---|---|---:|
| Relight | 100,000 to 150,000 surfels, a few taps each | 0.03 to 0.1 |
| Bounce | 3 to 5 M link reads | 0.15 to 0.25 |
| Receive | 150,000 to 300,000 visible receivers, 6 to 12 M reads | 0.3 to 0.55 |
| Probes, commit, vectors | under 1 M reads, the page copies | 0.05 to 0.2 |
| Light cubes, the sun map when the sun moves | four cubes of the static world | 0.05 to 0.2 |
| **Live GI** | 1.2 to 2.6 ms per scene | **0.6 to 1.3** |
| Sun cascades and their lookup (dynamic-lighting.md) | | 2 to 3.5 |

At 120 fps the same work spreads over four frames: 0.3 to 0.65 ms. At
30 it is all in one. The render thread's own time is the uploads of
lights and gates.

Memory is the 64 MB of links, about 24 MB of pages (**S**; G0 counts the
texels) and the cubes. On disk, the caches of the disc's 78 lightmap
groups (**V**, [lighting.md](../../../formats/tags/lighting.md)) come to about 5 GB
at the cap.

The retail frame's GPU time at 4x on the M3 is not known; the last
whole-frame figure there is 32 fps ([notes/native-ab.md](../../../graphics/notes/native-ab.md)).
If the measured frame cannot take the mode, it gives way in this order:
the bounce pass on alternate scenes, receivers at page level 1, then the
baseline pages bound with no solve, which is a static bake of ours.

## Rules and limits

- **Render only.** The mode reads the scene and tags and writes no guest
  memory. Gate: `sim.hashes` equal with the row at `retail` and
  `dynamic`.
- **Deterministic.** No random numbers, no wall clock, no dependence on
  the display rate.
- **Off by default**; off, no cache is loaded and no pass runs.
- **No disc data in the repository.** Caches, fits, reports, pages and
  captures stay in the cache directory or scratch. Tests build invented
  rooms.
- **No quiet fallback.** A BSP without a cache, or refused by the fit,
  draws another mode and is named once.
- **Only typed layer-3 draws take live pages**, so the mode is offered
  when the opaque block has no remainder (framescene.md, slice 3), and
  the runtime slices sit on the renderer of its slice 6.
- **Offered only where it fits**, as framescene.md's slice 8 does for
  frame rates.
- **Static geometry only** in the transport. Specular and glossy bounce
  are not attempted.

## Slices

One lane each. G0 to G2 need only the level BVH and start at once. G3 on
need FrameScene slice 6.

| | Slice | Testable result | Measure |
|---|---|---|---|
| G0 | **Measure.** Census built; `gilab` not built. A census in `h2 lighting --all`: per BSP the triangles, lit vertices, lightmap texels and their size in world units, surface area, clusters, glowing materials and their area, light placements. `gilab`, a new tool, built like the removed `shadowlab` prototype (`25c47e967`): the solve's passes on invented scenes at set counts; a 16-tap probe lookup at 4x; ray queries through wgpu and a BVH in compute | Tests of the census on invented maps; `gilab`'s passes equal a CPU reference | On the M3 lab laptop ([lab.md](../../../apps/cli/lab.md)): ms per million link reads, the lookup, rays per second; the retail frame's GPU time at 4x from `render.stats` (the time per pass group dynamic-lighting.md's slice 0 adds). A note under `notes/` |
| G1 | **Transport, the CPU solve and the fit**, offline (built, `h2 lighting bake`): every product of "Transport, offline", "Calibration and the fill" and the report, written outside the repository | Invented rooms: form factors of a box against the closed form; a red wall tints the floor; a sealed room with no source is black; a thin wall passes nothing; the fit recovers known scales; the fill closes a hidden emitter. **The checkpoint** | Bake time and cache size per BSP |
| G2 | **The solve on the GPU**, in `gilab`, on a real cache | Pages equal the CPU solve's to one step of 255; two runs are bit-equal | ms per pass at real counts on the M3, against "Budget" |
| G3 | **Live pages in layer 3**, static sources and fill only: the loader, the pages, the translator option, `render.gi` and the capture options | A page from `render.gi` equals the bake's baseline page. `render.compare` of `retail` against `dynamic` at one tick: mean under 6 of 255 and each cluster's mean luminance within 10% (**Design**); `sim.hashes` equal | `gi.*` from `render.frame` |
| G4 | **The sun**: level sun map, `I + sun · alpha · S`, the lighting vector; shared with dynamic-lighting.md's slices 3 and 4 | An invented wall and occluder; captures differ from G3's only in sunlit clusters; the `alpha = 1` frame equals the 30 fps frame | cascades and lookup at 4x |
| G5 | **Lights bounce**: every live light in the scene, footprints, cubes | Invented: a lamp off removes its pool and its bounce on a wall it does not face, and other fill stays. Game: firing in a dark corridor (`input.pad`) lights the walls in the capture and they are dark again ticks later | `gi.cubes`, lights bounced and over the cap |
| G6 | **Objects receive**: read the lighting record's inputs, build them from probes, the shadow direction, first person | A differential on invented records; a capture of a character crossing from a lit room to a dark one | render-thread time |
| G7 | **Gates, cuts, caps**: doors, BSP switches, reverts, residency | Invented: a shut door darkens the room behind it; a capture one frame after a BSP switch is within the G3 bar of one taken ten seconds later | load time, memory |
| G8 | **One engine**: the `vibey` column of "One engine with Vibey lighting", the row offered only where the measured frame fits, 120 fps, split screen | The three modes from one sealed scene through `render.capture`; a table of each mode's cost | the lab A/B of vibey-lighting.md with `dynamic` added |

### The checkpoint

After G1, with G0's numbers, on three BSPs: an outdoor multiplayer map,
an interior campaign BSP and one that mixes both. Go when all hold:

- the explained share is at least 60% and the median luminance error on
  the held-out charts at most 25%, fill off (**Design**; the owner may
  move both after looking);
- the owner accepts live pages beside retail's for the three;
- G0's constants put the largest BSP's solve under 3 ms per scene on the
  M3, and the retail frame at 4x leaves the mode 4 ms.

Stop otherwise. What stands then is the hybrid of dynamic-lighting.md
and G0's numbers in the notes.

## Risks and open choices

Risks, largest first:

1. **The disc's sources do not explain the lightmaps.** Then most light
   is fill and little is live. G1 finds this before any renderer work.
2. **The frame has no room.** The retail frame's GPU time at 4x on a
   base M3 is unmeasured.
3. **Moving geometry is outside the transport**: doors until G7,
   vehicles and bodies always.
4. **The object lighting record is not understood.** If it cannot be
   built from probes, objects stay lit by the retail lightmap under them
   and disagree with the world when a light changes.
5. **The largest BSPs** may not fit the link cap without visible loss.
6. **The lighting vector** is per vertex, as retail's is, but live: bump
   relief under a moving light changes at vertex density.
7. **Sky taken from escaping rays** may light clusters the bake kept
   dark. The report shows it as light over retail's.
8. **Albedo** from painted base maps.

| Choice | Options | Pick |
|---|---|---|
| Technique | relit transport; DDGI by ray query; the hybrid alone | relit transport |
| Fill | on; off; only in clusters under a share | on, with the share reported |
| When the bake runs | at first load, in the background, cached; by command only | at first load, and the command for all maps |
| Ray queries | an experiment in `gilab`; a runtime dependency; never | an experiment |
| Link cap per BSP | 32, 64 or 128 MB | 64 MB |
| Vibey lighting | a tuning of this engine; its own passes | a tuning, at G8 |
| Indirect light between ticks | hold; blend two pages | hold |
| What objects contribute | their lights only; a screen-space contact pass as well | their lights only |
| A moving sun | not designed; designed | designed for the first sun's bounce ([live-bounce.md](live-bounce.md)), with its own sun map |

## Not verified

- Every cost on this page. Nothing was run, the bake and its tests included.
- That the retail lightmaps can be reproduced from the sources the disc
  holds, on any level.
- The role of the sky light's flags, colour and power in the bake; that
  the `shad +0x0c` block is the bake's emitter input; whether placed
  lights and scenery were in the bake.
- Where the bake's sky quads were, and whether the collision geometry
  keeps them.
- The transfer between linear light and the lightmap's stored value.
- What the object lighting record's inputs mean, and whether the object
  programs can be driven from SH probes.
- That every live light's frame can be read for a light no view draws:
  attached lights are re-posed in the guest's render pass (vibey-lighting.md,
  "The light record").
- The lightmap's cycling coefficients ([lighting.md](../../../formats/tags/lighting.md),
  `ltmp+34`) and what they do to a page.
- Halo 1 maps converted by `h1-convert`.

## Related

[dynamic-lighting.md](dynamic-lighting.md), [vibey-lighting.md](vibey-lighting.md),
[framescene.md](../../frame-scene/frame-scene.md), [native-renderer.md](../native-renderer.md),
[native-world.md](../world/native-world.md), [native-objects.md](../objects/native-objects.md),
[native-lights.md](native-lights.md), [high-resolution.md](../post/high-resolution.md),
[lighting.md](../../../formats/tags/lighting.md),
[structure-bsp.md](../../../formats/tags/structure-bsp.md),
[shader-instances.md](../../../formats/tags/shader-instances.md),
[bitmaps.md](../../../platform/assets/bitmaps.md),
[notes/vibey-lighting.md](../notes/vibey-lighting.md).
