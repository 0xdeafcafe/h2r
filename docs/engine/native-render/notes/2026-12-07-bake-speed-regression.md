# Coagulation Standard bake: 6.5 s became 53 s after the bake-speed lane

Supports [gpu-paths.md](../lighting/gpu-paths.md), "Memory profiles"
(the finish threads and the `phases` line). The lab bakes Coagulation
BSP 0 at Standard on lab-mac (M1 Max, 8 performance and 2 efficiency
cores) under `balanced`.

## 2026-12-07

The lab's phases, in seconds, before and after the lane's merge
(`df9ebd64f0`, measured at `210aab258e`). The "after" bake traced its
transport again (resolve 25.8 s of it) and made its receivers' cache.

| Phase | Before | After |
|---|---|---|
| setup | 0.03 | 0.20 |
| raster | 0.18 | 0.81 |
| receivers | 1.31 | 2.73 (cache made) |
| sun | 0.36 | 0.51 |
| paths | 3.11 | 9.36 |
| placed | 0.08 | 0.51 |
| shade | 0.86 | 2.93 |
| finish | 0.79 | 17.46 |
| waited | 0.80 | 0.81 |
| bake | about 6.5 | 53.3, the transport's 30.9 in it |

Read from the code (no profile was taken):

| Phase | Cause | Where |
|---|---|---|
| finish 0.79 to 17.46 | the lane ran the pages' finish on every core (`transport::par_each`) beside the shade's own all-core fan-out and the next group's receivers and paths: about three threads a core. `finish` sums each page's time, so it counts the time a worker stood descheduled. Each page's stitch also allocated and walked two page-sized arrays on each of its 32 passes (`STITCH_PASSES`) and its fill a vector a texel a pass: ten workers doing so at once free and fault in fresh pages together, which most likely stalls every thread of the process on its page tables (not measured) | `bsp.rs` `Finishing::run` (`par_each`), `finish.rs` `stitch`, `fill` |
| paths 3.11 to 9.36 | the bake's own thread encodes and submits each pass and waits on the one `DEVICE_AHEAD` back: starved of a core, the device idles between passes. The device's sums are no more work than the CPU's were | `gpu_paths.rs` `accumulate` |
| raster, receivers, sun, placed, shade | the same starvation; receivers also made the cache (its key over the mesh, the world and the masks, and every page written) and built each page's UV index twice (`edge_receivers`, then `resolve_traced`); setup compiles the sums' four pipelines (`gpu_sums::Pipelines::new`) | `bsp.rs` `bake`, `receivers.rs` |
| transport resolve 21 to 41 s on every map | the transport's device traces a material whose cutout varies as solid; each hit on one runs the cutout's pixel shader on the CPU (`Tracer::passing`, the material's `interp::run`), sends the rays it lets through on for up to 16 rounds, and traces what is left on the CPU (`World::closest`, the shader at every hit). It runs only when `transport.h2gi` is missing or older than `cache::TRACE_SINCE`: a rebake of the same disc reads it | `transport.rs` `resolve` |

The fix (this branch): the finish runs on one thread beside the next
group's steps and on every core for the last group
(`bsp::finish_workers`); the stitch makes its reads and weights once and
walks the texels they take, and the fill keeps two buffers from pass to
pass (both bit for bit the same as before: `finish::tests`). The phases
line splits receivers, paths and finish, and the transport's line splits
resolve, so the next lab bake shows where the time goes.

Expected on the next lab bake of the same commit (receivers cached,
transport read): about 6 s, the pre-lane split less the paths' CPU sums.
Reproduce: `h2 lab bake --host lab-mac --branch <branch> --map coagulation --tier standard --name "Bake speed"`.
