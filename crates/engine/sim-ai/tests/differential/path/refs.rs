//! Differential cases for `path::refs`: the path references (`210020` to `210d60`) and the path state's heap
//! (`271e50`, `271ef0`, `271fd0`).
//!
//! The references, the dialogue lists and the objects are typed seeds; the pathfinding element, its bsp and the
//! path state are guest memory a case seeds ([`Fixture::raw`]). The level is one bsp with one element of three
//! sectors and one area whose two items name the references 3 and 5. The mover is a kind 7 object with two
//! identity frames (the second translated), carried by reference 0.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{PathRefs, Vocalisation};

use crate::seed::{self, NONE};

/// These helpers run under AI callers in the game. Exercise the same wrappers directly here.
pub fn path_entries(addr: u32) -> Option<sim_ai::entry::Entry> {
    use sim_ai::entry::{Entry, Ret, RetKind, Sig};
    use sim_ai::x;

    fn words<const N: usize>(cx: &mut sim_ai::AiCx<'_>, at: u32) -> [u32; N] {
        std::array::from_fn(|i| cx.mem_u32(at.wrapping_add(4 * i as u32)))
    }

    Some(match addr {
        // 2103c7 writes AX only. The oracle compares the low 16 bits for this address.
        0x210310 => Entry::new(addr, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::Eax), |cx, args| {
            Box::pin(async move {
                Ret::eax(u32::from(x::coll::ai_reference_frame_get(cx, args.eax(), args.ecx()).await))
            })
        }),
        0x210a30 => Entry::new(addr, Sig::new(&[Reg::Eax, Reg::Edi], 0, RetKind::Float), |cx, args| {
            Box::pin(async move {
                let a = words(cx, args.eax());
                let b = words(cx, args.edi());
                Ret::float(x::game::ai_distance_squared3d(cx, a, b).await)
            })
        }),
        0x26d290 => Entry::new(addr, Sig::new(&[Reg::Ecx, Reg::Edx, Reg::Edi, Reg::Ebx], 0, RetKind::Al), |cx, args| {
            Box::pin(async move {
                // ECX points to XYZ. Only the trace needs Z, and no path reads a fourth word.
                let [x, y, z] = words::<3>(cx, args.ecx());
                Ret::al(x::ai::sector_index_from_point_and_sector(cx, [x, y, z, 0], args.edx(), args.edi(), args.ebx()).await)
            })
        }),
        _ => return None,
    })
}

/// The pathfinding element, its arrays and the structure bsp that points at it.
const ELEMENT: u32 = RAW_BASE;
const SECTORS: u32 = RAW_BASE + 0x100;
const AREAS: u32 = RAW_BASE + 0x200;
const RANGES: u32 = RAW_BASE + 0x300;
const ITEMS: u32 = RAW_BASE + 0x400;
const BSP: u32 = RAW_BASE + 0x500;
/// The engine's state, which `210180` reads a byte of.
const ENGINE: u32 = RAW_BASE + 0x600;
/// The path state, from the count word's block to the node records.
const STATE: u32 = RAW_BASE + 0x10000;
const STATE_BYTES: usize = 0x12100;

/// A block of guest bytes with typed puts.
struct Block {
    at: u32,
    bytes: Vec<u8>,
}

impl Block {
    fn new(at: u32, len: usize) -> Self {
        Self { at, bytes: vec![0; len] }
    }
    fn u8(&mut self, o: usize, v: u8) {
        self.bytes[o] = v;
    }
    fn u16(&mut self, o: usize, v: u16) {
        self.bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, o: usize, v: u32) {
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn put(self, f: &mut Fixture) {
        f.raw.push((self.at, self.bytes));
    }
}

/// AI on, every path reference free, and both dialogue lists empty.
fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    for entry in 0..PathRefs::COUNT as i32 {
        f.ai.path_refs.set_object(entry, NONE);
    }
    for entry in 0..2 {
        f.ai.dialogue.set_head(entry, NONE);
        f.ai.dialogue.set_o7d8(entry, NONE);
    }
}

/// The level: a bsp of one element, three sectors (bit 2 set), one area over all three with one range that names
/// its second item, and two items: the reference 3 with axes (0, 0), and the reference 5 with axes (1, 1).
fn level(f: &mut Fixture) {
    let mut e = Block::new(ELEMENT, 0x60);
    e.u32(0, 3);
    e.u32(4, SECTORS);
    e.u32(0x30, 1);
    e.u32(0x34, AREAS);
    e.put(f);
    let mut s = Block::new(SECTORS, 24);
    for i in 0..3 {
        s.u16(8 * i, 4);
    }
    s.put(f);
    let mut a = Block::new(AREAS, 0x1c);
    a.u8(0, 1);
    a.u32(4, 0);
    a.u32(8, 2);
    a.u32(0xc, 1);
    a.u32(0x10, RANGES);
    a.u32(0x14, 2);
    a.u32(0x18, ITEMS);
    a.put(f);
    let mut r = Block::new(RANGES, 16);
    r.u32(4, 0);
    r.u32(8, 2);
    r.u16(0xc, 1);
    r.put(f);
    let mut i = Block::new(ITEMS, 8);
    i.u16(0, 3);
    i.u16(4, 5);
    i.u8(6, 1);
    i.u8(7, 1);
    i.put(f);
    let mut b = Block::new(BSP, 0x100);
    b.u32(0xc4, 1);
    b.u32(0xc8, ELEMENT);
    b.put(f);
    let mut g = Block::new(0x004e_0348, 4);
    g.u32(0, BSP);
    g.put(f);
}

/// `on`, and a bsp with no element.
fn no_element(f: &mut Fixture) {
    on(f);
    let mut b = Block::new(BSP, 0x100);
    b.u32(0xc4, 0);
    b.put(f);
    let mut g = Block::new(0x004e_0348, 4);
    g.u32(0, BSP);
    g.put(f);
}

fn in_level(f: &mut Fixture) {
    on(f);
    level(f);
}

/// A kind 7 object whose area is 0, with two frames at body `+0x200`: scale 1, identity, and the translation
/// `(10, 20, 30)` for the first and `(11, 20, 30)` for the second.
fn mover(f: &mut Fixture) -> sim_world::Handle {
    let o = seed::object(f, 7, 0);
    seed::set_i16(f, o, 0x1d4, 0);
    seed::set_i16(f, o, 0x114, 0x68);
    seed::set_i16(f, o, 0x116, 0x200);
    for k in 0..2u32 {
        let at = 0x200 + 0x34 * k;
        let words = [
            1.0f32, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 10.0 + k as f32, 20.0, 30.0,
        ];
        for (i, w) in words.into_iter().enumerate() {
            seed::set_u32(f, o, at + 4 * i as u32, w.to_bits());
        }
    }
    o
}

/// `in_level`, the mover, and reference 0 holding the mover's second frame with axes (0, 0).
fn carried(f: &mut Fixture) {
    in_level(f);
    let o = mover(f);
    f.ai.path_refs.set_object(0, o.raw());
    f.ai.path_refs.set_frame(0, 1);
    f.ai.path_refs.set_axis_a(0, 0);
    f.ai.path_refs.set_axis_b(0, 0);
}

/// `carried`, with the reference's axes (1, 1).
fn carried_swapped(f: &mut Fixture) {
    carried(f);
    f.ai.path_refs.set_axis_a(0, 1);
    f.ai.path_refs.set_axis_b(0, 1);
}

/// `carried`, with a frame past the object's two.
fn carried_past(f: &mut Fixture) {
    carried(f);
    f.ai.path_refs.set_frame(0, 2);
}

/// `in_level`, reference 0 held by an object, frame none (a negative index).
fn carried_negative(f: &mut Fixture) {
    carried(f);
    f.ai.path_refs.set_frame(0, -1);
}

/// The handle of the first object a seed makes: slot 0 with the first salt.
fn first_object() -> u32 {
    seed::object(&mut Fixture::new(), 0, 0).raw()
}

/// `on`, an object of `kind` that speaks the one vocalisation of the first list, which its block at body `+0x300`
/// holds, and the list's count word at 1.
fn speaker(f: &mut Fixture, kind: u8) {
    on(f);
    let o = seed::object(f, kind, 0);
    let v = f.ai.vocalisations.alloc(Vocalisation::default()).expect("room");
    let rec = f.ai.vocalisations.get_mut(v).expect("live");
    rec.set_speaker(o.raw());
    rec.set_listener(NONE);
    rec.set_next(NONE);
    f.ai.dialogue.set_head(0, v.raw());
    f.ai.dialogue.bytes[0x7d4..0x7d6].copy_from_slice(&1u16.to_le_bytes());
    seed::set_i16(f, o, 0x342, 0x300);
    seed::set_u32(f, o, 0x300 + 0x1c, v.raw());
}

fn speaker_listed(f: &mut Fixture) {
    speaker(f, 0);
}

fn speaker_unlisted(f: &mut Fixture) {
    speaker(f, 2);
}

/// `on`, an object that is only spoken to, in the second list (which has the count word at 1).
fn listener(f: &mut Fixture) {
    on(f);
    let o = seed::object(f, 1, 0);
    let v = f.ai.vocalisations.alloc(Vocalisation::default()).expect("room");
    let rec = f.ai.vocalisations.get_mut(v).expect("live");
    rec.set_speaker(NONE);
    rec.set_listener(o.raw());
    rec.set_next(NONE);
    f.ai.dialogue.set_head(1, v.raw());
    f.ai.dialogue.bytes[0xfb0..0xfb2].copy_from_slice(&1u16.to_le_bytes());
}

/// `on`, two vocalisations in the first list.
fn two_listed(f: &mut Fixture) {
    on(f);
    let a = f.ai.vocalisations.alloc(Vocalisation::default()).expect("room");
    let b = f.ai.vocalisations.alloc(Vocalisation::default()).expect("room");
    for (h, next) in [(a, b.raw()), (b, NONE)] {
        let rec = f.ai.vocalisations.get_mut(h).expect("live");
        rec.set_speaker(NONE);
        rec.set_listener(NONE);
        rec.set_next(next);
    }
    f.ai.dialogue.set_head(0, a.raw());
}

/// The engine's state with the byte `+0x1121` as `gate`.
fn engine(f: &mut Fixture, gate: u8) {
    let mut b = Block::new(ENGINE, 0x1200);
    b.u8(0x1121, gate);
    b.put(f);
    let mut g = Block::new(0x004e_6948, 4);
    g.u32(0, ENGINE);
    g.put(f);
}

fn gate_on(f: &mut Fixture) {
    two_listed(f);
    engine(f, 1);
}

fn gate_off(f: &mut Fixture) {
    two_listed(f);
    engine(f, 0);
}

/// `in_level`, the mover's two references held (3 and 5 hold a stale object).
fn stale(f: &mut Fixture) {
    in_level(f);
    for entry in [3, 5] {
        f.ai.path_refs.set_object(entry, 0x1234_5678);
        f.ai.path_refs.set_frame(entry, 9);
    }
}

/// `in_level`, the mover held by two references.
fn held(f: &mut Fixture) {
    in_level(f);
    let o = mover(f);
    for entry in [4, 40] {
        f.ai.path_refs.set_object(entry, o.raw());
    }
}

/// `in_level`, an object that is not a mover (kind 6 area 0 is; kind 2 is not).
fn not_a_mover(f: &mut Fixture) {
    in_level(f);
    seed::object(f, 2, 0);
}

fn a_mover(f: &mut Fixture) {
    in_level(f);
    mover(f);
}

/// The mover names tag 0. Give the lifted collision instance builder (1efb40)
/// an object definition, model and collision model in slots 0, 1 and 2.
fn mover_model(f: &mut Fixture, collision: u32) {
    a_mover(f);
    let table = RAW_BASE + 0x700;
    let mut entries = Block::new(table, 0x30);
    for (slot, offset) in [(0, 0x800), (1, 0x900), (2, 0xa00)] {
        let at = RAW_BASE + offset;
        entries.u32(0x10 * slot + 8, at);
        let mut data = Block::new(at, 0x40);
        match slot {
            0 => data.u32(0x38, 1),
            1 => data.u32(0x0c, collision),
            _ => {}
        }
        data.put(f);
    }
    entries.put(f);
    f.raw.push((0x004e_3b44, table.to_le_bytes().to_vec()));
}

fn framed_mover(f: &mut Fixture) {
    mover_model(f, 2);
}

/// A kind 6 object whose area is past the element's one.
fn area_past(f: &mut Fixture) {
    in_level(f);
    let o = seed::object(f, 6, 0);
    seed::set_i16(f, o, 0x130, 5);
}

/// The path state with the heap `entries` (entry `i` at slot `i + 1`, the node records told) and the count.
fn heap(f: &mut Fixture, entries: &[(u16, i16)]) {
    let mut b = Block::new(STATE, STATE_BYTES);
    b.u16(0x110b0, entries.len() as u16 + 1);
    for (i, (node, key)) in entries.iter().enumerate() {
        let at = 0x110b2 + 4 * (i + 1);
        b.u16(at, *node);
        b.u16(at + 2, *key as u16);
        b.u16(0xf0 + 0x44 * usize::from(*node), i as u16 + 1);
    }
    b.put(f);
}

fn heap_four(f: &mut Fixture) {
    heap(f, &[(1, 5), (2, 7), (3, 9), (4, 2)]);
}

fn heap_ordered(f: &mut Fixture) {
    heap(f, &[(1, 1), (2, 7), (3, 9), (4, 8)]);
}

fn heap_one(f: &mut Fixture) {
    heap(f, &[(1, 5)]);
}

fn heap_heavy_root(f: &mut Fixture) {
    heap(f, &[(1, 9), (2, 3), (3, 4), (4, 5), (5, 6), (6, 7), (7, 8)]);
}

fn heap_tie(f: &mut Fixture) {
    heap(f, &[(1, 9), (2, 3), (3, 3), (4, 5)]);
}

fn heap_light_root(f: &mut Fixture) {
    heap(f, &[(1, 1), (2, 3), (3, 4)]);
}

fn heap_negative_keys(f: &mut Fixture) {
    heap(f, &[(1, 3), (2, -5), (3, -9), (4, 0)]);
}

/// A heap at the limit: the count word is `0x400`.
fn heap_full(f: &mut Fixture) {
    heap(f, &[(1, 5), (2, 7)]);
    f.raw.last_mut().expect("seeded").1[0x110b0..0x110b2].copy_from_slice(&0x400u16.to_le_bytes());
}

/// A located point as the four words the callee reads: the point and the reference's word (its high word is whatever
/// the caller's stack held; zero here).
fn loc(p: [f32; 3], sector: i16) -> [u32; 4] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), u32::from(sector as u16)]
}

fn vec3(p: [f32; 3]) -> [u32; 3] {
    p.map(f32::to_bits)
}

const P: [f32; 3] = [1.5, -2.0, 4.0];
const Q: [f32; 3] = [0.5, 3.0, -1.0];

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let obj = first_object();
    vec![
        sim_ai::case!(0x210020, "an object of a kind that holds no dialogue is left", seed: speaker_unlisted, args: Args::none().with_stack(0, obj), compare: [Vocalisations, Dialogue, Objects]),
        sim_ai::case!(0x210020, "a speaker is taken off its list and its block forgets it", seed: speaker_listed, args: Args::none().with_stack(0, obj), compare: [Vocalisations, Dialogue, Objects]),
        sim_ai::case!(0x210020, "an object that is only spoken to, in the second list", seed: listener, args: Args::none().with_stack(0, obj), compare: [Vocalisations, Dialogue, Objects]),
        sim_ai::case!(0x210020, "no vocalisations", seed: on_with_object, args: Args::none().with_stack(0, obj), compare: [Vocalisations, Dialogue, Objects]),
        sim_ai::case!(0x210130, "the first list's vocalisations are marked and dropped", seed: two_listed, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Vocalisations, Dialogue]),
        sim_ai::case!(0x210130, "an empty second list", seed: two_listed, args: Args::none().with_reg(Reg::Ecx, 1), compare: [Vocalisations, Dialogue]),
        sim_ai::case!(0x210180, "the gate set: both lists dropped and the words set", seed: gate_on, args: Args::none().with_stack(0, obj), compare: [Vocalisations, Dialogue]),
        sim_ai::case!(0x210180, "the gate clear: the words are left", seed: gate_off, args: Args::none().with_stack(0, obj), compare: [Vocalisations, Dialogue]),
        sim_ai::case!(0x2101d0, "an object of kind 7 fills the references its area's items name", seed: a_mover, args: Args::none().with_reg(Reg::Eax, ELEMENT).with_reg(Reg::Edx, obj), compare: [PathRefs]),
        sim_ai::case!(0x2101d0, "an object that is not a mover", seed: not_a_mover, args: Args::none().with_reg(Reg::Eax, ELEMENT).with_reg(Reg::Edx, obj), compare: [PathRefs]),
        sim_ai::case!(0x2101d0, "an area past the element's", seed: area_past, args: Args::none().with_reg(Reg::Eax, ELEMENT).with_reg(Reg::Edx, obj), compare: [PathRefs]),
        sim_ai::case!(0x210280, "no element: every reference is freed", seed: stale_no_element, args: Args::none(), compare: [PathRefs]),
        sim_ai::case!(0x210280, "an element and no objects: every reference is freed", seed: stale, args: Args::none(), compare: [PathRefs]),
        sim_ai::case!(0x210310, "no element", seed: no_element_with_mover, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, obj), compare: [Ret]),
        sim_ai::case!(0x210310, "an object that is not a mover", seed: not_a_mover, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, obj), compare: [Ret]),
        sim_ai::case!(0x210310, "an item number of all ones", seed: a_mover, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Ecx, obj), compare: [Ret]),
        sim_ai::case!(0x210310, "an area past the element's", seed: area_past, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, obj), compare: [Ret]),
        sim_ai::case!(0x210310, "a mover whose model has no collision frame", seed: |f| mover_model(f, NONE), args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, obj), compare: [Ret, Raw, Objects]),
        sim_ai::case!(0x210310, "a mover with a collision model names reference 5", seed: framed_mover, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, obj), compare: [Ret, Raw, Objects]),
        sim_ai::case!(0x210310, "only the low byte selects the item after the sentinel check", seed: framed_mover, args: Args::none().with_reg(Reg::Eax, 0xffff_ff01).with_reg(Reg::Ecx, obj), compare: [Ret, Raw, Objects]),
        sim_ai::case!(0x210310, "an item past the last reference", seed: framed_mover, args: Args::none().with_reg(Reg::Eax, 2).with_reg(Reg::Ecx, obj), compare: [Ret, Raw, Objects]),
        sim_ai::case!(0x2103d0, "a mover is let go of by every reference", seed: held, args: Args::none().with_reg(Reg::Edx, obj), compare: [PathRefs]),
        sim_ai::case!(0x2103d0, "an object that is not a mover", seed: not_a_mover, args: Args::none().with_reg(Reg::Edx, obj), compare: [PathRefs]),
        sim_ai::case!(0x210420, "no object", seed: in_level, args: Args::none().with_reg(Reg::Ecx, u32::MAX).with_mem(Slot::Reg(Reg::Eax), &[0, 0, 0, 0]).with_mem(Slot::Reg(Reg::Esi), &vec3(P)).with_stack(0, 1), compare: [Ret, Mem]),
        sim_ai::case!(0x210420, "a mover with no reference for the item", seed: a_mover, args: Args::none().with_reg(Reg::Ecx, obj).with_mem(Slot::Reg(Reg::Eax), &[0, 0, 0, 0]).with_mem(Slot::Reg(Reg::Esi), &vec3(P)).with_stack(0, 1), compare: [Ret, Mem]),
        sim_ai::case!(0x2104b0, "the none reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 0xffff).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Stack(0), &vec3(P)), compare: [Ret, Mem]),
        sim_ai::case!(0x2104b0, "a free reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 1).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Stack(0), &vec3(P)), compare: [Ret, Mem]),
        sim_ai::case!(0x2104b0, "a frame past the object's", seed: carried_past, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Stack(0), &vec3(P)), compare: [Ret, Mem]),
        sim_ai::case!(0x2104b0, "a negative frame", seed: carried_negative, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Stack(0), &vec3(P)), compare: [Ret, Mem]),
        sim_ai::case!(0x2104b0, "a point carried out of the frame", seed: carried, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Stack(0), &vec3(P)), compare: [Ret, Mem]),
        sim_ai::case!(0x2104b0, "a point carried out, the axes swapped", seed: carried_swapped, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Stack(0), &vec3(P)), compare: [Ret, Mem]),
        sim_ai::case!(0x2105b0, "the none reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 0xffff).with_mem(Slot::Reg(Reg::Edi), &vec3(P)).with_mem(Slot::Reg(Reg::Esi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x2105b0, "a free reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 1).with_mem(Slot::Reg(Reg::Edi), &vec3(P)).with_mem(Slot::Reg(Reg::Esi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x2105b0, "a direction carried out of the frame", seed: carried, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &vec3(P)).with_mem(Slot::Reg(Reg::Esi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x2105b0, "a direction carried out, the axes swapped", seed: carried_swapped, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &vec3(P)).with_mem(Slot::Reg(Reg::Esi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210690, "the none reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 0xffff).with_mem(Slot::Reg(Reg::Esi), &vec3(P)).with_mem(Slot::Reg(Reg::Ebx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210690, "a free reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 1).with_mem(Slot::Reg(Reg::Esi), &vec3(P)).with_mem(Slot::Reg(Reg::Ebx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210690, "a point carried into the frame", seed: carried, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Esi), &vec3(P)).with_mem(Slot::Reg(Reg::Ebx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210690, "a point carried in, the axes swapped", seed: carried_swapped, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Esi), &vec3(P)).with_mem(Slot::Reg(Reg::Ebx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210770, "the none reference", seed: carried, args: Args::none().with_reg(Reg::Eax, 0xffff).with_mem(Slot::Reg(Reg::Ebx), &vec3(P)).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210770, "a frame past the object's", seed: carried_past, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ebx), &vec3(P)).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210770, "a direction carried into the frame", seed: carried, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ebx), &vec3(P)).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210770, "a direction carried in, the axes swapped", seed: carried_swapped, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ebx), &vec3(P)).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x210850, "a point in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Esi), &loc(P, -1)), compare: [Ret, Mem]),
        sim_ai::case!(0x210850, "a point carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Esi), &loc(P, 0)), compare: [Ret, Mem]),
        sim_ai::case!(0x210850, "a point whose frame refuses", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Esi), &loc(P, 1)), compare: [Ret, Mem]),
        sim_ai::case!(0x2108a0, "no element", seed: no_element, args: Args::none().with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x2108a0, "a sector the element has: the item's word", seed: in_level, args: Args::none().with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x2108a0, "a sector past the element's", seed: in_level, args: Args::none().with_stack(0, 3), compare: [Ret]),
        sim_ai::case!(0x2108a0, "a negative sector", seed: in_level, args: Args::none().with_stack(0, u32::MAX), compare: [Ret]),
        sim_ai::case!(0x210970, "two points in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, -1)).with_mem(Slot::Reg(Reg::Edi), &loc(Q, -1)), compare: [Ret]),
        sim_ai::case!(0x210970, "two points in one frame", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, 0)).with_mem(Slot::Reg(Reg::Edi), &loc(Q, 0)), compare: [Ret]),
        sim_ai::case!(0x210970, "two frames: both are carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, 0)).with_mem(Slot::Reg(Reg::Edi), &loc(Q, -1)), compare: [Ret]),
        sim_ai::case!(0x210a30, "two points in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, -1)).with_mem(Slot::Reg(Reg::Edi), &loc(Q, -1)), compare: [Ret]),
        sim_ai::case!(0x210a30, "two frames: both are carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, 0)).with_mem(Slot::Reg(Reg::Edi), &loc(Q, -1)), compare: [Ret]),
        // A squared X of 2^24 loses the two unit squares when added separately.
        sim_ai::case!(0x210a30, "same frame with different padding sums X, Z, Y", seed: carried, args: Args::none()
            .with_mem(Slot::Reg(Reg::Eax), &[0, 0, 0, 0x1234_0000])
            .with_mem(Slot::Reg(Reg::Edi), &[4096f32.to_bits(), 1f32.to_bits(), 1f32.to_bits(), 0xabcd_0000]), compare: [Ret, Mem]),
        sim_ai::case!(0x210a30, "translated frame to world sums Z, Y, X", seed: carried, args: Args::none()
            .with_mem(Slot::Reg(Reg::Eax), &loc([0.0; 3], 0))
            .with_mem(Slot::Reg(Reg::Edi), &loc([4107.0, 21.0, 31.0], -1)), compare: [Ret, Mem]),
        sim_ai::case!(0x210ac0, "the first point in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, -1)).with_mem(Slot::Reg(Reg::Edi), &vec3(Q)), compare: [Ret]),
        sim_ai::case!(0x210ac0, "the first point carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, 0)).with_mem(Slot::Reg(Reg::Edi), &vec3(Q)), compare: [Ret]),
        sim_ai::case!(0x210b60, "the first point in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, -1)).with_mem(Slot::Reg(Reg::Edi), &vec3(Q)), compare: [Ret]),
        sim_ai::case!(0x210b60, "the first point carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, 0)).with_mem(Slot::Reg(Reg::Edi), &vec3(Q)), compare: [Ret]),
        sim_ai::case!(0x210be0, "two points in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &loc(P, -1)).with_mem(Slot::Reg(Reg::Ebx), &loc(Q, -1)).with_mem(Slot::Reg(Reg::Eax), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x210be0, "two points in one frame: the difference is carried as a direction", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &loc(P, 0)).with_mem(Slot::Reg(Reg::Ebx), &loc(Q, 0)).with_mem(Slot::Reg(Reg::Eax), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x210be0, "two frames: both are carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &loc(P, 0)).with_mem(Slot::Reg(Reg::Ebx), &loc(Q, -1)).with_mem(Slot::Reg(Reg::Eax), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x210c90, "the first point in the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, -1)).with_mem(Slot::Reg(Reg::Ebx), &vec3(Q)).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x210c90, "the first point carried into the world", seed: carried, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &loc(P, 0)).with_mem(Slot::Reg(Reg::Ebx), &vec3(Q)).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x210d10, "the first row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d10, "the second row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 1).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d10, "the third row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 1).with_stack(0, 0).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d10, "the last row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 2).with_stack(0, 1).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d60, "the first row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d60, "the second row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 1).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d60, "the third row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 1).with_stack(0, 0).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x210d60, "the last row", seed: in_level, args: Args::none().with_reg(Reg::Ecx, 2).with_stack(0, 1).with_mem(Slot::Reg(Reg::Eax), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &vec3(P)), compare: [Mem]),
        sim_ai::case!(0x271e50, "an entry below its parent rises to the root", seed: heap_four, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Edx, 4), compare: [Raw]),
        sim_ai::case!(0x271e50, "an entry above its parent stays", seed: heap_ordered, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Edx, 4), compare: [Raw]),
        sim_ai::case!(0x271e50, "the root", seed: heap_one, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Edx, 1), compare: [Raw]),
        sim_ai::case!(0x271e50, "negative keys", seed: heap_negative_keys, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Edx, 4), compare: [Raw]),
        sim_ai::case!(0x271ef0, "a heavy root sinks", seed: heap_heavy_root, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Ecx, 1), compare: [Raw]),
        sim_ai::case!(0x271ef0, "equal children: the first is taken", seed: heap_tie, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Ecx, 1), compare: [Raw]),
        sim_ai::case!(0x271ef0, "a root below its children stays", seed: heap_light_root, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Ecx, 1), compare: [Raw]),
        sim_ai::case!(0x271ef0, "a heap of one", seed: heap_one, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Ecx, 1), compare: [Raw]),
        sim_ai::case!(0x271ef0, "negative keys", seed: heap_negative_keys, args: Args::none().with_reg(Reg::Eax, STATE).with_reg(Reg::Ecx, 1), compare: [Raw]),
        sim_ai::case!(0x271fd0, "a new entry rises to the root", seed: heap_four, args: Args::none().with_reg(Reg::Eax, STATE).with_stack(0, 6).with_stack(1, 1), compare: [Raw]),
        sim_ai::case!(0x271fd0, "a new entry that stays at the end", seed: heap_four, args: Args::none().with_reg(Reg::Eax, STATE).with_stack(0, 6).with_stack(1, 20), compare: [Raw]),
        sim_ai::case!(0x271fd0, "the first entry of an empty heap", seed: heap_empty, args: Args::none().with_reg(Reg::Eax, STATE).with_stack(0, 6).with_stack(1, 20), compare: [Raw]),
        sim_ai::case!(0x271fd0, "a full heap takes nothing", seed: heap_full, args: Args::none().with_reg(Reg::Eax, STATE).with_stack(0, 6).with_stack(1, 1), compare: [Raw]),
    ]
}

/// `on`, an object and no vocalisations.
fn on_with_object(f: &mut Fixture) {
    on(f);
    seed::object(f, 0, 0);
}

/// `no_element`, with stale references.
fn stale_no_element(f: &mut Fixture) {
    no_element(f);
    for entry in [3, 5] {
        f.ai.path_refs.set_object(entry, 0x1234_5678);
    }
}

/// `no_element`, and a mover.
fn no_element_with_mover(f: &mut Fixture) {
    no_element(f);
    mover(f);
}

fn heap_empty(f: &mut Fixture) {
    heap(f, &[]);
}
