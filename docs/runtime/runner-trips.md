# The runner's trips

Status: Built. Counted in every build; read through `Runtime::trips` and the agent API's `profile.trips` (natively and in the browser game), and in the browser also through the `h2rt_trip_*` exports and the page's `pace:` line.
Code: `crates/runtime/runtime/src/trips.rs` (`Trip`, `Local`, `Totals`, `ExecCtx::trips_flush`, `Runtime::trips`, `Runtime::record_trip_targets`, `Runtime::trip_targets`), `crates/runtime/runtime/src/runner.rs` (`step`, the counts), `crates/runtime/runtime/src/direct.rs` (`host_call`, `callout_in_place`, `direct_end`), `crates/apps/web-runtime/src/exports.rs` (`h2rt_trip_stats`, `h2rt_trip_targets`, `h2rt_trip_top`), `crates/extensions/game/src/agent_methods.rs` (`profile.trips`, `trips_json`), `web/src/halo2/stepStats.ts` (`tripLine`). Tests: `crates/runtime/runtime/tests/runner.rs` (`trips_count_why_control_came_back_to_the_runner`), `crates/runtime/runtime/src/direct.rs` (`the_thunk_routes_a_callout_and_its_return_in_place`, `a_callout_that_stops_or_finds_the_word_set_is_handed_up`), `web/test/halo2/stepStats.test.ts`, `crates/apps/web-runtime/tests/retail_boot.rs` and `crates/apps/boot/tests/menu_trips.rs` (`menu_trips_disc`; both ignored, need the disc).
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
place, `direct_end`), `thunk` (transfers the host-call thunk routed: host
calls in place and the callouts and tail jumps it routes, `host_call`),
`preempt` (runs a safe point stopped), `limit` (runs that gave up their
thread at the transfer limit) and `callout` (callouts and their returns
the runner routed without its loop's top, "Callouts in place"). The
host-call thunk and the runner's callout routing run the runner's `step`
too, but their transfers are not trips.

A context counts in plain fields (`trips::Local`) and adds them to its
runtime's totals when a run ends (`ExecCtx::trips_flush`, after the run's
census), so the count costs an add per trip. While
`Runtime::record_trip_targets` is on, a context also counts per
(trip, target) from its next flush on; `Runtime::trip_targets(n)` gives
the busiest `n`. The target names where the trip leads, but for two
kinds: an `after-host` trip is kept under the Rust handler that returned
it (the transfer that entered the handler), and a transfer into a
continuation under the guest call its maker waited on (the
continuation's `target`), since a token is new for every call. So the
busiest `after-host` targets are the Rust handlers that hand control
back to the runner.

### Callouts in place

A Rust handler that calls guest code and goes on when it returns (a
port's callout, `sim_bridge::port_callout::finish`, or any
`ExecCtx::call_guest*`) pushes a continuation token and returns
`CALL target` with the token as its return. Through the runner that is
three trips: the call (`call-gen` or `call-host`), the callee's return
into the token (`return`, or `after-host` when the callee is Rust) and
the continuation's result (`after-host`); a chain of ports calling ports
is mostly `after-host`.

When the handler runs in the host-call thunk (a host call in place, or
`ExecCtx::call_inline`), the thunk routes that call and the return into
the token itself (`direct::callout_in_place`), each with the runner's
`step`, its frame record and a transfer from the budget, as long as the
safe point before it would find nothing to do: the word is 0, no fault is
latched, no return observer is open and a transfer is left. A handler's
tail jump to an entry (a port that ends by jumping to the next, as
`ANIM_MANAGER_0x1dd840` jumps to `0x1236f0`) is routed the same way, so
the target's return reaches the generated caller inline. The callee
runs nested on the thunk's frame, then the continuation, then the next
callout, one after another (the host stack does not grow with them), and
only the handler's last transfer leaves the thunk: the plain return its
generated caller takes inline, or anything else, handed up as before. A
callee that blocks, faults, sets the word or makes a transfer that is no
callout ends the routing there, and the runner takes the transfer, with
the continuation still live, as it would have.

The runner does the same for a chain it entered itself (a port it called
for a `call-host` or a `start`, a continuation a generated callee
returned to): after a `step`, while the transfer is a callout, a Rust
handler's tail jump or a return into a live token and the same test
holds, with no interrupt
queued and nothing for the slice's decision to do (natively the word
carries `IRQ_QUEUED` only with an entry table; `ExecCtx::slice_quiet`),
`run_inner` routes it with `step` at once, without its loop's top. Each
is a `callout`, not a trip; anything else goes round the loop's top as
before.

Two things keep chains out of the runner in the first place:

- The C tier calls the host-call thunk in place for a static call to a
  target that is no function entry of the module (`H2_HCALL`: a port
  that replaces its guest code, which the lift leaves out, such as
  `FUNCTION_EVALUATE`), as the wasm tier's `direct_enter_host` does.
- A slice that expires inside an atomic continuation (an async hook body
  waiting on a guest call, such as the tick's walks) holds its end with
  the preempt word clear
  ([snapshots-quiescence.md](snapshot/snapshots-quiescence.md), "Atomic
  continuations"). With the word set for the rest of the body, every
  direct call, host call in place and callout in place refused and every
  loop header left: on the main menu that was most of the `resume`,
  `call-gen`, `call-host` and `return` trips.

## Interfaces

- Host: `Runtime::trips()` gives the counts in `trips::NAMES` order (the
  ten kinds, then `direct`, `thunk`, `preempt`, `limit`, `callout`).
- Agent API: `profile.trips {top, targets}` gives the counts by name and
  the busiest targets, named by their overrides; `targets: true` starts
  keeping them ([agent-api-render.md](../extensions/agent/agent-api-render.md)).
- `menu_trips_disc` (boot's tests, `--disc`) boots headless to the main
  menu on the module `h2 run` uses for `H2_TIER` (clang's by default), keeps the targets over presents 480 to 600 and writes the counts
  and the busiest 60 to `$TMPDIR/h2-menu-trips.txt`.
- Browser (`web-runtime`'s exports,
  [web-runtime.md](../apps/web-runtime/web-runtime.md)): `h2rt_trip_stats(which)`
  is count `which` in the same order; `h2rt_trip_targets(1)` starts
  keeping targets (0 stops); `h2rt_trip_top(n)` writes the busiest `n`
  as `count trip target` lines into the result buffer
  (`h2rt_result_ptr`, `h2rt_result_len`).
- The page's `pace:` line, on a page on this machine, ends with
  `trips: N/s (kind n, …)`, the busiest kind first, then `in place`,
  `host in place`, `callouts in place` and `slice ends` a second
  (`stepStats.ts`, `tripLine`).
- `retail_boot` prints the counts and the busiest targets at the end.

## Rules and limits

- The census reads; it decides nothing. A trip counted or not changes no
  transfer, clock or slice end.
- A host call in place is a `thunk`, not a trip; a host call the runner
  routes is `call-host` and the trip after its return `after-host`.
- A callout the thunk routes, and its return, are `thunk`s; one the
  runner routes without its loop's top is a `callout`; one that goes
  round the loop's top (the word set, an interrupt queued, a slice end
  due) is a trip.
- Only a Rust handler's callouts and tail jumps, and returns into tokens,
  are routed in place; every transfer generated code hands the runner
  goes round its loop's top.
- The thunk routes only a call whose return is a live continuation token
  and a return to one; a scoped run (`Runner::scoped`) whose return
  address were a token would not stop there inside the thunk.
- Targets are kept per context from the flush after recording is turned
  on, so a context that never ends a run after that keeps none.

## Evidence

- **Test**: `trips_count_why_control_came_back_to_the_runner`: a run's
  start, a generated handler's call to another and its call to a Rust
  handler are counted as `start`, `call-gen` and `call-host` when the run
  ends, and their targets from the context's next run.
- **Test**: `the_thunk_routes_a_callout_and_its_return_in_place`: an
  override's callout through a continuation runs the callee and the
  continuation inside the thunk and returns to the generated caller
  inline, two transfers from the budget, three `thunk`s, no trip, nothing
  live; `a_callout_that_stops_or_finds_the_word_set_is_handed_up`: a
  blocking callee's STOP and a callout made with the word set reach the
  runner as before.
- **Test**: `the_thunk_routes_a_tail_jump_in_place`: a handler's tail
  jump to another runs inside the thunk and its return is caught inline;
  with the word set it is handed up.
- **Test**: `the_runner_routes_a_port_chain_in_place`: a chain of two
  ports and a leaf the runner started costs one trip and four
  `callout`s; with the word set before a callout that one goes round the
  loop's top, and the guest ends the same.
- **Test**: `an_atomic_body_holds_the_slice_end_with_the_word_clear_and_ends_it_after`,
  `a_body_that_spends_its_grace_comes_back_at_every_safe_point`
  (preempt.rs); `hle_return_keeps_callers_inline` (emit's direct.rs): a
  static call to a Rust handler outside the module's text is a host call
  in place on the C tier.
- **Measurement**: the main menu's trips on the fast tier, and on the
  clang tier before and after the hold, `H2_HCALL` and the callout and
  tail-jump routing ([main menu note](notes/2026-12-01-menu-trips.md)).
- **Measurement**: the retail image's direct sites and the trips of the
  wasm boot through wasmi ([2026-12-01 note](notes/2026-12-01-runner-trips.md)).

## Not verified

- The counts of a browser game run with direct calls on: the share of
  trips host calls and callouts in place remove from a frame, read from
  the `pace:` line.

## Related

- [wasm-tier.md](../recompiler/wasmgen/wasm-tier.md): direct calls and host calls in place.
- [RUNTIME-CONTRACT.md](../../crates/recompiler/emit/RUNTIME-CONTRACT.md): transfers and the runner.
- [2026-12-01 note](notes/2026-12-01-runner-trips.md).
- [2026-12-01 main menu note](notes/2026-12-01-menu-trips.md).
