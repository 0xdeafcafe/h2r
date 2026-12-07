# GPU paths: step 5 of the lightmap bake on the device

Status: Built. The CPU's paths are its oracle; its times are not measured.
Code: `crates/tools/light-bake/src/gpu_paths.rs` (`PathTracer`), `crates/tools/light-bake/src/gpu_paths.wgsl`, `crates/tools/light-bake/src/memory.rs` (`Memory`), `crates/tools/light-bake/src/bsp.rs` (`Bounds`, `Phases`). Tests: `crates/tools/light-bake/src/gpu_paths/tests.rs`, `crates/tools/light-bake/src/tests.rs`.
Switch: `h2 lighting lightmaps --memory low|balanced|high`, the `lighting.bake_memory` setting ([switches.md](../../../runtime/switches.md)).

Step 5 (Paths) of [gpu-lightmaps.md](gpu-lightmaps.md) ("The bake") on
the GPU, so a disc's bake is bound by the ray rate, not the CPU. The rule
that must hold: the same seeds give the CPU's paths (`paths::bake_page`),
within float rounding.

## How it works

`light_bake::gpu_paths::PathTracer` runs step 5 as a wavefront around
`gpu::Tracer`, in `gpu_paths.wgsl`. A pass takes one sample of every
texel that is not done, in chunks of `gpu_paths::CHUNK` paths, in one
submission:

| Kernel | Does |
|---|---|
| `generate` | a path a texel: the footprint point, the R2 point and the stream of `paths::sample`, from the texel's key (`paths::texel_key`) |
| trace, `shade` (three rounds) | the hit's glow and albedo (`Look`), a shadow ray to each sun's disc and to one chosen placed light (its gel left out: the blob carries none) with the light it would bring held aside, the bounce; a miss takes the sky's bin, the third hit the surfel tail |
| trace, `resolve` (the first two rounds) | adds the held light of each shadow ray that met nothing |
| `emit` | each path's direction in the tangent frame, radiance and buried flag, read back |

The CPU's `Accumulator` sums the samples read back, so the done test, the
layers and the noise bar are the CPU path's own.

After the first round most paths have left the level or ended, and a dead
ray still holds its SIMD lane while its neighbours walk. So the later
rounds and the shadow rounds trace only their live rays
(`PathTracer::trace_compacted`):

| Kernel | Does |
|---|---|
| `compact` | a live ray (limit above 0) goes to the front of the compacted rays, its slot beside it, a workgroup's together; a dead slot's hit is the miss the walk gives a ray of limit 0 |
| `settle` | pads the last workgroup with dead rays and writes the workgroups for the indirect dispatches |
| trace (`gpu::Tracer::record_indirect`) | the compacted rays; the shadow rays to their first hit (`first_hit`) |
| `scatter` | each live ray's hit back to its slot |

A ray's hit does not hang on where it sits, and a shadow ray's first hit
is a hit exactly where its nearest is, so the samples are the ones every
slot traced gives (`compacting(false)` in the tests). A round wider than
one dispatch along x (65,535 workgroups) traces every slot.

At a fixed sample count (Draft, Standard: no texel is ever done) the
passes go ahead of the sums: up to `Memory::passes_in_flight` passes are
submitted, each copying its samples to a read-back buffer of its own, and
the CPU sums the oldest straight from the mapped buffer on every core
(`gpu_paths::add_samples`) while the device runs the next. Each texel's
sums take its samples in pass order, as one thread adds them. Under a
noise bar (Final) the next pass's texels wait for the sums, one pass at a
time.

`PathTracer::bake_pages` runs the passes over several pages at once: a
pass takes every page's texels that are not done in the same chunks, so
a submission and its read back serve many small pages. A path's numbers
come from its texel's key and the pass alone, so each page's layers are
the ones `bake_page` gives it alone. `bake_bsp` groups pages in order
until the next would take the group's covered texels past its bound
(`bsp::Bounds::covered`: one chunk of paths, `PathTracer::group_covered`)
or what the group holds from its paths to its last finish
(`bsp::group_bytes`) past the profile's bytes (`bsp::Bounds::bytes`; a
group of half-covered pages still fills a chunk under `low`'s 384 MiB,
`tests::a_page_group_is_bounded_by_bytes`), and traces the group's sun
visibility in shared batches too (`sun::visibility_pages`).

| Held | Bytes | When |
|---|---|---|
| receiver, footprint index, each sun's `V` | 64 + 4 a sun, a texel | the whole group |
| resolved footprint | 192, a covered texel | the whole group |
| sums (`Accumulator::covered`) | 4 a texel, 72 a covered texel | paths and finish |
| GPU input (`TexelIn` and footprint) | 256, a covered texel, on the device only | paths |
| input block being written, or the samples mapped for the passes in flight | 20 MiB, or 16 MiB a pass at `CHUNK` | paths |
| baked layers, then a page's sun layers | 80 + 16 a sun, a texel | finish |
| baked layers and one shade strip (`shade::WORK_BYTES`) | 80 a texel, and 112 MiB | a page's shade step |

The steps' peaks don't overlap: the CPU writes the GPU's input a block of
16,384 texels at a time and drops it, and reads a chunk's samples in
place; a page's sun layers and shade step run after the group's paths,
a page at a time, the shade a strip of rows at a time. At two chunks'
texels, one covered, and 4 suns the group holds 374 MiB, the paths'
step the largest (the shade step's is 368 MiB).
At Standard a disc BSP of 400 small pages is one group: 64 submissions,
where a page at a time was 25,600 (01a_tutorial BSP 0, 47.4 s for its
GPU step on the lab Mac, job 0030, most of it waiting on each round
trip). Every number a path
draws comes from its texel's stream in the CPU's order: the same seeds
give the same paths but for a ray Metal's fast math parts at an edge.

| Input | On the device |
|---|---|
| triangles | normal, material, cluster, by input index |
| looks, suns, lights | albedo and glow; each sun's frame, disc and strength; each light's position, radius or frustum and strength. A light with a gel is not carried: the BSP's paths run on the CPU |
| sky | `gpu_paths::SkyTable`: the bins' directions, each sky's fitted radiance in them (`cache::Baseline::sky`), each cluster's sky. A ray leaving a texel takes the sky at the texel's centre lifted `paths::LIFT` along its triangle's normal (`gpu_paths::texel_sky_point`; the centre itself is on a BSP node plane, whose solid side has no cluster), one leaving a hit the sky of the hit triangle's cluster. A texel whose lifted centre is in no cluster with a sky (a cliff's upper face above the play space) takes the sky most clusters have (`gpu_paths::main_sky`), so the face is not left dark from where the clusters end; they are counted (`bsp::Baked::skyless_texels`) and the bake's log line reports them |
| tail | the surfels' cells in an open-addressed table (`cell_hash`), their positions and solved radiance: `Transport::surfel_at`'s cell, then the nearest in the 26 about it |

`bake_bsp` runs the paths on the GPU when its input has a sky table
(`BspInput::sky_table`, which `h2 lighting lightmaps` gives). A scene or
a page over the device's largest storage binding runs on the CPU, named
once on stderr; `Baked::gpu_pages` counts the pages that did not.
`bake_with_tail` runs them on the CPU with any tail.

| Proof | Test |
|---|---|
| on `rooms` levels open to the sky, with a sun, a point light, a frustum, a glowing grate, the sky's bins and a tail with holes, the GPU's ambient and SH gradients are within 3% of the CPU's after 24 samples, summed over two pages, and a second run is the same | `gpu_paths::tests::the_gpu_paths_match_the_cpu_on_rooms` |
| the closed white box within 1% of the closed form | `gpu_paths::tests::a_closed_white_box_bakes_the_closed_form_on_the_gpu` |
| `bake_bsp` takes the GPU and ends the paths in the cache's solve | `gpu_paths::tests::bake_bsp_runs_the_paths_on_the_gpu` |
| two pages baked together take the samples each takes alone, at a fixed count and under the done test | `gpu_paths::tests::the_gpu_paths_match_the_cpu_on_rooms` |
| the compaction, every profile's passes in flight and chunks smaller than a page give the samples every slot traced gives, at a fixed count and under the done test | `gpu_paths::tests::the_gpu_paths_match_the_cpu_on_rooms` |
| every profile, in one group and a group a page, writes the same bundle bytes | `gpu_paths::tests::every_memory_profile_bakes_the_same_bundle` |
| the profiles' paths in flight fit the device's bindings | `gpu_paths::tests::the_paths_in_flight_fit_the_device` |
| the profile picks the group bounds: `low` is 384 MiB and one chunk, a larger profile makes no more groups, each group within its bounds | `tests::the_memory_profile_picks_the_group_sizes` |
| a sunless open plane under a uniform sky, its plane a node plane with solid behind, bakes `pi * sky` at every texel on the GPU and the CPU | `gpu_paths::tests::an_open_plane_under_a_uniform_sky_bakes_the_sky_everywhere` |

The tests that bake skip with no device.

## Memory profiles

How much a BSP's bake holds at once, traded for speed (`light_bake::Memory`).
Every profile bakes the same bundle, bit for bit
(`gpu_paths::tests::every_memory_profile_bakes_the_same_bundle`).

| | `low` | `balanced` (default) | `high` |
|---|---|---|---|
| a group's bytes (`Memory::group_bytes`) | 384 MiB | 768 MiB | 2 GiB |
| paths in flight (`Memory::chunk`, capped by the device's largest storage binding, `gpu_paths::chunk_within`) | 524,288 | 1,048,576 | 2,097,152 (1,677,632 at 128 MiB bindings) |
| a group's covered texels | 524,288 | 699,050 at 128 MiB bindings: a texel's 192-byte footprint | the same |
| passes in flight (`Memory::passes_in_flight`) | 1 | 2 | 2 |
| a group's shade, sun layers and finish beside the next group's raster, visibility and paths (`Memory::overlap`) | no | yes | yes |
| groups held at the peak | 1 | 2 | 2 |

`gfx::GfxContext::headless` asks for wgpu's default limits, so a binding
holds 128 MiB and a group at most 699,050 covered texels: on the disc's
BSPs `balanced` and `high` make the same groups, and `high` differs only
where pages with few covered texels fill a group's bytes first.

Above `low`, `bsp::bake` hands a group's last steps (`bsp::Finishing::run`:
the CPU paths of a page the GPU could not take, the shade, the sun layers,
the finish) to a thread of its own, and the next group is rasterised and
its visibility and paths run beside it; the thread is joined, its pages
taken in order, before the group after hands its own over. The tracer's
batches take turns (`Tracer::trace` holds its turn), and each wait is for
its own submission.

`bsp::Phases` times each step and `h2 lighting lightmaps` prints them
after each BSP (`phases, memory <profile>: setup …, raster …, receivers …,
sun …, paths …, cpu paths …, placed …, shade …, finish …, waited …, settle …; N
groups`; `placed` is the placed lights' direct light at the texels,
`placed::apply`). Above `low`, shade, CPU paths, placed lights and finish run beside the next
group, so the steps sum past the bake's seconds and `waited` is what the
next group stood waiting for them.

| BSP | `low` | `balanced` | `high` |
|---|---|---|---|
| peak working set over the scene and the transport (**Estimate**) | one group, about 330 MiB, and 300 MB of path buffers on the device | the group (about 480 MiB), the group before's finish (about 380 MiB) and 420 MB on the device: about 1.3 GB | as `balanced` on the disc's BSPs |
| coagulation BSP 0, Standard, 10.6 s before (**Estimate**) | 5.5 to 6.5 s, 2 groups | 4 to 5 s, 2 groups | as `balanced` |

## Not verified

- The time per BSP at each tier and profile on the M1 Max, the split
  `bsp::Phases` prints, and the peak footprint per profile (the
  estimates above are from the ray counts, not measured).
- How much the compaction and the walk's child boxes save on Metal: the
  share of a round's lanes that are dead and the node reads a visit takes
  are counted, not timed.
- That the GPU stays within 3% of the CPU on disc BSPs.
- That a texel's sky by the cluster of its lifted centre, and a hit's by
  its triangle's cluster, match the CPU's by the cluster of each ray's
  lifted origin on the disc.
