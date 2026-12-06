use super::*;
use crate::function_eval::constant::{BYTE, ZERO};
use guest_layout::memory::FlatMemory;
use crate::particle_emission::constant;

const CW: u16 = 0x027f;
const MXCSR: u32 = 0x1f80;
const TAG_TABLE: u32 = 0x004c_0000;
const TAG_DATA: u32 = 0x004c_0100;
const EVENTS: u32 = 0x004c_0200;
const SYSTEMS: u32 = 0x004c_0300;
const EMITTER_DEFS: u32 = 0x004c_1000;
const EMITTER_ARRAY: u32 = 0x004c_2000;
const PARTICLE_ARRAY: u32 = 0x004c_3000;
const SYSTEM: u32 = 0x004c_4000;
const LOCATION: u32 = 0x004c_4100;
const STATE: u32 = 0x004c_4200;
const DRAW: u32 = 0x004c_4300;
const DEF: u32 = 0x004c_4400;
const BLOBS: u32 = 0x004c_6000;
const DEFAULT: u32 = 0x004c_9000;
const HEADERS: u32 = 0x004c_a000;
const CLOCK_RECORD: u32 = 0x004c_a100;
const RECORD_TABLE: u32 = 0x004c_b000;

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// A property of input `input`, the identity mapped to `lo..hi`.
fn property(m: &mut FlatMemory, at: u32, input: i16, lo: f32, hi: f32) {
    let blob = BLOBS + (at & 0xfff) * 0x10;
    m.set_u16(at, input as u16).unwrap();
    m.set_u16(at + 2, 0).unwrap();
    m.set_u16(at + 4, 0).unwrap();
    m.set_u16(at + 6, u16::MAX).unwrap();
    m.set_u32(at + 8, 1).unwrap();
    m.set_u32(at + 0xc, blob).unwrap();
    m.set_u8(blob, 0).unwrap();
    m.set_u8(blob + 1, 0).unwrap();
    m.set_u32(blob + 4, f(lo)).unwrap();
    m.set_u32(blob + 8, f(hi)).unwrap();
}

fn emitter_def(i: u32) -> u32 {
    EMITTER_DEFS + 0xb8 * i
}

fn particle_at(i: u32) -> u32 {
    PARTICLE_ARRAY + 0x40 * i
}

/// One particle: index `i`, the next `next`, its life and age.
fn particle(m: &mut FlatMemory, i: u32, next: u32, life: f32, age: f32) {
    let p = particle_at(i);
    m.set_u32(p + 4, next).unwrap();
    m.set_u32(p + 8, f(life)).unwrap();
    m.set_u32(p + 0x10, f(age)).unwrap();
    m.set_u32(p + 0x14, 0x0002_0001 + i).unwrap();
    m.set_u32(p + 0x18, 0x0004_0003).unwrap();
    for c in 0..3 {
        m.set_u32(p + 0x1c + 4 * c, f(10.0 * i as f32 + c as f32)).unwrap();
        m.set_u32(p + 0x28 + 4 * c, f(1.0 - c as f32)).unwrap();
    }
    m.set_u32(p + 0x3c, 0x00aa_bb00 | i).unwrap();
}

/// An `effe` system of two emitters: emitter 0 holds particles 3 then 1
/// (size and alpha per particle: the age and the life), emitter 1 holds
/// particle 2 (size per emitter: the system's `+4`). The definition the
/// callback draws reads inputs 0 to 2.
fn world() -> FlatMemory {
    let mut m = FlatMemory::new(0x0041_0000, 0x0012_0000);
    for (at, v) in [(ONE, 1.0), (ZERO, 0.0), (BYTE, 0.5), (constant::WORD, 1.0 / 65535.0)] {
        m.set_u32(at, f(v)).unwrap();
    }
    m.set_u32(0x0046_86cc, DEFAULT).unwrap();
    for i in 1..4 {
        m.set_u32(DEFAULT + 4 * i, f(1.0)).unwrap();
    }
    // The tag: entry 2, an effect whose event 1 holds the systems.
    m.set_u32(TAGS, TAG_TABLE).unwrap();
    m.set_u32(TAG_TABLE + 0x20, EFFE).unwrap();
    m.set_u32(TAG_TABLE + 0x28, TAG_DATA).unwrap();
    m.set_u32(TAG_DATA + 0x18, EVENTS).unwrap();
    m.set_u32(EVENTS + 0x38 + 0x34, SYSTEMS).unwrap();
    m.set_u32(SYSTEM + 0x10, 0x1234_0002).unwrap();
    m.set_u32(SYSTEM + 0x14, 1).unwrap();
    m.set_u16(SYSTEM + 0xe, 1).unwrap();
    m.set_u32(SYSTEM + 4, f(0.75)).unwrap();
    let def = SYSTEMS + 0x38;
    m.set_u32(def + 0x34, EMITTER_DEFS).unwrap();
    for i in 0..2 {
        let e = emitter_def(i);
        m.set_u32(e + 0x58 + 8, 0).unwrap();
        m.set_u32(e + 0x58 + 0xc, BLOBS + 0x800).unwrap();
        property(&mut m, e + 0x68, 0, 0.0, 1.0);
    }
    property(&mut m, emitter_def(0) + 0x48, 1, 0.0, 2.0);
    m.set_u32(emitter_def(0) + 0xb4, 0x3).unwrap();
    property(&mut m, emitter_def(1) + 0x48, 4, 0.0, 4.0);
    m.set_u32(emitter_def(1) + 0xb0, 4).unwrap();
    m.set_u32(emitter_def(1) + 0xb4, 0x13).unwrap();
    // The instances: location -> emitter 5 -> emitter 2.
    m.set_u32(EMITTERS, HEADERS).unwrap();
    m.set_u32(HEADERS + 0x44, EMITTER_ARRAY).unwrap();
    m.set_u32(PARTICLES, HEADERS + 0x80).unwrap();
    m.set_u32(HEADERS + 0x80 + 0x44, PARTICLE_ARRAY).unwrap();
    m.set_u32(LOCATION + 4, 0x0001_0005).unwrap();
    let e5 = EMITTER_ARRAY + 0x4c * 5;
    let e2 = EMITTER_ARRAY + 0x4c * 2;
    m.set_u32(e5 + 4, 3).unwrap();
    m.set_u32(e5 + 8, 2).unwrap();
    m.set_u32(e2 + 4, 0x0007_0002).unwrap();
    m.set_u32(e2 + 8, u32::MAX).unwrap();
    particle(&mut m, 3, 1, 0.25, 0.5);
    particle(&mut m, 1, u32::MAX, 0.5, 0.25);
    particle(&mut m, 2, u32::MAX, 1.0, 1.5);
    m.set_u32(DRAW, DEF).unwrap();
    m.set_u32(DEF + 0x98, 0x7).unwrap();
    m
}

fn call() -> Call {
    Call { system: SYSTEM, location: LOCATION, callback: pe::ENTRY, draw: DRAW, state: STATE }
}

fn written(w: &Walk, at: u32) -> Option<u32> {
    let b: Option<Vec<u8>> = (0..4).map(|i| w.writes.get(&(at + i)).copied()).collect();
    b.map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn v3(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

/// Emitter 5's record: matrix `+0x10` (nine words), origin `+0x34`.
fn frame(m: &mut FlatMemory, at: u32, matrix: [f32; 9], origin: [f32; 3]) {
    for (i, v) in matrix.iter().enumerate() {
        m.set_u32(at + 0x10 + 4 * i as u32, f(*v)).unwrap();
    }
    for (i, v) in origin.iter().enumerate() {
        m.set_u32(at + 0x34 + 4 * i as u32, f(*v)).unwrap();
    }
}

const QUARTER_TURN: [f32; 9] = [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

#[test]
fn a_local_space_system_moves_each_particle_into_its_emitters_frame() {
    // `0x001758b2` on: x' = m3 y + m0 x + m6 z, y' = m1 x + m7 z + m4 y,
    // z' = x m2 + z m8 + m5 y; the origin is added to the position only.
    let mut m = world();
    m.set_u16(SYSTEMS + 0x38 + 0xc, 1).unwrap();
    frame(&mut m, EMITTER_ARRAY + 0x4c * 5, QUARTER_TURN, [100.0, 200.0, 300.0]);
    frame(&mut m, EMITTER_ARRAY + 0x4c * 2, IDENTITY, [0.0, 0.0, 0.0]);
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    // Particle 3: position (30, 31, 32), axis (1, 0, -1).
    assert_eq!(w.emitted[0].particle, particle_at(3));
    assert_eq!(w.emitted[0].position, v3([69.0, 230.0, 332.0]));
    assert_eq!(w.emitted[0].axis, v3([0.0, 1.0, -1.0]));
    // Particle 1, (10, 11, 12): (-11 + 100, 10 + 200, 12 + 300).
    assert_eq!(w.emitted[1].position, v3([89.0, 210.0, 312.0]));
    // Emitter 2's frame is the identity: particle 2 is as stored.
    assert_eq!(w.emitted[2].position, v3([20.0, 21.0, 22.0]));
    assert_eq!(w.emitted[2].axis, v3([1.0, 0.0, -1.0]));
}

#[test]
fn a_location_with_byte_2_turns_the_frame_by_the_views_basis() {
    // `0x00248450`'s flag: forward (0, 1, 0), up (0, 0, 1), their cross
    // product (c e - f b, f a - c d, b d - e a) = (-1, 0, 0). Identity
    // matrix, origin (1, 2, 3): the matrix becomes the basis, the origin
    // the row vector times it (-2, 1, 3) plus the view's (5, 6, 7).
    let mut m = world();
    m.set_u16(SYSTEMS + 0x38 + 0xc, 1).unwrap();
    m.set_u8(LOCATION + 2, 1).unwrap();
    for (at, v) in [
        (constant::CAMERA, [5.0, 6.0, 7.0]),
        (constant::FORWARD, [0.0, 1.0, 0.0]),
        (constant::UP, [0.0, 0.0, 1.0]),
    ] {
        for (i, c) in v.iter().enumerate() {
            m.set_u32(at + 4 * i as u32, f(*c)).unwrap();
        }
    }
    frame(&mut m, EMITTER_ARRAY + 0x4c * 5, IDENTITY, [1.0, 2.0, 3.0]);
    frame(&mut m, EMITTER_ARRAY + 0x4c * 2, IDENTITY, [1.0, 2.0, 3.0]);
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    // Particle 3 (30, 31, 32): (-31 + 3, 30 + 7, 32 + 10).
    assert_eq!(w.emitted[0].position, v3([-28.0, 37.0, 42.0]));
    assert_eq!(w.emitted[0].axis, v3([0.0, 1.0, -1.0]));
}

#[test]
fn particles_come_in_emitter_then_list_order_with_their_records() {
    let w = walk(&world(), call(), MXCSR, CW).unwrap();
    let order: Vec<u32> = w.emitted.iter().map(|e| e.particle).collect();
    assert_eq!(order, [particle_at(3), particle_at(1), particle_at(2)]);
    let e = &w.emitted[0];
    assert_eq!(e.position, [30.0, 31.0, 32.0].map(f));
    assert_eq!(e.axis, [1.0, 0.0, -1.0].map(f));
    assert_eq!((e.words, e.packed), (0x0002_0004, 0x00aa_bb03));
}

#[test]
fn size_and_tint_are_per_particle_or_per_emitter_by_its_bits() {
    let w = walk(&world(), call(), MXCSR, CW).unwrap();
    let size: Vec<u32> = w.emitted.iter().map(|e| e.size).collect();
    assert_eq!(size, [1.0, 0.5, 3.0].map(f), "the age times 2; then the system's +4 times 4");
    let alpha: Vec<u32> = w.emitted.iter().map(|e| e.tint[0]).collect();
    assert_eq!(alpha, [0.25, 0.5, 1.0].map(f), "each particle's life");
    assert!(w.emitted.iter().all(|e| e.tint[1..] == [f(1.0); 3]), "the default white");
}

#[test]
fn the_block_takes_the_records_and_the_callbacks_inputs() {
    let w = walk(&world(), call(), MXCSR, CW).unwrap();
    assert_eq!(written(&w, STATE + 0x48), Some(SYSTEM));
    assert_eq!(written(&w, STATE + 0x4c), Some(LOCATION));
    assert_eq!(written(&w, STATE + 0x50), Some(particle_at(2)), "the last particle");
    assert_eq!(written(&w, STATE + 0x10), Some(f(0.75)), "input 4: the system's +4");
    assert_eq!(written(&w, STATE + 0x44), Some(0x17), "the emitter's 0x13 and the callback's input 2");
    let e = &w.emitted[2];
    assert_eq!(e.inputs[..2], [f(1.0), f(1.5)], "life and age");
    assert_eq!(e.inputs[2], f(3.0 * (1.0f32 / 65535.0)), "the callback's input 2: the word at +0x14");
}

#[test]
fn the_particle_models_callback_caches_its_own_mask_and_hands_the_part_lane() {
    // `0x00224fd0` caches the model's `+0xd8` where `0x00224550` caches
    // `+0x98`: the same walk, the mask moved.
    let base = walk(&world(), call(), MXCSR, CW).unwrap();
    let mut m = world();
    m.set_u32(DEF + 0x98, 0).unwrap();
    m.set_u32(DEF + 0xd8, 0x7).unwrap();
    let model = Call { callback: MODEL_ENTRY, ..call() };
    let w = walk(&m, model, MXCSR, CW).unwrap();
    let inputs = |w: &Walk| w.emitted.iter().map(|e| e.inputs).collect::<Vec<_>>();
    assert_eq!(inputs(&w), inputs(&base));
    assert_eq!(w.writes, base.writes);
    assert!(w.emitted.iter().all(|e| e.lane == 4), "the particle's +0x1a word");
    // The particle callback with the same definition reads its own +0x98.
    assert_ne!(inputs(&walk(&m, call(), MXCSR, CW).unwrap()), inputs(&base));
}

#[test]
fn a_cached_input_is_read_not_made_again() {
    let mut m = world();
    m.set_u32(STATE + 0x48, SYSTEM).unwrap();
    m.set_u32(STATE + 0x44, 0x10).unwrap();
    m.set_u32(STATE + 0x10, f(0.25)).unwrap();
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    assert_eq!(w.emitted[2].size, f(1.0), "the cached input 4");

    // A new system clears it.
    m.set_u32(STATE + 0x48, 0).unwrap();
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    assert_eq!(w.emitted[2].size, f(3.0));
}

#[test]
fn the_system_and_location_inputs_read_their_records() {
    let mut m = world();
    m.set_u32(emitter_def(1) + 0xb4, 0x1_0780).unwrap();
    m.set_u32(LOCATION + 0x1c, f(2.5)).unwrap();
    m.set_u8(LOCATION + 3, 4).unwrap();
    m.set_u32(constant::CLOCK, CLOCK_RECORD).unwrap();
    m.set_u32(CLOCK_RECORD + 4, f(0.5)).unwrap();
    m.set_u32(CLOCK_RECORD + 8, 6).unwrap();
    m.set_u32(SYSTEM + 0x18, 0x0009_0001).unwrap();
    m.set_u32(constant::RECORDS, RECORD_TABLE).unwrap();
    m.set_u32(RECORD_TABLE + 0x44, RECORD_TABLE + 0x100).unwrap();
    m.set_u32(RECORD_TABLE + 0x100 + 0x190 + 0x6c, f(7.0)).unwrap();
    m.set_u32(RECORD_TABLE + 0x100 + 0x190 + 0x70, f(8.0)).unwrap();
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    assert_eq!(written(&w, STATE + 0x1c), Some(f(2.5)), "input 7: the location's +0x1c");
    assert_eq!(written(&w, STATE + 0x20), Some(f(3.0)), "input 8: 6 ticks of 0.5");
    assert_eq!(written(&w, STATE + 0x24), Some(f(7.0)), "input 9");
    assert_eq!(written(&w, STATE + 0x28), Some(f(8.0)), "input 10");
    assert_eq!(written(&w, STATE + 0x40), Some(f(2.0)), "input 16: the location's byte 3 by BYTE");
}

#[test]
fn an_emitter_with_no_particle_is_passed_by_unevaluated() {
    let mut m = world();
    let e5 = EMITTER_ARRAY + 0x4c * 5;
    m.set_u32(e5 + 4, u32::MAX).unwrap();
    // Its size would fault.
    m.set_u32(emitter_def(0) + 0x48 + 0xc, 0x0100_0000).unwrap();
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    assert_eq!(w.emitted.len(), 1);
    assert_eq!(w.emitted[0].particle, particle_at(2));
}

#[test]
fn what_the_model_does_not_take_is_refused_by_name() {
    let refused = |m: &FlatMemory, c: Call| walk(m, c, MXCSR, CW).unwrap_err().name();

    let mut m = nested(PRT3);
    m.set_u32(TAG_TABLE + 0x40, EFFE).unwrap();
    assert_eq!(refused(&m, child()), "no_model", "the parent's particle tag is an effect");

    let mut m = nested(PRT3);
    m.set_u32(SINGLETONS[0].1, 0).unwrap();
    assert_eq!(refused(&m, child()), "singleton_vtable");

    let mut m = nested(PRT3);
    m.set_u32(CHILD + 0x48, CHILD).unwrap();
    assert_eq!(refused(&m, child()), "depth", "its own parent");

    let m = world();
    assert_eq!(refused(&m, Call { callback: 0x0022_43c0, ..call() }), "callback");

    let mut m = world();
    m.set_u32(particle_at(1) + 4, 3).unwrap();
    assert_eq!(refused(&m, call()), "unbounded", "a cycle");

    let mut m = world();
    m.set_u32(EMITTERS, 0x0100_0000).unwrap();
    assert_eq!(refused(&m, call()), "fault");
}

#[test]
fn a_system_with_no_emitter_walks_nothing() {
    let mut m = world();
    m.set_u32(LOCATION + 4, u32::MAX).unwrap();
    m.set_u16(SYSTEM + 0xc, 0x400).unwrap();
    let w = walk(&m, call(), MXCSR, CW).unwrap();
    assert!(w.emitted.is_empty(), "the scale is never asked for");
}

#[test]
fn the_call_reads_its_four_arguments() {
    let mut m = world();
    let esp = 0x004d_0000;
    for (i, v) in [SYSTEM, LOCATION, pe::ENTRY, DRAW].into_iter().enumerate() {
        m.set_u32(esp + 4 + 4 * i as u32, v).unwrap();
    }
    assert_eq!(Call::at(&m, esp, STATE).unwrap(), call());
}

const CHILD: u32 = 0x004c_4500;
const PARTICLE_DATA: u32 = 0x004c_4600;
const CHILD_SYSTEMS: u32 = 0x004c_4700;

/// [`world`]'s emitters and particles under a child system of `group`
/// (`prt3` or `PRTM`, tag entry 3): its parent is [`world`]'s system,
/// whose definition names the particle tag entry 4 (of `group`), whose
/// systems block holds the child's definition at index 1.
fn nested(group: u32) -> FlatMemory {
    let mut m = world();
    m.set_u32(TAG_TABLE + 0x30, group).unwrap();
    m.set_u32(TAG_TABLE + 0x40, group).unwrap();
    m.set_u32(TAG_TABLE + 0x48, PARTICLE_DATA).unwrap();
    m.set_u32(CHILD + 0x10, 0x5678_0003).unwrap();
    m.set_u16(CHILD + 0xe, 1).unwrap();
    m.set_u32(CHILD + 0x48, SYSTEM).unwrap();
    m.set_u32(CHILD + 4, f(0.75)).unwrap();
    m.set_u32(SYSTEMS + 0x38 + 4, 0x9abc_0004).unwrap();
    let block = if group == PRT3 { 0x88 } else { 0x7c };
    m.set_u32(PARTICLE_DATA + block, CHILD_SYSTEMS).unwrap();
    m.set_u32(CHILD_SYSTEMS + 0x38 + 0x34, EMITTER_DEFS).unwrap();
    // The parent's own systems no longer hold the emitters.
    m.set_u32(SYSTEMS + 0x38 + 0x34, 0x0100_0000).unwrap();
    for (_, object, vtable, _) in SINGLETONS {
        m.set_u32(object, vtable).unwrap();
    }
    m
}

fn child() -> Call {
    Call { system: CHILD, ..call() }
}

#[test]
fn a_child_system_walks_its_parents_particles_systems() {
    let plain = walk(&world(), call(), MXCSR, CW).unwrap();
    for (group, singleton) in [(PRT3, SINGLETONS[0].1), (PRTM, SINGLETONS[1].1)] {
        let w = walk(&nested(group), child(), MXCSR, CW).unwrap();
        let order: Vec<u32> = w.emitted.iter().map(|e| e.particle).collect();
        assert_eq!(order, [particle_at(3), particle_at(1), particle_at(2)], "{group:#x}");
        let sizes = |w: &Walk| w.emitted.iter().map(|e| e.size).collect::<Vec<_>>();
        assert_eq!(sizes(&w), sizes(&plain), "{group:#x}: the same emitters");
        assert_eq!(written(&w, STATE + 0x48), Some(CHILD));
        assert_eq!(written(&w, singleton + 4), Some(0x9abc_0004), "{group:#x}: the singleton takes the tag");
        assert_eq!(written(&w, singleton + 8), Some(PARTICLE_DATA), "and its data");
    }
}

#[test]
fn a_childs_child_goes_through_both_parents() {
    let mut m = nested(PRT3);
    // A grandchild of PRTM tag entry 5, its parent the child: the child's
    // definition names entry 5, whose model's systems hold it at 0.
    const GRANDCHILD: u32 = 0x004c_4800;
    const MODEL_DATA: u32 = 0x004c_4900;
    const MODEL_SYSTEMS: u32 = 0x004c_4a00;
    m.set_u32(TAG_TABLE + 0x50, PRTM).unwrap();
    m.set_u32(TAG_TABLE + 0x58, MODEL_DATA).unwrap();
    m.set_u32(GRANDCHILD + 0x10, 0x0001_0005).unwrap();
    m.set_u32(GRANDCHILD + 0x48, CHILD).unwrap();
    m.set_u32(CHILD_SYSTEMS + 0x38 + 4, 0x0002_0005).unwrap();
    m.set_u32(MODEL_DATA + 0x7c, MODEL_SYSTEMS).unwrap();
    m.set_u32(MODEL_SYSTEMS + 0x34, EMITTER_DEFS).unwrap();
    let w = walk(&m, Call { system: GRANDCHILD, ..call() }, MXCSR, CW).unwrap();
    assert_eq!(w.emitted.len(), 3);
    assert_eq!(written(&w, SINGLETONS[0].1 + 4), Some(0x9abc_0004), "the child's lookup");
    assert_eq!(written(&w, SINGLETONS[1].1 + 4), Some(0x0002_0005), "then the grandchild's");
    assert_eq!(written(&w, SINGLETONS[1].1 + 8), Some(MODEL_DATA));
}

const VIEWER_VALID: u32 = 0x004b_9ee9;
const VIEWER_INDEX: u32 = 0x004b_9eec;
const CLUSTER_RECORD: u32 = 0x004e_0350;
const CLUSTERS: u32 = 0x004c_d000;
const CLUSTER_TAG: u32 = 0x004c_d100;

/// The sizes the walk hands its callback, in order.
fn sizes(m: &FlatMemory) -> Vec<f32> {
    walk(m, call(), MXCSR, CW).unwrap().emitted.iter().map(|e| f32::from_bits(e.size)).collect()
}

/// A scaling system, a viewer in cluster 1 of two, whose tag's `+0x14` is `scale`.
fn viewed(scale: f32) -> FlatMemory {
    let mut m = world();
    m.set_u16(SYSTEM + 0xc, 0x400).unwrap();
    m.set_u8(VIEWER_VALID, 1).unwrap();
    m.set_u32(VIEWER_INDEX, 1).unwrap();
    m.set_u32(CLUSTER_RECORD, CLUSTERS).unwrap();
    m.set_u32(CLUSTERS + 8, 2).unwrap();
    m.set_u32(CLUSTERS + 0xc, CLUSTERS + 0x40).unwrap();
    m.set_u32(CLUSTERS + 0x40 + 8 + 4, 7).unwrap();
    m.set_u32(TAG_TABLE + 7 * 16 + 8, CLUSTER_TAG).unwrap();
    m.set_u32(CLUSTER_TAG + 0x14, f(scale)).unwrap();
    m
}

#[test]
fn a_scaling_system_takes_the_viewers_cluster_scale() {
    let plain = sizes(&world());
    let scaled = sizes(&viewed(2.5));
    assert_eq!(plain.len(), scaled.len());
    assert!(!plain.is_empty());
    for (a, b) in plain.iter().zip(&scaled) {
        // The emitter's property times the scale (`0x001757b0`'s mulss).
        assert_eq!(b.to_bits(), (a * 2.5).to_bits());
    }
}

#[test]
fn the_scale_is_one_with_no_viewer_and_the_cluster_word_is_signed() {
    let plain = sizes(&world());
    let mut m = viewed(2.5);
    m.set_u8(VIEWER_VALID, 0).unwrap();
    assert_eq!(sizes(&m), plain, "no viewer");
    let mut m = viewed(2.5);
    m.set_u32(VIEWER_INDEX, u32::MAX).unwrap();
    assert_eq!(sizes(&m), plain, "no cluster");
    // A negative word or one past the count has no handle: the tag data is
    // 0 and `+0x14` of it is read, which this memory does not map.
    for index in [0x8000, 2] {
        let mut m = viewed(2.5);
        m.set_u32(VIEWER_INDEX, index).unwrap();
        assert_eq!(walk(&m, call(), MXCSR, CW).unwrap_err().name(), "fault", "{index:#x}");
    }
}

/// [`world`] with emitter 0's list `n` particles long (indices 4 up, each
/// its own life and age), so the walk's per-particle reads dominate.
fn long(n: u32) -> FlatMemory {
    let mut m = world();
    let first = 4;
    m.set_u32(EMITTER_ARRAY + 0x4c * 5 + 4, first).unwrap();
    for i in first..first + n {
        let next = if i + 1 < first + n { i + 1 } else { u32::MAX };
        particle(&mut m, i, next, 0.1 * i as f32, 0.05 * i as f32);
    }
    m
}

/// Guest memory that counts the reads it answers.
struct Counting<'a>(&'a FlatMemory, std::cell::Cell<u64>);

impl GuestMemory for Counting<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
        self.1.set(self.1.get() + 1);
        self.0.read(addr, buf)
    }
    fn write(&mut self, _: u32, _: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
        unreachable!("the walk writes nothing")
    }
}

type WalkFn = fn(&dyn GuestMemory, Call, u32, u16) -> Result<Walk, Refused>;

/// The guest reads a walk over `m` makes.
fn reads(m: &FlatMemory, c: Call, f: WalkFn) -> u64 {
    let counting = Counting(m, std::cell::Cell::new(0));
    f(&counting, c, MXCSR, CW).unwrap();
    counting.1.get()
}

/// Each case the walk and the reference (the walk reading field by field)
/// agree on, result for result: the particles, the writes, or the refusal.
fn cases() -> Vec<(&'static str, FlatMemory, Call)> {
    let mut out = vec![("world", world(), call()), ("long", long(40), call())];
    let mut m = long(20);
    m.set_u16(SYSTEMS + 0x38 + 0xc, 1).unwrap();
    frame(&mut m, EMITTER_ARRAY + 0x4c * 5, QUARTER_TURN, [100.0, 200.0, 300.0]);
    frame(&mut m, EMITTER_ARRAY + 0x4c * 2, IDENTITY, [1.0, 2.0, 3.0]);
    out.push(("local", m.clone(), call()));
    m.set_u8(LOCATION + 2, 1).unwrap();
    for (at, v) in [(constant::CAMERA, [5.0, 6.0, 7.0]), (constant::FORWARD, [0.0, 1.0, 0.0]), (constant::UP, [0.0, 0.0, 1.0])] {
        for (i, c) in v.iter().enumerate() {
            m.set_u32(at + 4 * i as u32, f(*c)).unwrap();
        }
    }
    out.push(("view_turned", m, call()));
    let mut m = long(10);
    m.set_u32(DEF + 0xd8, 0x7).unwrap();
    out.push(("model", m, Call { callback: MODEL_ENTRY, ..call() }));
    out.push(("prt3_child", nested(PRT3), child()));
    out.push(("prtm_child", nested(PRTM), child()));
    out.push(("viewed", viewed(2.5), call()));
    let mut m = long(8);
    m.set_u32(STATE + 0x48, SYSTEM).unwrap();
    m.set_u32(STATE + 0x44, 0x10).unwrap();
    m.set_u32(STATE + 0x10, f(0.25)).unwrap();
    out.push(("cached", m, call()));
    // The block over words the walk would otherwise read once: a particle
    // record, the arrays' headers, an emitter's +0xb0, the draw.
    for (name, state) in [
        ("block_on_a_record", particle_at(5) + 0x10),
        ("block_on_the_headers", HEADERS + 0x20),
        ("block_on_the_particle_header", HEADERS + 0x80),
        ("block_on_an_emitters_bits", emitter_def(0) + 0x90),
        ("block_on_the_draw", DRAW - 0x10),
        ("block_on_the_definition", DEF + 0x60),
    ] {
        out.push((name, long(12), Call { state, ..call() }));
    }
    // A record whose last words are past the memory's end: the span
    // faults, and so does the guest's read of `+0x3c`.
    let mut m = world();
    let end = 0x0041_0000 + 0x0012_0000;
    m.set_u32(HEADERS + 0x80 + 0x44, end - 0x38 - 3 * 0x40).unwrap();
    out.push(("record_past_the_end", m, call()));
    let mut m = world();
    m.set_u32(particle_at(1) + 4, 3).unwrap();
    out.push(("cycle", m, call()));
    let mut m = world();
    m.set_u32(EMITTERS, 0x0100_0000).unwrap();
    out.push(("emitters_fault", m, call()));
    let mut m = world();
    m.set_u32(PARTICLES, 0x0100_0000).unwrap();
    out.push(("particles_fault", m, call()));
    let mut m = world();
    m.set_u32(DRAW, 0x0100_0000).unwrap();
    out.push(("draw_fault", m, call()));
    let mut m = world();
    m.set_u32(emitter_def(0) + 0x48 + 0xc, 0x0100_0000).unwrap();
    out.push(("property_fault", m, call()));
    out
}

#[test]
fn the_walk_answers_as_the_field_by_field_reference_does() {
    for (name, m, c) in cases() {
        let new = walk(&m, c, MXCSR, CW);
        let old = reference::walk(&m, c, MXCSR, CW);
        assert_eq!(new, old, "{name}");
    }
}

#[test]
fn the_cases_walk_particles_and_refuse_where_they_should() {
    // The comparison is no stronger than its cases: these walk or refuse.
    let walked = |name: &str| {
        let (_, m, c) = cases().into_iter().find(|(n, ..)| *n == name).unwrap();
        walk(&m, c, MXCSR, CW).map(|w| w.emitted.len())
    };
    assert_eq!(walked("long"), Ok(41));
    assert_eq!(walked("view_turned"), Ok(21));
    assert_eq!(walked("block_on_a_record"), Ok(13));
    // Input 4 lands on `[draw]`: the definition no longer reads.
    assert_eq!(walked("block_on_the_draw").unwrap_err().name(), "fault");
    assert_eq!(walked("record_past_the_end").unwrap_err().name(), "fault");
    assert_eq!(walked("cycle").unwrap_err().name(), "unbounded");
}

#[test]
fn a_particle_costs_fewer_guest_reads_than_field_by_field() {
    // Per particle: the difference of two lengths over the particles added.
    let per = |f: WalkFn| (reads(&long(40), call(), f) - reads(&long(10), call(), f)) / 30;
    let (new, old) = (per(walk), per(reference::walk));
    eprintln!("guest reads a particle: {old} field by field, {new} read once");
    // What is left is the per-particle properties' tag reads and the
    // block's: the record, inputs and arrays are one read or none.
    assert!(new + 30 < old, "{new} against {old}");
}
