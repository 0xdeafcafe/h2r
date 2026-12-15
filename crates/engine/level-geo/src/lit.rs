//! The `wgeo` lit block: each collision leaf's run of lightmap triangles,
//! for the lightmap sample under a wide hit (docs/engine/wide-geometry.md,
//! "Lightmap leaf runs").
//!
//! The structure hit `0x14ac60` (`engine::sim_lightmap::object::ray`)
//! finds the triangle under a hit through two `sbsp` tables: the hit's
//! leaf (J record `+0x4c`) names an 8-byte run (`sbsp+0x2c`: `i16`
//! cluster, `i16` count, `u32` first), the run a range of 8-byte entries
//! (`sbsp+0x4c`: `u16` first index into the section's indices, `u16`
//! triangle word, `i32` 3D node), and an entry is a candidate when its
//! node's plane (the first `i16` of the node, `[[sbsp+0x18]+4] + 8 n`)
//! is the hit's plane (`+0x54 & 0x7fff`). An instanced definition has its
//! own (`+0xb8`, `+0xc0`) over its own BSP's nodes (`+0x74`). A wide
//! twin writes those tables empty (`twin::empty_leaf_runs`): its hits name
//! no leaf in the record, and its planes are past 16 bits. This block
//! holds them with 32-bit fields, and each entry's plane resolved from
//! its node, so the reader compares it with the wide hit's plane id and
//! never walks a node.
//!
//! One owner per collision BSP of the `collision` block, in its order: the
//! structure, then each instanced geometry definition. Every field a
//! little-endian `u32`:
//!
//! ```text
//! 0x0   owner count
//! 0x4   per owner, a header row of 16 bytes:
//!         first leaf run, leaf run count, first entry, entry count
//!       the leaf runs, 12 bytes each, one per leaf of the owner's BSP:
//!         cluster (none: -1), entry count, first entry (from the owner's first)
//!       the entries, 12 bytes each:
//!         first index, triangle word, plane (none: -1)
//! ```
//!
//! The rows are contiguous: owner `i`'s runs and entries follow owner
//! `i - 1`'s. [`decode`] checks the length against the counts, each run's
//! range against its owner's entries, and the clusters and planes against
//! the level's [`GeoLimits`]. [`retail`] reads a retail `sbsp`'s tables,
//! as the twin writer (`twin::write`) takes them.

use crate::ids::{ClusterId, LeafId, Narrow, PlaneId, check};
use crate::limits::GeoLimits;

/// No element: a run's cluster, an entry's plane.
pub const NONE: u32 = u32::MAX;

/// Bytes of an owner's header row, a leaf run and an entry.
pub const ROW: usize = 16;
pub const RUN: usize = 12;
pub const ENTRY: usize = 12;

/// In the `sbsp`: the structure's leaves and entries (count, pointer), the
/// collision BSP block's pointer and, in its header, the 3D nodes' pointer.
pub const LEAVES: u32 = 0x2c;
pub const ENTRIES: u32 = 0x4c;
pub const COLLISION_BSP: u32 = 0x18;
pub const NODES: u32 = 4;
/// The instanced definitions (count, pointer, stride) and each one's
/// leaves and entries.
pub const DEFINITIONS: u32 = 0x138;
pub const DEFINITION: u32 = 0xc8;
pub const DEFINITION_LEAVES: u32 = 0xb8;
pub const DEFINITION_ENTRIES: u32 = 0xc0;

/// A leaf's run: its cluster and its range of the owner's entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeafRun {
    /// The leaf's cluster, the word the structure hit writes to the hit's
    /// `+0` (a definition's runs keep their own, which it writes the same
    /// way); [`ClusterId::NONE`] for none.
    pub cluster: ClusterId,
    pub count: u32,
    /// The run's first entry, from the owner's first.
    pub first: u32,
}

/// One candidate triangle of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The triangle's first index in its section's index block.
    pub first_index: u32,
    /// The word the structure hit writes to the hit's `+0x28`.
    pub triangle: u32,
    /// The plane of the entry's node: the triangle is a candidate when it
    /// is the hit's plane. [`PlaneId::NONE`] for an entry with no node or
    /// one whose node no hit's plane can equal.
    pub plane: PlaneId,
}

/// One collision BSP's leaf runs and entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owner {
    /// One per leaf of the owner's BSP, by [`LeafId`].
    pub runs: Vec<LeafRun>,
    pub entries: Vec<Entry>,
}

impl Owner {
    /// The run of `leaf` and its entries; `None` past the owner's leaves.
    /// A run's range is checked when the block is read ([`decode`]).
    pub fn run(&self, leaf: LeafId) -> Option<(&LeafRun, &[Entry])> {
        let run = self.runs.get(usize::try_from(leaf.get()).ok()?)?;
        let first = run.first as usize;
        Some((run, self.entries.get(first..first.checked_add(run.count as usize)?)?))
    }
}

/// A structure's lit block: one [`Owner`] per collision BSP, the
/// structure's first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    pub owners: Vec<Owner>,
}

impl Lit {
    /// The run of `leaf` of owner `owner` ([`Owner::run`]).
    pub fn run(&self, owner: usize, leaf: LeafId) -> Option<(&LeafRun, &[Entry])> {
        self.owners.get(owner)?.run(leaf)
    }

    /// The block's length in bytes.
    pub fn encoded_len(&self) -> usize {
        4 + self
            .owners
            .iter()
            .map(|o| ROW + RUN * o.runs.len() + ENTRY * o.entries.len())
            .sum::<usize>()
    }
}

fn refuse(field: &'static str, value: impl Into<u64>) -> Narrow {
    Narrow {
        record: "lit",
        field,
        value: value.into(),
    }
}

fn put(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The block for `lit`.
pub fn encode(lit: &Lit) -> Vec<u8> {
    let mut out = Vec::with_capacity(lit.encoded_len());
    put(&mut out, len32(lit.owners.len()));
    let (mut runs, mut entries) = (0usize, 0usize);
    for o in &lit.owners {
        for v in [runs, o.runs.len(), entries, o.entries.len()] {
            put(&mut out, len32(v));
        }
        runs += o.runs.len();
        entries += o.entries.len();
    }
    for o in &lit.owners {
        for r in &o.runs {
            for v in [r.cluster.get(), r.count, r.first] {
                put(&mut out, v);
            }
        }
    }
    for o in &lit.owners {
        for e in &o.entries {
            for v in [e.first_index, e.triangle, e.plane.get()] {
                put(&mut out, v);
            }
        }
    }
    out
}

/// The block's [`Lit`], refused by name (`geo: lit: <field> <value>`):
/// a length other than the counts give, rows that are not contiguous, a
/// run past its owner's entries, a cluster past `limits.clusters` or a
/// plane past `limits.planes` (none for either is kept).
pub fn decode(bytes: &[u8], limits: &GeoLimits) -> Result<Lit, Narrow> {
    let len = bytes.len() as u64;
    let word = |at: usize| -> Result<u32, Narrow> {
        bytes
            .get(at..at + 4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .ok_or_else(|| refuse("length", len))
    };
    let owners = word(0)? as usize;
    // Every row is in the block before any is believed.
    if 4 + ROW as u64 * owners as u64 > len {
        return Err(refuse("length", len));
    }
    let mut rows = Vec::with_capacity(owners);
    let (mut runs, mut entries) = (0u64, 0u64);
    for i in 0..owners {
        let at = 4 + ROW * i;
        let row = [word(at)?, word(at + 4)?, word(at + 8)?, word(at + 12)?];
        if u64::from(row[0]) != runs {
            return Err(refuse("first leaf run", row[0]));
        }
        if u64::from(row[2]) != entries {
            return Err(refuse("first entry", row[2]));
        }
        runs += u64::from(row[1]);
        entries += u64::from(row[3]);
        rows.push(row);
    }
    let runs_at = 4 + ROW as u64 * owners as u64;
    let entries_at = runs_at.saturating_add((RUN as u64).saturating_mul(runs));
    if entries_at.saturating_add((ENTRY as u64).saturating_mul(entries)) != len {
        return Err(refuse("length", len));
    }
    let mut lit = Lit { owners: Vec::with_capacity(owners) };
    for row in rows {
        let [first_run, run_count, first_entry, entry_count] = row.map(|v| v as usize);
        let mut owner = Owner {
            runs: Vec::with_capacity(run_count),
            entries: Vec::with_capacity(entry_count),
        };
        for j in 0..run_count {
            let at = runs_at as usize + RUN * (first_run + j);
            let (cluster, count, first) = (word(at)?, word(at + 4)?, word(at + 8)?);
            if cluster != NONE {
                check("lit", "cluster", cluster.into(), u64::from(limits.clusters).saturating_sub(1))?;
            }
            if u64::from(first) + u64::from(count) > entry_count as u64 {
                return Err(refuse("run", u64::from(first) + u64::from(count)));
            }
            owner.runs.push(LeafRun { cluster: ClusterId::new(cluster), count, first });
        }
        for j in 0..entry_count {
            let at = entries_at as usize + ENTRY * (first_entry + j);
            let (first_index, triangle, plane) = (word(at)?, word(at + 4)?, word(at + 8)?);
            if plane != NONE {
                check("lit", "plane", plane.into(), u64::from(limits.planes).saturating_sub(1))?;
            }
            owner.entries.push(Entry { first_index, triangle, plane: PlaneId::new(plane) });
        }
        lit.owners.push(owner);
    }
    Ok(lit)
}

/// The lit block a retail `sbsp` gives (module docs): `sbsp` is the tag's
/// payload, which starts at guest address `address`; `plane(owner, node)`
/// is the plane of 3D node `node` of owner `owner`'s collision BSP (the
/// structure's 0, definition `d`'s `1 + d`), `None` past its nodes, as
/// the twin reads it through the source BSP (`wide_bsp::read_sbsp`).
///
/// Each field keeps the structure hit's answer:
///
/// - a run's `i16` cluster is sign-extended (`-1` is none) and a negative
///   `i16` count is a run of none (the walk's first test ends it);
/// - an entry with node `-1` has no plane, and so has an entry whose
///   node's plane is negative (its `i16` never equals the hit's 15-bit
///   plane);
/// - a definition whose leaf count is 0 has no runs (`0x14ac60` returns
///   at once for it).
///
/// A table or node outside the payload, a run past its entries or a node
/// past its BSP is refused by name.
pub fn retail(sbsp: &[u8], address: u32, plane: &dyn Fn(usize, u32) -> Option<u32>) -> Result<Lit, String> {
    let bytes = |a: u32, n: usize, what: &str| -> Result<&[u8], String> {
        a.checked_sub(address)
            .map(|o| o as usize)
            .and_then(|o| sbsp.get(o..o.checked_add(n)?))
            .ok_or_else(|| format!("lit: {what} at {a:#010x} is outside the sbsp"))
    };
    let word = |a: u32, what: &str| -> Result<u32, String> {
        let w = bytes(a, 4, what)?;
        Ok(u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    };
    let half = |a: u32, what: &str| -> Result<u16, String> {
        let w = bytes(a, 2, what)?;
        Ok(u16::from_le_bytes([w[0], w[1]]))
    };
    let owner_of = |index: usize, leaves: u32, entries: u32, what: &str| -> Result<Owner, String> {
        let leaf_count = word(leaves, "a leaf count")?;
        let entry_count = word(entries, "an entry count")?;
        let mut owner = Owner::default();
        if leaf_count as i32 <= 0 {
            return Ok(owner);
        }
        let entry_count = (entry_count as i32).max(0) as u32;
        let leaf_table = word(leaves.wrapping_add(4), "a leaf pointer")?;
        let entry_table = word(entries.wrapping_add(4), "an entry pointer")?;
        bytes(leaf_table, 8 * leaf_count as usize, "the leaves")?;
        if entry_count > 0 {
            bytes(entry_table, 8 * entry_count as usize, "the entries")?;
        }
        for j in 0..leaf_count {
            let at = leaf_table.wrapping_add(8 * j);
            let cluster = half(at, "a leaf")? as i16 as i32 as u32;
            let count = (half(at.wrapping_add(2), "a leaf")? as i16).max(0) as u32;
            let first = word(at.wrapping_add(4), "a leaf")?;
            if u64::from(first) + u64::from(count) > u64::from(entry_count) {
                return Err(format!("lit: {what} leaf {j}: its run of {count} from {first} is past the {entry_count} entries"));
            }
            owner.runs.push(LeafRun { cluster: ClusterId::new(cluster), count, first });
        }
        for k in 0..entry_count {
            let at = entry_table.wrapping_add(8 * k);
            let first_index = u32::from(half(at, "an entry")?);
            let triangle = u32::from(half(at.wrapping_add(2), "an entry")?);
            let node = word(at.wrapping_add(4), "an entry")?;
            let plane = if node == NONE {
                NONE
            } else {
                let p = plane(index, node).ok_or_else(|| format!("lit: {what} entry {k}: node {node} is past its BSP"))?;
                if p as i32 >= 0 { p } else { NONE }
            };
            owner.entries.push(Entry { first_index, triangle, plane: PlaneId::new(plane) });
        }
        Ok(owner)
    };
    let mut lit = Lit::default();
    lit.owners.push(owner_of(0, address.wrapping_add(LEAVES), address.wrapping_add(ENTRIES), "the structure")?);
    let definitions = word(address.wrapping_add(DEFINITIONS), "the definitions' count")?;
    if definitions as i32 > 0 {
        let first = word(address.wrapping_add(DEFINITIONS + 4), "the definitions' pointer")?;
        bytes(first, DEFINITION as usize * definitions as usize, "the definitions")?;
        for d in 0..definitions {
            let at = first.wrapping_add(DEFINITION * d);
            let what = format!("definition {d}");
            lit.owners.push(owner_of(
                1 + d as usize,
                at.wrapping_add(DEFINITION_LEAVES),
                at.wrapping_add(DEFINITION_ENTRIES),
                &what,
            )?);
        }
    }
    Ok(lit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Lit {
        Lit {
            owners: vec![
                Owner {
                    runs: vec![
                        LeafRun { cluster: ClusterId::new(0), count: 2, first: 0 },
                        LeafRun { cluster: ClusterId::NONE, count: 0, first: 2 },
                        LeafRun { cluster: ClusterId::new(3), count: 1, first: 2 },
                    ],
                    entries: vec![
                        Entry { first_index: 0, triangle: 9, plane: PlaneId::new(7) },
                        Entry { first_index: 3, triangle: 10, plane: PlaneId::NONE },
                        Entry { first_index: 0x1_0002, triangle: 0xffff, plane: PlaneId::new(0x7fff) },
                    ],
                },
                Owner::default(),
                Owner {
                    runs: vec![LeafRun { cluster: ClusterId::new(1), count: 1, first: 0 }],
                    entries: vec![Entry { first_index: 6, triangle: 2, plane: PlaneId::new(1) }],
                },
            ],
        }
    }

    #[test]
    fn a_block_round_trips_and_bad_blocks_are_refused_by_name() {
        let lit = sample();
        let block = encode(&lit);
        assert_eq!(block.len(), lit.encoded_len());
        assert_eq!(block.len(), 4 + 3 * ROW + 4 * RUN + 4 * ENTRY);
        assert_eq!(decode(&block, &GeoLimits::RETAIL), Ok(lit.clone()));
        assert_eq!(decode(&encode(&Lit::default()), &GeoLimits::RETAIL), Ok(Lit::default()));

        let short = decode(&block[..block.len() - 1], &GeoLimits::RETAIL).unwrap_err();
        assert_eq!(short.to_string(), format!("geo: lit: length {}", block.len() - 1));
        assert!(decode(&block[..2], &GeoLimits::RETAIL).is_err());
        let mut long = block.clone();
        long.push(0);
        assert!(decode(&long, &GeoLimits::RETAIL).is_err());
        // An owner count past the block, with no huge allocation first.
        let mut huge = block.clone();
        huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&huge, &GeoLimits::RETAIL).is_err());
        // A run past its owner's entries.
        let mut past = lit.clone();
        past.owners[0].runs[2].count = 2;
        assert_eq!(decode(&encode(&past), &GeoLimits::RETAIL).unwrap_err().to_string(), "geo: lit: run 4");
        // A plane past the level's.
        let mut plane = lit.clone();
        plane.owners[2].entries[0].plane = PlaneId::new(0x8000);
        assert_eq!(decode(&encode(&plane), &GeoLimits::RETAIL).unwrap_err().to_string(), "geo: lit: plane 32768");
        let wide = GeoLimits { planes: 0x10_0000, ..GeoLimits::RETAIL };
        assert!(decode(&encode(&plane), &wide).is_ok());
        // Rows that do not follow each other.
        let mut gap = block.clone();
        gap[4 + 2 * ROW..4 + 2 * ROW + 4].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(decode(&gap, &GeoLimits::RETAIL).unwrap_err().to_string(), "geo: lit: first leaf run 4");
        // No byte flip panics.
        for i in 0..block.len() {
            for v in [0x00, 0x7f, 0xff] {
                let mut b = block.clone();
                b[i] = v;
                let _ = decode(&b, &GeoLimits::RETAIL);
            }
        }
    }

    #[test]
    fn a_run_is_its_leaf_s_range_of_its_owner_s_entries() {
        let lit = sample();
        let (run, entries) = lit.run(0, LeafId::new(0)).unwrap();
        assert_eq!((run.cluster, entries.len()), (ClusterId::new(0), 2));
        let (run, entries) = lit.run(0, LeafId::new(2)).unwrap();
        assert_eq!((run.cluster, entries), (ClusterId::new(3), &lit.owners[0].entries[2..3]));
        assert!(lit.run(0, LeafId::new(1)).unwrap().1.is_empty());
        assert!(lit.run(0, LeafId::new(3)).is_none());
        assert!(lit.run(1, LeafId::new(0)).is_none());
        assert_eq!(lit.run(2, LeafId::new(0)).unwrap().1[0].triangle, 2);
        assert!(lit.run(3, LeafId::new(0)).is_none());
        assert!(lit.run(0, LeafId::NONE).is_none());
    }

    const BASE: u32 = 0x1000;

    fn put32(b: &mut [u8], a: u32, v: u32) {
        let o = (a - BASE) as usize;
        b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put16(b: &mut [u8], a: u32, v: u16) {
        let o = (a - BASE) as usize;
        b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }

    /// An `sbsp` of two leaves and three entries, one definition of one
    /// leaf and one entry, and a second definition with no leaves.
    fn sbsp() -> Vec<u8> {
        let mut b = vec![0u8; 0x800];
        let (leaves, entries, defs) = (BASE + 0x200, BASE + 0x300, BASE + 0x400);
        put32(&mut b, BASE + LEAVES, 2);
        put32(&mut b, BASE + LEAVES + 4, leaves);
        put32(&mut b, BASE + ENTRIES, 3);
        put32(&mut b, BASE + ENTRIES + 4, entries);
        // Leaf 0: cluster 4, entries 0 and 1; leaf 1: no cluster, a negative count.
        put16(&mut b, leaves, 4);
        put16(&mut b, leaves + 2, 2);
        put32(&mut b, leaves + 4, 0);
        put16(&mut b, leaves + 8, 0xffff);
        put16(&mut b, leaves + 10, 0xfffe);
        put32(&mut b, leaves + 12, 2);
        for (k, (first, tri, node)) in [(0u16, 9u16, 0u32), (3, 10, NONE), (6, 11, 2)].into_iter().enumerate() {
            let at = entries + 8 * k as u32;
            put16(&mut b, at, first);
            put16(&mut b, at + 2, tri);
            put32(&mut b, at + 4, node);
        }
        put32(&mut b, BASE + DEFINITIONS, 2);
        put32(&mut b, BASE + DEFINITIONS + 4, defs);
        let (dl, de) = (BASE + 0x600, BASE + 0x700);
        put32(&mut b, defs + DEFINITION_LEAVES, 1);
        put32(&mut b, defs + DEFINITION_LEAVES + 4, dl);
        put32(&mut b, defs + DEFINITION_ENTRIES, 1);
        put32(&mut b, defs + DEFINITION_ENTRIES + 4, de);
        put16(&mut b, dl, 1);
        put16(&mut b, dl + 2, 1);
        put16(&mut b, de, 12);
        put16(&mut b, de + 2, 5);
        put32(&mut b, de + 4, 1);
        b
    }

    /// Node `n` of owner `o`: plane `10 o + n`, node 2 of the structure a
    /// negative plane; three nodes each.
    fn planes(o: usize, n: u32) -> Option<u32> {
        match (o, n) {
            (0, 2) => Some(0xffff_8003),
            (_, 0..=2) => Some(10 * o as u32 + n),
            _ => None,
        }
    }

    #[test]
    fn retail_tables_become_runs_and_entries_with_each_node_s_plane() {
        let lit = retail(&sbsp(), BASE, &planes).unwrap();
        assert_eq!(lit.owners.len(), 3);
        let s = &lit.owners[0];
        assert_eq!(
            s.runs,
            [
                LeafRun { cluster: ClusterId::new(4), count: 2, first: 0 },
                LeafRun { cluster: ClusterId::NONE, count: 0, first: 2 },
            ]
        );
        assert_eq!(
            s.entries,
            [
                Entry { first_index: 0, triangle: 9, plane: PlaneId::new(0) },
                Entry { first_index: 3, triangle: 10, plane: PlaneId::NONE },
                Entry { first_index: 6, triangle: 11, plane: PlaneId::NONE },
            ]
        );
        assert_eq!(lit.owners[1].runs, [LeafRun { cluster: ClusterId::new(1), count: 1, first: 0 }]);
        assert_eq!(lit.owners[1].entries, [Entry { first_index: 12, triangle: 5, plane: PlaneId::new(11) }]);
        assert_eq!(lit.owners[2], Owner::default());
        assert_eq!(decode(&encode(&lit), &GeoLimits::RETAIL), Ok(lit));
    }

    #[test]
    fn retail_tables_outside_the_payload_or_past_a_bsp_are_refused_by_name() {
        let mut b = sbsp();
        put32(&mut b, BASE + ENTRIES + 4, 0x10);
        let e = retail(&b, BASE, &planes).unwrap_err();
        assert!(e.contains("the entries at 0x00000010 is outside the sbsp"), "{e}");
        let e = retail(&sbsp(), BASE, &|_, _| None).unwrap_err();
        assert_eq!(e, "lit: the structure entry 0: node 0 is past its BSP");
        let mut b = sbsp();
        put32(&mut b, BASE + ENTRIES, 1);
        let e = retail(&b, BASE, &planes).unwrap_err();
        assert!(e.contains("leaf 0: its run of 2 from 0 is past the 1 entries"), "{e}");
    }
}
