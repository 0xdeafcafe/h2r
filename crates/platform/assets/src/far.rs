//! The small copy a map keeps of a picture for far away
//! (docs/formats/tags/low-detail-region.md), made of the picture's own
//! pixels: which of its smaller sizes that is, and its bytes. The game draws
//! it until the picture's first size is read.

use tags::{Image, PixelFormat, TextureKind};

use crate::Result;
use crate::bitmap::texture_desc;
use crate::encode::{Painted, Planes, encode_lod, made_level, writable};
use crate::write::{compressed, format_id};

/// Where an image's record says what its small copy is ([`Shape`]).
pub const SHAPE: usize = tags::bitmap_grow::at::LOW_DETAIL.start + 8;

/// What a small copy is, as an image's record says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The wire id of its format, which may be another than the image's.
    pub format: u16,
    pub size: [u16; 2],
}

impl Shape {
    /// The small copy `image` has in the map.
    pub fn of(image: &Image) -> Shape {
        let wire = &image.wire;
        Shape {
            format: wire.low_detail_format.0,
            size: [wire.low_detail_width, wire.low_detail_height],
        }
    }

    /// The words at [`SHAPE`].
    pub fn words(self) -> Vec<u8> {
        let [w, h] = self.size;
        [self.format, w, h].map(u16::to_le_bytes).concat()
    }
}

/// A small copy as the map keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Far {
    pub bytes: Vec<u8>,
    pub shape: Shape,
}

/// Which smaller size of a picture of `size` takes the place of a small copy
/// of `had`: the first that is no larger.
pub fn level_for((width, height): (u32, u32), had: [u32; 2]) -> u32 {
    let most = had[0].max(had[1]).max(1);
    (0u32..32)
        .find(|&n| (width >> n).max(height >> n) <= most)
        .unwrap_or(0)
}

/// `image` kept in the format of wire id `format`, or in its own when that
/// is not one a picture of `planes` is written in.
fn kept_in(image: &Image, format: u16, planes: &Planes) -> Image {
    let mut out = image.clone();
    let asked = PixelFormat::from(format);
    if writable(asked) || asked == PixelFormat::P8Bump && planes.palette.is_some() {
        out.format = asked;
    }
    out.wire.format.0 = format_id(out.format).unwrap_or(image.wire.format.0);
    let stored = match out.format {
        f if compressed(f) => 2,
        PixelFormat::P8Bump => 4 | 8,
        _ => 8,
    };
    out.wire.flags.0 = out.wire.flags.0 & !(2 | 4 | 8) | stored;
    out.mip_count = 0;
    out
}

/// The small copy of `planes`, a picture kept as `image` is, that takes the
/// place of the one that is `had` and takes `room` bytes at most: a smaller
/// size where the first is too large. A size that was `painted` by hand is
/// that one. `None` for an image that can have none: one kept in rows, or a
/// volume.
pub fn far_copy(
    image: &Image,
    planes: &Planes,
    painted: &[Painted],
    had: Shape,
    room: u32,
) -> Result<Option<Far>> {
    if image.is_linear() || image.kind == TextureKind::D3 {
        return Ok(None);
    }
    let mut small = kept_in(image, had.format, planes);
    let (width, height) = (planes.width, planes.height);
    for level in level_for((width, height), had.size.map(u32::from))..32 {
        let by_hand = painted.iter().find(|p| p.level == level);
        let made: Vec<(u32, u32, Vec<u8>)> = match by_hand {
            Some(p) if planes.planes.len() == 1 => vec![(p.width, p.height, p.rgba.to_vec())],
            _ => {
                let each = planes.planes.iter();
                each.map(|rgba| made_level(width, height, rgba, level))
                    .collect()
            }
        };
        let Some(&(w, h, _)) = made.first() else {
            return Ok(None);
        };
        // A side is a u16 in the image, and no larger here.
        let size = [w as u16, h as u16];
        small.dimensions = [size[0], size[1], image.dimensions[2]];
        let takes = texture_desc(&small, 0)?.layout()?.total_size;
        if takes <= room as usize {
            let refs: Vec<&[u8]> = made.iter().map(|(_, _, rgba)| rgba.as_slice()).collect();
            let planes = Planes {
                width: w,
                height: h,
                depth: 1,
                planes: &refs,
                palette: planes.palette,
            };
            let mut bytes = encode_lod(&small, 0, &planes)?;
            bytes.truncate(takes);
            let shape = Shape {
                format: small.wire.format.0,
                size,
            };
            return Ok(Some(Far { bytes, shape }));
        }
        if (w, h) == (1, 1) {
            break;
        }
    }
    Ok(None)
}
