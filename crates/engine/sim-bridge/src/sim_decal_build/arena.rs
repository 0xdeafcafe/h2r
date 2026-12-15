//! The store's guest form: the record array at `[0x4ea950]`, the group
//! block at `[0x4ea94c]`, the owner table at `0x4c8798` and the vertex pool
//! behind `[0x509444]` (docs/engine/sim-effects/decal-builder-port.md,
//! "The entry and its hooks").
//!
//! Each entry gathers a [`Decals`] from these blocks, runs the store's
//! function on it and scatters back what changed: the record bytes, the
//! array header, the live bitmap at `[header+0x48]` (one bit a slot, as
//! `datum_new` and `datum_delete` keep it), the group block, the owners and
//! the vertices. The blocks stay the store's saved form, so the guest's
//! checkpoints, snapshots and the arena hash carry it unchanged.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_effects::decals::{ArrayHeader, DecalLimits, Decals, RECORD_SIZE};

use super::{DECALS, GEOMETRY, GROUPS, OWNERS, STREAM};

/// The datum array's debug fill flag (`+0x2a` bit 3): `datum_delete` fills
/// a freed element with `0xba` before it zeroes the salt.
const DEBUG_FILL: u8 = 8;

/// Where the blocks are, and the bytes gathered from them.
pub(crate) struct Arena {
    header: u32,
    data: u32,
    bitmap: u32,
    groups: u32,
    /// The pool's cached alias, when the entry gathered the vertices.
    pool: Option<u32>,
    debug_fill: bool,
    head: ArrayHeader,
    records: Vec<u8>,
    groups_bytes: Vec<u8>,
    owners: Vec<u8>,
    vertices: Vec<u8>,
}

/// The pool's vertices: `[[0x509444]+4] | 0x80000000`, as `0x439d0`
/// answers. `None` before `0x43890` made the pool.
pub(crate) fn pool_base(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
    let stream = m.u32(STREAM)?;
    if stream == 0 {
        return Ok(None);
    }
    Ok(Some(m.u32(stream.wrapping_add(4))? | 0x8000_0000))
}

/// The store from the guest's blocks, with the vertices when `vertices`.
/// `None` (a gap, once) when the blocks are not made or not retail's shape.
pub(crate) fn gather(m: &dyn GuestMemory, vertices: bool) -> Result<Option<(Arena, Decals)>, MemFault> {
    let limits = DecalLimits::RETAIL;
    let header = m.u32(DECALS)?;
    let groups = m.u32(GROUPS)?;
    if header == 0 || groups == 0 {
        return Ok(logging::gap!(None, "decals: the record array or the group block is not made ([0x4ea950] {header:#x}, [0x4ea94c] {groups:#x})"));
    }
    let (count, size) = (m.i32(header + 0x20)?, m.i32(header + 0x24)?);
    if count as usize != limits.records || size as usize != RECORD_SIZE {
        return Ok(logging::gap!(None, "decals: the record array holds {count} records of {size:#x} bytes, not retail's"));
    }
    let data = m.u32(header + 0x44)?;
    let bitmap = m.u32(header + 0x48)?;
    let debug_fill = m.u8(header + 0x2a)? & DEBUG_FILL != 0;
    let head = ArrayHeader {
        free_scan: m.i32(header + 0x34)?,
        high_water: m.i32(header + 0x38)?,
        active: m.i32(header + 0x3c)?,
        next_salt: m.u16(header + 0x40)?,
        valid: m.u8(header + 0x29)? != 0,
    };
    let records = m.bytes(data, limits.records * RECORD_SIZE)?;
    let groups_bytes = m.bytes(groups, limits.groups_bytes())?;
    let owners = m.bytes(OWNERS, limits.allocations * 4)?;
    let pool = if vertices { pool_base(m)? } else { None };
    if pool.is_some() {
        // The pool's record (`0x43890`'s `0x13d170` call) must span the
        // vertex bytes gathered: `DecalLimits::pool_units` of
        // `pool_shift`.
        let g = m.u32(GEOMETRY)?;
        let (units, shift) = (m.u32(g.wrapping_add(0x30))?, m.u32(g.wrapping_add(0x34))?);
        if (units, shift) != (limits.pool_units() as u32, limits.pool_shift) {
            return Ok(logging::gap!(None, "decals: the vertex pool is {units:#x} units of 1 << {shift}, not retail's"));
        }
    }
    let vertices = match pool {
        Some(base) => m.bytes(base, limits.vertex_bytes)?,
        None => vec![0; limits.vertex_bytes],
    };
    let owner_words: Vec<u32> = owners.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let decals = match Decals::from_guest(limits, head, &records, &groups_bytes, &owner_words, &vertices) {
        Ok(d) => d,
        Err(s) => return Ok(logging::gap!(None, "decals: the guest's {} block is {:#x} bytes, not {:#x}", s.what, s.found, s.expected)),
    };
    Ok(Some((Arena { header, data, bitmap, groups, pool, debug_fill, head, records, groups_bytes, owners, vertices }, decals)))
}

/// Writes back what the store changed since [`gather`]. A record that does
/// not fit the guest's fields (a gap, once) writes nothing.
pub(crate) fn scatter(m: &mut dyn GuestMemory, a: &Arena, d: &Decals) -> Result<(), MemFault> {
    let records = match d.records_to_guest() {
        Ok(r) => r,
        Err(n) => return logging::gap!(Ok(()), "decals: a record does not fit the guest's array ({n:?}); the store's change is not written"),
    };
    let h = d.header();
    if h.free_scan != a.head.free_scan {
        m.set_i32(a.header + 0x34, h.free_scan)?;
    }
    if h.high_water != a.head.high_water {
        m.set_i32(a.header + 0x38, h.high_water)?;
    }
    if h.active != a.head.active {
        m.set_i32(a.header + 0x3c, h.active)?;
    }
    if h.next_salt != a.head.next_salt {
        m.set_u16(a.header + 0x40, h.next_salt)?;
    }
    if h.valid != a.head.valid {
        m.set_u8(a.header + 0x29, u8::from(h.valid))?;
    }
    for (i, (old, new)) in a.records.chunks_exact(RECORD_SIZE).zip(records.chunks_exact(RECORD_SIZE)).enumerate() {
        if old == new {
            continue;
        }
        let at = a.data + (i * RECORD_SIZE) as u32;
        let was = old[0] != 0 || old[1] != 0;
        let live = new[0] != 0 || new[1] != 0;
        if was && !live && a.debug_fill {
            // `datum_delete`: the element filled, then the salt zeroed.
            let mut filled = [0xba; RECORD_SIZE];
            filled[..2].fill(0);
            m.write(at, &filled)?;
        } else {
            write_changed(m, at, old, new, 4)?;
        }
        if was != live {
            let word = a.bitmap + 4 * (i as u32 >> 5);
            let bit = 1u32 << (i & 31);
            let w = m.u32(word)?;
            m.set_u32(word, if live { w | bit } else { w & !bit })?;
        }
    }
    write_changed(m, a.groups, &a.groups_bytes, &d.groups_to_guest(), 4)?;
    let owners: Vec<u8> = d.owners().iter().flat_map(|w| w.to_le_bytes()).collect();
    write_changed(m, OWNERS, &a.owners, &owners, 4)?;
    if let Some(base) = a.pool {
        write_changed(m, base, &a.vertices, d.vertices(), 16)?;
    }
    Ok(())
}

impl Arena {
    /// The record array header's address (`[0x4ea950]`).
    pub(crate) fn header(&self) -> u32 {
        self.header
    }

    /// The guest address of slot `handle`'s record.
    pub(crate) fn record_at(&self, handle: u32) -> u32 {
        self.data + (handle & 0xffff) * RECORD_SIZE as u32
    }
}

/// Writes each `chunk`-byte run of `new` that differs from `old`, merged
/// into runs, at `base`.
fn write_changed(m: &mut dyn GuestMemory, base: u32, old: &[u8], new: &[u8], chunk: usize) -> Result<(), MemFault> {
    let n = old.len().min(new.len());
    let mut i = 0;
    while i < n {
        let end = (i + chunk).min(n);
        if old[i..end] == new[i..end] {
            i = end;
            continue;
        }
        let start = i;
        while i < n {
            let end = (i + chunk).min(n);
            if old[i..end] == new[i..end] {
                break;
            }
            i = end;
        }
        m.write(base + start as u32, &new[start..i])?;
    }
    Ok(())
}
