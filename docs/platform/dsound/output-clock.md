# Output clock and scheduling

Status: Built. Code: `crates/platform/dsound/src/`. Tests: `crates/platform/dsound/tests/`.

[DirectSound call sites and guest objects](dsound.md) · [Voice effects](voice-effects.md) · [Registration](registration.md)

## Audio clock

Buffers only finish, and stream packets only complete, when the mixer is
rendered. Exactly one consumer may render a given mixer, or audio time runs
twice. The shim enforces it among its own, under the `DirectSound` lock.

A thread instance (the output thread, a render pump) takes an exclusive
`Lease` (`DirectSound::lease_consumer`): it is refused while anything holds
the mixer, including another thread of the same kind, and only that lease
gives it back, so dropping one handle never frees the mixer under another.

The shared kinds (`DoWork` for `set_frames_per_do_work`, `Manual` for
`advance_audio`/`tick`) use `claim_consumer`, which the same kind may
repeat. Every refused path reports `ConsumerConflict { held, wanted }`
(`spawn_output`, `spawn_pump(.., true)` and `set_frames_per_do_work` return
it, a manual `advance_audio` or `tick` is a `Stop::Consumer`). It cannot see a
renderer outside the crate (`crates/apps/app`'s `AudioOut`/`DiscardRenderer`, or
an `audio::Pump` of the caller's own): pick one.

| consumer | who renders | who reports completions to the game |
|---|---|---|
| `Hle::spawn_output`, device pacing (the default for a runner, see below) | its thread, into a sink (a device) | the same thread, each wake, and the game's own `DoWork`/`GetStatus`/`Process` |
| `Hle::spawn_output`, logical pacing (deterministic runs) | `Output::advance_to`, called by the runner at its scheduler points; its thread only plays the result | `advance_to`, and the game's own calls |
| `Hle::spawn_output`, real-time pacing (`h2 play`) | its thread, on its own clock, a lead ahead of the device | the same thread, after each quantum, and the game's own calls |
| `crates/apps/app`'s `AudioOut` (legacy) | the app | `Hle::spawn_pump(runtime, period, false)` or the game's calls |
| nothing (headless boot, tests) | `Hle::spawn_pump(runtime, period, true)`, or `DirectSound::set_frames_per_do_work`, or `Hle::tick`/`advance_audio` by hand | the same call |

### Consumers and the output thread

`Hle::spawn_output(runtime, open, OutputConfig) -> Result<Output,
ConsumerConflict>` leases the mixer as `Consumer::Output` and starts a
thread. `open` runs on it (a `DeviceSink` is not `Send` on macOS) and
returns the `audio::AudioSink` to play into. Who renders depends on
`Pacing`; completion order does not: each completed packet's size and
status reach guest memory, in submission order, before its event is
published, events are delivered with no guard held, and stream callbacks
(guest calls) run on a guest thread, in order, at the next override call or
from the completion DPC (see "Notification and callback contracts").

- `Device { target_latency_ms }` (default 40). Each wake
  (`OutputConfig::period`, default 5 ms) the thread renders enough to keep
  that much queued in the sink (`audio::Pump`), under the mixer lock alone,
  then runs `Hle::do_work`. Audio time is the device's, which is real time,
  and the mixer follows the sink's rate, including after a device change.
  When a packet completes relative to the game's own operations depends on
  host scheduling, so this is not for deterministic runs.
- `Logical { origin, max_queued }`. The runner drives audio time:
  `Output::advance_to(logical)` at its scheduler points (each logical tick,
  vblank, or before a guest thread resumes), with logical time in 100 ns
  ticks (the kernel's `Clock::counter`; `origin` is the same clock's value
  at spawn). Frame `n` is due `n / rate` after `origin`, at the mixer's rate
  at spawn, and `advance_to` renders every whole quantum now due
  (`output::QUANTUM`, 256 frames) and completes packets after each, before
  it returns. It takes the guest memory and `DirectSound` locks exactly as
  an override call does, so rendering and completion are ordered with the
  game's DirectSound calls by the guest's own execution, and the result
  depends only on the order of guest operations and `advance_to` calls: a
  packet submitted at 32 ms is pending after a 32 ms `advance_to` that came
  first, and complete after one that came second, whatever the host
  threads did. The thread never touches the mixer, guest memory or events:
  it plays the rendered PCM, resampling if the sink's rate differs. The
  queue limit is `max_queued` raised as needed to hold one render quantum and
  the highest playout target. Older audio beyond that limit is dropped and
  counted (`OutputStats::dropped_frames`), so a runner ahead of real time
  does not grow the queue. Audio time stands still between
  `advance_to` calls, so a runner that stops calling it while the game
  waits on a stream event with no timeout would hang the game.
- `Realtime { playout }`. The thread renders on its own clock, the same
  per-quantum render and completion step as `advance_to`, and the runner's
  time is not consulted (`advance_to` is a no-op). See "Real-time output".

`Output::stats()` reports rendered and dropped frames, wakes, late wakes,
the playout's state, the rate,
whether it halted, and the sink's counters. Dropping the `Output` stops and
joins the thread, drops the sink and releases the lease. With device
and real-time pacing a `Stop` from the thread's completion step ends the
thread and is recorded by `take_stops` as `Hle::output`; with logical
pacing `advance_to` returns it.

The thread does not know when the runner faults or stops (the runtime has
no shared terminal state), and with device pacing left alone it would keep
writing packet statuses and signalling events. `Output::halt()` stops
that: it waits for a completion step in progress, and once it returns
neither the thread nor `advance_to` touches guest memory or events again
(the thread exits at its next wake; `advance_to` returns 0; the mixer stays
leased until the `Output` drops). `OutputConfig::halt_when`, polled before
every completion step, does the same from a runner's own "faulted or
stopped" flag. Call `halt` before taking a frozen snapshot or tearing down
the event bridge, and not while holding the guest memory guard.

Streaming during loading: stream packets complete and their events are
signalled whether or not the game calls any DirectSound entry (by the
output thread with device or real-time pacing, by the runner's
`advance_to` with logical pacing), so music keeps flowing while the game sits in a loading loop that
waits on those events (Halo's streams use events and poll
`GetStatus`/`Process`).

- `DirectSound::advance_audio(host, frames)` renders `frames` output frames,
  discards them (in chunks of at most 1024) and completes whatever that
  finished. `Hle::advance_audio(runtime, frames)` is the host-driven form.
- `AudioClock::new(rate, max_catch_up)` turns elapsed host time into whole
  frames, carrying the fraction and capping a stall (a stuck host does not
  owe seconds of audio at once). It holds no clock: callers pass the time.
  `Hle::tick(runtime, &mut clock, elapsed)` does both.
- `DirectSound::set_frames_per_do_work(Some(n))` advances `n` frames on every
  game `DirectSoundDoWork` (for example `rate / 60`): audio time follows the
  game's own call rate, deterministic and with no host clock.
- `Hle::spawn_pump(runtime, period, render)` runs a thread that every
  `period` calls `Hle::do_work`, or with `render` first advances by the real
  time elapsed (an `AudioClock` capped at 250 ms). It is for the case where
  the game blocks waiting on a stream event: the completion and event
  delivery do not depend on the game calling `DoWork`. Guest callbacks cannot
  run on a host thread, so they wait for the next override call on a guest
  thread, as for any host-driven `do_work`. Dropping the `Pump` stops and
  joins it; a `Stop` ends the thread and is recorded by `take_stops` as
  `Hle::pump`.

Never combine a render pump with a device, the output thread or the app's
discard renderer. `frames_rendered()` counts what the shim's manual,
`DoWork` and pump paths rendered (not the output thread: see its stats).

### Mixing off the game thread

With logical pacing, `Output::enable_mix_thread()` (on whenever
`boot::dsound_glue` builds a logical output; `H2_MIX_THREAD=0` turns it
off; a no-op under real-time pacing, whose own thread splits each quantum
the same way, below) splits each quantum of `advance_to` in two
([audio.md](../audio/audio.md#mixing-off-the-game-thread)):

- On the caller's thread, under the same guest memory, `DirectSound` and gate
  locks as before: `DirectSound::render_leased_job` runs the state half
  (`Mixer::prepare_job`) and then completes packets (`service_all`). Cursors,
  statuses, completed sizes and events are final when `advance_to` returns,
  exactly as with an inline render, so a position or status read after
  `advance_to`, or after any override call, never waits on a mix.
- On the `audio-mix` thread: the sample half, then the tap, the side queue and
  the playout queue, in quantum order. The thread takes none of the locks the
  game takes.

The game's voice-ring taps (`voice_rings`) do not stop this: the talker
streams sit on their tapped bin alone, so the state half fills the taps in
order and `service_all` pumps them into guest memory before `advance_to`
returns. A quantum that cannot defer (a voice on a tapped bin and another bin,
or a mix-in reading one; `Mixer::can_defer`) is mixed on the
caller's thread and queued as PCM behind the jobs before it.

The FIFO holds 64 quanta; a caller that outruns the thread waits for room.
`Output::flush_mix` waits for the queue to empty, and dropping the `Output`
mixes what is queued. Filter and reverb memory is not in a snapshot, as it
never reached the guest. `StreamHealth::unrouted_frames` counts on the
`Synth` (`MixThread::unrouted_frames`).

The `dsound-output` thread of real-time pacing does the same split
(`Quantum::render` with its own `audio::Synth`) and never takes the guest
memory lock. `Hle::render_leased_job` runs the mixer half
(`DirectSound::prepare_leased_job`: voices, cursors, clock, which read no
guest memory) under the `DirectSound` lock alone, and `Synth::mix_wide` mixes
the block with no lock held.

The completion half
(`DirectSound::service_leased_job`: packet completions, events, voice-ring
pumps) is level-triggered on mixer state, so the thread only sets
`Hle::service_owed`; the guest thread applies it. `Hle::completion_dpc`
(installed whenever a completion DPC exists, as `boot::dsound_glue` does)
returns the `DirectSoundDoWork` call while that flag is set as well as while
callbacks are queued, and the override clears the flag before it reads state,
so a quantum prepared during the call owes the next one.

The DPC runs on the
scheduler's periodic grid (one per quantum, also while every guest thread
waits: its deadlines bound the idle advance), so an event a guest thread waits
on is signalled at the next DPC. Worst-case latency from a quantum's
completion to its status, event and callback is one DPC period (5.3 ms) plus
the scheduler's lag behind wall time. Completions of several quanta merge
into one call, and the voice-ring taps hold more than a second, so deferring
the pump loses no samples.

Without a completion DPC (a host with no
scheduler) the thread runs the completion half itself under the guest memory
lock, and logical pacing always does, so its completions stay final when
`advance_to` returns.

A guest override call still waits on the `DirectSound`
lock for the mixer half (the guest takes memory, then `DirectSound`, the order
the host keeps). A quantum that cannot defer renders inline under the locks,
as above. Tests: `realtime_output_mixes_without_the_guest_lock`
(`Hle::set_mix_probe` runs a check on the thread just before the mix),
`the_mixer_half_of_a_render_runs_without_the_guest_lock` and
`realtime_output_leaves_completions_to_the_guest_thread`.

### Real-time output

`h2 play` at real time (and `h2host`) render on the output's own clock:
`Pacing::Realtime { playout }`, picked by `boot::dsound_glue::AudioClock`.
The logical output trailed wall time by every slow frame. In `h2 play`
nothing makes logical time catch up, so a frame over budget drained the
buffer, and a game running under real time drained it for good (the
rate trim pinned at its -0.5% limit). The real-time output works like a
console's audio engine:

| | logical (`Logical`) | real-time (`Realtime`) |
|---|---|---|
| who renders | the runner, `advance_to` between slices | the output thread, each 5 ms wake |
| audio time | the kernel's logical time | the thread's wall clock, kept a lead ahead of the device |
| a slow frame | no render until it ends; the device runs dry | voice state set by the frame reaches the mix late; the device keeps playing |
| packet completion | at logical times, ordered with guest calls | after each quantum on host time, under the same locks |
| deterministic | yes: same guest state as a headless run | no |
| snapshots | saved (`audioout`) | refused (`Output::snapshot_blockers`) |

Each wake the thread measures what waits for the device (sink plus queue)
and renders whole quanta (`output::QUANTUM`) until it reaches the lead
(`output.rs`, `Lead`). Each quantum is `Hle::render_leased`, the step
`advance_to` takes inline: render, then complete under the guest memory
and `DirectSound` locks, the gate held across it, then the tap, the side
queue and the main queue. Rendering needs no runner call, so a frame the
guest takes long over never stops it. The guest memory lock parks a
running guest at its next safe point, as device pacing's `do_work` does.

- The lead starts at `Playout::target_ms` (50 ms, `H2_AUDIO_LATENCY_MS`).
  A device underrun after the first render raises it by `step_ms` (25), up
  to `max_target_ms` (150). There is no rate trim: the thread renders to
  the device's demand, so the device's clock is the audio clock.
- A sink that has played nothing for `NO_DRAIN` (250 ms: no device, or
  the `NullSink` `h2 play` uses with sound off) gets wall time's worth of
  quanta since it last drained, and the excess is dropped. Audio time
  never stops for want of a device.
- A wake renders at most 64 quanta (340 ms), so a long host stall is made
  up over a few wakes.
- Audio time never runs more than `MAX_AHEAD` (2 s) and the lead past
  wall time, so a sink that reports nothing queued cannot run it away.
- The wide frames of a spatial sink, the side output and the sample tap
  (`audio.meter`) work as under logical pacing. The mixer keeps its 48 kHz
  rate and `Feed` resamples to the device.
- The guest still sets voice and stream state on its own ticks, so the
  simulation is unchanged. What moves is guest-visible audio timing:
  packet completions and the events and callbacks they raise land on host
  time. The completion DPC still delivers callbacks on logical time.
- When every guest thread waits on audio, `dsound_glue::wake_idle` sleeps
  a quantum of wall time before it advances logical time by one, so the
  thread can finish what the guest waits for.

`boot` keeps logical time where the machine is compared or recorded:
lockstep (`H2_LOCKSTEP`, `H2_INPUT_RECORD`, `H2_INPUT_REPLAY`), a replay,
a sim match, and a theater export's sound (`Host::film_capture`). Headless
runs (`h2 run`, `h2 serve`, tests) never had a device sink and stay
logical, and so does `h2 play` away from real time ("Game speed", below).
`H2_AUDIO_CLOCK=logical` turns the real-time output off.

Movie sound (`bink-hle`) is a stream in the same mixer, timed on the wall
clock; under the real-time output it is consumed at wall rate too, so the
picture and the sound share a clock. Under the logical output it still
depends on the wall-time charges for `BinkWait` spins and decode
([bink-hle.md](../bink-hle/bink-hle.md#behaviour)).

Tests: `realtime_pacing_keeps_the_device_fed_through_a_stalled_frame`
(`tests/register.rs`: the runner never advances for 400 ms, the device
never runs dry and packets complete in order), and
`the_real_time_lead_tops_the_device_up_and_keeps_time_with_no_device`
(`output::sim`).

### Game speed

`h2 play --speed X` and `--unpaced` run guest time faster or slower than
wall time ([app.md](../../apps/app/app.md#pacing)). Guest time is the
clock, so the output renders on it: `boot` picks the logical output
(`AudioClock::Logical`) whenever `Host::game_speed` is not real time, and
gives it `Output::set_speed` (`output.rs`, `Speed`):

| `Host::game_speed` | `Speed` | plays at |
|---|---|---|
| `RealTime` | (none: `Pacing::Realtime`, unchanged) | 1 |
| `Scaled(X)` | `Fixed(X)` | X |
| `Unpaced` | `Measured` | `SpeedMeter`: logical time gained over the last second of wall time, over that second |

`advance_to` renders frame `n` at logical time `n / rate`, as at 1, so
guest-visible audio state is the same at any speed. The output thread
plays the queue at `rate × speed` frames a wall second:

- `Feed`'s step is `rate × speed / device rate` (times the jitter buffer's
  trim), and its fill counts queued frames at `rate × speed`, so the
  playout's targets stay in wall time. The side output does the same.
- The resample is the playout's own linear one, a plain resample: a sound
  lasts its guest time and is pitched by the speed (2× is an octave up).
  A pitch-preserving stretch was not chosen. It would smear the transients
  the game times to the frame, and at 1 the plain path is exactly the old
  one.
- The queues keep `speed` times their frames (`MAX_SPEED`, 8, when
  measured), so the same wall time of audio fits.

`SpeedMeter` holds its last speed while logical time stands still for 50
ms (a pause, a host stall) and measures afresh once it moves, so a pause
does not drag the pitch down after it. It is clamped to 0.125..8.

Tests (`output::sim`): `a_fixed_speed_plays_guest_time_at_that_speed_and_pitch`
(0.5×, 2× and 3×: every rendered frame played, the 220 Hz tone heard at
220 × X within 1%, clean from 1× up; at 0.5× one gap while the lead grows
to a frame's burst), `played_at_one_speed_a_faster_guest_overflows_the_queue`,
`real_time_plays_the_samples_it_always_played` (hashes of the level and
44.1 kHz runs taken with the code before speed existed),
`the_meter_reads_guest_seconds_a_wall_second`,
`the_queue_holds_the_same_wall_time_at_any_speed`.

### Playout: the jitter buffer (logical pacing)

`Pacing::Logical { playout: Some(Playout) }` is what a logical output with
a device uses (`boot::dsound_glue`, `AudioClock::Logical`). The runner
renders in a burst at each slice boundary, and logical time trails wall time by the frame's work. The app's
pacer lets logical time lead wall time by at most 2 ms. The device pulls at
its own steady rate.

Before the buffer, the thread wrote each burst straight
into the device ring. The ring then held about one burst (a mean of about
18 ms in the simulation below), and any frame that ran long was a dropout.
Each dropout was a click, and only those dropouts built any cushion. The
playout:

- holds playback until `target_ms` (default 50) of audio is waiting in the
  sink plus the queue, at the start and again after the device runs dry, so
  a dropout is one clean gap;
- after a dropout, raises the target by `step_ms` (25), up to
  `max_target_ms` (150), and after `relax_after` (30 s) of clean play lowers
  it by 1 ms a second. The clean-play period starts when playback resumes;
- trims the playback rate by at most `MAX_RATE_TRIM` (0.5%, about 9 cents)
  to hold the average fill at the target. This absorbs device clock drift
  and bleeds off the latency a hitch leaves behind. The trim is a linear
  resample (`LinearResampler::set_step`). It also converts the mixer's
  48 kHz to the device rate.

`H2_AUDIO_LATENCY_MS` (10..=500) sets the starting target. `None` keeps the
old write-at-once behaviour, which the exact-sample tests use. Guest-visible
behaviour does not change: packets still complete when they are rendered on
the logical clock. They are heard about one target later.

`output::sim` tests it on a virtual clock. The device pulls 512-frame
callbacks; the output thread wakes every 5 ms with jitter and a 15 ms stall
every 500 ms; a paced guest renders at 60 Hz (3-15 ms of
work) or 30 Hz (8-31 ms).

Immediate playout underruns. The playout has no
underrun, discontinuity or drop at 48 kHz or 44.1 kHz, with a mean fill
under 50 ms. With a 100 ms hitch every 4 s it costs at most two clean gaps
before the target covers the hitch.

### Output thread timing

`Hle::host_call` (`crates/platform/dsound/src/register.rs`) times every
host call the `dsound-output` thread makes (`do_work`, the real-time
render) and records three windows in `crate::timing::AudioTimes`. Calls
from a guest thread or the runner are not timed.

| Window | From | To |
|---|---|---|
| `lock_wait` | the call starts | the guest memory, `DirectSound` and arena locks are all held |
| `prepare` | the locks are held | the guest memory lock is released (the work on guest buffers, the mix state and the event batch) |
| `completion` | the locks are released | the call returns (event delivery, callbacks queued) |

Each window keeps its last 1024 samples (about 5 s of 5 ms wakes) and
reports `count`, `p50`, `p95` and `max` in microseconds, nearest rank
(`timing::Window::stats`). Reading is not destructive. A window costs
three clock reads and one uncontended lock per call. Nothing in the
mixer changes.

A spike in `lock_wait` with a small `prepare` is
contention with the guest; a large `prepare` is the work itself.

They are `OutputHealth::timing` and the `output.timing` object of
`audio.loops`
([agent-api-input.md](../../extensions/agent/agent-api-input.md#audioloops)).

### Audio stats

`H2_AUDIO_STATS=1` (`boot::dsound_glue::AudioReport`) prints one line every
5 s on stderr. Counters are the change over that window:

```
audio: 5.0s fill 48ms (30-70) target 75ms trim -1200ppm | dropouts +1 | dev underruns +2 (512 frames) | dropped +0 | late wakes +1 (max gap 21.5ms) | stream starves +2 (900 frames) unrouted +0 frames | callbacks waiting max 3 | rendered 100% of real time
```

- `fill (min-max)`: audio waiting for the device, now and over the window.
  `(buffering)` means the playout is waiting to reach its target.
- `target`, `trim`: the playout's target and its rate trim in ppm
  (+ is faster).
- `dropouts`: times the device ran dry while playing, one gap each.
  `dev underruns` counts the device callbacks that came up short; a gap
  spans several.
- `dropped`: rendered audio thrown away (the queue overflowed, or the sink
  refused it). The queue holds 250 ms by default and grows for higher
  configured playout targets so it can hold the maximum adaptive target
  plus the render quantum that crosses it.
- `late wakes`, `max gap`: the output thread was held up for more than
  10 ms past its period (a device probe, the host).
- `stream starves`: a stream ran out of packets and was fed again within
  250 ms (`audio::StreamHealth`). The game fed it late, and the gap is
  in the audio itself, before the device. Each is one cut to silence and one
  restart, so this is also the count of clicks at gap edges. With the
  completion DPC a guest that keeps up does not starve a stream: expect
  `+0`. A nonzero count with `rendered` at or above 100% means a feed path
  the DPC does not cover.
- `unrouted`: frames streams consumed, completing their packets, whose
  mix bins reached nothing: an empty list, or sends only to mix-ins that
  are not playing. The game believes those played. A dialogue line that is
  skipped but still counted shows here.
- `callbacks waiting max`: the most stream callbacks queued at once
  between slices, waiting for the completion DPC (or the next override
  call). The DPC runs them every quantum, so expect at most the packets that
  complete in one quantum: 1 or 2 per callback stream. A larger number
  means callbacks are not being delivered (no DPC installed, or the game
  held at raised IRQL).
- `rendered % of real time`: audio time over wall time. On the logical
  clock, under 100% means the guest ran slower than real time, and the
  device must run dry. On the real-time clock it stays at about 100%
  whatever the guest does; `target` is the lead and `trim` is 0.
- `pad ...`: the controller speaker's sink, when configured.

A headless run plays into `audio::NullSink`, which nothing drains: `fill`
sits at its ring plus the queue (about 590 ms by default), `trim` at its
limit, and almost everything rendered is `dropped`. That is the sink only.
The output thread's queue and playout never feed back into logical time,
rendering or completions, so the stream counters are still the game's.
