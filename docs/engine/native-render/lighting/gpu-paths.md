# GPU paths: step 5 of the lightmap bake on the device

Status: Built. The CPU's paths are its oracle; its times are not measured.
Code: `crates/tools/light-bake/src/gpu_paths.rs` (`PathTracer`), `crates/tools/light-bake/src/gpu_paths.wgsl`, `crates/tools/light-bake/src/gpu_sums.rs` and `gpu_sums.wgsl` (the sums and the denoiser on the device), `crates/tools/light-bake/src/denoise.rs` (the CPU's denoiser, the oracle), `crates/tools/light-bake/src/memory.rs` (`Memory`), `crates/tools/light-bake/src/bsp.rs` (`Bounds`, `Phases`). Tests: `crates/tools/light-bake/src/gpu_paths/tests.rs`, `crates/tools/light-bake/src/tests.rs`, `crates/tools/light-bake/src/denoise.rs`.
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
| `emit` | each path's direction in the tangent frame, radiance and buried flag |

Under the noise bar (Final) the samples are read back and the CPU's
`Accumulator` sums them, so the done test, the layers and the noise bar
are the CPU path's own. At a fixed sample count they never leave the
device ("Sums and denoise on the device").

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

With the sums on the device off (`PathTracer::on_device(false)`, the
tests' way to hold the samples to the CPU's), at a fixed sample count
(Draft, Preview, Standard: no texel is ever done) the passes go ahead of
the sums: up to `Memory::passes_in_flight` passes are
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

## Sums and denoise on the device

At a fixed sample count each pass ends in `accumulate` (`gpu_sums.wgsl`),
which adds the chunk's samples to their texels' sums on the device as
`accumulate::add_to` does, with the luminance's running mean and squared
deviations (Welford, in f32) for its variance. Nothing is read back
between passes, so the passes go back to back, at most
`gpu_paths::DEVICE_AHEAD` (4) submitted past the one waited for: deep
enough to keep the device fed, shallow enough that the group before's
shade, tracing beside them, waits for a few passes and not all.

After the last pass, one submission:

| Kernel | Does |
|---|---|
| `prepare` | the sums into records: `ambient`, each channel's gradient (`ambient` times the clamped vector), the variance of the mean, and whether the texel takes part (not buried) |
| `atrous`, 5 times | first the variance prefilter (`denoise::prefilter`, spread 0), then one pass of `denoise::pass` each, taps 1, 2, 4 and 8 texels apart, through a per-page map from texel to row and a page table (its first texel, size and texel spacing) |
| `output` | `ambient`, the vectors (the filtered gradient over the filtered `ambient`), the buried share, the samples and the variance, read back once |

The layers come back with `BakedPage::denoised` set, and `bsp` adds the
placed lights and the fill to them. A page whose paths ran on the CPU
(under the noise bar, or one the device cannot hold) is filtered by
`denoise::filter` on the CPU before them, the same arithmetic.

| Held on the device a covered texel | Bytes |
|---|---|
| sums | 64 |
| guide: position, chart, smooth normal, page | 32 |
| coordinates | 4 |
| two records (ping-pong) | 128 |
| read back | 64 |
| and a texel of the group, its row | 4 |

These device bytes are not in `bsp::group_bytes`, which bounds what the
CPU holds; the CPU's sums (72 bytes a covered texel) are not made.

| Proof | Test |
|---|---|
| a flat field stays flat, vectors and edges included | `denoise::tests::a_flat_field_stays_flat` |
| two charts side by side keep their own light, and each side's noise falls | `denoise::tests::the_filter_keeps_a_chart_edge` |
| a step in the light the variance says is real stays | `denoise::tests::a_real_step_within_a_chart_stays` |
| a crease within a chart stops the filter | `denoise::tests::a_crease_within_a_chart_stops_it` |
| a rare bright path spreads over its neighbours instead of leaving a blotch: the stop takes the larger of the two variances, pooled over 3 by 3 | `denoise::tests::a_rare_bright_path_spreads_instead_of_blotching`, `denoise::tests::the_prefilter_pools_the_variance_within_a_chart` |
| a buried texel neither gives nor takes | `denoise::tests::a_buried_texel_is_left_alone` |
| the device's sums and filter give the CPU's sums of the same samples filtered on the CPU, within 1% (`ambient`) and 2% (vectors) | `gpu_paths::tests::the_gpu_paths_match_the_cpu_on_rooms` |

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
the finish) to a thread of its own, and the next group is rasterised, its
visibility traced and its paths run beside it; the thread is joined, its
pages taken in order, before the group after hands its own over. Where the
bake is not paced, a group's head makes the paths' inputs
(`PathTracer::prepare`) on a thread beside the sun's rays: both want the
cores, and the device takes the sun's batches while they are made. The
tracer's batches take turns (`Tracer::trace` holds its turn; the sun's
visibility holds it from its first submit to its last collect,
`Tracer::turn`), and each wait is for its own submission.

In a group's last steps the shade runs `bsp::SHADE_PAGES` (2) pages at
once on threads of their own, each page on its share of `shade::WORK_BYTES`
(`shade::bake_page_within`), so one page's rays are made while the other's
wait on the tracer's turn; the layers are the same whatever the count. Its
per-texel passes fan out over every core (`shade::workers`) while the pages' denoise, placed lights, fill, sun layers and finish run
beside it on `bsp::finish_workers` threads:

| The group | Finish threads | Why |
|---|---|---|
| beside the next group's steps (above `low`, every group but the last) | 1 | the bake's own thread rasterises, resolves receivers, makes the sun's rays and submits the paths, and the shade already takes every core; more finish workers oversubscribe the cores and slow every step |
| the last group, or any group under `low` | every core | nothing runs beside it |

`bsp::Phases` times each step and `h2 lighting lightmaps` prints them
after each BSP:

```text
phases, memory <profile>: setup …, raster …, receivers … [(cached)] (edges …, resolve …, cache …), sun …,
  paths … (prep …, submit …, wait …, read …), cpu paths …, denoise …, placed …, shade …,
  finish … (sun layers …, seams …, setup …, fill …, stitch …, mips …),
  steps … wall (last group …), waited …, settle …; N groups
  sun phases: make …, submit …, device …, count …, fill …; R rays in B submits
```

| Phase | Time of | Thread |
|---|---|---|
| setup, raster, sun | as named | the bake's |
| of `sun` (`sun::Times`, the `sun phases` line) | `make` (the texels' rays on the cores, their counts), `submit` (batches grouped, uploaded, submitted), `device` (waiting for a batch's trace), `count` (the hits read back, a card's back face flipped, counted a texel), `fill` (`V` and `fill_void`) | the bake's |
| receivers | `edges` (`edge_receivers`), `resolve` (a group's footprints traced, `resolve_traced`), `cache` (the receivers' cache's key, reads and writes) | the bake's |
| paths | `prep` (the texels' path inputs and the sums' buffers), `submit` (passes encoded and submitted), `wait` (for the pass `DEVICE_AHEAD` back), `read` (the passes still ahead, the sums made into layers and filtered, read back); `gpu_paths::PathTimes` | the bake's |
| cpu paths, denoise, placed, finish | each page's, summed: `denoise` is the CPU's for pages whose paths ran there, `placed` the placed lights' direct light (`placed::apply`), `finish` the sun layers, the seams found (`receivers::seams`) and `finish::Times` | the finish threads |
| shade | each page's, summed | the shade's |
| steps | every group's last steps, wall time; `last group` the last one's, which nothing overlaps | |
| waited | the next group standing for the group before's last steps | the bake's |

The summed steps can pass the bake's seconds; `steps` is their wall time.

| BSP | `low` | `balanced` | `high` |
|---|---|---|---|
| peak working set over the scene and the transport (**Estimate**) | one group, about 330 MiB, and 300 MB of path buffers on the device | the group (about 480 MiB), the group before's finish (about 380 MiB) and 420 MB on the device: about 1.3 GB | as `balanced` on the disc's BSPs |
| coagulation BSP 0, Standard, receivers cached (**Estimate**) | 3.5 to 4.5 s, 2 groups | 2.8 to 3.6 s, 2 groups | as `balanced` |
| coagulation BSP 0, Preview, receivers cached (**Estimate**) | 1.2 to 1.6 s | 0.9 to 1.3 s | as `balanced` |

## Not verified

- The times above: they scale the lab's phases for Coagulation BSP 0 at
  Standard before the sums moved to the device (6.5 s: receivers 1.31,
  paths 3.11, finish 0.79, waited 0.80) by the passes and by what no
  longer crosses to the CPU. The one lab bake since, with the finish on
  every core beside the next group, took 14 s outside its transport
  ([notes/2026-12-07-bake-speed-regression.md](../notes/2026-12-07-bake-speed-regression.md));
  the finish threads above are not yet measured.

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
