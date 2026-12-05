# Kernel scheduler: the slice loop and the wake pass

Status: Built.
Code: `crates/runtime/kernel/src/threads.rs` (`Machine::run`), `crates/runtime/kernel/src/sync.rs` (`Core::wake`). Tests: `crates/runtime/kernel/tests/scheduler.rs`, `crates/runtime/kernel/tests/sync.rs`, `crates/runtime/kernel/tests/timers.rs`.
Switch: none.

One host thread runs every guest thread. Before each slice `Machine::run`
applies queued host signals, runs a wake pass, may move the clock to the
next deadline, then runs a DPC or one thread. The order in which the wake
pass readies threads is part of the game's determinism: co-op lockstep and
state hashes depend on it, so it is fixed and pinned by tests.

## How it works

```mermaid
flowchart TD
  A[collect_threads: build contexts for new threads] --> B[drain_deferred_into_failures: host signals, in queue order]
  B --> C[Core::wake]
  C --> D{idle?}
  D -- yes --> E[clock to idle deadline, wake again]
  D -- no --> F[pacer wait]
  E --> F
  F --> G{DPC due before threads?}
  G -- yes --> H[run one DPC or periodic source]
  G -- no --> I[pop_ready: run one thread slice]
```

### The wake pass (`Core::wake`)

| Step | Code | Order |
|---|---|---|
| 1. Each overdue timer, earliest first | `next_due_timer`, `expire_next_timer` (`timers.rs`) | deadline, then address |
| 1a. Before each expiry, sleepers and timeouts due strictly earlier, and waiters that can proceed | `wake_waiters(d < deadline)` | as step 3 |
| 2. Periodic sources due by now are queued as DPCs | `fire_periodic` (`timers.rs`, `periodic.rs`) | source ID |
| 3. Sleepers due, then waiters that can proceed or have timed out | `wake_waiters(d <= now)` | sleepers by thread ID, then waiters in wait order |
| 4. Free unreferenced kernel-owned objects | `collect_objects` | address |

`mark_ready` appends to `Core::ready`, so the order above is the order
equal-priority threads next run. A waiter is tested with `acquire`, which
checks every object before it consumes any (WaitAll is atomic) and, for
WaitAny, takes the lowest-indexed signalled object. Waiters still blocked
keep their place in `Core::wait_order`.

## Rules and limits

- **Wake order is fixed.** Sleepers by thread ID, then waiters by the time
  they began to wait. Pinned by
  `released_waiters_ready_in_wait_order_not_thread_order` and
  `one_wake_pass_readies_sleepers_by_thread_id_then_waiters_in_wait_order`
  (`tests/scheduler.rs`), and the timer cases in `tests/timers.rs`.
- **A pass allocates nothing in the usual case.** `acquire` keeps the kinds
  and the signalled set on the stack (at most 64 objects,
  MAXIMUM_WAIT_OBJECTS); a waiter's object list is lent to the test, not
  cloned; the wait queue turns over in place; the sleeper list is built
  only when a sleeper is due.
- **Lookups, not scans.** `HandleTable` keeps a live-handle count per
  object (`handles.rs`, rebuilt on a snapshot load), so `collect_objects`
  tests each owned object with map lookups and walks the threads' wait
  lists only for objects with no handle, pin or owner.
- **Cached deadlines.** Each periodic source keeps its next deadline
  (`Periodic::due`), recomputed only when periods come due or a snapshot
  loads; the test in the wake pass is one compare.
- **Empty work is skipped.** `drain_locked` returns after the leaf lock
  when no signal is queued. `collect_threads` walks the records only when
  `Core::unstarted` is set (a thread was made, or a snapshot loaded).
- **Signals are not batched.** Each deferred signal runs its own wake
  pass, as `KeSetEvent` does: two signals of one auto-reset event must
  ready two waiters.

## Evidence

- Cost ranking that these rules answer: [lab profile 0078](notes/2026-12-05-kernel-overhead-profile.md).

## Not verified

- The saving of these changes on a frame: no profile of them yet.
- `ensure_object` still decodes each object's header from guest memory on
  every test; dispatcher objects in guest memory have no kernel-owned
  lifetime, so a cache would need a write watch on the header.
- `Machine::run` takes the guest memory lock twice per slice
  (`Memory::lock`); merging the two needs the pacer wait moved.

## Related

- [kernel-imports.md](kernel-imports.md): the imports these calls serve.
- [snapshots.md](../snapshot/snapshots.md): which scheduler state a snapshot keeps.
