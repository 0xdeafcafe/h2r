//! The `materials` part: per `matg` material row, in row order, the row's
//! vehicle terrain words (`+0x94..+0xa8`): ground friction, normal k1,
//! normal k0, depth and damp fraction scales. A mass point's ground contact
//! scales its `phys` ground words by the row of the surface's material
//! type.
//!
//! The rows are measured (V: 32 rows on every disc map but `ui`, which has
//! none; the next block starts 32 rows of `0x374` and the rows' own `0x80`
//! bytes of blocks on). The terrain words' place is the tag definition's
//! order (V: on every disc map row 31, ice, holds a ground friction scale
//! of 0.125 there and every other row zeros; **S** until the mass point
//! slice reads what `0x83970` makes of a zero).

use super::{BlockField, Error, Resolve, Result, Words};

/// The part's name in errors.
pub const PART: &str = "materials";
/// `matg +0x194`, the materials block.
pub const MATG_MATERIALS: usize = 0x194;
/// Bytes of one `matg` material row.
pub const ROW_LEN: usize = 0x374;
/// The rows `matg` holds.
pub const TYPES: usize = 32;
/// Where a row's vehicle terrain words start.
pub const TERRAIN: usize = 0x94;
/// The terrain words' bytes: five `f32`.
pub const WORDS_LEN: usize = 0x14;

/// One material type's vehicle terrain scales.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Terrain {
    pub ground_friction_scale: f32,
    pub ground_normal_k1_scale: f32,
    pub ground_normal_k0_scale: f32,
    pub ground_depth_scale: f32,
    pub ground_damp_fraction_scale: f32,
}

/// The rows, read.
pub fn read(d: &[u8]) -> Result<Vec<Terrain>> {
    if d.len() != TYPES * WORDS_LEN {
        return Err(if d.len() < TYPES * WORDS_LEN {
            Error::TooShort { part: PART, len: d.len(), need: TYPES * WORDS_LEN }
        } else {
            Error::TooLong { part: PART, len: d.len(), need: TYPES * WORDS_LEN }
        });
    }
    Ok(d.chunks(WORDS_LEN)
        .map(|r| {
            let w = Words(r);
            Terrain {
                ground_friction_scale: w.f32(0),
                ground_normal_k1_scale: w.f32(4),
                ground_normal_k0_scale: w.f32(8),
                ground_depth_scale: w.f32(12),
                ground_damp_fraction_scale: w.f32(16),
            }
        })
        .collect())
}

/// The part from a `matg` tag's data: [`TYPES`] rows, or an error.
pub fn part(matg: &[u8], resolve: &Resolve<'_>) -> Result<Vec<u8>> {
    let field = BlockField::read(matg, MATG_MATERIALS).ok_or(Error::TooShort {
        part: PART,
        len: matg.len(),
        need: MATG_MATERIALS + super::BLOCK_LEN,
    })?;
    if field.count as usize != TYPES {
        return Err(Error::Block { part: PART, at: MATG_MATERIALS, why: "matg does not hold its 32 material rows" });
    }
    let rows = resolve(field, ROW_LEN).ok_or(Error::Block {
        part: PART,
        at: MATG_MATERIALS,
        why: "matg's material rows do not resolve",
    })?;
    Ok(rows.chunks(ROW_LEN).flat_map(|r| r[TERRAIN..TERRAIN + WORDS_LEN].iter().copied()).collect())
}
