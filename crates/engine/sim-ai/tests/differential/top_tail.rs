//! Differential cases for `top_tail`: the notice entries `1ca130` to `1cabc0`.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};

const NONE: u32 = u32::MAX;

fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

/// AI on and a biped (type 0) with no actor.
fn biped(f: &mut Fixture) {
    on(f);
    let o = seed::object(f, 0, 0);
    seed::set_u32(f, o, 0x12c, NONE);
}

/// AI on and a biped whose last notice was value 5 at tick 0.
fn noticed(f: &mut Fixture) {
    biped(f);
    let o = f.objects.handle_at(0).expect("seeded");
    seed::set_i16(f, o, 0x13a, 5);
}

/// AI on and a vehicle (type 1) with one biped child.
fn vehicle(f: &mut Fixture) {
    on(f);
    let v = seed::object(f, 1, 0);
    let c = seed::object(f, 0, 0);
    seed::set_u32(f, v, 0x12c, NONE);
    seed::set_u32(f, c, 0x12c, NONE);
    seed::set_u32(f, v, 0x10, c.raw());
    seed::set_u32(f, c, 0xc, NONE);
}

fn first_object() -> u32 {
    seed::object(&mut Fixture::new(), 0, 0).raw()
}

/// A biped (the first object) whose parent is an object of kind `KIND` with no parent, the biped
/// attached to it (flags bit 26) when `ATTACHED`.
fn parented<const KIND: u8, const ATTACHED: bool>(f: &mut Fixture) {
    let o = seed::object(f, 0, 0);
    let parent = seed::object(f, KIND, 0);
    seed::set_u32(f, o, 0x4, if ATTACHED { 1 << 26 } else { 0 });
    seed::set_u32(f, o, 0x14, parent.raw());
}

fn one_entry(f: &mut Fixture, kind: i16, count: i16, x: f32, tick: i32) {
    on(f);
    let mut ring = f.ai.globals.noise_ring();
    ring[0..2].copy_from_slice(&kind.to_le_bytes());
    ring[2..4].copy_from_slice(&1i16.to_le_bytes());
    ring[4..6].copy_from_slice(&count.to_le_bytes());
    ring[8..12].copy_from_slice(&x.to_le_bytes());
    ring[0x14..0x18].copy_from_slice(&tick.to_le_bytes());
    f.ai.globals.set_noise_ring(ring);
    f.ai.globals.set_noise_head(0);
    f.ai.globals.set_noise_tail(1);
}

fn noise(kind: u32, weight: u32, x: f32) -> Args {
    Args::none()
        .with_stack(0, first_object())
        .with_mem(Slot::Stack(1), &[x.to_bits(), 0, 0])
        .with_stack(2, kind)
        .with_stack(3, weight)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let value = |v: u32, w: u32| Args::none().with_reg(Reg::Edi, first_object()).with_reg(Reg::Edx, v).with_reg(Reg::Ebx, w);
    vec![
        sim_ai::case!(0x1ca130, "AI off", seed: |f| { seed::object(f, 0, 0); }, args: value(3, 1), compare: [Objects]),
        sim_ai::case!(0x1ca130, "no weight", seed: biped, args: value(3, 0), compare: [Objects]),
        sim_ai::case!(0x1ca130, "a value above the last", seed: biped, args: value(3, 1), compare: [Objects, Actors]),
        sim_ai::case!(0x1ca130, "a value at the last, inside the window", seed: noticed, args: value(5, 1), compare: [Objects]),
        sim_ai::case!(0x1ca130, "a vehicle tells its bipeds", seed: vehicle, args: value(3, 1), compare: [Objects, Actors]),
        sim_ai::case!(0x1ca260, "AI off", seed: |_| {}, args: Args::none().with_reg(Reg::Edx, 1).with_stack(0, 2).with_stack(1, 3).with_stack(2, 4), compare: [Actors]),
        sim_ai::case!(0x1ca290, "AI off", seed: |_| {}, args: Args::none().with_reg(Reg::Esi, NONE).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x1ca690, "AI off", seed: |f| { seed::object(f, 0, 0); }, args: noise(3, 2, 0.0), compare: [Globals]),
        sim_ai::case!(0x1ca690, "no weight", seed: biped, args: noise(3, 0, 0.0), compare: [Globals]),
        sim_ai::case!(0x1ca690, "a first noise makes an entry", seed: biped, args: noise(3, 2, 1.5), compare: [Globals, Actors]),
        sim_ai::case!(0x1ca690, "a near repeat is averaged in", seed: |f| { biped(f); one_entry(f, 3, 1, 0.0, 0) }, args: noise(3, 2, 0.5), compare: [Globals]),
        sim_ai::case!(0x1ca690, "another kind makes another entry", seed: |f| { biped(f); one_entry(f, 4, 1, 0.0, 0) }, args: noise(3, 2, 0.0), compare: [Globals]),
        sim_ai::case!(0x1ca9f0, "AI off", seed: |_| {}, args: Args::none().with_stack(0, 1).with_stack(1, 2), compare: [Actors]),
        sim_ai::case!(0x1caa10, "an object with no parent is itself", seed: |f| { seed::object(f, 0, 0); }, args: Args::none().with_reg(Reg::Esi, first_object()), compare: [Ret]),
        sim_ai::case!(0x1caa10, "a biped attached to a vehicle rides the vehicle", seed: parented::<1, true>, args: Args::none().with_reg(Reg::Esi, first_object()), compare: [Ret]),
        sim_ai::case!(0x1caa10, "a biped attached to a biped is itself", seed: parented::<0, true>, args: Args::none().with_reg(Reg::Esi, first_object()), compare: [Ret]),
        sim_ai::case!(0x1caa10, "a biped not attached to its vehicle is itself", seed: parented::<1, false>, args: Args::none().with_reg(Reg::Esi, first_object()), compare: [Ret]),
        sim_ai::case!(0x1caa40, "an object of another type, its own position", seed: |f| { let o = seed::object(f, 6, 0); seed::set_u32(f, o, 0xb4, NONE); }, args: Args::none().with_reg(Reg::Eax, first_object()).with_mem(Slot::Reg(Reg::Esi), &[0, 0, 0]), compare: [Mem]),
        sim_ai::case!(0x1caae0, "the first buffer", seed: |_| {}, args: Args::none(), compare: [Ret]),
        sim_ai::case!(0x1cab80, "a buffer nothing holds", seed: |_| {}, args: Args::none().with_reg(Reg::Edx, 0), compare: []),
        sim_ai::case!(0x1cabc0, "the debug label (a named gap)", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(0), &[0, 0, 0]).with_stack(1, 0).with_stack(2, 0), compare: []),
    ]
}
