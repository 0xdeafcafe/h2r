# GPU paths: step 5 of the lightmap bake on the device

Status: Built. The CPU's paths are its oracle; its times are not measured.
Code: `crates/tools/light-bake/src/gpu_paths.rs` (`PathTracer`), `crates/tools/light-bake/src/gpu_paths.wgsl`. Tests: `crates/tools/light-bake/src/gpu_paths/tests.rs`.
Switch: none.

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
| trace, `shade` (three rounds) | the hit's glow and albedo (`Look`), a shadow ray to each sun's disc and to one chosen light with the light it would bring held aside, the bounce; a miss takes the sky's bin, the third hit the surfel tail |
| trace, `resolve` (the first two rounds) | adds the held light of each shadow ray that met nothing |
| `emit` | each path's direction in the tangent frame, radiance and buried flag, read back |

The CPU's `Accumulator` sums the samples read back, so the done test, the
layers and the noise bar are the CPU path's own.

`PathTracer::bake_pages` runs the passes over several pages at once: a
pass takes every page's texels that are not done in the same chunks, so
a submission and its read back serve many small pages. A path's numbers
come from its texel's key and the pass alone, so each page's layers are
the ones `bake_page` gives it alone. `bake_bsp` groups pages in order
until the next would take the group's covered texels past one `CHUNK`,
or what the group holds from its paths to its last finish
(`bsp::group_bytes`) past `bsp::GROUP_BYTES` (384 MiB; a group of
half-covered pages still fills a chunk, `tests::a_page_group_is_bounded_by_bytes`),
and traces the
group's sun visibility in shared batches too (`sun::visibility_pages`).

| Held | Bytes | When |
|---|---|---|
| receiver, footprint index, each sun's `V` | 64 + 4 a sun, a texel | the whole group |
| resolved footprint | 192, a covered texel | the whole group |
| sums (`Accumulator::covered`) | 4 a texel, 72 a covered texel | paths and finish |
| GPU input (`TexelIn` and footprint) | 256, a covered texel, on the device only | paths |
| input block being written, or a chunk's samples read back | 20 MiB, or 14 MiB | paths |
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
| a sunless open plane under a uniform sky, its plane a node plane with solid behind, bakes `pi * sky` at every texel on the GPU and the CPU | `gpu_paths::tests::an_open_plane_under_a_uniform_sky_bakes_the_sky_everywhere` |

All skip with no device.

## Not verified

- The time per BSP at each tier on the M1 Max, and the share of it the
  read back and the CPU's accumulate take.
- That the GPU stays within 3% of the CPU on disc BSPs.
- That a texel's sky by the cluster of its lifted centre, and a hit's by
  its triangle's cluster, match the CPU's by the cluster of each ray's
  lifted origin on the disc.
