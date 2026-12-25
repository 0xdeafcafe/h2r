//! The narrow-phase bodies of the sphere agents: `hkSphereCapsuleAgent`,
//! `hkSphereTriangleAgent` and `hkSphereBoxAgent`, with their contact
//! processing, closest points and penetration queries. The geometric
//! callees (`0x308830`, `0x308910`, `0x308d90`) and the collector and
//! contact manager virtuals use guest calls. The inverse transform at
//! `0x2da660` dispatches through the same ABI to the native math family.
//!
//! While the monitor stream is on (`[0x480154]` below `[0x480158]`) each
//! body records the time on the way in and out. It stores the record's label,
//! yields with `READ_TSC` at the `rdtsc` and is entered again at the next
//! instruction with the counter in EDX:EAX.

use crate::callback_abi::{Site, site};

mod boxed;
mod capsule;
mod frame;
mod manifold;
mod triangle;

#[cfg(test)]
mod tests;

/// A site body behind the adapter's function signature.
macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 5] = [
    (0x2d_91d0, 0),
    (0x2d_a660, 8),
    (0x30_8830, 0),
    (0x30_8910, 0),
    (0x30_8d90, 0),
];

/// The bodies take no code addresses.
pub(crate) const REFERENCES: [u32; 0] = [];

/// In address order.
pub(crate) static SITES: [Site; 13] = [
    site(
        0x2f_0100,
        847,
        0x8f0595a5a14db6bd,
        body!(capsule::process),
        &[0x2f_0158, 0x2f_01f8, 0x2f_03d0, 0x2f_0416],
    ),
    site(
        0x2f_0450,
        685,
        0xb0397d2e73836fa3,
        body!(capsule::closest_method),
        &[0x2f_0518, 0x2f_06c6],
    ),
    site(
        0x2f_0700,
        683,
        0x1ba6a310f3143e8b,
        body!(capsule::closest_static),
        &[0x2f_07c8, 0x2f_0976],
    ),
    site(
        0x2f_09b0,
        325,
        0xd4cf524bd7469cbc,
        body!(capsule::penetrations),
        &[0x2f_0a68, 0x2f_0ac4],
    ),
    site(
        0x2f_1080,
        492,
        0x8410781be80458d6,
        body!(triangle::process),
        &[0x2f_10d8, 0x2f_117b, 0x2f_11f5, 0x2f_1233],
    ),
    site(
        0x2f_1270,
        367,
        0x7c3cbdf16ca722fd,
        body!(triangle::closest_method),
        &[0x2f_133b, 0x2f_13a8],
    ),
    site(
        0x2f_13e0,
        381,
        0x708f30c62614bc35,
        body!(triangle::closest_static),
        &[0x2f_142c, 0x2f_14bb, 0x2f_1528],
    ),
    site(
        0x2f_1560,
        290,
        0xe8b25028b1dbfe72,
        body!(triangle::penetrations_method),
        &[0x2f_162d, 0x2f_164f],
    ),
    site(
        0x2f_1690,
        305,
        0x58a6904388fd20e2,
        body!(triangle::penetrations_static),
        &[0x2f_16e2, 0x2f_176b, 0x2f_1790],
    ),
    site(
        0x2f_1b80,
        798,
        0x342d63c188232fe3,
        body!(boxed::process),
        &[0x2f_1bd8, 0x2f_1c09, 0x2f_1e1f, 0x2f_1e65],
    ),
    site(
        0x2f_1ea0,
        651,
        0x5836fb89b2fcf583,
        body!(boxed::closest_method),
        &[0x2f_1efb, 0x2f_20f4],
    ),
    site(
        0x2f_2130,
        649,
        0xfae150a15e9f9581,
        body!(boxed::closest_static),
        &[0x2f_218b, 0x2f_2384],
    ),
    site(
        0x2f_23c0,
        319,
        0xcc3694a56ce4401e,
        body!(boxed::penetrations),
        &[0x2f_241b, 0x2f_24ce],
    ),
];
