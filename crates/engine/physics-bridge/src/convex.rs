//! Convex collision shapes: the swept shape, the queries every convex shape
//! inherits, the welder wrapper and the convex vertices shape. Virtual and
//! direct calls stay guest calls.
//!
//! The vertices shape's constructor stays retail: one of its calls cannot be
//! reached, so the differential harness cannot cover it.

use crate::callback_abi::{Site, site};

mod construct;
mod forward;
mod machine;
mod shape;
mod sweep;
mod vertices;

#[cfg(test)]
mod tests;

/// A site body behind the adapter's function signature.
macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| machine::run($body, pc, cpu, mem)
    };
}

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 8] = [
    (0x0d_c370, 0),
    (0x1c_e210, 0),
    (0x27_9740, 0),
    (0x2d_9160, 0),
    (0x2d_f200, 4),
    (0x2d_f210, 4),
    (0x2f_c4e0, 4),
    (0x2f_e730, 0),
];

/// The destructor's unwind handler.
pub(crate) const REFERENCES: [u32; 1] = [0x37_3e68];

/// In address order.
pub(crate) static SITES: [Site; 28] = [
    site(
        0x09_f550,
        6,
        0xb08934581abbd849,
        body!(sweep::shape_type),
        &[],
    ),
    site(
        0x2d_bc40,
        119,
        0x738600d953193c51,
        body!(sweep::destroy),
        &[0x2d_bc80, 0x2d_bc97, 0x2d_bca6],
    ),
    site(
        0x2d_bcc0,
        37,
        0x2b476d5db35d1ca4,
        body!(sweep::record),
        &[0x2d_bcce],
    ),
    site(
        0x2d_bcf0,
        55,
        0x68539e127f577f42,
        body!(sweep::update),
        &[0x2d_bcfe],
    ),
    site(
        0x2d_bd30,
        8,
        0xbaf8733a7aa8ee9c,
        body!(forward::first_vertex),
        &[],
    ),
    site(
        0x2d_bd40,
        112,
        0x6134b932ca34f966,
        body!(sweep::support_vertex),
        &[0x2d_bd5c],
    ),
    site(
        0x2d_bdb0,
        82,
        0xff4b9a580e5fe67e,
        body!(sweep::convert_vertex_ids),
        &[0x2d_bdd0],
    ),
    site(
        0x2d_be10,
        128,
        0xa5a54119ce28163e,
        body!(sweep::bounds),
        &[0x2d_be31],
    ),
    site(
        0x2d_be90,
        30,
        0x7a8dafa2980e6178,
        body!(forward::sweep_cast_ray),
        &[0x2d_bea8],
    ),
    site(
        0x2d_beb0,
        59,
        0xca863841a9f7a445,
        body!(forward::sweep_cast_collect),
        &[0x2d_bee5],
    ),
    site(
        0x2d_bef0,
        8,
        0xbaf8633a7aa8d36c,
        body!(forward::sphere_info),
        &[],
    ),
    site(
        0x2d_bf00,
        8,
        0xbaf85f3a7aa8cca0,
        body!(forward::spheres),
        &[],
    ),
    site(
        0x2d_bf10,
        121,
        0x091648ec6f880f5e,
        body!(sweep::construct),
        &[],
    ),
    site(
        0x2d_bfc0,
        111,
        0x4d9a7a14439f6e45,
        body!(sweep::construct_swept),
        &[],
    ),
    site(
        0x2d_f0b0,
        85,
        0xbda1645b46d28167,
        body!(shape::maximum_projection),
        &[0x2d_f0cd],
    ),
    site(
        0x2d_f110,
        136,
        0x84d6b66f8df57295,
        body!(shape::cast_ray_collect),
        &[0x2d_f137, 0x2d_f191],
    ),
    site(
        0x2d_f5d0,
        8,
        0x335f74015af52a70,
        body!(forward::welder_slot),
        &[],
    ),
    site(
        0x2f_c080,
        30,
        0x82a6be2b30598cac,
        body!(forward::welder_cast_ray),
        &[0x2f_c098],
    ),
    site(
        0x2f_c0a0,
        59,
        0xfd3a07aa4d4c5371,
        body!(forward::welder_cast_collect),
        &[0x2f_c0d5],
    ),
    site(
        0x2f_c4e0,
        25,
        0x01554a7f1009f582,
        body!(forward::welder_record),
        &[0x2f_c4ee],
    ),
    site(
        0x2f_d230,
        39,
        0x17047af385669fd2,
        body!(vertices::first_vertex),
        &[],
    ),
    site(
        0x2f_d260,
        406,
        0x54f25ce89bb422b4,
        body!(vertices::support_vertex),
        &[],
    ),
    site(
        0x2f_d430,
        398,
        0x7bed6e5ce193af49,
        body!(vertices::convert_vertex_ids),
        &[],
    ),
    site(
        0x2f_d5c0,
        353,
        0xde998fb81f7405e6,
        body!(vertices::cast_ray),
        &[],
    ),
    site(
        0x2f_d730,
        367,
        0x2abf1f4b2bf39282,
        body!(vertices::collision_spheres),
        &[],
    ),
    site(
        0x2f_d8a0,
        40,
        0x8d12afb86e7ddb6c,
        body!(construct::bounds),
        &[0x2f_d8c2],
    ),
    site(
        0x2f_d8d0,
        456,
        0x78b7743b931cee76,
        body!(construct::record),
        &[0x2f_d8e7, 0x2f_d914, 0x2f_d92b, 0x2f_d98c],
    ),
    site(
        0x2f_daa0,
        581,
        0xd47f4c64614e8566,
        body!(construct::copy_vertices),
        &[0x2f_daee, 0x2f_dc88],
    ),
];
