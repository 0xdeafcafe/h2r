# Faster h2 builds and live iteration

Status: Partly built. Mac build selection, incremental Quest packaging, the tool and preview dependency cuts, Contact AO reload and XR projection reload are built. Matched warm builds, headset verification and the workspace UI compiler cut remain open.
Code: `justfile` (`mac-play`), `ship/platform/quest/build.sh`, `crates/apps/cli/src/tools.rs`, `crates/extensions/game-vr/src/head_pose_server.rs`, `crates/engine/native-render/src/renderer.rs`.
Switch: none.

Make the local edit-to-play loop short enough to iterate on XR, GPU and CPU work
during a play session. For supported live changes, keep the current game process,
loaded map and Quest connection. Preserve a release-profile clang run on the lab for
comparable performance numbers.

## How it works

```text
Build loop       paired baseline → warm manual workflow → repeat the cases
Crate structure  paired baseline → smaller play link + fewer incoming edges
Live iteration   current agent + render seams → WGSL / knobs → one Rust function
```

### Manual build loop

Pair `play` and release at one revision. Warm both profiles in the same checkout's existing target. For each profile run a no-op, then replay the same three equivalent body-edit variants for each of XR, native renderer Rust and CPU profiling.

Alternate profile order, preserve complete patches and record any cache hits. Hold features fixed within each pair, including `perf` for sampling. Keep clang tier, `H2_OPT`, output directory, disc and image inputs fixed.

Run serially under the existing shared job pool. Record revision, toolchain, target,
feature flags, free disk and concurrent load. Report first-build cost separately when
a naturally cold case is available.

Record request-to-start queue time, Cargo wall time, dirty reasons, compilation units, rustc elapsed time, executable link duration where directly observable, image receipt and image phases, APK packaging, and launch-to-agent readiness when a launch is part of the case. Use Cargo `--timings` and kache events for Rust. If that only yields a combined `h2` compiler invocation, label it as compile plus link.

Time the linker separately only if the result could change the executable design. Keep
the raw build result and exit status alongside a short summary, and retain the logs
with the benchmark run.

`just mac-play profile=play perf=on timings=on` runs the profiled VR case with the configured headset settings. Use `profile=release` for the paired build and `out=` to reuse the image directory. Keep a stable feature set across the loop and use the built binary for repeat launches and agent requests.

Use the existing image receipt and the shared object cache. A host-only edit reuses a
valid image. A generator, entry plan, ABI or image configuration edit follows the
existing rebuild path.

Make APK packaging a separate stage driven by headset edits. Preserve CMake/Ninja
outputs for the same SDK, NDK and build configuration. Stage, sign and verify the
candidate APK before atomically replacing the published file.

Install the published artifact through the headset workflow. Test APK replacement
and CMake output reuse together.

Use the existing target seeding, pruning and build ownership mechanisms. Keep one
target directory per checkout, and retain the active iteration artifacts across
builds. If the quota prevents a fair comparison, record where the space went and use
the existing cleanup path for superseded units.

Any change to job or cache policy needs evidence that it reduces retries or cold
starts. In the lab, investigate the existing whole-target eviction only if repeated
audit captures show it drops a warm target during consecutive jobs.

**Acceptance**

A no-op leaves Cargo units fresh and performs zero clang or APK work. Host-only edits
reuse the image. A known image input change rebuilds it.

Report every failure at its stage. Induce a signing failure with a known-good APK
already published and verify its digest survives. Check a successful replacement and
confirm the next host-only iteration skips packaging.

Publish medians and ranges for each paired case, plus cold start and disk cost. Record
a measured improvement before changing the default build path.

[The `play` profile](../../Cargo.toml#L139) · [Mac play recipe](../../justfile#L50) · [Quest build](../../ship/platform/quest/build.sh#L26) · [Build speed](build-speed.md) · [Clang image cache](../recompiler/emit/build-cache.md)

### Crate dependencies

1. **Reduce the final executable's work.** `h2-tools` owns the sound and animation commands. The main CLI's completion generator reads their usage files and forwards through the caller's `dev`, `play` or release profile. Measure `h2` front-end, code generation and link when evaluating further command moves. A smaller play entry point is a candidate if the final executable remains on the measured critical path.
2. **Move high-churn code out of `game`.** `perf-cli` owns the profiling command handlers and report formatting. The live sampler stays in `perf` and answers the existing `profile.*` agent methods. XR policy edits use the reloadable module below. Test any future XR transport cut with a body-only change leaving `game` fresh in the local play build. Track the final `h2` compiler time separately.
3. **Remove concrete tool reverse dependencies.** `scenario-edit` keeps its native preview for Studio. Offline tools and boot test maps select the headless map transforms. Separating `workspace` from `game` starts with the authored UI schema and screen catalogue, then moves tag injection and card and font transforms below both crates. Preserve registry installation and font observers in runtime composition. Compare resolved graphs and dirty units for desktop, desktop with `perf`, and `h2-tools`.

**Acceptance**

Save the dirty-unit list and timing for each cut. Name the edit and the specific
compile unit or dependency each cut spares. Record changes in serial time, total build
work and target size.

Drop a trial whose expected benefit fails to show up. Existing `h2 play`, agent, offline tool and dedicated host entry points exercise their expected paths. Check Linux host features, tooling and affected workspace targets through the existing xtask workflow.

Regenerate Buck rules and run crate-layer checks when changing manifests. Update the
docs that name changed commands, interfaces or paths and run the repository docs
checker on those pages.

[Crate structure](crate-structure.md) · [Offline tools forwarding](../../crates/apps/cli/src/tools.rs) · [CPU and GPU capture API](../extensions/agent/agent-api-render.md)

### Shader and parameter reload

- Add one native WGSL pass to the existing hot-render flow. Start with Contact AO on the 06b capture with Lighting set to Evolved (which turns Contact on). Confirm `profile.gpu` sees the stage. Give the native pass its own stable shader source path under the override directory. Keep the embedded shader as stock. Prepare both Contact AO pipelines for the actual device, layouts, entry points and colour format, then capture validation results before publishing. Track requested, rejected and active generations through `render.*`. Discard candidates overtaken by a newer request. Swap the complete validated set at a frame boundary and pin one generation across both eye walks. Keep the last valid set available on rejection and stock available for revert.
- Add the first repeat XR tuning value via the agent API, with type and range checks, explicit reset and readback. Use the existing GPU timestamps and CPU capture methods. Extend capture controls only for gaps found in the edit cases. Use the current map, camera and headset session for the before/after capture.

**Acceptance**

Apply a visible shader edit and verify it in an API capture. Apply valid A, reject
invalid B and a binding mismatch, and revert to stock. Send two rapid valid saves and
verify only the current request publishes.

Check the generation seen by both eye walks. Set and reset the XR value live and read
back its applied value. Confirm the same process, loaded map and XR connection
throughout.

Record save-to-active-frame time separately from the game performance impact.

[Hot iteration](../platform/hot-render/hot-iteration.md) · [Contact AO pipeline](../../crates/engine/native-render/src/contact_ao.rs#L142) · [06b GPU capture](../engine/native-render/notes/2026-12-03-gpu-stage-times.md#each-graphics-row-at-4k)

### Rust hot reload for XR

Build an opt-in development `cdylib` containing a small, pure XR projection policy. Compile the same stock Rust function for the built-in implementation and the reloadable one. Give the host a versioned `extern "C"` entry point with `#[repr(C)]` inputs and outputs, fixed-size values and explicit status codes.

The host owns pose history, transport, encoder, simulation state and renderer
resources. Edits to the contract require a compatible host build. Keep Rust
allocation, trait objects, GPU handles, globals with resource ownership and unwinding
inside their owning component.

Start with a fixed-extent edit to `overscan_fov`. For each accepted sample, use one function generation to derive both eyes’ widened FOVs. Publish one ordered snapshot containing the generation, pose identity, both FOVs, extent, recentred draw pose and LOCAL-space stream pose.

A later sample or recenter that wins acceptance supersedes any candidate still being
computed. The stereo draw latches one snapshot and uses its extent for both eyes.
Queue the exact stream record alongside the frame’s asynchronous readback so delay or
pose-history eviction cannot pair the picture with newer metadata.

Exercise extent changes and encoder reconfiguration separately from the first
fixed-extent trial.

Build and sign as needed on macOS, then publish a complete, uniquely named generation
from the small module’s configured local output. The development host accepts trusted
local build artifacts. The agent API can request reload and revert by generation and
report status.

Check ABI version and size before calling the policy. Validate finite, ordered angles
and bounded tangent spans for both eyes. If either eye fails validation, recompute the
whole sample with the previous working policy and report the rejection.

Pin the module through all in-flight calls and retain a known-good generation for
rollback. Retire older generations once neither a caller nor the rollback slot
references them. Recoverable failures include build, signature, load, ABI and
returned-value errors.

A native module crash can terminate the process. The host defaults to the built-in
implementation, which also serves as the development reset. Loading a module
requires an opted-in macOS host with a trusted artifact directory.

Subsecond is an alternative for a small isolated experiment. Its documented tip-crate limit prevents edits under `game` or `native-render` from applying to the current `h2` binary. Revisit it if it can patch a representative workspace edit with a simpler integration than the module boundary.

A reloadable renderer or simulation subsystem would need evidence from the bounded
trial and a separate state ownership design.

**Acceptance**

Same-result stock and module functions pass shared cases. Edit one real formula and
see the new output on the next eligible XR frame after activation. The same game
process and map keep running, the headset stays connected, and the renderer and stream
record use the same projection for either eye.

Demonstrate repeat reload, rejection, revert and concurrent calls with only the small
module compiling. Delay a readback across reload, recenter and history eviction with
asymmetric eyes. Verify that the queued frame’s record has the original projection and
that rejecting one eye’s output recomputes both eyes together.

Record warm edit-to-active time and verify the stock release path. Report any encoder
reconfiguration separately from loss of the headset connection.

[XR pose and projection call sites](../../crates/extensions/game-vr/src/head_pose_server.rs#L190) · [Frame latch](../../crates/engine/native-render/src/renderer.rs#L185) · [Stream record](../../crates/extensions/game-vr/src/head_eyes.rs#L204) · [Existing native ABI loader](../../crates/runtime/recomp/src/native_load.rs#L149) · [VR draw and stream design](../extensions/game/vr-head-look.md) · [Subsecond workspace limits](https://docs.rs/subsecond/latest/subsecond/index.html#workspace-support)

## Evidence and open decisions

Use the warm build matrix to choose a build default and rank the remaining crate
cuts. A smaller play entry point is worth measuring if the final executable stays on
the critical path. Extract the UI schema and screen catalogue before splitting the
`workspace` tag transforms and runtime callbacks.

Use the first live captures to decide which additional passes, XR policies or capture
controls merit the same treatment. Successful first milestones are a measured faster
local build and one live WGSL and Rust edit in the original running session.

The sampled builds place `game` and the final `h2` compiler invocation on the serial path. The paired warm profile comparison measures how much that path improves. [Build history and review](notes/2026-12-03-build-iteration.md)
