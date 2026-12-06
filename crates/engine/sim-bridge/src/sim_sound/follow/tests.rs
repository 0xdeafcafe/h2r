use super::*;
use guest_layout::testing::FakeGuest;

const ARRAY: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_1000;
const BODY: u32 = 0x0060_2000;
const PARENT_BODY: u32 = 0x0060_3000;
const NODE_AT: u32 = 0x200;
const CHILD: u32 = 0x0007_0001;
const TOP: u32 = 0x0007_0002;
const TAG: TagIndex = TagIndex(0xe100_0001);

/// Object 1 (salt 7) a child of object 2, each with a body; the child's
/// node 0 matrix at `BODY + 0x200` an identity at `at`.
fn guest(at: [f32; 3]) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(ONE & !0xfff, 0x1000).map(OBJECTS.base & !0xfff, 0x1000).map(ARRAY, 0x4000);
    g.put_u32(OBJECTS.base, ARRAY).put_u32(ARRAY + 0x38, 4).put_u32(ARRAY + 0x24, 12).put_u32(ARRAY + 0x44, HEADERS);
    for (index, body) in [(1, BODY), (2, PARENT_BODY)] {
        let h = HEADERS + 12 * index;
        g.put_u16(h, 7).put_u8(h + 3, 6).put_u32(h + 8, body);
        g.put_u32(body + 0x14, NONE).put_u16(body + 0x116, NODE_AT as u16);
        g.put_u32(body + 0x28, 0x55).put_u32(body + 0x2c, 0x0001_0003);
    }
    g.put_u32(BODY + 0x14, TOP);
    g.put_f32(ONE, 1.0).put_f32(MINUS_ONE, -1.0).put_f32(PACK_Z, 1023.5).put_f32(PACK_XY, 1023.5);
    let m = BODY + NODE_AT;
    for (i, v) in [1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, at[0], at[1], at[2]].into_iter().enumerate() {
        g.put_f32(m + 4 * i as u32, v);
    }
    g
}

fn job() -> Job {
    let bits = |v: [f32; 3]| v.map(f32::to_bits);
    Job {
        tag: TAG,
        object: Some(CHILD),
        attach: Some(Attach { node: 0, position: bits([1.0, 2.0, 3.0]), forward: bits([0.0, 0.0, 1.0]) }),
        source: SourceParams::default(),
    }
}

fn moved(g: &FakeGuest) -> SourceParams {
    let mut src = SourceParams::default();
    first(g, &job(), CHILD, &mut src).unwrap().expect("alive");
    src
}

#[test]
fn a_source_on_a_moving_object_follows_its_node_each_tick() {
    let mut g = guest([10.0, 20.0, 30.0]);
    let at = |s: SourceParams| [3, 4, 5].map(|w| f32::from_bits(s.0[w]));
    assert_eq!(at(moved(&g)), [11.0, 22.0, 33.0]);
    let m = BODY + NODE_AT;
    for (i, v) in [-5.0f32, 0.5, 8.0].into_iter().enumerate() {
        g.put_f32(m + 0x28 + 4 * i as u32, v);
    }
    assert_eq!(at(moved(&g)), [-4.0, 2.5, 11.0], "the next tick's node");
}

#[test]
fn the_forward_is_turned_by_the_node_and_packed() {
    let g = guest([0.0; 3]);
    // +z: x and y at the middle of their 11 bits, z at the top.
    let want = pack([0.0, 0.0, 1.0], -1.0, 1.0, 1023.5, 1023.5);
    assert_eq!(moved(&g).0[6], want);
    assert_eq!(want, (2047 << 22) | (1024 << 11) | 1024);
    // An axis past the clamp packs as the clamp.
    assert_eq!(pack([-2.0, 7.0, 0.0], -1.0, 1.0, 1023.5, 1023.5), pack([-1.0, 1.0, 0.0], -1.0, 1.0, 1023.5, 1023.5));
    // A NaN is the indefinite integer.
    assert_eq!(fistp(f32::NAN), i32::MIN);
}

#[test]
fn the_node_scale_applies_only_when_it_is_not_one() {
    let mut node = [0f32; 13];
    node[1] = 1.0;
    node[5] = 1.0;
    node[9] = 1.0;
    node[0] = 1.0;
    assert_eq!(transform([1.0, 2.0, 3.0], &node, 1.0), [1.0, 2.0, 3.0]);
    node[0] = 2.0;
    assert_eq!(transform([1.0, 2.0, 3.0], &node, 1.0), [2.0, 4.0, 6.0]);
}

#[test]
fn a_gone_hidden_or_unlocated_object_ends_the_sound() {
    // The sound ends, and nothing is written to its source.
    let ends = |g: &FakeGuest, object: u32| {
        let mut src = SourceParams::default();
        let found = first(g, &job(), object, &mut src).unwrap();
        assert!(found.is_none() || src != SourceParams::default(), "alive writes the source");
        assert!(found.is_some() || src == SourceParams::default(), "nothing is written when the sound ends");
        found.is_none()
    };
    let mut g = guest([0.0; 3]);
    assert!(!ends(&g, CHILD));
    assert!(ends(&g, 0x0008_0001), "a stale salt");
    g.put_u8(HEADERS + 12 * 2 + 2, 0x10);
    assert!(ends(&g, CHILD), "its parent is hidden");
    g.put_u8(HEADERS + 12 * 2 + 2, 0);
    g.put_u8(PARENT_BODY + 4, 1);
    assert!(ends(&g, CHILD), "data +4 bit 0");
    g.put_u8(PARENT_BODY + 4, 0);
    // The root's location holds no cluster.
    g.put_u32(PARENT_BODY + 0x2c, 0x0001_ffff);
    assert!(ends(&g, CHILD), "no BSP location");
}

#[test]
fn the_location_is_the_roots() {
    let g = guest([0.0; 3]);
    let mut src = SourceParams::default();
    let found = first(&g, &job(), CHILD, &mut src).unwrap().unwrap();
    assert_eq!(found.location, [0x55, 0x0001_0003]);
    assert_eq!(found.kind, 6);
}

#[test]
fn the_chain_test_finds_an_object_or_its_ancestor() {
    let g = guest([0.0; 3]);
    assert!(in_chain(&g, CHILD, TOP).unwrap());
    assert!(in_chain(&g, CHILD, CHILD).unwrap());
    assert!(!in_chain(&g, TOP, CHILD).unwrap());
    assert!(!in_chain(&g, CHILD, NONE).unwrap());
    assert_eq!(root(&g, CHILD), Ok(TOP));
}

#[test]
fn a_marker_of_ff_is_node_0() {
    let g = guest([4.0, 0.0, 0.0]);
    let mut with_ff = job();
    with_ff.attach.as_mut().unwrap().node = 0xff;
    let (mut a, mut b) = (SourceParams::default(), SourceParams::default());
    first(&g, &job(), CHILD, &mut a).unwrap();
    first(&g, &with_ff, CHILD, &mut b).unwrap();
    assert_eq!(a, b);
}
