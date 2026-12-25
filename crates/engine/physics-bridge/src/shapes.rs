//! The primitive collision shapes: `hkSphereShape`, `hkBoxShape`,
//! `hkMultiSphereShape`, `hkCapsuleShape` and `hkTriangleShape`. Their
//! constructors, serialisation records, bounds, supporting vertices and ray
//! casts. Virtual and direct calls stay guest calls.

use crate::callback_abi::{Site, site};

mod bounds;
mod capsule_cast;
mod casts;
mod closest;
mod ops;
mod records;
mod support;
mod triangle_cast;

#[cfg(test)]
mod tests;

/// A site body behind the adapter's function signature.
macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 12] = [
    (0x0d_c370, 0),
    (0x1c_58f0, 4),
    (0x2d_91d0, 0),
    (0x2d_a610, 8),
    (0x2d_ddf0, 0x24),
    (0x2d_dfc0, 0x10),
    (0x2d_eda0, 0xc),
    (0x2d_ef90, 4),
    (0x2d_f200, 4),
    (0x2d_f210, 4),
    (0x2f_c4e0, 4),
    (0x2f_e350, 0),
];

/// The capsule cast's unwind handler.
pub(crate) const REFERENCES: [u32; 1] = [0x37_3eeb];

/// In address order.
pub(crate) static SITES: [Site; 35] = [
    site(
        0x2d_dcd0,
        35,
        0xb3cbc86c8379cebe,
        body!(records::capsule_record),
        &[0x2d_dcde],
    ),
    site(
        0x2d_dd00,
        47,
        0x803e8ca6bd0d61f1,
        body!(records::capsule_update),
        &[0x2d_dd0e],
    ),
    site(
        0x2d_dd30,
        123,
        0x6e5c42e00cb205ff,
        body!(support::capsule_vertex),
        &[],
    ),
    site(
        0x2d_ddf0,
        459,
        0xb1a9b4941168edc7,
        body!(closest::line_to_line),
        &[],
    ),
    site(
        0x2d_dfc0,
        216,
        0x52e716e234addc75,
        body!(closest::point_on_segment),
        &[],
    ),
    site(
        0x2d_e0a0,
        65,
        0xb907d3c5cce81d0b,
        body!(records::capsule),
        &[],
    ),
    site(
        0x2d_e0f0,
        178,
        0xfb98b4b537eafccd,
        body!(bounds::capsule),
        &[],
    ),
    site(
        0x2d_e1b0,
        1435,
        0x02cb5f841d40c0e3,
        body!(capsule_cast::cast),
        &[
            0x2d_e1ee, 0x2d_e2a4, 0x2d_e549, 0x2d_e6fe, 0x2d_e71e, 0x2d_e732,
        ],
    ),
    site(
        0x2d_e750,
        72,
        0xfb8096e5e87e244a,
        body!(records::capsule_from_record),
        &[],
    ),
    site(
        0x2d_ecf0,
        21,
        0x807e830819276e39,
        body!(support::sphere),
        &[],
    ),
    site(
        0x2d_ed10,
        48,
        0xcbd287a5cf704ca7,
        body!(support::sphere_vertex_ids),
        &[],
    ),
    site(
        0x2d_ed40,
        21,
        0x3eda651187af02e9,
        body!(support::sphere_first_vertex),
        &[],
    ),
    site(
        0x2d_ed60,
        62,
        0xe6c3783a2e9735bb,
        body!(bounds::sphere),
        &[],
    ),
    site(
        0x2d_eda0,
        494,
        0x8bcc77fe38909917,
        body!(casts::sphere),
        &[],
    ),
    site(
        0x2d_ef90,
        31,
        0x9f50c16e173bfe6a,
        body!(records::sphere),
        &[],
    ),
    site(
        0x2d_efb0,
        55,
        0x90d99ee9872b1c63,
        body!(support::sphere_spheres),
        &[],
    ),
    site(
        0x2d_eff0,
        44,
        0x6bbc1cedf32f91ae,
        body!(records::sphere_from_record),
        &[],
    ),
    site(
        0x2f_c670,
        429,
        0xd4233cb2e32a2034,
        body!(casts::multisphere),
        &[],
    ),
    site(
        0x2f_c820,
        98,
        0xe5f55b2fa3366607,
        body!(records::multisphere_record),
        &[0x2f_c82f, 0x2f_c857],
    ),
    site(
        0x2f_c890,
        236,
        0xdab04f176f918cbf,
        body!(bounds::multisphere),
        &[],
    ),
    site(
        0x2f_c980,
        129,
        0x88bdf516fae3d07f,
        body!(casts::with_collector),
        &[0x2f_c9a7, 0x2f_c9fa],
    ),
    site(
        0x2f_ca10,
        79,
        0xb6b7bad881c623e4,
        body!(records::multisphere_from_record),
        &[],
    ),
    site(
        0x2f_cb70,
        43,
        0x85bc452096416338,
        body!(records::triangle_record),
        &[0x2f_cb7e],
    ),
    site(
        0x2f_cba0,
        153,
        0x3b82aac9770a9c22,
        body!(bounds::triangle),
        &[0x2f_cbd7, 0x2f_cbe5, 0x2f_cbf3],
    ),
    site(
        0x2f_cc40,
        55,
        0xde7f19992bba2d0b,
        body!(support::triangle_spheres),
        &[],
    ),
    site(
        0x2f_cc80,
        836,
        0x5b8a42c986c3ad01,
        body!(triangle_cast::cast),
        &[],
    ),
    site(
        0x2f_cfd0,
        184,
        0xe3ed9b4fd526f6f2,
        body!(support::triangle_vertex),
        &[],
    ),
    site(
        0x2f_e350,
        159,
        0xd42dcb39302076b0,
        body!(bounds::oriented_box),
        &[],
    ),
    site(
        0x2f_e3f0,
        27,
        0xe99910c5d7241e9d,
        body!(records::box_record),
        &[0x2f_e3fe],
    ),
    site(
        0x2f_e420,
        36,
        0xbde0c0310e6d97cd,
        body!(bounds::box_shape),
        &[0x2f_e43e],
    ),
    site(
        0x2f_e450,
        59,
        0xe1e3fd6e4798c4d2,
        body!(support::box_vertex),
        &[],
    ),
    site(
        0x2f_e490,
        86,
        0x6e9b9c66fe2ff45d,
        body!(support::box_vertex_ids),
        &[],
    ),
    site(
        0x2f_e4f0,
        95,
        0x72b4e2bcabe35513,
        body!(support::box_spheres),
        &[],
    ),
    site(
        0x2f_e550,
        381,
        0xf00ed0f5ef49b3ac,
        body!(casts::oriented_box),
        &[],
    ),
    site(
        0x2f_e6d0,
        94,
        0xf744c1bef1d96ec7,
        body!(records::box_from_record),
        &[],
    ),
];
