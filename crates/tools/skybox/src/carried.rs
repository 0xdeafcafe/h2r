//! Tags on their way from one map to another: what they reach and every byte
//! they name, held so that a map can be built with no other open.

use std::borrow::Borrow;
use std::collections::BTreeMap;

use map::{FourCC, TagGroup};
use tags::repo::{Body, Error, LooseTag, Origin, RawRes, TagKey, TagSource, Tree, Value, closure};

use crate::record::whole;
use crate::{Result, bad, of};

/// Tags, their raw bytes and their groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carried {
    tags: BTreeMap<TagKey, LooseTag>,
    raws: BTreeMap<[u8; 32], Vec<u8>>,
    groups: Vec<TagGroup>,
}

impl Carried {
    /// Takes `root` and what it reaches out of `src`. A tag that is here
    /// already stays.
    pub fn take(&mut self, src: &mut dyn TagSource, root: &TagKey) -> Result<()> {
        if self.tags.contains_key(root) {
            return Ok(());
        }
        let reached = closure(src, std::slice::from_ref(root)).map_err(of(root))?;
        if let Some((lost, by)) = reached.missing.iter().next() {
            return Err(bad(format!("{root} needs {lost} (named by {by}), which is not there")));
        }
        for group in src.groups() {
            if !self.groups.iter().any(|g| g.class == group.class) {
                self.groups.push(group);
            }
        }
        for mut tag in reached.tags {
            if self.tags.contains_key(&tag.key) {
                continue;
            }
            // One that is another's bytes goes along as a copy of them.
            if matches!(tag.body, Body::Alias { .. }) {
                tag.body = whole(src, &tag.key)?.body;
            }
            if let Body::Tree(tree) = &mut tag.body {
                if tag.key.group == FourCC(*b"bitm") {
                    leave_low_detail(tree);
                }
                for raw in &mut tree.raws {
                    if !self.raws.contains_key(&raw.hash) {
                        self.raws.insert(raw.hash, src.raw(raw).map_err(of(&tag.key))?);
                    }
                    // A map reads only some of the shared files, so the bytes
                    // go with the tag.
                    raw.origin = Origin::Local;
                }
            }
            self.tags.insert(tag.key.clone(), tag);
        }
        Ok(())
    }

    /// Adds a copy of the shader `from` called `to`, with other bitmaps in
    /// place of some of its own: `swaps` has a bitmap, the one that takes its
    /// place, and that one's `lod_offset`.
    pub fn copy_shader(&mut self, from: &TagKey, to: TagKey, swaps: &[(TagKey, TagKey, f32)]) -> Result<()> {
        /// An element of a shader's bitmaps, and where its `lod_offset` is.
        const BITMAP: u32 = 0xc;
        const LOD_OFFSET: usize = 8;
        let mut tag = self.tags.get(from).cloned().ok_or_else(|| bad(format!("{from} was not taken along")))?;
        let Body::Tree(tree) = &mut tag.body else { return Err(bad(format!("{from} has no bytes of its own"))) };
        for node in &mut tree.nodes {
            for (at, value) in &mut node.fields {
                let Value::Ref(named) = value else { continue };
                let Some((_, new, lod)) = swaps.iter().find(|s| s.0 == *named) else { continue };
                *named = new.clone();
                if node.size == BITMAP {
                    let start = (*at / BITMAP * BITMAP) as usize + LOD_OFFSET;
                    if let Some(bytes) = node.bytes.get_mut(start..start + 4) {
                        bytes.copy_from_slice(&lod.to_le_bytes());
                    }
                }
            }
        }
        tag.key = to.clone();
        self.tags.insert(to, tag);
        Ok(())
    }

    pub fn get(&self, key: &TagKey) -> Option<&LooseTag> {
        self.tags.get(key)
    }

    /// The bytes that go along.
    pub fn bytes(&self) -> usize {
        self.raws.values().map(Vec::len).sum()
    }

    /// It as a source to build from.
    pub fn source(&self) -> impl TagSource + '_ {
        Taken(self)
    }

    /// The same of it whole, for what must outlive it.
    pub fn into_source(self) -> impl TagSource + 'static {
        Taken(self)
    }
}

/// Clears where a bitmap's small pictures are in its own map's one region of
/// them: another map has other pictures there. The game then draws the bitmap
/// from its own pixels at every size, as it does one with none.
fn leave_low_detail(tree: &mut Tree) {
    /// `bitm`: the images, and in one of them the place and the size.
    const IMAGES: u32 = 0x44;
    const IMAGE: usize = 0x74;
    const PLACE: std::ops::Range<usize> = 0x60..0x68;
    let images = tree.nodes.first().and_then(|root| {
        root.fields.iter().find_map(|(at, v)| match v {
            Value::Block(node) if *at == IMAGES => Some(*node as usize),
            _ => None,
        })
    });
    if let Some(images) = images.and_then(|n| tree.nodes.get_mut(n)) {
        for image in images.bytes.chunks_exact_mut(IMAGE) {
            image[PLACE].fill(0);
        }
    }
}

struct Taken<C>(C);

impl<C: Borrow<Carried>> TagSource for Taken<C> {
    fn keys(&self) -> Vec<TagKey> {
        self.0.borrow().tags.keys().cloned().collect()
    }

    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.borrow().tags.get(key).cloned())
    }

    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        let bytes = self.0.borrow().raws.get(&raw.hash).cloned();
        bytes.ok_or_else(|| Error::Invalid(format!("raw resource {} was not taken along", tags::repo::hex(&raw.hash))))
    }

    fn groups(&self) -> Vec<TagGroup> {
        self.0.borrow().groups.clone()
    }
}
