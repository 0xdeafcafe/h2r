//! Guest-facing DirectSound for h2recomp.
//!
//! The Xbox DirectSound that Halo 2 links statically is replaced at the API
//! level: guest calls (stdcall, stack arguments) land on [`DirectSound`],
//! which reads and writes guest memory through the [`Host`] trait and drives
//! `audio::Mixer`. Only [`register`] knows about the runtime crate; the rest
//! is runtime-neutral. See `docs/platform/dsound/dsound.md`.
//!
//! - [`host`]: guest memory and event/callback abstractions.
//! - [`abi`]: constants and guest structure layouts.
//! - [`state`]: the object model and every API implementation.
//! - [`overrides`]: address table and dispatcher for the override layer.
//! - [`mixbins`]: a voice's mix-bin list and per-bin volumes, as the library keeps them.
//! - [`register`]: installs [`overrides`] into a runtime `Dispatch`.
//! - [`padroute`]: recognising sounds by their bytes and routing chosen ones to a controller speaker.
//! - [`output`]: the output thread, the one consumer that takes the mixer to a sink.
//! - [`timing`]: the output thread's lock-wait, prepare and completion windows.
//! - [`testing`]: a synthetic guest memory for tests.
//! - [`voice_rings`]: the XHV per-port voice effects: remote voice into the headset rings.
//! - [`xwma`]: the native WMA decoder at the game's codec boundary (`0x38a0c5`).

pub mod abi;
pub mod host;
pub mod mixbins;
pub mod output;
pub mod overrides;
pub mod padroute;
pub mod register;
pub mod state;
pub mod testing;
pub mod timing;
pub mod voice_rings;
pub mod xwma;

pub use host::{EventSink, GuestMemory, Host, MemFault, StreamCallback};
pub use output::{
    Output, OutputConfig, OutputStats, Pacing, Playout, PlayoutStats, SideOpener, SideOutput, SideStats,
    Speed, SpeedMeter,
};
pub use register::{
    EventRef, Events, Hle, Pump, RegisterError, Registration, register, unregister,
};
pub use state::{
    AudioClock, Consumer, ConsumerConflict, DirectSound, EffectDesc, Layout, Lease, R, Stop,
};
