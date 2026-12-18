//! Differential cases for `friendly`. Seed the bipeds alongside the actors so
//! the lifted and typed reads of a clump mate see the same live object.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Clump};

/// Two actors in one clump, slot 0 and slot 1, each driving the unit in object slot 0 and 1; the
/// first is the one the checks run for. The team is none, so the players are not listed.
fn clump_mates(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let clump = f.ai.clumps.alloc(Clump::default()).expect("room");
    let first = f.ai.actors.alloc(Actor::default()).expect("room");
    let second = f.ai.actors.alloc(Actor::default()).expect("room");
    f.ai.clumps.get_mut(clump).expect("live").set_first_actor(first.raw());
    for (h, next) in [(first, second.raw()), (second, u32::MAX)] {
        let unit = seed::object(f, 0, 0);
        let a = f.ai.actors.get_mut(h).expect("live");
        a.set_clump(clump.raw());
        a.set_unit(unit.raw());
        a.set_next_in_clump(next);
        a.set_o26c(u32::MAX);
        a.set_prop_refs(u32::MAX);
        a.set_team(-1);
    }
}

/// One actor with no clump, no prop reference and no team: the list is empty.
fn lone_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let unit = seed::object(f, 0, 0);
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_unit(unit.raw());
    a.set_clump(u32::MAX);
    a.set_prop_refs(u32::MAX);
    a.set_team(-1);
    open_space(f);
}

fn open_space(f: &mut Fixture) {
    // The arc cases cast every step against the structure. Give the
    // lifted segment walk open space on both sides of one plane. A
    // zeroed node would follow its own index forever.
    use sim_collision::{layout, synth::{Builder, Portals, References, leaf}};
    let bsp = Builder {
        planes: vec![[0., 0., 1., 0.]],
        nodes: vec![(0, leaf(0), leaf(0))],
        leaves: vec![(0, 0, 0)],
        ..Default::default()
    };
    bsp.write(RAW_BASE, |at, bytes| f.raw.push((at, bytes.to_vec())));
    // The point locator and the segment query have separate pointers.
    const SEGMENT_BSP: u32 = 0x004e_0340;
    const STRUCTURE: u32 = RAW_BASE + 0x1000;
    const LEAVES: u32 = STRUCTURE + 0xc00;
    let portals = Portals { clusters: vec![Vec::new()], planes: bsp.planes, ..Default::default() };
    portals.write(STRUCTURE, |at, bytes| f.raw.push((at, bytes.to_vec())));
    f.ai.word_4686c4 = 0;
    f.raw.push((LEAVES, vec![0; 8]));
    for (ptr, value) in [
        (layout::STRUCTURE_BSP, RAW_BASE), (SEGMENT_BSP, RAW_BASE),
        (layout::ACTIVE_STRUCTURE, STRUCTURE), (STRUCTURE + 0x30, LEAVES),
    ] {
        f.raw.push((ptr, value.to_le_bytes().to_vec()));
    }
    // Both object chains in cluster zero terminate at NONE, even in an empty scene.
    let empty = References { clusters: vec![Vec::new()] };
    for (at, heads, array) in [
        (RAW_BASE + 0x2000, layout::COLLIDEABLE_HEADS, layout::COLLIDEABLE_ARRAY),
        (RAW_BASE + 0x3000, layout::OTHER_HEADS, layout::OTHER_ARRAY),
    ] {
        empty.write(at, at + 0x100, at + 0x200, |p, bytes| f.raw.push((p, bytes.to_vec())));
        f.raw.push((heads, at.to_le_bytes().to_vec()));
        f.raw.push((array, (at + 0x100).to_le_bytes().to_vec()));
    }
}

fn vec3(x: f32, y: f32, z: f32) -> [u32; 3] {
    [x.to_bits(), y.to_bits(), z.to_bits()]
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        // esi: the element (ten words, written); edi: the object; stack 0: the prop reference.
        sim_ai::case!(0x1c8940, "a candidate for an object", seed: lone_actor, args: Args::none().with_reg(Reg::Edi, 0).with_stack(0, u32::MAX).with_mem(Slot::Reg(Reg::Esi), &[0; 10]), compare: [Mem]),
        // stack 0: the actor; 1: the limit; 2: the output (two elements of ten words).
        sim_ai::case!(0x1c89b0, "friendlies of a lone actor", seed: lone_actor, args: Args::none().with_stack(0, 0).with_stack(1, 2).with_mem(Slot::Stack(2), &[0; 20]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c89b0, "friendlies from the clump, limit one", seed: clump_mates, args: Args::none().with_stack(0, 0).with_stack(1, 1).with_mem(Slot::Stack(2), &[0; 20]), compare: [Ret, Mem, Objects]),
        // eax: the direction; ecx: the actor; stack 0: the object to leave out, 1: the origin, 2: the tag out.
        sim_ai::case!(0x1c8d20, "ray past a lone actor", seed: lone_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, u32::MAX).with_mem(Slot::Reg(Reg::Eax), &vec3(0.0, 0.0, -1.0)).with_mem(Slot::Stack(1), &vec3(0.0, 0.0, 1.0)).with_mem(Slot::Stack(2), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c8d20, "ray past the clump mates", seed: clump_mates, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, u32::MAX).with_mem(Slot::Reg(Reg::Eax), &vec3(1.0, 0.0, 0.0)).with_mem(Slot::Stack(1), &vec3(0.0, 0.0, 1.0)).with_mem(Slot::Stack(2), &[0]), compare: [Ret, Mem, Objects]),
        // eax: the velocity; ecx: the actor; edx: the start; stack: time, gravity, the object to pass, the flag.
        sim_ai::case!(0x1c9290, "arc of a lone actor", seed: lone_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 1.0f32.to_bits()).with_stack(1, (-9.8f32).to_bits()).with_stack(2, u32::MAX).with_stack(3, 0).with_mem(Slot::Reg(Reg::Eax), &vec3(3.0, 0.0, 2.0)).with_mem(Slot::Reg(Reg::Edx), &vec3(0.0, 0.0, 1.0)), compare: [Ret, Mem]),
        sim_ai::case!(0x1c9290, "arc, flagged, short time", seed: lone_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0.1f32.to_bits()).with_stack(1, (-9.8f32).to_bits()).with_stack(2, u32::MAX).with_stack(3, 1).with_mem(Slot::Reg(Reg::Eax), &vec3(0.0, 3.0, 0.0)).with_mem(Slot::Reg(Reg::Edx), &vec3(1.0, 1.0, 1.0)), compare: [Ret, Mem]),
    ]
}
