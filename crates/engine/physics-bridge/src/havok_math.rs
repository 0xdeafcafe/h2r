//! Havok's guest-facing matrix, transform and rotation routines. The
//! arithmetic uses the guest's SSE and x87 modes, including the retail
//! order of component reads and stores when the operands overlap.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, R};

mod matrix;
mod rotation;
mod transform;

#[cfg(test)]
mod tests;

macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

const TRANSFORM_MUL: u32 = 0x2d_a450;
const MATRIX_TRANSPOSE: u32 = 0x2d_a7a0;
const MATRIX_MUL: u32 = 0x2d_a8c0;
const MATRIX_MUL_INVERSE: u32 = 0x2d_a930;

/// The transform and matrix methods call each other through their guest ABI.
pub(crate) const CALLEES: [(u32, u32); 4] = [
    (TRANSFORM_MUL, 8),
    (MATRIX_TRANSPOSE, 4),
    (MATRIX_MUL, 8),
    (MATRIX_MUL_INVERSE, 8),
];

pub(crate) const REFERENCES: [u32; 0] = [];

pub(crate) static SITES: [Site; 16] = [
    site(
        0x2d_a2d0,
        282,
        0xbd5e2d3442a97a12,
        body!(rotation::quaternion_from_matrix),
        &[],
    ),
    site(
        0x2d_a3f0,
        95,
        0xd22c17030d4eb18a,
        body!(transform::inverse),
        &[0x2d_a406],
    ),
    site(
        TRANSFORM_MUL,
        115,
        0xc7c58d23f7a9e221,
        body!(transform::multiply),
        &[],
    ),
    site(
        0x2d_a4d0,
        248,
        0x6ec86a19442d57dc,
        body!(transform::inverse_multiply),
        &[],
    ),
    site(
        0x2d_a5d0,
        63,
        0xbfad79dd9aa03442,
        body!(transform::multiply_in_place),
        &[0x2d_a609],
    ),
    site(
        0x2d_a610,
        78,
        0x2362da23a7bba287,
        body!(transform::position),
        &[],
    ),
    site(
        0x2d_a660,
        118,
        0xd861efc39bcd3609,
        body!(transform::inverse_position),
        &[],
    ),
    site(
        0x2d_a6e0,
        71,
        0x640b11705c9b32eb,
        body!(transform::direction),
        &[],
    ),
    site(
        MATRIX_TRANSPOSE,
        70,
        0x16cf9ff5ea417092,
        body!(matrix::transpose),
        &[],
    ),
    site(
        0x2d_a7f0,
        143,
        0x541cf6932cddfe08,
        body!(matrix::approximately_equal),
        &[],
    ),
    site(0x2d_a880, 57, 0xcb22a2222c1db78a, body!(matrix::add), &[]),
    // Discovery reports 92 bytes. The fingerprint also covers seven skipped alignment bytes.
    site(
        MATRIX_MUL,
        99,
        0x00d51ca680fa5b85,
        body!(matrix::multiply),
        &[],
    ),
    site(
        MATRIX_MUL_INVERSE,
        104,
        0xfa12fbd207dfe983,
        body!(matrix::multiply_inverse),
        &[0x2d_a992],
    ),
    site(
        0x2d_a9a0,
        48,
        0xe89cc8f298a91e6d,
        body!(matrix::change_basis),
        &[0x2d_a9bb, 0x2d_a9c8],
    ),
    site(
        0x37_2500,
        223,
        0x78c667760029cccc,
        body!(rotation::matrix_from_quaternion),
        &[],
    ),
    site(
        0x37_25e0,
        146,
        0xb5d0f808e7079b19,
        body!(rotation::atan2_approximation),
        &[],
    ),
];

/// Apply a matrix's three columns to the coordinates in XMM0. The product
/// sums X before Y before Z and leaves its result in XMM0. These bodies use
/// identical instruction spacing beginning at the column-two load.
pub(super) fn rotate_columns(m: &mut M, pc: u32, matrix: u32) -> R {
    m.load_ps(pc, 2, matrix.wrapping_add(32))?;
    m.load_ps(pc + 4, 3, matrix.wrapping_add(16))?;
    m.pick(1, 0, 0xaa);
    m.mulps(pc + 15, 2, 1)?;
    m.pick(1, 0, 0x55);
    m.mulps(pc + 25, 3, 1)?;
    m.pick(1, 0, 0);
    m.load_ps(pc + 35, 0, matrix)?;
    m.mulps(pc + 38, 0, 1)?;
    m.addps(pc + 41, 0, 3)?;
    m.addps(pc + 44, 0, 2)
}
