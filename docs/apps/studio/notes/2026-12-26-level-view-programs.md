# The level renderer's programs: threads and the disk

Measured 2026-12-26 on an M1 Max (10 cores), macOS 27.2, for
[level-view.md](../level-view.md). Other builds ran on the machine
throughout (load average 60 to 100), so read the ratios, not the times.

## Metal keeps compiled programs between processes

Forty different vertex and fragment pairs, each compiled from its source and
made into a pipeline by a small Swift program outside the repo, then the same
again in a new process.

| Threads | Priority | First process | Second process |
|---|---|---|---|
| 2 | utility | 14,259 ms | 28 ms |
| 2 | user-initiated | 6,414 ms | not run |
| 8 | utility | 77,784 ms | not run |
| 8 | user-initiated | 2,043 ms | 26 ms |

The store is `com.apple.metal` in the user's cache folder
(`getconf DARWIN_USER_CACHE_DIR`). `wgpu::PipelineCache` does nothing on
Metal, so there is no second store to add there.

## Coagulation in the level renderer

A development build of 2026-12-26 (wgpu, naga and the shader
translation unoptimised), Coagulation from the disc image, after an earlier
open of the same level on the same machine.

| Threads for programs | The world's programs | The lit objects | All drawn |
|---|---|---|---|
| 2, utility (the game's default) | 17,238 ms | 14,719 ms | 21.5 s |
| 8, utility (`H2_BACKGROUND_THREADS=8`) | 6,203 ms | 13,464 ms | 14.5 s |

An earlier open leaves Metal's part done, so the 6 s that remain are
probably the translation of each program in an unoptimised build. That was
not profiled, and no optimised build was timed.

The lit objects read one model after another in both runs, and parsed each
program as they uploaded it.
