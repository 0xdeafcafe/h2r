use super::*;
use guest_layout::entry::{self, GuestCall, Regs};
use guest_layout::testing::FakeGuest;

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
const CHILDREN: u32 = 0x3000;
const MEM: u32 = 0x7000;
const CALLBACK: u32 = 0x9100;

const GET_AABB: u32 = 0x9018;
const QUERY: u32 = 0x9030;
const CHILD_SHAPE: u32 = 0x9034;
const FILTER_FN: u32 = 0x9000;
const DESTROY: u32 = 0x9014;
const ALLOCATE: u32 = 0x9110;
const FREE: u32 = 0x9114;
const LIFO_FREE: u32 = 0x9128;

fn identity(g: &mut FakeGuest, at: u32) {
    for c in 0..4u32 {
        for r in 0..4u32 {
            let v = if c == r { 1.0 } else { 0.0 };
            g.put_f32(at + 16 * c + 4 * r, v);
        }
    }
}

/// An agent with two children (keys 5 and 9) over a tree whose query
/// answers `keys`; the filter refuses key 12.
fn world(linear: bool, keys: &'static [u32]) -> (FakeGuest, impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs) {
    let mut g = FakeGuest::new();
    g.map(ESP - 0x1_0000, 0x1_0010);
    g.put_u32(AGENT + 8, MANAGER).put_u32(AGENT + 0xc, CHILDREN).put_u32(AGENT + 0x10, 2).put_u32(AGENT + 0x14, 2);
    g.map(AGENT + 0x20, 0x20);
    g.put_u32(CHILDREN, 5).put_u32(CHILDREN + 8, 0x5005).put_u32(CHILDREN + 12, 9).put_u32(CHILDREN + 20, 0x5009);
    g.put_u32(0x5005, 0x5100).put_u32(0x5009, 0x5100).put_u32(0x5100 + 0x14, DESTROY);
    g.put_u32(A, SHAPE_A).put_u32(A + 8, 0x2400);
    identity(&mut g, 0x2420);
    g.put_u32(SHAPE_A, 0x2b00).put_u32(0x2b00 + 0x18, GET_AABB);
    g.put_u32(B, TREE).put_u32(B + 8, 0x2700);
    identity(&mut g, 0x2720);
    g.put_u32(TREE, 0x2800).put_u32(0x2800 + 0x30, QUERY).put_u32(TREE + 0xc, CONTAINER);
    g.put_u32(CONTAINER, 0x2a00).put_u32(0x2a00 + 0x34, CHILD_SHAPE);
    g.put_u32(INPUT, 0x2d00).put_u32(INPUT + 4, FILTER).put_f32(INPUT + 8, 0.5);
    g.put_u32(FILTER, 0x2f00).put_u32(0x2f00, FILTER_FN);
    g.put_u32(MEMORY, MEM).put_u32(MEM, 0x7100).put_u32(MEM + 8, 0x7800).put_u32(MEM + 0xc, 0x400).put_u32(MEM + 0x14, 0);
    g.put_u32(0x7100 + 0x10, ALLOCATE).put_u32(0x7100 + 0x14, FREE).put_u32(0x7100 + 0x28, LIFO_FREE);
    g.map(0x7400, 0x800);
    g.put_u8(LINEAR, linear as u8).put_u8(CACHE_ON, 0).put_f32(TOLERANCE_SCALE, 0.5);
    let callee = move |c: &GuestCall, m: &mut dyn GuestMemory| {
        let eax = match c.target {
            GET_AABB => {
                for i in 0..8 {
                    m.set_f32(c.args[2] + 4 * i, i as f32).unwrap();
                }
                0
            }
            QUERY => {
                let q = c.args[1];
                let data = m.u32(q).unwrap();
                for (i, &k) in keys.iter().enumerate() {
                    m.set_u32(data + 4 * i as u32, k).unwrap();
                }
                m.set_u32(q + 4, keys.len() as u32).unwrap();
                0
            }
            CHILD_SHAPE => 0x8000 + c.args[0],
            FILTER_FN => {
                m.set_u8(c.args[0], (c.args[5] != 12) as u8).unwrap();
                c.args[0]
            }
            CALLBACK => 0x6000 + m.u32(c.args[1] + 4).unwrap(),
            ALLOCATE => 0x7400,
            _ => 0,
        };
        Regs { eax, ..Default::default() }
    };
    (g, callee)
}

fn regs() -> Regs {
    Regs { ecx: AGENT, esp: ESP, ..Default::default() }
}

fn stack(g: &mut FakeGuest) {
    for (i, v) in [0xdead_beef, A, B, INPUT, CALLBACK].into_iter().enumerate() {
        g.put_u32(ESP + 4 * i as u32, v);
    }
}

fn targets(calls: &[GuestCall]) -> Vec<(u32, Option<u32>)> {
    calls.iter().map(|c| (c.target, c.ecx)).collect()
}

/// The merge: key 3 made, child 5 destroyed, child 9 kept, key 12 refused
/// (the empty agent); the array regrown to three and the LIFO array given
/// back.
#[test]
fn the_merge_makes_keeps_and_destroys_in_key_order() {
    let (mut g, callee) = world(false, &[9, 3, 12]);
    stack(&mut g);
    let run = entry::testing::run(&entry, g, regs(), callee);
    assert_eq!(run.result.map(|r| (r.eax, r.pop)), Ok((NOT_OWNED | INLINE, 0x10)));
    assert_eq!(
        targets(&run.calls),
        [
            (GET_AABB, Some(SHAPE_A)),
            (QUERY, Some(TREE)),
            (CHILD_SHAPE, Some(CONTAINER)),
            (FILTER_FN, Some(FILTER)),
            (CALLBACK, None),
            (DESTROY, Some(0x5005)),
            (CHILD_SHAPE, Some(CONTAINER)),
            (FILTER_FN, Some(FILTER)),
            (FREE, Some(MEM)),
            (ALLOCATE, Some(MEM)),
            (LIFO_FREE, Some(MEM)),
        ]
    );
    // The create callback's arguments: A, the collidable, input, manager.
    let create = &run.calls[4];
    assert_eq!((create.args[0], create.args[2], create.args[3]), (A, INPUT, MANAGER));
    assert_eq!(run.calls[8].args, [CHILDREN, 24, CLASS_ARRAY]);
    assert_eq!(run.calls[9].args, [36, CLASS_ARRAY]);
    assert_eq!(run.calls[10].args, [0x7800, 48]);
    let g = &run.guest;
    let word = |at: u32| g.u32(at).unwrap();
    assert_eq!((word(AGENT + 0xc), word(AGENT + 0x10), word(AGENT + 0x14)), (0x7400, 3, 3));
    assert_eq!([word(0x7400), word(0x7408), word(0x740c), word(0x7414), word(0x7418), word(0x7420)], [3, 0x6003, 9, 0x5009, 12, EMPTY_AGENT]);
    // The AABB is cached.
    assert_eq!(g.f32(AGENT + 0x20).unwrap(), 0.0);
    assert_eq!(g.f32(AGENT + 0x3c).unwrap(), 7.0);
}

/// The linear walk: child 5 destroyed and removed in place, key 3
/// inserted after child 9.
#[test]
fn the_linear_walk_removes_in_place_and_inserts_at_the_key_index() {
    let (mut g, callee) = world(true, &[9, 3]);
    stack(&mut g);
    let run = entry::testing::run(&entry, g, regs(), callee);
    assert_eq!(run.result.map(|r| (r.eax, r.pop)), Ok((NOT_OWNED | INLINE, 0x10)));
    assert_eq!(
        targets(&run.calls),
        [
            (GET_AABB, Some(SHAPE_A)),
            (QUERY, Some(TREE)),
            (DESTROY, Some(0x5005)),
            (CHILD_SHAPE, Some(CONTAINER)),
            (FILTER_FN, Some(FILTER)),
            (CALLBACK, None),
        ]
    );
    let g = &run.guest;
    let word = |at: u32| g.u32(at).unwrap();
    assert_eq!(word(AGENT + 0x10), 2);
    assert_eq!([word(CHILDREN), word(CHILDREN + 8), word(CHILDREN + 12), word(CHILDREN + 20)], [9, 0x5009, 3, 0x6003]);
}

/// With the cache on and the new AABB inside the cached one by the
/// tolerance, nothing past the AABB happens.
#[test]
fn a_cached_aabb_within_the_tolerance_returns_at_once() {
    let (mut g, callee) = world(false, &[9]);
    stack(&mut g);
    g.put_u8(CACHE_ON, 1);
    for k in 0..4 {
        g.put_u32(ABS_MASK + 4 * k, 0x7fff_ffff);
    }
    for i in 0..8 {
        g.put_f32(AGENT + 0x20 + 4 * i, i as f32 + 0.2);
    }
    let run = entry::testing::run(&entry, g, regs(), callee);
    assert_eq!(run.result.map(|r| (r.eax, r.pop)), Ok((1, 0x10)));
    assert_eq!(targets(&run.calls), [(GET_AABB, Some(SHAPE_A))]);
}

#[test]
fn the_tolerance_widens_as_the_x87_does() {
    let (t, w, (and, or)) = widen(0.5f32.to_bits(), 0.5f32.to_bits());
    assert_eq!((t, w), (0.25f32.to_bits(), 0.75f32.to_bits()));
    // Exact: no flag, C1 clear and replaced.
    assert_eq!((and, or), (!0x0200, 0));
}

#[test]
fn within_is_every_lane_not_above_the_tolerance_and_nan_is_within() {
    let mask = [0x7fff_ffff; 4];
    let v = |x: [f32; 4]| x.map(f32::to_bits);
    let t = 0.5f32.to_bits();
    let mut mxcsr = 0x1f80;
    assert!(within(&mut mxcsr, v([1.0, 2.0, 3.0, 99.0]), v([1.5, 1.5, 3.0, 0.0]), mask, t));
    assert_eq!(mxcsr, 0x1f80, "exact differences raise nothing");
    assert!(!within(&mut mxcsr, v([1.0, 2.0, 3.0, 0.0]), v([1.0, 2.0, 3.6, 0.0]), mask, t));
    assert!(within(&mut mxcsr, v([f32::NAN, 2.0, 3.0, 0.0]), v([1.0, 2.0, 3.0, 0.0]), mask, t));
    assert_eq!(mxcsr & 1, 1, "cmpltps on a NaN raises IE");
}

#[test]
fn the_sort_orders_unsigned_keys() {
    let mut s = 0x1234_5678u32;
    for n in [2u32, 3, 7, 40, 129] {
        let mut g = FakeGuest::new();
        let mut want = Vec::new();
        for i in 0..n {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let k = if i % 5 == 0 { 7 } else { s };
            g.put_u32(0x1000 + 4 * i, k);
            want.push(k);
        }
        want.sort_unstable();
        sort(&mut g, 0x1000, 0, n as i32 - 1).unwrap();
        let got: Vec<u32> = (0..n).map(|i| g.u32(0x1000 + 4 * i).unwrap()).collect();
        assert_eq!(got, want, "{n}");
    }
}
