//! The arrays several structures' render blocks hold alike, kept once
//! (docs/engine/wide-geometry.md, "The shared block"). The level build
//! [`split`]s each block into a recipe and one raw every `wgeo` tag of the
//! map names; [`join`] gives back the block's exact bytes.
//!
//! A recipe, every field a little-endian `u32`: the run count; per run,
//! where it starts in the shared raw ([`OWN`]: the recipe's next own bytes)
//! and its length; then the own bytes.

use crate::wgeo::Error;

/// A run taken from the recipe itself.
pub const OWN: u32 = u32::MAX;
/// Bytes of a run.
const RUN: usize = 8;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn short(what: &'static str, need: usize, bytes: &[u8]) -> Error {
    Error::Truncated { what, need: need as u64, len: bytes.len() as u64 }
}

/// The block a recipe stands for, of at most `limit` bytes. `read` gives
/// `(start, length)` of the shared raw and refuses a range outside it.
pub fn join<E: From<Error>>(recipe: &[u8], limit: u32, mut read: impl FnMut(u32, u32) -> Result<Vec<u8>, E>) -> Result<Vec<u8>, E> {
    let count = u32_at(recipe, 0).ok_or_else(|| short("shared run count", 4, recipe))? as usize;
    let mut own = count.saturating_mul(RUN).saturating_add(4);
    if own > recipe.len() {
        return Err(short("shared runs", own, recipe).into());
    }
    let mut out = Vec::new();
    for run in recipe[4..own].chunks_exact(RUN) {
        let from = u32::from_le_bytes([run[0], run[1], run[2], run[3]]);
        let len = u32::from_le_bytes([run[4], run[5], run[6], run[7]]);
        let total = out.len() as u64 + u64::from(len);
        if total > u64::from(limit) {
            return Err(Error::Bad { what: "shared block length", value: total }.into());
        }
        if from != OWN {
            out.extend_from_slice(&read(from, len)?);
            continue;
        }
        let end = own.saturating_add(len as usize);
        out.extend_from_slice(recipe.get(own..end).ok_or_else(|| short("own bytes", end, recipe))?);
        own = end;
    }
    Ok(out)
}

/// Where each array of a render block lies: every section's indices, then
/// its streams' data. `None` for bytes that are not a render block.
fn arrays(block: &[u8]) -> Option<Vec<std::ops::Range<usize>>> {
    let word = |at: usize| u32_at(block, at).map(|w| w as usize);
    let mut out = Vec::new();
    for i in 0..word(0)? {
        let entry = 4 + i * crate::wgeo::ENTRY;
        let mut at = word(entry)?;
        for _ in 0..word(entry + 12)? {
            at = (at + crate::wgeo::PART + word(at + 0x18)?).next_multiple_of(4);
        }
        at += word(entry + 16)? * crate::wgeo::SUBPART;
        let indices = at..at + word(entry + 8)? * 4;
        at = indices.end;
        out.push(indices);
        for _ in 0..word(entry + 20)? {
            let data = at + crate::wgeo::STREAM;
            let end = data + word(at + 8)?;
            out.push(data..end);
            at = end.next_multiple_of(4);
        }
    }
    let ordered = out.windows(2).all(|w| w[0].end <= w[1].start);
    let inside = out.last().is_none_or(|r| r.end <= block.len());
    (ordered && inside).then_some(out)
}

/// `block` as a recipe, each of its arrays put in the shared raw by
/// `place`, which answers where it lies there. `None` for bytes that are
/// not a render block.
pub fn split(block: &[u8], mut place: impl FnMut(&[u8]) -> u32) -> Option<Vec<u8>> {
    let mut runs: Vec<[u32; 2]> = Vec::new();
    let mut own = Vec::new();
    let mut at = 0;
    for array in arrays(block)?.into_iter().filter(|r| !r.is_empty()) {
        if at < array.start {
            runs.push([OWN, u32::try_from(array.start - at).ok()?]);
            own.extend_from_slice(&block[at..array.start]);
        }
        at = array.end;
        let bytes = &block[array];
        runs.push([place(bytes), u32::try_from(bytes.len()).ok()?]);
    }
    if at < block.len() {
        runs.push([OWN, u32::try_from(block.len() - at).ok()?]);
        own.extend_from_slice(&block[at..]);
    }
    let mut out = u32::try_from(runs.len()).ok()?.to_le_bytes().to_vec();
    out.extend(runs.iter().flatten().flat_map(|w| w.to_le_bytes()));
    out.extend_from_slice(&own);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One section: a part with 3 raw bytes, a subpart, 3 indices and a
    /// 5-byte stream, laid out as `wgeo::encode_render` does.
    fn block(material: u32) -> Vec<u8> {
        let mut b = Vec::new();
        for w in [1, 32, 5, 3, 1, 1, 1, 0, 0, material, 0, 3, 0, 1, 3, 0x0030_2010] {
            b.extend_from_slice(&u32::to_le_bytes(w));
        }
        for w in [0, 3, 0, 0, 0, 1, 2, 0, 0x0101, 5] {
            b.extend_from_slice(&u32::to_le_bytes(w));
        }
        b.extend_from_slice(&[1, 2, 3, 4, 5, 0, 0, 0]);
        b
    }

    fn take(pool: &[u8], at: u32, len: u32) -> Result<Vec<u8>, Error> {
        let (at, len) = (at as usize, len as usize);
        pool.get(at..at + len).map(<[u8]>::to_vec).ok_or_else(|| short("shared", at + len, pool))
    }

    #[test]
    fn two_blocks_alike_but_for_a_material_share_their_arrays_and_read_back_exactly() {
        let mut pool: Vec<u8> = Vec::new();
        let mut held: Vec<(Vec<u8>, u32)> = Vec::new();
        let mut place = |bytes: &[u8]| {
            if let Some((_, at)) = held.iter().find(|(b, _)| b == bytes) {
                return *at;
            }
            let at = pool.len() as u32;
            pool.extend_from_slice(bytes);
            held.push((bytes.to_vec(), at));
            at
        };
        let recipes = [7, 9].map(|m| split(&block(m), &mut place).unwrap());
        assert_eq!(pool.len(), 12 + 5, "each array once");
        for (m, recipe) in [7, 9].into_iter().zip(&recipes) {
            assert_eq!(join(recipe, 1 << 20, |at, len| take(&pool, at, len)), Ok(block(m)));
        }
    }

    #[test]
    fn a_recipe_past_its_limit_or_cut_short_is_refused() {
        let mut pool = Vec::new();
        let recipe = split(&block(7), |b| {
            pool.extend_from_slice(b);
            (pool.len() - b.len()) as u32
        })
        .unwrap();
        assert!(join(&recipe, 16, |at, len| take(&pool, at, len)).is_err());
        assert!(join(&recipe[..recipe.len() - 1], 1 << 20, |at, len| take(&pool, at, len)).is_err());
        assert!(join(&recipe, 1 << 20, |at, len| take(&[], at, len)).is_err());
        assert!(split(&block(7)[..40], |_| 0).is_none());
    }
}
