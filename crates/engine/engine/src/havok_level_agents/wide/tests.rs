//! A synthetic wide level: a floor of two quads at `z = 0`, `x` 0 to 4
//! (key `0xe0000000`) and 4 to 8 (key `0xe0000001`), `y` 0 to 4, keyed
//! type 7 by a MOPP program that splits at `x = 4`. The child-list update
//! runs for a box and for a sphere over it. Each child's create callback
//! sees the polygon the update made; the contact points are the body's
//! against that polygon, as a child agent would find them.

use super::*;
use guest_layout::entry::{self, GuestCall, Regs};
use guest_layout::testing::FakeGuest;
use level_geo::ids::{PlacementId, SurfaceId};
use sim_collision::wide_level::Collidable;
use sim_havok::structure::{POLYGON_RADIUS, POLYGON_VTABLE, field};

const ESP: u32 = 0x0010_0000;
const AGENT: u32 = 0x2000;
const MANAGER: u32 = 0x2100;
const A: u32 = 0x2200;
const SHAPE_A: u32 = 0x2300;
const B: u32 = 0x2500;
const TREE: u32 = 0x2600;
const CONTAINER: u32 = 0x2900;
const INPUT: u32 = 0x2c00;
const FILTER: u32 = 0x2e00;
const PROGRAM: u32 = 0x4000;
const HEAP: u32 = 0x7400;
const MEM: u32 = 0x7000;

const GET_AABB: u32 = 0x9018;
const FILTER_FN: u32 = 0x9000;
const ALLOCATE: u32 = 0x9110;
const FREE: u32 = 0x9114;
const CALLBACK: u32 = 0x9100;
/// A query or getter stub the level's shapes must never reach.
const GUEST_QUERY: u32 = 0x9030;

const MEMORY: u32 = 0x0048_0118;
const LINEAR: u32 = 0x0048_0398;
const CACHE_ON: u32 = 0x0046_1f08;
const TOLERANCE_SCALE: u32 = 0x0045_dbbc;

const QUADS: [[[f32; 3]; 4]; 2] = [
    [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]],
    [[4.0, 0.0, 0.0], [8.0, 0.0, 0.0], [8.0, 4.0, 0.0], [4.0, 4.0, 0.0]],
];

fn floor() -> Arc<StructureGeo> {
    let mut geo = StructureGeo::new();
    for (s, quad) in QUADS.iter().enumerate() {
        let c = Collidable { bsp: 0, placement: PlacementId::NONE, surface: SurfaceId::new(s as u32) };
        let ring: Vec<[u32; 3]> = quad.iter().map(|p| p.map(f32::to_bits)).collect();
        assert_eq!(geo.push(c, &ring, 3), Ok(0xe000_0000 | s as u32));
    }
    Arc::new(geo)
}

/// The program: origin -16, scale 16384 (a root cell is 4 units), one
/// split on x at cell 5 (`x = 4`): key 0 below, key 1 above.
const SEAM: [u8; 14] = [0x10, 5, 5, 5, 0x53, 0xe0, 0, 0, 0, 0x53, 0xe0, 0, 0, 1];

fn program(g: &mut FakeGuest, code: &[u8]) {
    for a in 0..3 {
        g.put_f32(PROGRAM + 4 * a, -16.0);
    }
    g.put_f32(PROGRAM + 0xc, 16384.0);
    g.put_u32(PROGRAM + 0x20, 0x30 + code.len() as u32).put_u32(PROGRAM + 0x24, 1);
    for (i, &b) in code.iter().enumerate() {
        g.put_u8(PROGRAM + 0x30 + i as u32, b);
    }
}

fn identity(g: &mut FakeGuest, at: u32) {
    for c in 0..4u32 {
        for r in 0..4u32 {
            g.put_f32(at + 16 * c + 4 * r, if c == r { 1.0 } else { 0.0 });
        }
    }
}

/// A body whose shape's AABB is `min..max`, over the level shape `B`
/// (its box query and child getter the level's), with no children yet.
fn world(code: &[u8]) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(ESP - 0x1_0000, 0x1_0010);
    g.put_u32(AGENT + 8, MANAGER).put_u32(AGENT + 0xc, 0).put_u32(AGENT + 0x10, 0).put_u32(AGENT + 0x14, 0);
    g.map(AGENT + 0x20, 0x20);
    g.put_u32(A, SHAPE_A).put_u32(A + 8, 0x2400);
    identity(&mut g, 0x2420);
    g.put_u32(SHAPE_A, 0x2b00).put_u32(0x2b00 + 0x18, GET_AABB);
    g.put_u32(B, TREE).put_u32(B + 8, 0x2700);
    identity(&mut g, 0x2720);
    g.put_u32(TREE, 0x2800).put_u32(0x2800 + 0x30, BOX_QUERY).put_u32(0x2800 + 0x34, GUEST_QUERY);
    g.put_u32(TREE + 0xc, CONTAINER).put_u32(TREE + 0x10, PROGRAM);
    g.put_u32(CONTAINER, 0x2a00).put_u32(0x2a00 + 0x34, LEVEL_CHILD).put_u32(0x2a00 + 0x30, GUEST_QUERY);
    g.put_u32(INPUT, 0x2d00).put_u32(INPUT + 4, FILTER).put_f32(INPUT + 8, 0.0);
    g.put_u32(FILTER, 0x2f00).put_u32(0x2f00, FILTER_FN);
    g.put_u32(MEMORY, MEM).put_u32(MEM, 0x7100).put_u32(MEM + 8, 0x7800).put_u32(MEM + 0xc, 0x400).put_u32(MEM + 0x14, 0);
    g.put_u32(0x7100 + 0x10, ALLOCATE).put_u32(0x7100 + 0x14, FREE);
    g.map(HEAP, 0x1_0000);
    g.put_u8(LINEAR, 1).put_u8(CACHE_ON, 0).put_f32(TOLERANCE_SCALE, 0.5);
    g.put_f32(POLYGON_RADIUS, 0.05);
    program(&mut g, code);
    for (i, v) in [0xdead_beef, A, B, INPUT, CALLBACK].into_iter().enumerate() {
        g.put_u32(ESP + 4 * i as u32, v);
    }
    g
}

/// A polygon as the create callback sees it: its key, material word and
/// ring.
#[derive(Debug, PartialEq)]
struct Seen {
    key: u32,
    vtable: u32,
    material: u32,
    ring: Vec<[f32; 3]>,
}

/// The update for a body whose AABB is `min..max`: the polygons its
/// children were made with, and every guest call it made.
fn update(min: [f32; 3], max: [f32; 3]) -> (Vec<Seen>, Vec<GuestCall>, FakeGuest) {
    update_on(floor(), &SEAM, min, max)
}

/// [`update`] over the level `geo` keyed by the program `code`.
fn update_on(geo: Arc<StructureGeo>, code: &[u8], min: [f32; 3], max: [f32; 3]) -> (Vec<Seen>, Vec<GuestCall>, FakeGuest) {
    TEST_LEVEL.with(|l| *l.borrow_mut() = Some(geo));
    let mut seen = Vec::new();
    let mut heap = HEAP;
    let callee = |c: &GuestCall, m: &mut dyn GuestMemory| {
        let eax = match c.target {
            GET_AABB => {
                for (k, v) in min.into_iter().chain([0.0]).chain(max).chain([0.0]).enumerate() {
                    m.set_f32(c.args[2] + 4 * k as u32, v).unwrap();
                }
                0
            }
            FILTER_FN => {
                m.set_u8(c.args[0], 1).unwrap();
                c.args[0]
            }
            CALLBACK => {
                let shape = m.u32(c.args[1]).unwrap();
                let count = m.u32(shape + field::COUNT).unwrap();
                let ring = (0..count)
                    .map(|i| std::array::from_fn(|k| m.f32(shape + field::VERTICES + 16 * i + 4 * k as u32).unwrap()))
                    .collect();
                seen.push(Seen {
                    key: m.u32(shape + field::SURFACE).unwrap(),
                    vtable: m.u32(shape).unwrap(),
                    material: m.u32(shape + field::MATERIAL).unwrap(),
                    ring,
                });
                0x6000 + seen.len() as u32
            }
            ALLOCATE => {
                let block = heap;
                heap += (c.args[0] + 15) & !15;
                block
            }
            _ => 0,
        };
        Regs { eax, ..Default::default() }
    };
    let regs = Regs { ecx: AGENT, esp: ESP, ..Default::default() };
    let run = entry::testing::run(&children::entry, world(code), regs, callee);
    TEST_LEVEL.with(|l| *l.borrow_mut() = None);
    assert!(run.result.is_ok(), "{:?}", run.result.err());
    (seen, run.calls, run.guest)
}

/// The contact points of a box's bottom face (`z = min z`, its corners)
/// against a floor polygon at `z = 0`: the corners inside the polygon
/// below the plane, with their depth.
fn box_contacts(ring: &[[f32; 3]], min: [f32; 3], max: [f32; 3]) -> Vec<([f32; 3], f32)> {
    let inside = |x: f32, y: f32| {
        let (lo_x, hi_x) = ring.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        let (lo_y, hi_y) = ring.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
        (lo_x..=hi_x).contains(&x) && (lo_y..=hi_y).contains(&y)
    };
    let mut out = Vec::new();
    for x in [min[0], max[0]] {
        for y in [min[1], max[1]] {
            if min[2] < 0.0 && inside(x, y) {
                out.push(([x, y, 0.0], -min[2]));
            }
        }
    }
    out
}

/// The normal of a ring wound counter-clockwise, from its first three
/// points.
fn normal(ring: &[[f32; 3]]) -> [f32; 3] {
    let (a, b, c) = (ring[0], ring[1], ring[2]);
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
}

#[test]
fn a_box_over_both_quads_gets_both_polygons_and_four_contact_points() {
    let (min, max) = ([1.0, 1.0, -0.1], [6.0, 3.0, 1.9]);
    let (seen, calls, g) = update(min, max);
    for c in &calls {
        assert!(![BOX_QUERY, LEVEL_CHILD, GUEST_QUERY].contains(&c.target), "a guest call to {:#x}", c.target);
    }
    assert_eq!(seen.len(), 2);
    for (s, quad) in seen.iter().zip(QUADS) {
        assert_eq!((s.vtable, s.material), (POLYGON_VTABLE, 1 << 24 | 3));
        assert_eq!(s.ring, quad);
    }
    assert_eq!((seen[0].key, seen[1].key), (0xe000_0000, 0xe000_0001));
    // The children, one per key, in the query's order.
    let data = g.u32(AGENT + 0xc).unwrap();
    assert_eq!(g.u32(AGENT + 0x10).unwrap(), 2);
    assert_eq!([g.u32(data).unwrap(), g.u32(data + 8).unwrap()], [0xe000_0000, 0x6001]);
    assert_eq!([g.u32(data + 12).unwrap(), g.u32(data + 20).unwrap()], [0xe000_0001, 0x6002]);
    let points: Vec<_> = seen.iter().flat_map(|s| box_contacts(&s.ring, min, max)).collect();
    let depth = 0.1f32;
    assert_eq!(
        points,
        [([1.0, 1.0, 0.0], depth), ([1.0, 3.0, 0.0], depth), ([6.0, 1.0, 0.0], depth), ([6.0, 3.0, 0.0], depth)]
    );
}

#[test]
fn a_sphere_over_one_quad_gets_its_polygon_and_one_contact_point() {
    let (centre, radius) = ([6.0f32, 2.0, 0.4], 0.5f32);
    let min = centre.map(|c| c - radius);
    let max = centre.map(|c| c + radius);
    let (seen, calls, _) = update(min, max);
    for c in &calls {
        assert!(![BOX_QUERY, LEVEL_CHILD, GUEST_QUERY].contains(&c.target), "a guest call to {:#x}", c.target);
    }
    // The split leaves the quad below x = 4 out.
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].key, 0xe000_0001);
    assert_eq!(seen[0].ring, QUADS[1]);
    // The sphere against the polygon's plane: the point under the centre,
    // its depth the radius less the height.
    assert_eq!(normal(&seen[0].ring), [0.0, 0.0, 16.0], "facing up");
    let height = centre[2] - seen[0].ring[0][2];
    assert!(height < radius);
    let point = [centre[0], centre[1], seen[0].ring[0][2]];
    assert_eq!((point, radius - height), ([6.0, 2.0, 0.0], 0.5 - 0.4));
}

/// The pass keeps a type 7 key naming a polygon. (A key naming none is a
/// gap, which these tests run as a panic.)
#[test]
fn the_pass_keeps_the_floor_keys() {
    let geo = floor();
    assert!(keeps(&geo, 0xe000_0000, &wide_level::Whole));
    assert!(keeps(&geo, 0xe000_0001, &wide_level::Whole));
}

/// With no wide level the query and the getter are the guest calls.
#[test]
fn on_a_retail_map_the_level_shape_is_called() {
    let mut g = world(&SEAM);
    g.put_u32(0x2800 + 0x30, GUEST_QUERY);
    let regs = Regs { ecx: AGENT, esp: ESP, ..Default::default() };
    let run = entry::testing::run(&children::entry, g, regs, |c: &GuestCall, m: &mut dyn GuestMemory| {
        if c.target == GET_AABB {
            for k in 0..8 {
                m.set_f32(c.args[2] + 4 * k, 0.0).unwrap();
            }
        }
        Regs::default()
    });
    assert!(run.result.is_ok());
    assert!(run.calls.iter().any(|c| c.target == GUEST_QUERY && c.ecx == Some(TREE)));
}

/// A level of `n` collidables, each a small quad, and a program that
/// reaches every one for any box: a chain of splits whose low side is a
/// terminal and whose high side is the next split.
fn many(n: u32) -> (Arc<StructureGeo>, Vec<u8>) {
    let mut geo = StructureGeo::new();
    let mut code = Vec::new();
    for i in 0..n {
        let (x, y) = ((i % 16) as f32 * 0.5, (i / 16) as f32 * 0.5);
        let quad = [[x, y, 0.0], [x + 0.5, y, 0.0], [x + 0.5, y + 0.5, 0.0], [x, y + 0.5, 0.0]];
        let ring: Vec<[u32; 3]> = quad.iter().map(|p| p.map(f32::to_bits)).collect();
        let c = Collidable { bsp: 0, placement: PlacementId::NONE, surface: SurfaceId::new(i) };
        let key = geo.push(c, &ring, 3).unwrap();
        if i + 1 < n {
            code.extend_from_slice(&[0x10, 255, 0, 5]);
        }
        code.push(0x53);
        code.extend_from_slice(&key.to_be_bytes());
    }
    (Arc::new(geo), code)
}

/// Past the query's 128 inline keys the array grows as entry F grows it:
/// `0x2d91d0` to twice the count (the memory system's allocate of 1024
/// bytes, nothing freed, the inline storage not being owned), the rest
/// appended, and the grown storage freed once the update is done.
#[test]
fn the_wide_box_query_grows_its_array_past_128_keys() {
    const N: u32 = 200;
    let (geo, code) = many(N);
    let (seen, calls, g) = update_on(geo, &code, [1.0, 1.0, -0.1], [6.0, 3.0, 1.9]);
    for c in &calls {
        assert!(![BOX_QUERY, LEVEL_CHILD, GUEST_QUERY].contains(&c.target), "a guest call to {:#x}", c.target);
    }
    assert_eq!((calls[0].target, calls[1].target), (GET_AABB, ALLOCATE));
    assert_eq!(calls[1].args, [256 * 4, 0x12], "the query array doubled from 128");
    assert_ne!(calls[2].target, FREE, "the inline storage is not owned: nothing freed");
    let grown = HEAP;
    let last = calls.last().unwrap();
    assert_eq!((last.target, last.args.clone()), (FREE, vec![grown, 256 * 4, 0x12]), "the grown storage freed at the end");
    assert_eq!(seen.len() as u32, N);
    assert!(seen.iter().enumerate().all(|(i, s)| s.key == 0xe000_0000 | i as u32), "one child per key, in the walk's order");
    // The grown array holds every key in the walk's order.
    for i in 0..N {
        assert_eq!(g.u32(grown + 4 * i).unwrap(), 0xe000_0000 | i);
    }
    assert_eq!(g.u32(AGENT + 0x10).unwrap(), N);
}
