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
        (self.width.saturating_add(1) & !1, self.height.saturating_add(1) & !1)
    }
}
