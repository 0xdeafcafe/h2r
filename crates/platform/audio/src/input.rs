//! A microphone through `cpal` (CoreAudio on macOS), for a recorder: every
//! block it hears, whole, at the device's own rate. The devices there are to
//! choose from are [`crate::voice::HostDevices`]'s.
//!
//! The device is opened on a thread of its own, which holds the stream until
//! the [`Microphone`] goes. The callback only copies its block and sends it,
//! so a caller that is slow to ask loses nothing.
//!
//! macOS asks the person before a program first hears a microphone. Until
//! they allow it the stream runs and every sample is 0.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};

use cpal::{
    FromSample, Sample, SampleFormat, SizedSample, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

/// What a microphone is heard at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    /// 1 or 2: of a device with more, the first two.
    pub channels: usize,
}

#[derive(Default)]
struct Shared {
    format: OnceLock<Result<Format, String>>,
    /// Why the stream ended by itself.
    lost: OnceLock<String>,
    /// How long ago the last block was heard when it came, microseconds.
    late: AtomicU64,
}

/// An open microphone. Dropping it closes the device.
pub struct Microphone {
    shared: Arc<Shared>,
    blocks: mpsc::Receiver<Vec<f32>>,
    _open: mpsc::Sender<()>,
}

impl Microphone {
    /// Opens the device with host id `id` ([`crate::voice::Device::id`]), or
    /// the system's own choice. [`Self::format`] says how that went.
    pub fn open(id: Option<&str>) -> Self {
        let shared = Arc::<Shared>::default();
        let (blocks_in, blocks) = mpsc::channel();
        let (open, closed) = mpsc::channel::<()>();
        let (id, theirs) = (id.map(str::to_owned), shared.clone());
        let spawned = std::thread::Builder::new()
            .name("microphone".into())
            .spawn(move || match listen(id.as_deref(), &theirs, blocks_in) {
                // Until the Microphone goes.
                Ok(_stream) => drop(closed.recv()),
                Err(why) => {
                    // One that opened and would not start is lost.
                    if let Err(Err(why)) = theirs.format.set(Err(why)) {
                        let _ = theirs.lost.set(why);
                    }
                }
            });
        if let Err(e) = spawned {
            let _ = shared.format.set(Err(e.to_string()));
        }
        Self {
            shared,
            blocks,
            _open: open,
        }
    }

    /// What it is heard at, or why it could not be opened; `None` until
    /// either is known.
    pub fn format(&self) -> Option<Result<Format, String>> {
        self.shared.format.get().cloned()
    }

    /// All it has heard since the last time, interleaved.
    pub fn heard(&mut self) -> Vec<f32> {
        self.blocks.try_iter().flatten().collect()
    }

    /// How late a sound is when it gets here, as the driver says.
    pub fn late_ms(&self) -> f64 {
        self.shared.late.load(Ordering::Relaxed) as f64 / 1000.0
    }

    /// Why it hears nothing any more: it was unplugged, say.
    pub fn lost(&self) -> Option<String> {
        self.shared.lost.get().cloned()
    }
}

fn listen(id: Option<&str>, shared: &Arc<Shared>, blocks: mpsc::Sender<Vec<f32>>) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = match id {
        None => host.default_input_device().ok_or("this computer has no microphone")?,
        Some(id) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.id().is_ok_and(|i| i.to_string() == id))
            .ok_or("that microphone is not there any more")?,
    };
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let sample = config.sample_format();
    let config: cpal::StreamConfig = config.into();
    let format = Format {
        rate: config.sample_rate,
        channels: usize::from(config.channels).clamp(1, 2),
    };
    let stream = match sample {
        SampleFormat::F32 => build::<f32>(&device, config, shared, blocks),
        SampleFormat::I16 => build::<i16>(&device, config, shared, blocks),
        SampleFormat::I32 => build::<i32>(&device, config, shared, blocks),
        SampleFormat::U16 => build::<u16>(&device, config, shared, blocks),
        other => Err(format!("its samples are {other}, which are not read")),
    }?;
    // Known before the first block comes.
    let _ = shared.format.set(Ok(format));
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: &Arc<Shared>,
    blocks: mpsc::Sender<Vec<f32>>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let (heard, lost) = (shared.clone(), shared.clone());
    device
        .build_input_stream(
            config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let ts = info.timestamp();
                let late = ts.callback.duration_since(ts.capture).as_micros() as u64;
                heard.late.store(late, Ordering::Relaxed);
                // Nobody is there to hear it once the Microphone has gone.
                let _ = blocks.send(first_two(data, channels));
            },
            move |e| {
                if crate::output::fatal_stream_error(e.kind()) {
                    let _ = lost.lost.set(e.to_string());
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// The first two of `channels` channels, or the one there is.
fn first_two<T>(data: &[T], channels: usize) -> Vec<f32>
where
    T: Sample,
    f32: FromSample<T>,
{
    let kept = channels.min(2);
    data.chunks_exact(channels)
        .flat_map(|frame| &frame[..kept])
        .map(|s| f32::from_sample(*s))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_of_many_channels_is_heard_on_its_first_two() {
        assert_eq!(first_two(&[0.1f32, 0.2, 0.3, 0.4], 1), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(first_two(&[0.1f32, 0.2, 0.3, 0.4], 2), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(first_two(&[0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6], 3), [0.1, 0.2, 0.4, 0.5]);
        assert_eq!(first_two(&[16_384i16, -32_768], 1), [0.5, -1.0]);
    }
}
