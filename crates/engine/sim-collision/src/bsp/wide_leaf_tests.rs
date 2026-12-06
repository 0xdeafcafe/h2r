//! A leaf whose first 2D reference is past 65,535: its bits 16 to 22 sit in
//! the flags byte's bits 1 to 7 (docs/formats/tags/collision.md, "BSP element").
use super::*;
use crate::bsp::NONE;
use crate::synth::{Builder, CONSTS, Image, leaf, surface};
use crate::{Outcome, Segment};

const BSP_ADDR: u32 = 0x1000;
/// Past the `u16`: bit 16 set, so the flags byte carries a high bit.
const FIRST: u32 = 70_000;

/// A wall on `x = 0` between two two-sided leaves whose one reference is
/// [`FIRST`]; every reference before it lies on another plane.
fn fixture(first: u32) -> (Image, Bsp) {
    let mut b = Builder::default();
    b.planes.push([1.0, 0.0, 0.0, 0.0]);
    b.planes.push([0.0, 1.0, 0.0, 0.0]);
    b.nodes.push((0, leaf(0), leaf(1)));
    b.leaves.extend([(1, 1, first), (1, 1, first)]);
    b.refs.extend(std::iter::repeat_n((1, surface(0)), FIRST as usize));
    b.refs.push((0x8000, surface(0)));
    let square = [[0.0, -4.0, -4.0], [0.0, 4.0, -4.0], [0.0, 4.0, 4.0], [0.0, -4.0, 4.0]];
    let edge = b.ring(0, &square, false);
    b.surfaces.push((0x8000, edge, 0, 0, 7));
    let mut image = Image::new(BSP_ADDR, b.size() as usize);
    b.write(BSP_ADDR, |addr, bytes| image.put(addr, bytes));
    let header = Bsp::read_header(&image, BSP_ADDR).unwrap();
    let bsp = Bsp::decode_with_ring_limit(&image, BSP_ADDR, header, &CONSTS, 4096).unwrap();
    (image, bsp)
}

fn trace(image: &Image, bsp: &Bsp) -> Outcome {
    let q = Segment {
        flags: 0,
        breakable_count: 0,
        mask: 0,
        start: [-2.0f32, 0.0, 0.0].map(f32::to_bits),
        delta: [4.0f32, 0.0, 0.0].map(f32::to_bits),
        fraction: 1.0f32.to_bits(),
        listed: 0,
        prev_leaf: NONE,
        prev_kind: 0,
        plane: NONE,
    };
    bsp.vector_test(image, &q, 0, 0, q.fraction).unwrap()
}

#[test]
fn a_leaf_reads_its_first_reference_past_16_bits() {
    let (image, bsp) = fixture(FIRST);
    let l = bsp.leaves[0];
    // 70,000 is 0x1_1170: bit 16 is the flags byte's bit 1.
    assert_eq!((l.flags, l.first_low), (1 | 1 << 1, 0x1170));
    assert_eq!((l.flag(), l.first()), (1, FIRST));
    let hit = trace(&image, &bsp).hit.expect("the wall is hit through reference 70,000");
    assert_eq!((hit.surface, hit.material), (0, 7));
}

#[test]
fn the_low_16_bits_alone_miss_the_wall() {
    // The same run read as a `u16` (70,000 & 0xffff) starts among the other
    // plane's references and finds no surface on the wall.
    let (image, bsp) = fixture(FIRST & 0xffff);
    assert!(trace(&image, &bsp).hit.is_none());
}

#[test]
fn a_retail_leaf_s_flags_byte_is_its_flag() {
    let (_, bsp) = fixture(5);
    let l = bsp.leaves[0];
    assert_eq!((l.flags, l.flag(), l.first()), (1, 1, 5));
}
