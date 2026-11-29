//! Sounds from the tag repository: the answer a copied closure's `snd!`
//! tags need (`tags::repo::build::SoundAnswer`).
//!
//! A `snd!` in the repository is the 20 bytes its map had, indexing that
//! map's `ugh!`, which the repository holds as a tag of its own (the map's
//! variant, `TagRepo::for_map`). [`loose_gestalt`] reads that `ugh!` as a
//! [`SoundGestalt`] whose raw pointers and import names are handles into
//! the tables it returns, and [`RepoSounds`] merges the entries a sound
//! names into the destination set's gestalt with [`merge_sound`], copying
//! the chunks' resources from the repository's raw store.
//!
//! | In the `ugh!` tag | In the [`SoundGestalt`] read from it |
//! |---|---|
//! | a chunk's or extra info's local resource | a `Stored` pointer below 2^30: an index into [`Loose::raws`] |
//! | one in a shared cache | the pointer word the map stores, kept as it is |
//! | an import name (a string ID) | a `u32` index into [`Loose::strings`] |
use std::collections::HashMap;

use map::build::{RawId, TagSet};
use map::{RawPointer, ResourceFile};
use tags::bytes::u32_at;
use tags::repo::build::{RAW_ALIGN, SoundAnswer};
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagKey, TagSource, Tree, Value};

use crate::sounds::gestalt::{
    Child, Chunk, ChunkPointer, DEFAULT_NAME, HEADER_LEN, Nested, STRIDES, SoundGestalt,
    blocks, child_blocks,
};
use crate::sounds::merge::{MergeMap, merge_sound};
use crate::sounds::{Error, Result};

/// A sound gestalt read from the repository.
#[derive(Debug, Clone, Default)]
pub struct Loose {
    pub gestalt: SoundGestalt,
    /// The local resources the chunks and extra infos name, by handle.
    pub raws: Vec<RawRes>,
    /// The import names, by handle.
    pub strings: Vec<String>,
}

/// An extra info's raw pointer and its size.
const EXTRA_RAW: usize = 8;

/// The field of `node` at byte `at`.
fn field(node: &Node, at: usize) -> Option<&Value> {
    node.fields
        .iter()
        .find(|(o, _)| *o as usize == at)
        .map(|(_, v)| v)
}

/// The child node a block or data field of `node` at `at` names, if it is
/// set.
fn child_of<'t>(
    tree: &'t Tree,
    node: &Node,
    at: usize,
) -> std::result::Result<Option<&'t Node>, &'static str> {
    match field(node, at) {
        None => Ok(None),
        Some(Value::Block(c) | Value::Data(c)) => tree
            .nodes
            .get(*c as usize)
            .map(Some)
            .ok_or("a block names a node the tag lacks"),
        Some(_) => Err("a block field is not a block"),
    }
}

/// `tag`, a `ugh!` as the repository holds it, as a [`SoundGestalt`] with
/// its pointers and names as handles ([`Loose`]).
pub fn loose_gestalt(tag: &LooseTag) -> Result<Loose> {
    let bad = |what: &str| Error::Invalid(format!("{}: {what}", tag.key));
    let tree: &Tree = match &tag.body {
        Body::Tree(t) => t,
        Body::Alias { .. } => return Err(bad("an alias, not a sound gestalt")),
    };
    let root = tree.nodes.first().ok_or_else(|| bad("no root element"))?;
    if root.bytes.len() != HEADER_LEN {
        return Err(bad("the header is not 0x58 bytes"));
    }
    let child = |node: &'_ Node, at: usize| child_of(tree, node, at).map_err(|why| bad(why));
    let mut out = Loose::default();
    // The handle of a raw resource: an index for a local one, the stored
    // pointer word for one in a shared cache.
    let handle = |out: &mut Loose, index: u32| -> Result<u32> {
        let raw = tree
            .raws
            .get(index as usize)
            .ok_or_else(|| bad("a pointer names a raw resource the tag lacks"))?;
        Ok(match raw.origin {
            Origin::Local => match out.raws.iter().position(|r| r.hash == raw.hash) {
                Some(i) => i as u32,
                None => {
                    out.raws.push(raw.clone());
                    (out.raws.len() - 1) as u32
                }
            },
            Origin::External { file, offset } => {
                debug_assert!(file != ResourceFile::Local);
                RawPointer { file, offset }.encode()
            }
        })
    };
    for i in 0..11 {
        let Some(node) = child(root, i * 8)? else {
            continue;
        };
        let stride = STRIDES[i];
        let count = if i == blocks::RUNTIME_PERMUTATION_FLAGS {
            node.bytes.len()
        } else {
            node.bytes.len() / stride
        };
        if i != blocks::RUNTIME_PERMUTATION_FLAGS && node.bytes.len() != count * stride {
            return Err(bad(&format!("block {i} is not whole elements")));
        }
        if i == blocks::CHUNKS {
            for k in 0..count {
                let at = k * stride;
                let pointer = match field(node, at) {
                    Some(Value::Raw(r)) => handle(&mut out, *r)?,
                    _ => u32_at(&node.bytes, at),
                };
                let mut size = u32_at(&node.bytes, at + 4);
                if size & 0x7fff_ffff == 0
                    && let Some(Value::Raw(r)) = field(node, at)
                {
                    size |= tree.raws[*r as usize].len;
                }
                out.gestalt.chunks.push(Chunk {
                    pointer: ChunkPointer::Stored(pointer),
                    size,
                    runtime: u32_at(&node.bytes, at + 8),
                });
            }
        } else if !child_blocks(i).is_empty() {
            for k in 0..count {
                let at = k * stride;
                let mut e = Nested {
                    bytes: node.bytes[at..at + stride].to_vec(),
                    children: Vec::new(),
                };
                if i == blocks::EXTRA_INFOS
                    && let Some(Value::Raw(r)) = field(node, at + EXTRA_RAW)
                {
                    let h = handle(&mut out, *r)?;
                    e.bytes[EXTRA_RAW..EXTRA_RAW + 4].copy_from_slice(&h.to_le_bytes());
                    if u32_at(&e.bytes, EXTRA_RAW + 4) == 0 {
                        let len = tree.raws[*r as usize].len;
                        e.bytes[EXTRA_RAW + 4..EXTRA_RAW + 8].copy_from_slice(&len.to_le_bytes());
                    }
                }
                for &(off, size) in child_blocks(i) {
                    let held = child(node, at + off)?;
                    let n = u32_at(&node.bytes, at + off) as usize;
                    let bytes = held.map(|c| c.bytes.clone()).unwrap_or_default();
                    if n > 0 && (size == 0 || bytes.len() != n * size) {
                        return Err(bad(&format!(
                            "block {i} element {k}: a child block of {n} elements this layout cannot hold"
                        )));
                    }
                    e.bytes[off..off + 8].fill(0);
                    e.children.push(Child {
                        count: n as u32,
                        bytes,
                    });
                }
                out.gestalt.nested[i].push(e);
            }
        } else if i == blocks::IMPORT_NAMES {
            let mut bytes = Vec::with_capacity(node.bytes.len());
            for k in 0..count {
                let at = k * stride;
                let id = match field(node, at) {
                    Some(Value::String(s)) => match out.strings.iter().position(|t| t == s) {
                        Some(p) => p,
                        None => {
                            out.strings.push(s.clone());
                            out.strings.len() - 1
                        }
                    },
                    // A zero string ID: the empty name.
                    _ => {
                        let p = out.strings.iter().position(String::is_empty);
                        p.unwrap_or_else(|| {
                            out.strings.push(String::new());
                            out.strings.len() - 1
                        })
                    }
                };
                bytes.extend_from_slice(&(id as u32).to_le_bytes());
            }
            out.gestalt.flat[i] = bytes;
        } else {
            out.gestalt.flat[i] = node.bytes.clone();
        }
    }
    Ok(out)
}

/// [`SoundAnswer`] over the repository: the sounds of a closure take their
/// entries from their donor map's gestalt into the destination set's.
///
/// The destination's gestalt is read from the set at the first sound and
/// kept; [`Self::finish`] installs it when any sound came. Name the donor
/// before each copy ([`Self::from_donor`]): a sound's indices are into that
/// map's gestalt.
#[derive(Default)]
pub struct RepoSounds {
    /// The donor the next sounds come from, and its gestalt's key.
    current: Option<(String, TagKey)>,
    /// Each donor's gestalt, read when its first sound is placed.
    loaded: HashMap<String, Loose>,
    /// The destination's gestalt, as merged so far.
    base: Option<SoundGestalt>,
    /// Chunk resources already copied, by donor and handle.
    raws: HashMap<(String, u32), RawId>,
    /// Sounds placed.
    pub merged: usize,
    /// Chunk resources copied into the set, and their bytes.
    pub raw: (usize, u64),
}

impl RepoSounds {
    /// The sounds placed from now on are `donor`'s, whose gestalt is the
    /// repository's tag `ugh`.
    pub fn from_donor(&mut self, donor: &str, ugh: TagKey) {
        self.current = Some((donor.to_owned(), ugh));
    }

    /// The donor has no sound gestalt: a sound placed from now on is an
    /// error naming it.
    pub fn no_donor(&mut self) {
        self.current = None;
    }

    /// Install the merged gestalt into `set`, when a sound was placed.
    pub fn finish(&mut self, set: &mut TagSet) -> Result<()> {
        if self.merged > 0
            && let Some(g) = &self.base
        {
            g.install(set, DEFAULT_NAME)?;
        }
        Ok(())
    }
}

/// [`MergeMap`] from a loose gestalt's handles into a set.
struct ToSet<'a> {
    donor: &'a str,
    loaded: &'a Loose,
    set: &'a mut TagSet,
    src: &'a mut dyn TagSource,
    raws: &'a mut HashMap<(String, u32), RawId>,
    copied: &'a mut (usize, u64),
}

impl MergeMap for ToSet<'_> {
    fn name(&mut self, id: u32) -> Result<u32> {
        let s = self
            .loaded
            .strings
            .get(id as usize)
            .ok_or_else(|| Error::Invalid(format!("snd!: import name {id}")))?;
        Ok(self.set.intern(s)?)
    }

    fn raw(&mut self, pointer: ChunkPointer, _size: u32) -> Result<ChunkPointer> {
        let ChunkPointer::Stored(p) = pointer else {
            return Ok(pointer);
        };
        // A resource in a shared cache stays where it is.
        if p >> 30 != 0 {
            return Ok(pointer);
        }
        if let Some(&id) = self.raws.get(&(self.donor.to_owned(), p)) {
            return Ok(ChunkPointer::Local(id));
        }
        let raw = self
            .loaded
            .raws
            .get(p as usize)
            .ok_or_else(|| Error::Invalid(format!("snd!: resource handle {p}")))?;
        let bytes = self
            .src
            .raw(raw)
            .map_err(|e| Error::Invalid(format!("snd!: a chunk's resource: {e}")))?;
        self.copied.0 += 1;
        self.copied.1 += bytes.len() as u64;
        let id = self.set.add_raw(bytes, RAW_ALIGN);
        self.raws.insert((self.donor.to_owned(), p), id);
        Ok(ChunkPointer::Local(id))
    }
}

impl SoundAnswer for RepoSounds {
    fn place(
        &mut self,
        set: &mut TagSet,
        src: &mut dyn TagSource,
        tag: &LooseTag,
    ) -> tags::repo::Result<Vec<u8>> {
        let invalid = |e: Error| tags::repo::Error::Invalid(format!("{}: {e}", tag.key));
        let (donor, ugh) = self.current.clone().ok_or_else(|| {
            tags::repo::Error::Invalid(format!("{}: no donor map is named for its gestalt", tag.key))
        })?;
        if !self.loaded.contains_key(&donor) {
            let held = src.read(&ugh)?.ok_or_else(|| {
                tags::repo::Error::Invalid(format!(
                    "{}: {donor}'s sound gestalt {ugh} is not in the repository",
                    tag.key
                ))
            })?;
            let loose = loose_gestalt(&held).map_err(invalid)?;
            self.loaded.insert(donor.clone(), loose);
        }
        if self.base.is_none() {
            self.base = Some(SoundGestalt::from_set(set).map_err(invalid)?);
        }
        let header = match &tag.body {
            Body::Tree(t) => t.nodes.first().map(|n| n.bytes.clone()).unwrap_or_default(),
            Body::Alias { .. } => Vec::new(),
        };
        let owner = SoundGestalt::owner(set, DEFAULT_NAME).map_err(invalid)?.0;
        let loaded = &self.loaded[&donor];
        let mut answer = ToSet {
            donor: &donor,
            loaded,
            set,
            src,
            raws: &mut self.raws,
            copied: &mut self.raw,
        };
        let out = merge_sound(
            &loaded.gestalt,
            &header,
            self.base.as_mut().expect("read above"),
            owner,
            &mut answer,
        )
        .map_err(invalid)?;
        self.merged += 1;
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
