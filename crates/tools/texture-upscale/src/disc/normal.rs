//! Translate the channels sampled by the stage into a unit vector for
//! filtering. The result returns to the same channels before staging.
//! The stage still owns signed bias, exactly as with a disc image.

use serde::{Deserialize, Serialize};
use tags::PixelFormat;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Normal {
    /// Includes P8 bump once expanded through the game's own palette.
    #[default]
    Rgb,
    Rg,
    Gb,
    Blue255,
    A8L8,
    V8U8,
    G8B8,
}

impl Normal {
    pub(super) fn of(usage: u16, format: PixelFormat) -> Self {
        match format {
            PixelFormat::P8Bump => Self::Rgb,
            PixelFormat::V8U8 => Self::V8U8,
            PixelFormat::G8B8 => Self::G8B8,
            PixelFormat::A8Y8 => Self::A8L8,
            _ => match usage {
                2 | 7 => Self::Rg,
                6 => Self::Blue255,
                8 => Self::A8L8,
                9 | 10 => Self::Gb,
                _ => Self::Rgb,
            },
        }
    }

    /// The RG and GB pairs are those used by Studio's bump preview.
    /// Two-channel signed formats arrive in the byte order and expansion
    /// of gfx::convert (V8U8 as G8B8, G8B8 as R8B8).
    pub fn unpack(self, rgba: &mut [u8]) {
        if self == Self::Rgb {
            return;
        }
        let axis = |c: u8| 2.0 * f32::from(c) / 255.0 - 1.0;
        for px in rgba.as_chunks_mut::<4>().0 {
            let [r, g, b, a] = *px;
            let (x, y, alpha) = match self {
                Self::Rg | Self::Blue255 => (r, g, a),
                Self::Gb => (g, b, a),
                Self::A8L8 => (r, a, 255),
                Self::V8U8 => (r ^ 128, g ^ 128, 255),
                Self::G8B8 => (g ^ 128, r ^ 128, 255),
                Self::Rgb => unreachable!(),
            };
            let z = (1.0 - axis(x).powi(2) - axis(y).powi(2)).max(0.0).sqrt();
            *px = [x, y, ((z + 1.0) * 127.5).round() as u8, alpha];
        }
    }

    /// Restore the sampled representation, including any repeated lanes.
    pub fn pack(self, rgba: &mut [u8]) {
        if matches!(self, Self::Rgb | Self::Rg) {
            return;
        }
        for px in rgba.as_chunks_mut::<4>().0 {
            let [x, y, z, a] = *px;
            *px = match self {
                Self::Blue255 => [x, y, 255, a],
                Self::Gb => [z, x, y, a],
                Self::A8L8 => [x, x, x, y],
                Self::V8U8 => [x ^ 128, y ^ 128, x ^ 128, y ^ 128],
                Self::G8B8 => [y ^ 128, x ^ 128, x ^ 128, y ^ 128],
                Self::Rgb | Self::Rg => unreachable!(),
            };
        }
    }
}
