//! Write SDR MP4 files from rendered frames and a stereo sound track.

/// Number of stereo sample frames per second.
pub const SAMPLE_RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Codec {
    #[default]
    H264,
    Hevc,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Quick,
    #[default]
    Best,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Rgba,
    Bgra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub pixels: Pixels,
    pub codec: Codec,
    pub quality: Quality,
    pub sound: bool,
}

impl Settings {
    pub fn encoded_size(self) -> (u32, u32) {
        (
            self.width.saturating_add(1) & !1,
            self.height.saturating_add(1) & !1,
        )
    }
}

#[cfg(feature = "encode")]
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

#[cfg(feature = "encode")]
use anyhow::Context;
use anyhow::{Result, ensure};
#[cfg(feature = "encode")]
use tempfile::{TempDir, TempPath};

#[cfg(all(feature = "encode", not(target_os = "macos")))]
#[path = "ffmpeg.rs"]
mod backend;
#[cfg(all(feature = "encode", target_os = "macos"))]
#[path = "mac.rs"]
mod backend;
mod mix;

pub use mix::{AudioClip, AudioKind, Stereo, mix};

impl Settings {
    pub fn validate(self) -> Result<()> {
        let (long, short) = (self.width.max(self.height), self.width.min(self.height));
        ensure!(
            short > 0 && short <= 2160 && long <= 3840,
            "Picture size must fit within 3840 × 2160 or its portrait rotation."
        );
        ensure!(
            matches!(self.fps, 30 | 60),
            "Choose 30 or 60 frames a second."
        );
        Ok(())
    }

    pub fn samples_per_frame(self) -> usize {
        if self.sound && self.fps != 0 {
            (SAMPLE_RATE / self.fps) as usize
        } else {
            0
        }
    }

    /// Bits a second of the picture.
    pub fn bitrate(self) -> u32 {
        let (width, height) = self.encoded_size();
        let bits_per_pixel = match (self.quality, self.codec) {
            (Quality::Quick, Codec::H264) => 0.13,
            (Quality::Best, Codec::H264) => 0.30,
            (Quality::Quick, Codec::Hevc) => 0.09,
            (Quality::Best, Codec::Hevc) => 0.19,
        };
        (f64::from(width) * f64::from(height) * f64::from(self.fps) * bits_per_pixel)
            .clamp(128_000.0, 100_000_000.0) as u32
    }
}

const RUNNING: u8 = 0;
const STOPPED: u8 = 1;
#[cfg_attr(not(feature = "encode"), allow(dead_code))]
const PUBLISHING: u8 = 2;

/// A cancellation handle for a single export. Stop and publication are mutually exclusive.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicU8>);

impl Stop {
    /// Returns true if the job is stopped or has a stop request pending.
    pub fn request(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, STOPPED, Ordering::AcqRel, Ordering::Acquire)
            != Err(PUBLISHING)
    }

    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire) == STOPPED
    }

    pub fn check(&self) -> Result<()> {
        ensure!(!self.requested(), "Video export stopped.");
        Ok(())
    }

    #[cfg(feature = "encode")]
    fn publish(&self) -> Result<()> {
        ensure!(
            self.0
                .compare_exchange(RUNNING, PUBLISHING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "Video export stopped or already published."
        );
        Ok(())
    }
}

#[cfg(feature = "encode")]
/// A writer used entirely on its owning thread. Dropping it discards unfinished output.
pub struct Encoder {
    // Drop the writer before removing its working directory.
    backend: backend::Writer,
    scratch: TempDir,
    output: PathBuf,
    settings: Settings,
    stop: Stop,
    frames: u64,
    failed: bool,
}

#[cfg(feature = "encode")]
impl Encoder {
    pub fn open(path: &Path, settings: Settings, stop: Stop) -> Result<Self> {
        settings.validate()?;
        stop.check()?;
        ensure!(path.file_name().is_some(), "Choose a name for the video.");
        let output = std::path::absolute(path)?;
        if let Err(error) = output.symlink_metadata() {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(error).with_context(|| format!("Checking {}", output.display()));
            }
        } else {
            anyhow::bail!("A file already exists at {}.", output.display());
        }
        let parent = output.parent().context("Choose a folder for the video.")?;
        let scratch = tempfile::Builder::new()
            .prefix(".video-part-")
            .tempdir_in(parent)
            .with_context(|| format!("Preparing the video in {}", parent.display()))?;
        let backend = backend::Writer::open(scratch.path(), settings)?;
        Ok(Self {
            backend,
            scratch,
            output,
            settings,
            stop,
            frames: 0,
            failed: false,
        })
    }

    /// Append one picture and the exact number of audio samples for its interval.
    pub fn push(&mut self, pixels: &[u8], audio: &[Stereo]) -> Result<()> {
        self.stop.check()?;
        ensure!(!self.failed, "The video encoder has already failed.");
        let bytes = self.settings.width as usize * self.settings.height as usize * 4;
        ensure!(
            pixels.len() == bytes,
            "The picture has the wrong number of pixels."
        );
        ensure!(
            audio.len() == self.settings.samples_per_frame(),
            "The sound does not cover this picture's time interval."
        );
        ensure!(
            audio.iter().flatten().all(|sample| sample.abs() <= 1.0),
            "Sound samples must be finite and between −1 and 1."
        );
        let result = self.backend.push(self.frames, pixels, audio, &self.stop);
        self.failed = result.is_err();
        result?;
        self.frames += 1;
        Ok(())
    }

    /// Finalise the container and publish it. Returns its actual size in bytes.
    pub fn finish(mut self) -> Result<u64> {
        self.stop.check()?;
        ensure!(!self.failed, "The video encoder has already failed.");
        ensure!(self.frames != 0, "The video has no pictures.");
        let staged = self
            .backend
            .finish(self.scratch.path(), self.frames, &self.stop)?;
        let bytes = staged.metadata()?.len();
        ensure!(bytes != 0, "The encoder produced an empty video.");
        let staged = TempPath::try_from_path(staged)?;
        self.stop.publish()?;
        staged
            .persist_noclobber(&self.output)
            .with_context(|| format!("Saving {}", self.output.display()))?;
        Ok(bytes)
    }
}
