//! The `wgeo` path refs block: each surface of a wide structure BSP mapped
//! to its pathfinding ref (docs/engine/wide-geometry.md, "The readers of a
//! hit's surface").
//!
//! The lifted `0x1fa3a0` finds a structure hit's sector from the word
//! `[[pf + 0x14] + 4 s]` of the structure's pathfinding block (`pf =
//! [sbsp + 0xc8]`, used when `[sbsp + 0xc4] > 0`; `s` bounded by
//! `[pf + 0x10]`): a sector (31 bits), a node of the block's 2D BSP (bit 31
//! set), or none (`-1`). A wide structure's guest collision BSP is empty, so
//! its surfaces have no index into that array: this block holds the ref of
//! every surface of the structure BSP (the collision block's BSP 0), in
//! surface order, in the same encoding.
//!
//! Every field a little-endian `u32`:
//!
//! ```text
//! 0x0  surface count
//! 0x4  ref, one per surface (none: -1)
//! ```
//!
//! [`decode`] checks the length against the count and the count against the
//! level's [`GeoLimits`]; the loader checks the count against the collision
//! block's structure BSP. [`retail_refs`] reads a retail `sbsp`'s refs, as
//! the twin writer (`twin::write`) takes them.

use crate::ids::{Narrow, check};
use crate::limits::GeoLimits;

/// No sector: the ref `0x1fa3a0` reads past the array's count or through a
/// null pointer, and the walk's none.
pub const NONE: u32 = u32::MAX;

/// In the `sbsp`: the pathfinding block's count and pointer.
pub const PATHFINDING_COUNT: usize = 0xc4;
pub const PATHFINDING: usize = 0xc8;
/// In the pathfinding block's first element: the surface refs' count and
/// pointer.
pub const REF_COUNT: u32 = 0x10;
pub const REFS: u32 = 0x14;

fn refuse(field: &'static str, value: impl Into<u64>) -> Narrow {
    Narrow {
        record: "path refs",
        field,
        value: value.into(),
    }
}

/// The block for `refs`, one per surface of the structure BSP.
pub fn encode(refs: &[u32]) -> Vec<u8> {
    let count = u32::try_from(refs.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(4 + 4 * refs.len());
    out.extend_from_slice(&count.to_le_bytes());
    for r in refs {
        out.extend_from_slice(&r.to_le_bytes());
    }
    out
}

/// The refs of a block, its length checked against its count and the count
/// against `limits.surfaces`; refused by name (`geo: path refs: <field>
/// <value>`).
pub fn decode(bytes: &[u8], limits: &GeoLimits) -> Result<Vec<u32>, Narrow> {
    let len = bytes.len() as u64;
    let Some(head) = bytes.get(..4) else {
        return Err(refuse("length", len));
    };
    let count = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    check("path refs", "surfaces", count.into(), limits.surfaces.into())?;
    if len != 4 + 4 * u64::from(count) {
        return Err(refuse("length", len));
    }
    Ok(bytes[4..]
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        .collect())
}

/// The refs a retail `sbsp` gives its structure BSP's first `surfaces`
/// surfaces, as `0x1fa3a0`'s structure case reads them: `sbsp` is the tag's
/// payload, which starts at guest address `address`. Surface `s`'s ref is
/// `[[pf + 0x14] + 4 s]` while `s < [pf + 0x10]` and the pointer is not
/// null, else [`NONE`]. `None` when the structure has no pathfinding block
/// (`[sbsp + 0xc4] <= 0` or a null pointer): `0x1fa3a0` then finds no
/// sector for any hit, and no block is written. An array that lies outside
/// the payload is refused by name.
pub fn retail_refs(sbsp: &[u8], address: u32, surfaces: u32) -> Result<Option<Vec<u32>>, String> {
    let at = |a: u32, what: &str| -> Result<u32, String> {
        a.checked_sub(address)
            .map(|o| o as usize)
            .and_then(|o| sbsp.get(o..o.checked_add(4)?))
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .ok_or_else(|| format!("path refs: {what} at {a:#010x} is outside the sbsp"))
    };
    let root = |o: usize, what: &str| at(address.wrapping_add(o as u32), what);
    if (root(PATHFINDING_COUNT, "the pathfinding block's count")? as i32) <= 0 {
        return Ok(None);
    }
    let pf = root(PATHFINDING, "the pathfinding block's pointer")?;
    if pf == 0 {
        return Ok(None);
    }
    let count = at(pf.wrapping_add(REF_COUNT), "the refs' count")? as i32;
    let pointer = at(pf.wrapping_add(REFS), "the refs' pointer")?;
    let mut refs = Vec::with_capacity(surfaces as usize);
    for s in 0..surfaces {
        let held = (s as i32) >= 0 && (s as i32) < count;
        let word = pointer.wrapping_add(s.wrapping_mul(4));
        refs.push(if held && word != 0 { at(word, "a surface's ref")? } else { NONE });
    }
    Ok(Some(refs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_round_trip_and_bad_blocks_are_refused_by_name() {
        let refs = [0, 7, NONE, 0x8000_0003, 0x7fff_ffff];
        let block = encode(&refs);
        assert_eq!(block.len(), 4 + 4 * refs.len());
        assert_eq!(decode(&block, &GeoLimits::RETAIL), Ok(refs.to_vec()));
        assert_eq!(decode(&encode(&[]), &GeoLimits::RETAIL), Ok(Vec::new()));

        let e = decode(&block[..block.len() - 1], &GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "geo: path refs: length 23");
        assert_eq!(decode(&block[..3], &GeoLimits::RETAIL).unwrap_err().to_string(), "geo: path refs: length 3");
        let mut long = block.clone();
        long.push(0);
        assert!(decode(&long, &GeoLimits::RETAIL).is_err());
        // A count past the level's surfaces, with no huge allocation first.
        let mut huge = block.clone();
        huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            decode(&huge, &GeoLimits::RETAIL).unwrap_err().to_string(),
            format!("geo: path refs: surfaces {}", u32::MAX)
        );
        for i in 0..block.len() {
            for v in [0x00, 0x7f, 0xff] {
                let mut b = block.clone();
                b[i] = v;
                let _ = decode(&b, &GeoLimits::RETAIL);
            }
        }
    }

    /// An invented `sbsp` payload at `BASE`: a pathfinding block whose
    /// first element holds `count` refs.
    fn sbsp(count: u32, refs: &[u32]) -> Vec<u8> {
        const PF: usize = 0x100;
        const ARRAY: usize = 0x200;
        let mut b = vec![0u8; 0x300];
        let put = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut b, PATHFINDING_COUNT, 1);
        put(&mut b, PATHFINDING, BASE + PF as u32);
        put(&mut b, PF + REF_COUNT as usize, count);
        put(&mut b, PF + REFS as usize, BASE + ARRAY as u32);
        for (i, &r) in refs.iter().enumerate() {
            put(&mut b, ARRAY + 4 * i, r);
        }
        b
    }

    const BASE: u32 = 0x1000_0000;

    #[test]
    fn retail_refs_are_the_pathfinding_block_s_words_none_past_its_count() {
        let b = sbsp(3, &[5, 0x8000_0001, NONE]);
        assert_eq!(retail_refs(&b, BASE, 3), Ok(Some(vec![5, 0x8000_0001, NONE])));
        // Surfaces past the array's count have no ref, as 0x1fa3a0 bounds them.
        assert_eq!(retail_refs(&b, BASE, 5), Ok(Some(vec![5, 0x8000_0001, NONE, NONE, NONE])));
        assert_eq!(retail_refs(&b, BASE, 0), Ok(Some(Vec::new())));
        // No pathfinding block: no refs at all.
        let mut none = b.clone();
        none[PATHFINDING_COUNT..PATHFINDING_COUNT + 4].fill(0);
        assert_eq!(retail_refs(&none, BASE, 3), Ok(None));
        // An array outside the payload is refused, naming it.
        let far = sbsp(100, &[]);
        let e = retail_refs(&far, BASE, 100).unwrap_err();
        assert!(e.starts_with("path refs: a surface's ref at "), "{e}");
    }
}
