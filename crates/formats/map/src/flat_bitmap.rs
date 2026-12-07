//! An invented Halo 2 `bitm`: one linear A8R8G8B8 image with named
//! sequences and sprites, for fixtures that need a bitmap tag without a
//! game's data. The layout is the retail one (header `0x4c`, image `0x74`,
//! sequence `0x3c`, sprite `0x20`, as `tags::schema`): the pixel bytes are
//! LOD 0's resource, rounded up to 128 bytes, and the image's runtime ID is
//! the tag's own datum.

use crate::build::{Block, RawId, RawRef};
use crate::converted::{Converted, SELF_ID};
use crate::{Error, FourCC, Result};

const HEADER_LEN: usize = 0x4c;
const IMAGE_LEN: usize = 0x74;
const SEQUENCE_LEN: usize = 0x3c;
const SPRITE_LEN: usize = 0x20;
/// Pixel format 11, A8R8G8B8.
const A8R8G8B8: u16 = 11;
/// Linear (`0x10`) and power-of-two (`0x01`) layout, plus `0x200`: the
/// pixels are a resource the texture cache loads.
const FLAGS: u16 = 0x11 | 0x200;
/// LOD sizes are rounded up to this.
const LOD_ALIGN: usize = 128;
/// Raw resource alignment of a bitmap's pixels.
const RAW_ALIGN: u32 = 0x200;

/// One sprite of a sequence: its image, bounds and registration point.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    /// Index of the image the sprite crops.
    pub image: u16,
    /// Left, right, top, bottom, as fractions of the image.
    pub bounds: [f32; 4],
    /// Registration point.
    pub registration: [f32; 2],
}

/// A named run of images with its sprites.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    /// The sequence's name (at most 31 bytes are kept).
    pub name: String,
    /// First image of the run.
    pub first_image: u16,
    /// Images in the run.
    pub image_count: u16,
    /// The run's sprites.
    pub sprites: Vec<Sprite>,
}

/// An invented bitmap: one A8R8G8B8 image of `size` and its sequences.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatBitmap {
    /// Bitmap type word (`4`: interface bitmap).
    pub kind: u16,
    /// Image width and height; both powers of two.
    pub size: (u16, u16),
    /// The sequences.
    pub sequences: Vec<Sequence>,
    /// The pixels, B, G, R, A per texel, rows tight (`width * height * 4`).
    pub pixels: Vec<u8>,
}

impl FlatBitmap {
    /// The `bitm` tag, ready to [`Converted::install`].
    pub fn convert(&self) -> Result<Converted> {
        let (w, h) = self.size;
        if !w.is_power_of_two() || !h.is_power_of_two() {
            return Err(Error::Invalid("flat bitmap size is not a power of two"));
        }
        let layout = usize::from(w) * usize::from(h) * 4;
        if self.pixels.len() < layout {
            return Err(Error::Invalid("flat bitmap pixels are shorter than its layout"));
        }
        let lod = layout.next_multiple_of(LOD_ALIGN);

        let mut root = Block::zeroed(HEADER_LEN);
        root.put_u16(0, self.kind).put_u16(0x18, w).put_u16(0x1a, h);

        let mut sequences = Block::zeroed(self.sequences.len() * SEQUENCE_LEN);
        for (i, s) in self.sequences.iter().enumerate() {
            let at = i * SEQUENCE_LEN;
            let name = s.name.as_bytes();
            let n = name.len().min(31);
            sequences.bytes[at..at + n].copy_from_slice(&name[..n]);
            sequences
                .put_u16(at + 0x20, s.first_image)
                .put_u16(at + 0x22, s.image_count);
            let mut sprites = Block::zeroed(s.sprites.len() * SPRITE_LEN);
            for (j, p) in s.sprites.iter().enumerate() {
                let at = j * SPRITE_LEN;
                sprites.put_u16(at, p.image);
                for (k, v) in p.bounds.iter().chain(&p.registration).enumerate() {
                    sprites.put_f32(at + 8 + 4 * k, *v);
                }
            }
            sequences.block(at as u32 + 0x34, s.sprites.len() as u32, sprites);
        }
        root.block(0x3c, self.sequences.len() as u32, sequences);

        let mut image = Block::zeroed(IMAGE_LEN);
        image
            .put_u32(0, FourCC(*b"bitm").as_u32())
            .put_u16(4, w)
            .put_u16(6, h)
            .put_u16(0xc, A8R8G8B8)
            .put_u16(0xe, FLAGS)
            .put_u32(0x34, lod as u32);
        image.bytes[8] = 1;
        for at in [0x20, 0x24, 0x28, 0x2c, 0x30] {
            image.put_u32(at, u32::MAX);
        }
        image.tag_id(0x4c, SELF_ID);
        image.raw(0x1c, RawRef::Local(RawId(0)));
        root.block(0x44, 1, image);

        let mut px = self.pixels[..layout].to_vec();
        px.resize(lod, 0);
        Ok(Converted {
            group: FourCC(*b"bitm"),
            root,
            raw: vec![(px, RAW_ALIGN)],
        })
    }
}
