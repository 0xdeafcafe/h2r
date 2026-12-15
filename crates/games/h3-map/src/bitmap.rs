//! Halo 3 bitmaps: the `bitm` tag, where each image's pixels are in the
//! resource pages, and the pixels as levels of plain rows.
//!
//! - [`Bitmap::read`] takes a typed `bitm` ([`crate::tag::Tag`]).
//! - [`Bitmap::locate`] follows an image's hardware texture datum through
//!   `zone` and `play` to the pages its pixels are in.
//! - [`Image::levels`] untiles ([`crate::xenos`]) and fixes the byte order of
//!   one image's pixels, giving [`Level`]s in the formats' usual little-endian
//!   layout: DXT blocks as a PC file holds them, texels as the Xbox's own
//!   formats hold them.
//! - [`Level::to_rgba8`] decodes a level to RGBA8.
//! - [`read_levels`] does all of it for one image of a map set;
//!   [`fetch_levels`] does its map side only (finding and inflating the
//!   pages), leaving [`Fetched::levels`] to untile on another thread.
//!
//! `docs/games/h3/bitmaps.md` has the layout and its evidence.

use std::io::{Read, Seek};
use std::sync::Arc;

use crate::resource::{MapSet, Play, Zone};
use crate::tag::{Struct, Tag};
use crate::xenos::{self, Shape};
use crate::{Error, Result, TagId};

/// `more_flags` bit: the image's pixels are one of an interleaved texture's.
pub const MORE_INTERLEAVED: u8 = 0x40;

/// `more_flags` bit: each linear row starts on a 32-block boundary
/// (`xbox360_pitch_memory_spacing`). The last row can end at its last pixel.
pub const MORE_PITCH: u8 = 0x02;

/// `more_flags` bit: the pixels are a tiled surface.
pub const MORE_TILED: u8 = 0x08;

/// Halo 3's pixel formats (the `bitm` image `format` enum).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// 8-bit alpha.
    A8,
    /// 8-bit luminance.
    Y8,
    /// 8-bit intensity, replicated to alpha too.
    Ay8,
    /// 8-bit alpha, 8-bit luminance.
    A8Y8,
    /// 8-bit red.
    R8,
    /// 5:6:5.
    R5G6B5,
    /// 1:5:5:5.
    A1R5G5B5,
    /// 4:4:4:4.
    A4R4G4B4,
    /// 4:4:4:4, for fonts.
    A4R4G4B4Font,
    /// 8:8:8:8, alpha unused.
    X8R8G8B8,
    /// 8:8:8:8.
    A8R8G8B8,
    /// BC1.
    Dxt1,
    /// BC2.
    Dxt3,
    /// BC3.
    Dxt5,
    /// Two signed bytes.
    V8U8,
    /// Two bytes.
    G8B8,
    /// Four 32-bit floats.
    AbgrFp32,
    /// Four half floats.
    AbgrFp16,
    /// Four signed bytes.
    Q8W8V8U8,
    /// 2:10:10:10.
    A2R10G10B10,
    /// Four 16-bit integers.
    A16B16G16R16,
    /// Two signed 16-bit integers.
    V16U16,
    /// 4-bit alpha blocks (BC2's alpha half).
    Dxt3A,
    /// 8-bit blocks (BC4).
    Dxt5A,
    /// Four 1-bit alpha planes in 4-bit blocks.
    Dxt3A1111,
    /// Two BC4 blocks: BC5.
    Dxn,
    /// The 360's two-channel BC1 (8-bit endpoints).
    Ctx1,
    /// `Dxt3A` read as alpha.
    Dxt3AAlpha,
    /// `Dxt3A` read as luminance.
    Dxt3AMono,
    /// `Dxt5A` read as alpha.
    Dxt5AAlpha,
    /// `Dxt5A` read as luminance.
    Dxt5AMono,
    /// BC5: luminance, then alpha.
    DxnMonoAlpha,
}

impl Format {
    /// The format with this `bitm` enum value.
    pub fn from_raw(v: i64) -> Option<Self> {
        Some(match v {
            0 => Self::A8,
            1 => Self::Y8,
            2 => Self::Ay8,
            3 => Self::A8Y8,
            4 => Self::R8,
            6 => Self::R5G6B5,
            8 => Self::A1R5G5B5,
            9 => Self::A4R4G4B4,
            10 => Self::X8R8G8B8,
            11 => Self::A8R8G8B8,
            14 => Self::Dxt1,
            15 => Self::Dxt3,
            16 => Self::Dxt5,
            17 => Self::A4R4G4B4Font,
            22 => Self::V8U8,
            23 => Self::G8B8,
            24 => Self::AbgrFp32,
            25 => Self::AbgrFp16,
            26 => Self::Q8W8V8U8,
            27 => Self::A2R10G10B10,
            28 => Self::A16B16G16R16,
            29 => Self::V16U16,
            30 => Self::Dxt3A,
            31 => Self::Dxt5A,
            32 => Self::Dxt3A1111,
            33 => Self::Dxn,
            34 => Self::Ctx1,
            35 => Self::Dxt3AAlpha,
            36 => Self::Dxt3AMono,
            37 => Self::Dxt5AAlpha,
            38 => Self::Dxt5AMono,
            39 => Self::DxnMonoAlpha,
            _ => return None,
        })
    }

    /// The enum value.
    pub fn raw(self) -> u16 {
        match self {
            Self::A8 => 0,
            Self::Y8 => 1,
            Self::Ay8 => 2,
            Self::A8Y8 => 3,
            Self::R8 => 4,
            Self::R5G6B5 => 6,
            Self::A1R5G5B5 => 8,
            Self::A4R4G4B4 => 9,
            Self::X8R8G8B8 => 10,
            Self::A8R8G8B8 => 11,
            Self::Dxt1 => 14,
            Self::Dxt3 => 15,
            Self::Dxt5 => 16,
            Self::A4R4G4B4Font => 17,
            Self::V8U8 => 22,
            Self::G8B8 => 23,
            Self::AbgrFp32 => 24,
            Self::AbgrFp16 => 25,
            Self::Q8W8V8U8 => 26,
            Self::A2R10G10B10 => 27,
            Self::A16B16G16R16 => 28,
            Self::V16U16 => 29,
            Self::Dxt3A => 30,
            Self::Dxt5A => 31,
            Self::Dxt3A1111 => 32,
            Self::Dxn => 33,
            Self::Ctx1 => 34,
            Self::Dxt3AAlpha => 35,
            Self::Dxt3AMono => 36,
            Self::Dxt5AAlpha => 37,
            Self::Dxt5AMono => 38,
            Self::DxnMonoAlpha => 39,
        }
    }

    /// The format's name as the tag definition spells it.
    pub fn name(self) -> &'static str {
        match self {
            Self::A8 => "a8",
            Self::Y8 => "y8",
            Self::Ay8 => "ay8",
            Self::A8Y8 => "a8y8",
            Self::R8 => "r8",
            Self::R5G6B5 => "r5g6b5",
            Self::A1R5G5B5 => "a1r5g5b5",
            Self::A4R4G4B4 => "a4r4g4b4",
            Self::A4R4G4B4Font => "a4r4g4b4_font",
            Self::X8R8G8B8 => "x8r8g8b8",
            Self::A8R8G8B8 => "a8r8g8b8",
            Self::Dxt1 => "dxt1",
            Self::Dxt3 => "dxt3",
            Self::Dxt5 => "dxt5",
            Self::V8U8 => "v8u8",
            Self::G8B8 => "g8b8",
            Self::AbgrFp32 => "abgrfp32",
            Self::AbgrFp16 => "abgrfp16",
            Self::Q8W8V8U8 => "q8w8v8u8",
            Self::A2R10G10B10 => "a2r10g10b10",
            Self::A16B16G16R16 => "a16b16g16r16",
            Self::V16U16 => "v16u16",
            Self::Dxt3A => "dxt3a",
            Self::Dxt5A => "dxt5a",
            Self::Dxt3A1111 => "dxt3a_1111",
            Self::Dxn => "dxn",
            Self::Ctx1 => "ctx1",
            Self::Dxt3AAlpha => "dxt3a_alpha",
            Self::Dxt3AMono => "dxt3a_mono",
            Self::Dxt5AAlpha => "dxt5a_alpha",
            Self::Dxt5AMono => "dxt5a_mono",
            Self::DxnMonoAlpha => "dxn_mono_alpha",
        }
    }

    /// Whether the format is blocks of 4 x 4 texels.
    pub fn is_block(self) -> bool {
        self.shape().block == 4
    }

    /// Texels per block edge and bytes per block (one texel is a block for an
    /// uncompressed format).
    pub fn shape(self) -> Shape {
        let (block, bytes) = match self {
            Self::A8 | Self::Y8 | Self::Ay8 | Self::R8 => (1, 1),
            Self::A8Y8 | Self::R5G6B5 | Self::A1R5G5B5 | Self::A4R4G4B4 | Self::A4R4G4B4Font | Self::V8U8 | Self::G8B8 => (1, 2),
            Self::X8R8G8B8 | Self::A8R8G8B8 | Self::Q8W8V8U8 | Self::A2R10G10B10 | Self::V16U16 => (1, 4),
            Self::AbgrFp16 | Self::A16B16G16R16 => (1, 8),
            Self::AbgrFp32 => (1, 16),
            Self::Dxt1 | Self::Ctx1 | Self::Dxt3A | Self::Dxt5A | Self::Dxt3A1111 | Self::Dxt3AAlpha | Self::Dxt3AMono | Self::Dxt5AAlpha | Self::Dxt5AMono => (4, 8),
            Self::Dxt3 | Self::Dxt5 | Self::Dxn | Self::DxnMonoAlpha => (4, 16),
        };
        Shape { block, bytes }
    }
}

/// An image's type (`bitm` image `type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A 2D texture.
    D2,
    /// A volume.
    D3,
    /// A cube map: six faces.
    Cube,
    /// An array of 2D textures; `depth` slices.
    Array,
}

impl Kind {
    /// The enum value.
    pub fn raw(self) -> u16 {
        match self {
            Self::D2 => 0,
            Self::D3 => 1,
            Self::Cube => 2,
            Self::Array => 3,
        }
    }
}

/// One image of a bitmap: the fields of the `bitm` bitmaps element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Depth: slices of an array, 1 otherwise.
    pub depth: u32,
    /// Type.
    pub kind: Kind,
    /// Format.
    pub format: Format,
    /// The element's `more_flags` byte.
    pub more_flags: u8,
    /// The element's `curve` (0 unknown, 1 `xrgb_gamma_about_2_0`,
    /// 2 `gamma_2_0`, 3 linear, 4 `offset_log`, 5 sRGB): the colour curve
    /// the texture fetch reads it through.
    pub curve: u8,
    /// The element's `flags` word.
    pub flags: u16,
    /// Mip levels below the base.
    pub mip_count: u32,
    /// The image's place in the bitmap's data before it was split into one
    /// resource per image: running sum of earlier images' sizes. Not an offset
    /// into the image's own resource.
    pub low_offset: u32,
    /// Size of the low resolution pixels (not trusted: some are negative, and
    /// many images with pixels record 0).
    pub low_size: i32,
    /// The same for the high resolution pixels (0 on every Guardian image).
    pub high_offset: u32,
    /// Size of the high resolution pixels; 0 when there are none.
    pub high_size: u32,
    /// The interleaved texture index and the image's place in it.
    pub interleaved: (i8, i8),
}

/// A sprite of a sequence.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    /// The image it is on.
    pub image: i16,
    /// Left, right, top, bottom.
    pub bounds: [f32; 4],
    /// The registration point.
    pub registration: [f32; 2],
}

/// A sequence: a run of images, and sprites.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    /// Name.
    pub name: String,
    /// First image.
    pub first_image: i16,
    /// Image count.
    pub image_count: i16,
    /// Sprites.
    pub sprites: Vec<Sprite>,
}

/// A `bitm` tag: its header values the conversion uses, its images, and the
/// hardware texture datums that name their resources.
#[derive(Clone, Debug, PartialEq)]
pub struct Bitmap {
    /// The tag's usage enum value.
    pub usage: u32,
    /// The tag's `flags` word.
    pub flags: u16,
    /// Sequences (the generated ones; `manual_sequences` is the source).
    pub sequences: Vec<Sequence>,
    /// Images.
    pub images: Vec<Image>,
    /// `hardware_textures`: one resource datum per image, or none.
    pub hardware: Vec<u32>,
    /// `interleaved_hardware_textures`: one resource datum per pair of images.
    pub interleaved: Vec<u32>,
}

fn invalid(what: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("bitmap: {what}"))
}

fn field(s: &Struct, name: &str) -> Result<i64> {
    s.int(name).ok_or_else(|| invalid(format!("no field {name}")))
}

fn word(s: &Struct, name: &str) -> Result<u32> {
    u32::try_from(field(s, name)?).map_err(|_| invalid(format!("{name} is negative")))
}

impl Image {
    fn read(e: &Struct) -> Result<Self> {
        let raw_kind = field(e, "type")?;
        let kind = match raw_kind {
            0 => Kind::D2,
            1 => Kind::D3,
            2 => Kind::Cube,
            3 => Kind::Array,
            n => return Err(invalid(format!("image type {n}"))),
        };
        let raw_format = field(e, "format")?;
        let format = Format::from_raw(raw_format).ok_or_else(|| Error::Unsupported(format!("bitmap format {raw_format}")))?;
        let signed = |name: &str| field(e, name).map(|v| v as i32);
        let low_offset = signed("pixels_offset")?;
        let high_offset = signed("high_res_pixels_offset")?;
        let high_size = signed("high_res_pixels_size")?;
        Ok(Self {
            width: word(e, "width")?,
            height: word(e, "height")?,
            depth: word(e, "depth")?.max(1),
            kind,
            format,
            more_flags: field(e, "more_flags")? as u8,
            curve: field(e, "curve")? as u8,
            flags: field(e, "flags")? as u16,
            mip_count: word(e, "mipmap_count")?,
            low_offset: u32::try_from(low_offset).map_err(|_| invalid("negative pixel offset"))?,
            low_size: signed("pixels_size")?,
            high_offset: u32::try_from(high_offset).map_err(|_| invalid("negative high resolution offset"))?,
            high_size: u32::try_from(high_size).map_err(|_| invalid("negative high resolution size"))?,
            interleaved: (field(e, "interleaved_interop_index")? as i8, field(e, "interleaved_texture_index")? as i8),
        })
    }
}

impl Bitmap {
    /// Reads a typed `bitm`.
    pub fn read(tag: &Tag) -> Result<Self> {
        let r = &tag.root;
        let images = r.block("bitmaps").ok_or_else(|| invalid("no bitmaps block"))?.iter().map(Image::read).collect::<Result<Vec<_>>>()?;
        let datums = |name: &str| -> Result<Vec<u32>> {
            r.block(name).ok_or_else(|| invalid(format!("no {name} block")))?.iter().map(|e| word(e, "zone_asset_datum")).collect()
        };
        let sequences = r
            .block("sequences")
            .ok_or_else(|| invalid("no sequences block"))?
            .iter()
            .map(|s| {
                let sprites = s
                    .block("sprites")
                    .unwrap_or_default()
                    .iter()
                    .map(|p| {
                        let f = |n: &str| p.float(n).unwrap_or(0.0);
                        let reg = p.floats("registration_point").unwrap_or(&[0.0, 0.0]);
                        Sprite {
                            image: field(p, "bitmap_index").unwrap_or(0) as i16,
                            bounds: [f("left"), f("right"), f("top"), f("bottom")],
                            registration: [reg.first().copied().unwrap_or(0.0), reg.get(1).copied().unwrap_or(0.0)],
                        }
                    })
                    .collect();
                Sequence {
                    name: s.text("name").unwrap_or_default(),
                    first_image: field(s, "first_bitmap_index").unwrap_or(0) as i16,
                    image_count: field(s, "bitmap_count").unwrap_or(0) as i16,
                    sprites,
                }
            })
            .collect();
        Ok(Self {
            usage: word(r, "usage")?,
            flags: field(r, "flags")? as u16,
            sequences,
            images,
            hardware: datums("hardware_textures")?,
            interleaved: datums("interleaved_hardware_textures")?,
        })
    }

    /// The resource datum image `index`'s pixels belong to: its own
    /// hardware texture, or the interleaved texture it shares.
    pub fn resource_datum(&self, index: usize) -> Result<TagId> {
        let img = self.images.get(index).ok_or_else(|| invalid(format!("image {index} of {}", self.images.len())))?;
        let datum = if img.is_interleaved() {
            let pair = usize::try_from(img.interleaved.0).map_err(|_| invalid(format!("image {index} is interleaved with no interleaved texture")))?;
            *self.interleaved.get(pair).ok_or_else(|| invalid(format!("interleaved texture {pair} of {}", self.interleaved.len())))?
        } else if self.hardware.len() == self.images.len() {
            self.hardware[index]
        } else {
            return Err(invalid(format!("{} hardware textures for {} images", self.hardware.len(), self.images.len())));
        };
        Ok(TagId(datum))
    }

    /// Where image `index`'s pixels are: the resource its datum names, checked
    /// to belong to `tag`, and the pages its segment gives.
    pub fn locate(&self, zone: &Zone, play: &Play, tag: TagId, index: usize) -> Result<Location> {
        let datum = self.resource_datum(index)?;
        let entry = zone.resources.get(datum.index()).ok_or_else(|| invalid(format!("resource {} of {}", datum.index(), zone.resources.len())))?;
        if entry.is_empty() {
            // The cache builder blanks the row of a bitmap no content of the
            // map loads (docs/games/h3/bitmaps.md, "Empty resource rows").
            return Err(Error::NoData(format!("resource {} is empty: the map stores no pixels for it", datum.index())));
        }
        if entry.parent != tag {
            return Err(invalid(format!("resource {} does not belong to this tag", datum.index())));
        }
        let segment = usize::try_from(entry.segment).map_err(|_| invalid("resource has no segment"))?;
        let segment = play.segments.get(segment).ok_or_else(|| invalid(format!("segment {segment} of {}", play.segments.len())))?;
        // A populated zone row can still point to an empty play segment.
        // Only the all-absent sentinel permits a lookup in the source index.
        // Keep partial spans on the normal validation path.
        if (segment.primary_page, segment.secondary_page, segment.primary_offset, segment.secondary_offset) == (-1, -1, -1, -1) {
            return Err(Error::NoData(format!("resource {} has an empty pixel segment", datum.index())));
        }
        // The image's own resource starts at its segment: `low_offset` is the
        // image's place in the bitmap's whole data before it was split into
        // one resource per image (docs/games/h3/bitmaps.md, "Where the pixels
        // are"), so it is not added.
        let img = &self.images[index];
        if img.is_interleaved() {
            return self.locate_interleaved(index, segment);
        }
        let low = segment
            .required()
            .map(|(page, offset)| Span { page, offset });
        let high = if img.high_size > 0 {
            let (page, offset) = segment.optional().ok_or_else(|| invalid("high resolution pixels, and no optional data in the segment"))?;
            Some(Span { page, offset })
        } else {
            None
        };
        if low.is_none() && high.is_none() {
            return Err(invalid("segment has no pixel data"));
        }
        Ok(Location { low, high })
    }

    /// Where interleaved image `index`'s pixels are (docs/games/h3/bitmaps.md,
    /// "Interleaved textures"). Two images share one resource. The lead (the
    /// larger texture; texture 0 when they are the same size) is at the start
    /// of each allocation. The segment's optional data, not the image's
    /// `high_res_pixels_size`, says whether the pair has high resolution
    /// pixels, and they are the base levels of the textures the lead's size.
    /// The other texture is at [`interleave_shift`] past the lead's levels in
    /// the same allocation when the two are the same size; a smaller one is
    /// wholly in the required data, at [`interleave_shift`] past the start of
    /// the lead's level 1, against the lead's levels 1 on (a cube pair, as
    /// Guardian's and Construct's reflection cube maps, or a 2D pair, as
    /// `reference_grids`). A packed cube beside a mipless lead uses
    /// the same placement after the lead's six base faces.
    fn locate_interleaved(&self, index: usize, segment: &crate::resource::Segment) -> Result<Location> {
        let img = &self.images[index];
        if !matches!(img.kind, Kind::D2 | Kind::Cube) {
            return Err(Error::Unsupported(format!("interleaved {:?} texture", img.kind)));
        }
        if !img.is_tiled() {
            return Err(Error::Unsupported("untiled interleaved texture".into()));
        }
        let (pair, slot) = img.interleaved;
        if !matches!(slot, 0 | 1) {
            return Err(invalid(format!("interleaved texture index {slot}")));
        }
        let other = self.images.iter().find(|o| o.is_interleaved() && o.interleaved == (pair, 1 - slot));
        let other = match other {
            Some(o) => o,
            None if slot == 0 => img,
            None => return Err(invalid(format!("interleaved image {index} has no texture 0"))),
        };
        if other.format.shape() != img.format.shape() || !other.is_tiled() || other.kind != img.kind {
            return Err(Error::Unsupported("interleaved textures of two layouts".into()));
        }
        let (first, second) = if slot == 0 { (img, other) } else { (other, img) };
        let same = (first.width, first.height) == (second.width, second.height);
        let lead = if second.width > first.width { second } else { first };
        let leads = std::ptr::eq(img, lead);
        let shape = img.format.shape();
        let optional = segment.optional().map(|(page, offset)| Span { page, offset });
        let required = segment.required().map(|(page, offset)| Span { page, offset });
        let at = |s: Option<Span>, by: usize| s.map(|s| Span { page: s.page, offset: s.offset + by });
        let (low, high) = if leads {
            (required, optional)
        } else if same {
            let lows = |i: &Image| allocation_plans(i, i.mip_count, u32::from(optional.is_some()));
            let bases = |i: &Image| allocation_plans(i, 0, 0);
            let low_shift = interleave_shift(shape, &lows(lead)?, &lows(img)?)?;
            let high_shift = if optional.is_some() { interleave_shift(shape, &bases(lead)?, &bases(img)?)? } else { 0 };
            (at(required, low_shift), at(optional, high_shift))
        } else {
            // A smaller texture: its whole chain beside the lead's levels 1
            // on, which start the required data when the lead's base is in
            // the optional data, else follow the base's surface (a cube's six
            // faces; a 2D base's own tile rows, none when the lead's levels
            // are all in the mip tail).
            let start = if lead.mip_count == 0 {
                // Sierra's 32 + 16 DXT5 pair. The first six tiles hold
                // the lead alone. Its empty level-1 allocation still
                // reserves the first half tile for the lead.
                if !packed_cube(img) || (lead.width, lead.height, lead.format) != (32, 32, Format::Dxt5)
                    || optional.is_some()
                {
                    return Err(Error::Unsupported("interleaved texture smaller than a lead with no mips".into()));
                }
                6 * xenos::surface_bytes(xenos::TILE, xenos::TILE, shape.bytes)
            } else if optional.is_some() {
                0
            } else {
                allocation_plans(lead, lead.mip_count, 0)?.iter().find(|p| p.level == 1).map_or(0, |p| p.offset)
            };
            // A smaller 2D texture with high resolution data of its own
            // (`truth_skin_detail_bump`, 128 with 512) has its base in the
            // optional data after the lead's, and levels 1 on beside the
            // lead's levels 1 on; one with none (a cube map, or
            // `reference_grids`) has its whole chain in the required data.
            let high_own = img.kind == Kind::D2 && optional.is_some() && img.high_size > 0;
            let lead_rest = allocation_plans(lead, lead.mip_count, 1)?;
            let shift = interleave_shift(shape, &lead_rest, &allocation_plans(img, img.mip_count, u32::from(high_own))?)?;
            let high_shift = if high_own { Some(interleave_shift(shape, &allocation_plans(lead, 0, 0)?, &allocation_plans(img, 0, 0)?)?) } else { None };
            if required.is_none() {
                return Err(invalid("interleaved texture smaller than its lead, and no required data"));
            }
            (at(required, start + shift), high_shift.and_then(|by| at(optional, by)))
        };
        if low.is_none() && high.is_none() {
            return Err(invalid("segment has no pixel data"));
        }
        Ok(Location { low, high })
    }
}

// A complete 16..1 DXT5 chain occupies one tile per face. The
// first three levels run along x, then the final two along y.
// These block origins are for this cube layout only. Other packed
// chains still use the 2D planner's independently verified prefix.
fn packed_cube(img: &Image) -> bool {
    img.kind == Kind::Cube && (img.format, img.width, img.height, img.mip_count) == (Format::Dxt5, 16, 16, 4)
}

/// The surfaces one image's allocation holds, laid out as if the image were
/// alone, levels `first..=mip_count`: a 2D image's chain
/// ([`xenos::plan_levels`]); a cube map's level by level, each level's six
/// faces one after another. A packed cube reuses each face's tile
/// across its levels (docs/games/h3/bitmaps.md, "Interleaved textures").
/// Other cube mip tails are [`Error::Unsupported`].
pub fn allocation_plans(img: &Image, mip_count: u32, first: u32) -> Result<Vec<xenos::LevelPlan>> {
    let shape = img.format.shape();
    let plans = xenos::plan_levels(shape, img.width, img.height, mip_count, first);
    match img.kind {
        Kind::D2 => Ok(plans),
        Kind::Cube => {
            if plans.iter().any(|p| p.packed) {
                if !packed_cube(img) || first != 0 || mip_count != img.mip_count {
                    return Err(Error::Unsupported("interleaved cube map with a mip tail".into()));
                }
                let pitch = xenos::TILE;
                let stride = xenos::surface_bytes(pitch, xenos::TILE, shape.bytes);
                let mut out = Vec::with_capacity(30);
                for (i, at) in [(4, 0), (2, 0), (1, 0), (0, 2), (0, 1)].into_iter().enumerate() {
                    for face in 0..6 {
                        out.push(xenos::LevelPlan {
                            level: i as u32,
                            width: img.width >> i,
                            height: img.height >> i,
                            offset: face * stride,
                            pitch,
                            at,
                            packed: true,
                        });
                    }
                }
                return Ok(out);
            }
            let mut out = Vec::with_capacity(plans.len() * 6);
            let mut offset = 0;
            for p in &plans {
                // Rows as `plan_levels` rounds them: the base's to a tile,
                // a mip's to a power of two first.
                let bh = p.blocks_high(shape);
                let rows = if p.level == 0 { bh } else { bh.next_power_of_two() };
                let surface = xenos::surface_bytes(p.pitch, rows, shape.bytes);
                for _ in 0..6 {
                    out.push(xenos::LevelPlan { offset, ..*p });
                    offset += surface;
                }
            }
            Ok(out)
        }
        k => Err(Error::Unsupported(format!("interleaved {k:?} texture"))),
    }
}

/// The byte offset of an interleaved texture 1 from the start of its
/// allocation: the smallest whole number (at least 1) of half tiles
/// (`32 * 32 * bytes per block / 2`) at which none of its blocks, in the
/// levels `second`, falls on a block of texture 0's levels `first`. Checked
/// against every interleaved texture of Guardian and Valhalla and every
/// interleaved cube map of the disc's maps, pairs of two sizes included
/// (docs/games/h3/bitmaps.md, "Interleaved textures").
pub fn interleave_shift(shape: Shape, first: &[xenos::LevelPlan], second: &[xenos::LevelPlan]) -> Result<usize> {
    let log2 = shape.bytes.trailing_zeros();
    let blocks = |plans: &[xenos::LevelPlan]| -> Vec<usize> {
        let mut out = Vec::new();
        for p in plans {
            for y in 0..p.blocks_high(shape) {
                for x in 0..p.blocks_wide(shape) {
                    out.push(p.offset + xenos::tiled_offset(p.at.0 + x, p.at.1 + y, p.pitch, log2));
                }
            }
        }
        out
    };
    let taken: std::collections::HashSet<usize> = blocks(first).into_iter().collect();
    let mine = blocks(second);
    let half = (xenos::TILE * xenos::TILE) as usize * shape.bytes / 2;
    let end = taken.iter().max().map_or(0, |m| m + shape.bytes);
    (1..=end / half + 1)
        .map(|k| k * half)
        .find(|&by| mine.iter().all(|b| !taken.contains(&(b + by))))
        .ok_or_else(|| invalid("no place for interleaved texture 1"))
}

/// A place in a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// The page (index into `play`'s pages).
    pub page: usize,
    /// The byte offset in the inflated page.
    pub offset: usize,
}

/// Where an image's pixels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// The required data: the whole chain, or the chain from level 1 when
    /// there is high resolution data.
    pub low: Option<Span>,
    /// The high resolution data: level 0, when the image has it.
    pub high: Option<Span>,
}

/// One mip level of one face or slice, as plain rows in the format's usual
/// little-endian layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// Mip level, 0 the base.
    pub level: u32,
    /// Face of a cube map or slice of an array; 0 for a 2D image.
    pub face: u32,
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// The format.
    pub format: Format,
    /// Rows of blocks: `ceil(width / block)` blocks a row, tight.
    pub data: Vec<u8>,
}

impl Level {
    /// Blocks per row.
    pub fn blocks_wide(&self) -> usize {
        self.width.div_ceil(self.format.shape().block) as usize
    }

    /// Block rows.
    pub fn blocks_high(&self) -> usize {
        self.height.div_ceil(self.format.shape().block) as usize
    }
}

/// Reverses the Xbox 360's big-endian storage into the usual order: every 16-bit
/// word of a block (DXT, CTX1, BC4, BC5) swaps its bytes; a texel of 2 or 4
/// bytes reverses; one of 8 or 16 bytes swaps per 16- or 32-bit component.
fn native_order(format: Format, data: &mut [u8]) {
    let shape = format.shape();
    let unit = if shape.block == 4 {
        2
    } else {
        match (format, shape.bytes) {
            (_, 1) => return,
            (Format::AbgrFp16 | Format::A16B16G16R16 | Format::V16U16, _) => 2,
            (Format::AbgrFp32, _) => 4,
            (_, n) => n,
        }
    };
    for c in data.chunks_exact_mut(unit) {
        c.reverse();
    }
}

pub(crate) fn span_slice(page: &[u8], at: usize) -> Result<&[u8]> {
    page.get(at..).ok_or(Error::Bounds { what: "bitmap pixels", offset: at as u64, size: 0, limit: page.len() as u64 })
}

impl Image {
    /// Whether the pixels are a tiled surface: `more_flags` bit 3
    /// (`xbox360_tiled_texture`). An image without it has linear rows,
    /// possibly with pitch padding (`docs/games/h3/bitmaps.md`, "Untiling").
    pub fn is_tiled(&self) -> bool {
        self.more_flags & MORE_TILED != 0
    }

    /// Whether the pixels are one of an interleaved texture's two:
    /// `more_flags` bit 6 (docs/games/h3/bitmaps.md, "Interleaved textures").
    pub fn is_interleaved(&self) -> bool {
        self.more_flags & MORE_INTERLEAVED != 0
    }

    /// The levels of this image's pixels. `low` and `high` start at the image's
    /// pixel data in the required and optional pages ([`Location`]); `high`
    /// is `Some` exactly when the image has high resolution data.
    ///
    /// - A 2D image gives every level [`crate::xenos::plan_levels`] places;
    ///   the smallest levels of the mip tail are left out.
    /// - An interleaved cube gives six faces per authored level, in level
    ///   then face order. Other cube maps and arrays give the base only.
    /// - A volume is [`Error::Unsupported`].
    pub fn levels(&self, low: Option<&[u8]>, high: Option<&[u8]>) -> Result<Vec<Level>> {
        let shape = self.format.shape();
        let bytes = shape.bytes;
        let one = |chain: &[u8], plan: &xenos::LevelPlan, face: u32| -> Result<Level> {
            let (bw, bh) = (plan.blocks_wide(shape), plan.blocks_high(shape));
            let mut data = xenos::untile(chain, plan.offset, plan.at, bw, bh, plan.pitch, bytes).ok_or(Error::Bounds {
                what: "bitmap level",
                offset: plan.offset as u64,
                size: (bw as u64 * bh as u64) * bytes as u64,
                limit: chain.len() as u64,
            })?;
            native_order(self.format, &mut data);
            Ok(Level { level: plan.level, face, width: plan.width, height: plan.height, format: self.format, data })
        };
        match self.kind {
            Kind::D3 => Err(Error::Unsupported("volume bitmap".into())),
            Kind::D2 if !self.is_tiled() => {
                let chain = high.or(low).ok_or_else(|| invalid("no pixel data"))?;
                let row = self.width.div_ceil(shape.block) as usize * bytes;
                let rows = self.height.div_ceil(shape.block) as usize;
                if row == 0 || rows == 0 {
                    return Err(invalid("empty linear bitmap"));
                }
                // Xenos pitch is in blocks, including for DXT. In the shield
                // meter a row uses 78 blocks but the next begins 96 later.
                let pitch = if self.more_flags & MORE_PITCH != 0 {
                    row.next_multiple_of(xenos::TILE as usize * bytes)
                } else {
                    row
                };
                let size = (rows - 1).checked_mul(pitch).and_then(|n| n.checked_add(row))
                    .ok_or_else(|| invalid("linear image size overflow"))?;
                let src = chain.get(..size).ok_or(Error::Bounds {
                    what: "bitmap level",
                    offset: 0,
                    size: size as u64,
                    limit: chain.len() as u64,
                })?;
                let mut data = Vec::with_capacity(rows * row);
                for line in src.chunks(pitch) {
                    data.extend_from_slice(&line[..row]);
                }
                native_order(self.format, &mut data);
                Ok(vec![Level { level: 0, face: 0, width: self.width, height: self.height, format: self.format, data }])
            }
            Kind::D2 => {
                let first = if high.is_some() { 1 } else { 0 };
                let plan = xenos::plan_levels(shape, self.width, self.height, self.mip_count, first);
                let mut out = Vec::with_capacity(plan.len() + 1);
                if let Some(h) = high {
                    let base = xenos::plan_levels(shape, self.width, self.height, 0, 0);
                    out.push(one(h, &base[0], 0)?);
                }
                if !plan.is_empty() {
                    let chain = low.ok_or_else(|| invalid("no required pixel data"))?;
                    for p in &plan {
                        out.push(one(chain, p, 0)?);
                    }
                }
                Ok(out)
            }
            Kind::Cube if self.is_interleaved() => {
                // The two page offsets have already been shifted separately
                // by locate_interleaved. Each allocation restarts at byte 0.
                let mut out = Vec::new();
                if let Some(base) = high {
                    for (face, p) in allocation_plans(self, 0, 0)?.iter().enumerate() {
                        out.push(one(base, p, face as u32)?);
                    }
                }
                let first = u32::from(high.is_some());
                if first <= self.mip_count {
                    let chain = low.ok_or_else(|| invalid("missing interleaved cube levels"))?;
                    for (i, p) in allocation_plans(self, self.mip_count, first)?.iter().enumerate() {
                        out.push(one(chain, p, (i % 6) as u32)?);
                    }
                }
                Ok(out)
            }
            Kind::Cube | Kind::Array => {
                let chain = high.or(low).ok_or_else(|| invalid("no pixel data"))?;
                let base = xenos::plan_levels(shape, self.width, self.height, 0, 0)[0];
                let stride = xenos::surface_bytes(base.pitch, base.blocks_high(shape), bytes);
                let count = if self.kind == Kind::Cube { 6 } else { self.depth };
                (0..count)
                    .map(|face| {
                        let start = stride * face as usize;
                        one(span_slice(chain, start)?, &base, face)
                    })
                    .collect()
            }
        }
    }
}

/// A few inflated pages kept for the next image: images of one bitmap share
/// pages, and a page is up to 60 MB.
#[derive(Default)]
pub struct Pages {
    cache: Vec<(usize, Arc<Vec<u8>>)>,
}

/// Pages kept by [`Pages`].
const KEEP: usize = 6;

impl Pages {
    /// Page `index` of `play`, from the cache or the set.
    pub fn get<R: Read + Seek>(&mut self, set: &mut MapSet<R>, play: &Play, index: usize) -> Result<Arc<Vec<u8>>> {
        if let Some(i) = self.cache.iter().position(|(p, _)| *p == index) {
            let hit = self.cache.remove(i);
            self.cache.push(hit.clone());
            return Ok(hit.1);
        }
        let page = play.pages.get(index).ok_or_else(|| Error::Page(format!("page {index} of {}", play.pages.len())))?;
        let bytes = Arc::new(set.read_page(play, page)?);
        if self.cache.len() == KEEP {
            self.cache.remove(0);
        }
        self.cache.push((index, bytes.clone()));
        Ok(bytes)
    }
}

/// Reads image `index` of the bitmap `bm`, a tag of `set.main`: finds its
/// pages and decodes its levels.
pub fn read_levels<R: Read + Seek>(
    set: &mut MapSet<R>,
    play: &Play,
    zone: &Zone,
    pages: &mut Pages,
    bm: &Bitmap,
    tag: TagId,
    index: usize,
) -> Result<Vec<Level>> {
    fetch_levels(set, play, zone, pages, bm, tag, index)?.levels()
}

/// One image's pixels as read from its map ([`fetch_levels`]): the pages
/// they are in, untiled by [`Fetched::levels`] on any thread, or the levels
/// of a shared map's copy.
pub struct Fetched {
    img: Image,
    pages: Option<[Option<(Arc<Vec<u8>>, usize)>; 2]>,
    shared: Vec<Level>,
}

impl Fetched {
    /// The image's levels: what [`read_levels`] gives.
    pub fn levels(self) -> Result<Vec<Level>> {
        match &self.pages {
            Some([low, high]) => self.img.levels(from_page(low)?, from_page(high)?),
            None => Ok(self.shared),
        }
    }
}

/// The map side of [`read_levels`]: finds image `index`'s pages and inflates
/// them through `pages`, so only [`Fetched::levels`], the untiling, is left.
pub fn fetch_levels<R: Read + Seek>(
    set: &mut MapSet<R>,
    play: &Play,
    zone: &Zone,
    pages: &mut Pages,
    bm: &Bitmap,
    tag: TagId,
    index: usize,
) -> Result<Fetched> {
    let img = bm.images.get(index).ok_or_else(|| invalid(format!("image {index} of {}", bm.images.len())))?;
    let loc = match bm.locate(zone, play, tag, index) {
        Err(Error::NoData(why)) => {
            let shared = read_levels_shared(set, bm, tag, index, why)?;
            return Ok(Fetched { img: img.clone(), pages: None, shared });
        }
        loc => loc?,
    };
    let low_page = loc.low.map(|s| pages.get(set, play, s.page).map(|p| (p, s.offset))).transpose()?;
    let high_page = loc.high.map(|s| pages.get(set, play, s.page).map(|p| (p, s.offset))).transpose()?;
    Ok(Fetched { img: img.clone(), pages: Some([low_page, high_page]), shared: Vec::new() })
}

/// Whether `a` and `b` are the same picture: what a bitmap of the same name
/// in another map must match before its pixels stand in for ours.
pub(crate) fn same_picture(a: &Image, b: &Image) -> bool {
    (a.width, a.height, a.depth, a.kind, a.format, a.mip_count, a.more_flags, a.high_size > 0, a.interleaved)
        == (b.width, b.height, b.depth, b.kind, b.format, b.mip_count, b.more_flags, b.high_size > 0, b.interleaved)
}

/// A blank row carries the tag definition but no pixels. A full export
/// indexes populated rows by tag path and image layout. A standalone map
/// reader has access only to its own explicitly supplied shared resources.
fn read_levels_shared<R: Read + Seek>(set: &mut MapSet<R>, bm: &Bitmap, tag: TagId, index: usize, why: String) -> Result<Vec<Level>> {
    let none = || Error::NoData(why.clone());
    let name = set.main.tag_name(tag).ok_or_else(none)?.to_owned();
    let img = &bm.images[index];
    if let Some(source) = &set.resources {
        return source.levels(&name, index, img)?.ok_or_else(|| {
            Error::NoData(format!("{why}: no matching source bitmap {NOWHERE_BY_DESIGN}"))
        });
    }
    let group = crate::FourCc::new("bitm").ok_or_else(none)?;
    let mut refused = None;
    for k in 0..set.shared.len() {
        let map = &mut set.shared[k].1;
        let Some(id) = map.find_tag(&name, group) else { continue };
        let theirs = match map.read_typed(id).and_then(|t| Bitmap::read(&t)) {
            Ok(b) => b,
            Err(e) => {
                refused.get_or_insert(e);
                continue;
            }
        };
        if !theirs.images.get(index).is_some_and(|t| same_picture(img, t)) {
            continue;
        }
        let (zone, play) = match (map.zone(), map.play()) {
            (Ok(z), Ok(p)) => (z, p),
            (Err(e), _) | (_, Err(e)) => {
                refused.get_or_insert(e);
                continue;
            }
        };
        let loc = match theirs.locate(&zone, &play, id, index) {
            Ok(loc) => loc,
            Err(Error::NoData(_)) => continue,
            Err(e) => {
                refused.get_or_insert(e);
                continue;
            }
        };
        match read_levels_of(set, k, &play, loc, img) {
            Ok(levels) => return Ok(levels),
            Err(e) => {
                refused.get_or_insert(e);
            }
        }
    }
    Err(refused.unwrap_or_else(|| Error::NoData(format!("{why}: no other map of the set has it either {NOWHERE_BY_DESIGN}"))))
}

/// Why a bitmap whose pixels no map of the set holds loses nothing: the
/// retail game loads it from no map either, so it draws what it draws for
/// a bitmap with no image.
pub const NOWHERE_BY_DESIGN: &str = "(by design: the retail game finds the pixels in no map either, and draws its default for them)";

/// The levels of `img` at `loc`, a place in the pages of shared map `owner`
/// (`play` is its `play` tag). The pages are read straight from it, not
/// through [`Pages`], whose indices are the main map's.
fn read_levels_of<R: Read + Seek>(set: &mut MapSet<R>, owner: usize, play: &Play, loc: Location, img: &Image) -> Result<Vec<Level>> {
    let mut read = |s: Span| -> Result<(Arc<Vec<u8>>, usize)> {
        let page = play.pages.get(s.page).ok_or_else(|| Error::Page(format!("page {} of {}", s.page, play.pages.len())))?;
        Ok((Arc::new(set.read_page_of(owner, play, page)?), s.offset))
    };
    let low = loc.low.map(&mut read).transpose()?;
    let high = loc.high.map(&mut read).transpose()?;
    img.levels(from_page(&low)?, from_page(&high)?)
}

/// The bytes of a page from the span's offset on.
fn from_page(p: &Option<(Arc<Vec<u8>>, usize)>) -> Result<Option<&[u8]>> {
    p.as_ref().map(|(page, at)| span_slice(page, *at)).transpose()
}

#[cfg(test)]
#[path = "bitmap_tests.rs"]
mod tests;
