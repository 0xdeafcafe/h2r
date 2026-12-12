# Live GI: the offline light transport

Status: Studio uses `h2 lighting lightmaps` to bake custom maps offline. `h2 lighting bake` writes a transport cache and report. Both use the authored lights in `cmd-live/src/lighting/gi/level_bake.rs`. [Dynamic](dynamic-live-gi.md) computes analytic lighting at runtime.
Code: `crates/tools/light-bake/src/` (`transport.rs` the trace and products, `bvh.rs`, `solve.rs` the CPU solve, `cache.rs` the file, `bsp.rs` the bundle bake), `crates/apps/cmd-live/src/lighting/gi/` (`disc.rs` a BSP's inputs, `rays.rs` the tracer's bench), `crates/apps/cmd-live/src/lighting/solver/gi_inputs.rs` (receivers), `solver/scene.rs` (`gi_geometry`), `solver/lamp.rs` (`baked`), the census in `crates/apps/cmd-live/src/lighting/census.rs`. Tests: `light-bake/src/tests.rs`, and the unit tests in `light-bake/src/bvh.rs`, `light-bake/src/transport.rs`, `gi/disc.rs` and `census.rs`.
Switch: none.

A level's geometry never changes, so what each surface sees is traced once
per BSP and cached as links between surface samples; a solve over the links
gives the light. It is the indirect half of the lightmap bake
(`light_bake::bake_bsp`, [gpu-lightmaps.md](gpu-lightmaps.md)), which is for
custom maps alone: a shipped game's maps are never rebaked
([gpu-lightmaps.md](gpu-lightmaps.md), "Retail is never rebaked").

Written from the code and docs on master, the `wgpu` 30.0.2 sources the
workspace builds, and public sources. No leaked build or archive was
opened, and none may be for this work. Evidence labels are those of
[dynamic-lighting.md](dynamic-lighting.md) ("Evidence labels"), with one
more: **Guess**, a cost with no measurement of anyone's behind it.

```mermaid
flowchart LR
  T[BVH or GPU trace] --> C[(transport cache: links, surfels, receivers, probes)]
  C --> S[solve and fill]
  S --> B[.h2lm bundle]
```

## Technique choice

Relit transport suits a static level: nothing is stochastic, each texel's
links are traced against the real triangles (no interpolation across walls),
and a BVH over the structure geometry is enough. Shipped
precomputed-transfer systems work this way (Enlighten; The Division's surfel
probes). The options weighed, with their costs and sources, are in
[notes/live-gi-technique.md](../notes/live-gi-technique.md).

## How it works

### Transport, offline

The transport cache holds one BSP's trace (`transport.h2gi`, keyed by map,
map checksum, BSP, structure checksum and bake version,
`light_bake::cache::VERSION`, 17). A cache older than `cache::TRACE_SINCE`
(17) is traced again.

It traces the level's render geometry (clusters and placements, each
material's alpha test applied at the hit). With a GPU device
(`transport::Inputs::gpu`) the rays go through the compute tracer
(`gpu::Tracer`) a million at a time, one batch in flight (`submit`,
`collect`) or, when no cutout is tested on the CPU, kept on the device
(`submit_resident`): the CPU readies run `r + 1` while the device traces
and folds run `r` (below). A run's rays go sorted by direction (8 by 8 octahedral
bins, stable), which changes no ray.

A material whose cutout is uniform is
traced as solid or empty (`Cutout::uniform`), one whose cutout varies with
the grid the cutout gives (`Cutout::sampled`, the grid the main bake's tracer
tests), so the alpha test runs in the trace and no ray is sent on. A cutout
that gives no grid has its varying materials traced as solid; the CPU tests a
hit on one with the cutout, and a ray let through is sent on past the hit on
the device (`flat::Ray::after`, up to `transport::SEND_ON_ROUNDS`), then on
the CPU BVH.

The points go 4,096 at a
time (`transport::GATHER_RUN`), each folded into links: on the device
(below) or by its worker on the CPU. Under 128 MiB held (`transport::run_bytes`). `transport::Phases` (from
`build_timed`) is printed after each BSP's transport line; `resolve` (nothing but that fallback) splits
into the cutout's tests at hits and the rays traced on the CPU. The line also times
`smooth` (the triangles' corner normals), `points` (the gathers' points and rows made), `group` (each batch's rays put in the walk's order, `Tracer::group`, made while the device traces the batch before), `upload` and `dispatch` (the rays put on the device, and the dispatch bound, recorded and submitted: `Tracer::submit_grouped`), `release` (a batch's buffers dropped), `fold` (hits merged into links on the CPU, the remainder) and `fold (gpu)` (the fold's slots uploaded and dispatched, and its rows waited for and read back), `sink` (each folded point's rows appended on the calling thread), `assemble` (the result put together and the working buffers dropped), `index`, `mend`, `probe grid` (the probe grid laid out),
the whole (`total`) and what the phases leave out (`left over`).

The surfel grid is counted per size and summed once, by run, on every core and merged by shard (`transport::count_cells`, `surfel_cells`); a size over the cap is refused on its count alone. The probe grid is cut into runs of rows on every core, and a spacing over the cap stops once the count passes it (`transport::probe_grid`).

The fold is on the device unless `transport::build_timed_on` is given `FoldOn::Cpu` (the reference, `transport::par_fold`: a run's folds go over every core, a worker clearing one sender map between its points; its links are the fresh map's, `tests::the_fold_by_runs_is_the_serial_fold`). A point's rays are taken in three passes (`Tracer::take_all`: cells and distances, every surfel lookup, the senders merged), a sky ray's bin is read from a grid over the octahedral map where one bin is nearest to the whole cell and scanned elsewhere (`transport::SkyTable`, `tests::the_sky_table_is_the_scan`); the links are `take`'s per ray (`tests::take_all_is_take_per_ray`). The CPU's fold reads a point's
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

The page receivers do not read the transport, so a caller can resolve
them into the receivers' cache (`light_bake::prepare_receivers`) beside the
transport and solve: the wall time of the two is the longer, and the bake
that follows finds the cache.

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
| **Gates** | Up to 15 doors per BSP whose closed pose blocks links (written as 0) | 4 bits a link |
| **Baseline** | The converged solve with the static sources, and the fill ("Calibration and the fill") | one value per surfel, receiver and probe |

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
| Sky senders | 32 per sky at unit radiance; each sky has one colour | the sky model's map |
| Sun at points | a shadow ray per surfel and receiver | |
| Probes | 1 unit grid of cell centres in each cluster's bounds, kept where the collision BSP names that cluster and under half the rays meet a back face; the grid widens until under 8,000 | |
| Receivers | every covered texel of each bound page's level 0, and every vertex lit per vertex, each in the cluster the collision BSP names a hundredth of a unit off its surface | page level 1 when over the cap, made by halving level 0 (a 2 by 2 mean) where the map holds none, flagging the texels whose taps disagree (`gi_inputs.rs`, `halve`) |
| Fill | the gap less the fill's own bounce at receivers, the mean of a surfel's receivers emitted by it, low-passed over its 26 neighbour cells; 4 passes | the sun's edge bands |
| Baseline | per receiver the solved light less the sun's direct term, plus the fill; surfels and probes the same | |
| Gates, footprints | gates are written as 0; a footprint per baked placed light, sphere or frustum (`solver::lamp::baked`, shapes in "Light sources") | doors (G7) |

### The solve, once per scene

The CPU solve (`solve.rs`) is the reference: relight each surfel with the
direct light of the sources times its facing (radiance out is
`albedo · (direct + indirect) + emission`), bounce it over the links, and
repeat until it converges. Sky senders hold the sky's radiance and are never
relit.

### Placed light shapes

`solver::lamp::baked` turns each placement into a sphere or a frustum, or
refuses it by name and reason in the bake's warnings (`not a bake source`).

| Part | Rule | Source |
|---|---|---|
| Shape | Placement flag bit 0 (`+0x3e`) takes the type (`+0x3c`) and the shape fields (`+0x58` to `+0x68`) from the placement; otherwise the definition's (`ligh +4`, `+0x18`, `+0x20` to `+0x30`) | **E** `light_gather::volume::pose` (`0x000c19f0`) |
| Sphere | Radius times the placement scale. A custom sphere's radius is the placement's `+0x68`. Strength is `1 - d / radius` | radius **E**; the linear fall is **S** |
| Frustum | Half extent across a unit of depth `z` from the light is `tan(fov / 2) * z + near_width` across, times the height stretch up; lit from the light out to the cutoff times scale | **E** `pose` (`0x000c1a80`) |
| Frustum strength | Facing times 1 to the falloff distance, then a linear fade to zero at the cutoff. Retail draws it from an attenuation volume, so the fade is a hypothesis | **S** |
| Facing | The placement's forward from its yaw, pitch and roll (`+0x14`, `geometry::rotation`); the target point (`+0x4c`) when set and ahead of forward | rotation **V** (placements); target as this placement's **S** |
| Gel | A frustum's gel (`ligh +0x78`, image 0, level 0) projects through the frustum: `u = 0.5 + 0.5 x / extent`, `v = 0.5 - 0.5 y / extent` over the cross-section at the receiver's depth (`Cone::gel_uv`). Retail's frame block holds those rows as `(axis cross / extent + forward) * half` over `forward` (`0x000497a0`, stage 3 of `lightaccum_frustum_*_gel_tex`). The share is times the gel's luminance (a definition's colour is its tag's, so a gel's tint is lost). P8 gels have no palette offline: logged by name, lit flat. Animated gels (several images) take frame 0, logged. A sphere's gel is ignored (its stage 3 is the volume), logged | rows **E**; axis signs and luminance **S** |
| Refused, logged | Orthogonal and pyramid shapes, a dynamic-only light, and a frustum with a non-finite or empty field | |

The transport cache holds the footprints, so a cache from spheres only
is traced again.

### Light sources

| Source | From | In the solve | Lost or unknown |
|---|---|---|---|
| Sun | The sky light's yaw and pitch (**E**), colour and power (**V**, `crates/formats/tag-defs-data/defs/sky_.txt`). Each cluster's sky is its lighting sky (0x00130f60: its first sky field `6c`, else its drawn sky `6e`, else the BSP's; [structure-bsp.md](../../../formats/tags/structure-bsp.md), `solver::bsp_sky_lights`); a surfel takes its cluster's | Direct onto surfels and receivers by shadow ray | How retail's bake scaled colour and power; the four flag values (**S**). 22 of 91 skies have no light (**V**) |
| Sky | The sky's model averaged per sender direction; `sky +34`'s fallback colour where there is no model | The 32 sky senders | The retail bake shot sky photons from sky quads in the level (**P**, c20 materials), absent from the render geometry (**S**), so a ray that leaves is taken as sky |
| Glowing materials | The `shad +0x0c` block's self-illumination map and colour, on 239 of 2,288 tags (**V**, `crates/formats/tag-defs-data/defs/shad.txt`) | Emission per surfel: colour times the map's mean over the surfel | The tools' per-material power, half-life and diffuse scale (**P**, c20) are not known to be on the disc |
| Placed lights | `ligh` and the scenario's placements (**V**, [effects.md](../../../formats/tags/effects.md)) | Onto surfels through the traced footprint ("Placed light shapes") | Whether retail's bake counted them (**S**) |
| Bake-only emitters | The tools' "lightmap only" material (**P**, c20) | Not sources. Their light is the fill | Gone from the disc |

### Calibration and the fill

The solve is linear in each source's strength, so each source group (each sky
light, sky, glowing material and light definition) can be solved at unit
strength and scaled. A bake takes the baseline's light in page units
times the recipe's `sky_gain` (`cache::Baseline::page_light`), and adds the fill (static light of
emitters the sources do not cover, low-passed, emitted by the surfels so it
bounces) times the recipe's `fill` (`Baseline::page_fill`), per receiver, on the
pages' `ambient` (`page_fill.rs`). Units are in [gpu-lightmaps.md](gpu-lightmaps.md),
"Units".

### Albedo and normals

- **The bounce needs one colour per surfel**: the base map's mean over
  the surfel's footprint, read from the mip level whose texel is the
  surfel's size, times the material's tint where its pass multiplies one
  (**S**), with luminance held between 0.05 and 0.85.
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
  and tangent frames built on them. Bump maps play no part in transport.
- **Objects send nothing**, so their materials are not read.

## Rules and limits

- **Offline only.** Nothing here runs in the game, reads or writes guest
  memory, or bakes a shipped game's maps.
- **No disc data in the repository.** Caches, reports, pages and captures
  stay in the cache directory or scratch. Tests build invented rooms.
- **Static geometry only** in the transport: a closed door or a vehicle
  neither blocks nor reflects. Specular and glossy bounce are not attempted.

## Slices

| | Slice | Testable result |
|---|---|---|
| G0 | **Measure.** A census in `h2 lighting --all`: per BSP the triangles, lit vertices, lightmap texels and their size in world units, surface area, clusters, glowing materials and their area, light placements. `gilab` is not built | Tests of the census on invented maps |
| G1 | **Transport and the CPU solve**, offline | Invented rooms: form factors of a box against the closed form; a red wall tints the floor; a sealed room with no source is black; a thin wall passes nothing; the fill closes a hidden emitter |

A run of the solve against a retail lightmap is recorded in
[the checkpoint note](../notes/2026-12-05-gi-checkpoint-03a.md).

## Not verified

- That the sources the disc holds give a level's light.
- The role of the sky light's flags, colour and power in retail's bake; that
  the `shad +0x0c` block is its emitter input.
- The lightmap's cycling coefficients ([lighting.md](../../../formats/tags/lighting.md),
  `ltmp+34`) and what they do to a page.
- Halo 1 maps converted by `h1-convert`.

## Related

[gpu-lightmaps.md](gpu-lightmaps.md), [dynamic-lighting.md](dynamic-lighting.md),
[bake-cutouts.md](bake-cutouts.md),
[lighting.md](../../../formats/tags/lighting.md),
[structure-bsp.md](../../../formats/tags/structure-bsp.md),
[bitmaps.md](../../../platform/assets/bitmaps.md),
[notes/vibey-lighting.md](../notes/vibey-lighting.md).
