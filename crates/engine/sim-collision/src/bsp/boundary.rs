//! The collision BSP's ids at the guest boundary (docs/engine/wide-geometry.md,
//! "Ids at the guest boundary"). The decoded records hold 32-bit ids; the
//! guest's 15- and 16-bit packings exist only here. [`Bsp::decode`] widens
//! the guest's fields as it reads them, and a guest word a query produces
//! is narrowed here. A value that does not fit its guest field is
//! [`Bail::Narrow`], never a truncation.
//!
//! [`Bsp::decode`]: super::Bsp::decode
use super::NONE;
use crate::Bail;
use level_geo::ids::{self, Narrow};

/// A decoded 2D child with this bit set is a surface (its index in bits 0
/// to 30); [`NONE`] is no surface. Any other child is a 2D node.
pub const SURFACE: u32 = 1 << 31;

/// The largest surface a guest 2D child word holds: `0xffff` (surface
/// `0x7fff` with the flag) is the guest's none.
pub const MAX_CHILD_SURFACE: u32 = ids::MAX_FLAGGED15 - 1;

impl From<Narrow> for Bail {
    fn from(_: Narrow) -> Self {
        Bail::Narrow
    }
}

/// A guest plane word (a reference's or a surface's, bit 15 flips) as the
/// plane index and the flip.
pub fn widen_plane(word: u16) -> (u32, bool) {
    ids::widen_flagged15(word)
}

/// A node's guest plane index, sign-extended as the guest's `movsx` reads
/// it: `0x8000` and up are negative, which no plane is.
pub fn widen_node_plane(word: u16) -> u32 {
    word as i16 as i32 as u32
}

/// A guest 2D child word (bit 15: a surface, `0xffff` none) as a decoded
/// child: [`SURFACE`] and the index, [`NONE`], or the 2D node.
pub fn widen_child(word: u16) -> u32 {
    if word == u16::MAX {
        NONE
    } else {
        match ids::widen_flagged15(word) {
            (surface, true) => SURFACE | surface,
            (node, false) => node,
        }
    }
}

/// The guest's 16-bit plane word for a plane index and its flip (bit 15).
pub fn plane_half(index: u32, flip: bool) -> Result<u16, Bail> {
    Ok(ids::narrow_flagged15("surface", "plane", index, flip)?)
}

/// The guest's sign-extended plane word of a result (R `+0x10`): the
/// 16-bit word with bit 15 carried into the high half.
pub fn plane_word(index: u32, flip: bool) -> Result<u32, Bail> {
    Ok(plane_half(index, flip)? as i16 as i32 as u32)
}

/// A decoded 2D child as the guest's word: the inverse of [`widen_child`].
pub fn child_word(child: u32) -> Result<u16, Bail> {
    if child == NONE {
        return Ok(u16::MAX);
    }
    if child & SURFACE != 0 {
        let surface = child & !SURFACE;
        ids::check(
            "2d node",
            "surface",
            surface.into(),
            MAX_CHILD_SURFACE.into(),
        )?;
        return Ok(ids::narrow_flagged15("2d node", "surface", surface, true)?);
    }
    Ok(ids::narrow_flagged15("2d node", "child", child, false)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_words_round_trip() {
        for index in [0, 1, 0x1234, 0x7fff] {
            for flip in [false, true] {
                let half = plane_half(index, flip).unwrap();
                assert_eq!(widen_plane(half), (index, flip));
                assert_eq!(plane_word(index, flip).unwrap(), half as i16 as i32 as u32);
            }
        }
        assert_eq!(plane_word(0, true), Ok(0xffff_8000));
        assert_eq!(plane_word(0x7fff, false), Ok(0x7fff));
        assert_eq!(plane_word(0x7fff, true), Ok(u32::MAX));
        for raw in [0u16, 0x7fff, 0x8000, 0xffff] {
            let (index, flip) = widen_plane(raw);
            assert_eq!(plane_half(index, flip), Ok(raw));
        }
    }

    #[test]
    fn plane_words_refuse_one_past_the_limit() {
        for flip in [false, true] {
            assert_eq!(plane_half(0x8000, flip), Err(Bail::Narrow));
            assert_eq!(plane_word(0x8000, flip), Err(Bail::Narrow));
        }
        assert_eq!(plane_word(u32::MAX, false), Err(Bail::Narrow));
    }

    #[test]
    fn node_planes_sign_extend() {
        assert_eq!(widen_node_plane(0), 0);
        assert_eq!(widen_node_plane(0x7fff), 0x7fff);
        assert_eq!(widen_node_plane(0x8000), 0xffff_8000);
        assert_eq!(widen_node_plane(0xffff), u32::MAX);
    }

    #[test]
    fn child_words_round_trip() {
        for raw in [0u16, 1, 0x7fff, 0x8000, 0x8001, 0xfffe, 0xffff] {
            assert_eq!(child_word(widen_child(raw)), Ok(raw));
        }
        assert_eq!(widen_child(0), 0);
        assert_eq!(widen_child(0x7fff), 0x7fff);
        assert_eq!(widen_child(0x8000), SURFACE);
        assert_eq!(widen_child(0xfffe), SURFACE | 0x7ffe);
        assert_eq!(widen_child(0xffff), NONE);
        assert_eq!(child_word(NONE), Ok(0xffff));
        assert_eq!(child_word(SURFACE | MAX_CHILD_SURFACE), Ok(0xfffe));
    }

    #[test]
    fn child_words_refuse_one_past_the_limit() {
        // A node past bit 15, and the surface whose word would read as none.
        assert_eq!(child_word(0x8000), Err(Bail::Narrow));
        assert_eq!(
            child_word(SURFACE | (MAX_CHILD_SURFACE + 1)),
            Err(Bail::Narrow)
        );
        assert_eq!(child_word(SURFACE | 0x8000), Err(Bail::Narrow));
        assert_eq!(child_word(0x7fff_ffff), Err(Bail::Narrow));
    }
}
