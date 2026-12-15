//! What a level conversion's set reads for the tag store
//! ([`crate::level`]): which of its tags the conversion built or changed
//! ([`changed`]), and which words of a tree name a tag ([`datum_words`]);
//! and the share scope of the groups that keep their blocks to themselves
//! ([`scope_shares`]).

use std::collections::HashSet;
use std::io::{Read, Seek};

use map::build::{Block, FixupKind, TagPayload, TagSet};
use map::{FourCC, Map, TagId};
use tags::repo::TagKey;
use tags::schema::{Field, Struct};

/// The groups a level conversion writes itself rather than reading them
/// from a source: the scenario, its BSPs and lightmaps, and a BSP's wide
/// geometry (`wgeo`, at the BSP's path: `tags::repo::companion`).
pub const BUILT_HERE: [&[u8; 4]; 4] = [b"scnr", b"sbsp", b"ltmp", b"wgeo"];

/// The keys of `set` a conversion built or changed: built or aliased, or
/// pinned with bytes unlike the same tag's in `base` (the retail map the
/// set is pinned on). The scenario and BSPs aside ([`BUILT_HERE`]).
pub fn changed<R: Read + Seek>(base: &mut Map<R>, set: &TagSet) -> HashSet<TagKey> {
    let mut out = HashSet::new();
    for s in &set.slots {
        let Some(t) = &s.tag else { continue };
        if built_here(t.group) {
            continue;
        }
        let edited = match &t.payload {
            TagPayload::Built(_) | TagPayload::Alias { .. } => true,
            TagPayload::Pinned { bytes, .. } => base
                .tag(t.id)
                .ok()
                .filter(|b| b.name == s.name && b.group == t.group)
                .map(|b| b.id)
                .is_none_or(|id| base.read_tag_bytes(id).ok().as_deref() != Some(bytes)),
            TagPayload::Empty => false,
        };
        if edited {
            out.insert(TagKey::new(t.group, s.name.clone().unwrap_or_default()));
        }
    }
    out
}

pub(crate) fn key_of(set: &TagSet, id: TagId) -> Option<TagKey> {
    let s = set.slots.get(id.index())?;
    let t = s.tag.as_ref().filter(|t| t.id == id)?;
    Some(TagKey::new(t.group, s.name.clone().unwrap_or_default()))
}

fn built_here(g: FourCC) -> bool {
    BUILT_HERE.iter().any(|b| g == FourCC(**b))
}

/// The offsets in `b` (elements of `s`) of the schema's reference datums:
/// a [`Field::TagRef`]'s datum (`+4`) and a [`Field::TagId`].
fn ref_words(b: &Block, s: &Struct) -> Vec<usize> {
    let size = s.size.max(1) as usize;
    let mut out = Vec::new();
    for i in 0..b.bytes.len() / size {
        for (&o, f) in &s.fields {
            match f {
                Field::TagRef => out.push(i * size + o as usize + 4),
                Field::TagId => out.push(i * size + o as usize),
                _ => {}
            }
        }
    }
    out.retain(|&k| k + 4 <= b.bytes.len());
    out
}

/// The words of `b` that may name a datum of `set`: in the scenario's tree
/// (`untyped`) every 4-aligned word (the scripts' atoms, the simulation
/// table); elsewhere the schema's reference words (`s`) and every word
/// laid out as a reference, the group of the tag it names just before it.
/// A bare word match would take a BSP's vertex index pairs for datums.
pub(crate) fn datum_words(b: &Block, s: Option<&Struct>, set: &TagSet, untyped: bool) -> Vec<usize> {
    let all = (0..b.bytes.len() / 4 * 4).step_by(4);
    if untyped {
        return all.collect();
    }
    let word = |k: usize| u32::from_le_bytes(b.bytes[k..k + 4].try_into().expect("4"));
    let mut out: Vec<usize> = all
        .filter(|&k| k >= 4)
        .filter(|&k| {
            key_of(set, TagId(word(k))).is_some_and(|key| {
                let g = word(k - 4);
                g == u32::from_le_bytes(key.group.0) || g == u32::from_be_bytes(key.group.0)
            })
        })
        .collect();
    out.extend(s.map(|s| ref_words(b, s)).unwrap_or_default());
    out.sort_unstable();
    out.dedup();
    out
}

/// The layout of the child block at `offset` of a block of `s` elements.
pub(crate) fn child_struct(s: &Struct, offset: u32) -> Option<&Struct> {
    match s.fields.get(&(offset % s.size.max(1)))? {
        Field::Block(c) => Some(c),
        _ => None,
    }
}

/// Groups whose tags keep every block inside their own bytes, sharing only
/// within themselves (`ugh!` not at all: its reader takes no overlap). Our
/// readers take these tags' bytes alone (`tags::DecodedTag` for bitmaps,
/// `h1_assets::sounds::gestalt::SoundGestalt::decode`), and retail never shares
/// across them (V, 2026-11-18, 05a, Coagulation, 03a and 07a: no `bitm` or
/// `ugh!` array outside its tag). Every other group shares equal blocks
/// across tags, as retail does in 25 to 28 groups per map (05a: 377,044
/// bytes of `effe` arrays and 245,966 of `shad` lie in other tags).
pub const SELF_CONTAINED: [&[u8; 4]; 2] = [b"bitm", b"ugh!"];

/// Applies [`SELF_CONTAINED`] to `set`'s built tags.
pub fn scope_shares(set: &mut TagSet) {
    for slot in &mut set.slots {
        if let Some(t) = slot.tag.as_mut()
            && SELF_CONTAINED.iter().any(|g| t.group == FourCC(**g))
            && let TagPayload::Built(b) = &mut t.payload
        {
            let ugh = t.group == FourCC(*b"ugh!");
            own_shares(b, t.id.0, ugh);
        }
    }
}

/// Scope `b`'s share keys to the tag `owner` (or drop them, `none`).
fn own_shares(b: &mut Block, owner: u32, none: bool) {
    if none {
        b.share = None;
    }
    if let Some(k) = &mut b.share {
        *k = k.rotate_left(17) ^ u64::from(owner).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    for f in &mut b.fixups {
        if let FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) =
            &mut f.kind
        {
            own_shares(child, owner, none);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::CacheType;

    fn tag(set: &mut TagSet, group: &[u8; 4], name: &str) -> TagId {
        let g = FourCC(*group);
        set.add_group(g, None, None);
        let child = Block::new(vec![7; 16]).shared(42);
        let mut root = Block::zeroed(8);
        root.block(0, 1, child);
        set.add_tag(g, name, TagPayload::Built(root)).unwrap()
    }

    fn key(set: &TagSet, id: TagId) -> Option<u64> {
        let TagPayload::Built(b) = &set.tag(id).unwrap().payload else {
            unreachable!()
        };
        match &b.fixups[0].kind {
            FixupKind::Block { child, .. } => child.share,
            _ => unreachable!(),
        }
    }

    #[test]
    fn bitmaps_and_the_gestalt_keep_their_blocks_to_themselves() {
        let mut set = TagSet::new(CacheType::Multiplayer, "m", "s");
        let (e1, e2) = (tag(&mut set, b"effe", "a"), tag(&mut set, b"effe", "b"));
        let (b1, b2) = (tag(&mut set, b"bitm", "a"), tag(&mut set, b"bitm", "b"));
        let u = tag(&mut set, b"ugh!", "g");
        scope_shares(&mut set);
        // Effects share across tags, as retail's do.
        assert_eq!(key(&set, e1), Some(42));
        assert_eq!(key(&set, e2), Some(42));
        // Bitmaps share only within themselves, never with each other or
        // with another group.
        let (k1, k2) = (key(&set, b1), key(&set, b2));
        assert!(k1.is_some() && k2.is_some());
        assert_ne!(k1, k2);
        assert_ne!(k1, Some(42));
        // The gestalt shares nothing.
        assert_eq!(key(&set, u), None);
    }

    #[test]
    fn only_words_laid_out_as_references_name_tags_outside_the_scenario() {
        let mut set = TagSet::new(CacheType::Multiplayer, "m", "s");
        let shad = tag(&mut set, b"shad", "cliff");
        let mut bytes = Vec::new();
        // A word that happens to equal the datum (a pair of vertex indices).
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&shad.0.to_le_bytes());
        // The same datum laid out as a reference: its group, then the datum.
        bytes.extend_from_slice(&u32::from_le_bytes(*b"shad").to_le_bytes());
        bytes.extend_from_slice(&shad.0.to_le_bytes());
        let b = Block::new(bytes);
        assert_eq!(datum_words(&b, None, &set, false), vec![12]);
        // In the scenario's tree every word may be a datum.
        assert_eq!(datum_words(&b, None, &set, true), vec![0, 4, 8, 12]);
    }
}
