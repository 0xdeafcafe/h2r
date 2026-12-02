# The browser game on the menu: where a game second goes, and the no-draw ceiling

Evidence for [web-runtime.md](../web-runtime.md) ("The step loop" and the
present seam): what holds the browser game under real time on the main
menu, measured against native clang on the same screen.

## 2026-12-02: Choose Profile, browser against native clang

Taken on commit `6188070ec` (master `4c5b92206` plus agent settings), an
Apple silicon Mac with other builds running (load average 4 to 22), Chrome
146. The screen is Choose Profile over the menu's background movie: the
title's START pressed once (`ui.stack` top screens 10 and 9 in the
browser; the native frame dump at present 2400 shows the same screen).
The attract-mode movie, which the menu falls into when left alone, costs
5 to 7 ms a frame in the browser and runs at 1.00x; measure the menu
itself, not the movie.

### Native clang, game thread

```sh
H2_TIER=clang H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj \
H2_BOOT_INPUT="START@f1200" H2_BOOT_GFX=$R/gfx H2_BOOT_GFX_EVERY=300 \
H2_PERF_FROM=1800 H2_BOOT_STOP_AT_PRESENT=2700 H2_PROFILE=$R/prof H2_PROFILE_HZ=1000 \
h2 run disc/halo2.iso --out $OUT
```

`h2 run` is unpaced, so every sample is on CPU: 900 frames in 15.5 s,
**17.2 ms a frame, about 516 ms per game second**. By the first named
frame below the runner (`profile.folded`):

| Part | ms a frame |
|---|---|
| lifted code (unsymbolised, charged to `Runner::run_inner`) | 3.6 |
| `hooks::entry::drive` | 3.0 |
| `sim_bridge::sim_native::run_manager` | 1.5 |
| `hooks::entry::start` | 1.2 |
| `render_bridge::native_particle_walk::build` | 1.2 |
| `sim_bridge::sim_objects::segment` | 0.7 |
| the rest | 6.0 |

The renderer draws on its own thread and is not in these numbers.

### Browser, game worker

A V8 CPU profile of every worker through the Chrome debugging protocol
(`Profiler.start` on each attached target, 250 us interval, 20 s), with the
page's `pace:` lines at the same time: 0.65x, 19.5 presents a second.
Of the game worker's 20.1 s:

| Part | s | per game second |
|---|---|---|
| `WebMachine::step` in `Runner::run_inner` (the guest step: lifted code, hooks, bridges) | 10.0 | ~770 ms |
| of which the lifted module itself | 1.6 | ~125 ms |
| `native_render::Renderer::draw`, called from `WebMachine::step` (the `pace:` line's present) | 7.6 | ~585 ms |
| of which WebGPU calls in JS | 4.6 | |
| of which `writeBuffer` under `gfx::ring::SubmissionUploads::upload_commands` | 2.7 | |
| idle | 1.5 | |

So the lifted module runs at about native speed (125 against 108 ms per
game second). What the browser adds is the renderer on the same worker as
the guest, and the hooks and bridges at 1.5 to 2x native. Smaller
browser-only costs: strings to and from JS (`getStringFromWasm0`,
`passStringToWasm0`, `decodeText`, 5%) and `RandomState` hasher setup under
`SubmissionUploads::written_in_order` and `WorldPipelines::prepare` (3%).

### The ceiling: no drawing

A throwaway build of the runtime (`scripts/game-web.sh`) with
`WebMachine::step` never calling `Presenter::present`
(`crates/runtime/web-runtime/src/machine.rs`), served in place of the
page's modules, against the page's own build as the control, same input
(Space past the intro, then `input.pad` START), same screens:

| Build | Speed | ms a frame: slices | present |
|---|---|---|---|
| control, drawing | 0.71 to 0.78x | 34 to 43 | 11 to 24 |
| no drawing | **1.00x** | 6.6 to 7.8 | 0 |

With nothing drawn the guest keeps real time with the worker busy about
620 ms of each second. Drawing on that worker is what puts the menu under
real time; a faster lifted module cannot.

### No WebGPU

Hiding `navigator.gpu` from the page (so the worker gets no canvas and
installs no presenter) does not give a game that runs undrawn, as the
page's message says: step 2 traps on a panic in
`crates/rewrites/render-bridge/src/guest_entries.rs:242`, the D3D entry
`D3D_MakeRequestedSpace` not implemented.

### Reproducing the browser side

Chrome with `--remote-debugging-port`, the dev server (`bun run dev --live`
in `web/`), the page booted to Choose Profile, then the profile and pace
lines read over the debugging protocol (`Target.setAutoAttach` with
`flatten`, `Runtime.enable` per worker for the `pace:` console lines,
`Profiler.start`/`stop` per target). The web build needs rustup's 1.98.1
toolchain first on PATH: Homebrew's `cargo` and `rustc` (1.100) have no
wasm32 standard library and fail with "can't find crate for `core`".
