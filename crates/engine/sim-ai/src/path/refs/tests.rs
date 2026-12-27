//! Unit tests of the path references (lane 11): each runs a port on a store it builds and a host that holds guest
//! memory as bytes and answers the callouts the port makes, and reads the store, the memory and the calls out.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

/// What a callout to the frame functions adds to every component of the vector it carries.
const CARRY: f32 = 100.0;
const ELEMENT: u32 = 0x0100_0000;
const BSP: u32 = 0x0100_1000;
const STATE: u32 = 0x0200_0000;
const DIALOGUE_AT: u32 = 0x0300_0000;

#[derive(Default)]
struct Mock {
    mem: BTreeMap<u32, u8>,
    calls: Vec<(u32, Args)>,
    /// What `1efb40` answers.
    framed: bool,
    /// What `2960e0` lists.
    listed: Vec<u32>,
}

impl Host for Mock {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        let ret = match addr {
            0x1efb40 => Ret::al(self.framed),
            0x2960e0 => {
                let block = args.mem[0].as_mut().expect("a block");
                for (i, w) in block.words.iter_mut().enumerate() {
                    *w = self.listed.get(i).copied().unwrap_or(u32::MAX);
                }
                Ret::eax(self.listed.len() as u32)
            }
            0x142570 | 0x142640 | 0x142700 | 0x1427f0 => {
                let out = if addr == 0x142570 { 1 } else { 2 };
                let input = args.mem[0].as_ref().expect("the vector").to_floats::<3>();
                let words = input.map(|c| (c + CARRY).to_bits());
                args.mem[out].as_mut().expect("the out block").words.copy_from_slice(&words);
                Ret::none()
            }
            _ => Ret::none(),
        };
        Box::pin(async move { ret })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.mem.get(&(addr + i as u32)).copied().unwrap_or(0);
        }
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(addr + i as u32, *b);
        }
    }
}

struct World {
    ai: Ai,
    objects: Objects,
    rng: Rng,
    tags: AiTags,
    mock: Mock,
}

impl World {
    fn new() -> Self {
        let mut w = World { ai: Ai::new(), objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), mock: Mock::default() };
        for entry in 0..PathRefs::COUNT as i32 {
            w.ai.path_refs.set_object(entry, NONE);
        }
        for entry in 0..2 {
            w.ai.dialogue.set_head(entry, NONE);
        }
        w.u32(DIALOGUE, DIALOGUE_AT);
        w
    }

    fn u32(&mut self, at: u32, v: u32) {
        self.mock.write_mem(at, &v.to_le_bytes());
    }

    fn u16(&mut self, at: u32, v: u16) {
        self.mock.write_mem(at, &v.to_le_bytes());
    }

    fn u8(&mut self, at: u32, v: u8) {
        self.mock.write_mem(at, &[v]);
    }

    fn mem16(&self, at: u32) -> u16 {
        let byte = |a: u32| self.mock.mem.get(&a).copied().unwrap_or(0);
        u16::from_le_bytes([byte(at), byte(at + 1)])
    }

    fn object(&mut self, kind: u8) -> Handle {
        let mut body = vec![0u8; 0x400];
        body[0xaa] = kind;
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room")
    }

    fn body_i16(&mut self, object: Handle, at: usize, v: i16) {
        let o = self.objects.get_mut(object).expect("live");
        o.body[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn body_u32(&mut self, object: Handle, at: usize, v: u32) {
        let o = self.objects.get_mut(object).expect("live");
        o.body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn body_word(&self, object: Handle, at: usize) -> u32 {
        let o = self.objects.get(object).expect("live");
        u32::from_le_bytes(o.body[at..at + 4].try_into().expect("four bytes"))
    }

    /// A kind 7 object of area 0 with two frames at body `+0x200`; frame `k`'s word `i` is `100 * k + i`.
    fn mover(&mut self) -> Handle {
        let o = self.object(7);
        self.body_i16(o, 0x1d4, 0);
        self.body_i16(o, 0x114, 0x68);
        self.body_i16(o, 0x116, 0x200);
        for k in 0..2usize {
            for i in 0..13usize {
                self.body_u32(o, 0x200 + 0x34 * k + 4 * i, (100 * k + i) as u32);
            }
        }
        o
    }

    /// The axes tables: row `r` of each is the permutation `(r % 3, (r + 1) % 3, (r + 2) % 3)`.
    fn tables(&mut self) {
        for table in [AXES_TABLE, AXES_TABLE_B] {
            for row in 0..6u32 {
                for k in 0..3u32 {
                    self.u16(table + row * 6 + k * 2, ((row + k) % 3) as u16);
                }
            }
        }
    }

    /// The bsp, the element, its three sectors (bit 2 set), one area over all three with one range that names its
    /// second item, and two items: the references 3 and 5, with axes (0, 0) and (1, 1).
    fn level(&mut self) {
        self.u32(0x004e_0348, BSP);
        self.u32(BSP + 0xc4, 1);
        self.u32(BSP + 0xc8, ELEMENT);
        self.u32(ELEMENT, 3);
        self.u32(ELEMENT + 4, ELEMENT + 0x100);
        for i in 0..3 {
            self.u16(ELEMENT + 0x100 + 8 * i, 4);
        }
        self.u32(ELEMENT + 0x30, 1);
        self.u32(ELEMENT + 0x34, ELEMENT + 0x200);
        let area = ELEMENT + 0x200;
        self.u8(area, 1);
        self.u32(area + 4, 0);
        self.u32(area + 8, 2);
        self.u32(area + 0xc, 1);
        self.u32(area + 0x10, ELEMENT + 0x300);
        self.u32(area + 0x14, 2);
        self.u32(area + 0x18, ELEMENT + 0x400);
        self.u32(ELEMENT + 0x304, 0);
        self.u32(ELEMENT + 0x308, 2);
        self.u16(ELEMENT + 0x30c, 1);
        self.u16(ELEMENT + 0x400, 3);
        self.u16(ELEMENT + 0x404, 5);
        self.u8(ELEMENT + 0x406, 1);
        self.u8(ELEMENT + 0x407, 1);
    }

    /// Reference 0 holds the mover's second frame with the axes (`a`, `b`).
    fn carried(&mut self, a: i8, b: u8) -> Handle {
        let o = self.mover();
        self.ai.path_refs.set_object(0, o.raw());
        self.ai.path_refs.set_frame(0, 1);
        self.ai.path_refs.set_axis_a(0, a);
        self.ai.path_refs.set_axis_b(0, b);
        self.tables();
        o
    }

    /// The vocalisation in a fresh slot, speaking `speaker` to `listener`, ahead of `next`.
    fn vocalisation(&mut self, speaker: u32, listener: u32, next: u32) -> Handle {
        let h = self.ai.vocalisations.alloc(Vocalisation::default()).expect("room");
        let v = self.ai.vocalisations.get_mut(h).expect("live");
        v.set_speaker(speaker);
        v.set_listener(listener);
        v.set_next(next);
        h
    }
}

fn drive<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Runs `$body` (an expression that may `.await`) with `$cx` an `AiCx` over the world `$w`.
macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {{
        let w = &mut $w;
        let players = Players::default();
        let game = Game::default();
        let nav = Nav::default();
        let mut $cx = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &players,
            game: &game,
            rng: &mut w.rng,
            tick: Tick::new(100, 30),
            tags: &w.tags,
            nav: &nav,
            host: &mut w.mock,
        };
        drive(async { $body })
    }};
}

const P: [f32; 3] = [1.5, -2.0, 4.0];

fn carry(v: [f32; 3]) -> [f32; 3] {
    v.map(|c| c + CARRY)
}

// The heap.

/// The heap of the path state: entry `i + 1` holds `entries[i]`, and each node's record knows it.
fn heap(w: &mut World, entries: &[(u16, i16)]) {
    w.u16(STATE + HEAP_COUNT, entries.len() as u16 + 1);
    for (i, &(node, key)) in entries.iter().enumerate() {
        let at = STATE + HEAP_ENTRIES + 4 * (i as u32 + 1);
        w.u16(at, node);
        w.u16(at + 2, key as u16);
        w.u16(STATE + HEAP_NODES + 0x44 * u32::from(node), i as u16 + 1);
    }
}

/// The heap's entries from the first, as (node, key), and what each node's record says.
fn entries(w: &World) -> Vec<(u16, i16, u16)> {
    let count = w.mem16(STATE + HEAP_COUNT) as usize;
    (1..count)
        .map(|i| {
            let at = STATE + HEAP_ENTRIES + 4 * i as u32;
            let node = w.mem16(at);
            (node, w.mem16(at + 2) as i16, w.mem16(STATE + HEAP_NODES + 0x44 * u32::from(node)))
        })
        .collect()
}

#[test]
fn an_entry_rises_past_each_parent_with_a_larger_key() {
    let mut w = World::new();
    heap(&mut w, &[(1, 5), (2, 7), (3, 9), (4, 2)]);
    with_cx!(w, cx, path_heap_bubble_up(&mut cx, STATE, 4));
    assert_eq!(entries(&w), [(4, 2, 1), (1, 5, 2), (3, 9, 3), (2, 7, 4)]);
}

#[test]
fn an_entry_that_is_not_below_its_parent_stays_and_the_root_is_told_again() {
    let mut w = World::new();
    heap(&mut w, &[(1, 1), (2, 7), (3, 9), (4, 7)]);
    with_cx!(w, cx, path_heap_bubble_up(&mut cx, STATE, 4));
    assert_eq!(entries(&w), [(1, 1, 1), (2, 7, 2), (3, 9, 3), (4, 7, 4)]);
    with_cx!(w, cx, path_heap_bubble_up(&mut cx, STATE, 1));
    assert_eq!(entries(&w), [(1, 1, 1), (2, 7, 2), (3, 9, 3), (4, 7, 4)]);
}

#[test]
fn keys_compare_as_signed_words() {
    let mut w = World::new();
    heap(&mut w, &[(1, 3), (2, -5), (3, -9), (4, 0)]);
    with_cx!(w, cx, path_heap_bubble_up(&mut cx, STATE, 4));
    // 0 is not below -5, so the entry stays.
    assert_eq!(entries(&w), [(1, 3, 1), (2, -5, 2), (3, -9, 3), (4, 0, 4)]);
    with_cx!(w, cx, path_heap_bubble_down(&mut cx, STATE, 1));
    assert_eq!(entries(&w), [(3, -9, 1), (2, -5, 2), (1, 3, 3), (4, 0, 4)]);
}

#[test]
fn a_root_sinks_to_the_lower_child_and_the_first_of_two_equal() {
    let mut w = World::new();
    heap(&mut w, &[(1, 9), (2, 3), (3, 3), (4, 5)]);
    with_cx!(w, cx, path_heap_bubble_down(&mut cx, STATE, 1));
    assert_eq!(entries(&w), [(2, 3, 1), (4, 5, 2), (3, 3, 3), (1, 9, 4)]);
}

#[test]
fn a_root_below_its_children_stays() {
    let mut w = World::new();
    heap(&mut w, &[(1, 1), (2, 3), (3, 4)]);
    with_cx!(w, cx, path_heap_bubble_down(&mut cx, STATE, 1));
    assert_eq!(entries(&w), [(1, 1, 1), (2, 3, 2), (3, 4, 3)]);
}

#[test]
fn the_heap_takes_entries_to_the_limit_and_then_none() {
    let mut w = World::new();
    heap(&mut w, &[]);
    with_cx!(w, cx, path_heap_insert(&mut cx, STATE, 9, 5));
    with_cx!(w, cx, path_heap_insert(&mut cx, STATE, 8, 3));
    assert_eq!(entries(&w), [(8, 3, 1), (9, 5, 2)]);
    w.u16(STATE + HEAP_COUNT, 0x400);
    with_cx!(w, cx, path_heap_insert(&mut cx, STATE, 7, 1));
    assert_eq!(w.mem16(STATE + HEAP_COUNT), 0x400);
    assert!(!w.mock.mem.contains_key(&(STATE + HEAP_ENTRIES + 4 * 0x400)), "nothing is written at the limit");
    w.u16(STATE + HEAP_COUNT, 0x3ff);
    with_cx!(w, cx, path_heap_insert(&mut cx, STATE, 7, 1));
    assert_eq!(w.mem16(STATE + HEAP_COUNT), 0x400);
}

#[test]
fn pushes_and_pops_sort_the_keys_and_keep_the_records_told() {
    let mut w = World::new();
    heap(&mut w, &[]);
    let mut keys = Vec::new();
    let mut seed = 12345u32;
    for node in 1..=60u16 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let key = ((seed >> 16) % 200) as i16 - 100;
        keys.push(key);
        with_cx!(w, cx, path_heap_insert(&mut cx, STATE, node, key));
        for (n, k, held) in entries(&w) {
            assert_eq!(w.mem16(STATE + HEAP_ENTRIES + 4 * u32::from(held)), n);
            assert_eq!(w.mem16(STATE + HEAP_ENTRIES + 4 * u32::from(held) + 2) as i16, k);
        }
    }
    keys.sort_unstable();
    for want in keys {
        assert_eq!(entries(&w)[0].1, want);
        let last = w.mem16(STATE + HEAP_COUNT) - 1;
        let at = STATE + HEAP_ENTRIES + 4 * u32::from(last);
        let (n, k) = (w.mem16(at), w.mem16(at + 2));
        w.u16(STATE + HEAP_ENTRIES + 4, n);
        w.u16(STATE + HEAP_ENTRIES + 6, k);
        w.u16(STATE + HEAP_COUNT, last);
        with_cx!(w, cx, path_heap_bubble_down(&mut cx, STATE, 1));
    }
}

// The axes tables.

#[test]
fn the_axes_rows_permute_the_vector() {
    let mut w = World::new();
    w.tables();
    let v = [10.0, 20.0, 30.0];
    // Row `b + 2a`: row 1 is (1, 2, 0), row 2 (2, 0, 1), row 5 (2, 0, 1).
    assert_eq!(with_cx!(w, cx, f210d10(&mut cx, 0, 0, v)), [10.0, 20.0, 30.0]);
    assert_eq!(with_cx!(w, cx, f210d10(&mut cx, 0, 1, v)), [20.0, 30.0, 10.0]);
    assert_eq!(with_cx!(w, cx, f210d10(&mut cx, 1, 0, v)), [30.0, 10.0, 20.0]);
    assert_eq!(with_cx!(w, cx, inverse_project_point3d(&mut cx, 2, 1, v)), [30.0, 10.0, 20.0]);
}

/// A word past the vector is a gap (a panic under `H2_GAPS=panic`), read as zero.
#[test]
fn an_axes_word_past_the_vector_is_a_gap_read_as_zero() {
    let mut w = World::new();
    w.tables();
    w.u16(AXES_TABLE, 3);
    if logging::gap::panics() {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with_cx!(w, cx, f210d10(&mut cx, 0, 0, P))));
        assert!(r.is_err());
    }
    let v = logging::gap::carry_on(|| with_cx!(w, cx, f210d10(&mut cx, 0, 0, P)));
    assert_eq!(v[0], 0.0);
}

// The references.

#[test]
fn the_none_reference_and_a_free_one_answer_as_retail_does() {
    let mut w = World::new();
    w.carried(0, 0);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_transform_point(&mut cx, -1, P).await), (true, P));
    assert_eq!(with_cx!(w, cx, ai_reference_frame_transform_point(&mut cx, 1, P).await), (false, P));
    assert_eq!(with_cx!(w, cx, ai_reference_frame_transform_vector(&mut cx, -1, P).await), (true, P));
    assert_eq!(with_cx!(w, cx, ai_reference_frame_inverse_transform_point(&mut cx, 1, P).await), (false, P));
    assert_eq!(with_cx!(w, cx, ai_reference_frame_inverse_transform_vector(&mut cx, -1, P).await), (true, P));
    assert!(w.mock.calls.is_empty(), "no frame is asked for");
}

#[test]
fn a_frame_outside_the_object_refuses() {
    let mut w = World::new();
    w.carried(0, 0);
    w.ai.path_refs.set_frame(0, 2);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_transform_point(&mut cx, 0, P).await), (false, P));
    w.ai.path_refs.set_frame(0, -1);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_inverse_transform_point(&mut cx, 0, P).await), (false, P));
    assert!(w.mock.calls.is_empty());
}

#[test]
fn a_point_carried_out_is_permuted_then_given_to_the_frame() {
    let mut w = World::new();
    w.carried(0, 1);
    let (ok, out) = with_cx!(w, cx, ai_reference_frame_transform_point(&mut cx, 0, [10.0, 20.0, 30.0]).await);
    assert!(ok);
    // Row 1: (1, 2, 0).
    assert_eq!(out, carry([20.0, 30.0, 10.0]));
    let (addr, args) = &w.mock.calls[0];
    assert_eq!(*addr, 0x142570);
    let frame: Vec<u32> = (0..13).map(|i| 100 + i).collect();
    assert_eq!(args.mem[2].as_ref().expect("the frame").words, frame);
}

#[test]
fn the_frame_functions_are_the_ones_each_port_names() {
    let mut w = World::new();
    w.carried(0, 0);
    with_cx!(w, cx, ai_reference_frame_transform_vector(&mut cx, 0, P).await);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_inverse_transform_point(&mut cx, 0, P).await), (true, carry(P)));
    assert_eq!(with_cx!(w, cx, ai_reference_frame_inverse_transform_vector(&mut cx, 0, P).await), (true, carry(P)));
    let called: Vec<u32> = w.mock.calls.iter().map(|c| c.0).collect();
    assert_eq!(called, [0x142640, 0x142700, 0x1427f0]);
}

#[test]
fn a_point_in_the_world_is_itself_and_a_carried_one_is_carried() {
    let mut w = World::new();
    w.carried(0, 0);
    assert_eq!(with_cx!(w, cx, ai_point_get_position(&mut cx, Located::world(P)).await), P);
    assert_eq!(with_cx!(w, cx, ai_point_get_position(&mut cx, Located { point: P, sector: 0 }).await), carry(P));
    // A frame that refuses leaves the point.
    assert_eq!(with_cx!(w, cx, ai_point_get_position(&mut cx, Located { point: P, sector: 1 }).await), P);
}

// The distances.

#[test]
fn scenario_point_distance_uses_the_low_half_and_the_frames_sum_order() {
    let mut w = World::new();
    w.carried(0, 0);
    let a = [0, 0, 0, 0x1234_0000];
    let b = [4096f32.to_bits(), 1f32.to_bits(), 1f32.to_bits(), 0xabcd_0000];
    let same = with_cx!(w, cx, x::game::ai_distance_squared3d(&mut cx, a, b).await);
    assert_eq!(same.to_bits(), 16_777_216f32.to_bits());
    assert!(w.mock.calls.is_empty());

    // Carry only a into the world. The same delta now sums Z, Y, X.
    let world = [4196f32.to_bits(), 101f32.to_bits(), 101f32.to_bits(), 0xabcd_ffff];
    let different = with_cx!(w, cx, x::game::ai_distance_squared3d(&mut cx, a, world).await);
    assert_eq!(different.to_bits(), 16_777_218f32.to_bits());
    assert_eq!(w.mock.calls.iter().map(|c| c.0).collect::<Vec<_>>(), [0x142570]);
}

#[test]
fn distances_in_the_world() {
    let mut w = World::new();
    let (a, b) = (Located::world([0.0, 0.0, 0.0]), Located::world([3.0, 4.0, 12.0]));
    assert_eq!(with_cx!(w, cx, ai_distance3d(&mut cx, a, b).await), 13.0);
    assert_eq!(with_cx!(w, cx, ai_distance_squared3d(&mut cx, a, b).await), 169.0);
    assert_eq!(with_cx!(w, cx, f210ac0(&mut cx, a, b.point).await), 13.0);
    assert_eq!(with_cx!(w, cx, f210b60(&mut cx, a, b.point).await), 169.0);
    assert!(w.mock.calls.is_empty());
}

#[test]
fn two_points_of_one_frame_are_not_carried_and_two_of_different_ones_are() {
    let mut w = World::new();
    w.carried(0, 0);
    let (a, b) = (Located { point: [0.0; 3], sector: 0 }, Located { point: [3.0, 4.0, 0.0], sector: 0 });
    assert_eq!(with_cx!(w, cx, ai_distance3d(&mut cx, a, b).await), 5.0);
    assert!(w.mock.calls.is_empty());
    // The first carried by the frame is (100, 100, 100); the second is the world's own.
    let c = Located::world([100.0, 100.0, 103.0]);
    assert_eq!(with_cx!(w, cx, ai_distance_squared3d(&mut cx, a, c).await), 9.0);
    assert_eq!(with_cx!(w, cx, f210b60(&mut cx, a, c.point).await), 9.0);
    assert_eq!(with_cx!(w, cx, f210ac0(&mut cx, a, c.point).await), 3.0);
    assert_eq!(with_cx!(w, cx, ai_distance3d(&mut cx, a, c).await), 3.0);
}

#[test]
fn a_sum_of_squares_takes_its_terms_in_the_order_retail_does() {
    // Large and small terms: (big + small) + small differs from big + (small + small) in single precision.
    let (big, small) = (16_777_216.0f32.sqrt(), 1.0f32);
    let d = [big, small, small];
    assert_eq!(sum_xzy(d), (big * big + small * small) + small * small);
    assert_eq!(sum_xzy(d), 16_777_216.0);
    assert_eq!(sum_zyx(d), 16_777_218.0);
    let (a, b) = (Located::world([0.0; 3]), Located::world(d));
    let mut w = World::new();
    assert_eq!(with_cx!(w, cx, ai_distance_squared3d(&mut cx, a, b).await), sum_xzy(d));
    assert_eq!(with_cx!(w, cx, f210b60(&mut cx, a, b.point).await), sum_xzy(d));
}

#[test]
fn differences_are_carried_as_directions_within_a_frame() {
    let mut w = World::new();
    w.carried(0, 0);
    let (a, b) = (Located { point: [1.0, 2.0, 3.0], sector: 0 }, Located { point: [4.0, 6.0, 8.0], sector: 0 });
    assert_eq!(with_cx!(w, cx, ai_vector_from_points3d(&mut cx, a, b).await), carry([3.0, 4.0, 5.0]));
    assert_eq!(w.mock.calls[0].0, 0x142640);
    let world = Located::world([1.0, 2.0, 3.0]);
    assert_eq!(with_cx!(w, cx, ai_vector_from_points3d(&mut cx, world, Located::world([4.0, 6.0, 8.0])).await), [3.0, 4.0, 5.0]);
    // Two frames: both carried into the world, then subtracted.
    assert_eq!(with_cx!(w, cx, ai_vector_from_points3d(&mut cx, a, Located::world([4.0, 6.0, 8.0])).await), [4.0 - 101.0, 6.0 - 102.0, 8.0 - 103.0]);
}

#[test]
fn the_vector_from_a_point_in_the_world_or_a_frame() {
    let mut w = World::new();
    w.carried(0, 0);
    let from = [1.0, 1.0, 1.0];
    assert_eq!(with_cx!(w, cx, f210c90(&mut cx, Located::world([4.0, 6.0, 8.0]), from).await), [3.0, 5.0, 7.0]);
    // The point carried into the world is (101, 102, 103).
    assert_eq!(with_cx!(w, cx, f210c90(&mut cx, Located { point: [1.0, 2.0, 3.0], sector: 0 }, from).await), [100.0, 101.0, 102.0]);
}

// The element.

#[test]
fn the_element_names_a_sectors_item() {
    let mut w = World::new();
    w.level();
    assert_eq!(with_cx!(w, cx, sector_find_reference_frame(&mut cx, 1)), 0xffff_0005);
    assert_eq!(with_cx!(w, cx, sector_find_reference_frame(&mut cx, 3)), NONE);
    assert_eq!(with_cx!(w, cx, sector_find_reference_frame(&mut cx, -1)), NONE);
    // A sector without bit 2.
    w.u16(ELEMENT + 0x100 + 8, 0);
    assert_eq!(with_cx!(w, cx, sector_find_reference_frame(&mut cx, 1)), NONE);
    // An area that is not in use.
    w.u16(ELEMENT + 0x100 + 8, 4);
    w.u8(ELEMENT + 0x200, 0);
    assert_eq!(with_cx!(w, cx, sector_find_reference_frame(&mut cx, 1)), NONE);
}

#[test]
fn no_element_answers_none_everywhere() {
    let mut w = World::new();
    w.level();
    w.u32(BSP + 0xc4, 0);
    assert_eq!(with_cx!(w, cx, sector_find_reference_frame(&mut cx, 1)), NONE);
    let o = w.mover();
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, 1, o.raw()).await), 0xffff);
}

#[test]
fn a_mover_fills_the_references_its_items_name() {
    let mut w = World::new();
    w.level();
    let o = w.mover();
    with_cx!(w, cx, environment_object_refresh_reference_frame(&mut cx, ELEMENT, o.raw()).await);
    assert_eq!((w.ai.path_refs.object(3), w.ai.path_refs.frame(3), w.ai.path_refs.axis_a(3), w.ai.path_refs.axis_b(3)), (o.raw(), 0, 0, 0));
    assert_eq!((w.ai.path_refs.object(5), w.ai.path_refs.frame(5), w.ai.path_refs.axis_a(5), w.ai.path_refs.axis_b(5)), (o.raw(), 1, 1, 1));
    assert_eq!(w.ai.path_refs.object(4), NONE);
}

#[test]
fn an_object_that_is_not_a_mover_or_whose_area_is_not_in_use_fills_nothing() {
    let mut w = World::new();
    w.level();
    let other = w.object(2);
    with_cx!(w, cx, environment_object_refresh_reference_frame(&mut cx, ELEMENT, other.raw()).await);
    let past = w.object(6);
    w.body_i16(past, 0x130, 5);
    with_cx!(w, cx, environment_object_refresh_reference_frame(&mut cx, ELEMENT, past.raw()).await);
    let negative = w.object(7);
    w.body_i16(negative, 0x1d4, -1);
    with_cx!(w, cx, environment_object_refresh_reference_frame(&mut cx, ELEMENT, negative.raw()).await);
    let unused = w.mover();
    w.u8(ELEMENT + 0x200, 0);
    with_cx!(w, cx, environment_object_refresh_reference_frame(&mut cx, ELEMENT, unused.raw()).await);
    assert!((0..PathRefs::COUNT as i32).all(|e| w.ai.path_refs.object(e) == NONE));
}

#[test]
fn the_references_are_rebuilt_from_the_objects_the_ai_points_list() {
    let mut w = World::new();
    w.level();
    let o = w.mover();
    w.mock.listed = vec![u32::MAX, o.raw()];
    w.ai.path_refs.set_object(9, 0x1234);
    w.u32(AI_POINTS, 77);
    with_cx!(w, cx, ai_refresh_reference_frames(&mut cx).await);
    assert_eq!(w.ai.path_refs.object(9), NONE, "every reference is freed first");
    assert_eq!(w.ai.path_refs.object(3), o.raw());
    let (addr, args) = &w.mock.calls[0];
    assert_eq!((*addr, args.esi(), args.stack(0)), (0x2960e0, 77, 0x7d0));
}

#[test]
fn with_no_element_the_references_are_freed_and_nothing_is_listed_into_them() {
    let mut w = World::new();
    w.level();
    w.u32(BSP + 0xc4, 0);
    let o = w.mover();
    w.mock.listed = vec![o.raw()];
    w.ai.path_refs.set_object(9, 0x1234);
    with_cx!(w, cx, ai_refresh_reference_frames(&mut cx).await);
    assert!((0..PathRefs::COUNT as i32).all(|e| w.ai.path_refs.object(e) == NONE));
    assert_eq!(w.mock.calls.len(), 1);
}

#[test]
fn collision_reference_checks_the_full_sentinel_before_masking_the_item() {
    let mut w = World::new();
    w.level();
    let object = w.mover().raw();
    w.mock.framed = true;
    assert_eq!(with_cx!(w, cx, x::coll::ai_reference_frame_get(&mut cx, NONE, object).await), 0xffff);
    assert!(w.mock.calls.is_empty());
    assert_eq!(with_cx!(w, cx, x::coll::ai_reference_frame_get(&mut cx, 0xffff_ff01, object).await), 5);
    assert_eq!(w.mock.calls.len(), 1);
    assert_eq!((w.mock.calls[0].0, w.mock.calls[0].1.stack(0)), (0x1efb40, object));
}

#[test]
fn an_item_number_names_the_areas_item_when_the_object_has_a_frame() {
    let mut w = World::new();
    w.level();
    let o = w.mover();
    w.mock.framed = true;
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, 0, o.raw()).await), 3);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, 1, o.raw()).await), 5);
    // Only the low byte counts; a byte past the items finds none.
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, 0x101, o.raw()).await), 5);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, 2, o.raw()).await), 0xffff);
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, u32::MAX, o.raw()).await), 0xffff);
    w.mock.framed = false;
    assert_eq!(with_cx!(w, cx, ai_reference_frame_get(&mut cx, 0, o.raw()).await), 0xffff);
}

#[test]
fn a_point_is_given_its_reference_and_the_frame_it_names() {
    let mut w = World::new();
    w.level();
    let o = w.mover();
    w.mock.framed = true;
    w.ai.path_refs.set_object(3, o.raw());
    w.ai.path_refs.set_frame(3, 0);
    w.tables();
    // No object: the world's frame.
    assert_eq!(with_cx!(w, cx, ai_point3d_new(&mut cx, u32::MAX, 0, P).await), Located::world(P));
    // Item 0 names the reference 3, whose frame carries the point in (210690 then the axes).
    let got = with_cx!(w, cx, ai_point3d_new(&mut cx, o.raw(), 0, P).await);
    assert_eq!(got, Located { point: carry(P), sector: 3 });
    // Item 5 is past the items: no reference.
    assert_eq!(with_cx!(w, cx, ai_point3d_new(&mut cx, o.raw(), 5, P).await), Located::world(P));
    // A reference whose frame refuses.
    w.ai.path_refs.set_frame(3, 9);
    assert_eq!(with_cx!(w, cx, ai_point3d_new(&mut cx, o.raw(), 0, P).await), Located::world(P));
}

#[test]
fn a_mover_is_let_go_of_by_every_reference_and_others_are_not() {
    let mut w = World::new();
    let o = w.mover();
    let other = w.object(6);
    for entry in [4, 40, 99] {
        w.ai.path_refs.set_object(entry, o.raw());
    }
    w.ai.path_refs.set_object(7, other.raw());
    with_cx!(w, cx, ai_reference_frame_handle_deleted_object(&mut cx, other.raw()));
    assert_eq!(w.ai.path_refs.object(4), o.raw(), "a kind 6 object is not let go of");
    with_cx!(w, cx, ai_reference_frame_handle_deleted_object(&mut cx, o.raw()));
    assert!([4, 40, 99].iter().all(|&e| w.ai.path_refs.object(e) == NONE));
    assert_eq!(w.ai.path_refs.object(7), other.raw());
}

#[test]
#[should_panic(expected = "path reference 100 is outside")]
fn a_reference_past_the_block_is_a_named_crash() {
    let mut w = World::new();
    w.carried(0, 0);
    with_cx!(w, cx, ai_reference_frame_transform_point(&mut cx, 100, P).await);
}

// The dialogue lists.

#[test]
fn a_speaker_is_taken_off_its_list_forgotten_by_its_block_and_deleted() {
    let mut w = World::new();
    let o = w.object(0);
    w.body_i16(o, 0x342, 0x300);
    let v = w.vocalisation(o.raw(), NONE, NONE);
    w.body_u32(o, 0x300 + 0x1c, v.raw());
    w.ai.dialogue.set_head(0, v.raw());
    w.ai.dialogue.set_count(0, 1);
    with_cx!(w, cx, ai_dialogue_queue_handle_object_deleted(&mut cx, o.raw()).await);
    assert!(w.ai.vocalisations.get(v).is_none(), "the vocalisation is deleted");
    assert_eq!(w.body_word(o, 0x300 + 0x1c), NONE);
    assert_eq!(w.ai.dialogue.head(0), NONE);
    assert_eq!(w.ai.dialogue.count(0), 0);
    assert!(w.mock.calls.is_empty());
}

#[test]
fn a_listener_of_the_second_list_is_dropped_and_the_walk_goes_on_from_the_link_read_before() {
    let mut w = World::new();
    let o = w.object(1);
    let tail = w.vocalisation(NONE, NONE, NONE);
    let second = w.vocalisation(NONE, o.raw(), tail.raw());
    let first = w.vocalisation(NONE, o.raw(), second.raw());
    let head = w.vocalisation(NONE, NONE, first.raw());
    w.ai.dialogue.set_head(1, head.raw());
    w.ai.dialogue.set_count(1, 4);
    with_cx!(w, cx, ai_dialogue_queue_handle_object_deleted(&mut cx, o.raw()).await);
    assert!(w.ai.vocalisations.get(first).is_none());
    assert!(w.ai.vocalisations.get(second).is_none(), "the walk went on to the next link");
    assert!(w.ai.vocalisations.get(tail).is_some(), "a vocalisation of other objects stays");
    assert_eq!(w.ai.dialogue.head(1), head.raw());
    assert_eq!(w.ai.vocalisations.get(head).expect("live").next(), tail.raw());
    assert_eq!(w.ai.dialogue.count(1), 2);
    assert!(w.mock.calls.is_empty());
}

#[test]
fn a_vocalisation_with_a_different_salt_stays_in_the_queue() {
    let mut w = World::new();
    let v = w.vocalisation(NONE, NONE, NONE);
    w.ai.dialogue.set_head(0, v.raw());
    w.ai.dialogue.set_count(0, 1);
    let wanted = Handle::new(v.salt() ^ 1, v.index());
    assert!(!crate::x::ai::queue_remove_record(&mut w.ai, 0, wanted));
    assert_eq!(w.ai.dialogue.head(0), v.raw());
    assert_eq!(w.ai.dialogue.count(0), 1);
}

#[test]
fn an_object_of_another_kind_is_not_looked_for() {
    let mut w = World::new();
    let o = w.object(2);
    let v = w.vocalisation(o.raw(), NONE, NONE);
    w.ai.dialogue.set_head(0, v.raw());
    with_cx!(w, cx, ai_dialogue_queue_handle_object_deleted(&mut cx, o.raw()).await);
    assert!(w.mock.calls.is_empty());
    assert!(w.ai.vocalisations.get(v).is_some());
}

#[test]
fn a_list_is_marked_whole_and_then_dropped() {
    let mut w = World::new();
    let b = w.vocalisation(NONE, NONE, NONE);
    let a = w.vocalisation(NONE, NONE, b.raw());
    w.ai.dialogue.set_head(0, a.raw());
    with_cx!(w, cx, ai_dialogue_queue_flush(&mut cx, 0).await);
    assert_eq!(w.ai.vocalisations.get(a).expect("live").o48(), 1);
    assert_eq!(w.ai.vocalisations.get(b).expect("live").o48(), 1);
    let (addr, args) = &w.mock.calls[0];
    assert_eq!((*addr, args.stack(0)), (0x20fe20, DIALOGUE_AT));
    with_cx!(w, cx, ai_dialogue_queue_flush(&mut cx, 1).await);
    assert_eq!(w.mock.calls[1].1.stack(0), DIALOGUE_AT + 0x7dc);
}

#[test]
fn both_lists_are_dropped_and_the_word_is_set_when_the_engine_byte_is() {
    let mut w = World::new();
    w.u32(0x004e_6948, 0x0400_0000);
    w.u8(0x0400_0000 + 0x1121, 1);
    with_cx!(w, cx, ai_dialogue_queue_obsess(&mut cx, 0x55).await);
    assert_eq!((w.ai.dialogue.o7d8(0), w.ai.dialogue.o7d8(1)), (0x55, 0x55));
    assert_eq!(w.mock.calls.iter().map(|c| c.0).collect::<Vec<_>>(), [0x20fe20, 0x20fe20]);
    w.u8(0x0400_0000 + 0x1121, 0);
    with_cx!(w, cx, ai_dialogue_queue_obsess(&mut cx, 0x66).await);
    assert_eq!((w.ai.dialogue.o7d8(0), w.ai.dialogue.o7d8(1)), (0x55, 0x55));
    assert_eq!(w.mock.calls.len(), 4);
}
