//! The contact agents for a sphere against a capsule, box, triangle or welded
//! convex, and for two welded convexes: their factories, teardown and the
//! entries that hand a query on. Most pairs differ only in their tables and
//! the query they call, so each body is shared and takes those as constants.
//! Virtual and direct calls stay guest calls.

use crate::callback_abi::{Site, site};
use welded::WeldedBody;

mod cast;
mod create;
mod frame;
mod pair;
mod process;
mod release;
mod welded;

#[cfg(test)]
mod tests;

/// A site body behind the adapter's function signature.
macro_rules! body {
    ($body:expr) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

const fn small(entry: u32, table: u32, table_first: bool) -> create::Small {
    create::Small {
        entry,
        table,
        table_first,
    }
}

const fn welder(entry: u32, handler: u32, table: u32) -> create::Welder {
    create::Welder {
        entry,
        handler,
        table,
    }
}

const fn triangle(entry: u32, body_slot: u32, reversed_table: Option<u32>) -> create::Triangle {
    create::Triangle {
        entry,
        body_slot,
        reversed_table,
    }
}

const fn query(entry: u32, handler: u32, target: u32) -> pair::Query {
    pair::Query {
        entry,
        handler,
        target,
    }
}

const fn wrap(entry: u32, target: u32) -> welded::Wrapper {
    welded::Wrapper { entry, target }
}

const fn cast_of(entry: u32, handler: u32) -> cast::Cast {
    cast::Cast { entry, handler }
}

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 23] = [
    (0x2e_9210, 0xc),
    (0x2e_95d0, 4),
    (0x2e_a530, 0x14),
    (0x2e_a640, 0),
    (0x2e_a830, 0x10),
    (0x2e_a940, 0),
    (0x2e_ab70, 0x10),
    (0x2e_ad90, 0),
    (0x2f_0100, 0x10),
    (0x2f_0450, 0x10),
    (0x2f_0700, 0),
    (0x2f_09b0, 0),
    (0x2f_1080, 0x10),
    (0x2f_1270, 0x10),
    (0x2f_13e0, 0),
    (0x2f_1560, 0x10),
    (0x2f_1690, 0),
    (0x2f_1b80, 0x10),
    (0x2f_1ea0, 0x10),
    (0x2f_2130, 0),
    (0x2f_23c0, 0),
    (0x2f_e830, 0),
    (0x30_8910, 0),
];

/// The unwind handlers, and the query the welder's shape test compares with.
pub(crate) const REFERENCES: [u32; 20] = [
    0x2e_e390, 0x37_49c8, 0x37_49e8, 0x37_4a10, 0x37_4a33, 0x37_4a48, 0x37_4a68, 0x37_4a90,
    0x37_4aa8, 0x37_4ac8, 0x37_4af0, 0x37_4cab, 0x37_4ce8, 0x37_4d08, 0x37_4d30, 0x37_4d68,
    0x37_4d88, 0x37_4da8, 0x37_4dcb, 0x37_4e10,
];

/// In address order.
pub(crate) static SITES: [Site; 55] = [
    site(
        0x2f_0070,
        34,
        0xc490d107f0c169bc,
        body!(release::agent),
        &[0x2f_0088, 0x2f_0090],
    ),
    site(
        0x2f_00a0,
        41,
        0xcf0083fb7ea6d94c,
        body!(|m, pc| create::small(m, pc, &small(0x2f_00a0, 0x41_2cf4, true))),
        &[0x2f_00af],
    ),
    site(
        0x2f_00d0,
        41,
        0x9294a3ff646d96a9,
        body!(|m, pc| create::small(m, pc, &small(0x2f_00d0, 0x41_2d14, false))),
        &[0x2f_00df],
    ),
    site(
        0x2f_0b00,
        31,
        0xbae9e5b2590319d8,
        body!(|m, pc| pair::forward(m, pc, 0x2f_0b00, 0x2f_09b0)),
        &[0x2f_0b19],
    ),
    site(
        0x2f_0b20,
        90,
        0xee8b19ac8d21d421,
        body!(|m, pc| pair::penetrations(m, pc, query(0x2f_0b20, 0x37_49c8, 0x2f_09b0), 0x10)),
        &[0x2f_0b69],
    ),
    site(
        0x2f_0b80,
        88,
        0xd068fc15835e17d9,
        body!(|m, pc| pair::penetrations(m, pc, query(0x2f_0b80, 0x37_49c8, 0x2f_09b0), 0)),
        &[0x2f_0bc9],
    ),
    site(
        0x2f_0be0,
        96,
        0x003b8b3f78281d1e,
        body!(|m, pc| pair::closest_method(m, pc, query(0x2f_0be0, 0x37_49e8, 0x2f_0450))),
        &[0x2f_0c2f],
    ),
    site(
        0x2f_0c40,
        94,
        0xfc1ea7fd9a8171c1,
        body!(|m, pc| pair::closest_static(m, pc, query(0x2f_0c40, 0x37_49e8, 0x2f_0700))),
        &[0x2f_0c8f],
    ),
    site(
        0x2f_0ca0,
        250,
        0x0ed557c86cd935ac,
        body!(|m, pc| cast::convex(m, pc, cast_of(0x2f_0ca0, 0x37_4a10))),
        &[0x2f_0d85],
    ),
    site(
        0x2f_0da0,
        95,
        0x1b775945f6c3d923,
        body!(|m, pc| process::reversed(m, pc, 0x2f_0da0, 0x2f_0100)),
        &[0x2f_0dc5],
    ),
    site(
        0x2f_0e70,
        122,
        0xf02282635d767b8e,
        body!(|m, pc| create::triangle(m, pc, &triangle(0x2f_0e70, 0x1c, None))),
        &[0x2f_0e96, 0x2f_0ed5],
    ),
    site(
        0x2f_0ef0,
        128,
        0xf19aa22c5aa2f26e,
        body!(|m, pc| create::triangle(m, pc, &triangle(0x2f_0ef0, 0x18, Some(0x41_2d68)))),
        &[0x2f_0f16, 0x2f_0f55],
    ),
    site(
        0x2f_17d0,
        90,
        0xebf659c081287a4e,
        body!(|m, pc| pair::penetrations_method(m, pc, query(0x2f_17d0, 0x37_4a48, 0x2f_1560))),
        &[0x2f_1819],
    ),
    site(
        0x2f_1830,
        88,
        0xda70e2d6952e7a5d,
        body!(|m, pc| pair::penetrations(m, pc, query(0x2f_1830, 0x37_4a48, 0x2f_1690), 0)),
        &[0x2f_1879],
    ),
    site(
        0x2f_1890,
        96,
        0x5dfe80ae82a5ab00,
        body!(|m, pc| pair::closest_method(m, pc, query(0x2f_1890, 0x37_4a68, 0x2f_1270))),
        &[0x2f_18df],
    ),
    site(
        0x2f_18f0,
        94,
        0xd73b1f9544da95c6,
        body!(|m, pc| pair::closest_static(m, pc, query(0x2f_18f0, 0x37_4a68, 0x2f_13e0))),
        &[0x2f_193f],
    ),
    site(
        0x2f_1950,
        250,
        0x7a29340566f86c93,
        body!(|m, pc| cast::convex(m, pc, cast_of(0x2f_1950, 0x37_4a90))),
        &[0x2f_1a35],
    ),
    site(
        0x2f_1a50,
        95,
        0x9c708effe00d81b0,
        body!(|m, pc| process::reversed(m, pc, 0x2f_1a50, 0x2f_1080)),
        &[0x2f_1a75],
    ),
    site(
        0x2f_1b20,
        41,
        0x79dee45cebf4a4d1,
        body!(|m, pc| create::small(m, pc, &small(0x2f_1b20, 0x41_2da0, true))),
        &[0x2f_1b2f],
    ),
    site(
        0x2f_1b50,
        41,
        0x0ce963b5e4c000ad,
        body!(|m, pc| create::small(m, pc, &small(0x2f_1b50, 0x41_2dc0, false))),
        &[0x2f_1b5f],
    ),
    site(
        0x2f_2500,
        31,
        0x49a0b5e6f16a17c8,
        body!(|m, pc| pair::forward(m, pc, 0x2f_2500, 0x2f_23c0)),
        &[0x2f_2519],
    ),
    site(
        0x2f_2520,
        90,
        0x7575aabbd483baea,
        body!(|m, pc| pair::penetrations(m, pc, query(0x2f_2520, 0x37_4aa8, 0x2f_23c0), 0x10)),
        &[0x2f_2569],
    ),
    site(
        0x2f_2580,
        88,
        0xb89cc217be91548a,
        body!(|m, pc| pair::penetrations(m, pc, query(0x2f_2580, 0x37_4aa8, 0x2f_23c0), 0)),
        &[0x2f_25c9],
    ),
    site(
        0x2f_25e0,
        96,
        0x0f66a0d3257af6a9,
        body!(|m, pc| pair::closest_method(m, pc, query(0x2f_25e0, 0x37_4ac8, 0x2f_1ea0))),
        &[0x2f_262f],
    ),
    site(
        0x2f_2640,
        94,
        0x7b5d950d9ef5b726,
        body!(|m, pc| pair::closest_static(m, pc, query(0x2f_2640, 0x37_4ac8, 0x2f_2130))),
        &[0x2f_268f],
    ),
    site(
        0x2f_26a0,
        250,
        0x669df15ef7d02806,
        body!(|m, pc| cast::convex(m, pc, cast_of(0x2f_26a0, 0x37_4af0))),
        &[0x2f_2785],
    ),
    site(
        0x2f_27a0,
        95,
        0x53c8070cf0cf67a3,
        body!(|m, pc| process::reversed(m, pc, 0x2f_27a0, 0x2f_1b80)),
        &[0x2f_27c5],
    ),
    site(
        0x2f_9740,
        69,
        0xd359007f8b47ebe9,
        body!(welded::collide_method),
        &[0x2f_977f],
    ),
    site(
        0x2f_9790,
        67,
        0x50376db41052c9f9,
        body!(welded::collide_static),
        &[0x2f_97cf],
    ),
    site(
        0x2f_98a0,
        42,
        0xfa9306e31ca4c127,
        body!(release::uses_convex_test),
        &[],
    ),
    site(
        0x2f_98d0,
        119,
        0x1b774f999c13463c,
        body!(|m, pc| welded::penetrations_static(m, pc, query(0x2f_98d0, 0x37_4ce8, 0x2e_ad90))),
        &[0x2f_9938],
    ),
    site(
        0x2f_9950,
        125,
        0x823e066db5b6f694,
        body!(|m, pc| welded::closest_static(m, pc, query(0x2f_9950, 0x37_4d08, 0x2e_a940))),
        &[0x2f_99be],
    ),
    site(
        0x2f_99d0,
        315,
        0x4d78f07e9bbc6ff8,
        body!(|m, pc| cast::welded_static(m, pc, cast_of(0x2f_99d0, 0x37_4d30))),
        &[0x2f_9af6],
    ),
    site(
        0x2f_9b10,
        37,
        0x6c8b68a1bc0b7a06,
        body!(|m, pc| release::array(m, pc, 0x2f_9b10, 8)),
        &[0x2f_9b33],
    ),
    site(
        0x2f_9bb0,
        94,
        0xfecec36ca4caa210,
        body!(|m, pc| create::welder(m, pc, &welder(0x2f_9bb0, 0x37_4cab, 0x41_2f5c))),
        &[0x2f_9bd6, 0x2f_9bf6],
    ),
    site(
        0x2f_9d40,
        121,
        0x1b556f674e53fc00,
        body!(|m, pc| welded::penetrations_method(m, pc, query(0x2f_9d40, 0x37_4ce8, 0x2e_ab70))),
        &[0x2f_9da8],
    ),
    site(
        0x2f_9dc0,
        127,
        0x947200b4c3e1e744,
        body!(|m, pc| welded::closest_method(m, pc, query(0x2f_9dc0, 0x37_4d08, 0x2e_a830))),
        &[0x2f_9e2e],
    ),
    site(
        0x2f_9e40,
        59,
        0x1d1f6067d1993796,
        body!(|m, pc| welded::penetrate_method(
            m,
            pc,
            wrap(0x2f_9e40, 0x2e_9210),
            WeldedBody::First
        )),
        &[0x2f_9e75],
    ),
    site(
        0x2f_9ef0,
        37,
        0x542e13cd17919225,
        body!(|m, pc| release::array(m, pc, 0x2f_9ef0, 7)),
        &[0x2f_9f13],
    ),
    site(
        0x2f_9f20,
        326,
        0x8de976e2b3d23db1,
        body!(|m, pc| cast::welded_method(m, pc, cast_of(0x2f_9f20, 0x37_4d30))),
        &[0x2f_a051],
    ),
    site(
        0x2f_a070,
        94,
        0xd75a6f3edac3d834,
        body!(|m, pc| create::welder(m, pc, &welder(0x2f_a070, 0x37_4cab, 0x41_2f7c))),
        &[0x2f_a096, 0x2f_a0b6],
    ),
    site(
        0x2f_ab30,
        64,
        0x955056b5d8c29ee4,
        body!(|m, pc| welded::linear_method(m, pc, wrap(0x2f_ab30, 0x2e_ab70))),
        &[0x2f_ab6a],
    ),
    site(
        0x2f_ab70,
        62,
        0x54637e8ae9489e2e,
        body!(|m, pc| welded::query_static(m, pc, wrap(0x2f_ab70, 0x2e_ad90))),
        &[0x2f_abaa],
    ),
    site(
        0x2f_abb0,
        64,
        0x8f6d5ee22bda747d,
        body!(|m, pc| welded::linear_method(m, pc, wrap(0x2f_abb0, 0x2e_a830))),
        &[0x2f_abea],
    ),
    site(
        0x2f_abf0,
        62,
        0xf182d3ad17a768d3,
        body!(|m, pc| welded::query_static(m, pc, wrap(0x2f_abf0, 0x2e_a940))),
        &[0x2f_ac2a],
    ),
    site(
        0x2f_ac30,
        59,
        0x7f4c6948ac6c6c90,
        body!(|m, pc| welded::penetrate_method(
            m,
            pc,
            wrap(0x2f_ac30, 0x2e_9210),
            WeldedBody::Second
        )),
        &[0x2f_ac65],
    ),
    site(
        0x2f_ac70,
        119,
        0xa5aa724fb5b260c7,
        body!(|m, pc| welded::penetrations_static(m, pc, query(0x2f_ac70, 0x37_4d88, 0x2e_ad90))),
        &[0x2f_acd8],
    ),
    site(
        0x2f_acf0,
        125,
        0x59206a03944fdfff,
        body!(|m, pc| welded::closest_static(m, pc, query(0x2f_acf0, 0x37_4da8, 0x2e_a940))),
        &[0x2f_ad5e],
    ),
    site(
        0x2f_ad70,
        315,
        0x745c49bb316e8b72,
        body!(|m, pc| cast::welded_static(m, pc, cast_of(0x2f_ad70, 0x37_4e10))),
        &[0x2f_ae96],
    ),
    site(
        0x2f_af50,
        160,
        0x2ce523610cb33c4d,
        body!(release::welder_storage),
        &[0x2f_afa2, 0x2f_afdf],
    ),
    site(
        0x2f_aff0,
        121,
        0x7c17c9ae8a944a32,
        body!(|m, pc| welded::penetrations_method(m, pc, query(0x2f_aff0, 0x37_4d88, 0x2e_ab70))),
        &[0x2f_b058],
    ),
    site(
        0x2f_b070,
        127,
        0x0d098c6e2096d8d2,
        body!(|m, pc| welded::closest_method(m, pc, query(0x2f_b070, 0x37_4da8, 0x2e_a830))),
        &[0x2f_b0de],
    ),
    site(
        0x2f_b0f0,
        94,
        0x00e107b83ab609f2,
        body!(|m, pc| create::welder(m, pc, &welder(0x2f_b0f0, 0x37_4dcb, 0x41_2fb0))),
        &[0x2f_b116, 0x2f_b136],
    ),
    site(
        0x2f_b790,
        326,
        0x89cfa8e4bb0a7e95,
        body!(|m, pc| cast::welded_method(m, pc, cast_of(0x2f_b790, 0x37_4e10))),
        &[0x2f_b8c1],
    ),
    site(
        0x2f_b970,
        94,
        0x4c595b6a817db1fa,
        body!(|m, pc| create::welder(m, pc, &welder(0x2f_b970, 0x37_4dcb, 0x41_2fd0))),
        &[0x2f_b996, 0x2f_b9b6],
    ),
];
