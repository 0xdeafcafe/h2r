# The `transition_state` loop row (2026-12-03)

Question: `sim_frame_loop_transition_state_ns` read 1.88 ms per frame in a
live VR run (Old Mombasa, no transition) while the other loop items took
0.1 to 0.6 ms. Read from the lifted C of the image at
`/Volumes/Builds/h2recomp/image/src` (`shard_0018e.c`, `shard_00149.c`,
`shard_00148.c`); no game was run, so the cause below is a reading, not a
measurement.

## What the row spans

`game::frame_items` hooks `LOOP_TRANSITION_STATE` (`0x0018e810`) with an
`observe_before` (`frame_rows::enter`) and an `observe_after`
(`frame_rows::exit`). The span is everything from the hook's entry to the
return of the call at `0x0012b487`: the other hooks on the same address
(`before` and `observe_after` of `PROCESS_TRANSITION`,
`agent::sim::calls::activation`), the hook wrapper's guest-memory lock
(`hooks::install::place`, the shadow call of the after links) and the
retail body. `frame_rows` takes out kernel calls, frame steps and other
threads' slices; lock waits and Rust hook time stay in.

## Retail steady state (nothing pending)

```
0x18e810  al = [0x4ed39d] (options pending); [0x4ed39e]; [0x51ea10] > 0 ?
          -> call 0x149318            (every frame)
0x149318  three iterations, keys 0x3a, 0x23, 0x38:
            call 0x1492d6 (al=4)
              0x148262  table lookup, 0x54d5c4 + id * 64   (a few compares)
              0x149278 x2  read [rec + 0x70], compare with 7, 8, 0xf0
          all three held -> bl = 1                (a controller button chord)
0x18e839  chord not held, or [0x4ed39e] set, or state [0x4ed294] == 5:
          skip 0x18eb80 (teardown), 0x18ef00, 0x18ee60 and 0x18e8b0 (start)
0x18e896  clear 0x4ed39d, 0x4ed39e, 0x4ed3a4; return
```

No kernel call, file access, memset or copy: about 100 guest instructions.
It cannot take 1.9 ms. The teardown and start callees run only when options
are pending (`docs/apps/app/level-boot.md`, "pending transition").

## What is ours on that span

`install_reload_recovery` (editor reload, always installed with the agent
API) puts a `before` and an `observe_after` on `0x18e810`. Every frame the
`before` took `rt.memory()`, the guest memory lock, only to find
`Queue::transition` empty. The `observe_after` on the same address and the
wrapper's `rt.memory()` for the shadow call are the same kind of
acquisition. A wait for that lock lands in this row (the item's `enter`
runs before the lock is taken). `Runtime::memory_waits` keeps who held it.

Change: `Queue::begin_transition_lazily` asks for the memory only while a
reload is queued; test
`activation::tests::a_frame_with_no_queued_reload_does_not_ask_for_the_guest_memory`.
This removes one of the lock acquisitions per frame in the span, not the
wrapper's own. Whether it moves the 1.9 ms is unmeasured.

## To settle it live

1. `h2 agent profile.counters` before and after, `sim_frame_loop_*_ns`.
2. `h2 agent profile.sample.start`, 300 frames, `profile.sample.stop`: the
   top frames under `hooks::install::place` show a wait (lock) or work.
3. `sim.lock_waits` (agent-api-render.md, "Who held the memory lock?"): a
   `main <- <thread>` entry near 1.9 ms per frame means the lock.
4. A/B: run once with the agent API's editor recovery
   (`install_reload_recovery`) left out and compare `transition_state`; the
   feature id to switch off is not checked.
