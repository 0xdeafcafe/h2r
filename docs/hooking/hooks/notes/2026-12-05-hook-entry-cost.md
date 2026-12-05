# Hook entry cost on the guest thread, 2026-12-05

What the guest thread pays to cross from lifted code into Rust hooks and
back: the guest memory lock, TLS, the runner's dispatch, the hooks
crate's entry and chain code. Evidence for
[feature-engine.md](../feature-engine.md), "Installing a chain" and
"Kinds".

## Captures

macOS `sample` reports (1 ms) of a windowed `h2` on 05a_deltaapproach,
clang tier, paged memory model (the gate; `MemoryGuard::drop` publishes
the fast view). All five were taken between 01:00 and 01:54 on
2026-12-05, before `21526caa0c` (01:59) landed. The owner's capture
files (`weapons/`); not in the repository.

| Capture | Guest samples |
|---|---|
| `delta-sample.txt` | 1,449 |
| `delta-flat-sample.txt` | 1,672 |
| `ab-nopose.txt` | 1,032 |
| `ab-pose.txt` | 1,090 |
| `ab2-nopose.txt` | 1,060 |

```sh
python3 scripts/sample-hook-cost.py <capture>.txt            # thread "guest"
```

The script puts each sample's leaf frame in a bucket by symbol and
splits `Memory::lock`'s acquisitions by direct caller into "found held"
(through `LockContention::contended`) and "found free".

## Self time by bucket

Share of the guest thread's samples whose leaf frame is in the bucket.

| Bucket | delta | delta-flat | ab-nopose | ab-pose | ab2-nopose |
|---|---|---|---|---|---|
| lock wait (contended) | 10.4% | 12.9% | 13.8% | 10.0% | 12.0% |
| lock take and release | 8.1% | 4.4% | 5.3% | 7.2% | 5.0% |
| write watch | 3.1% | 3.3% | 2.5% | 2.9% | 2.6% |
| runner dispatch | 2.4% | 2.3% | 2.8% | 2.8% | 1.8% |
| hooks entry and chain | 0.7% | 0.7% | 1.0% | 0.9% | 1.1% |
| TLS (`_tlv_get_addr`) | 0.6% | 0.4% | 0.8% | 1.1% | 0.6% |
| cold access from C | 0.6% | 0.5% | 0.5% | 0.9% | 0.6% |
| under a Halo 1 hook (inclusive) | 0.1% | 0.2% | 0.2% | 0.3% | 0.2% |

"Lock take and release" includes the wake on release
(`__psynch_mutexdrop`) when a waiter is queued. "Runner dispatch" is
`execute_dispatched`, `host_call`, `step`, `run_inner`,
`push_continuation`, `call_inline` and `h2rt_thunk` themselves, not the
code they call. `call_inline` is 1 sample of self time in
`delta-flat` (41 inclusive, all of it the generated callee).

## Who takes the lock

`delta-flat`, `Memory::lock` by direct caller (samples). A wait's
chance is per acquisition, so the "found held" column is a proxy for how
often each caller takes the lock.

| Caller | Found held | Found free |
|---|---|---|
| `hooks::entry::RtMem::with` (an async body's `cx.read`/`cx.write`) | 46 | 10 |
| `runtime::ffi::read` / `write` (generated code's helper) | 82 | 0 |
| `sim_native::manager_arm::run`, `run_manager`, `run_pose` | 32 | 9 |
| `sim_objects::segment` | 16 | 0 |
| `hooks::entry::drive` | 12 | 0 |
| `SimNative` feature closure | 7 | 1 |
| `hooks::install::place` closure | 0 | 5 |

The helper's reads and writes are all "found held": generated code
falls to the helper only when another thread has the gate
(`Memory::gate_busy`), so they come with the contention.

The holder in every capture is `dsound-output`
(`Hle::render_leased_job`, its completion half run through
`Hle::host_call` under the guest memory lock): 436 of its 1,670 samples
in `delta-flat` wait for the lock and 40 spin on the gate.

## Ranked

| # | Cost | Guest share | State |
|---|---|---|---|
| 1 | Waiting for the guest memory lock while `dsound-output` holds it | 10.0 to 13.8% | Fixed by `21526caa0c`: the output thread leaves the completion half to the guest's completion DPC and never takes the lock (docs/platform/dsound/dsound.md). Not re-measured. |
| 2 | Taking and releasing the lock uncontended (`Memory::lock`'s gate, the C dirty-bit drain, the publish on drop, the pthread mutex) | 4.4 to 8.1% | Open. Most acquisitions are the async bodies' per-access guards and the animation manager's and object update's bodies (row above). |
| 3 | Write watch (`WriteWatch::mark`, `watch_writes`) | 2.5 to 3.3% | Not hook machinery: the animation manager's `watch_virtual_read` and plan commits. |
| 4 | Runner dispatch per crossing | 1.8 to 2.8% | Open; of it, the boxed continuation of each async guest call is about 0.5 to 1% (malloc under `hooks::entry::transfer`, free under `execute_dispatched`). |
| 5 | Hooks entry and chain code | 0.7 to 1.1% | Two guards cut (below). |
| 6 | TLS | 0.4 to 1.1% | Open: `LockContention::lock`'s thread tag, `RustScope`, `RUNS`. |
| 7 | Halo 1 hooks on a Halo 2 map | 0.1 to 0.3% in their bodies | Open (below). |

## Changed in this lane

- `Obs::arg_u32` and `Call::arg_u32` take the guest memory lock only for
  a stack argument; a register argument is read from the CPU. Before,
  every call took a guard. Test: `crates/hooking/hooks/tests/install.rs`,
  `a_register_argument_is_read_without_the_guest_memory_lock`,
  `a_stack_argument_is_read_from_guest_memory_under_its_lock`.
- `install::place`'s after path takes one guard for the return address
  and the continuation push, where it took two. Behaviour tests:
  `an_after_hook_sees_and_changes_the_result`,
  `two_tick_observers_both_run_after_the_tick`.

Both are a fraction of row 5; no capture after them yet.

## Not changed, and why

- **One guard per async poll** (`RtMem::with`). The tick body's poll runs
  the tick rows (`TickHost::run`) inside it, and those take the lock
  themselves: a guard held across the poll deadlocks on the first one. A
  guard the same thread hands out again would also have to be released
  before generated code runs (`call_inline` from a body) and before any
  wait on another thread. Worth at most the "found free" share of row 2
  once row 1 is gone.
- **Halo 1 hooks off Halo 2 maps.** The plan installs once at boot for
  every map, and each Halo 1 hook tells a Halo 1 map from its own tag
  marker (`H1_PROJECTILE_VELOCITY_CURVE`, the glow's `MAGIC`), so there is
  no map-level switch to gate them on at dispatch. Removing their
  overrides on a Halo 2 map needs a plan per map kind. Their bodies are
  0.1 to 0.3% here; the crossings they force on points no other feature
  hooks (`VECTOR_LENGTH_3D` is one, marked hot) are not separable in
  these captures.

## Next measurement

The same capture after `21526caa0c` and this lane's commit, 05a, clang
tier: `h2 lab bench --level 05a_deltaapproach --host lab-mac` with a
`profile.sample` of the guest thread, then the script above. Rows 1 and
2's "found held" column should be near zero.
