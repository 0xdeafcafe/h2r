//! Audio foundation for h2recomp.
//!
//! The Xbox SDK's DirectSound (and the MCPX APU behind it) is replaced at the
//! API level. Nothing here emulates the hardware. See `docs/platform/audio/audio.md`.
//!
//! Layout:
//! - [`adpcm`]: Xbox ADPCM decoder (pure, no I/O).
//! - [`format`]: wave formats and decoding of every format DirectSound takes.
//! - [`fx`]: per-voice filters, LFOs, envelopes, headroom and I3DL2 source shaping.
//! - [`reverb`]: the I3DL2-style environmental reverb behind the effects send.
//! - [`resample`]: linear sample-rate conversion.
//! - [`devices`]: picking a host output device by name (the controller speaker).
//! - [`dsound`]: buffers, streams, 3D stub: the DirectSound-shaped model.
//! - [`meter`]: peak, RMS and BS.1770 loudness of PCM (Studio's `sound.measure`, the game's `audio.meter`).
//! - [`mixer`]: software mixer rendering voices to a host buffer.
//! - [`objects`]: positioned mix-ins as spatial audio objects, and the wide frame that carries them.
//! - [`route`]: Xbox mix bins folded down to stereo.
//! - [`snap`]: the mixer's machine-snapshot section (feature `snapshot`).
//! - [`sink`]: lock-free ring, `AudioSink`, headless `NullSink`, latency-targeting `Pump`.
//! - [`voice`]: voice chat's host devices (the list; its cpal half is feature `device`).
//! - [`input`]: a microphone through cpal (feature `device`).
//! - [`output`]: the cpal device output (feature `device`).
//! - [`spatial_out`]: the AVAudioEngine output that renders objects (feature `device`, macOS).

pub mod adpcm;
pub mod devices;
pub mod dsound;
pub mod dspfx;
pub mod format;
pub mod fx;
mod hrtf;
pub mod meter;
pub mod mix_thread;
pub mod mixer;
pub mod objects;
pub mod resample;
pub mod reverb;
pub mod route;
pub mod sink;
#[cfg(feature = "snapshot")]
pub mod snap;
pub mod voice;

#[cfg(feature = "device")]
pub mod input;
#[cfg(feature = "device")]
pub mod output;
#[cfg(all(feature = "device", target_os = "macos"))]
pub mod spatial_out;

pub use dsound::{BufferId, MixIn, SoundBuffer, Stream, StreamId, VoiceOutput};
pub use format::{Codec, WaveFormat};
pub use mixer::{MixInId, MixJob, Mixer, StreamHealth, Synth};
pub use reverb::{I3dl2Listener, Reverb};
pub use sink::{AudioSink, NullSink, Pump, SinkStats};

/// Errors from the audio layer.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AudioError {
    #[error("unsupported format: {0}")]
    UnsupportedFormat(&'static str),
    #[error("data length {len} is not a multiple of the {unit}-byte {what}")]
    BadLength {
        len: usize,
        unit: usize,
        what: &'static str,
    },
    #[error("range {offset}+{len} is outside the {size}-byte buffer")]
    OutOfRange {
        offset: usize,
        len: usize,
        size: usize,
    },
    #[error("no such buffer or stream")]
    InvalidHandle,
}
