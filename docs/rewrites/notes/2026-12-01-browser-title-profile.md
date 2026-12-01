# Browser title screen: where the game thread goes

2026-12-01, master at `6d8677559` (the disc block cache and the per-width
access functions included), Chrome on an M-series Mac, the browser game at
3022x1870 on `localhost:5174`, the lifted module from the retail disc
`default.xbe` (18,779 owners, 157.2 MB).

Method: boot to the title screen, wait 75 s after boot (Chrome's optimising
compiler has finished: its per-function log shows almost no tier-ups after
the first 30 s), record a 15.7 s DevTools performance trace, and give each
CPU sample of the game worker under `Runner::run` to the native handler its
stack entered last (`handlers.py`, kept with the trace outside the repo).
`wasm-function[N]` is named by a native lift of the same XBE that matches the
browser's module byte for byte (owner `N - 49`, `wasmgen` `build`).

| Where | ms in 15.7 s | Share of 7.86 s under the runner |
|---|---:|---:|
| Runner and dispatch (`run_inner`, `TableHandlers::call`, `execute_dispatched`) | 1,276 | 16% |
| Lifted game code (flat: no owner above 20 ms) | 1,068 | 14% |
| `render_bridge::native_particle_walk::answer` | 883 | 11% |
| Native sim layer: `sim_native::run_manager`, `native_walk::segment`, `world::import_callout`, `scatter_slots_at`, animation requests, effects port, `WorldSeam` enter and after, AI and player reads | about 1,800 | 23% |
| Other render bridge (scratch enter and leave, effect materials, view gather, seal) | about 500 | 7% |
| Interpreted SSE and x87 helpers (`ir::interp::sse_helper`, `h2x87_v1_unary`) | 364 | 5% |
| Disc reads through the page | 80 | 1% |

Game worker over the whole trace: Rust runtime 50%, idle 36% (waiting on the
GPU), lifted module 7%, script 6%. Title screen speed 0.53 to 0.84 times real
time; median 795 ms of guest slices per second of game time (sd 33, 22
five-second windows).

The access function `fast_access` (one per width and direction) is 219 ms of
the lifted module's time. The runner's own time has no single hot spot: per
transfer it checks faults, preemption and interrupts, keeps the shadow stack
and looks the target up in a 4,096-entry cache.
