//! Source fingerprints: what a conversion reads from a Halo 1 map, hashed
//! before it runs (docs/games/h1/asset-store.md, "Conversion memo").
//!
//! A [`SourceIndex`] is one map's tags with each one's references
//! (`crate::refs::scan`), its address-free hash and its content hash, each
//! worked out once and shared by every conversion of the map: the object
//! stage's inputs hashes ([`crate::to_store`]) and the fingerprints.
//!
//! | Part | Hashed |
//! |---|---|
//! | a tag | group, path, its bytes with addresses taken out (references by the target's path) |
//! | a `bitm` | also the bytes of every image's pixels, wherever they are (the map, `bitmaps.map`) |
//! | a root | the closure of its references, each tag as above, sorted by group and path |
//! | an object root | also every tag sharing a path with one in the closure, and theirs, to a fixed point (the inputs hash of each key it puts reads them) |
//! | the map | the cache version, the bump palette |
//!
//! What a conversion reads of the globals (`matg`) is not known before it
//! runs. It is noted as it reads (`h1_map::Reads`) and kept beside the
//! result as its needs ([`SourceIndex::needs`]); a map is given a result
//! whose needs it holds ([`SourceIndex::holds`]):
//!
//! | Read | Need |
//! |---|---|
//! | nothing outside the closure | none |
//! | a reference of the globals, asked for on its own | `globals+<where>`: how many rows, and the closure of what each names |
//! | anything else: the globals' bytes, a tag no reference led to, the map's list of tags | `globals`: the closure of the globals whole |
//!
//! A tag whose bytes or pixels do not read has no hash: the root reaching
//! it has no fingerprint and converts every time.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use h1_map::{GlobalsRefs, Group, H1Map, Reads, Tag, TagId, TagRef, Version};
use h1_store::{Fingerprint, Need};
use sha2::{Digest, Sha256};

use crate::Result;

/// Raised when what a fingerprint covers changes.
pub const SCHEME: u32 = 4;

/// The scheme of an older store, whose converters shared one version: it
/// had the closure of the globals in every fingerprint.
const SHARED_SCHEME: u32 = 3;

/// The need of the globals whole; one part of them is this, `+` and
/// [`GlobalsRefs::word`].
pub const GLOBALS: &str = "globals";

/// A conversion a fingerprint is of.
#[derive(Clone, Copy)]
pub enum Work<'w> {
    /// An asset, by its route: the bytes that pick the converter and its
    /// options.
    Asset(&'w [u8]),
    /// An object, with the hash of the Halo 2 templates and tables.
    Object(&'w [u8; 32]),
}

impl Work<'_> {
    /// Whether it reads every tag sharing a path with one it reaches.
    fn same_path(self) -> bool {
        matches!(self, Self::Object(_))
    }
}

/// One map's tags, their references and hashes, each found once.
pub struct SourceIndex<'a> {
    h1: &'a H1Map,
    by_name: HashMap<&'a str, Vec<&'a Tag>>,
    scans: HashMap<u32, Vec<TagId>>,
    free: HashMap<u32, [u8; 32]>,
    content: HashMap<u32, std::result::Result<[u8; 32], String>>,
    held: HashMap<String, Option<[u8; 32]>>,
}

impl<'a> SourceIndex<'a> {
    /// The index of `h1`; nothing is read until asked.
    pub fn new(h1: &'a H1Map) -> Self {
        let mut by_name: HashMap<&str, Vec<&Tag>> = HashMap::new();
        for t in h1.tags() {
            by_name.entry(t.name.as_str()).or_default().push(t);
        }
        Self {
            h1,
            by_name,
            scans: HashMap::new(),
            free: HashMap::new(),
            content: HashMap::new(),
            held: HashMap::new(),
        }
    }

    /// The map.
    pub fn map(&self) -> &'a H1Map {
        self.h1
    }

    /// The tags of the longest prefix of `name` (cut at a `\` or `_`) that
    /// names any: a converter's variant (`<path>_meter`, `<path>\upper`)
    /// has its source's inputs.
    pub fn of(&self, name: &str) -> Vec<&'a Tag> {
        let mut n = name;
        loop {
            if let Some(v) = self.by_name.get(n) {
                return v.clone();
            }
            match n.rfind(['\\', '_']) {
                Some(i) if i > 0 => n = &n[..i],
                _ => return Vec::new(),
            }
        }
    }

    /// The tags `t` references. A tag in a Custom Edition resource map has
    /// none to follow.
    pub fn refs(&mut self, t: &Tag) -> Result<Vec<&'a Tag>> {
        if t.resource.is_some() {
            return Ok(Vec::new());
        }
        if !self.scans.contains_key(&t.id.0) {
            let data = self
                .h1
                .tag_data(t)
                .map_err(|e| crate::Error::Invalid(format!("{} {}: {e}", t.group, t.name)))?;
            let ids = crate::refs::scan(self.h1, data)
                .into_iter()
                .filter_map(|f| f.tag)
                .collect();
            self.scans.insert(t.id.0, ids);
        }
        Ok(self.scans[&t.id.0]
            .iter()
            .filter_map(|id| self.h1.tag(*id).ok())
            .collect())
    }

    /// `t`'s bytes with addresses taken out, hashed: a word inside the
    /// tag's own data becomes its offset, a reference field becomes its
    /// group and the referenced tag's path. A tag in a Custom Edition
    /// resource map is hashed as it is (its addresses are offsets already).
    pub fn address_free(&mut self, t: &Tag) -> Result<[u8; 32]> {
        if let Some(h) = self.free.get(&t.id.0) {
            return Ok(*h);
        }
        let h = address_free(self.h1, t)?;
        self.free.insert(t.id.0, h);
        Ok(h)
    }

    /// [`SourceIndex::address_free`], and for a `bitm` every image's
    /// pixels: what a converter reading the tag can see.
    pub fn content(&mut self, t: &Tag) -> std::result::Result<[u8; 32], String> {
        if let Some(h) = self.content.get(&t.id.0) {
            return h.clone();
        }
        let h = self.content_of(t);
        self.content.insert(t.id.0, h.clone());
        h
    }

    fn content_of(&mut self, t: &Tag) -> std::result::Result<[u8; 32], String> {
        let free = self
            .address_free(t)
            .map_err(|e| format!("{} {}: {e}", t.group, t.name))?;
        if t.group != Group::new(b"bitm") {
            return Ok(free);
        }
        let mut h = Sha256::new();
        h.update(b"bitm\0");
        h.update(free);
        let b =
            h1_map::bitmap::Bitmap::read(self.h1, t).map_err(|e| format!("bitm {}: {e}", t.name))?;
        for i in 0..b.images.len() {
            let px = b
                .pixels(self.h1, i)
                .map_err(|e| format!("bitm {} image {i}: {e}", t.name))?;
            h.update((px.len() as u64).to_le_bytes());
            h.update(tags::repo::sha256(px));
        }
        Ok(h.finalize().into())
    }

    /// The closure of `roots` through references: (group, path) and the
    /// address-free hash of each. The object stage's inputs hash reads it.
    pub fn closure(&mut self, roots: &[&'a Tag]) -> Result<BTreeMap<(String, String), [u8; 32]>> {
        let mut out = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let mut stack: Vec<&'a Tag> = roots.to_vec();
        while let Some(t) = stack.pop() {
            if !seen.insert(t.id.0) {
                continue;
            }
            out.insert((t.group.to_string(), t.name.clone()), self.address_free(t)?);
            stack.extend(self.refs(t)?);
        }
        Ok(out)
    }

    /// The tags `roots` reach through references, and with `same_path`
    /// every tag sharing a path with one reached (and what that reaches),
    /// to a fixed point.
    fn reach(&mut self, roots: &[&'a Tag], same_path: bool) -> Result<Vec<&'a Tag>> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        let mut stack: Vec<&'a Tag> = roots.to_vec();
        while let Some(t) = stack.pop() {
            if !seen.insert(t.id.0) {
                continue;
            }
            out.push(t);
            stack.extend(self.refs(t)?);
            if same_path && let Some(v) = self.by_name.get(t.name.as_str()) {
                stack.extend(v.iter().copied());
            }
        }
        Ok(out)
    }

    /// The content hashes of what `roots` reach, sorted by group and path.
    fn reach_hash(
        &mut self,
        roots: &[&'a Tag],
        same_path: bool,
    ) -> std::result::Result<[u8; 32], String> {
        let tags = self.reach(roots, same_path).map_err(|e| e.to_string())?;
        let mut parts: BTreeMap<(String, String), [u8; 32]> = BTreeMap::new();
        for t in tags {
            parts.insert((t.group.to_string(), t.name.clone()), self.content(t)?);
        }
        let mut h = Sha256::new();
        for ((g, n), c) in &parts {
            frame(&mut h, g.as_bytes());
            frame(&mut h, n.as_bytes());
            h.update(c);
        }
        Ok(h.finalize().into())
    }

    /// What every conversion of this map reads beside its own tags: the
    /// cache version (Xbox or Custom Edition) and the bump palette P8 bump
    /// maps decode through.
    fn build(&self, h: &mut Sha256) {
        h.update(b"h1 map context\0");
        h.update(match self.h1.version() {
            Version::Xbox => [1u8],
            Version::CustomEdition => [2u8],
        });
        match self.h1.bump_palette() {
            Some(p) => {
                h.update([1u8]);
                for w in p.0.iter() {
                    h.update(w.to_le_bytes());
                }
            }
            None => h.update([0u8]),
        }
    }

    /// The fingerprint of `work` on `tag` by a converter at `version`: the
    /// map's own context and the content of everything `tag` references.
    /// What else it reads is its result's needs ([`SourceIndex::needs`]).
    pub fn fingerprint(
        &mut self,
        tag: &'a Tag,
        work: Work<'_>,
        version: &str,
    ) -> std::result::Result<Fingerprint, String> {
        let mut h = Sha256::new();
        self.build(&mut h);
        self.finish(SCHEME, h, tag, work, version)
    }

    /// The fingerprint an older store has for it, under the one text of its
    /// converters' versions (`h1_store::Store::memo_shared`).
    pub fn shared_fingerprint(
        &mut self,
        tag: &'a Tag,
        work: Work<'_>,
        versions: &str,
    ) -> std::result::Result<Fingerprint, String> {
        let globals = self.holds(GLOBALS).ok_or("the globals do not read")?;
        let mut h = Sha256::new();
        self.build(&mut h);
        h.update(globals);
        self.finish(SHARED_SCHEME, h, tag, work, versions)
    }

    fn finish(
        &mut self,
        scheme: u32,
        context: Sha256,
        tag: &'a Tag,
        work: Work<'_>,
        version: &str,
    ) -> std::result::Result<Fingerprint, String> {
        let reach = self.reach_hash(&[tag], work.same_path())?;
        let (kind, route): (&[u8], &[u8]) = match work {
            Work::Asset(route) => (b"asset", route),
            Work::Object(base) => (b"object", base),
        };
        let mut h = Sha256::new();
        h.update(b"h1 source fingerprint\0");
        h.update(scheme.to_le_bytes());
        frame(&mut h, kind);
        frame(&mut h, version.as_bytes());
        frame(&mut h, route);
        frame(&mut h, tag.group.to_string().as_bytes());
        frame(&mut h, tag.name.as_bytes());
        h.update(context.finalize());
        h.update(reach);
        Ok(Fingerprint(h.finalize().into()))
    }

    /// What this map holds of the need `what`, hashed once. `None` for one
    /// that does not read or is not known.
    pub fn holds(&mut self, what: &str) -> Option<[u8; 32]> {
        if let Some(hash) = self.held.get(what) {
            return *hash;
        }
        let hash = match what.strip_prefix(GLOBALS) {
            Some("") => {
                let globals: Vec<&'a Tag> =
                    self.h1.tags().iter().filter(|t| t.group == Group::new(b"matg")).collect();
                self.reach_hash(&globals, false).ok()
            }
            Some(part) => part
                .strip_prefix('+')
                .and_then(GlobalsRefs::parse)
                .and_then(|refs| self.globals_part(refs).ok()),
            None => None,
        };
        self.held.insert(what.to_owned(), hash);
        hash
    }

    /// The tags the references `refs` of the globals name, in order.
    fn named(&self, refs: GlobalsRefs) -> std::result::Result<Vec<Option<&'a Tag>>, String> {
        let rows = self.h1.globals_refs(refs).map_err(|e| e.to_string())?;
        Ok(rows
            .map_or_else(Vec::new, |g| g.refs)
            .into_iter()
            .map(|r| TagRef::read(r, 0).and_then(|r| self.h1.tag(r.id).ok()))
            .collect())
    }

    fn globals_part(&mut self, refs: GlobalsRefs) -> std::result::Result<[u8; 32], String> {
        let mut h = Sha256::new();
        match self.h1.globals_refs(refs).map_err(|e| e.to_string())? {
            Some(g) => {
                h.update((g.tags as u64).to_le_bytes());
                frame(&mut h, g.name.as_bytes());
                h.update(g.count.to_le_bytes());
                for r in &g.refs {
                    // The group a reference is for, read even where it names none.
                    h.update(&r[..4]);
                }
            }
            None => h.update(b"none"),
        }
        for tag in self.named(refs)? {
            match tag {
                Some(t) => {
                    frame(&mut h, t.group.to_string().as_bytes());
                    frame(&mut h, t.name.as_bytes());
                    h.update(self.reach_hash(&[t], false)?);
                }
                None => frame(&mut h, b""),
            }
        }
        Ok(h.finalize().into())
    }

    /// What a conversion of `tag` that read `reads` needs of a map beside
    /// its fingerprint. `None` when a need does not read here, so the
    /// result cannot be remembered.
    pub fn needs(&mut self, tag: &'a Tag, work: Work<'_>, reads: &Reads) -> Option<Vec<Need>> {
        let words = match self.parts(tag, work, reads) {
            Ok(Some(parts)) => parts,
            _ => vec![GLOBALS.to_owned()],
        };
        words.into_iter().map(|what| self.holds(&what).map(|hash| Need { what, hash })).collect()
    }

    /// The parts of the globals `reads` is accounted for by, `None` when it
    /// is not: something else led to a tag that was read.
    fn parts(&mut self, tag: &'a Tag, work: Work<'_>, reads: &Reads) -> Result<Option<Vec<String>>> {
        if reads.listed {
            return Ok(None);
        }
        let mut known: BTreeSet<TagId> =
            self.reach(&[tag], work.same_path())?.iter().map(|t| t.id).collect();
        let mut parts = Vec::new();
        for refs in &reads.globals {
            let named: Vec<&'a Tag> =
                self.named(*refs).map_err(crate::Error::Invalid)?.into_iter().flatten().collect();
            known.extend(self.reach(&named, false)?.iter().map(|t| t.id));
            parts.push(format!("{GLOBALS}+{}", refs.word()));
        }
        Ok(reads.tags.is_subset(&known).then_some(parts))
    }
}

fn frame(h: &mut Sha256, bytes: &[u8]) {
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

/// See [`SourceIndex::address_free`].
fn address_free(h1: &H1Map, tag: &Tag) -> Result<[u8; 32]> {
    let data = h1.tag_data(tag)?;
    let mut bytes = data.to_vec();
    let mut names: Vec<u8> = Vec::new();
    if tag.resource.is_none() {
        let found = crate::refs::scan(h1, data);
        for f in &found {
            let at = f.offset;
            bytes[at + 4..at + 16].fill(0);
            names.extend_from_slice(&(at as u32).to_le_bytes());
            match f.tag.and_then(|id| h1.tag(id).ok()) {
                Some(t) => names.extend_from_slice(t.name.as_bytes()),
                None => names.push(0),
            }
            names.push(0xff);
        }
        // A tag ID outside a reference field (a predicted-resource row's)
        // is read by the tag it names, as a reference is.
        // An animation graph's raw data holds words that read as IDs in one
        // map and not in another, so it is left alone.
        let ids = if tag.group == Group::new(b"antr") {
            0
        } else {
            bytes.len().saturating_sub(3)
        };
        for at in (0..ids).step_by(4) {
            let w = u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
            if w != 0
                && w != u32::MAX
                && let Ok(t) = h1.tag(TagId(w))
            {
                bytes[at..at + 4].fill(0);
                names.extend_from_slice(&(at as u32).to_le_bytes());
                names.extend_from_slice(t.name.as_bytes());
                names.push(0xfe);
            }
        }
        if tag.group == Group::new(b"mod2") && h1.version() == Version::CustomEdition {
            clear_model_region_fields(data, tag.data_address, &mut bytes);
        }
        let (lo, hi) = (
            tag.data_address,
            tag.data_address.wrapping_add(data.len() as u32),
        );
        for w in bytes.chunks_exact_mut(4) {
            let v = u32::from_le_bytes(w.try_into().expect("four bytes"));
            // A block starts on a word; an unaligned word is raw data
            // that happens to fall in this tag's range, and would hash
            // differently in a map whose range it misses.
            if v >= lo && v < hi && (v - lo) % 4 == 0 {
                w.copy_from_slice(&(v - lo).to_le_bytes());
            }
        }
    }
    bytes.extend_from_slice(&names);
    Ok(tags::repo::sha256(&bytes))
}

/// Where a Custom Edition `mod2` keeps its geometry block, a geometry's
/// part block, and in a part the offsets into the map's model region
/// (`h1_assets::models::h1`: strip `+0x4c`, `+0x50`, vertices `+0x60`,
/// `+0x64`). They are positions in one map's model data, so they differ
/// between maps for the same model; the object stage reads a model's nodes
/// and markers, not its vertices, so they are left out of the hash.
const MODE_GEOMETRIES: usize = 0xd0;
const GEOMETRY_LEN: usize = 0x30;
const GEOMETRY_PARTS: usize = 0x24;
const PART_REGION_FIELDS: [usize; 4] = [0x4c, 0x50, 0x60, 0x64];

fn clear_model_region_fields(data: &[u8], base: u32, bytes: &mut [u8]) {
    let word = |at: usize| -> Option<u32> {
        data.get(at..at.checked_add(4)?)
            .map(|w| u32::from_le_bytes(w.try_into().expect("four bytes")))
    };
    let block = |at: usize, stride: usize| -> Vec<usize> {
        let (Some(n), Some(a)) = (word(at), word(at + 4)) else {
            return Vec::new();
        };
        let Some(first) = a.checked_sub(base).map(|o| o as usize) else {
            return Vec::new();
        };
        let n = (n as usize).min(0x10000);
        (0..n)
            .map(|i| first + i * stride)
            .take_while(|&o| o + stride <= data.len())
            .collect()
    };
    for g in block(MODE_GEOMETRIES, GEOMETRY_LEN) {
        for p in block(g + GEOMETRY_PARTS, h1_assets::models::h1::PC_PART_LEN) {
            for f in PART_REGION_FIELDS {
                bytes[p + f..p + f + 4].fill(0);
            }
        }
    }
}

#[cfg(test)]
#[path = "fingerprint_tests.rs"]
mod tests;
