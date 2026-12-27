//! A save's changes as one buffer, for a writer that has the map's bytes
//! and not the document: Studio in the browser holds only what its load
//! read, and the page's disc worker writes the copy
//! (docs/apps/studio-web/web-editor.md, "Saving").

use content::patch::{Overlay, Patch};
use content_hash::Sha256;
use map::{AddressSpace, Map, RawPointer, TagId};
use std::io::{Cursor, Read, Seek, Write};
use tags::decal_rows::Row;

use super::{PreviewSnapshot, write_snapshot};
use crate::scenario::{BspPatch, Changes, GeometryChanges, GeometryGrown, MovedRaw, RawAppend, RawPatch, Scenario, TagGrown, TagMove, TreeGrown};
use crate::{Error, Result};

const MAGIC: &[u8; 4] = b"H2SC";
const VERSION: u32 = 3;
const CUT: Error = Error::Save("the carried changes are cut short");

/// Whether `bytes` are carried changes.
pub fn is_carried(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// What a save of `scenario` writes ([`super::write_patched`]), as one
/// buffer. Changes a save refuses are refused here.
pub fn carry(scenario: &Scenario) -> Result<Vec<u8>> {
    encode(&PreviewSnapshot::whole(scenario))
}

/// `changes` to a map whose scenario tag is `tag`, at `address` and `size`
/// long, with no scenario read: the tag editor's, when the level itself is
/// not open.
pub fn carry_changes(tag: TagId, address: u32, size: u32, changes: Changes) -> Result<Vec<u8>> {
    encode(&PreviewSnapshot { tag, address, size, changes, decals: Default::default(), area_record: None, tags: None })
}

/// The geometry writes `c` and no other edit of `scenario`, for
/// [`patch_between`].
pub fn carry_geometry(scenario: &Scenario, c: GeometryChanges) -> Result<Vec<u8>> {
    if !c.moved.is_empty() {
        return Err(Error::Declined("a texture edit moved a tag: save the textures with the map first".into()));
    }
    let changes = Changes {
        patches: c.patches,
        bsp_patches: c.bsp_patches,
        raw_patches: c.raw_patches,
        raw_appends: c.raw_appends,
        geometry_grown: c.grown,
        from_disc: c.from_disc,
        geometry_refusal: c.refusal,
        ..Changes::default()
    };
    carry_changes(scenario.tag, scenario.address, scenario.size, changes)
}

/// The map `base` with the changes in `bytes`, whole.
pub fn edited(base: &[u8], bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    write_carried(&mut Map::from_reader(Cursor::new(base))?, bytes, &mut out)?;
    Ok(out.into_inner())
}

/// What a package knows the map `base` by.
pub fn sum(base: &[u8]) -> Sha256 {
    Sha256::of(base)
}

/// The patch that turns the map `base` into `edited`, as a package keeps it
/// (`content::patch`, with `what` in its description), and the SHA-256 of
/// `base`.
pub fn patch_between(base: &[u8], edited: &[u8], what: &str) -> (Sha256, Vec<u8>) {
    (Sha256::of(base), content::patch::diff(base, edited, what).bytes)
}

/// The map `base` with `patch` laid over it: what [`patch_between`] was
/// given. Refused unless `sum` is the SHA-256 of `base`, so a map that has
/// the patch in it never gets it twice.
pub fn lay_patch(base: Vec<u8>, sum: Sha256, patch: &[u8]) -> Result<Vec<u8>> {
    let bad = |e: content::patch::PatchError| Error::Declined(e.to_string());
    let patch = Patch::parse(patch).map_err(bad)?;
    if Sha256::of(&base) != sum {
        let why = if is_in(&base, &patch) { "this copy of the map has it already" } else { "it was made for another copy of the map" };
        return Err(Error::Declined(why.into()));
    }
    let runs = match patch {
        Patch::Bps(bps) => return bps.apply(&base).map_err(bad),
        Patch::Ppf(ppf) => ppf.patch,
        Patch::Ips(ips) => ips,
    };
    let mut over = Overlay::new(base.len() as u64);
    over.apply(&runs).map_err(bad)?;
    Ok(over.materialise(base))
}

/// Whether `map` is what `patch` makes.
fn is_in(map: &[u8], patch: &Patch) -> bool {
    let runs = match patch {
        Patch::Bps(bps) => return content::patch::crc32(map) == bps.target_crc,
        Patch::Ppf(ppf) => &ppf.patch,
        Patch::Ips(ips) => ips,
    };
    let of = |r: &content::patch::Run| map.get(usize::try_from(r.offset).ok()?..usize::try_from(r.end()).ok()?);
    runs.runs().iter().all(|r| of(r) == Some(&r.bytes[..]))
}

/// Stream `map` with the changes [`carry`] put in `bytes` into `out`: the
/// bytes [`super::write_patched`] writes. Returns how many.
pub fn write_carried<R: Read + Seek>(map: &mut Map<R>, bytes: &[u8], out: &mut (impl Write + Seek)) -> Result<u64> {
    write_snapshot(map, &decode(bytes)?, &[], out)
}

fn encode(s: &PreviewSnapshot) -> Result<Vec<u8>> {
    let c = &s.changes;
    let refusals = [("geometry: ", &c.geometry_refusal), ("bitmap: ", &c.bitmap_refusal), ("sound: ", &c.sound_refusal), ("", &c.level_refusal)];
    for (what, why) in refusals {
        if let Some(why) = why {
            return Err(Error::Declined(format!("{what}{why}")));
        }
    }
    let mut o = Out(MAGIC.to_vec());
    for v in [VERSION, s.tag.0, s.address, s.size] {
        o.u32(v);
    }
    o.list(&c.strings, |o, v| o.bytes(v.as_bytes()));
    o.list(&c.patches, |o, (address, bytes)| {
        o.u32(*address);
        o.bytes(bytes);
    });
    o.list(&c.bsp_patches, |o, p| {
        o.space(Some(p.space));
        o.u32(p.address);
        o.bytes(&p.bytes);
    });
    o.list(&c.raw_patches, |o, p| {
        for v in [p.block.encode(), p.block_size, p.offset] {
            o.u32(v);
        }
        o.bytes(&p.bytes);
    });
    o.list(&c.raw_appends, |o, a| {
        o.u32(a.align);
        o.space(a.pointer_space);
        o.u32(a.pointer_address);
        o.bytes(&a.bytes);
    });
    // The writer treats both the same, the scenario's first.
    let grown = c.grown.iter().map(|g| (g.root, g.count, &g.bytes));
    let grown: Vec<_> = grown.chain(c.tag_grown.iter().map(|g| (g.root, g.count, &g.bytes))).collect();
    o.list(&grown, |o, (root, count, bytes)| {
        o.u32(*root);
        o.u32(*count);
        o.bytes(bytes);
    });
    o.list(&c.tree_grown, |o, g| {
        o.u32(g.root);
        o.u32(g.count);
        o.bytes(&g.bytes);
        o.list(&g.rebase, |o, v| o.u32(*v));
    });
    o.list(&c.geometry_grown, |o, g| {
        o.space(g.pair_space);
        for v in [g.pair, g.count, g.align] {
            o.u32(v);
        }
        o.bytes(&g.bytes);
    });
    o.list(&c.tag_moves, |o, m| {
        o.u32(m.tag.0);
        o.bytes(&m.bytes);
        o.list(&m.rebase, |o, v| o.u32(*v));
        o.list(&m.raw, |o, r| {
            o.u32(r.align);
            o.u32(r.pointer);
            o.bytes(&r.bytes);
        });
    });
    o.u32(u32::from(c.from_disc));
    o.list(s.area_record.as_slice(), |o, r| o.bytes(r));
    for rows in [&s.decals.0, &s.decals.1] {
        o.list(rows, |o, r| o.0.extend_from_slice(r));
    }
    Ok(o.0)
}

fn decode(bytes: &[u8]) -> Result<PreviewSnapshot> {
    let mut i = In(bytes);
    if i.take(4)? != MAGIC {
        return Err(Error::Save("not a level's changes"));
    }
    if i.u32()? != VERSION {
        return Err(Error::Save("the changes are another version's"));
    }
    let (tag, address, size) = (TagId(i.u32()?), i.u32()?, i.u32()?);
    let changes = Changes {
        strings: i.list(|i| String::from_utf8(i.bytes()?).map_err(|_| Error::Save("a new string ID is not text")))?,
        patches: i.list(|i| Ok((i.u32()?, i.bytes()?)))?,
        bsp_patches: i.list(|i| {
            let space = i.space()?.ok_or(Error::Save("a BSP patch names no region"))?;
            Ok(BspPatch { space, address: i.u32()?, bytes: i.bytes()? })
        })?,
        raw_patches: i.list(|i| {
            let block = RawPointer::decode(i.u32()?).ok_or(Error::Save("a raw patch names no block"))?;
            Ok(RawPatch { block, block_size: i.u32()?, offset: i.u32()?, bytes: i.bytes()? })
        })?,
        raw_appends: i.list(|i| {
            Ok(RawAppend { align: i.u32()?, pointer_space: i.space()?, pointer_address: i.u32()?, bytes: i.bytes()? })
        })?,
        tag_grown: i.list(|i| Ok(TagGrown { root: i.u32()?, count: i.u32()?, bytes: i.bytes()? }))?,
        tree_grown: i.list(|i| {
            Ok(TreeGrown { root: i.u32()?, count: i.u32()?, bytes: i.bytes()?, rebase: i.list(In::u32)? })
        })?,
        geometry_grown: i.list(|i| {
            Ok(GeometryGrown { pair_space: i.space()?, pair: i.u32()?, count: i.u32()?, align: i.u32()?, bytes: i.bytes()? })
        })?,
        tag_moves: i.list(|i| {
            Ok(TagMove {
                tag: TagId(i.u32()?),
                bytes: i.bytes()?,
                rebase: i.list(In::u32)?,
                raw: i.list(|i| Ok(MovedRaw { align: i.u32()?, pointer: i.u32()?, bytes: i.bytes()? }))?,
            })
        })?,
        from_disc: i.u32()? != 0,
        ..Changes::default()
    };
    let area_record = i.list(In::bytes)?.pop();
    let decals = (i.list(In::row)?, i.list(In::row)?);
    if !i.0.is_empty() {
        return Err(Error::Save("bytes after the carried changes"));
    }
    Ok(PreviewSnapshot { tag, address, size, changes, decals, area_record, tags: None })
}

/// Little-endian words, and lists and bytes after their length.
struct Out(Vec<u8>);

impl Out {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }

    fn list<T>(&mut self, all: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.u32(all.len() as u32);
        for one in all {
            each(self, one);
        }
    }

    /// A region of the map; the ordinary metadata is `None`.
    fn space(&mut self, space: Option<AddressSpace>) {
        self.u32(u32::from(space.is_some()));
        if let Some(s) = space {
            self.u32(s.virtual_base);
            self.0.extend_from_slice(&s.file_offset.to_le_bytes());
            self.u32(s.size);
        }
    }
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(CUT)?;
        self.0 = rest;
        Ok(head)
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from(self.u32()?) | u64::from(self.u32()?) << 32)
    }

    fn row(&mut self) -> Result<Row> {
        Row::try_from(self.take(size_of::<Row>())?).map_err(|_| CUT)
    }

    fn bytes(&mut self) -> Result<Vec<u8>> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }

    fn list<T>(&mut self, mut each: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let n = self.u32()?;
        // Every item has a byte at least, so a wrong count ends at the end.
        (0..n).map(|_| each(self)).collect()
    }

    fn space(&mut self) -> Result<Option<AddressSpace>> {
        if self.u32()? == 0 {
            return Ok(None);
        }
        Ok(Some(AddressSpace { virtual_base: self.u32()?, file_offset: self.u64()?, size: self.u32()? }))
    }
}
