//! Assets into the tag store (docs/games/h1/asset-store.md, "Assets into the
//! store"): the context every `to_store` entry shares.
//!
//! A `to_store` entry reads one Halo 1 tag of one map, converts it to the
//! Halo 2 tag(s) the entry names, with every reference a `halo1\` key or a
//! Halo 2 template key, and puts each through [`h1_store::Store::put_built`].
//! It never reads the level the tag was found in. The module entries are
//! `bitmaps::store`, `sounds::store`, `models::store`, `sky::store` and
//! `text::store`; `h1_convert` has the shader, lens and dispatch entries.

use std::fmt::Display;

use h1_map::{H1Map, Tag};
use h1_store::{Built, Outcome, Refs, Source, Store, key};
use map::{FourCC, TagId};
use tags::repo::TagKey;

use crate::models::Converted;

/// Version of the converters' output; part of every inputs hash. Raised
/// when a `to_store` entry's output changes for the same source.
pub const CONVERTER: u32 = 17;

/// Why a tag did not go into the store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The store refused.
    #[error(transparent)]
    Store(#[from] h1_store::Error),
    /// The conversion failed.
    #[error("map {map}: {tag}: {why}")]
    Convert {
        /// The map (source stem).
        map: String,
        /// The tag, as `<group> <path>`.
        tag: String,
        /// What went wrong.
        why: String,
    },
    /// No converter handles the tag's group.
    #[error("map {map}: no converter handles {group} {path}")]
    Unhandled {
        /// The map (source stem).
        map: String,
        /// The group.
        group: String,
        /// The tag's path.
        path: String,
    },
}

/// Result alias for the `to_store` entries.
pub type Result<T> = std::result::Result<T, Error>;

/// One tag put into the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// Its key.
    pub key: TagKey,
    /// What the store did with it.
    pub outcome: Outcome,
}

/// What a `to_store` entry reads from and writes to.
pub struct Ctx<'a> {
    /// The store.
    pub store: &'a mut Store,
    /// The source map's entry, for the dedup rows.
    pub source: &'a Source,
    /// The source map.
    pub map: &'a H1Map,
}

impl Ctx<'_> {
    /// The key of `tag` converted to Halo 2 group `group`.
    pub fn key(&self, tag: &Tag, group: &[u8; 4]) -> Result<TagKey> {
        self.key_of(&tag.name, group, tag)
    }

    /// The key for the Halo 1 path `path` (a tag `tag` of this map names
    /// it).
    pub fn key_of(&self, path: &str, group: &[u8; 4], tag: &Tag) -> Result<TagKey> {
        key::key(FourCC(*group), &path.to_ascii_lowercase()).map_err(|e| self.fail(tag, e))
    }

    /// The key of a part of `tag` (a second tag of one group).
    pub fn part(&self, tag: &Tag, group: &[u8; 4], part: &str) -> Result<TagKey> {
        key::part(FourCC(*group), &tag.name.to_ascii_lowercase(), part)
            .map_err(|e| self.fail(tag, e))
    }

    /// A conversion error of `tag`.
    pub fn fail(&self, tag: &Tag, why: impl Display) -> Error {
        Error::Convert {
            map: self.source.stem.clone(),
            tag: format!("{} {}", tag.group, tag.name),
            why: why.to_string(),
        }
    }

    /// The error for a group nothing handles.
    pub fn unhandled(&self, tag: &Tag) -> Error {
        Error::Unhandled {
            map: self.source.stem.clone(),
            group: tag.group.to_string(),
            path: tag.name.clone(),
        }
    }

    /// Puts `built`.
    pub fn put(&mut self, built: &Built) -> Result<Stored> {
        let outcome = self.store.put_built(self.source, CONVERTER, built)?;
        Ok(Stored {
            key: built.tag.key.clone(),
            outcome,
        })
    }

    /// Lays out and puts a converted tag as `key`; `refs` names the keys
    /// its datums stand for, `payload` rides along ([`Built::new`]).
    pub fn put_converted(
        &mut self,
        tag: &Tag,
        key: TagKey,
        c: &Converted,
        refs: &Refs,
        payload: Option<&[u8]>,
    ) -> Result<Stored> {
        let built = Built::new(key, &c.root, &c.raw, Some(crate::models::SELF_ID), refs, payload)
            .map_err(|e| self.fail(tag, e))?;
        self.put(&built)
    }
}

/// The datum standing for the tag a Halo 1 reference of `map` names, as a
/// key of Halo 2 group `group` (`None` for a null reference).
pub fn ref_key(
    ctx: &Ctx<'_>,
    tag: &Tag,
    target: h1_map::TagId,
    group: &[u8; 4],
) -> Result<Option<TagKey>> {
    if target.is_none() {
        return Ok(None);
    }
    let t = ctx.map.tag(target).map_err(|e| ctx.fail(tag, e))?;
    ctx.key(t, group).map(Some)
}

/// The key of the shader `target`, which a tag of this map names: Halo 1's
/// own `halo1\<path>.<group>` when its group is one of `native` (the
/// shaders stored as they are, `h1_convert::h1_shaders`), else the converted
/// `halo1\<path>.shad`. `None` for a null reference.
pub fn shader_key(
    ctx: &Ctx<'_>,
    tag: &Tag,
    target: h1_map::TagId,
    native: &[[u8; 4]],
) -> Result<Option<TagKey>> {
    if target.is_none() {
        return Ok(None);
    }
    let t = ctx.map.tag(target).map_err(|e| ctx.fail(tag, e))?;
    let code = t.group.0.to_be_bytes();
    let group = if native.contains(&code) { code } else { *b"shad" };
    ctx.key(t, &group).map(Some)
}

/// `refs.id(key)`, or the null datum.
pub fn datum(refs: &mut Refs, key: Option<&TagKey>) -> TagId {
    key.map_or(TagId::NULL, |k| refs.id(k))
}
