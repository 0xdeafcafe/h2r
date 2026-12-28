//! The `bitmap` builder: a PNG as a `bitm` (docs/apps/studio/studio-redesign.md,
//! "Contents").
//!
//! With no `like` the item adds the tag, one image kept as
//! [`crate::stored_picture`] says. Interface art is one linear `ARGB8888`
//! image with no mips, written by [`tags::rgba_bitmap::install`] on a
//! template with the header and image settings of an interface picture (the
//! menu's level pictures). Any other picture has the format and the smaller
//! copies the game's own textures have.
//!
//! With `like` the item is a picture painted over one the map has: a `raw`
//! patch ([`crate::patches`]). It takes the place of that image of the tag,
//! in the image's own format while that holds what was painted, at the
//! picture's size and with the mips the image had. The small picture the map
//! may keep of it for far away is made from the new one
//! ([`crate::far_copies`]).
use std::io::Cursor;

use map::build::{Block, FixupKind, RawRef};
use map::{FourCC, TagId};
use tags::PixelFormat;
use tags::repo::TagKey;
use tags::rgba_bitmap::{FORMAT_ARGB8888, HEADER_LEN, IMAGE_LEN, Template, install, install_image};

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::bumps::{self, Table};
use crate::colours::set_raw;
use crate::far_copies::Small;
use crate::picture_output::{Output, Painted, write_flat};
use crate::stored_picture::{SUFFIX, Stored, copy_of, shape, with_planes};

const BITM: FourCC = FourCC(*b"bitm");
/// The images block of the header; where an image's pixels are and how many
/// bytes, a word for each of three sizes.
const IMAGES: u32 = 0x44;
const LOD_POINTERS: usize = 0x1c;
const LOD_SIZES: usize = 0x34;

/// A PNG as 8-bit RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
}

/// Decode `png`: any bit depth and colour type, to RGBA8.
pub fn decode(png: &[u8]) -> Result<Picture, String> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("the PNG is too large")?];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("the PNG is damaged: {e}"))?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 {
        return Err("the PNG is empty".into());
    }
    let (width, height) = (
        u16::try_from(w).map_err(|_| format!("{w} pixels wide: a bitmap holds up to 65535"))?,
        u16::try_from(h).map_err(|_| format!("{h} pixels high: a bitmap holds up to 65535"))?,
    );
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => px
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed PNG was not expanded".into()),
    };
    if rgba.len() != w * h * 4 {
        return Err("the PNG decoded to the wrong size".into());
    }
    Ok(Picture {
        width,
        height,
        rgba,
    })
}

/// The settings every bitmap this builder writes starts from.
pub(crate) fn template() -> Template {
    let mut image = Block::zeroed(IMAGE_LEN);
    image
        .put_u32(0, BITM.as_u32())
        .put_u16(0xc, FORMAT_ARGB8888)
        .put_u16(0xe, 0x290);
    image.bytes[0x16] = 11;
    image.bytes[0x17] = 16;
    let mut header = Block::zeroed(HEADER_LEN);
    header.put_u16(0, 4).put_u16(2, 4).put_u16(4, 1);
    Template {
        header: header.bytes,
        image: image.bytes,
    }
}

/// What an item has: its picture, how it says it is kept, and the smaller
/// copies that were painted by hand.
struct Given {
    picture: Picture,
    stored: Option<Stored>,
    copies: Vec<(u32, Picture)>,
}

impl Given {
    fn read(job: &Job<'_>) -> Result<Given, Failure> {
        let picture = decode(job.source)?;
        let mut given = Given {
            picture,
            stored: None,
            copies: Vec::new(),
        };
        for file in &job.item.inputs {
            let bytes = job
                .files
                .get(file)
                .ok_or_else(|| format!("{file}: not in the package"))?;
            if file.ends_with(SUFFIX) {
                let text = std::str::from_utf8(bytes).map_err(|e| format!("{file}: {e}"))?;
                let stored = Stored::parse(text).map_err(|e| format!("{file}: {e}"))?;
                if given.stored.replace(stored).is_some() {
                    return Err(
                        format!("{file}: a picture is kept one way, and two are said").into(),
                    );
                }
            } else if let Some(n) = copy_of(file) {
                let copy = decode(bytes).map_err(|e| format!("{file}: {e}"))?;
                let half = |side: u16| (side >> n.min(15)).max(1);
                let want = (half(given.picture.width), half(given.picture.height));
                if (copy.width, copy.height) != want {
                    return Err(format!(
                        "{file}: smaller copy {n} of a picture {} by {} is {} by {}, this is {} by {}",
                        given.picture.width,
                        given.picture.height,
                        want.0,
                        want.1,
                        copy.width,
                        copy.height
                    )
                    .into());
                }
                given.copies.push((n, copy));
            } else {
                return Err(format!(
                    "{file}: beside a bitmap's picture go `*{SUFFIX}` and `*.copy<n>.png`"
                )
                .into());
            }
        }
        Ok(given)
    }

    fn size(&self) -> (u32, u32) {
        let p = &self.picture;
        (u32::from(p.width), u32::from(p.height))
    }

    fn painted(&self) -> Vec<Painted<'_>> {
        let copies = self.copies.iter();
        copies
            .map(|(level, p)| Painted {
                level: *level,
                width: u32::from(p.width),
                height: u32::from(p.height),
                rgba: &p.rgba,
            })
            .collect()
    }

    /// The small copy for far away that takes the place of the one the
    /// image of `record` has.
    fn small(&self, record: &[u8]) -> Option<Small> {
        Small::of(record, self.size(), &self.picture.rgba, &self.painted())
    }

    /// Its pixels, in place of `image` or as it.
    fn write(
        mut self,
        image: &tags::Image,
        format: Option<PixelFormat>,
        table: Option<&Table>,
    ) -> Result<Output, String> {
        let rgba = std::mem::take(&mut self.picture.rgba);
        write_flat(image, self.size(), rgba, format, &self.painted(), table)
    }
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    if job.item.tag.as_deref().is_none_or(str::is_empty) {
        return Err("a bitmap item needs `tag`, the path of the bitmap it adds".into());
    }
    Given::read(job)?;
    Ok(())
}

pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let path = job
        .item
        .tag
        .as_deref()
        .filter(|t| !t.is_empty())
        .ok_or("a bitmap item needs `tag`, the path of the bitmap it adds")?;
    let key = Cx::key(BITM, path);
    if let Some(image) = job.item.like {
        let Some(id) = cx.find(&key) else {
            return Err(cx
                .refuse(format!(
                    "the picture is painted over {key}, which the map does not have"
                ))
                .into());
        };
        let was = job.item.was.as_deref();
        if was.is_some() {
            cx.check_base(&key, id, was)?;
        }
        let given = Given::read(job)?;
        return match replace(cx, id, &key, image, given) {
            Ok(()) => Ok(()),
            Err(why) => Err(cx.refuse(format!("{key} image {image}: {why}")).into()),
        };
    }
    cx.check_free(&key)?;
    let given = Given::read(job)?;
    let pic = &given.picture;
    let size = [u32::from(pic.width), u32::from(pic.height)];
    let stored = given
        .stored
        .unwrap_or_else(|| Stored::usual(&key.path, size));
    if stored.format != Stored::WHOLE.format || stored.copies {
        let why = |e: String| format!("bitmap {key}: {e}");
        let table = bumps::lent();
        let table = table.as_deref();
        if stored.format == Some(PixelFormat::P8Bump) && table.is_none() {
            cx.note(why(bumps::WHOLE.to_owned()));
        }
        let (image, record) = with_planes(pic, table, |p| shape(size, stored, p)).map_err(why)?;
        let out = given
            .write(&image, Some(image.format), table)
            .map_err(why)?;
        let (_, lod) = out
            .lods
            .into_iter()
            .next()
            .ok_or("the picture has no pixels")?;
        let mut header = Block::zeroed(HEADER_LEN);
        header.put_u16(2, 4).put_u16(4, stored.usage.unwrap_or(1));
        let id = install_image(cx.set, &header.bytes, record, &key.path, lod)
            .map_err(|e| format!("writing bitmap {key}: {e}"))?;
        cx.note_added(&key, id);
        return Ok(());
    }
    let mut template = template();
    if let Some(usage) = stored.usage {
        template.header[4..6].copy_from_slice(&usage.to_le_bytes());
    }
    let id = install(
        cx.set,
        &template,
        &key.path,
        pic.width,
        pic.height,
        &pic.rgba,
    )
    .map_err(|e| format!("writing bitmap {key}: {e}"))?;
    cx.note_added(&key, id);
    Ok(())
}

/// Puts `given` in the place of image `n` of the map's bitmap `id`.
fn replace(cx: &mut Cx<'_>, id: TagId, key: &TagKey, n: u32, given: Given) -> Result<(), String> {
    cx.touch(id)?;
    let mut root = cx.read_owned_block(id)?;
    cx.keep_base(id, &root);
    // The builder places all blocks with one share key once: these are no
    // longer what another tag has.
    root.share = None;
    let images = root.fixups.iter_mut().find_map(|f| match &mut f.kind {
        FixupKind::Block { child, .. } if f.offset == IMAGES => Some(child),
        _ => None,
    });
    let images = images.ok_or("it has no images")?;
    images.share = None;
    let from = n as usize * IMAGE_LEN;
    let have = images.bytes.len() / IMAGE_LEN;
    let record = images
        .bytes
        .get(from..from + IMAGE_LEN)
        .ok_or_else(|| format!("it has {have} images"))?;
    let (image, sizes) = crate::bitmap_images::image_of(record)?;
    let numbers = image.format == PixelFormat::P8Bump;
    if !numbers && !assets::encode::writable(image.format) {
        return Err(format!(
            "{:?} is not a format a picture is written in",
            image.format
        ));
    }
    if sizes[0] == 0 {
        return Err("only a smaller copy of it is stored".into());
    }
    let format = given.stored.and_then(|s| s.format);
    let small = given.small(record);
    let table = bumps::lent();
    let table = table.as_deref();
    let asked = format.map_or(numbers, |f| f == PixelFormat::P8Bump);
    if asked && table.is_none() {
        cx.note(format!("{key} image {n}: {}", bumps::WHOLE));
    }
    let out = given.write(&image, format, table)?;
    for (at, bytes) in &out.record {
        let at = from + *at as usize;
        images.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }
    if let Some(small) = small {
        let record = &mut images.bytes[from..from + IMAGE_LEN];
        small.keep(cx, &out.image, record, table)?;
    }
    let mut lods = out.lods.into_iter().peekable();
    for (lod, was) in sizes.into_iter().enumerate() {
        let at = from + LOD_POINTERS + 4 * lod;
        let len = match lods.next_if(|(l, _)| *l as usize == lod) {
            Some((_, bytes)) => {
                let len = bytes.len() as u32;
                let raw = cx.set.add_raw(bytes, tags::rebuild::BITMAP_RAW_ALIGN);
                set_raw(images, at, RawRef::Local(raw));
                len
            }
            None if was != 0 => {
                images.fixups.retain(|f| f.offset != at as u32);
                images.bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
                0
            }
            None => continue,
        };
        let size = from + LOD_SIZES + 4 * lod;
        images.bytes[size..size + 4].copy_from_slice(&len.to_le_bytes());
    }
    cx.write_block(id, key, root)
}
