//! Building the Havok world and taking an entity's proxies out of the broad
//! phase. Virtual and direct calls stay guest calls.

use crate::callback_abi::{Site, site};

mod construct;
mod remove;

#[cfg(test)]
mod tests;

/// The allocator global.
const MEMORY: u32 = 0x48_0118;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 22] = [
    (0x27_9740, 0),
    (0x2d_8e70, 0),
    (0x2d_8f10, 4),
    (0x2d_8f60, 4),
    (0x2d_8fb0, 4),
    (0x2d_90e0, 0xc),
    (0x2d_9160, 0),
    (0x2e_4f70, 0),
    (0x2e_5fd0, 8),
    (0x30_c770, 0),
    (0x30_cb70, 4),
    (0x30_d870, 4),
    (0x30_d900, 0),
    (0x30_dc80, 0),
    (0x30_f2d0, 4),
    (0x31_1340, 0),
    (0x31_1ba0, 4),
    (0x31_71a0, 4),
    (0x31_73f0, 0x10),
    (0x31_9080, 4),
    (0x37_28c0, 0x14),
    (0x37_2a40, 0),
];

/// A function pointer the constructor passes on and the two unwind handlers.
pub(crate) const REFERENCES: [u32; 3] = [0x30_1a40, 0x37_5400, 0x37_569f];

/// In address order.
#[rustfmt::skip]
pub(crate) static SITES: [Site; 2] = [
    site(0x30_e140, 376, 0x3098_15ce_bc04_c452, |pc, cpu, mem| crate::shape_math::run(remove::from_broad_phase, pc, cpu, mem), &[0x30_e16e, 0x30_e19a, 0x30_e20a, 0x30_e245, 0x30_e264, 0x30_e280, 0x30_e292, 0x30_e2a3]),
    site(0x31_01c0, 1850, 0xd273_d2e4_ad54_1864, |pc, cpu, mem| crate::shape_math::run(construct::world, pc, cpu, mem), &[
        0x31_0343, 0x31_0369, 0x31_0370, 0x31_0377, 0x31_037e, 0x31_0385, 0x31_03ac, 0x31_03bd,
        0x31_0433, 0x31_0462, 0x31_0479, 0x31_049a, 0x31_04e4, 0x31_04fe, 0x31_051c, 0x31_053f,
        0x31_0561, 0x31_057e, 0x31_058d, 0x31_05ec, 0x31_062c, 0x31_06fb, 0x31_070d, 0x31_0727,
        0x31_0753, 0x31_0780, 0x31_079e, 0x31_07b1, 0x31_07dc, 0x31_088d, 0x31_08b7,
    ]),
];
