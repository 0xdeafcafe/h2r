use objc2_core_foundation::CGAffineTransform;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetDataSize, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};

use crate::{Picture, Result};

const PREVIEW_SIZE: usize = 320;

/// The TIFF/EXIF values accepted by VNImageRequestHandler.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Orientation {
    #[default]
    Up = 1,
    UpMirrored = 2,
    Down = 3,
    DownMirrored = 4,
    LeftMirrored = 5,
    Right = 6,
    RightMirrored = 7,
    Left = 8,
}

impl Orientation {
    pub fn from_transform(transform: CGAffineTransform) -> Result<Self> {
        let row = [transform.a, transform.b, transform.c, transform.d];
        // AVFoundation's transform maps stored pixel positions to display
        // positions. Translation just moves the oriented image into view.
        const TRANSFORMS: [([f64; 4], Orientation); 8] = [
            ([1.0, 0.0, 0.0, 1.0], Orientation::Up),
            ([-1.0, 0.0, 0.0, 1.0], Orientation::UpMirrored),
            ([-1.0, 0.0, 0.0, -1.0], Orientation::Down),
            ([1.0, 0.0, 0.0, -1.0], Orientation::DownMirrored),
            ([0.0, 1.0, 1.0, 0.0], Orientation::LeftMirrored),
            ([0.0, 1.0, -1.0, 0.0], Orientation::Right),
            ([0.0, -1.0, -1.0, 0.0], Orientation::RightMirrored),
            ([0.0, -1.0, 1.0, 0.0], Orientation::Left),
        ];
        TRANSFORMS
            .iter()
            .find(|(basis, _)| basis.iter().zip(row).all(|(a, b)| (a - b).abs() < 0.001))
            .map(|&(_, orientation)| orientation)
            .ok_or_else(|| {
                "This video has a display transform that body capture cannot use.".into()
            })
    }

    fn dimensions(self, width: usize, height: usize) -> (usize, usize) {
        match self {
            Self::Left | Self::Right | Self::LeftMirrored | Self::RightMirrored => (height, width),
            _ => (width, height),
        }
    }

    /// Convert an upright pixel back to its coordinates in the stored row.
    fn stored(self, x: usize, y: usize, width: usize, height: usize) -> (usize, usize) {
        match self {
            Self::Up => (x, y),
            Self::UpMirrored => (width - 1 - x, y),
            Self::Down => (width - 1 - x, height - 1 - y),
            Self::DownMirrored => (x, height - 1 - y),
            Self::LeftMirrored => (y, x),
            Self::Right => (y, height - 1 - x),
            Self::RightMirrored => (width - 1 - y, height - 1 - x),
            Self::Left => (width - 1 - y, x),
        }
    }
}

struct ReadLock<'a>(&'a CVPixelBuffer);

impl<'a> ReadLock<'a> {
    fn new(pixel: &'a CVPixelBuffer) -> Result<Self> {
        // SAFETY: pixel is a live CoreVideo buffer. All access under the
        // lock is read-only and the same flag is passed when unlocking.
        let result =
            unsafe { CVPixelBufferLockBaseAddress(pixel, CVPixelBufferLockFlags::ReadOnly) };
        if result != kCVReturnSuccess {
            return Err("The video picture could not be read.".into());
        }
        Ok(Self(pixel))
    }
}

impl Drop for ReadLock<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard only exists after a successful read lock.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, CVPixelBufferLockFlags::ReadOnly) };
    }
}

pub(super) fn make(pixel: &CVPixelBuffer, orientation: Orientation) -> Result<Picture> {
    if CVPixelBufferGetPixelFormatType(pixel) != kCVPixelFormatType_32BGRA {
        return Err("The video did not supply the expected colour pixels.".into());
    }
    let _lock = ReadLock::new(pixel)?;
    let width = CVPixelBufferGetWidth(pixel);
    let height = CVPixelBufferGetHeight(pixel);
    let stride = CVPixelBufferGetBytesPerRow(pixel);
    let base = CVPixelBufferGetBaseAddress(pixel).cast::<u8>();
    let span = stride
        .checked_mul(height)
        .filter(|&bytes| bytes <= isize::MAX as usize && bytes <= CVPixelBufferGetDataSize(pixel));
    let Some(span) =
        span.filter(|_| !base.is_null() && width > 0 && height > 0 && width <= stride / 4)
    else {
        return Err("The video supplied an incomplete picture.".into());
    };
    // SAFETY: this packed buffer's dimensions and span were checked above,
    // and the read lock keeps the data alive and unmodified for the copy.
    let bytes = unsafe { std::slice::from_raw_parts(base, span) };
    Ok(downsample(bytes, width, height, stride, orientation))
}

fn downsample(
    bytes: &[u8],
    width: usize,
    height: usize,
    stride: usize,
    orientation: Orientation,
) -> Picture {
    let (display_w, display_h) = orientation.dimensions(width, height);
    let scale = (PREVIEW_SIZE as f64 / display_w.max(display_h) as f64).min(1.0);
    let out_w = (display_w as f64 * scale).round().max(1.0) as usize;
    let out_h = (display_h as f64 * scale).round().max(1.0) as usize;
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for y in 0..out_h {
        let sample_y =
            (((y as f64 + 0.5) * display_h as f64 / out_h as f64) as usize).min(display_h - 1);
        for x in 0..out_w {
            let sample_x =
                (((x as f64 + 0.5) * display_w as f64 / out_w as f64) as usize).min(display_w - 1);
            let (src_x, src_y) = orientation.stored(sample_x, sample_y, width, height);
            let pos = src_y * stride + src_x * 4;
            rgba.extend_from_slice(&[bytes[pos + 2], bytes[pos + 1], bytes[pos], 255]);
        }
    }
    Picture {
        width: out_w as u32,
        height: out_h as u32,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_preview_rotates_bgra_and_skips_padding() {
        let raw = [
            1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 99, 99, 99, 99, 11, 12, 13, 0, 14, 15, 16, 0, 17,
            18, 19, 0, 99, 99, 99, 99,
        ];
        let transform = CGAffineTransform {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            tx: 2.0,
            ty: 0.0,
        };
        let orientation = Orientation::from_transform(transform).unwrap();
        let picture = downsample(&raw, 3, 2, 16, orientation);
        assert_eq!((picture.width, picture.height), (2, 3));
        assert_eq!(
            picture.rgba,
            [
                13, 12, 11, 255, 3, 2, 1, 255, 16, 15, 14, 255, 6, 5, 4, 255, 19, 18, 17, 255, 9,
                8, 7, 255,
            ],
        );
    }
}
