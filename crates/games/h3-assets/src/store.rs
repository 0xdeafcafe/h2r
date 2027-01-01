//! Halo 3 bitmaps into a tag store, under `halo3\` keys
//! (`docs/games/h3/bitmaps.md`, "Store").
//!
//! The entry [`to_store`] reads one `bitm` of a map set, converts it
//! ([`crate::bitmaps`]) and puts it through a [`Sink`]. Its two halves,
//! [`read_bitmap`] (the map) and [`ReadBitmap::convert`] (no map), let an
//! import convert on other threads. The Halo 1 store
//! (`h1_store::Store`) is wired to `halo1\` keys, its own `<store>/halo1/`
//! files and Halo 1 sources, so it is not a [`Sink`] yet; the doc lists what
//! to parameterise. [`MemorySink`] is the sink the tests use.

use std::io::{Read, Seek};

use h1_assets::models::{Converted, SELF_ID};
use h1_store::key::Game;
use h1_store::{Built, Outcome, Refs};
use h3_map::bitmap::{Bitmap, Fetched, Level, Pages, fetch_levels};
use h3_map::resource::{MapSet, Play, Zone};
use map::FourCC;
use tags::repo::TagKey;

use crate::bitmaps::{ConvertedImage, convert_with};
use crate::{Error, Result};

/// The prefix of every Halo 3 key.
pub const PREFIX: &str = Game::Halo3.prefix();

/// The key of the Halo 3 tag `path` converted to Halo 2 group `group`. Halo 3
/// paths are folded to lower case here, in this one place.
pub fn key(group: FourCC, path: &str) -> Result<TagKey> {
    if path.is_empty() {
        return Err(Error::Invalid("empty tag path".into()));
    }
    if path.to_ascii_lowercase().starts_with(PREFIX) {
        return Err(Error::Invalid(format!("{path}: already has the {PREFIX} prefix")));
    }
    if path.contains(['/', '\t', '\n']) {
        return Err(Error::Invalid(format!("{path}: separators are backslashes; no tabs or newlines")));
    }
    Ok(TagKey::new(group, format!("{PREFIX}{}", path.to_ascii_lowercase())))
}

/// Where converted tags go.
pub trait Sink {
    /// Puts `built`; says what became of it.
    fn put(&mut self, built: &Built) -> Result<Outcome>;
}

/// A [`Sink`] that keeps what it is given.
#[derive(Default)]
pub struct MemorySink {
    /// Every tag put, in order.
    pub tags: Vec<Built>,
}

impl Sink for MemorySink {
    fn put(&mut self, built: &Built) -> Result<Outcome> {
        self.tags.push(built.clone());
        Ok(Outcome::New)
    }
}

/// What an entry reads from and writes to.
pub struct Ctx<'a, R: Read + Seek, S: Sink> {
    /// Where converted tags go.
    pub sink: &'a mut S,
    /// The map and the shared maps its pages are in.
    pub set: &'a mut MapSet<R>,
    /// The map's `play` tag.
    pub play: &'a Play,
    /// The map's `zone` tag.
    pub zone: &'a Zone,
    /// Inflated pages kept between images.
    pub pages: &'a mut Pages,
}

/// One tag put.
#[derive(Debug)]
pub struct Stored {
    /// Its key.
    pub key: TagKey,
    /// What the sink did with it.
    pub outcome: Outcome,
    /// What each image became.
    pub images: Vec<ConvertedImage>,
}

/// Converts the `bitm` `id` of `ctx.set.main` and puts it as
/// `halo3\<path>.bitm`: [`read_bitmap`], [`ReadBitmap::convert`], then the
/// sink.
pub fn to_store<R: Read + Seek, S: Sink>(ctx: &mut Ctx<'_, R, S>, id: h3_map::TagId) -> Result<Stored> {
    let read = read_bitmap(ctx.set, ctx.play, ctx.zone, ctx.pages, id)?;
    let ConvertedBitmap { built, images } = read.convert()?;
    let outcome = ctx.sink.put(&built)?;
    Ok(Stored { key: built.tag.key.clone(), outcome, images })
}

/// A `bitm` read from its map: its tag and each image's pages
/// ([`fetch_levels`]), in image order up to the first that did not read.
/// [`ReadBitmap::convert`] needs no map, so it can run on another thread.
pub struct ReadBitmap {
    name: String,
    key: TagKey,
    bm: Bitmap,
    /// One per image read; a read that panicked keeps its panic, which
    /// [`ReadBitmap::convert`] resumes where the image is converted.
    fetched: Vec<std::thread::Result<std::result::Result<Fetched, h3_map::Error>>>,
    /// Its colours are turned from linear light to gamma 2.
    to_gamma: bool,
}

/// A converted `bitm`, ready for a [`Sink`].
pub struct ConvertedBitmap {
    /// The tag.
    pub built: Built,
    /// What each image became.
    pub images: Vec<ConvertedImage>,
}

/// Reads the `bitm` `id` of `set.main` for [`ReadBitmap::convert`]: the
/// part of [`to_store`] that needs the map.
pub fn read_bitmap<R: Read + Seek>(
    set: &mut MapSet<R>,
    play: &Play,
    zone: &Zone,
    pages: &mut Pages,
    id: h3_map::TagId,
) -> Result<ReadBitmap> {
    let name = set.main.tag_name(id).ok_or(h3_map::Error::TagNotFound)?.to_owned();
    let tag = set.main.read_typed(id)?;
    let bm = Bitmap::read(&tag)?;
    let key = key(FourCC(*b"bitm"), &name)?;
    let mut fetched = Vec::with_capacity(bm.images.len());
    for i in 0..bm.images.len() {
        let one = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetch_levels(set, play, zone, pages, &bm, id, i)));
        let stop = !matches!(one, Ok(Ok(_)));
        fetched.push(one);
        // The conversion stops at this image, so nothing after it is read.
        if stop {
            break;
        }
    }
    Ok(ReadBitmap { name, key, bm, fetched, to_gamma: false })
}

impl ReadBitmap {
    /// Its key, `halo3\<path>.bitm`.
    pub fn key(&self) -> &TagKey {
        &self.key
    }

    /// The bitmap as a tag of its own, `<path>_gamma`, for a Halo 2 shader to
    /// read a picture Halo 3 keeps as linear light (`curve` 3).
    pub fn in_gamma(mut self) -> Result<Self> {
        self.name.push_str("_gamma");
        self.key = key(FourCC(*b"bitm"), &self.name)?;
        self.to_gamma = true;
        Ok(self)
    }

    /// Converts the bitmap and lays it out as its tag. A bitmap names no
    /// other tag, so it has no references but its own datum.
    pub fn convert(self) -> Result<ConvertedBitmap> {
        let ReadBitmap { name, key, bm, fetched, to_gamma } = self;
        let mut fetched: Vec<_> = fetched.into_iter().map(Some).collect();
        let (converted, images) = convert_with(&bm, |i| {
            match fetched.get_mut(i).and_then(Option::take) {
                Some(Ok(levels)) => {
                    let mut levels = levels?.levels()?;
                    if to_gamma && !levels.iter_mut().all(Level::linear_to_gamma) {
                        return Err(Error::Invalid(format!("image {i} is not one that turns to gamma")));
                    }
                    Ok(levels)
                }
                Some(Err(panic)) => std::panic::resume_unwind(panic),
                None => Err(Error::Invalid(format!("image {i} was not read"))),
            }
        })
        .map_err(|e| named(&name, e))?;
        let built = Built::new_in(Game::Halo3, key, &converted.root, &converted.raw, Some(SELF_ID), &Refs::new(), None)?;
        Ok(ConvertedBitmap { built, images })
    }
}

/// Lays out `converted` as the tag `key` and puts it. A bitmap names no other
/// tag, so it has no references but its own datum.
pub fn put_converted<S: Sink>(sink: &mut S, key: TagKey, converted: &Converted) -> Result<Outcome> {
    let built = Built::new_in(Game::Halo3, key, &converted.root, &converted.raw, Some(SELF_ID), &Refs::new(), None)?;
    sink.put(&built)
}

/// `e`, saying which tag it is of.
fn named(name: &str, e: Error) -> Error {
    match e {
        Error::Unsupported(w) => Error::Unsupported(format!("{name}: {w}")),
        Error::Invalid(w) => Error::Invalid(format!("{name}: {w}")),
        e => e,
    }
}
