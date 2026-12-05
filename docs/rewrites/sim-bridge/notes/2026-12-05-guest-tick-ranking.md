# The guest thread's frame, ranked by subsystem

Evidence for the tick driver in [sim-render-split.md](../sim-render-split.md)
and the seams in [sim-rewrite-objects.md](../../sim-objects/sim-rewrite-objects.md).

## 2026-12-05: Delta 05a, flat and VR, M1 Max

**Data.** macOS `sample` text of the `h2` process (1 ms interval, the
thread named `guest`), taken 2026-12-05 01:08 on master as it stood then
(before `3809c5a01e`, `1bea0d67d2` and `d84f9232e1`):

| Capture | Run | Guest samples |
|---|---|---|
| `delta-flat-sample.txt` | 05a_deltaapproach, flat window, clang tier | 1672 |
| `delta-sample.txt` | the same, VR | 1449 |
| `ab2-nopose.txt` | the same, render-only pose evaluation off | 1060 |

The guest thread was busy all frame: about 46 ms a frame flat, every
frame over budget for `guest_cpu` (the run's frame capture).

**Method.** The guest thread's tree is split into stacks with their self
samples. Each sample goes to the deepest frame that names a subsystem: a
Rust module (`sim_ai`/`ai_update` to AI, `sim_anim`/`node_matrices` to
animation, `sim_objects`/`sim_units`/`sim_biped`/`object_writes` to
objects, `sim_collision` to collision, `havok`/`sim_physics` to physics,
`effects_seam` to effects, `hs_runtime` to scripts) or a lifted
`h2fn_*`. A seam's import and scatter count to the subsystem whose seam
it is. The runner's continuations flatten the call tree, so a lifted
routine's callers are not recoverable from the stacks; lifted time is
ranked by routine instead.

### The ranking

Share of the guest thread's samples:

| Subsystem | Flat | VR | ab2 | Where it goes (flat) |
|---|---|---|---|---|
| Objects (Rust) | 14.8% | 15.6% | 16.1% | the AI entries' object table read again after each callout (`ObjectReads::sync` 3.0%, `take` 1.1%), the players seam's table import 2.0%, the walk segments 3.1%, unit and biped update 2.8% |
| Lifted code, own time | 14.1% | 15.5% | 17.2% | thin: no routine above 0.7% self; `000bdb60` (animate) 3.2% and `001fc7e0` 3.8% inclusive, both mostly calls back into Rust. Another 4-6% is lifted code's host-call thunks and memory helpers |
| Guest memory lock wait | 12.9% | 10.4% | 11.9% | `dsound-output` held the lock (fixed since, `3809c5a01e`, `21526caa0c`) |
| AI | 11.4% | 9.1% | 11.1% | the seam: record import and scatter (`import_pool`, `scatter_block`), the callout exchange, allocation; the AI's own work under 2% |
| Render on the guest thread | 10.9% | 7.4% | 7.1% | not the tick: `render_bridge::one_frame` |
| Animation | 8.9% | 10.2% | 8.3% | the resource cache's request path 2.2% (its write-watch upkeep 1.6%), manager bodies 3.1% inclusive, node matrices 1.4%, anim points 1.6% |
| Runtime and other | 7.1% | 10.1% | 7.7% | the frame sleep 1.1%, runner and dispatch |
| Collision | 6.0% | 5.6% | 6.7% | `install_collision` queries 3.0%, plan reads and writes |
| Physics | 2.3% | 3.4% | 3.0% | Havok heap import, `install_physics` |
| Theater | 1.6% | 1.9% | 1.3% | film recording, not the tick |
| Players, effects, sound, scripts | 4.0% | 3.7% | 3.2% | |

Across all three runs the order holds: objects, AI and animation lead the
Rust side, and their cost is mostly seam upkeep (reading the guest's
records again, watching and draining written pages, allocation), not the
simulation itself.

### Picked from it

Not redone (landed after the capture): the audio lock, the sim-ai,
players-seam, sim-collision and render-scratch allocation cuts, and the
AI seam cuts (marker lookups, gated callouts, the spawner skip, sampled
seam timers).

| Item | Cost (flat) | Change |
|---|---|---|
| Animation resource cache | 2.2% | Each guest write to a watched page dropped the whole table and resubscribed its write watch: two 2 KiB bitmaps allocated, the watch's union rebuilt on the unsubscribe and on every page watched again, and every value read again. The table now drains the written pages and drops the values on them alone; the subscription and its pages stay (`sim_anim/manager/watch.rs`, `Watch::drain`). |
| AI entries' object reads after a callout | 3.0% (`sync`), 1.1% (`take`) | A listed read compared every slot on a written header page (341 a page) with the table; it now compares the page's headers and bitmap words with the shadow of the bytes the table last agreed with, in one read, and visits the changed rows alone (`HeaderShadow`, `sim-objects/src/table.rs`). `is_current` asks of the table's parts one by one, so a write to another array inside the watched span no longer forces a read (`ObjectTable::is_current`). |
| AI record imports and scatters | most of 9.1-11.4% | A pool the guest wrote was read again with every loaded record dropped, and a dirty slot's whole element stored even when unchanged (which wrote the page, so the next crossing dropped the pool's records again). A watched crossing now keeps each loaded record on pages no store reached (`retain_records`, `Pool::keep_loaded`); a scatter stores only the bytes that differ (`store_runs`), the allocation state and bitmap word only when changed; the spawners are vouched for like the blocks, the flock tables decoded only when their bytes change, and a slot's load reuses one buffer (`sim-ai/src/guest.rs`). |
| Object pool resync, listed pages | 0.7% | `BlockPool::check_listed` collected the block headers on the written pages into a vector, then did three more map lookups a block (above, below, the block). It now walks the map once a page and reads each block's neighbours off the walk (`sim-objects/src/heap.rs`). |

Not measured after the change: these need a fresh capture on the quiet
laptop (`h2 lab`) to put numbers on them.

**Reproduce.** `sample <pid> 2 -f out.txt` during a 05a run, then split
the `guest` thread's tree into self-sample stacks and attribute as above.
