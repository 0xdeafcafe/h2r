# The runner's trips

Status: Built. Counted in every build; read on the host through `Runtime::trips` and in the browser through the `h2rt_trip_*` exports and the page's `pace:` line. Numbers from a browser game run are not taken yet.
Code: `crates/runtime/runtime/src/trips.rs` (`Trip`, `Local`, `Totals`, `ExecCtx::trips_flush`, `Runtime::trips`, `Runtime::record_trip_targets`, `Runtime::trip_targets`), `crates/runtime/runtime/src/runner.rs` (`step`, the counts), `crates/runtime/runtime/src/direct.rs` (`host_call`, `direct_end`), `crates/runtime/web-runtime/src/exports.rs` (`h2rt_trip_stats`, `h2rt_trip_targets`, `h2rt_trip_top`), `web/src/halo2/stepStats.ts` (`tripLine`). Tests: `crates/runtime/runtime/tests/runner.rs` (`trips_count_why_control_came_back_to_the_runner`), `web/test/halo2/stepStats.test.ts`, `crates/runtime/web-runtime/tests/retail_boot.rs` (ignored, needs the disc).
Switch: none.

A trip is one transfer the runner routes: control came back from a handler,
or a run started, and the runner resolves the next target and calls its
handler. Trips cost the runner's loop, the resolve and the dispatch, which
direct calls and host calls in place avoid
([wasm-tier.md](../recompiler/wasmgen/wasm-tier.md), "Direct calls"). The
census counts every trip by why control came back, so the trips left to
cut can be read off a run. Counting changes nothing a run does.

## How it works

`runner::step` counts each transfer it routes, by what handed it over
(`trips::From`: the run's start, an interrupt's delivery, a Rust handler,
generated code) and the transfer's kind and target (`Trip::of`):

| Kind | Control came back from |
|---|---|
| `start` | nothing: the run's first transfer (a run started, or resumed after a slice end, a blocking call or a host step) |
| `interrupt` | an interrupt's call, delivered at the safe point |
| `after-host` | a Rust handler (a kernel export, an override, a continuation) |
| `call-gen`, `jump-gen` | generated code: a call or tail jump to a generated handler that no direct call made (not a direct site, or refused for room, budget or a set word) |
| `call-host`, `jump-host` | generated code: a call or tail jump to a Rust handler (a host call left to the runner) |
| `resume` | generated code: a loop header's poll that left on a set word |
| `return` | generated code: a return to a caller that is not live in a direct chain |
| `other` | generated code: any other transfer |

Whether a target's handler is generated code is decided once per
resolution (`Runtime::is_original`, kept in the resolve cache as
`Resolved::lifted`). Beside the trips the census counts `direct`
(transfers made in place: direct calls, their returns and host calls in
place, `direct_end`), `thunk` (host calls in place, `host_call`),
`preempt` (runs a safe point stopped) and `limit` (runs that gave up their
thread at the transfer limit). The host-call thunk runs the runner's
`step` too, but its transfers are not trips.

A context counts in plain fields (`trips::Local`) and adds them to its
runtime's totals when a run ends (`ExecCtx::trips_flush`, after the run's
census), so the count costs an add per trip. While
`Runtime::record_trip_targets` is on, a context also counts per
(trip, target) from its next flush on; `Runtime::trip_targets(n)` gives
the busiest `n`.

## Interfaces

- Host: `Runtime::trips()` gives the counts in `trips::NAMES` order (the
  ten kinds, then `direct`, `thunk`, `preempt`, `limit`).
- Browser (`web-runtime`'s exports,
  [web-runtime.md](web-runtime/web-runtime.md)): `h2rt_trip_stats(which)`
  is count `which` in the same order; `h2rt_trip_targets(1)` starts
  keeping targets (0 stops); `h2rt_trip_top(n)` writes the busiest `n`
  as `count trip target` lines into the result buffer
  (`h2rt_result_ptr`, `h2rt_result_len`).
- The page's `pace:` line, on a page on this machine, ends with
  `trips: N/s (kind n, …)`, the busiest kind first, then `in place`,
  `host in place` and `slice ends` a second (`stepStats.ts`, `tripLine`).
- `retail_boot` prints the counts and the busiest targets at the end.

## Rules and limits

- The census reads; it decides nothing. A trip counted or not changes no
  transfer, clock or slice end.
- A host call in place is a `thunk`, not a trip; a host call the runner
  routes is `call-host` and the trip after its return `after-host`.
- Targets are kept per context from the flush after recording is turned
  on, so a context that never ends a run after that keeps none.

## Evidence

- **Test**: `trips_count_why_control_came_back_to_the_runner`: a run's
  start, a generated handler's call to another and its call to a Rust
  handler are counted as `start`, `call-gen` and `call-host` when the run
  ends, and their targets from the context's next run.
- **Measurement**: the retail image's direct sites and the trips of the
  wasm boot through wasmi ([2026-12-01 note](notes/2026-12-01-runner-trips.md)).

## Not verified

- The counts of a browser game run with direct calls on: the share of
  trips host calls in place remove from a frame, read from the `pace:`
  line.

## Related

- [wasm-tier.md](../recompiler/wasmgen/wasm-tier.md): direct calls and host calls in place.
- [RUNTIME-CONTRACT.md](../../crates/recompiler/emit/RUNTIME-CONTRACT.md): transfers and the runner.
- [2026-12-01 note](notes/2026-12-01-runner-trips.md).
