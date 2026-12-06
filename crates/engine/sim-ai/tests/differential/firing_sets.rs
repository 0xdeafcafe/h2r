//! Differential cases for `firing_positions::sets` (`26d9c0` to `26e370`).

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::FiringSet;

use crate::seed::{self, CHAR, NONE};

const OBJECT: u32 = 0x1234_5678;

/// A firing set in slot 0 with `edit` run on its bytes.
fn set_with(f: &mut Fixture, edit: impl FnOnce(&mut [u8])) {
    let h = f.ai.firing_sets.alloc(FiringSet::default()).expect("room");
    edit(&mut f.ai.firing_sets.get_mut(h).expect("live").bytes);
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// The handle the seeded set has.
fn set_handle() -> u32 {
    let mut f = Fixture::new();
    set_with(&mut f, |_| {});
    f.ai.firing_sets.handle_at(0).expect("seeded").raw()
}

/// A set made for `OBJECT`, kind 0, one actor holding it.
fn for_object(f: &mut Fixture) {
    set_with(f, |b| {
        put16(b, 2, 0);
        put32(b, 4, OBJECT);
        put16(b, 0xa, 1);
    });
}

/// A set that has the position at index 3 and holds four.
fn with_position(f: &mut Fixture) {
    set_with(f, |b| {
        put16(b, 8, 4);
        put32(b, 0x40, 1 << 3);
    });
}

/// A set whose cached answer is true and good for ever.
fn cached_true(f: &mut Fixture) {
    set_with(f, |b| {
        b[0x38] = 1;
        put32(b, 0x3c, i32::MAX as u32);
    });
}

/// A set whose cached answer is false and good for ever.
fn cached_false(f: &mut Fixture) {
    set_with(f, |b| put32(b, 0x3c, i32::MAX as u32));
}

/// A set with no object, whose cache has run out.
fn expired(f: &mut Fixture) {
    set_with(f, |b| {
        b[0x38] = 1;
        put32(b, 4, NONE);
        put32(b, 0x3c, i32::MIN as u32);
    });
}

/// A set of kind 0 and an actor in slot 0 that holds it, as one of two holders.
fn actor_holding(f: &mut Fixture) {
    seed::actor(f, NONE, CHAR);
    set_with(f, |b| put16(b, 0xa, 2));
    let set = f.ai.firing_sets.handle_at(0).expect("seeded").raw();
    let a = f.ai.actors.get_mut(f.ai.actors.handle_at(0).expect("seeded")).expect("live");
    a.set_o3f4(set);
    a.set_o3f8(5);
    a.set_o26c(NONE);
}

/// `actor_holding`, the set held by the actor alone.
fn actor_holding_alone(f: &mut Fixture) {
    actor_holding(f);
    let h = f.ai.firing_sets.handle_at(0).expect("seeded");
    put16(&mut f.ai.firing_sets.get_mut(h).expect("live").bytes, 0xa, 1);
}

/// An actor in slot 0 with a position (`+0x3f8`) and a target (`+0x26c`), holding no set.
fn actor_targeting(f: &mut Fixture) {
    seed::actor(f, NONE, CHAR);
    let a = f.ai.actors.get_mut(f.ai.actors.handle_at(0).expect("seeded")).expect("live");
    a.set_o3f4(NONE);
    a.set_o3f8(5);
    a.set_o26c(7);
}

/// An actor in slot 0 with no position.
fn actor_without_position(f: &mut Fixture) {
    seed::actor(f, NONE, CHAR);
    let a = f.ai.actors.get_mut(f.ai.actors.handle_at(0).expect("seeded")).expect("live");
    a.set_o3f4(NONE);
    a.set_o3f8(NONE);
    a.set_o26c(NONE);
}

/// A set of kind 0.
fn kind_0(f: &mut Fixture) {
    set_with(f, |_| {});
}

/// A set of kind 1 and nothing else.
fn kind_1(f: &mut Fixture) {
    set_with(f, |b| put16(b, 2, 1));
}

/// Two sets made for `OBJECT` and one for another object.
fn three_sets(f: &mut Fixture) {
    for object in [OBJECT, 0x1111, OBJECT] {
        set_with(f, |b| put32(b, 4, object));
    }
}

fn point() -> [u32; 4] {
    [0.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits(), NONE]
}

fn view_words(edit: impl FnOnce(&mut [u8])) -> Vec<u32> {
    let mut bytes = vec![0u8; 0x6c];
    edit(&mut bytes);
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().expect("four bytes"))).collect()
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let set = set_handle();
    vec![
        sim_ai::case!(0x26d9c0, "an index below zero", seed: kind_0, args: Args::none().with_reg(Reg::Eax, set).with_reg(Reg::Ecx, 0xffff).with_mem(Slot::Reg(Reg::Edx), &point()).with_stack(0, 0).with_stack(1, 0).with_stack(2, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26d9c0, "an index of 32", seed: kind_0, args: Args::none().with_reg(Reg::Eax, set).with_reg(Reg::Ecx, 0x20).with_mem(Slot::Reg(Reg::Edx), &point()).with_stack(0, 0).with_stack(1, 0).with_stack(2, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26d9c0, "a position the set has", seed: with_position, args: Args::none().with_reg(Reg::Eax, set).with_reg(Reg::Ecx, 3).with_mem(Slot::Reg(Reg::Edx), &point()).with_stack(0, 1).with_stack(1, 7).with_stack(2, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26db50, "a set made for the object", seed: for_object, args: Args::none().with_stack(0, OBJECT).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x26db50, "another kind", seed: for_object, args: Args::none().with_stack(0, OBJECT).with_stack(1, 1), compare: [Ret]),
        sim_ai::case!(0x26db50, "another object", seed: for_object, args: Args::none().with_stack(0, 0x99).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x26dc20, "one of two holders lets go", seed: actor_holding, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors, FiringSets]),
        sim_ai::case!(0x26dc20, "the last holder lets go: the set is freed", seed: actor_holding_alone, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors, FiringSets, Valid]),
        sim_ai::case!(0x26dc90, "a cached true", seed: cached_true, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26dc90, "a cached false", seed: cached_false, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26dc90, "an expired cache, no object", seed: expired, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26dde0, "no position", seed: actor_without_position, args: Args::none().with_stack(0, 0), compare: [Actors, FiringSets]),
        sim_ai::case!(0x26dde0, "a target: the position goes", seed: actor_targeting, args: Args::none().with_stack(0, 0), compare: [Actors, FiringSets]),
        sim_ai::case!(0x26df40, "no object", seed: actor_without_position, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, NONE).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x26e030, "an index past the count", seed: with_position, args: Args::none().with_stack(0, 4), compare: [Ret]),
        sim_ai::case!(0x26e030, "a negative index", seed: with_position, args: Args::none().with_stack(0, 0xffff), compare: [Ret]),
        sim_ai::case!(0x26e030, "an index whose bit is clear", seed: with_position, args: Args::none().with_stack(0, 2), compare: [Ret]),
        sim_ai::case!(0x26e090, "an object with no kinds asked for", seed: |f| { seed::object(f, 0, 0); }, args: Args::none().with_stack(0, 0).with_stack(2, 0).with_stack(3, 2).with_mem(Slot::Stack(1), &[0; 56]), compare: [Ret, Mem]),
        sim_ai::case!(0x26e090, "kinds taken", seed: |f| { seed::object(f, 0, 0); }, args: Args::none().with_stack(0, 0).with_stack(3, 2).with_mem(Slot::Stack(1), &[0; 56]).with_mem(Slot::Stack(2), &[0; 2]), compare: [Ret, Mem]),
        sim_ai::case!(0x26e180, "a set of kind 0", seed: kind_0, args: Args::none().with_reg(Reg::Eax, set).with_stack(0, 1).with_stack(1, 0).with_mem(Slot::Reg(Reg::Ecx), &view_words(|_| {})).with_mem(Slot::Stack(2), &[0; 8]).with_mem(Slot::Stack(3), &[0; 1]), compare: [Ret, Mem]),
        sim_ai::case!(0x26e180, "a view with no heading", seed: kind_1, args: Args::none().with_reg(Reg::Eax, set).with_stack(0, 1).with_stack(1, 0).with_mem(Slot::Reg(Reg::Ecx), &view_words(|_| {})).with_mem(Slot::Stack(2), &[0; 8]).with_mem(Slot::Stack(3), &[0; 1]), compare: [Ret, Mem]),
        sim_ai::case!(0x26e180, "a mode that is none of 1 to 3", seed: kind_1, args: Args::none().with_reg(Reg::Eax, set).with_stack(0, 5).with_stack(1, 0).with_mem(Slot::Reg(Reg::Ecx), &view_words(|b| b[0x48..0x4c].copy_from_slice(&1.0f32.to_le_bytes()))).with_mem(Slot::Stack(2), &[0; 8]).with_mem(Slot::Stack(3), &[0; 1]), compare: [Ret, Mem]),
        sim_ai::case!(0x26e370, "the sets of one object forget it", seed: three_sets, args: Args::none().with_reg(Reg::Ebx, OBJECT), compare: [FiringSets]),
        sim_ai::case!(0x26e370, "no set of the object", seed: three_sets, args: Args::none().with_reg(Reg::Ebx, 0x77), compare: [FiringSets]),
    ]
}
