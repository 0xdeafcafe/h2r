//! A painted picture as the game stores it: the picture document
//! ([`bitmap_edit::Document`]) through the map's own bitmap encoder
//! (`assets::encode`), at a size, a format and a mip chain the game reads.
//!
//! `bitmap-edit` knows no Halo format and `assets` knows no document. This
//! is the one place they meet; it encodes nothing itself.
//!
//! * [`write`] is the whole of an image: what its record says, and the bytes
//!   of every mip chain it stores.
//! * [`changed`] is what a stroke changed, as byte spans to write in place
//!   or send to a running game.
//! * [`write_flat`] is [`write`] for the pixels of one 2D picture, with the
//!   smaller copies of it that were painted by hand ([`Painted`]);
//!   [`smaller`] is a copy as it is made when it was not.
//! * [`shown`] reads the bytes back, so a preview has the format's own
//!   losses and the mips the game will use.
//!
//! # Pictures and kinds
//!
//! A 2D image is one picture. A cube map is six, in the order its faces are
//! stored, and a volume one a slice from the first: each the same size.
//!
//! # Colour under clear pixels
//!
//! The mips are plain averages, so what is under a clear pixel darkens the
//! edge beside it. Whether that matters is the shader's business: alpha is
//! often a mask of its own (what shines, what glows) and then the colour
//! under a 0 shows. So [`Clear::Keep`] is the default, and [`Clear::Spread`]
//! is for a picture whose alpha is what shows of it.

use assets::bitmap::{LOD_COUNT, Level, decode_bytes, texture_desc};
pub use assets::encode::Painted;
use assets::encode::{
    Dirty, PixelRect, Planes, Span, encode_lod_painted, encode_tiles, made_level,
};
use assets::write::{Reshape, made_as, reshaped, suggest_format};
use bitmap_edit::{Canvas, Document, Rect, spread_colour};
use tags::{Image, PixelFormat, TextureKind};

use crate::bumps::Table;

/// How many rings of clear pixels [`Clear::Spread`] colours: past the four
/// that share a DXT block, as far as three mips read.
pub const SPREAD: u32 = 8;

/// What is done with the colour under a picture's clear pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clear {
    /// It is stored as it is.
    #[default]
    Keep,
    /// It becomes the colour beside it ([`bitmap_edit::spread_colour`]).
    Spread,
}

/// An image to store.
#[derive(Clone, Debug)]
pub struct Output {
    /// The image as it is now: its size, format, flags and mip count.
    pub image: Image,
    /// What to change in its record: an offset and the bytes there. Empty
    /// when it keeps its size and format.
    pub record: Vec<(u32, Vec<u8>)>,
    /// The mip chains it stores, by the mip each begins at.
    pub lods: Vec<(u32, Vec<u8>)>,
}

/// The format a document's name for it means ([`crate::pixels::FORMATS`]
/// and the rest the encoder writes).
pub fn format_named(name: &str) -> Option<PixelFormat> {
    NAMES.iter().find(|(n, _)| *n == name).map(|(_, f)| *f)
}

/// The name of a format the encoder writes ([`format_named`]).
pub fn format_name(format: PixelFormat) -> Option<&'static str> {
    NAMES.iter().find(|(_, f)| *f == format).map(|(n, _)| *n)
}

const NAMES: [(&str, PixelFormat); 13] = [
    ("a8", PixelFormat::A8),
    ("y8", PixelFormat::Y8),
    ("ay8", PixelFormat::Ay8),
    ("a8y8", PixelFormat::A8Y8),
    ("rgb565", PixelFormat::Rgb565),
    ("argb1555", PixelFormat::Argb1555),
    ("argb4444", PixelFormat::Argb4444),
    ("xrgb8888", PixelFormat::Xrgb8888),
    ("argb8888", PixelFormat::Argb8888),
    ("dxt1", PixelFormat::Dxt1),
    ("dxt3", PixelFormat::Dxt3),
    ("dxt5", PixelFormat::Dxt5),
    // Directions, as numbers into the game's table of them.
    ("p8bump", PixelFormat::P8Bump),
];

/// The pictures flattened, one after another, all of one size.
struct Flat<'t> {
    width: u32,
    height: u32,
    depth: u32,
    planes: Vec<Vec<u8>>,
    /// What bumps kept as numbers point into.
    table: Option<&'t Table>,
}

impl<'t> Flat<'t> {
    fn new(image: &Image, pictures: &[&Document], clear: Clear) -> Result<Flat<'t>, String> {
        let first = pictures.first().ok_or("an image needs a picture")?;
        let (width, height) = (first.width(), first.height());
        let mut planes = Vec::with_capacity(pictures.len());
        for (i, d) in pictures.iter().enumerate() {
            if (d.width(), d.height()) != (width, height) {
                return Err(format!(
                    "picture {i} is {}x{}, the first is {width}x{height}",
                    d.width(),
                    d.height()
                ));
            }
            let mut rgba = d.composite_kept();
            if clear == Clear::Spread {
                spread_colour(width, height, &mut rgba, SPREAD).map_err(|e| e.to_string())?;
            }
            planes.push(rgba);
        }
        let depth = if image.kind == TextureKind::D3 {
            pictures.len() as u32
        } else {
            1
        };
        Ok(Flat {
            width,
            height,
            depth,
            planes,
            table: None,
        })
    }

    /// Runs `f` on the planes as the encoder takes them.
    fn with<T>(&self, f: impl FnOnce(&Planes) -> T) -> T {
        let planes: Vec<&[u8]> = self.planes.iter().map(Vec::as_slice).collect();
        f(&Planes {
            width: self.width,
            height: self.height,
            depth: self.depth,
            planes: &planes,
            palette: self.table,
        })
    }
}

/// Copy `level` of `picture` as the game's is made: its size and pixels. 0
/// is the picture.
pub fn smaller(picture: &Canvas, level: u32) -> (u32, u32, Vec<u8>) {
    made_level(picture.width(), picture.height(), &picture.to_rgba(), level)
}

/// The format to store `pictures` in when nobody says: `image`'s own when it
/// holds their alpha, or the smallest that does.
pub fn suggested(image: &Image, pictures: &[&Document]) -> Result<PixelFormat, String> {
    let flat = Flat::new(image, pictures, Clear::Keep)?;
    Ok(flat.with(|p| suggest_format(p, image.format)))
}

/// The whole of `pictures` in the place of `image`, at their size and in
/// `format` ([`suggested`] without one). The image keeps its kind, and
/// stores as many mip chains as it did, those the new size has mips for.
pub fn write(
    image: &Image,
    pictures: &[&Document],
    format: Option<PixelFormat>,
    clear: Clear,
) -> Result<Output, String> {
    Flat::new(image, pictures, clear)?.write(image, format, &[])
}

/// As [`write`], for the 2D picture `rgba` (`width` by `height`) and those
/// of its smaller copies that were `painted` by hand. One for a level the
/// image does not store is not written. Bumps are kept as numbers into
/// `table`, and whole without it.
pub fn write_flat(
    image: &Image,
    (width, height): (u32, u32),
    rgba: Vec<u8>,
    format: Option<PixelFormat>,
    painted: &[Painted],
    table: Option<&Table>,
) -> Result<Output, String> {
    if image.kind != TextureKind::D2 {
        return Err("it is not one flat picture".into());
    }
    let flat = Flat {
        width,
        height,
        depth: 1,
        planes: vec![rgba],
        table,
    };
    flat.write(image, format, painted)
}

impl Flat<'_> {
    fn write(
        &self,
        image: &Image,
        format: Option<PixelFormat>,
        painted: &[Painted],
    ) -> Result<Output, String> {
        let flat = self;
        let format = match format {
            Some(f) => made_as(f, [flat.width, flat.height], flat.table.is_some()),
            // By the pictures as they are: spreading changes no alpha.
            None => flat.with(|p| suggest_format(p, image.format)),
        };
        let same = format == image.format
            && [flat.width, flat.height]
                == [image.dimensions[0], image.dimensions[1]].map(u32::from);
        let (image, record) = if same {
            (image.clone(), Vec::new())
        } else {
            reshaped(
                image,
                Reshape {
                    width: flat.width,
                    height: flat.height,
                    format,
                },
            )
            .map_err(|e| e.to_string())?
        };
        let stored = |lod: u32| {
            let i = lod as usize;
            let had = image.lods[i].is_some() || image.wire.lod_sizes[i] != 0;
            lod == 0 || (had && lod <= u32::from(image.mip_count))
        };
        let lods = (0..LOD_COUNT)
            .filter(|lod| stored(*lod))
            .map(|lod| {
                let bytes = flat.with(|p| encode_lod_painted(&image, lod, p, painted));
                bytes.map(|b| (lod, b)).map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Output {
            image,
            record,
            lods,
        })
    }
}

/// The stored bytes that the rectangles of `dirty` change (each with the
/// number of its picture) in every mip chain `image` has, which keeps its
/// size and format. [`Document::take_dirty`] is where a picture changed.
pub fn changed(
    image: &Image,
    pictures: &[&Document],
    dirty: &[(usize, Rect)],
    clear: Clear,
) -> Result<Vec<Span>, String> {
    let flat = Flat::new(image, pictures, clear)?;
    let volume = image.kind == TextureKind::D3;
    let dirty: Vec<Dirty> = dirty
        .iter()
        .filter(|(_, r)| !r.is_empty())
        .map(|(i, r)| {
            // A painted pixel changes the colour under the clear ones near
            // it too.
            let r = match clear {
                Clear::Keep => *r,
                Clear::Spread => r.expand(SPREAD),
            };
            let r = r.intersect(Rect::new(0, 0, flat.width, flat.height));
            let (face, slice) = if volume {
                (0, *i as u32)
            } else {
                (*i as u32, 0)
            };
            Dirty {
                face,
                slice,
                rect: PixelRect::new(r.x, r.y, r.w, r.h),
            }
        })
        .collect();
    flat.with(|p| encode_tiles(image, p, &dirty))
        .map_err(|e| e.to_string())
}

/// The picture as the game reads it: every mip of the first chain, decoded.
pub fn shown(out: &Output) -> Result<Vec<Level>, String> {
    let (lod, bytes) = out.lods.first().ok_or("the image stores no mips")?;
    let desc = texture_desc(&out.image, *lod).map_err(|e| e.to_string())?;
    decode_bytes(&desc, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "picture_output_tests.rs"]
mod tests;
