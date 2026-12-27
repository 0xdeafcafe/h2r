# Booting the recompiled XBE natively

Status: Built.
Code: `crates/runtime/recomp/src/lib.rs` (`build`, `load_module`, the build stamp), `crates/apps/boot/src/lib.rs` (`run`, `run_hosted`), `crates/extensions/game/src/registration.rs`, `crates/apps/cli/src/boot_cmd.rs` (`h2 build`, `h2 run`, `h2 serve`). Tests: `crates/runtime/recomp/` (unit tests, `tests/fast_tier.rs`), `crates/apps/boot/tests/`.
Switches: the boot runner's own are below; every other one is in [switches.md](switches.md).

`h2 build` lifts the whole `default.xbe` and compiles it to a host dylib.
`h2 run` loads that dylib into the runtime with the kernel, VFS, XAPI, D3D,
DSound and Bink HLE registered, then starts the guest at the XBE entry
point. It runs headless; `h2 play` ([app.md](../apps/app/app.md)) runs the same boot in
a window with live input and sound.

## Running it

```sh
# lift + emit + clang the whole XBE (clang takes minutes)
cargo h2 build /abs/path/to/disc/halo2.iso

# boot it (the tier flag below says what runs while a build is missing or stale)
cargo h2 run /abs/path/to/disc/halo2.iso
```

Pass the disc as an absolute path to the real ISO, with no symlinks or
copies. Nothing is ever written next to it.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--out DIR` | `$TMPDIR/h2boot` | generated C (`src/`), objects, `libh2game.dylib` and its `.stamp` (image hash, generator source hash, the registered retail instruction entries, the lift pruning inputs, IR passes, `H2_ACCESS_COUNT`, ABI, compiler flags: `run` rebuilds a dylib stamped for another image or generator), `kernel-trace.tsv` |
| `--tier auto\|bridge\|fast\|clang` | `auto` | which module `run` boots: clang's optimised one, built first when it is not current; `bridge` starts on the Cranelift fast tier with clang's build in the background (`H2_TIER` is the same; `crates/runtime/recomp/src/tier.rs`, [cranelift-tier.md](../recompiler/clif/cranelift-tier.md)) |
| `--data DIR` | `data` in the app data directory ([storage.md](vfs/storage.md#host-directories); `H2_DATA`) | VFS host storage (`disk/PartitionN`, `metadata/PartitionN`) |
| `--jobs N` | cores | clang parallelism |
| `--slices N` | 100000 (`h2 serve`: no limit) | cooperative scheduler slices before giving up |
| `--campaign-light LEVEL` | off | `h2 serve` only. Launch a local campaign mission with the light frame and audio paths. |
| `--transfers N` | 50M | runner transfers per slice |
| `--no-stopgaps` | | run on the bare kernel: no boot stopgaps or wrappers, and no fallback interpreter (an unsupported instruction stops the run where generated code reported it) |
| `--fresh-data` | | empty `<data>/disk` and `<data>/metadata` first; refused, deleting nothing, if the disc, image or `--out` is inside either |
| `--no-d3d`, `--no-dsound`, `--no-bink`, `--no-xapi` | | leave that HLE crate unregistered; refused on a pruned image, whose lift left out the library entries that crate answers (`boot::registration::check_host_answers`) |
| `--movies DIR` | `movies` in the app data directory ([storage.md](vfs/storage.md#host-directories)) | where `h2 movies` installed the transcodes, the fallback for a movie the disc lacks; the disc's own `.bik` files play first, and naming a directory plays the movies even headless or on a level boot ([bink-hle.md](../platform/bink-hle/bink-hle.md)); the run logs `movies: playback (...)` or `movies: skip (...)` |
| `--no-movies` | | skip every movie (Bink HLE skip mode) |
| `--no-mappack` | | skip installing a `mappack.iso` beside the disc into `--data` (`H2_MAPPACK=0` does the same; [map-pack.md](../formats/content/map-pack.md)) |
| `--no-halo1` | | skip the pre-boot Halo 1 store import (the `halo1` package's `convert` item, [asset-store.md](../games/h1/asset-store.md), "Import CLI"; `H2_HALO1=0` does the same) |
| `--no-halo3` | | skip the pre-boot Halo 3 store import (the `halo3` package's `convert` item, [import.md](../games/h3/import.md), "Prepare"; `H2_HALO3=0` does the same) |

The other flags are in `h2 --help` (`--arch`, `--settings`, `--film`, `--system-link`, `--host-light`, `--socket`).

`h2 serve --campaign-light 03a_oldmombasa` opens the agent socket and
starts a local mission at real-time pace. It uses the full clang module,
the standard level resolver and the configured campaign difficulty.
The host skips drawing and runs the audio clock without sound output.
The launch rejects the main menu, multiplayer maps, System Link and
conflicting `H2_LEVEL`, `H2_SIM`, `H2_HOST_MODULE` or `H2_BOOT_GFX` settings.
It requires the level boot hooks and the guest platform shims. The
dedicated `--system-link --host-light` path starts in the lobby and
`h2 sim` matches still select a multiplayer map.

Environment variables the boot runner reads. Every other variable and
`H2_FEATURES` switch, one line each, is in [switches.md](switches.md).

These are listed under Boot runner in [switches.md](switches.md#boot-runner).

`H2_AGENT_OUT` sets the [agent output root](switches.md#tools) for
tick traces, flight dumps and input logs when the agent API is active
(`agent_proto::output_dir`, [agent-api.md](../extensions/agent/agent-api.md#tick-traces-and-the-flight-recorder)).

The run prints a report when it ends. It covers:

- the outcome and the stop, with the last EIP;
- every thread's registers, EBP chain and raw stack;
- the stopgaps that fired, with counts;
- D3D, DSound and XAPI registration and their stats;
- fallback interpreter stats, and the first 40 addresses it began interpreting at;
- the last 40 kernel calls, decoded.

`kernel-trace.tsv` has one row per kernel import call: seq, thread, ordinal,
name, return address, args, EAX and decoded detail (object names for the
file APIs, and `pos` for a handle's new file position, so a read after it
names the bytes it asks for). Diff two of them to compare runs.
It is written through a 64 KiB buffer, flushed at the end of the run
(`trace::flush`), so a crash can lose the last rows; the report's last 40
calls come from memory and are complete.

## Hosted runs

`run` is `run_hosted(xbe, dylib, opts, Host::default())`. A host (`h2 play`,
[app.md](../apps/app/app.md) "Playing"; the agent and dedicated-host paths) fills in
`boot::Host` (`crates/extensions/game-core/src/run_opts.rs`). The fields a plain host sets:

| Field | Instead of | Goes to |
| --- | --- | --- |
| `gfx: Option<d3d::GfxBackend>` | `RecordingBackend` or `H2_BOOT_GFX` | `d3d_glue::install_with` (present hook already attached) |
| `audio_sink: Option<dsound_glue::SinkOpener>` | a `NullSink` | `dsound_glue::install_with_sinks`: an output playing into the sink the opener returns (called on the output thread; `DeviceSink` is not `Send`). It renders on its own real-time clock (`AudioClock::Realtime`), or on logical time after every slice for lockstep, a replay, a sim match, a theater export or `H2_AUDIO_CLOCK=logical` ([dsound.md](../platform/dsound/dsound.md#real-time-output)) |
| `input: Option<input::InputManager>` | a headless keyboard pad | `xapi_glue::register_with` |
| `keyboard: Option<KeyboardMouse>` | that pad | what `H2_BOOT_INPUT` presses |
| `trace_limit: Option<usize>` | every call in memory | `trace::install_bounded`: the last N calls, and at most N older ones still open (calls that never return, such as thread exits, age out), stay in memory; the TSV still gets every completed call |
| `between_slices: Option<BetweenSlices>` | nothing | receives the kernel after the slice’s input and audio service, and after an audio-only idle advance before the scheduler retries. Returning `false` ends the run with `HostStop` |

`Host` has more fields (`film_out`, `host_light`, `host_bots`, `settings`,
`level`, `debug_menu`, `theater`, `on_vfs` and others); each is documented on
the struct. Everything else (stopgaps, fallback, vblanks, report) is the
same in both modes.

The Theater fields (`film_media`, `film_view`, `theater`, `theater_playback`)
hold `theater_api::Handle`s and `film_capture` an `Arc<dyn ClipAudio>`: the
host wraps its `Media`, `HostView` and `Theater`, and boot unwraps them where
it attaches them to the film session. `run_plan` and `bot_glue` see a film
only as `theater_api::FilmSession`
(`crates/extensions/game-core/src/theater_api.rs`).

The ignored `tests/hosted.rs` runs with `$H2_DISC` and
`$H2_BOOT_DYLIB`. It reads the XBE from the disc unless `$H2_XBE` supplies it.
It checks the sink opens once off the runner thread, audio follows the
guest's clock, the clock stays monotonic and the callback stops the run as
`HostStop` after the expected number of slices. `trace.rs` tests the bounded trace.

## How it fits together

- **`crates/runtime/recomp/src/lib.rs`** builds and loads the module;
  **`crates/apps/boot/src/lib.rs`**, the composition root, runs it and
  re-exports `game` (`crates/extensions/game`: every module below that is
  not `recomp`'s, and `RunOpts` and `Host`), which re-exports `recomp`
  (`boot::build`, `boot::tier`).
  - `build` runs the analysis, lifts each function, then `emit::plan` writes
    C11 shards and `h2gen.h`.
  - clang builds the shards for the host architecture, and they are linked
    with `c/boot_bridge.c` into `libh2game.dylib`.
  - The bridge forwards the `h2abi_v1_*` imports to `runtime::ffi`. Rust
    implements the `h2shim_*` imports in `shim.rs`.
  - `load_module` reads the module's `h2gen_module` tables and registers every
    generated entry and resume as itself, so the module's direct calls
    (`H2_DIRECT_CALLS`) match. A slim host module's left-out owners are
    registered to the interpreter (`fallback::register_cold`).
- **`fallback.rs`, `x87.rs`, `sse.rs`**: mixed-mode fallback. `x87.rs`
  does all of its arithmetic, conversions and transcendentals in
  crates/recompiler/x87 (exact ext80).
  - When generated code stops on an instruction the lifter doesn't lower,
    the runtime hands the STOP to `fallback::recover`
    (`Dispatch::set_stop_recovery`, also for a STOP handed up through
    direct calls), which interprets from there with `ir::interp`. This is
    a stopgap like the others: `--no-stopgaps` turns it off.
  - x87 and leftover SSE instructions go to the emulators in `x87.rs`
    (a decoder over crates/recompiler/x87's `abi` state machine, so stack faults,
    source-format exceptions and condition codes match what generated
    code gets) and `sse.rs`.
  - Control goes back to generated code at the next registered entry or
    resume, call or return.
- **`stopgaps.rs`**: boot-only kernel behaviour, each a named blocker
  below. A stopgap replaces a kernel export the kernel stops on. It is
  only installed if the ordinal is in `Kernel::stopped_ordinals()`.
- **`trace.rs`**: wraps every kernel import token to record the TSV.
- **`d3d_glue.rs`**: `d3d::register` on a headless `RecordingBackend`
  (or `GfxBackend` with `H2_BOOT_GFX`), with `UploadPolicy::Tracked`.
  The write barrier subscribes to the runtime's write watch over all of
  RAM and wraps every d3d entry: on entry, `take_dirty` goes to
  `Device::note_written_pages`. Nothing is drained on return: other contexts can
  store while the call is in flight, so the device's own stores come back
  to it at the next entry instead.
- **`dsound_glue.rs`**: `dsound::register`. Completion events go to
  `Kernel::signal_event`.
- **`xapi_glue.rs`**: `xapi::register` with a kernel-VFS `Storage` and a
  headless `InputManager`.
  - `xapi::service_input` runs between scheduler slices.
  - With `--no-xapi`, the boot keeps its own XMountUtilityDrive override
    (`0x2d5b77`, which writes `xapi::register::addr::CACHE_ROW`).

## Steps run at once

Most of the boot's steps before the guest starts run one after another on
the boot thread. One pair runs at once (`boot::beside::beside`, in
`run_configured`):

```
boot thread:  map list install ─▶ map select ─┐
side thread:  campaigns ──────────────────────┴─▶ sandbox ─▶ store levels ─▶ ...
```

| Step | Reads | Writes or sets |
|---|---|---|
| `campaigns` (`campaigns::boot_state`) | `<data>/campaigns`, the tag store's Halo 1 levels, the disc's `mainmenu.map` | nothing |
| map list install (`new_maps::install_at_boot`) | the disc, `<data>` content packages | content packages, `sandbox::level_paths`, `mounted_packages`, the list slots |
| map select (`map_select::prepare_at_boot`) | the disc, the installed offers | its catalogue |

The boot thread waits for `campaigns` before the sandbox is set and before
anything reads its result. A panic in the side step resumes on the boot
thread once the map steps return. The `launch:` line (`timeline::launch`)
names both steps, with overlapping times. Tests: `boot::beside::tests`.

A step joins this only when it neither writes nor reads what the steps
beside it write or set.

## Measuring the idle menu

The main menu, idle, for performance work. Fresh data makes every run take
the same path; the script picks the Default profile and leaves the main menu
up, then the run stops on its own.

```sh
T=$TMPDIR/h2bench; OUT=$TMPDIR/h2boot
cargo build --release -p cli            # target/release/h2
# Once per generator (h2 run rebuilds a dylib whose .stamp doesn't match):
target/release/h2 build disc/halo2.iso --out $OUT
H2_BOOT_GFX=$T/gfx H2_BOOT_GFX_EVERY=never \
H2_BOOT_INPUT="START@f310,DOWN@f408,A@f419" \
H2_BOOT_FPS_FROM=440 H2_BOOT_STOP_AT_PRESENT=560 \
target/release/h2 run disc/halo2.iso --out $OUT --data $T/data --fresh-data
```

- Window: presents 440-560, the main menu after it has faded in. The run
  report's `frames:` line gives fps, mean, median and worst frame time over
  that window, and every 100 presents the run logs, at debug, `present N: last 100 at
  X fps`.
- `H2_BOOT_GFX_EVERY=never` keeps the GPU path but writes no PNGs.
- The fallback loads or computes the image analysis on a background
  thread, reusing the cache from `h2 build` when there is one. Boot
  continues on a cache miss; an unsupported instruction or a transfer that
  needs the fallback can still wait for the analysis. The run reports waits
  over 100 ms, and `H2_BOOT_VERBOSE=1` shows when analysis finishes.
  A light host loads the full analysis on its first interpreter or
  unresolved-target lookup that needs it. Its slim-module interpreter
  retains one lifted cold owner across calls and resumes. Compare warm runs.
- Numbers mean something only on a quiet machine, and only from the same
  data directory state: use `--fresh-data` (or a new `--data`) and never
  share one between two runs at once.

`cargo build --release -p boot --example menu_cpu` builds a bounded driver
(`crates/apps/boot/examples/menu_cpu.rs`): `menu_cpu DISC OUT FRESH_DATA_DIR`. It
runs boot's normal headless backend, keeps 4096 trace rows and stops after
present 560. Its `MENU_CPU` line reports wall FPS, process user+system CPU
milliseconds per frame for presents 480 to 560, and
`guest_thread_cpu_ms_per_frame`, the runner thread's own CPU time. Process
CPU includes every process thread; GPU execution and time descheduled are
not CPU time. Runs with the
numbers are in [menu-budget.md](../live/sim-bench/notes/menu-budget.md).

## Boot stopgaps in force

A stopgap replaces a kernel export the kernel stops on; the table in
`crates/extensions/game-core/src/stopgaps.rs` installs an entry only if its ordinal is in
`Kernel::stopped_ordinals()`, and only with stopgaps on (`--no-stopgaps`
turns them off). The other stopgaps:

| Stopgap | Where | Retire when |
| --- | --- | --- |
| Back/depth surface backing at CreateDevice, `0xf0000000` write-combined alias | `d3d_glue::install_back_surfaces`, called from `lib.rs` | d3d or the runtime provides it |
| Fallback from unread jump-table targets (every unguarded switch's, read from the image), and the unknown-switch stops they cause, allowed only for the site's own table. A net for a table the analyzer read short; the test `xbe_pins::unguarded_tables_hold_every_case_the_boot_fallback_would_find` pins that the boot's run-time read finds no target the analyzer lacks | `fallback::unread_targets`, `fallback::start_analysis` | the analyzer reads every table |
| Interpreting past instructions the lifter does not lower | `fallback::recover` (the runtime's stop-recovery hook), `fallback::set_recovery` | the lifter lowers them |
| `--no-xapi` only: XMountUtilityDrive `0x2d5b77` (research point) | `xapi_glue::install_no_xapi_mount` | not retired |

## Known gaps

- **RTT write-back replayed as a CPU write.** The barrier reports the
  device's own write-back pages at the next entry, so an unchanged render
  texture uploads again. Boot cannot tell them apart from other contexts'
  stores during the call: d3d's handlers would need to run under
  `Guest::writes_unreported(id)` for the boot's watch, or the device would
  need to report its own write ranges. Performance only.

## Retired

The kernel, XAPI and DSound rounds retired the boot's wrappers and game
overrides; only the `--no-xapi` XMountUtilityDrive override above stays.
The list of what was retired, with the commits, is in
[boot-log.md](notes/boot-log.md).

## Not verified

- Which entries of the kernel stopgap table install on the retail image:
  `Kernel::stopped_ordinals()` depends on the kernel's exports and on
  whether it has storage.

## Related

[switches.md](switches.md), [app.md](../apps/app/app.md), [kernel-imports.md](kernel/kernel-imports.md),
[notes/boot-log.md](notes/boot-log.md), [../lifter/cranelift-tier.md](../recompiler/clif/cranelift-tier.md).
