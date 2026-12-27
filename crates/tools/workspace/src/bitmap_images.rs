//! The `bitmap-images` builder: PNGs appended as images to a retail
//! `bitm` (docs/extensions/game/adding-ui.md, "Art for a new screen").
//!
//! An item names the bitmap (`tag`: its path, or its bare name when one
//! bitmap of the map ends so), lists the PNGs in `inputs` in order
//! (`art/<id>.png`) and says which retail image they are shaped like
//! (`like`, default 0). The build appends one image per PNG after the
//! bitmap's own, so a PNG's image index is the bitmap's retail count plus
//! its position in the list ([`Report::images`](crate::build::Report)).
//!
//! # The pictures
//!
//! Each PNG is fitted to the `like` image's size and format with
//! [`crate::fit::fit`], the fit Studio's image generator previews and
//! saves with, then every LOD the `like` image stores is encoded with
//! `assets::encode::encode_lod`, the encoder the Textures tool saves with.
//! The record is `like`'s through `tags::bitmap_grow::added_image`: the
//! same flags, size, format and mips, the registration point at the
//! centre, no low-detail picture. Its pixels are new raw resources of this
//! map. A `like` that is not a 2D image in a format Studio writes is an
//! error.
//!
//! # Missing art
//!
//! The one exception to "a missing file is an error": while the PNGs'
//! directory (the parent of the first input, `art/`) holds no `.png` file
//! at all, the item is skipped, and the build's report names it
//! ([`Report::skipped`](crate::build::Report)). A directory with any PNG
//! in it makes every listed PNG required: one that is absent is an error
//! naming its path.
use std::collections::{BTreeMap, BTreeSet};

use assets::encode::{Planes, encode_lod};
use content::package::{Item, Kind, Manifest};
use map::FourCC;
use map::TagId;
use map::build::{Fixup, FixupKind, RawRef, TagSet};
use tags::bitmap_grow::added_image;
use tags::records::BitmapImage;
use tags::repo::TagKey;
use tags::wire::BinaryRecord;
use tags::{Image, TextureKind};

use crate::bitmap::{Picture, decode};
use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::fit::{Alpha, fit, writable};

const BITM: FourCC = FourCC(*b"bitm");
/// The images block of the header, and an image record's size.
const IMAGES: u32 = 0x44;
pub(crate) const IMAGE_LEN: usize = 0x74;
/// Offsets in an image record: the three LOD pointers and sizes.
const LOD_POINTERS: usize = 0x1c;
const LOD_SIZES: usize = 0x34;
const LODS: usize = 3;

/// One image the build appended: the bitmap's path, the PNG's id (its file
/// stem) and the image's index in that bitmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedImage {
    pub bitmap: String,
    pub id: String,
    pub index: u32,
}

/// What an item lists: the directory of its art and each PNG as (id, path).
struct Listed<'a> {
    tag: &'a str,
    dir: &'a str,
    pngs: Vec<(&'a str, &'a str)>,
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(crate) fn is_png(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("png"))
}

/// Whether `file` is directly in `dir` (`""` is the package's root).
pub(crate) fn in_dir(file: &str, dir: &str) -> bool {
    let rest = if dir.is_empty() {
        Some(file)
    } else {
        file.strip_prefix(dir).and_then(|r| r.strip_prefix('/'))
    };
    rest.is_some_and(|r| !r.contains('/'))
}

/// The item's shape: a `tag`, and `inputs` that are PNGs of one directory,
/// each once.
fn listed(item: &Item) -> Result<Listed<'_>, Failure> {
    let tag = item
        .tag
        .as_deref()
        .filter(|t| !t.is_empty())
        .ok_or("a bitmap-images item needs `tag`, the retail bitmap it adds images to")?;
    let first = item
        .inputs
        .first()
        .ok_or("a bitmap-images item needs `inputs`, one PNG per image (art/<id>.png)")?;
    let dir = dir_of(first);
    let mut pngs: Vec<(&str, &str)> = Vec::new();
    for path in &item.inputs {
        if !is_png(path) {
            return Err(format!("{path}: a bitmap-images input is a PNG").into());
        }
        if dir_of(path) != dir {
            return Err(format!(
                "{path}: the art of one item is in one directory ({dir:?}, where {first} is)"
            )
            .into());
        }
        let id = path
            .rsplit('/')
            .next()
            .and_then(|f| f.rsplit_once('.'))
            .map_or(path.as_str(), |(stem, _)| stem);
        if pngs.iter().any(|(_, p)| *p == path.as_str()) {
            return Err(format!("{path}: listed twice").into());
        }
        pngs.push((id, path.as_str()));
    }
    Ok(Listed { tag, dir, pngs })
}

/// Whether the package has any PNG in `dir`: the whole directory, not the
/// item's own list.
fn has_art(files: &BTreeMap<String, Vec<u8>>, dir: &str) -> bool {
    files.keys().any(|f| is_png(f) && in_dir(f, dir))
}

/// The item's PNGs decoded, in order. A PNG the package lacks, or that is
/// not a PNG, is an error that names its path.
fn pictures<'a>(
    listed: &Listed<'a>,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<(&'a str, Picture)>, Failure> {
    let mut out = Vec::new();
    for &(id, path) in &listed.pngs {
        let bytes = files.get(path).ok_or_else(|| {
            format!(
                "{path}: not in the package. The item is skipped only while {}/ holds no PNG at all; \
                 with some there, every listed PNG is required",
                listed.dir
            )
        })?;
        let pic = decode(bytes).map_err(|e| format!("{path}: {e}"))?;
        out.push((id, pic));
    }
    Ok(out)
}

/// The files the loader treats as art: every input of a `bitmap-images`
/// item (the package may lack them), and the directories whose PNGs it
/// reads whether an item lists them or not.
pub(crate) struct ArtFiles {
    pub inputs: BTreeSet<String>,
    pub dirs: BTreeSet<String>,
}

pub(crate) fn art_files(manifest: &Manifest) -> ArtFiles {
    let mut out = ArtFiles {
        inputs: BTreeSet::new(),
        dirs: BTreeSet::new(),
    };
    for item in manifest.items.iter().filter(|i| i.kind == Kind::BitmapImages) {
        out.inputs.extend(item.inputs.iter().cloned());
        if let Some(first) = item.inputs.first() {
            out.dirs.insert(dir_of(first).to_owned());
        }
    }
    out
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    let listed = listed(job.item)?;
    if has_art(job.files, listed.dir) {
        pictures(&listed, job.files)?;
    }
    Ok(())
}

pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let listed = listed(job.item)?;
    if !has_art(job.files, listed.dir) {
        let why = format!(
            "package {:?} item {}: bitmap-images {}: {}/ holds no PNG yet, so its {} images are not added",
            cx.package,
            cx.item,
            listed.tag,
            listed.dir,
            listed.pngs.len()
        );
        cx.note_skipped(why);
        return Ok(());
    }
    let pics = pictures(&listed, job.files)?;
    let (key, id) = find_bitmap(cx, listed.tag)?;
    cx.touch(id)?;
    let mut root = cx
        .read_block(id)
        .map_err(|e| format!("reading bitmap {key}: {e}"))?;
    let like = job.item.like.unwrap_or(0);
    let first = append(cx.set, &mut root, like, &pics, &key)?;
    cx.write_block(id, &key, root)?;
    let added = pics
        .iter()
        .enumerate()
        .map(|(n, (png, _))| AddedImage {
            bitmap: key.path.clone(),
            id: (*png).to_owned(),
            index: first + n as u32,
        })
        .collect();
    cx.note_images(added);
    Ok(())
}

/// The bitmap `path` names: that exact tag, or when `path` has no folder
/// the one bitmap of the map whose name ends `\<path>`.
fn find_bitmap(cx: &Cx<'_>, path: &str) -> Result<(TagKey, TagId), String> {
    let key = Cx::key(BITM, path);
    if let Some(id) = cx.find(&key) {
        return Ok((key, id));
    }
    if path.contains(['\\', '/']) {
        return Err(format!("the map has no bitmap {key}"));
    }
    let tail = format!("\\{path}");
    let hits: Vec<(String, TagId)> = cx
        .set
        .slots
        .iter()
        .filter_map(|slot| {
            let tag = slot.tag.as_ref()?;
            let name = slot.name.as_deref()?;
            (tag.group == BITM && name.ends_with(&tail)).then(|| (name.to_owned(), tag.id))
        })
        .collect();
    match hits.as_slice() {
        [] => Err(format!("the map has no bitmap named {path:?}")),
        [(name, id)] => Ok((TagKey::new(BITM, name.clone()), *id)),
        many => Err(format!(
            "{} bitmaps end \\{path}, name the whole path: {}",
            many.len(),
            many.iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The image `record` describes, as the encoder reads it.
pub(crate) fn image_of(record: &[u8]) -> Result<(Image, [u32; LODS]), String> {
    let wire = BitmapImage::decode(record).map_err(|e| e.to_string())?;
    let sizes = wire.lod_sizes;
    let image = Image {
        format: wire.format.0.into(),
        kind: wire.kind.0.into(),
        dimensions: [wire.width, wire.height, u16::from(wire.depth)],
        mip_count: wire.mip_count,
        lods: [None; LODS],
        low_detail: None,
        wire,
    };
    Ok((image, sizes))
}

/// Append one image per picture to the images block of `root`, shaped like
/// image `like`; returns the first new image's index. The pixels become
/// raw resources of `set`.
fn append(
    set: &mut TagSet,
    root: &mut map::build::Block,
    like: u32,
    pics: &[(&str, Picture)],
    key: &TagKey,
) -> Result<u32, String> {
    let fix = root
        .fixups
        .iter_mut()
        .find(|f| f.offset == IMAGES && matches!(f.kind, FixupKind::Block { .. }))
        .ok_or_else(|| format!("bitmap {key} has no images block"))?;
    let FixupKind::Block { count, child } = &mut fix.kind else {
        return Err(format!("bitmap {key} has no images block"));
    };
    let have = *count as usize;
    if child.bytes.len() != have * IMAGE_LEN {
        return Err(format!(
            "bitmap {key}: {have} images but {} bytes of them",
            child.bytes.len()
        ));
    }
    let like_at = like as usize * IMAGE_LEN;
    if like as usize >= have {
        return Err(format!(
            "bitmap {key}: `like = {like}`, but it has {have} images"
        ));
    }
    let record = child.bytes[like_at..like_at + IMAGE_LEN].to_vec();
    let (shape, sizes) = image_of(&record).map_err(|e| format!("bitmap {key} image {like}: {e}"))?;
    let why = |what: &str| format!("bitmap {key} image {like}: {what}");
    if shape.kind != TextureKind::D2 {
        return Err(why("images are added to the shape of a 2D image"));
    }
    if !writable(shape.format) {
        return Err(why(&format!(
            "{:?} is not a picture format Studio writes",
            shape.format
        )));
    }
    if sizes[0] == 0 {
        return Err(why("only a lower mip is stored in this map"));
    }
    let (record, shape) = added_image(&record, &shape).map_err(|e| why(&e))?;
    let (w, h) = (u32::from(shape.dimensions[0]), u32::from(shape.dimensions[1]));
    let levels = u32::from(shape.mip_count) + 1;
    // The like image's fixups other than its pixels' (its runtime id): each
    // new image has them too.
    let like_fixups: Vec<Fixup> = child
        .fixups
        .iter()
        .filter(|f| {
            (like_at..like_at + IMAGE_LEN).contains(&(f.offset as usize))
                && !matches!(f.kind, FixupKind::Raw(_))
        })
        .cloned()
        .collect();
    for (n, (png, pic)) in pics.iter().enumerate() {
        let fitted = fit(
            &pic.rgba,
            u32::from(pic.width),
            u32::from(pic.height),
            w,
            h,
            Some(shape.format),
            Alpha::Auto,
        )
        .map_err(|e| format!("{png}: {e}"))?;
        let plane: &[u8] = &fitted.rgba;
        let planes = Planes {
            width: w,
            height: h,
            depth: 1,
            planes: &[plane],
            palette: None,
        };
        let at = (have + n) * IMAGE_LEN;
        let mut new = record.clone();
        for lod in 0..LODS {
            let (pointer, size) = (LOD_POINTERS + 4 * lod, LOD_SIZES + 4 * lod);
            if sizes[lod] == 0 || lod as u32 >= levels {
                new[pointer..pointer + 4].copy_from_slice(&u32::MAX.to_le_bytes());
                new[size..size + 4].copy_from_slice(&0u32.to_le_bytes());
                continue;
            }
            let bytes = encode_lod(&shape, lod as u32, &planes)
                .map_err(|e| format!("{png}: encoding LOD {lod}: {e}"))?;
            new[size..size + 4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
            let raw = set.add_raw(bytes, tags::rebuild::BITMAP_RAW_ALIGN);
            child.fixups.push(Fixup {
                offset: (at + pointer) as u32,
                kind: FixupKind::Raw(RawRef::Local(raw)),
            });
        }
        for f in &like_fixups {
            child.fixups.push(Fixup {
                offset: f.offset - like_at as u32 + at as u32,
                kind: f.kind.clone(),
            });
        }
        child.bytes.extend_from_slice(&new);
    }
    *count += pics.len() as u32;
    Ok(have as u32)
}

#[cfg(test)]
#[path = "bitmap_images_tests.rs"]
pub(crate) mod tests;
