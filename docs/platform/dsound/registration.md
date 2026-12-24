# Override registration and tests

Status: Built. Code: `crates/platform/dsound/src/`. Tests: `crates/platform/dsound/tests/`.

[DirectSound call sites and guest objects](dsound.md) · [Output clock](output-clock.md) · [Voice effects](voice-effects.md)

## Overrides

`overrides.rs` holds `ENTRIES` (address, name, argument count) and
`invoke(ds, host, va, args) -> Result<Return, Stop>`. It does not depend on
the runtime. The 7 stream-vtable entries are registered at their slot target
addresses, not at the vtable.

### Runtime registration

`dsound::register` (`src/register.rs`) installs all 68 entries in one
dispatch edit, or none of them:

```rust
pub trait EventRef: Send {
    fn signal(&mut self) -> Result<(), String>;      // drop releases the pin
}
pub trait Events: Send {
    fn signal(&mut self, guest_handle: u32) -> Result<(), String>;
    /// Default: no pinning.
    fn reference(&mut self, guest_handle: u32) -> Option<Result<Box<dyn EventRef>, String>> { None }
}
impl Hle {
    pub fn new(ds: DirectSound, events: Box<dyn Events>) -> Arc<Hle>;
    pub fn do_work(&self, runtime: &runtime::Runtime) -> Result<(), Stop>;
    pub fn advance_audio(&self, runtime: &runtime::Runtime, frames: u64) -> Result<(), Stop>;
    pub fn tick(&self, runtime: &runtime::Runtime, clock: &mut AudioClock, elapsed: Duration) -> Result<u64, Stop>;
    pub fn spawn_pump(self: &Arc<Self>, runtime: Arc<Runtime>, period: Duration, render: bool)
        -> Result<Pump, ConsumerConflict>;
    pub fn spawn_output<S: AudioSink + 'static, F: FnOnce() -> S + Send + 'static>(
        self: &Arc<Self>, runtime: Arc<Runtime>, open: F, config: OutputConfig,
    ) -> Result<Output, ConsumerConflict>;
    /// A kernel periodic-source handler that runs queued stream callbacks.
    pub fn completion_dpc(self: &Arc<Self>) -> impl FnMut(&mut Guest, u32, u64)
        -> Result<Option<GuestInterrupt>, GuestFault> + Send + 'static;
    pub fn pinned_events(&self) -> usize;
    pub fn take_stops(&self) -> Vec<StopRecord>;
    pub fn take_signal_failures(&self) -> Vec<SignalFailure>;
    pub fn direct_sound(&self) -> MutexGuard<'_, DirectSound>;
}
pub fn register(dispatch: &mut runtime::Dispatch, hle: &Arc<Hle>)
    -> Result<Registration, RegisterError>;
pub fn unregister(dispatch: &mut runtime::Dispatch, registration: &Registration);
```

- **Conflicts.** If any address already has an override, `register`
  installs nothing and returns `RegisterError::Occupied` with every conflict.
  Registering twice reports all 68 with `existing == ours`. `unregister`
  disables the entries, because `Dispatch` cannot remove them, and a later
  `register` reports them. Override names are `dsound::<name>`.
- **One call.** Locks are taken in a fixed order: guest memory (`ctx.memory()`),
  then `DirectSound`, then the arena. The adapter reads the return PC and
  `argc` dwords above it and runs `invoke` over a bridge `Host`. The bridge
  queues events and callbacks instead of delivering them. Then it drops every
  guard and delivers the queued events through `Events::signal`, which may
  relock guest memory as the kernel does. A refused signal is kept in
  `take_signal_failures`; it does not stop the game.
- **Leaving.** On success the adapter writes EAX and sets
  `ESP += 4 + 4 * argc`. If stream callbacks are queued, it then runs each
  one as a guest stdcall `callback(stream_context, packet_context, status)`
  through `ExecCtx::call_guest`. The callbacks run in order, as if called
  from the original return site, and EAX is restored before the final
  `TransferAbi::ret`. Callbacks produced by a host-driven `Hle::do_work` (or
  an output's render) wait and run at the next override call, which is the
  completion DPC's `DirectSoundDoWork` when one is installed.
- **Stops and faults.** On a `Stop` the CPU and stack stay untouched. The
  stop is recorded in `take_stops` (address, name, args, `Stop`) and the
  runner stops on `Event::Unsupported { mnemonic: "dsound::<name>",
  detail: "hle: <Stop>" }`. The runtime has no HLE-specific event yet. A
  guest memory fault (`Stop::Memory`) is a runtime FAULT instead, and keeps
  the runtime's `GuestFault` and reason. Callbacks already owed by
  packets that completed before a stop or fault are queued, and they run at
  the next override call.
- **Guest memory.** `register::Arena` maps zeroed RW chunks of at least
  64 KiB on demand, inside `ARENA = 0xa080_0000..0xa100_0000`. That is the
  upper half of the HLE window that `bink-hle` documents as `HLE_RESERVED`.
  It skips existing mappings and never adopts one. Freed blocks are reused
  first-fit and zeroed again.

### Boot integration

`boot::dsound_glue::install` does this wiring for the booted game (`install`, `install_with_sink`,
`install_with_sinks`).
What follows is the same shape for a runner of your own, including the audio
clock and event pinning. Don't register both: `register` reports every
address the glue owns as occupied.

```rust
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// dsound::Events over the kernel. Every method runs with no guest memory
/// or DirectSound guard held, so the kernel may relock memory.
struct KernelEvents(Arc<kernel::Kernel>);

/// A kernel event pinned by `Kernel::reference_dispatcher`. It signals even
/// if the guest has closed the handle; dropping it releases the pin.
struct Pin(kernel::DispatcherReference);

impl dsound::EventRef for Pin {
    fn signal(&mut self) -> Result<(), String> {
        self.0.signal_event().map(drop).map_err(|e| e.to_string())
    }
}

impl dsound::Events for KernelEvents {
    fn signal(&mut self, handle: u32) -> Result<(), String> {
        self.0.signal_event(handle).map(drop).map_err(|e| e.to_string())
    }
    fn reference(&mut self, handle: u32) -> Option<Result<Box<dyn dsound::EventRef>, String>> {
        Some(
            self.0
                .reference_dispatcher(handle)
                .map(|r| Box::new(Pin(r)) as Box<dyn dsound::EventRef>)
                .map_err(|e| e.to_string()),
        )
    }
}

// After Kernel::for_image, before Machine::new. The mixer is the shim's
// own: the output thread below is its one consumer. Do not also start the
// app's AudioOut/DiscardRenderer on it.
let mixer = Arc::new(Mutex::new(audio::Mixer::new(48_000)));
let ds = dsound::DirectSound::new(Arc::clone(&mixer), dsound::Layout::default());
let hle = dsound::Hle::new(ds, Box::new(KernelEvents(Arc::clone(&k))));
loaded.runtime.edit_dispatch(|d| dsound::register(d, &hle))?;

// The game's WMA codec (menu and level music), natively. Tables come from
// the XBE bytes at runtime; a non-retail XBE fails here, and the game then
// keeps its own codec.
let wma = dsound::xwma::WmaHle::from_xbe(&xbe_bytes)?;
loaded.runtime.edit_dispatch(|d| dsound::xwma::register(d, &wma))?;

// Sound out: render into the default device and report completions, on its
// own thread (keeps streams flowing through loading screens).
let output = hle.spawn_output(
    Arc::clone(&loaded.runtime),
    || audio::output::DeviceSink::open_default().expect("audio device"),
    dsound::OutputConfig::default(),
)?;
// When the runner faults or stops, before collecting diagnostics:
// output.halt();   (or set OutputConfig::halt_when to the runner's flag)
// Deterministic runs (headless, replays): logical pacing, into any sink
// (audio::NullSink when there is no device), driven by the scheduler:
// let output = hle.spawn_output(runtime, open, dsound::OutputConfig {
//     period: Duration::from_millis(5),
//     pacing: dsound::Pacing::Logical {
//         origin: k.clock().counter(),
//         max_queued: Duration::from_millis(250),
//         playout: Some(dsound::Playout::default()), // None: exact samples
//     },
//     halt_when: None,
// })?;
// ... and at every scheduler point (logical tick or vblank), with no guest
// memory guard held:
// output.advance_to(k.clock().counter())?;
// ... with the completion DPC on the same origin, so callbacks run at DPC
// level within two quanta of their packet (see "The completion DPC"):
// k.add_periodic(kernel::periodic::Source {
//     name: "dsound completions",
//     rate: kernel::periodic::Rate { num: 48_000, den: dsound::output::QUANTUM },
//     max_catch_up: 64,
//     handler: Box::new(hle.completion_dpc()),
// })?;

// On a stop whose event is Unsupported with a "dsound::" mnemonic:
for s in hle.take_stops() {
    eprintln!("dsound stop at {:#010x} {}{:x?}: {}", s.addr, s.name, s.args, s.stop);
}
for f in hle.take_signal_failures() {
    eprintln!("dsound event {:#x}: {}", f.handle, f.error);
}
```

Without a sink at all (a test harness), use one of these instead of the
output thread (pick one; the others then return `ConsumerConflict`):

```rust
// Real time, own thread: renders the mixer and reports completions.
let _pump = hle.spawn_pump(Arc::clone(&loaded.runtime), Duration::from_millis(5), true)?;
// or deterministic, tied to the game's own calls (48 kHz at 60 DoWork/s):
hle.direct_sound().set_frames_per_do_work(Some(800))?;
// or by hand between slices:
let mut clock = dsound::AudioClock::new(48_000, Duration::from_millis(250));
hle.tick(&loaded.runtime, &mut clock, elapsed)?;
```

`do_work`, `advance_audio` and `tick` take the guest memory guard themselves:
call them from a host thread or between runner slices, never from inside an
override. Stream callbacks are guest calls, so they run at the next override
call on a guest thread (see "Runtime registration"), or from the completion
DPC where the runner installs it, as `boot` does.

## Tests

`cargo test -p dsound`. `tests/guest.rs` builds a synthetic guest (flat
memory plus a bump allocator, `testing::TestHost`) and drives everything
through `invoke` with the real addresses: ADPCM blob to `SetBufferData` to
`Play` to mixed frames (hand-decoded samples 1000, 1011, 981), `Lock` wrap
and `Unlock`, pause/resume/position, stream packets completing in order with
status, completed size and events, callbacks, flush and capacity, release
freeing, 3D panning, stored-state setters and every stop path. It also
covers, with synthetic data only (no disc bytes):

- XAudioSetEffectData: type 12 flag OR and the `pRaw == GetEffectData`
  invariant, types 4 and 10, unknown types, the index-before-read ordering
  per type, no-DirectSound and no-image errors, and a `pRaw` fault after
  the state changed.
- GetVoiceProperties on buffers and streams: inactive voices write nothing,
  the `0x5c`-byte layout, unused slots, explicit and default routing
  (stereo, 3D), `SetMixBins(NULL)`, pause, stop and flush transitions.
- GetInfo for PCM mono/stereo, Xbox ADPCM mono/stereo.
- FlushEx with flags 1, 3, 2, 4, 7 completes packets as flushed, and a
  timestamp stays a stop.
- Progress: polling `GetStatus` or `Process` collects completions without
  `DoWork`; `advance_audio` finishes a buffer and two packets with no sink;
  `set_frames_per_do_work`; `AudioClock` rounding and the stall cap.
- Notification contract: event references taken per packet and returned when
  a stream is released with packets pending; status and size are final in
  guest memory at the moment of each event and callback.

`tests/register.rs` goes through the real `runtime::Runner` and `Dispatch`:

- The installed set equals 68 literal address/argc pairs, written
  independently of `ENTRIES` and `XMO_ENTRIES`.
- Every address is called with HARNESS_EXIT as its return, against objects
  that were themselves created through the runner. Calls that return check
  ESP rising by exactly `4 + 4 * argc` and observable argument decoding: the
  Lock wrap pointers and sizes, GetCaps, GetSpeakerConfig, Set/GetEffectData
  round trip, listener position and orientation, mix-bin headroom,
  Set/GetCurrentPosition, GetStatus bits, AddRef/Release counts, packet
  status and size, the Discontinuity count, XAudioSetEffectData (type 12,
  index 9, no pOut), both GetVoiceProperties and GetInfo, FlushEx flags 1
  and 3. The documented stop paths (StopEx and FlushEx with a timestamp)
  leave the frame untouched and record their arguments.
  The test fails if any address is left unexercised.
- A completion event is delivered after the guards drop. The test's
  `Events` relocks guest memory on another thread with a timeout, and
  delivering under the guard makes it fail.
- Stream callbacks run as guest calls in order, with their three
  arguments, and EAX is restored.
- Guest memory faults are runtime FAULTs, not stops. Callbacks owed by
  packets that completed before the fault are kept and run at the next
  override call (two packets: the first completes, the second's status
  write faults). Freed objects are reused.
- Stops leave the whole stack mapping byte-identical.
- After `unregister`, every address goes to the runner's fallback
  (UnsupportedTarget) without touching the stack.
- Registering twice, registering over a foreign override, and registering
  after `unregister` are all reported, and nothing is installed.
- Event references (`PinEvents`, which also relocks memory from `reference`
  and `EventRef::signal`): a pinned event signals after the guest closed its
  handle and the pin is then dropped; pins are per packet in queue order; a
  zero-length packet retains then signals in one call; releasing a stream
  drops its pins; a sink that does not pin gets the handle signal; a failed
  `reference` never steals or drops another packet's pin; a faulting
  completion write keeps the packet and its pin and completes on retry; a
  concurrent pump and `Process` never signal a packet before it is pinned.
- Positioned sound: a stream sent to a 3D mix-in through its FX bin is
  panned by the mix-in's position and follows `SetPosition`; rolloff 0
  removes the shim's distance attenuation; doppler is counted. Halo's
  static submix (`halo_submix`): a stream given one by `SetOutputBuffer`
  lists bin `0x1f` in `GetVoiceProperties`, the unplayed submix reports
  not playing, the submix gain on `0x1f` attenuates the sound by exactly
  its millibels and the submix pans it by its position, a silent send is
  silent, and a second submix does not hear another's stream.
- Consumers: only one of output thread, render pump, `set_frames_per_do_work`
  and manual `advance_audio` may hold the mixer; dropping the holder frees it.
  A second output thread or render pump is refused, and a stale lease
  releases nothing.
- Output (`CaptureSink`): `advance_to` completes packets in order, in whole
  quanta, with status final at each event and before it returns, and the
  thread plays them; a full sink bounds the queue (512 frames rendered, 256
  dropped at a 32 ms bound) without delaying completions; one, two or four
  steps to the same logical time give identical audio and completions; the
  same guest history (a packet submitted at 32 ms, the runner's 32 ms point
  before or after it) gives identical statuses, events and audio whether
  the output thread ran freely or could not run at all; device pacing
  follows the sink's fill and rate; callbacks it completes run at the next
  override call; once halted (by hand or by `halt_when`) nothing renders,
  no status is written and nothing is signalled.
- Host-driven clock: `Hle::tick` completes packets, delivers the event and
  leaves the callback owed to the next override call. `spawn_pump` with
  `render: true` completes a packet on a sinkless mixer, and with
  `render: false` reports what an external consumer rendered, without
  rendering anything.

`tests/stream_feed.rs` runs Halo's two stream feeders on the real kernel
scheduler, the registered overrides and a logical-pacing output, with the
boot loop (`m.run(1)`, then `advance_to` the clock). A guest frame at 60 Hz
or 30 Hz, its sound update jittered within the frame, sleeps, refills and
calls `DirectSoundDoWork`. A callback-fed stream (two 20 ms 8 kHz packets,
resubmitted from the callback, as the voice streams are) starves without the
completion DPC and never with it, and the callback queue never holds more
than two. A polled stream with Halo's 16 KB 44.1 kHz stereo packets,
refilled when a status is no longer pending, never starves either way.

`tests/xwma.rs` drives the WMA boundary through the runner, with synthetic
tables and packets and the game's input callback as a guest override
serving 128-byte chunks: both retail profiles decode to the same PCM as
`wma::Decoder` directly, a reader that runs dry between packets loses no
frames (the end is only taken from the container's reader offsets), every callback gets the container's context, a read
stalled mid-packet resumes, `destroy` clears the handle word, unknown
handles are `E_INVALIDARG`, other formats are refused with `0x80040000`, and
a second registration fails closed. An ignored test decodes two real disc
streams through the boundary and compares them with `wma::decode_asf`:

```sh
H2_XBE="$PWD/disc/default.xbe" \
  cargo test --release -p dsound --test xwma -- --ignored
```

`tests/xbe_pins.rs` is ignored by default. In the real XBE it walks each of
the 68 addresses (iced-x86, following direct jumps, so the flat `jmp`
thunks reach their `CDirectSoundStream_*` bodies). It requires the
reachable `ret` immediates to be exactly `4 * argc` and the address to lie
in `DSOUND`. It also checks that the 7 words of the stream vtable at
`Layout::default().stream_vtable` (`0x417170`) are the 7 vtable entries,
and pins the six `dsound::xwma::ENTRIES` the same way (`ret 2Ch`, `4`, `4`,
`4`, `4`, `10h`):

```sh
H2_XBE="$PWD/disc/default.xbe" \
  cargo test -p dsound --test xbe_pins -- --ignored
```

## Not verified

Layouts and values taken from XDK headers rather than the binary:
`DSCAPS`, `DSSTREAMDESC` flag meanings, `DSBCAPS` bit names (only `0x10`,
`0x2000`, the `0x180000` FX-in bits and the `0x182000` mask are tied to
behaviour), `Play` flag names
(bits 0x1/0x2/0x4 are used as loop/from-start/synch; 2 and 4 are verified as
distinct tests in `CMcpxBuffer_Play`, 1 is assumed to be looping),
`GetStatus` bit names (decoded from `CMcpxBuffer_GetStatus`: 1 playing, 2
paused, 4 looping), the `Pause` mode 3 semantics, the stream status bits
`0x10000`/`0x40000`/`0x80000`, and the dry effects image's default effect
state (zeros assumed, apart from the invented `+0x14` dword; the map fields
other than `lpvStateSegment` are unread by anything found and left zero).

The packet completion rule and the pause/synch voice bits are
verified. Also not reproduced, though the binary defines them: the I3DL2
converter (`0x3838a4`) and biquad generator (`0x37a032`) behind
`XAudioSetEffectData`'s DSP words (the host reverb and filters are
approximations from public semantics instead, see "Voice effects"), the voice
level word and 3D/LFO state in `GetVoiceProperties`, hardware volume
quantisation, envelope release and timestamp scheduling for
`FlushEx`/`StopEx`, and a stream's "active" state
after its queue drains naturally (the shim keeps it active).

A static
submix's hardware state is inferred, not traced: that it passes audio
without `Play` follows from Halo never playing one, and its `GetStatus`
while a voice feeds it (the MCPX may report it playing, which would make
Halo's `0x1296aa` test treat it as busy) is not reproduced. Whether
`GetInfo` is ever called is unproven; no site was found. The `pRaw` and
default-routing facts above come from small constants read at the cited
addresses.

## Controller-speaker routing

`dsound::padroute` labels buffers and streams so a chosen sound can play on a
controller's speaker (`DirectSound::set_pad_router`). The design is in
[playstation-audio.md](../audio/playstation-audio.md).
