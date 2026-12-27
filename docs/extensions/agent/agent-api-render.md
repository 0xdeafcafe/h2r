# Agent API: profiling and the render pipeline

Status: Built. Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.

## `profile`: where a frame goes

| Method | Params | Result |
|---|---|---|
| `profile.counters` | none | the frame-stats rolling window (`timeline::phase`), the numbers `H2_FRAME_STATS` prints: `frames`, `fps`, frame ms, `phase_ms`, `counts`. When nothing else collects them the glue starts a quiet 5 s window |
| `profile.capture` | `{ticks \| ms, budget_ms?, spikes?, sample?}` | percentiles, phases, counters and spikes over a window (below) |
| `profile.gpu` | `{ticks \| ms, budget_ms?, spikes?, passes?, source?}` | GPU time of the frame and of each frame-graph stage and pass over a window, from timestamp queries ([below](#profilegpu)) |
| `profile.fallbacks` | `{top?}` | where the fallback interpreter runs |
| `profile.memory` | none | the flat RAM window's counters (below) |
| `profile.memory.pages` | `{top?, census?}` | the pages outside the window by reason and owner, and the slow-access census (below) |
| `profile.entries` | `{addrs?, ranges?, reset?}` | how often each lifted function entry in a set is entered (below) |
| `profile.faults` | `{top?}` | the fault census: every guest memory fault and whether execution went on from it |
| `profile.trips` | `{top?, targets?}` | the runner's trip census: every count by kind and the busiest (trip, target) pairs |
| `profile.stores` | `{top?, reset?}` | what each store seam cost: crossings and time, and a watched reader's vouched reads, pages written and items read and kept (below) |
| `profile.sample.start`, `.stop`, `.status` | `{hz?}`, `{inline?, symbols?, spikes?}`, none | the in-process sampler; `symbols` names the frames and tops them by function, `spikes` tops only the samples inside the given windows |

```sh
h2 agent counters
h2 agent capture 900                 # 900 game ticks, about 30 s
h2 agent capture 10000ms sample      # h2 built --features perf
h2 agent profile.gpu '{"ticks":900,"spikes":20,"passes":true}'
h2 agent fallbacks 20
h2 agent flatmem
h2 agent slowpages on              # start the slow-access census
h2 agent slowpages 30              # outside pages and the 30 slowest
h2 agent faults
h2 agent stores reset; sleep 10; h2 agent stores   # store seams over 10 s
h2 agent profile.entries '{"ranges":[["0x337000","0x388000"]]}'   # the network stack
```

- **`profile.capture`** keeps every frame-stats row over the window and
  answers `frames`, `fps`, `frame_ms` and `busy_ms` (frame less pacing) as
  mean, p50, p95, p99, max and total; the same for each phase (`cpu`,
  `decode`, `encode`, `submit`, `gpu-wait`, `pace`, `render-wait`, `d3d`,
  and `render` when the render-timing feature measures it); mean, max and
  total of each counter (`draws`, `passes`, `uploads`, ...); `over_budget`,
  the frames longer than `budget_ms` (default 33.3); and `spikes`, the
  worst of them (20 by default, at most 500), each with its present
  number, game tick and map, its own phases and counters, its three
  biggest phases (pacing left out) and `causes`. Every frame is also
  written as a CSV row (present, end, tick, map, total and busy us, each
  phase in us, each counter) under the cache directory's `captures/`, and
  the reply gives its path. A frame belongs to the last tick that had ended
  when it did. By ticks the window is 1 to 36000 (it gives up after 600 s
  with `complete: false`); by `ms`, 1 to 600000. One capture at a time; it
  is read-only. With frame stats off it answers `UNAVAILABLE`
  (`crates/extensions/agent/src/capture.rs`).
- **Causes.** The reply's `causes` counts every frame over budget, listed
  or not, by cause (`crates/extensions/agent/src/capture.rs`, `causes`):
  `shader_compile` and `pipeline_compile` (any on the critical path),
  `texture_uploads` and `gpu_readback` (more than twice the window's
  median, and at least one), `file_io` (the guest's file calls took at
  least 2 ms of host time in the frame, or at least a tenth of its busy
  time: the `file_io_us` counter; bytes read alone never count), `gpu`,
  `render_thread` and `pushbuf_decode` (that phase is at least 40% of the
  frame's busy time), else `guest_cpu` when the guest's own time is the
  biggest phase. These are what the counters show, not a proof.
- **Simulation in a spike.** Each spike also has `sim`, the game ticks
  that ended inside the frame, when the host reports them (the game does:
  `game::agent_methods`, `TickSims`; `agent::TickSimSource`):
  `ticks` and `tick_ms`, the tick bodies' time from the tick driver's
  ledger (as `sim.ledger` reads it); `trips`, the runner's trips in the
  frame (`profile.trips`' trip kinds summed: transfers that came back to
  the dispatch loop); and the 8 costliest of each of `rows` (the tick's
  rows by name, `calls` the ticks that ran them), `seams` (the store seams
  of `profile.stores`) and `callouts` (the guest functions the tick's
  `World` rows called, by callee name, each call's seams included;
  `engine::store_stats::callout`), each `{name, calls, ms}`. Seams and
  callouts nest in rows, and some seams in callouts, so the lists overlap
  and do not sum to the frame. A frame no reporting tick ended in has no
  `sim` (`crates/extensions/agent/src/capture.rs`, `spike_sim`).
- **The slowest callout.** A callout also has `max_ms`, its slowest single
  call in the frame, and `slowest`, what that call was given, each a hex
  word: `target`, the registers it set (`eax` to `edi`), its first four
  stack arguments (`arg0` to `arg3`), and what the callee's kind names. An
  AI callee (`ai_*`) names `actor` (its `eax`, the actor update's callees'
  argument). `havok_agent_collide` names its leaf `agent` from `ecx` and
  its table `agent_vt`. For each of its first two arguments it reports
  the collidable (`body_a` or `body_b`), the entity (`entity_a` or `entity_b`)
  and its Halo object when present (`object_a` or `object_b`).
  Nested shapes report their own address and the root entity and object.
  The manager's process runs inside the pair pass. A new sphere contact's
  `havok_contact_add` reports the manager in `ecx` and the contact pointer
  in `arg3`. A read that
  faults leaves its field out (`engine::sim_tick::slow_args`; the
  callee's counter keeps its slowest call between tick marks,
  `engine::store_stats::Seam::is_slowest`).
- **The AI's Rust entries.** The callouts also list each `sim-ai` port
  the guest calls (`sim_ai_<addr>`, `sim_ai_270930` the path request),
  its stores' import and write-back included, whose `slowest` names
  `target`, `eax` to `edi` at the entry and `arg0` to `arg3`
  (`sim_bridge::sim_ai_entries`, `note_slowest`), and each guest
  function such a port calls (`sim_ai_callout_<addr>`), the stores put
  before it and read back after included; those moves alone are the
  seam `sim-ai callout stores` (`sim_bridge::sim_ai_host`). An entry
  called from a lifted callee nests in that callee's time.
- **Was the thread running?** `sim` also has `cpu_ms`, the game thread's
  CPU time in those ticks' bodies (`timeline::host::thread_cpu_ns`), and
  `faults`, `major_faults` and `preempted`, the process's page faults
  (minor, and read from disk) and involuntary context switches over them,
  every thread's (`timeline::host::process_faults`, `getrusage`; zero on
  Windows and the browser). A spike whose `cpu_ms` is near `tick_ms` was
  computing; one well under it, with faults or preemptions, was paging or
  descheduled. The tick driver reads them at each tick's entry and exit
  (`engine::sim_tick::Ledger::host_usage`).
- **Who held the memory lock?** `sim.lock_waits` lists the waits on the
  guest memory lock that ended over those ticks, every thread's, each
  named `<waiter> <- <holder>`: the thread that waited and the thread
  that took the lock last when the wait began, by thread name (`thread
  <n>` for an unnamed one). `calls` counts the waits and `ms` their time,
  most time first. A spike whose `cpu_ms` is well under `tick_ms` with a
  large `main <- <thread>` entry waited for that thread. The runtime keeps
  them (`Runtime::memory_waits`, `crates/runtime/runtime/src/services.rs`);
  the holder is a relaxed read, so a wait that began as the lock changed
  hands may name the thread before.
- **Native renderer counters.** `profile.counters` and `profile.capture`
  use the field names of `H2_FRAME_STATS_CSV`. Each response and capture
  CSV includes native columns with activity in its window; the streaming
  CSV writes a fixed header at startup. Each `native_<stage>_` prefix has
  examined and suppressed guest items, refusals by reason, prepare and
  encode nanoseconds, GPU buffers and bind groups created, upload bytes and
  pipeline misses; per-view columns count reference and display ranges
  attempted and committed and invariant failures. For example
  `native_world_v1_display_recorded` can be positive while
  `native_world_v1_display_ranges` is zero when the display copy fails
  validation. Frame captures also include `native_lights_worker_round_trips`
  and `native_lights_reference_passes` / `native_lights_display_passes`.
  Definitions: [native-renderer.md](../../engine/native-render/native-renderer.md#frame-counters).
- During map preparation, `setup_<stage>_worker_ns` sums elapsed time on workers
  between presents for world, lights, fog, water, decorators, objects, layers,
  pipelines, nav and visibility. Concurrent jobs can contribute more than one
  frame's duration. `setup_over_33ms_frames` counts presents more than 33⅓ ms
  apart while measured work overlaps that interval. Use the capture's phase
  breakdown to distinguish a blocked frame from work running alongside it.
  `setup_dispatch_ns` times foreground handoffs for BSP activation and
  publication, object and light models, first-person models, resident decorator
  geometry snapshots and bot map changes.
  `setup_dispatch_stalled_frames` counts over-budget presents whose handoffs
  alone took more than 33⅓ ms.
  `d3d_entries` counts guest D3D entry calls that ran, `d3d_residual_draws`
  the guest draws `d3d` handed to its backend (what no native replacement
  claimed) and `d3d_push_words` the push-buffer words it decoded.
  `native_inline_full` and `native_inline_fast` count the native inline
  draws (particles) resolved in full and on a same-state run's fast path,
  and `queued_runs` and `queued_run_draws` the queued native admissions the
  render thread prepared and the draws in them
  ([native-particles.md](../../engine/native-render/objects/native-particles.md)). They are
  always on: an integer add into the calling thread's frame, or one relaxed
  load when frame stats are off
  ([retire-d3d.md](../../graphics/retire-d3d.md), slice R0).
  For inactive map slots, `map_slot_vfs_wait_ns` times the render-frame hook
  acquiring the shared VFS and `map_slot_check_ns` times its checks for
  changed source files after acquisition. A slot check runs at most twice a
  second and requires an inactive candidate.
  `load.timeline` also sums these counters for the stall and settling periods.
- **Fallbacks.** `profile.fallbacks {top}` (20 by default, 1 to 500)
  returns the fallback interpreter's totals and its entry addresses ranked
  by instructions interpreted, each with hits, x87 instructions and the
  function it is in (the nearest analysed start at or below it). Kept per
  address in `boot::fallback::Stats::by_site`, at most 4096 addresses
  (`sites_full` says when later ones count in the totals only). Slim host
  modules also report `cold_entries` (interpreter invocations for omitted
  owners) and `cold_sites` (distinct owner/selector pairs); the boot log
  names each pair on first use.
- **Flat RAM window.** `profile.memory` answers the counters of every
  runtime's flat RAM window in the process, summed
  (`runtime::window::process_stats`, answered by boot's agent glue;
  [contract-thin-transfers-flat-ram.md](../../runtime/contract-thin-transfers-flat-ram.md),
  section 4.1). They are always on. `windows` is how many there are and
  `aliased` how many hold RAM (guest RAM is aliasable once a flat-RAM
  module is registered, or from the start with `H2_FLAT_RAM=1` at run
  time). `fixups` counts faulting accesses sent to their slow path; the
  null window a context uses with fast memory off is not counted. `pages_outside` counts mapped guest pages the window does not
  hold: non-congruent with their backing, sharing a host page with one,
  byte-granular or armed by the access trap. Each costs a fault and the
  helper per access once flat accesses are emitted. `congruence_skipped`
  is the physical RAM, in bytes, the congruent allocator jumped over to
  give a fresh allocation the residue of its address. A slow page shows as
  `fixups` rising or `pages_outside` above zero.
- **Which pages, and why.** `profile.memory.pages {top, census}` (`top` 1
  to 500, 20 by default) names them. `outside` is every page
  `pages_outside` counts (`Guest::outside_runs`, `runtime/src/guest/pages.rs`):
  `pages`, `runs`, `by_reason` and the `top` largest runs, each `{va,
  pages, reason, owner, mapping: {va, len, physical}}`. `reason` is
  `non_congruent`, `shares_host_page` (whole and congruent, but its host
  page also holds a page that is not, or one with another physical host
  page), `byte_granular`, `unaligned` or `trapped`; `owner` is the HLE
  claim over the run, else the physical reservation under it, else null.
  `census` is the slow-access census (`runtime::slow_pages`): the guest
  pages generated code reached the checked helpers (`h2abi_v1_read*`,
  `h2abi_v1_write*`) for, in both the paged and the flat model. `census:
  true` starts it from zero, `false` stops it and keeps the counts; off,
  it costs a helper one load. It answers `armed`, `reads`, `writes`,
  `pages` (distinct) and the `top` pages by calls, each `{va, reads,
  writes, crossings, gate_busy, no_view, pc, fast, trapped, outside, owner,
  mapping}`: `gate_busy` counts calls made while another thread held the
  inline-memory gate, `no_view` calls from a context that lent no RAM view,
  `crossings` spans into the next page, `pc` is the last caller, and `fast`
  is the page's fast table entry (`{physical, read, write}`) that the paged
  inline path checks. A page whose `fast` entry allows the access and
  whose calls are mostly `gate_busy` is slow for the gate, not its mapping.
- **Entry counts.** `profile.entries` (`Act`) tells whether lifted
  functions ever run, so unreached code can be pruned from the lift.
  `addrs` is a list of entry addresses (numbers or `"0x..."`); `ranges` is
  a list of `[start, end)` pairs, each expanding to every lifted function
  entry inside it (`Dispatch::lifted_entries_in`). The union is counted
  from this call on (counts already taken are kept) and answered as
  `rows` of `{addr, entries}`, ascending, with the entries never hit at 0,
  plus `total`, `entered`, `never`, `watching` and `reset`. `reset: true`
  zeroes the counts it reads. Neither field reads the set already
  counted; both empty stops counting and forgets it. A set over 65536
  addresses is refused. `runtime::entry_count` counts in the runner's
  `step` for every CALL or JUMP to a watched entry, behind one relaxed
  load when nothing is watched. A watched entry's entry-table element holds
  the host-call thunk, as an overridden entry's does, so a direct call from
  another generated body reaches the runner and is counted; a call between
  two functions of one body is a C call and is not seen, so an entry only
  reached from its own body reads 0.
  Counts sit in a dense array: an index over the span from the lowest to
  the highest watched address (a `u32` per byte, zero-filled, at most 64
  MiB of span) gives each entry its slot, and the slot's `AtomicU64` takes
  the increment under a shared read lock. A hash lookup per CALL or JUMP
  would be the larger cost once every lifted entry is watched; the array is
  two loads and one atomic add.
- **Coverage ledger.** `H2_COVERAGE=<ranges>|all`
  ([switches.md](../../runtime/switches.md)) watches the same set from boot, before any
  agent call (`game::coverage_ledger`, started in `boot`). On exit and every
  60 s the counts since the last merge go into
  `~/Library/Caches/h2recomp/coverage/<image id>.json`; the image id is an
  FNV-1a hash of the lifted entry addresses, so a build that lifts other
  functions starts a new ledger. The file holds the session count, the
  address ranges and how many sessions counted each, per entered function
  its total entries, the sessions that entered it and its first and last
  merge (Unix seconds), and a log of the last 200 sessions with the level
  and menu map names each reached (sampled about once a second). The
  merge takes differences from the last totals, so an agent `reset` between
  merges does not lose counts. An agent `profile.entries` with an empty set
  stops counting; the next merge starts it again from zero. Two games
  writing one ledger at once keep the last writer's merge. `h2 graph`
  reads the file ([graph.md](../../apps/cli/graph.md#coverage)). With `all`, every
  lifted entry's table element holds the host-call thunk, so every direct
  call between generated bodies goes through the runner: the per-entry
  count is cheap, the thunk is not. `all` is for coverage sessions; measure
  the frame time on a `h2 lab` run before relying on it in play.
- **Faults.** `profile.faults {top}` (20 by default, 1 to 500) is the
  fault census (`runtime::fault_census`,
  [block-clock-imprecise-faults.md](../../runtime/block-clock-imprecise-faults.md)):
  `generated` (memory faults raised by an accessor generated code called)
  and `runtime` (raised by the runtime or a Rust handler); `ended` (faults
  a run returned to its caller with); `continued` (times guest execution
  went on, on the same context, from the state a fault left) and
  `continued_generated` (of those, generated faults);
  `precise_exits_needed`, true when `continued_generated` is not 0; and
  the `top` fault PCs by count, each with `source`, `count`, `continued`
  and the first fault's `addr`, `len`, `access` and `reason`. Kept per PC,
  at most 4096 (`sites_full`). It counts from the process's start. It also
  names the image's choices: `clock` (`accesses` or `blocks`),
  `imprecise_faults` (module feature 128), and `continued_imprecise`, the
  continuations from a fault whose EFLAGS were inexact (should be 0).
- **Trips.** `profile.trips {top, targets}` is the runner's trip census
  (`runtime::trips`, [runner-trips.md](../../runtime/runner-trips.md)):
  `counts`, every count by name (the ten trip kinds, then `direct`,
  `thunk`, `preempt`, `limit`, `callout`) since the process started, and `targets`,
  the `top` (20 by default, 1 to 500) busiest `{trip, target, name,
  count}` kept so far, `name` the override at `target` when it has one.
  `targets: true` starts keeping targets from zero (each context from its
  next run's end), `false` stops; absent leaves it. An `after-host` target
  is the Rust handler that returned, a continuation's the guest call its
  maker waited on.
- **Store seams.** `profile.stores {top, reset}` answers what each store
  seam cost since the process started or the last `reset: true` (which
  then starts from zero; `engine::store_stats`, answered by
  `game::agent_methods`). A seam is a place where a store crosses between the
  guest's memory and the Rust side. Each has `name`, `dir` (`read`, a whole
  import; `watched`, a read over a write watch; `write`, a scatter),
  `calls`, `ms` and `us_per_call`; `seams` lists the `top` (20 by default,
  1 to 500) costliest, and `total_ms` sums every seam. A `watched` seam
  is one reader of
  [sim-rewrite-objects.md](../../engine/sim-objects/sim-rewrite-objects.md)
  ("Reading the guest again") or
  [ai-boundary.md](../../engine/sim-ai/ai-boundary.md) ("Two copies, one
  state"), named by its watch's owner (`sim-world objects`, `sim-world ai`,
  `sim-world effects`, `sim-world lights`, `sim-ai entry objects`, `sim-ai entry pools`,
  `sim-ai entry players`; `sim-ai entry crossings` counts one call per AI entry
crossing in, so crossings a tick, with `vouched` the crossings whose object
table needed no read). It adds `vouched`, the crossings the watch
  vouched for (for the players, the crossings that kept the held store),
  `whole`, the rest, and `pages_written`, the pages the watch found
  written over its crossings. The objects' and the AI's readers add `unit`
  (`slots`, `pools`), `read` and `kept`: the slots a listed read visited
  (a read that compares every body counts none), and the AI pools read
  again and kept. The other seams are the world's row and callout seams
  by store (`world import ai`, `world scatter objects`, `callout import
  players`, ...) and the AI row's own (`ai row enter`, `ai row leave`).
  Nested seams count in both (a scatter inside a row's seam is its own
  seam). The guest callouts of the tick's rows are timed the same way but
  listed only in a capture's spikes (`sim.callouts`, above). The counters
  are always on: two clock reads and a few relaxed adds per crossing. A
  callout makes one pair of clock reads for its own counter and its
  slowest-call check; the seams crossed while one is in flight
  (`engine::store_stats::enter_callout`) count every crossing but time one
  in 16 and count that one 16 times (`Seam::time`), so their `ms` there is
  an estimate.
- **Sampling.** `sample: true` also runs the in-process sampler
  (`profile.sample.*`, `boot::sampling`) over the window, and `sampling` is
  what `profile.sample.stop` answers: the module-relative dump
  (`profile.h2prof` under `H2_SAMPLE_DIR`, which `h2 profile remote`
  resolves) and its sample count. With `symbols: true` the stop also
  answers `symbols` (`module:offset` to `name (file:line)`, from `atos` on
  macOS with `dladdr` as the fallback) and `top` (`self` and `inclusive`, the
  30 heaviest functions with sample counts, a function counted once per
  stack; each frame's name is cut to its function, so the lines of one
  lifted `h2fn_<addr>` are one row: `perf::remote::function_of`), so one
  call says where the frame goes. A capture's `sampling` also has `spikes`:
  `windows` (the listed spikes' frames), their `ms`, the `samples` taken
  inside them and `top` over only those, so a few slow frames are told
  apart from the window around them (`profile.sample.stop`'s `spikes`
  param, `[[from_ns, to_ns], ...]` on the timeline clock). Only an h2 built with `--features perf`
  on a host with a sampler has it; otherwise, or while a
  `profile.sample.start` run holds it, the capture still runs and
  `sampling.unavailable` says why ([xbox.md](../../apps/uwp-host/xbox.md), "Profiling on the
  console").

## `render`: the frame and the pipeline

`render.frame` and `render.stats` are host methods (types in
`crates/extensions/agent-proto-render/src/render.rs`, logic in `crates/extensions/game-render/src/render_agent.rs`).

```sh
h2 agent frame                     # the next whole frame: passes, totals
h2 agent frame draws               # ... and every draw, with its depth state
h2 agent frame constants -38..-35,58,59   # ... and those vertex constants on each
h2 agent frame snap 0,3            # ... and passes 0 and 3 read back as PNGs
h2 agent render                    # render.stats
```

### `render.frame`

`render.frame {"arm": true, "draws", "max_draws", "constants", "snap"}`
arms the recorder; the next present starts the frame and the one after
ends it, then it disarms. `render.frame {}` reads the state and the last
frame (`frame.seq` is the arming's number). `h2 agent frame` does both
and gives up after 10 s. Campaign loading frames can present before the
first simulation tick. A paused game needs a new present to complete the recorder.

The recorder reads the native frame graph's walk
(`crates/engine/native-render/src/frame_graph/observe.rs`). Each sealed
frame carries a `WalkObserver` made on the render thread
(`crates/extensions/game-render/src/render_probe/frame.rs`); the walk reports each
attachment run, slot, typed stage, draw, clear, copy and snapshot, and
the observer records them only while the recorder is armed. Unarmed, it
publishes the walk's counters as `render.stats`' `display_frame` and
records nothing. A snapshot reads the pass's colour target through the
graph's own pass observer.

- **The frame.** `totals` (passes, draws by outcome, vertices, clears,
  copies, distinct targets); `passes`: runs of work on one colour
  target and depth (a return to an earlier target is a new pass), each
  with its target (`1280x960 Rgba8Unorm`), `slots` and `stages` in
  execution order, clears, draws, vertices, primitives, and counts of
  blended and depth-writing draws; `ops`: copies with the draw count
  before them. Targets are the graph's `TargetRef` names as text.
- **A draw** (with `draws`; at most `max_draws`, 2000 by default;
  `truncated` says when there were more). Its pass, the stage that made
  it (`entry`), primitive, vertex and index counts, whether it blends or
  writes depth, `vs` (the packet's shader id) and `depth_func`. A stage
  that encodes its own commands reports only a count.
- **The clouds.** With Graphics > Clouds On and a layer in force
  (`render.clouds`' `in_force`), each game view's cloud layer is a pass
  of its own on `SceneColour` with no depth, after the view's last
  stage before its sorted transparents: `slots` holds that stage's
  slot, `stages` is `["clouds"]`, and it has one draw for each of the
  layer's passes, named in `vs` (`Clouds shade map`, `Clouds shade`,
  `Clouds march`, `Clouds resolve`,
  `Clouds shaft source`, `Clouds shafts`, `Clouds composite`) with the
  texture each draws in `target`; the layer's first frame on a target
  set lists the five `Clouds noise` compute passes first. Each draw
  `samples` `SceneDepth`. A `snap` of that pass reads the scene's
  colour with the layer composited
  ([clouds.md](../../engine/native-render/post/clouds.md#the-passes)).
  A whole-frame `render.capture` of a headless `h2 serve`
  (`H2_BOOT_GFX`) draws the same walk and holds the layer.
- **Sampled targets.** `samples` on a listed draw names the frame-graph
  targets its stage samples in place (`Stage::samples`), in the stage's
  order: `["Game(1)", "Game(22)"]`. These are what the draw's
  engine-texture stages are bound to (`screen_look::engine_texture`:
  engine texture 3 is `Game(1)`, 17 `Game(19)`, 18 `Game(18)`, 19
  `Game(21)`, 20 `Game(22)`). A layer stage lists the structure's
  targets first and the objects' accumulation target `Game(1)` after
  them; an object draw binds `Game(1)` at its place there. Absent when
  the stage samples no target.
- **Constants.** `constants` (with `draws`; at most 32 registers,
  `c[0]`..`c[17]`, the view's constant block `native_render::program`
  gives a stage) records those registers on each listed draw:
  `"constants": {"1": [x, y, z, w], ...}`. The CLI takes ranges
  (`constants 0..3,5`), implies `draws`, and `max N` sets `max_draws`.
- **Snapshots.** `snap` (at most 4 pass numbers): when such a pass ends,
  its colour target is read back and written as a PNG under the
  cache directory's `frames/`, with a `display-` or `private-` prefix.
  Read the path or error in `snaps`. A snapshot incurs a GPU round trip.

There is no per-draw display raster or texture-coordinate view: the
native stages own their transforms, and a displaced lookup is found from
the stage's `entry`, its constants and a pass `snap`.

A private capture has its own recorder. When the private scene renderer
is installed, arm the recorder before requesting a lighting capture,
then read its result:

```sh
h2 agent render.frame '{"source":"private","arm":true,"draws":true,"snap":[0]}'
h2 agent render.capture '{"lighting":"retail"}'
h2 agent render.frame '{"source":"private"}'
```

The next completed private draw supplies the report. Each row covers
draws and clears on the same attachments, with their view/slot pairs
in `slots` and typed stage names in `stages`. A copy ends a row even
when the following draw uses the same attachments. The `draws` list and
vertex totals describe carried guest draws, and `snaps` reads the chosen
passes before the following graph operations. `private_frame` identifies
the source scene, present and lighting mode. Its `passes` counts logical
attachment runs. The backend's `render_passes`, `backend_draws` and
`submits` include work caused by requested snapshots. The private
recorder measures wall time from graph entry to final readback.
Omitting `source` or specifying `"display"` reads or arms the display
recorder independently. A request for `"private"` returns `UNAVAILABLE`
when the host has no private scene renderer.

### GPU time per stage

GPU timing is off until something arms it: `profile.gpu` does, for its
window (`crates/platform/gfx/src/timing.rs`, `arm`). Off, a walk takes no
query set and every pass's stamp request is one atomic load that answers
none, so an unprofiled game pays nothing.

Armed, each walk takes one of eight query sets (made at the first armed
walk). Each piece of work it times opens a scope under its key, the
graph's view, slot and stage name and whether it drew under a water
reflection's mirrored view (`mirrored`). Every render and compute pass a
stage can reach asks for its pass's stamps as
`timestamp_writes: gfx::timing::pass_stamps("label").render()` (or
`.compute()`); inside a scope that gives the pass a pair of timestamps
at its first and last GPU work, outside one it gives none.

So a stage
that encodes its own passes (post, water, shadows, particles,
reflections, contact AO, the HUD) is timed with pass-boundary
timestamps alone (`TIMESTAMP_QUERY`), which is all Apple silicon has: a
stage's span is its first pass's start to its last pass's end, and each
pass is kept by its label. Where the adapter also has
`TIMESTAMP_QUERY_INSIDE_ENCODERS`, timestamps between commands bound the
stage as well. A stage whose commands begin passes and stamp none says
so by name.

A span overlaps the stages before it: Apple's GPU begins a pass's vertex
work while the passes ahead of it still run their fragments, and samples
the pass's start there, so a small HUD pass's span can cover most of the
frame. A stage's own time is what it adds to the frame
(`gfx::timing::read_frame`): each of its passes, taken in the order they
were encoded (the order the queue runs them), from the later of its start
and the latest end of every pass before it, to its end. Own times do not
overlap; they sum to the part of the frame's span that stamped passes
account for, and the rest is untimed work (clears, copies) or the GPU idle
between submits. Ranking and budgets use own time.

A pass without timestamps can overlap the next timed pass. Its work may
then count towards that pass’s own time. Inspect the CSV for untimed
stages before attributing a long interval to one shader. The renderer
timestamps the Halo 3 object and sky draws, sky bodies, water, ripples
and transparent surfaces separately.

The frame's own work is timed in slot `frame`: its clears (`clear`, and
the mirror's depth clear, `mirrored`), edge anti-aliasing (`smaa`) and the
present's blit to the window (`present`, the frame's last GPU work).
A texture copy is no pass, so `copy` has time only with encoder
timestamps; without them it is listed with its reason. On Metal a render
pass is sampled where its vertex and fragment stages begin and end, so a
pass with no draws (a clear) writes no timestamps and is listed with that
reason. The app window's copy of the presented frame and its overlays
(`crates/apps/app`) are drawn on the app's own encoder, outside the
renderer's frame, and are not timed.

A display walk's timestamps resolve on the present's encoder, after its
blit; a private capture's (`render.capture`, screenshots) on its own last
encoder, and its frames are tagged `private` and kept apart. The
readback buffer is mapped without waiting and a later walk collects what
has completed, so a frame is read a few frames late and never waits on
it. Each frame read back goes to the process's history, 256 frames
(about 2 s at 120 fps), which `profile.gpu` drains as it goes.

`render.frame`'s `display_frame` and `private_frame`, and `render.stats`'
`display_frame`, carry `gpu`: the newest timed frame's stages.

```json
"gpu": {
  "status": "timed",
  "measured_frame": 412, "frames_late": 3,
  "total_us": 5210, "skipped_frames": 0,
  "stages": [
    {"view": 0, "slot": "opaque", "stage": "world", "us": 3120, "own_us": 2980},
    {"view": 0, "slot": "frame", "stage": "copy",
     "reason": "a texture copy is no pass: only TIMESTAMP_QUERY_INSIDE_ENCODERS times it"}
  ]
}
```

- `status` is `timed`, `unarmed` (timing is off; `profile.gpu` arms it),
  `pending` (no timed frame read back yet, `reason` says so) or
  `no timestamps` (the adapter lacks `TIMESTAMP_QUERY`; `reason` names
  it). A stage that could not be timed has `reason` and no `us`; a missing
  time is never a zero.
- `measured_frame` and `frames_late` count the renderer's draws (a private
  capture is one). `skipped_frames` counts draws that went untimed because
  all eight query sets were still in flight. At most 1024 passes are
  timed per frame.
- `us` is the stage's span, its first GPU work to its last, so stages
  that overlap on the GPU can sum to more than the frame; `own_us` is its
  own time. `total_us` sums the measured stages' spans.

### `profile.gpu`

`profile.gpu {ticks | ms, budget_ms?, spikes?, passes?, source?}` arms GPU
timing for a window of game ticks (1 to 36000; it gives up after 600 s
with `complete: false`) or milliseconds (1 to 600000), reads every frame
the renderer times in it, disarms, and answers
(`crates/extensions/game-render/src/render_gpu_profile.rs`, `summarise`; the game's source is
`game::render_probe::gpu`). One at a time. Without a native renderer, or
on an adapter with no `TIMESTAMP_QUERY`, it answers `UNAVAILABLE`.

```sh
h2 agent profile.gpu '{"ticks":900,"spikes":20,"passes":true}'
h2 agent profile.gpu '{"ms":2000,"source":"private"}'
```

| Field | Meaning |
|---|---|
| `adapter` | `name`, `backend`, `pass_timestamps` (`TIMESTAMP_QUERY`), `encoder_timestamps` (`TIMESTAMP_QUERY_INSIDE_ENCODERS`), `period_ns` |
| `source`, `frames` | whose frames (`display`, the default; `private`; `all`) and how many were timed |
| `frame_gpu_us` | each frame's first timestamp to its last (the present's blit included): mean, p50, p95, p99, max |
| `covered_us`, `uncovered_us` | of that span, the time stamped passes account for (the stages' own times summed), and the rest: untimed work (copies, clears on Metal) or the GPU idle, waiting on the CPU between submits or for the next drawable |
| `stages` | per `view`/`slot`/`stage` (`mirrored` when under a reflection), most own time first: `frames` it was timed in, `per_frame_us` (its own time over the window, divided by every frame), `share_pct` (of the mean span), `us` (own time per frame it ran in), `span_us` (first start to last end per frame it ran in), and with `passes` its passes by label (`count` per frame, `per_frame_us` and `us` as the stage's, `span_per_frame_us`) |
| `unmeasured` | work recorded with no time: key, `reason`, `frames` |
| `budget_ms`, `over_budget`, `spikes` | frames whose span is over the budget (default 16.7), the worst (10 by default, at most 500) with `frame`, `gpu_us`, `covered_us` and their five stages with the most own time |
| `dropped`, `skipped` | frames the history dropped before the agent read them; draws not timed because every query set was in flight |
| `csv` | every frame under the cache directory's `captures/`: `frame,source,view,slot,stage,mirrored,pass,us,own_us,reason` (`us` the span, `own_us` the own time), a `span` and a `covered` row per frame, then each stage and pass |

`covered_us` is the GPU's stamped work; `frame_gpu_us` also holds the
GPU idle between the frame's submits. A stage's time is what the GPU
spent, not frame time saved: a game whose CPU sets the frame rate keeps
its rate when a stage goes. Timing adds a pair of counter samples per
pass and a resolve per frame; measured numbers are in
[2026-12-03-gpu-stage-times.md](../../engine/native-render/notes/2026-12-03-gpu-stage-times.md).

### `render.stats`

No params. `display_rate` is the frame owner's display-rate loop, the
display frames drawn between sealed scenes at 60 and 120 fps
([framescene.md](../../engine/frame-scene/frame-scene.md), section 7). `counters.line` is the frame-stats window's
summary. `counters` also reports the per-frame means for `shadow_walk_layers`,
each `native_scene_lists_*` stage and the overlay stage's
`native_ui_overlay_*` counters. The `_native` and `_fallback` fields and
every overlay counter include zeroes. Another refusal reason appears when
its window count is positive. The overlay's counters are its items by kind
(`items`, `quads`, `text_runs`, `fills`, `glyphs`, `blurs`, `model_views`),
the draws recorded (`batches`) and the items dropped, by reason
(`refused_material`, `refused_clip`, `refused_glyph`, `refused_texture`,
`refused_blur`, `refused_movie`;
[retire-d3d.md](../../graphics/retire-d3d.md#what-replaces-each-subsystem)), and
the movie frames it drew (`movie_frames`). `native_ui_movie_*` counts the
movie's native draws: `placed` and `refused_{record,frame,picture,host,pass}`
([retire-d3d-display.md](../../engine/render-bridge/display.md#movies)).
The HUD counters measure reservations of bitmap quads (`hud_tag_quads`)
and glyph quads (`hud_text_quads`), with `hud_tag_fallback` and
`hud_text_fallback` for declined submissions. `hud_tag_recorded` counts
display-copy recordings for both kinds and `hud_tag_record_failed` counts
failed attempts per target copy, for every draw the overlay captures.
See [the HUD on the overlay](../../engine/native-render/post/native-post-hud.md#the-hud-on-the-overlay).
Menu shader bitmaps' quads count as `menu_shader_quads`, with
`menu_shader_fallback` for those the UI fan path kept. The fade's, the
bars' and the loading screen's draws count as `fade_quads`, `bar_quads`
and `loading_quads`, with `screen_fallback` for those the UI fan path kept
([the fade, the bars and the loading screen](../../engine/native-render/post/native-post-hud.md#the-fade-the-bars-and-the-loading-screen)).
The menus' (`menu_*`) are the widget draws claimed at their sorted list
(`menu_claimed`), those left out (`menu_skipped`), the passes placed for
runs with items (`menu_passes`), lists whose left-out draws did not match
(`menu_mismatch`), lists the game draws whole (`menu_refused_frame`,
`_mismatched`), drawn bitmap widgets the game keeps (a state the overlay
does not draw as the game does, `menu_refused_bitmap_state`),
other drawn widgets the game keeps by the draw not read
(`menu_refused_text`, `_model`, `_draw`, `_unreadable`,
`_unlisted`), and lists or runs whose pass was not placed
(`menu_refused_pass`;
[native-post-hud.md](../../engine/native-render/post/native-post-hud.md#the-menus-on-the-overlay)).
A list's scroll arrows and a button's image and label belong to the
widget's claim. A failed glyph-page fill or bitmap decode leaves the
whole run on the game renderer and counts under `menu_refused_pass`.
An active model widget can contribute a camera and object handles to the
scene overlay while its geometry draws in the nested model view.
The blur under a dialog counts as `modal_blurs` where the overlay's blur
replaced its quads, `modal_blur_replayed` where the game's quads were
given back, `modal_blur_refused_pass` where the host did not arm it, and
`modal_blur_refused_arguments`, `_steps`, `_combiner` and `_targets` for
calls not read
([the blur under a dialog](../../engine/native-render/post/native-post-hud.md#the-blur-under-a-dialog)).
The object-shadow list, row gather and caster each count calls to their own
entry ([native-light-gather.md](../../engine/native-render/lighting/native-light-gather.md), L7).
`counters` is `null` where the frame-stats window is not running.

`targets` is the renderer's size-bound textures by kind, each `{count,
bytes}` (every mip level and layer): `scene` (colour, previous colour,
depth), `game` (the game's render-target table), `unbound_depth`,
`reflection`, `stereo` (the two-layer colour and depth), `clouds` (march,
front and history), and `sets`, the live target sets (the display's, each
eye's, the scope's scratch set; no bytes). The sets add up: a VR run shows
two eye sets, and a scope adds a third. Targets are made at the set's
scale and dropped when it changes; one unused for 1800 draws is freed, and
the eyes' sets and the scope's are freed 120 draws after the last stereo
draw (`native-render/src/renderer.rs`, `frame_graph/targets.rs`). Read it
twice around a headset stop to see them go: `h2 agent render.stats | jq .targets`.
Absent without the native renderer.

`vr_cull` counts what the headset's culls reject, since the game started
(`native_render::vr_cull`; the culls are in
[vr-head-look.md](../game/vr-head-look.md), "Culling"). `draws` is the
two-eye headset draws and `head_over_ceiling` those whose head speed times
`cull.latency_ms` passed `cull.ceiling_deg`: the margin was too small for
the head. `gathers`, `clusters_found`, `clusters_dropped` and
`windows_dropped` come from `main_vis::publish`: clusters the flood found
and the ones left out at the guest struct's 128 regions, and windows left
out at its 512 slots (the particle, light and effect selection cannot see
those clusters). `parts_seen` and `parts_rejected` are the CPU selection of
resident world parts against the gather's cover; `objects_seen`, `objects_culled` and `objects_list_full` are the headset
gather's object walk (`scene_step::game_record`: objects listed, objects
its clip rejected, objects it admitted but had no list room for) plus the
model stage's pack per eye or run (bodies, markers). The GPU culls
(world, layers, decorators) are not counted here; `GpuWorld::read_cull_stats`
reads them for tests. Absent without the native renderer. Read it around a
turn: `h2 agent render.stats | jq .vr_cull`.

`effects` counts effects, particle systems and lens flares since the game
started; it is absent without the native renderer
([native-particles.md](../../engine/native-render/objects/native-particles.md)).
A system the frame does not draw shows here by reason, and its log line
names its `prt3`.

| Field | Meaning |
|---|---|
| `views`, `system_updates`, `stopped` | game views whose effects were prepared (`0x00176bb0`), particle systems given their per-view update (`0x00174420`), views whose system selection stopped |
| `systems`, `unseen` | active particle systems (`[0x00510c74]`) the selection `0x00174220` walked, summed over views, and of those the ones outside the view's visible clusters (`[0x00547f88 + 0x21c]`) and not the viewer's own. `systems` 0 means no system exists; `unseen` equal to it means the view marked no cluster |
| `sorted_draws` | sorted particle locations (handler `0x00173c90`, queued by `0x00174420`) drawn through their definition's draw, each one particle walk: `system_updates` above zero with this 0 means the updates queued nothing in the sorted list |
| `layer_items` | particle items of scene list 0 (draw `0x00173d80`, a definition without layer 15): no layer draw takes them, a gap logged once |
| `particles.live` | systems with births in the set the game last published |
| `particles.walks`, `particles.births` | particle walks (`0x00175610`) answered in Rust, and their particles |
| `particles.refused` | walks refused, by name: `orientation_<class>`, `template_<part>`, `callback_<address>`, ... |
| `particles.drawn` | systems the frame graph's particle stage drew |
| `particles.skipped` | by cause, zeroes left out: `capacity`, `sprites` (systems not made), `no_camera` (views passed by) |
| `particles.made`, `particles.reused` | systems the stage created buffers and bind groups for, and systems it took from its pool (one per view and system, kept while used); steady play is all `reused` |
| `particles.record_us`, `particles.commands_us` | CPU microseconds since the start the stage spent in `record` and in its commands (queue writes, update kernels, draw pass); diff two `render.stats` and divide by the frames between them |
| `flares.passes`, `flares.lenses`, `flares.reflections` | flare draw passes (`0x0002df00`), the active lens entries they walked, the reflections they made |

```sh
h2 agent render.stats | jq .effects.particles.refused
```

`uploads` counts what the GPU upload rings (`gfx::ring`) handed the queue
since the game started, over every thread: `writes`, the
`queue.write_buffer` calls (one per ring flush, which is one per frame-graph
submission for its upload arena), and `bytes`, what they carried, alignment
gaps included (`gfx::ring::flushed`). Diff two readings and divide by the
frames between them for a frame's share; in the browser each write is an
IPC and a copy into the GPU process. Stages that write a buffer through the
queue themselves are not in it. It is absent without the native renderer.

```sh
h2 agent render.stats | jq .uploads
```

`water` counts the water since the start: `found` (the loaded BSP's
`edge_materials`, `edge_parts`, `pool_shaders`, `oceans`), `drawn`
(`edge_views`, `ocean_stages`, `oceans` one per frame the ocean's pass
records, beside it the program that frame drew with: `oceans_mirror`
under Reflections Planar or Full, `oceans_retail`, `oceans_mirror_no_stage` for
Planar or Full on a pass with no mirror stage; `oceans_block_cold`) and `refused` (each draw not
made, by reason: retail's gates `ocean_still`, `ocean_not_drawn`,
`ocean_occluded`, `ocean_empty_block`, `ocean_no_shader`, and the gaps
`ocean_gap:<name>`, `ocean_load`, `edge_load:<cause>`, `edge_upload`). It is absent
before any water was counted
([native-water-fog.md](../../engine/native-render/world/native-water-fog.md#water-counts)).

`reflections` is the live reflections
([h1-live-reflections.md](../../engine/native-render/h1-live-reflections.md),
"Checks"): `probes`, one row per game view whose environment probe the
last display frame planned (empty where it planned none: Retail, a Halo 2
level below Full or outside a campaign), and `marked_draws`, the draws of
marked programs since the start by what their rows offered where the
march finds nothing. Absent before the first display frame and without
the native renderer. Code: `native_render::frame_graph::probe::stats`,
`frame_graph::reflections::marked_draws`, read by
`crates/extensions/game-render/src/render_probe.rs`.

| Field | Meaning |
|---|---|
| `probes[].view` | the game view, from 0 |
| `probes[].centre` | the world point the faces are drawn from: the camera, the eyes' midpoint in VR, or a close subject's head (`probe::subject`) |
| `probes[].faces_drawn` | faces drawn since the cube was made. World-material probes share one face per update. Other probes draw six for a new cube, cut or jump and then two per frame. |
| `probes[].whole` | every face has been drawn |
| `probes[].age_frames` | frames since the oldest face was drawn |
| `probes[].objects` | distinct object spheres admitted to the last face drawn. Only Full probes serving world materials alone include objects. |
| `probes[].stage_draws` | draws each stage recorded into the faces of the probe's last update, by stage name (`world`, `objects`, `sky place`, `coast`, ...); a stage the faces replayed that drew nothing reads 0 |
| `marked_draws.probe` | marked draws whose rows held a drawn probe |
| `marked_draws.mirror` | marked draws whose rows held lake mirrors and no probe |
| `marked_draws.cube` | marked draws that read the material's cube: no rows (Retail, a stage drawn before its view's rows) or rows with neither |

A Halo 1 level at Planar shows one probe per game view, `whole` true after
its first frame, and `marked_draws.probe` climbing while a reflective
object is in view; at Retail `probes` is empty and only `cube` climbs.
Diff two readings for a rate.

```sh
h2 agent render.stats | jq .reflections
```

`ui` is the layout the menus and the HUD are drawn with
([high-resolution.md](../../engine/native-render/post/high-resolution.md#the-games-640x480-assumptions)),
as the game's UI scopes last set it; absent before the first one drew. Its
fields:

| Field | Meaning |
|---|---|
| `output` | `[width, height]`, the window the UI is drawn at; the guest's 640x480 canvas before the first menu scope |
| `scale` | the menu fit's `[sx, sy]`, guest window units: guest `p` draws at `p * scale + offset` |
| `offset` | the fit's translation, guest window units |
| `anchor` | how the HUD's corner groups anchor: `pinned` to the window's edges at their physical scale, or `centered` on the safe area's edges |
| `atlas_scale` | the whole multiple of a glyph's own size the text atlas rasterises at (0 before the first text run) |
| `atlas_page` | the side of a glyph page in texels |

The fit is `render_bridge::ui_layout`'s one rule: the safe area is the
largest centred 4:3 box (`min(w/640, h/480)` display pixels per guest
pixel), and a live resize moves it on the next frame. A check resizes the
window (`host.window.resize`), reads `render.stats`'s `ui`, and expects
`scale` to hold the new window's uniform fit while `anchor` and
`atlas_scale` stay.

```sh
h2 agent render.stats | jq .ui
```

`display_rate` is present while a frame owner runs it: a window or GPU
serve with the render thread on and `frame-scene.sink` not off. Its fields, counted since the loop was installed:

| Field | Meaning |
|---|---|
| `rate_hz` | the rate `graphics.fps` asks for; 0 at 30 |
| `shown_hz` | the rate after the headroom cap |
| `capped` | display frames do not fit, so the rate is held below `rate_hz` |
| `swaps` | owned presents the loop saw |
| `blended` | display frames drawn with blended cameras, at a Swap or between |
| `swap_blends` | of `blended`, the ones shown in place of a Swap's scene |
| `between_newest` | frames between Swaps drawn as the newest scene (alpha 1, a cut or a gap) |
| `failed` | display frames that failed; the window kept the frame before |
| `resets` | pairs dropped by a Swap without the graph |
| `avg_cost_us` | mean render-thread cost of a display frame |
| `marks_moved` | views on display frames whose world marks were moved onto the camera the frame drew them with |
| `marks_held` | views on display frames whose world marks kept their image's camera (no drawn view at their viewport) |
| `head_moved` | game views the head-look present-rate motion has turned at presents, since the loop began ([vr-head-look.md](../game/vr-head-look.md)) |
| `objects_blended` / `objects_snapped` | objects on display frames drawn at the blended pose / snapped to the newer tick's (new, teleported, another model, too far in a tick) |
| `parts_blended` / `parts_snapped` | the same for parts' palette rows |
| `native_parts_blended` / `native_parts_snapped` | subset of those totals for native palettes, including first-person arms and held items |
| `native_parts_unmatched` | native snaps where the previous view had no matching owner, model, section, part and flags |
| `lights_blended` | lights drawn at the blended position |

At `--fps 60` and above with the frame owner on, `blended` rises with
play; at 30 it stays 0 and `swaps` still counts. The loop is in
`crates/engine/frame-scene/src/display.rs` and
`crates/engine/native-render/src/frame_graph/display_rate.rs`.

```sh
h2 agent render.stats | jq .display_rate.blended
```

`display_frame` gives the identity, lighting and backend counter deltas
when the worker's latest presentation used the native graph. An
original presentation clears it. The frame recorder can stay unarmed
for these counters. `render.scene` includes them when the map epoch,
frame and tick match its sealed scene.

`private_frame` reports the counts and identity of the most recent
completed private target draw. It is absent before the first capture and
after a renderer reset. `render.scene` includes the same field when its
sealed scene matches the private capture's map epoch, frame, tick and
summary hash.

The guest's light selections are in `render.scene.views`.

`H2_BOOT_GFX_BETWEEN=N` writes the first N display frames between
scenes as PNGs, with the guest frame before and after each
([switches.md](../../runtime/switches.md)).

### `render.sun.coverage`

`render.sun.coverage` (no params; read access) reads where the dynamic sun
shadow's two maps are, for drawing over the world. It is answered on the
connection when it arrives, not at a game boundary, and reads back nothing
from the GPU (`game-render` `render_agent.rs`, `render_sun_coverage.rs`;
`native_render::sun_world::coverage`). Reply:

```json
{"coverage": {
  "centre": [12.0, -4.0, 3.0], "half": 128.0, "texel": 0.25,
  "to_light": [0.0, 0.6, 0.8],
  "redraw": {"bands_done": 1, "bands": 4, "to_light": [0.0, 0.61, 0.79]},
  "moving_centre": [12.5, -4.0, 3.2], "moving_half": 24.0, "moving_texel": 0.094,
  "fade": [70.0, 100.0]
}}
```

Positions and sizes are world units and `to_light` is a unit vector towards
the casting light (sun or moon). `centre`, `half` (half-width), `texel`
(world size of one texel) and `to_light` describe the static map that is
read; `redraw` is the map being drawn behind it, a band a frame, and `null`
when the static map is whole. `moving_*` is the moving-caster map around
the camera. `fade` is the view depths at which the shadow starts to fade
and ends.

The values are those of the last frame that planned a sun shadow.
`{"coverage": null}` means there is none to report: before the first such
frame, or when it cast nothing. With no native renderer source the call
fails with `UNAVAILABLE`, and any param with `INVALID_PARAMS`.

### `render.cluster`

Lighting Dynamic's per-cluster records and their hand edits
(`native_render::cluster_light`), for the loaded map only (`game-render` `render_cluster.rs`; wire types
`agent-proto-render` `render_cluster.rs`).

| Method | Access | Params | Reply |
|---|---|---|---|
| `render.cluster.info` | read | `{}`, `{index}` or `{at: [x, y, z]}` | `{map, revision, count, clusters}` |
| `render.cluster.override` | act | `{action: "get", index, map?}` | `{map, revision, index, override}` |
| | | `{action: "set", map, revision, index, override}` | the same |
| | | `{action: "clear", map, revision, index}` | the same |
| `render.cluster.file` | act | `{action: "get", map?}` | `{revision, file}` |
| | | `{action: "apply", revision, file}` | the same |

A cluster is `{index, openness, upper, ground, bounce, lights, spare,
override}`. `lights` are those in the record and `spare` the other
candidates, each `{id, strength, why}` with `why` `strongest` or
`override`. `override` is `null` or `{hemi?, bounce?, lights?}`: `hemi` is
`[upper, lower]` colours in linear page units (finite, 0 and up), `bounce`
a scale from 0 to 4, `lights` up to 4 different candidate ids in order
(empty holds none). A file is `{"map": "lockout", "clusters": [[3,
{"bounce": 2.0}]]}`, the shape `cluster_light::OverrideFile` serializes to.

`set` replaces the cluster's whole override and needs at least one part;
`clear` is the only way to remove one cluster's. `apply` replaces every
override with the file's, so empty `clusters` clears all, and applies
nothing if any entry is bad. A written `upper`, `ground` or `bounce` shows
in `info` from the next rendered frame.

`revision` changes on publication and on override writes. A moving sun or
sky updates the rendered colours while leaving the override revision
alone. The next write can use the previous reply’s revision.

A write naming another map or an old revision fails with `MISMATCH`. A bad index, value
or light id fails with `INVALID_PARAMS`. With no map loaded, no renderer
source, no built set or a set of another map, the call fails with
`UNAVAILABLE`.

### `render.reflection_probe`

`render.reflection_probe {view?, out?}` reads game view `view`'s live
environment probe (default 0) at the end of the next frame that walks and
writes its six faces as a cross PNG: the middle row looks west, north,
east and south (world -x, +y, +x, -y), up (+z) above north and down below
it, each cell upright with world up at its top, the six empty cells
clear. Each pixel is the texel the GPU reads for that world direction
(the faces are drawn with z turned, `shaders::psh::ssr::probe_direction`),
so the cross is what a reflection reads. The PNG goes to `out`, else
`frames/probe-<pid>-<n>.png` in the agent cache. Reply: `{path, width,
height, face, format}`, `face` a face's edge in texels (128) and the image
four faces by three.

The call shares `render.target`'s reader
(`crates/engine/native-render/src/target_tap.rs`, `TapSource::Probe`;
the cross is `frame_graph::probe::cross`; the source is
`crates/extensions/game-render/src/render_target.rs`), so it waits for the
frame in wall time (30 s), replaces a `render.target` still waiting, and
fails after 5 s when no frame walks.

A view with no probe (including Retail) fails with the reason. At Planar
or Full a world material can request one. A generated ocean at Full also
requests a probe for its first coastal view. Types:
`RenderReflectionProbeParams`, `RenderReflectionProbeReply` in
`crates/extensions/agent-proto-render/src/render.rs`.

```sh
h2 agent render.reflection_probe '{"view": 0}'
# {"path":".../frames/probe-4242-1.png","width":512,"height":384,"face":128,"format":"Rgba8Unorm"}
```

### `render.capture_clip`

`render.capture_clip {"tick":9000,"ticks":180,"fps":120}` arms a clip on
the game thread. `tick` is 1 to 240 ticks ahead, `ticks` is 1 to 300, and
`fps` is 30, 60 or 120. The reply contains `id`, `path`, `frames` and
`written`. The GPU hooks write `frame-00000.png` onward under `path`, a
clip folder under the headless graphics output directory.

`render.capture_clip.status {"id":1}` returns the same fields for the
latest clip. When `written` equals `frames`, all PNG files are closed.
A lost guest tick or missing display slot fails the request.

Clip capture needs headless GPU rendering. The [graphics size switch](../../runtime/switches.md)
sets the clip's output dimensions. The writer takes one frame per tick,
so `fps` above 30 is refused: display frames between scenes are not
written to clip slots. PNG readback and encoding may slow capture.

The state is in `crates/extensions/game-render/src/render_agent/clip.rs`.

### `render.record`

`render.record` records a windowed game's presented picture to a video
while it plays, with a sidecar that maps each video frame to its game
tick. `render.capture_clip` refuses a windowed game, and a film cannot
replay agent writes, so this is how a lab run gets a video.

| Method | Access | Params | Result |
|---|---|---|---|
| `render.record.start` | read | `{fps?, width?, name?}`: `fps` 1 to 30 (15), `width` 320 to 1920 (960), `name` a folder name of `[a-z0-9-]{1,40}` (`rec-<id>`) | `{id, path, fps, width, height, encoder}` |
| `render.record.status` | read | none | `{recording, id, path, frames, dropped, seconds, encoder, error?}` |
| `render.record.stop` | read | none | the status fields, after the encoder is closed; `path` is the recording's folder |

One recording runs at a time: a second `start` is `BUSY`, and `stop` with
nothing recording is `UNAVAILABLE`. `start` is `UNAVAILABLE` when the
picture feed is not ready, as `render.picture.open` is. When nothing is
recording, `status` reports the newest finished recording.

The folder is `<cache directory>/frames/records/<name>/`, where the
cache directory is `agent_proto::cache_dir()`. A name that is already a
folder there is refused. It holds:

| File | Content |
|---|---|
| `video.mp4` | H.264 (`libx264`, `yuv420p`, `+faststart`) when `ffmpeg` is on `PATH`, at `/opt/homebrew/bin/ffmpeg` or at `/usr/local/bin/ffmpeg` (`encoder` is `ffmpeg`) |
| `frame-000000.jpg` onward | JPEGs of quality 80 when there is no `ffmpeg` (`encoder` is `jpeg`) |
| `frames.jsonl` | one line per written frame, `{"frame":N,"tick":T,"present":P,"time_ms":M}`; line N is video frame N, `tick` is `null` when the game has none, `time_ms` counts from the start |

The picture worker (the `agent-picture` thread) takes the newest presented
frame every `1/fps`, scales it to the recording's size and hands it to a
writer thread over a queue of four frames. A frame offered to a full queue
is dropped and counted in `dropped`, so a slow encoder never stalls the
game or the worker. The sidecar holds exactly the frames the encoder took.
The size is fixed at `start` from the window's size: the picture's aspect
kept, never scaled up, each side even. A window resized later is scaled to
that size.

A recording ends on `stop`, when the agent shuts down, or when the encoder
fails; the failure shows as `error` in `status` with `recording` false.
`stop` waits for the encoder to finish, so a long video holds the call for
as long as `ffmpeg` takes to close the file.

Under `h2 lab`, the result's `path` is under the cache directory's
`frames/`, which the host relays into the run's `shots/` (see
[Lab runs](../../apps/cli/lab-runs.md)). The code is
`crates/extensions/agent/src/picture/record.rs`.

### Picture feed: `render.picture`

A client shows the game's presented frames live: Studio's Game panel
([game-view.md](../../apps/studio/game-view.md)) and `h2 agent picture`. Frames
come from the same handoff `host.screenshot` reads (the window's newest
published frame), not a sealed scene; for a still at a tick use
`render.capture`. The handoff holds the display frames too: the guest's
own presents and, above 30 fps, the frames the render thread draws
between them (`FrameStats::made`), so a picture runs at the display rate
(`graphics.fps`, 120 at most), not the guest's scene rate. With a live
camera (`render.view.live`) the render thread draws the newest scene at
every display slot even while the simulation is unmounted
([frame-scene.md](../../engine/frame-scene/frame-scene.md), section 7,
"The live camera"), so an editor game's picture follows the camera at
that rate at rest and in play.

`render.picture.status` carries
`handoff`: `{published, made, shown, dropped}`, the handoff's counters
(`app::FrameStats`). `published` is every frame the game gave the
source, `made` the display frames among them. A picture runs at most at
the rate `published` rises; compare it with the picture's own `frames`
to tell frames never published (the render thread, or the GPU behind it)
from frames the picture did not take (the worker, the copy, the client).

`timing` sums where the readbacks' time has gone since the game started,
in milliseconds over `readbacks`: `grab_ms` is the whole readback, and
inside it `submit_ms` (the copy's `queue.submit`), `wait_ms` (until the
GPU maps the buffer) and `copy_ms` (out of the mapping,
`gfx::readback::ReadTiming`); `scale_ms` is the CPU scale of `scales`
frames after it. The difference of two statuses names the stage that
holds a slow picture or recording.

| Method | Access | Params | Result |
|---|---|---|---|
| `render.picture.open` | read | `{width?, fps?, transport?}` | `{id, transport, path?, size, format, fps, at}`; then a `picture` event per frame (ring, surface) or binary frames (stream) |
| `render.picture.close` | read | `{id}` | `{closed}`: whether the picture was open |
| `render.picture.status` | read | none | `{pictures: [{id, transport, frames, written, dropped}], readbacks, surface_copies, handoff, timing, error}` |

`transport` is `ring` (the default), `stream` or `surface`. `width` is
the widest frame wanted, 16 to 2560; a frame keeps its aspect, fits a
`width` x `width` box and is never scaled up. `fps` is 1 to 60. A ring
defaults to 1280 wide at 60, a stream to 640 wide at 15. `size` is the
largest frame, `[width, width]`; each frame's own size is in its slot and
its event. A surface takes no `width` (`INVALID_PARAMS`): its frames are
the game's own size, and `size` is `[0, 0]`; its `fps` is 1 to 240,
default 240 (every presented frame). A game with no frame source (no
window: `h2 serve`, the Xbox app) answers `UNAVAILABLE`.

| Transport | Where | Per frame | Used by |
|---|---|---|---|
| `surface` | same Mac, Metal with unified memory | one GPU copy into a shared surface; no readback, no CPU copy | Studio's World and Game panel, first |
| `ring` | same machine | a GPU readback, a CPU scale and a copy into the mapped file; the reader copies and uploads | Studio when the surface is refused; `h2 agent picture` |
| `stream` | over `tcp://` | a readback, a scale and a JPEG | `h2 agent picture` on a remote game |

The local surface and ring transports carry an optional camera alongside
each frame. The slot protects the eye, forward and up vectors, vertical
field of view in radians and near and far distances with the pixels.

The renderer records a single view at present time. Split views and
older producers have no camera. The JPEG stream omits this metadata.

The ring header stores the aligned offset of the camera array at byte
208. The surface block places it at byte 320. Each slot uses 48 bytes.
A zero ring offset or an older 320-byte surface block means no camera.

**Surface.** For a client on the same Mac or Windows machine. The game copies each
presented frame on the GPU into one of three RGBA8 IOSurfaces, or named
Direct3D 12 textures, and
answers with `path`, a 464-byte block under the cache directory's
`pictures/` (mode 0600, `.surf`), that the two sides agree through
(`agent_proto::picture_surface::SurfaceBlock`):

| Field | Written by | What |
|---|---|---|
| the pair | game | the three surfaces' ids, their size and a generation, under a sequence word; a new pair (generation + 1) when the frame's size changes |
| a slot per surface | game | its sequence (odd while written), frame number, generation, tick, present, time, size |
| newest | game | the newest frame and its slot in one word |
| holds | client | a count per slot: the client holds the slot it shows until its GPU has finished sampling it |
| acknowledgement, closed | client, game | as the ring's |

The game claims a slot the client does not hold, one not holding the
newest frame first (the unread newest is overwritten only when no other
slot is free), marks it odd, then reads its hold; the client adds its hold, then reads
the slot's sequence. One sees the other: the game never writes a slot
the client holds, the client never takes a slot being written, and with
all three slots held the frame is skipped. A frame is published only after
the GPU copy has completed, so a held, even slot is a whole frame.
The surfaces are global IOSurfaces opened by id
(`gfx::surface::SharedSurface::lookup`): Apple has deprecated global
surfaces in favour of a Mach port, which needs a channel the two
processes do not have. On Windows an id names the shared handle
`Local\h2recomp-picture-<id>` (`crates/platform/gfx/src/surface_d3d12.rs`),
which only the same user's session and the same GPU open. A game whose device cannot wrap them (neither
Metal with unified memory nor Direct3D 12) or with no frame source answers `UNAVAILABLE`, and
the client opens a ring. The game's side is the frame source's
`SurfaceWriter` (`crates/apps/app/src/picture.rs`, `SurfacePair`), the
client's is Studio's `play::picture`. Events are the ring's.

**Ring.** For a client on the same machine. `path` is a file under the
cache directory's `pictures/`, mode 0600, named for the process and the
picture. It holds a 256-byte header (the newest frame number, the
reader's acknowledgement, a closed flag, each slot's sequence number,
frame number, tick, present, time and size) and three RGBA8 slots
(`agent_proto::picture::Ring` has the layout, the writer and the reader).
Frame `n` goes into slot `n % 3`, written while its sequence number is
odd. A reader copies the newest slot and keeps the copy only if the
sequence was even and unchanged across it (`Ring::read_newest`), then
writes the frame number back as its acknowledgement. The opening
connection gets, after the reply, one event per frame:

```json
{"jsonrpc":"2.0","method":"event","params":{"kind":"picture","id":1,"frame":42,
 "tick":48211,"present":96400,"time_ms":700.4,"width":1280,"height":720}}
```

Events go only to that connection, whatever it subscribed to, and are
dropped (not queued) when its queue is full. The frame is in the ring
either way.

**Stream.** For a game reached over `tcp://`, which cannot share memory.
Open it on a connection of its own: after the reply line the connection
switches to length-prefixed binary frames, as `live.subscribe`'s does,
and takes no more requests; close it from another connection or by
disconnecting. A connection that holds control, has subscribed to
events or has requests in flight is refused with `BUSY`, and an
in-process connection with `UNAVAILABLE`. Each frame is a little-endian
u32 payload length (at most 16 MiB), then a u32 header length, the
`picture` event's fields as JSON, and a JPEG (quality 75, no alpha)
(`agent_proto::picture::read_stream_frame`). At most three frames wait
for the socket; a frame that finds the queue full is not read back.

**Recording with game sound.** In a private local game with logical audio
time (`H2_AUDIO_CLOCK=logical`, `H2_MIX_THREAD=0`), run
`scripts/agent-hook record "$H2_AGENT" reel.mp4 --ticks 300`.
The recorder steps once per picture, streams RGBA to FFmpeg and reads
the mixer every 12 ticks. It multiplexes [stereo PCM](agent-api-input.md#audiopcm)
from the same ticks. A missing tick holds the preceding picture. The report
counts those holds separately.

Playback is 30 fps regardless of capture
speed. macOS uses VideoToolbox by default. Use `--encoder x264` for CPU
encoding. Voice chat can be audible in the mix.

**Cost and the idle skip.** A worker thread (`agent-picture`), running
while any picture is open, reads the newest presented frame back once per
due frame of the fastest picture, scales it on the CPU by averaging, and
writes it to every ring and stream that is due; a surface picture is not
read back, the worker has its writer copy the frame on the GPU and waits
for that copy. A ring or surface whose newest frame stays
unacknowledged for a second (`IDLE_AFTER`) and a stream whose queue is
full are skipped; with nothing due, nothing is read back. The work runs
on the worker, not the game thread, on the GPU queue the game presents
on. Its cost at 60 Hz is not measured.

**Lifetime.** `render.picture.close`, the opening connection closing or
being dropped, and the game exiting each close the picture: a ring's
closed flag is set and its file removed (a surface's block likewise), a
stream's connection ends.

```sh
h2 agent picture                           # a window showing the game, from a ring
h2 agent picture --width 640 --fps 30      # smaller, slower
h2 agent --socket tcp://10.0.3.29:4720 picture   # a remote game: the stream
h2 agent picture --frames 60               # no window: sizes, rate and ticks of 60 frames
```

The methods are answered on the executor (`crates/extensions/agent/src/exec/picture.rs`);
the pictures, the worker, the scaling and the JPEG are in
`crates/extensions/agent/src/picture.rs`; the wire types, the ring
and the stream codec in `crates/extensions/agent-proto/src/picture.rs`,
and the surface block in `crates/extensions/agent-proto/src/picture_surface.rs`.
The window shell and a headless app host attach the frame source at
`agent_proto::picture::hub` (`crates/apps/app/src/picture.rs`). The client
is `crates/apps/cmd-dev/src/agent_picture.rs`.

### `render.marks`

`render.marks` (no params) reads where the window drew the world marks
([Drawing world-space lines over the frame](agent-api-edit.md#drawing-world-space-lines-over-the-frame))
on its last 32 presents. The first call arms the window's probe and
returns `armed: false` with no presents. Unarmed, the window pays one
atomic load a present. Each later call returns `armed: true` and
`presents`, oldest first. Each present has:

- `seq`, counting the window's draws since the probe was armed;
- `age_ms`, how long ago the window drew it;
- `frame`: `guest` (a genuine image), `synthetic` (an in-between frame
  at 60 or 120 fps), `no_world_view`, `raw` or `loading`;
- `fraction`: a synthetic frame's blend fraction, 0 the frame before and
  1 the newest; null otherwise or without marks;
- `shifted`: the synthetic frame drew some view with another camera than
  its marks' image, and the marks were moved onto it
  ([high-framerate.md](../game/high-framerate.md), "World marks on made frames");
- `anchors`: the first 16 mark groups' anchors in window pixels through
  the first view's camera, null where off screen or behind it; empty
  without marks.

A headless host has no window and returns no presents. To check that
marks stay on the world at 60 fps, turn at a steady rate with a mark in
view and read twice: an anchor's `x` steps by a similar amount on every
present, genuine and synthetic alike
(`crates/platform/gfx/src/world_lines/probe.rs`,
`crates/apps/app/src/shell.rs`, `crates/extensions/game-core/src/world_lines.rs`).

```sh
h2 agent render.marks
h2 agent render.marks | jq '.presents[] | [.frame, .fraction, .shifted, .anchors[0]]'
```

### `render.markers`

`render.markers` reads the Forge game type markers the window's last
capture drew ([gametype-markers.md](../../formats/game-markers/gametype-markers.md), "The
game"). Params are `{}`, `{"kind": "spawn"}`, `{"form": "edit"}` or
both: `kind` is a kind name of
`game_markers::Kind::name` (`spawn`, `flag_stand`, `hill`, `ff_drop`, ...) or `wall`,
and `form` is `edit` or `play`. A name that is not one is refused with
`invalid params` and the list of names, and so is any other field. The
answer is

```json
{"shown": 2, "hidden_by_budget": 0,
 "markers": [{"thing": "starting_locations:0", "kind": "spawn", "team": 0,
              "anchor": [1.0, 2.0, 0.85], "lines": 38, "faded": false,
              "form": "edit", "icon": "respawn", "plate_scale": 1.0}]}
```

A row is `agent_proto::MarkerRow`.

- The walls a running rules script shows in play (`show_area`) are rows
  too: `kind` is `wall`, `thing` is `zone:<hex of the zone object>` and
  `team` the colour of its wall; they count in `shown`, are not held to
  the 256 and draw with no Forge session.
- A marker a running rules script shows in play (`show_marker`) is a row
  of its own kind with `form` `play`, `thing` its flag's
  `<block>:<index>` and `team` the colour the script gave it. It draws
  with no Forge session.
- `shown` counts the markers the capture drew and `hidden_by_budget` the
  ones in range that the 256 a view left out, the nearest first. A marker
  past its distance fade is in neither. The counts cover every kind; `kind`
  filters only `markers`, which lists the nearest first.
- `thing` names what the marker stands for: `<block>:<index>` for an entry
  of the map, `added:<op>` for one the document added, `problem:<label>`
  for a ground label the last build could not honour.
- `team` is 0 to 7, or null. `anchor` is where the label sits, in world
  units; `render.marks` gives window pixels for the groups the window
  visited. `lines` is the marker's line count, its dimmed edit-only
  parts' included. `faded` is a marker of another game type, drawn at a
  quarter.
- `form` is the form it drew ([gametype-marker-forms.md](../../formats/game-markers/gametype-marker-forms.md),
  "When a form shows"): `edit` for every Forge marker with the monitor
  on, its play form's parts at full strength and the rest at 0.6 of it;
  a wall is `play`. `icon` is the icon on its plate
  (`game_markers::Icon::name`), null for a wall and a volume.
  `plate_scale` is how much its plate, turned to the eye, was scaled
  with the eye's distance: 1 out to 8 world units, then the distance
  over 8; null when no plate drew. `kind` and `form` filter only
  `markers`.
- In a match (no Forge session, or the monitor off) every netgame flag the
  map's document shows is a row in its play form: `form` `play`, `thing`
  `netgame_flags:<index>` and the flag's marker kind (a capture plate is a
  `flag_return` row). A retail map has none.
- With no Forge session (or the monitor off), no flag shown, no wall shown
  and no present since, `shown` is 0 and `markers` is empty. A headless host has no window and draws none.

The method is the host's (`crates/extensions/game-core/src/markers_world.rs`,
`add_method`; the name is `agent_proto::method::RENDER_MARKERS`).

```sh
h2 agent render.markers
h2 agent render.markers '{"kind":"hill"}'
```

### `render.clouds`

`render.clouds` reads the map's volumetric cloud layer
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud
tag"): the layer in force, the `clds` and `wrld` tags it came from, each
link to a converted level's own layer, the live edits taken, and the renderer's side: the sky
cube's numbers and the sun the clouds are lit by. It takes no params.

```json
{"map": "bloodgulch", "generation": 4,
 "in_force": {"format": 1, "coverage": 0.05, "altitude": 276.2, "...": "..."},
 "yaml": "format: 1\ncoverage: 0.05\n...",
 "overrides": {"coverage": 0.3},
 "source": "level",
 "path": "/data/tags/halo1/levels/bloodgulch/clouds.yaml",
 "problems": [],
 "level": {"data_root": "/data", "built_for": "halo1",
           "file": "/data/tags/halo1/levels/bloodgulch/clouds.yaml",
           "file_exists": true, "world_file": "/data/tags/halo1/levels/bloodgulch/world.yaml", "world_file_exists": true, "missing": null},
 "tag": null, "painted_listed": [], "live_edits": 0,
 "world": {"source": "level", "tag": null, "in_force": {"kind": "ring", "...": "..."}},
 "sky": {"cube": {"held": true, "peak": 0.41, "mean": 0.22,
                  "ambient": [0.04, 0.04, 0.09], "bounce": [0.05, 0.05, 0.08],
                  "lobe": {"to_sun": [0.26, -0.96, 0.1], "azimuth_deg": 285.0,
                           "elevation_deg": 5.7, "luma": 0.41, "hue": [1.2, 0.95, 1.1]}},
         "sun": {"source": "item", "to_sun": [0.25, -0.94, 0.21],
                 "azimuth_deg": 285.0, "elevation_deg": 12.0},
         "noted": null}}
```

| Field | Is |
|---|---|
| `in_force` | `sky_clouds::get`, what the frame graph draws when Graphics > Clouds is On: the loaded layer with the session's overrides over it; `null`: no clouds |
| `yaml` | `in_force` as a `SkyClouds` YAML document (the tag's `painted_clouds` are not in it) |
| `tag` | the `clds` tag in force, its datum as hex; `null` with none |
| `painted_listed` | the datums (hex) of the `shad` tags the `clds` tag's `painted_clouds` lists, the painted layers it crossfades with ([clouds.md](../../engine/native-render/post/clouds.md#the-painted-clouds)) |
| `world` | the world in force: `source` (`tag`, `level`: a converted store level's `world.yaml`, or `none`: the default planet), `tag` (the `wrld` tag's datum, hex, else `null`) and `in_force` (`sky_light::world::SkyWorld`, `null` with none) |
| `live_edits` | the live edits of either tag put in force since the map's load |
| `painted.hidden` | whether the sky left its listed painted layers out in the last frame it drew, for the volume (`sky_clouds::gave_way`) |
| `painted.crossfading` | whether it kept them low in the sky instead (the tag's `keep_painted`, `sky_clouds::fading`), when `painted.drawn_volumetric` (the last frame drew the clouds) and `painted.crossfade` (the `clouds.crossfade` toggle, [agent-api-edit.md](agent-api-edit.md#cloud-toggles)) |
| `painted.band_deg` | the blend band in degrees of elevation, `[low, high]`: the painted layer alone below, the volume alone above |
| `sky_light` | the map's sky light and atmosphere item ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "The `sky-light` item"): `map`, `generation`, `in_force` (`native_render::atmosphere::in_force`: the loaded item with the session's dials over it, never `null`: the defaults when no item takes the map), `yaml`, `overrides` (the `sky.*`, `atmo.*` and `fog.aerial` params set this session, by `render.param` name), `source` (`package` or `none`), `path`, `problems` and `package`. Studio's Save to map reads it |
| `material_look` | the map's material looks ([material-look.md](../../engine/native-render/material-look.md)): `installed`, `map`, `files`, `taken` (each shader a look took, with `specular`, `gloss`, `reflection`, `glow`) and `problems` |
| `overrides` | the `clouds.*` fields `render.param` set over the loaded layer, by field name ([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live") |
| `source` | `tag` (the map's `clds` tag), `level` (the store level's `clouds.yaml`) or `none` |
| `path` | the level file the layer was read from; `null` for a tag |
| `problems` | what did not read: a tag's value out of range (at the load or a live edit), a second tag of a group, the level's file |
| `level.built_for` | the sandbox the map's image was built for; `null` for a disc map |
| `level.missing` | the first missing link to the level's file: no data root, not a store level's image, no level of the name; `null` when there is a file |
| `level.world_file` | the store level's `world.yaml` path, and `level.world_file_exists` whether it is there; `null` with no level |
| `sky.cube` | the clouds' sky cube's numbers as last read back ([clouds.md](../../engine/native-render/post/clouds.md), "The sky cube"); `null` until a cube is drawn and its numbers mapped, a few frames after the first cloud frame. `held`: the cube holds a sky; `peak`, `mean`: lumas, display values; `ambient`, `bounce`: the upper hemisphere's and the horizon ring's light, linear |
| `sky.cube.lobe` | the painted sky's brightest patch: `to_sun`, its heading (`azimuth_deg`, from +x towards +y, as an item's `sun_azimuth_deg`) and `elevation_deg`, its `luma` and `hue` (its light at luma 1). The clouds do not use it; it is there to aim an item's sun at the painted glow |
| `sky.sun` | the sun the last cloud frame was lit by: `source` `sky` (the one a Halo 3 level's sky names), `dynamic` (the Dynamic lighting's) or `item` (the layer's own `sun_azimuth_deg`, `sun_elevation_deg`), `to_sun` and its heading and elevation; `null` before a cloud frame |
| `sky.noted` | the frame's noted sun (the sky tag's through the live override), as `sky.sun`'s direction; it lights the clouds under Dynamic only; `null` when the world has no sun bake |

Before any map load, `map` and `level` are `null`. A layer is put in force
once per map load, at its first BSP (`game_render::sky_tags::ensure`, called
from `native_world_glue`'s `load_bsp`), and again at each live edit of the
`clds` or `wrld` tag (`game_core::sky_tag_store::written`). The method is the game's
(`crates/extensions/game-render/src/sky_tags.rs`, `state` and
`sky_json` over `native_render::clouds::sky_report`; the name is
`agent_proto::method::RENDER_CLOUDS`). `sky` is `null` in a build without
the GPU renderer.

```sh
h2 agent render.clouds
```

### `render.particles.refusals`

`render.particles.refusals` says why the native particle path left draws to
D3D. Every geometry refusal has a named check, which the present's refusal
log also carries (`Particle/Geometry/primitive=428`). The answer keeps, per
check, a count and the shape of the first draw that failed it. It takes no
params; any field is refused with `invalid params`.

```json
{"refused": 428,
 "samples": {"primitive": {
   "label": "Geometry/primitive", "producer": "Particle", "count": 428,
   "shape": {"entry": "D3DDevice_DrawVertices", "primitive": "TriangleList",
             "vertex_count": 6, "indexed": false, "pretransformed": false,
             "layouts": 1, "streams": 1, "layout_strides": [8],
             "stream_strides": [8], "stream_bytes": [48],
             "attribute_count": 1,
             "attributes": [{"stream": 0, "register": 0, "data_type": "Short4", "offset": 0}],
             "provided_inputs": 1}}}}
```

- The checks, in the order they run: `indexed`, `pretransformed`,
  `layouts` (not one stream layout), `streams` (not one stream),
  `stride` (stream index, layout against stream, or the producer's
  stride), `attributes` (not exactly one for a particle),
  `attribute_slot` (offset or register), `primitive`, `vertex_count`,
  `data_len`, `data_type`, `inputs` (the shader's provided registers),
  `corner_differs` (the stream
  differs from the published corner values), `unpublished`,
  `data_differs` (a dynamic call's bytes), `indices`, and the ribbon
  bytes' `raw_bytes`, `raw_attributes` and `raw_vertex_count`.
- `count` totals the run, not one present; the per-window counters are in
  the log. `producer` is the producer of the first draw (`Particle`,
  `Dynamic`, `Immediate`).
- A draw the captured-particle fallback takes is not a refusal and is not
  counted. Refusals of other kinds (target, state, shader) are only in the
  log.

The method is the host's (`crates/extensions/game-render/src/native_particles_admission.rs`,
`add_refusals_method`; the name is `agent_proto::method::RENDER_PARTICLES_REFUSALS`).

```sh
h2 agent render.particles.refusals
```

### `render.coop_look`

A read-only host method registered with the Live co-op prediction
feature (`crates/extensions/game-core/src/coop_look.rs`). With no parameters it returns
the most recent 256 rendered local views, oldest first; `{"after":123}`
returns samples newer than that cursor. `latest` is the most recent
sample number, initially zero; a gap in sample numbers means the reader
fell behind. One frame can contain several local users. The render hook
posts each draw and the game thread logs it at its next co-op hook, so a
sample shows up a tick after its frame.

```sh
h2 agent --socket ~/Library/Caches/h2recomp/coop-bravo.sock render.coop_look
```

Each entry in `frames` has a monotonic `sample`, the guest render `frame`,
the local `user` (0 to 3), and a `status` such as `active`, `waiting`
(awaiting a baseline), `host`, `setting off`, `cinematic`, `dead`,
`director`, `vehicle`, or `no local control`. These are guest draws;
additional display-rate replays reuse the guest frame.

| Field | Meaning |
|---|---|
| `sent` | Latest outgoing retail look, also recorded with the setting off for A/B timing |
| `confirmed` | Local player's yaw and pitch from the last applied update carrying that player's action |
| `predicted` | Current absolute target from the still-pending sends, or confirmed aim once they have drained |
| `camera`, `drawn` | First render camera before and after the adjustment; all aims are `{yaw,pitch}` in radians, or null when unavailable |
| `correction_rad` | Largest reconciliation error for this draw in radians (Euclidean length of shortest yaw difference and pitch difference); a pending turn's lead is measured by comparing predicted and confirmed |
| `update`, `last_send`, `matched_send`, `matched_update` | Last applied update, last sent sequence, and the sequence/update pair most recently matched by quantized aim; null before the event |
| `pending`, `dropped` | Unmatched sends, and the number superseded or expired since this continuous camera began; identical quantized actions have indistinguishable echoes |

### FrameScene checks: compare, capture, scene, parity, hashes

In [agent-api-render-checks.md](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes).

## `render.scene` visibility fields per view

| Field | Meaning |
|---|---|
| `visibility_start` | the cluster the view's portal flood started from; null when the eye is outside every BSP leaf, or the guest supplied the lists |
| `eye_outside` | the eye is outside every BSP leaf: the view gathers every cluster and skips the flood (the world draw culls parts by frustum), so the result does not depend on earlier frames ([native-visibility.md](../../engine/native-render/world/native-visibility.md), "The outside mode") |
| `visibility_clusters_list` | the gathered cluster indices (absent when the guest supplied the lists) |
| `structure_cluster_total` | the BSP's cluster count, to see which clusters the gather left out |
