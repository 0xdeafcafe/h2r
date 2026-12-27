//! The `colours` item (docs/tools/workspace/level-colours.md): how a
//! level's own pictures are recoloured, `levels/<map>.colours.toml`.
//!
//! The document keeps recipes ([`Recolour`]), never pixels: the build reads
//! each picture as the map or the shared files have it, recolours every
//! size of it where it is ([`crate::stored_colours`]) and gives this map
//! the copy. Another level that wears the picture keeps its own.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use bitmap_edit::{Ramp, Recolour, Tint};
use map::build::{Block, FixupKind, RawRef};
use map::{FourCC, RawPointer, ResourceFile, TagId};
use serde::Deserialize;
use tags::repo::TagKey;

use crate::animation::alone::raw_bytes;
use crate::assets::NO_TREE;
use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::parse_key;
use crate::stored_colours;

/// What a colours document's file name ends in.
pub const SUFFIX: &str = ".colours.toml";
/// The document's version.
pub const VERSION: u32 = 1;

const BITM: FourCC = FourCC(*b"bitm");
/// `bitm`: its images, and what one image has.
const IMAGES: u32 = 0x44;
const IMAGE_LEN: usize = 0x74;
const LOD_POINTERS: usize = 0x1c;
/// An image's place in the map's region of small far copies, and its length.
const FAR: usize = 0x60;
/// Every copy in that region is at a multiple of this.
const FAR_ALIGN: usize = 0x80;
/// A map's header: where that region is, and its length.
const FAR_REGION: usize = 0x158;

/// The package path of the colours of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{map}{SUFFIX}")
}

/// A level's recoloured pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColoursDoc {
    /// The map it is for, as the disc names its file.
    pub map: String,
    /// What is done to each picture, by its tag (`bitm:<path>`).
    pub pictures: BTreeMap<String, Recolour>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    version: u32,
    map: String,
    #[serde(default)]
    picture: Vec<ReadPicture>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadPicture {
    tag: String,
    #[serde(default)]
    hue: f32,
    #[serde(default)]
    richness: f32,
    #[serde(default)]
    light: f32,
    tint: Option<Tint>,
    gradient: Option<Ramp>,
}

impl ColoursDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        /// The version alone, so a newer document is named as one.
        #[derive(Deserialize)]
        struct Newer {
            version: u32,
        }
        let found = toml::from_str::<Newer>(text).map_err(|e| e.message().to_owned())?;
        if found.version > VERSION {
            return Err(format!(
                "the colours document is version {}: this build reads up to {VERSION}",
                found.version
            ));
        }
        let read: Read = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        debug_assert_eq!(read.version, found.version);
        let mut doc = ColoursDoc {
            map: read.map,
            pictures: BTreeMap::new(),
        };
        for p in read.picture {
            let how = Recolour {
                hue: p.hue,
                richness: p.richness,
                light: p.light,
                tint: p.tint,
                gradient: p.gradient,
            };
            if doc.pictures.insert(p.tag.clone(), how).is_some() {
                return Err(format!("{} is in it twice", p.tag));
            }
        }
        doc.check()?;
        Ok(doc)
    }

    fn check(&self) -> Result<(), String> {
        for (tag, how) in &self.pictures {
            let key = parse_key(tag)?;
            if key.group != BITM {
                return Err(format!("{tag} is not a picture"));
            }
            how.check().map_err(|why| format!("{tag}: {why}"))?;
        }
        Ok(())
    }

    /// A picture whose recipe changes nothing is not written.
    pub fn to_toml(&self) -> Result<String, String> {
        self.check()?;
        let text = |s: &str| toml::Value::String(s.to_owned()).to_string();
        // `{:?}` keeps the point, and reads back to the same bits.
        let colour = |[r, g, b]: [f32; 3]| format!("[{r:?}, {g:?}, {b:?}]");
        let mut out = format!("version = {VERSION}\nmap = {}\n", text(&self.map));
        for (tag, how) in self.pictures.iter().filter(|(_, how)| !how.is_nothing()) {
            let mut line = |l: String| writeln!(out, "{l}").expect("a string");
            line(format!("\n[[picture]]\ntag = {}", text(tag)));
            for (name, v) in [("hue", how.hue), ("richness", how.richness), ("light", how.light)] {
                if v != 0.0 {
                    line(format!("{name} = {v:?}"));
                }
            }
            if let Some(t) = how.tint.filter(|t| t.how_far > 0.0) {
                line(format!(
                    "tint = {{ colour = {}, how_far = {:?}, keep_brightness = {} }}",
                    colour(t.colour),
                    t.how_far,
                    t.keep_brightness
                ));
            }
            if let Some(g) = how.gradient.as_ref().filter(|g| g.how_far > 0.0) {
                let stops: Vec<String> = g.stops.iter().map(|(at, c)| format!("[{at:?}, {}]", colour(*c))).collect();
                line(format!("gradient = {{ how_far = {:?}, stops = [{}] }}", g.how_far, stops.join(", ")));
            }
        }
        Ok(out)
    }
}

fn read(job: &Job<'_>) -> Result<ColoursDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a colours item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!(
            "a colours item's source is a `*{SUFFIX}` document, not {source:?}"
        )));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = ColoursDoc::parse(text)?;
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!(
            "the colours are for {}, which the item's maps do not take",
            doc.map
        )));
    }
    Ok(doc)
}

/// Whether the document reads, with no map to build it on.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Give the map its recoloured pictures.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    let mut far = Far::default();
    for (tag, how) in &doc.pictures {
        if how.is_nothing() {
            continue;
        }
        let key = parse_key(tag)?;
        let Some(id) = cx.find(&key) else {
            return Err(cx.refuse(format!("the colours are for {key}, which the map does not have")).into());
        };
        if let Err(why) = picture(cx, id, &key, how, &mut far) {
            return Err(cx.refuse(format!("{key} cannot be recoloured: {why}")).into());
        }
    }
    far.put_back(cx);
    Ok(())
}

/// The map's region of small copies for far away, once it is read. A new
/// copy goes after the ones there: two pictures may share one.
#[derive(Default)]
struct Far {
    bytes: Option<Vec<u8>>,
    changed: bool,
}

impl Far {
    /// The copy of `len` bytes at `from`.
    fn copy(&mut self, cx: &Cx<'_>, from: u32, len: u32) -> Result<Vec<u8>, String> {
        if self.bytes.is_none() {
            self.bytes = Some(match (cx.set.low_detail, &cx.set.pinned) {
                (Some(id), _) => cx.set.raw.get(id.0).ok_or("the map's far copies are gone")?.bytes.clone(),
                (None, Some(pin)) => {
                    let place: Vec<u32> = pin.header[FAR_REGION..FAR_REGION + 8]
                        .chunks_exact(4)
                        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .collect();
                    cx.read_prefix(u64::from(place[0]), place[1] as usize)?
                }
                (None, None) => Vec::new(),
            });
        }
        let range = from as usize..from as usize + len as usize;
        let bytes = self.bytes.as_ref().and_then(|b| b.get(range));
        bytes.map(<[u8]>::to_vec).ok_or_else(|| "its copy for far away is not in the map".to_owned())
    }

    /// Lays `copy` after the others and answers where.
    fn lay(&mut self, copy: &[u8]) -> u32 {
        let all = self.bytes.get_or_insert_default();
        all.resize(all.len().next_multiple_of(FAR_ALIGN), 0);
        let at = all.len() as u32;
        all.extend_from_slice(copy);
        self.changed = true;
        at
    }

    fn put_back(self, cx: &mut Cx<'_>) {
        let Some(bytes) = self.bytes.filter(|_| self.changed) else {
            return;
        };
        match cx.set.low_detail.and_then(|id| cx.set.raw.get_mut(id.0)) {
            Some(raw) => raw.bytes = bytes,
            None => cx.set.low_detail = Some(cx.set.add_raw(bytes, tag_repo_build::build::RAW_ALIGN)),
        }
    }
}

/// Recolour every image of the picture `id`, each size as it is kept.
fn picture(cx: &mut Cx<'_>, id: TagId, key: &TagKey, how: &Recolour, far: &mut Far) -> Result<(), String> {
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
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let mut made: Vec<(RawRef, u32, RawRef)> = Vec::new();
    for n in 0..images.bytes.len() / IMAGE_LEN {
        let from = n * IMAGE_LEN;
        let record = &images.bytes[from..from + IMAGE_LEN];
        let (image, sizes) = crate::bitmap_images::image_of(record)?;
        let (far_at, far_len) = (word(record, FAR), word(record, FAR + 4));
        if let Some(why) = stored_colours::refusal(image.format) {
            return Err(why.to_owned());
        }
        for (lod, size) in sizes.into_iter().enumerate().filter(|(_, s)| *s > 0) {
            let at = from + LOD_POINTERS + 4 * lod;
            let raw = raw_at(images, at)?;
            if matches!(raw, RawRef::Null) {
                continue;
            }
            // Two images may have the same pixels: they do still.
            let known = made.iter().find(|(old, len, _)| *old == raw && *len == size).map(|(.., new)| *new);
            let new = match known {
                Some(new) => new,
                None => {
                    let mut bytes = pixels(cx, key, raw, size)?;
                    stored_colours::recolour(image.format, &mut bytes, how)?;
                    let new = RawRef::Local(cx.set.add_raw(bytes, tags::rebuild::BITMAP_RAW_ALIGN));
                    made.push((raw, size, new));
                    new
                }
            };
            set_raw(images, at, new);
        }
        if far_len > 0 {
            let mut copy = far.copy(cx, far_at, far_len)?;
            stored_colours::recolour(image.format, &mut copy, how)?;
            let at = far.lay(&copy);
            images.bytes[from + FAR..from + FAR + 4].copy_from_slice(&at.to_le_bytes());
        }
    }
    if made.is_empty() {
        return Err("it has no pixels".to_owned());
    }
    cx.write_block(id, key, root)
}

/// The pixels the pointer at `at` names: its fixup's, or the word in the
/// bytes, which is how the tree of a decomposed map's own tag has it.
fn raw_at(block: &Block, at: usize) -> Result<RawRef, String> {
    match block.fixups.iter().find(|f| f.offset == at as u32).map(|f| &f.kind) {
        Some(FixupKind::Raw(raw)) => Ok(*raw),
        Some(_) => Err("its pointer to its pixels is not one".to_owned()),
        None => {
            let word = u32::from_le_bytes([0, 1, 2, 3].map(|i| block.bytes[at + i]));
            let named = RawPointer::decode(word).filter(|_| word != 0);
            Ok(named.map_or(RawRef::Null, |p| RawRef::External { file: p.file, offset: p.offset }))
        }
    }
}

/// Has the pointer at `at` name `raw`.
pub(crate) fn set_raw(block: &mut Block, at: usize, raw: RawRef) {
    block.fixups.retain(|f| f.offset != at as u32);
    block.bytes[at..at + 4].fill(0);
    block.raw(at as u32, raw);
}

/// The `len` bytes `raw` names, wherever they are kept.
fn pixels(cx: &mut Cx<'_>, key: &TagKey, raw: RawRef, len: u32) -> Result<Vec<u8>, String> {
    let map = cx.map;
    match raw {
        RawRef::External { file, offset } if file != ResourceFile::Local => match cx.assets.as_deref_mut() {
            Some(assets) => assets.shared(key, map, (file, offset, len)),
            None => Err(NO_TREE.into()),
        },
        raw => raw_bytes(cx, raw, 0, len as usize),
    }
}

#[cfg(test)]
#[path = "colours_tests.rs"]
mod tests;
