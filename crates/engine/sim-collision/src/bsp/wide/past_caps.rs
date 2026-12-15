//! A wide BSP past every retail cap, for the tests that read its 32-bit
//! ids back: the query tests here, and the readers' tests in the engine
//! (`sim_bridge::sim_hit_readers`, docs/engine/wide-geometry.md).
use super::*;
use crate::bsp::boundary::SURFACE;

/// The wall's square, on `x = 0`.
pub const SQUARE: [[f32; 3]; 4] = [
    [0.0, -4.0, -4.0],
    [0.0, 4.0, -4.0],
    [0.0, 4.0, 4.0],
    [0.0, -4.0, 4.0],
];

fn bits(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

/// Planes, surfaces, leaves, references, edges and vertices: each past
/// its retail cap (32,767 planes and surfaces a flagged `u16` names,
/// 65,535 in a plain one).
pub const PLANES: u32 = 40_000;
pub const SURFACES: u32 = 70_001;
pub const LEAVES: u32 = 70_000;
pub const REFS: u32 = 65_541;
pub const EDGES: u32 = 70_000;
pub const VERTICES: u32 = 70_000;
/// The wall's plane.
pub const WALL: u32 = PLANES - 1;
/// The one reference the wall's leaves name.
pub const REF: u32 = REFS - 1;
/// The two-sided leaves behind and in front of the wall.
pub const BACK: u32 = LEAVES - 2;
pub const FRONT: u32 = LEAVES - 1;
/// The surfaces the 2D node splits the wall into: `y < 0`, `y >= 0`.
pub const LOW: u32 = 65_536;
pub const HIGH: u32 = SURFACES - 1;
/// The first edge and vertex of `LOW`'s ring; `HIGH`'s follow.
pub const FIRST_EDGE: u32 = 65_536;

pub const LIMITS: GeoLimits = GeoLimits {
    surfaces: 0x2_0000,
    planes: 0x1_0000,
    edges: 0x2_0000,
    vertices: 0x2_0000,
    ..GeoLimits::RETAIL
};

/// A wall on `x = 0` between two two-sided leaves, split by a 2D node
/// into two surfaces, with every id the query writes past the retail caps.
pub fn past_caps() -> WideBsp {
    let x0 = [1.0f32.to_bits(), 0, 0, 0];
    let leaf = Leaf {
        flags: 1 | ((REF >> 16) as u8) << 1,
        ref_count: 1,
        first_low: REF as u16,
    };
    let mut leaves = vec![Leaf::default(); LEAVES as usize];
    leaves[BACK as usize] = leaf;
    leaves[FRONT as usize] = leaf;
    let mut refs = vec![Ref::default(); REFS as usize];
    refs[REF as usize] = Ref {
        plane: WALL,
        node: 0,
        flip: 1,
        ..Ref::default()
    };
    let none = Surface {
        ring: NONE,
        ring_len: 0,
        packed_ring: NONE,
        ..Surface::default()
    };
    let mut surfaces = vec![none; SURFACES as usize];
    let mut rings = Vec::new();
    let no_edge = WideEdge {
        vertex: [NONE; 2],
        edge: [NONE; 2],
        surface: [NONE; 2],
    };
    let mut edges = vec![no_edge; EDGES as usize];
    let mut vertices = vec![
        WideVertex {
            point: [0; 3],
            edge: NONE,
        };
        VERTICES as usize
    ];
    for (k, (s, material)) in [(LOW, 5u16), (HIGH, 6)].into_iter().enumerate() {
        let e0 = FIRST_EDGE + 4 * k as u32;
        surfaces[s as usize] = Surface {
            plane: WALL,
            first_edge: e0,
            material,
            flip: 1,
            ring: rings.len() as u32,
            ring_len: 4,
            ..none
        };
        for i in 0..4u32 {
            let next = (i + 1) % 4;
            let [a, b] = [i, next].map(|j| bits(SQUARE[j as usize]));
            rings.push(RingEdge { a, b });
            edges[(e0 + i) as usize] = WideEdge {
                vertex: [e0 + i, e0 + next],
                edge: [e0 + next, NONE],
                surface: [s, NONE],
            };
            vertices[(e0 + i) as usize] = WideVertex { point: a, edge: e0 + i };
        }
    }
    WideBsp {
        nodes: vec![Node {
            plane: x0,
            child: [LEAF | BACK, LEAF | FRONT],
            plane_index: WALL,
            bad: 0,
            reserved: [0; 3],
        }],
        planes: vec![x0; PLANES as usize],
        axis: vec![0; PLANES as usize],
        leaves,
        refs,
        nodes_2d: vec![Node2d {
            a: 1.0f32.to_bits(),
            b: 0,
            d: 0,
            child: [SURFACE | LOW, SURFACE | HIGH],
        }],
        surfaces,
        rings,
        edges,
        vertices,
    }
}
