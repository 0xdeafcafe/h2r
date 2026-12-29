# Background work

Status: Built.
Code: `crates/runtime/background/src/lib.rs` (`background::spawn`, `spawn_load`, `Job`, `serve`, `every`, `Flow`, `recv`, `run_queued`, `spawn_scoped`, `lower_current`, `raise_current`, `load_current`, `raise_to_load`, `load_process`, `workers`), `crates/apps/web-runtime/src/machine.rs` (`WebMachine::step`). Tests: the crate's own (`cargo test -p background`).
Switch: `H2_BACKGROUND_THREADS` (unset: a quarter of the cores), listed in [switches.md](../switches.md).

Work in the game process that nothing on the frame waits for runs on
threads below the game's own priority, and a job that splits across
threads takes a few cores, not all of them. The guest, render, audio and
input threads then get the cores first, and a map load never waits for
CPU behind a background build. The rule: every thread a background job
starts lowers itself.

## How it works

- `background::spawn(name, f)` starts a named thread that calls
  `lower_current` before `f`, and gives a `background::Job` (`join`,
  `is_finished`). `spawn_scoped` does the same inside a
  `std::thread::scope`.
- `background::spawn_load(name, f)` runs one-shot jobs that gate the
  first frame. World, post, light models, object reads, uploads and their
  shader workers use user-initiated QoS on Apple and inherit the native
  thread priority elsewhere. The guest and renderer retain interactive
  QoS. Live edits, pipeline archive work and retirement stay at utility
  priority. In the browser both spawn functions use the same queue.
- In the browser (wasm32) there is one thread. `spawn` queues `f`, and
  the web runtime runs the queue at the start of each step
  (`background::run_queued` in `WebMachine::step`), between frames as a
  thread would have run it meanwhile; a job a job queues runs in the same
  pass. `Job::join` on a job not yet run runs it then. A job that loops
  waiting for more work would hold the page in that pass for good, so a
  service is a `background::serve(name, receiver, handle)`: natively a
  spawned thread that sleeps in `recv`, in the browser a handler the same
  pass gives each batch of messages that has arrived. `handle` takes the
  batch and answers `Flow::Continue` or `Flow::Stop`; the service ends
  then or when its senders are gone. A browser service's senders never
  block on it (`try_send`, an unbounded channel, `try_recv` replies).
- Work that polls (a retry, a refresh, a watcher) is a
  `background::every(name, period, f)`: `f` is called at once and then
  every `period` until it answers `Flow::Stop`. Natively a spawned thread
  sleeps `period` between calls. In the browser no thread can sleep (std's
  `thread::sleep` panics there), so `run_queued` calls `f` at the first
  step and then at the first step at least `period` after its last call,
  by the host's clock (`timeline::host_clock`). `f` takes what is there and
  returns; a call is not a message handled, so `recv` keeps no `every`
  job turning.
- A job that must wait for a service's answer calls
  `background::recv(&receiver)`: natively `recv`, in the browser it gives
  the services their messages until the answer comes, and errs when none
  had any and none came. A service's handler may wait so too (the
  first-person and object loads wait on the map retire worker's fence):
  each service leaves its place only while its own handler runs, so the
  wait runs every other service and skips only those already running
  further up the stack. It runs no queued job, since its caller may hold
  a lock a job takes (a map-load lane). `render_bridge::map_load::finish`,
  which holds none, runs the whole queue between its polls.
- `background::on_slow` reports each browser job, service batch and
  `every` call that took at least `background::SLOW` (4 ms), after it
  returns: the web runtime logs them (`runtime: background: <name> took
  <ms> ms`). Quicker ones cost no log line; a step runs a few dozen.
  `background::running()` names the job or service running now (the
  innermost, when one runs another), and the web runtime's panic hook
  prints it (`panic in background job <name>: ...`).
- The browser's service pass walks the service list by index rather than
  copying it: while a pass runs, places are only appended, and the
  services that ended are dropped when the outermost pass returns.
- A guest thread that waits on background work without ending its slice
  (a spin inside an async hook body, whose atomic continuation holds off
  preemption; after `preempt::HOLD_GRACE` more budgets of accesses it
  leaves its loops at every header) would wait for good in the browser: the queue runs only
  between steps. The machine there hands the page its thread back when
  such a slice spends its transfers, and resumes the thread first at the
  next step, after `run_queued` (`kernel::Machine::transfer_yields`,
  [web-runtime.md](../../apps/web-runtime/web-runtime.md), "Rules and limits").
- `lower_current` lowers the calling thread: `QOS_CLASS_UTILITY` through
  `pthread_set_qos_class_self_np` on Apple systems (the class macOS's own
  indexing uses), nice `background::NICE` (10) through `setpriority` on
  Linux, where a nice value is the thread's own. Elsewhere it does
  nothing. A failure is ignored and the thread runs at the default.
- `raise_current` raises the calling thread to `QOS_CLASS_USER_INTERACTIVE`
  on Apple systems (nothing elsewhere), so a loaded machine keeps the
  thread on a performance core. The guest (simulation) thread
  (`app::worker::GuestWorker::spawn`) and the render thread
  (`native_render::frame_owner::FrameOwner::spawn`) call it first thing.
- `load_current` sets the calling thread to a load's class
  (`QOS_CLASS_USER_INITIATED`, as `spawn_load`'s threads run). `raise_to_load`
  raises another thread to it (`pthread_override_qos_class_start_np`) until
  its guard drops: a background worker whose job in hand the player now
  waits for (the level backend's, `vfs::level_map::as_urgent`). Apple
  systems only; elsewhere both do nothing.
- A QoS class set on one thread does not reliably carry to the threads it
  spawns, so each worker lowers itself. The nav build uses
  `bots::nav::ordered_build_chunks` for collision and tactical probes.
  The visibility build uses `bots::vis::fill` for row batches.
- `background::workers()` is how many threads one background job may
  split across: `H2_BACKGROUND_THREADS` when it is a positive number (at
  most the cores), else a quarter of the cores, at least one
  (`workers_from`).
- A process with no game in it calls `background::load_process()` first
  thing: Studio's level renderer, where everything is waited for
  ([level-view.md](../../apps/studio/level-view.md)). There `lower_current`
  is `load_current`, and `workers()` without the switch is all the cores but
  two, at most eight (`load_workers`).

## What runs on it

| Thread | Code | Work |
|---|---|---|
| `bots-nav` and its build workers | `crates/extensions/game-core/src/bots_nav_auto.rs`, `bots::vis::Threads::background` | nav meshes and visibility grids requested for boot, lobby selection or play ([bots.md](../../live/bots/bots.md) section 10) |
| `bots-live-nav` | `crates/live/bots/src/live_nav.rs` (`start`) | an `every` job that rebuilds the nav mesh of live ground when the published collision changes |
| `bots-walls` | `crates/live/bots/src/autonav.rs` (`collision_edited`) | a load job that rebuilds the bots' walls after a live collision edit |
| `bots-map-data` | `crates/extensions/game-core/src/bot_glue.rs` (`load_map_data`) | a service that releases retired meshes and reads manually built or sim maps, the newest request of each batch |
| `native-map retire` | `crates/extensions/game-core/src/native_map.rs` | a service releasing world and object resources, including first-person models, after their last queued pass finishes; a map load's fence (`begin_load`) waits on it with `background::recv` |
| `native-world load` | `crates/extensions/game-render/src/native_world_glue.rs` | retiring BSP resources, reading and uploading world, lights, fog, water, scene layers and decorator looks; a failed load sends its reason down the stage channel, so the frame that finds no world stops with it ([web-runtime.md](../../apps/web-runtime/web-runtime.md)) |
| `native-objects load`, `native-first-person load`, `native-lights models` | `crates/extensions/game-render/src/native_objects_glue.rs`, `native_first_person_load.rs`, `native_lights_glue/models.rs` | model geometry and materials for object, arm and light draws |
| `native light materials` | `crates/extensions/game-render/src/native_lights_glue/materials.rs` | translating runtime light shaders, uploading their images and evicting cached materials |
| `native-decorators load` | `crates/extensions/game-render/src/native_decorators_glue.rs` | translating and uploading resident decorator materials |
| `gi-bake`, `gi-sun-bounce` and their parts | `crates/engine/native-render/src/level_world/gi_volume.rs` | a level's bounced light, once when Dynamic first draws it and again as the sun moves ([dynamic-cluster-light.md](../../engine/native-render/lighting/dynamic-cluster-light.md)) |
| `native pipeline N`, `native pipeline archive` | `crates/engine/native-render/src/pipelines.rs` | compile native shader variants and persist observed descriptors. The workers sleep on their queues between requests. The browser has neither: its pipelines build inline, and it keeps no archive |
| `raw-store-N` | `crates/runtime/vfs/src/raw_store.rs` (`keep_all`) | writing the raw files of a level's image, beside the thread that builds it |
| `pad-speaker-index` | `crates/extensions/game-core/src/pad_speaker.rs` | the controller speaker's sound index |
| `film-map-hash` | `crates/extensions/game-theater/src/theater/metadata.rs` | the film's map digest |
| `film-upload` | `crates/extensions/game-theater/src/theater.rs` | a host film's upload |
| `h2-mods` | `crates/extensions/game-core/src/mods_screen.rs` | the mod list reader ([maps.md](../../formats/content/maps.md)) |
| `cloud-saves` | `crates/live/cloud-saves/src/engine.rs` (`Worker::spawn`) | pushing changed saves |
| `forge-relay` | `crates/extensions/game-forge/src/forge_glue/link.rs` (`start_relay`) | connecting the Live session's co-op relay for the Forge lanes: a job that waits for each answer natively, an `every` job of one try each 500 ms in the browser |
| `h2-coop-ping`, `h2-coop-watch`, `h2-game-variants-live` (browser) | `crates/extensions/game-core/src/coop_live.rs` (`start_watchers`), `game_variants/mod.rs` (`start_refresh`) | `every` jobs in the browser only; natively these are threads of their own at the default priority |
| `h2-live-setup` (browser) | `crates/live/live-hle/src/account_setup.rs` (`Job::spawn`) | a sign-in screen's account call; natively a thread of its own |

## Rules and limits

A thread stays at the default priority when the frame or the guest can
wait on it, or when it holds a lock the game thread takes for longer than
a moment (a lowered holder would stall the game):

- `vfs-write-behind` (`crates/runtime/vfs/src/write_behind.rs`): the game
  thread waits for a path's queued writes and for room in the queue.
- `vfs-metadata` (`crates/runtime/vfs/src/host.rs`): idle, and it takes
  the lock the game's writes take.
- `fallback-analysis` (`crates/runtime/recomp/src/fallback.rs`): the
  runner waits for it on an unresolved entry. A light host invokes
  analysis on demand in the runner.
- `gfx compile` (`crates/platform/gfx/src/compile.rs`): the render thread
  waits for a pipeline it needs.
- The native screen-effects loader (`native-post load`) opens the
  map's post effects. D3D draws them while the worker is active.
- `h2-telemetry` (`crates/live/live-telemetry/src/pipeline.rs`): the game
  thread waits for queue room in `forward` and `settle`, and a worker that
  falls behind drops telemetry.
- `bots-think-*` (`crates/live/bots/src/think.rs`): the game thread waits
  for each tick's thinks (`H2_BOT_THREADS`, off by default).
- Network, audio, input, render and agent threads (`h2-live-http`,
  tunnels, `coop` relays, DirectSound, pads, the agent socket).
- Threads the user waits on in a menu (`h2-theater-library`,
  `h2-theater-archive`, `h2-live-mod`, `h2-live-setup`) and the
  `test map build` the agent API waits on.

Command-line tools that run in the foreground use their own thread
budgets at default priority. `h2 bots nav` uses half the cores, up to
eight, for its parallel build phases.

## Evidence

- **Test**: a spawned thread runs at utility QoS,
  `a_spawned_thread_runs_at_utility_qos`, and a raised one at user
  interactive, `a_raised_thread_runs_at_user_interactive_qos` (Apple systems).
- **Test**: the browser's queue, services and `recv`, run natively:
  `the_page_queue_runs_jobs_between_frames_or_at_a_join`,
  `a_page_service_takes_each_frames_messages_and_ends`,
  `a_page_recv_runs_the_services_until_its_reply_comes`.
- **Test**: a thread spinning on work done between steps is handed back
  and resumed, not stopped:
  `a_slice_that_spends_its_transfers_hands_the_page_back_and_resumes`
  (`crates/apps/web-runtime/src/machine.rs`),
  `crates/runtime/kernel/tests/transfer_yields.rs`.
- **Test**: `the_default_is_a_quarter_of_the_cores_and_at_least_one`,
  `the_switch_sets_the_cap_within_the_cores`,
  `a_zero_or_bad_value_keeps_the_default`.

## Not verified

- Cold and warm load frame times with the requested map building on
  the quiet laptop. Built-in Unix map backends provide detached readers
  for the builder. Other backends use VFS reads of up to 256 KiB.

## Related

[bots.md](../../live/bots/bots.md) section 10 (the nav worker),
[maps.md](../../formats/content/maps.md) section 2 (packages resolved inside the VFS
lock), [storage.md](../vfs/storage.md).
