//! Differential cases for `firing_positions::eval` (`26c120` to `26d570`).

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::PropRef;

use crate::seed::{self, CHAR, NONE};

/// An actor in slot 0 with no unit.
fn bare(f: &mut Fixture) {
    seed::actor(f, NONE, CHAR);
}

/// An actor in slot 0 whose unit is a biped (kind 0).
fn biped(f: &mut Fixture) {
    let unit = seed::object(f, 0, 0);
    seed::actor(f, unit.raw(), CHAR);
}

/// An actor in slot 0 whose unit is a vehicle (kind 1).
fn vehicle(f: &mut Fixture) {
    let unit = seed::object(f, 1, 0);
    seed::actor(f, unit.raw(), CHAR);
}

/// A prop reference in slot 0 of kind 0 to no object.
fn reference(f: &mut Fixture) {
    f.ai.prop_refs.alloc(PropRef::default()).expect("room");
}

/// One object of kind 1.
fn one_object(f: &mut Fixture) {
    seed::object(f, 1, 0);
}

/// One object of kind 0.
fn one_biped(f: &mut Fixture) {
    seed::object(f, 0, 0);
}

fn nothing(_: &mut Fixture) {}

fn fl(v: f32) -> u32 {
    v.to_bits()
}

/// Two walkable triangles share link 4, the diagonal from (20, 20) to (-20, -20).
/// Each sector walks its links counterclockwise. The four outer edges stop a ray.
fn trace_level(f: &mut Fixture) {
    const BSP: u32 = RAW_BASE;
    const WORLD: u32 = RAW_BASE + 0x100;
    const SECTORS: u32 = RAW_BASE + 0x200;
    const LINKS: u32 = RAW_BASE + 0x300;
    const VERTICES: u32 = RAW_BASE + 0x400;
    const END: u16 = u16::MAX;
    let mut put = |at, words: &[u32]| {
        f.raw.push((at, words.iter().flat_map(|w| w.to_le_bytes()).collect()));
    };
    put(0x004e_0348, &[BSP]);
    put(BSP + 0xc4, &[1, WORLD]);
    let mut world = [0; 24];
    world[..4].copy_from_slice(&[2, SECTORS, 5, LINKS]);
    world[10..12].copy_from_slice(&[4, VERTICES]);
    put(WORLD, &world);
    put(SECTORS, &[0xffff_0001, 0, 0xffff_0001, 2]);
    let corners = [-20.0, -20.0, 0.0, 20.0, -20.0, 0.0, 20.0, 20.0, 0.0, -20.0, 20.0, 0.0];
    put(VERTICES, &corners.map(fl));
    // Vertices, flags and hint, next links for each side, adjacent sectors.
    let links = [
        [0, 1, 0x80, END, 1, END, 0, END],
        [1, 2, 0x80, END, 4, END, 0, END],
        [2, 3, 0x80, END, 3, END, 1, END],
        [3, 0, 0x80, END, 4, END, 1, END],
        [2, 0, 0, END, 0, 2, 0, 1],
    ];
    f.raw.push((LINKS, links.into_iter().flatten().flat_map(u16::to_le_bytes).collect()));
}

fn trace_args(start: [f32; 2], end: [f32; 2], sector: u32) -> Args {
    Args::none()
        .with_reg(Reg::Edi, sector)
        .with_mem(Slot::Reg(Reg::Ecx), &[fl(start[0]), fl(start[1]), fl(3.0)])
        .with_mem(Slot::Reg(Reg::Edx), &[fl(end[0]), fl(end[1]), fl(-20.0)])
        .with_mem(Slot::Reg(Reg::Ebx), &[0xcafe_babe, 0xdead_beef])
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let point = [fl(1.0), fl(2.0), fl(3.0)];
    let plane = [fl(0.0), fl(0.0), fl(1.0), fl(2.0)];
    vec![
        sim_ai::case!(0x26c120, "an actor with no unit can report", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26c120, "a vehicle's actor can report", seed: vehicle, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26c120, "a biped's actor asks 26be60", seed: biped, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26c240, "no actor behind the object: its place is made", seed: one_object, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Reg(Reg::Eax), &[0; 27]), compare: [Mem]),
        sim_ai::case!(0x26c2d0, "a reference of kind 0 takes the cast down from its point", seed: reference, args: Args::none().with_reg(Reg::Eax, 0), compare: [PropRefs, Props]),
        sim_ai::case!(0x26c380, "a ray above the limit is none", seed: nothing, args: Args::none().with_stack(5, fl(-1.0)), compare: [Ret]),
        sim_ai::case!(0x26c380, "a ray that starts after the limit is none", seed: nothing, args: Args::none().with_stack(4, fl(1.0)), compare: [Ret]),
        sim_ai::case!(0x26c4e0, "a point to itself keeps its raw direction", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &point).with_mem(Slot::Reg(Reg::Ecx), &point).with_mem(Slot::Reg(Reg::Esi), &[0; 9]), compare: [Ret, Mem]),
        sim_ai::case!(0x26cbe0, "a point to itself is clear at once", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &point).with_mem(Slot::Reg(Reg::Ecx), &point), compare: [Ret]),
        sim_ai::case!(0x26d0e0, "a position is cast down", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &point).with_mem(Slot::Reg(Reg::Edx), &[0; 4]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d100, "no out point: the sector only", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[fl(0.0), fl(0.0), fl(1.0)]).with_mem(Slot::Stack(0), &point), compare: [Ret]),
        sim_ai::case!(0x26d290, "a point to itself is clear with the word", seed: nothing, args: Args::none().with_reg(Reg::Edi, 7).with_mem(Slot::Reg(Reg::Ecx), &point).with_mem(Slot::Reg(Reg::Edx), &point).with_mem(Slot::Reg(Reg::Ebx), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d290, "a short XY step keeps all of EDI despite the Z difference", seed: nothing, args: trace_args([4.0, -4.0], [3.99995, -4.0], 0xabcd_1234), compare: [Ret, Mem]),
        sim_ai::case!(0x26d290, "a trace ending before the diagonal writes sector zero", seed: trace_level, args: trace_args([4.0, -4.0], [0.0, -4.0], 0), compare: [Ret, Mem, Raw]),
        sim_ai::case!(0x26d290, "crossing the diagonal writes sector one", seed: trace_level, args: trace_args([4.0, -4.0], [-12.0, -4.0], 0), compare: [Ret, Mem, Raw]),
        sim_ai::case!(0x26d290, "crossing south from sector one writes sector zero", seed: trace_level, args: trace_args([4.0, 12.0], [4.0, -4.0], 1), compare: [Ret, Mem, Raw]),
        sim_ai::case!(0x26d290, "the far wall stops the trace and preserves the output", seed: trace_level, args: trace_args([4.0, -4.0], [-24.0, -4.0], 0), compare: [Ret, Mem, Raw]),
        sim_ai::case!(0x26d370, "a ray down to the plane", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &plane).with_mem(Slot::Reg(Reg::Edx), &[fl(0.0), fl(0.0), fl(-1.0)]).with_mem(Slot::Reg(Reg::Esi), &[fl(0.0), fl(0.0), fl(5.0)]).with_mem(Slot::Stack(0), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d370, "a ray along the plane is none", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &plane).with_mem(Slot::Reg(Reg::Edx), &[fl(1.0), fl(0.0), fl(0.0)]).with_mem(Slot::Reg(Reg::Esi), &[fl(0.0), fl(0.0), fl(5.0)]).with_mem(Slot::Stack(0), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d3f0, "an object with no cluster makes no set", seed: one_object, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26d500, "a unit whose definition has no block makes no set", seed: one_biped, args: Args::none().with_reg(Reg::Edx, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26d570, "an object with no cluster makes no set", seed: one_object, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, FiringSets]),
    ]
}
