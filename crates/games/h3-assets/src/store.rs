//! Halo 3 bitmaps into a tag store, under `halo3\` keys
//! (`docs/games/h3/bitmaps.md`, "Store").
//!
//! The entry [`to_store`] reads one `bitm` of a map set, converts it
//! ([`crate::bitmaps`]) and puts it through a [`Sink`]. The Halo 1 store
//! (`h1_store::Store`) is wired to `halo1\` keys, its own `<store>/halo1/`
//! files and Halo 1 sources, so it is not a [`Sink`] yet; the doc lists what
//! to parameterise. [`MemorySink`] is the sink the tests use.

use std::io::{Read, Seek};

use h1_assets::models::{Converted, SELF_ID};
use h1_store::key::Game;
use h1_store::{Built, Outcome, Refs};
use h3_map::bitmap::{Bitmap, Pages, read_levels};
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
/// `halo3\<path>.bitm`.
pub fn to_store<R: Read + Seek, S: Sink>(ctx: &mut Ctx<'_, R, S>, id: h3_map::TagId) -> Result<Stored> {
    let name = ctx.set.main.tag_name(id).ok_or(h3_map::Error::TagNotFound)?.to_owned();
    let tag = ctx.set.main.read_typed(id)?;
    let bm = Bitmap::read(&tag)?;
    let key = key(FourCC(*b"bitm"), &name)?;
    let (set, play, zone, pages) = (&mut *ctx.set, ctx.play, ctx.zone, &mut *ctx.pages);
    let (converted, images) = convert_with(&bm, |i| Ok(read_levels(set, play, zone, pages, &bm, id, i)?)).map_err(|e| named(&name, e))?;
    let outcome = put_converted(ctx.sink, key.clone(), &converted)?;
    Ok(Stored { key, outcome, images })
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
