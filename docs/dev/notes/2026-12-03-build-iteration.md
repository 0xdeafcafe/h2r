# XR, GPU and CPU build iteration (2026-12-03)

Supports [Faster h2 builds and live iteration](../build-iteration-plan.md).

The audit covers 2026-12-01 06:56 UTC to 2026-12-03 06:56 UTC. The code review used `c995d08c76`. The timings cover multiple revisions and build configurations on the Apple Silicon development host and its lab host.

The sample comes from captured shell output and local kache events. The matched warm
profile comparison is a separate experiment.

| Workflow | Build | Observed result |
|---|---|---|
| VR | Release desktop Rust | Seven Cargo totals, 3m 07s to 5m 52s, median 4m 50s |
| VR, Dec 3 06:01 UTC | Encoder fix, release | 4m 46s for five crates. kache records 159.9s in rustc for `game` and 118.7s for the final `h2` invocation. |
| VR, Dec 3 06:27 UTC | Floating menu, APK then release | 7m 28s for the combined job, 23 Rust crates reported. kache records 207.3s in `game`, 150.0s in the final `h2` invocation, and 40.8s in `native-render`. |
| VR, Dec 2 20:18 UTC | Native-render change, release | Cargo reports 4m 32s. kache records 157.1s in `game` and 76.5s in the final `h2` invocation. |
| Local checks | Play-profile desktop Rust | Cargo reports 3m 53s and 5m 07s on two different trees. |
| Co-op, Dec 3 02:58 UTC | First play-profile co-op build | About 24m 13s, 604 crates reported, with dependency misses in kache. One cold build. |
| XR development | Dev-profile VR builds | Several 4–5 crate edit jobs finished in roughly 19–74s. Some shell jobs also cloned the result. These jobs checked behaviour during XR development. |
| VR | Warm clang image builds | 20.8s, 3 compiled and 876 reused; 14.6s, all 879 objects reused. |

`game` and the final `h2` invocation ran back-to-back in the correlated release builds. The compiler times for the final binary include linking. `boot` and `workspace` compiled in parallel with `game`. The floating-menu build also compiled `scenario-edit`, `h1convert`, `h1campaign`, `content-kit`, and `firefight-kit`.

Removing those edges would reduce repeated work. The measured serial Rust path gives `game` and the final executable priority when evaluating wall-clock savings.

Disk-full failures or retries were visible in four sessions. One lab job logged
clearing about 3 GB of Cargo artifacts at its disk floor, followed by dependency
compilation. The local Builds volume showed 781 MiB free at the time of the review.

Respect the existing quota and retain a single warmed iteration target per active checkout. A no-op and matched one-line edits through `play` and `release` are still required for a profile comparison.

## Measurement method

Use wall time from Cargo's `Finished` line for a Rust build, or shell start to completion for a job that includes packaging or another stage. Match kache compiler events by checkout and the command's start and finish timestamps. The final `h2` event includes code generation and linking.

Read the game-image wall time and object counts from the `build:` and `clang (arm64):` lines. Some shell calls filtered out the Cargo totals and per-stage output.

To repeat the measurement, build the same revision for both `play` and release with `cargo build -p cli --bin h2 --timings`, selecting the profile and holding the feature set fixed. Warm both profiles, capture a no-op, then replay the same small XR, native-render and profiling edits against each. Match Cargo's timelines to the compiler events and reuse the same clang image receipt.

Record cache hits, free disk and profile flags. The full procedure is in the [manual build loop](../build-iteration-plan.md#manual-build-loop).

## Plan review

Astra reviewed the build paths, reload boundaries and acceptance cases. The plan uses
the manual VR entry point for timings, requires each crate cut to spare a named
compile unit, and publishes a signed APK only after verification. Native shader
replacement validates the complete pipeline set before swapping.

The XR review found that extent, pose and stream metadata arrived through separate
publications, and that delayed readback could fall back to a newer pose after history
eviction. The plan binds both eyes and the stream record to the same frame snapshot.
