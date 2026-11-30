//! Differential cases for `path::build` (`26f150` to `270640`, less the head's two).
//!
//! The functions that read the globals' table (`[0x4e034c]`) get one seeded in guest memory; the pickers get one
//! actor whose character is none, where retail finds no movement block and answers no before it asks `b8d30`;
//! the gatherers get a room of none; the path state is the guest's own, seeded whole with no hash entry.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Actor;

/// `[0x4e034c]`: the globals; its table is `[+0xcc]` with `[+0xc8]` rows.
const TABLE_AT: u32 = 0x004e_034c;
const GLOBALS: u32 = RAW_BASE;
const TABLE: u32 = RAW_BASE + 0x100;
const STATE: u32 = RAW_BASE + 0x10000;
const STATE_BYTES: usize = 0x14200;
const NONE: u32 = u32::MAX;

fn put_f32(bytes: &mut [u8], at: usize, v: f32) {
    bytes[at..at + 4].copy_from_slice(&v.to_bits().to_le_bytes());
}

/// The table: six rows; kind 1's limit is 2, its band 1; kinds 0 and 1 of the high flags take `[-1, 2]`, of the low `[0, 1.5]`.
fn with_table(f: &mut Fixture) {
    let mut g = vec![0u8; 0xd0];
    g[0xc8..0xcc].copy_from_slice(&6u32.to_le_bytes());
    g[0xcc..0xd0].copy_from_slice(&TABLE.to_le_bytes());
    f.raw.push((GLOBALS, g));
    f.raw.push((TABLE_AT, GLOBALS.to_le_bytes().to_vec()));
    let mut t = vec![0u8; 0x200];
    put_f32(&mut t, 0x80 + 4, 2.0);
    put_f32(&mut t, 0x98 + 4, 1.0);
    for kind in 0..3 {
        put_f32(&mut t, 0xb0 + 8 * kind, -1.0);
        put_f32(&mut t, 0xb4 + 8 * kind, 2.0);
    }
    for kind in 0..2 {
        put_f32(&mut t, 0xe0 + 8 * kind, 0.0);
        put_f32(&mut t, 0xe4 + 8 * kind, 1.5);
    }
    f.raw.push((TABLE, t));
}

fn bare(_: &mut Fixture) {}

/// One actor with no character and no unit.
fn lone(f: &mut Fixture) {
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_character(NONE);
    a.set_unit(NONE);
}

/// The path state, awake with no record and no hash entry.
fn state(f: &mut Fixture) {
    let mut b = vec![0u8; STATE_BYTES];
    for i in 0..4096 {
        b[0x120b6 + 2 * i..0x120b8 + 2 * i].copy_from_slice(&0xffffu16.to_le_bytes());
    }
    f.raw.push((STATE, b));
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// A record of 28 words with the plane at `+0x3c` and the segment `(origin, dir, len)`.
fn record(plane: [f32; 3], origin: [f32; 3], dir: [f32; 3], len: f32) -> Vec<u32> {
    let mut w = vec![0u32; 28];
    for i in 0..3 {
        w[0x3c / 4 + i] = f(plane[i]);
        w[0x54 / 4 + i] = f(dir[i]);
        w[0x60 / 4 + i] = f(origin[i]);
    }
    w[0x6c / 4] = f(len);
    w
}

fn v3(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let up = record([0.0, 0.0, 1.0], [0.0; 3], [1.0, 0.0, 0.0], 10.0);
    let along = record([0.0, 0.0, 1.0], [0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 0.0);
    let reach = |p2z: f32| {
        Args::none()
            .with_reg(Reg::Eax, 1)
            .with_reg(Reg::Ebx, 0)
            .with_mem(Slot::Reg(Reg::Ecx), &v3([0.0; 3]))
            .with_mem(Slot::Stack(0), &v3([0.0, 0.0, p2z]))
            .with_stack(1, 0)
    };
    let band = |flags: u32, az: f32, bz: f32| {
        Args::none()
            .with_mem(Slot::Reg(Reg::Ecx), &[0, flags])
            .with_mem(Slot::Reg(Reg::Ebx), &v3([0.0, 0.0, az]))
            .with_mem(Slot::Stack(0), &v3([0.0, 0.0, bz]))
    };
    let gather = |room: u32| Args::none().with_reg(Reg::Eax, room).with_stack(0, NONE).with_mem(Slot::Stack(1), &[0; 28]).with_stack(2, 0);
    let pick = || {
        Args::none()
            .with_reg(Reg::Eax, 0)
            .with_stack(0, 0)
            .with_stack(1, f(1.0))
            .with_mem(Slot::Stack(2), &[0; 28])
            .with_stack(3, 0)
    };
    let pick_ebx = || {
        Args::none()
            .with_reg(Reg::Eax, 0)
            .with_reg(Reg::Ebx, 0)
            .with_stack(0, 0)
            .with_stack(1, f(1.0))
            .with_mem(Slot::Stack(2), &[0; 28])
    };
    let segment = |r: &[u32], at: [f32; 3]| {
        Args::none()
            .with_mem(Slot::Reg(Reg::Eax), r)
            .with_mem(Slot::Reg(Reg::Ecx), &[0; 3])
            .with_mem(Slot::Reg(Reg::Edx), &v3(at))
            .with_stack(0, f(1.0))
    };
    let frame = |extra: Args| extra.with_reg(Reg::Edx, 1).with_reg(Reg::Ecx, 2);
    vec![
        // The rise 2 is over the kind's band 1: no, with no call to the reach test.
        sim_ai::case!(0x26f150, "a rise over the band", seed: with_table, args: reach(2.0), compare: [Ret, Mem]),
        sim_ai::case!(0x26f150, "no rise: the reach test decides", seed: with_table, args: reach(0.0), compare: [Ret, Mem]),
        sim_ai::case!(0x26f290, "a kind's limit", seed: with_table, args: Args::none().with_reg(Reg::Ecx, 1), compare: [Ret]),
        sim_ai::case!(0x26f290, "a kind past the table", seed: with_table, args: Args::none().with_reg(Reg::Ecx, 6), compare: [Ret]),
        sim_ai::case!(0x26f290, "no globals", seed: bare, args: Args::none().with_reg(Reg::Ecx, 1), compare: [Ret]),
        sim_ai::case!(0x26f2d0, "in the band", seed: with_table, args: band(1 << 11, 5.0, 4.0), compare: [Ret]),
        sim_ai::case!(0x26f2d0, "out of the band", seed: with_table, args: band(1 << 11, 5.0, 1.0), compare: [Ret]),
        sim_ai::case!(0x26f2d0, "no flag", seed: with_table, args: band(0, 5.0, 4.0), compare: [Ret]),
        sim_ai::case!(0x26f360, "in the low band", seed: with_table, args: band(1, 5.0, 4.0), compare: [Ret]),
        sim_ai::case!(0x26f360, "out of the low band", seed: with_table, args: band(1, 5.0, 1.0), compare: [Ret]),
        sim_ai::case!(0x26f8f0, "a plane facing up", seed: bare, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &up), compare: [Ret]),
        sim_ai::case!(
            0x26f8f0,
            "a plane facing across",
            seed: bare,
            args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &record([1.0, 0.0, 0.0], [0.0; 3], [0.0; 3], 0.0)),
            compare: [Ret]
        ),
        sim_ai::case!(0x26f930, "no room, no flags", seed: bare, args: gather(0), compare: [Ret, Mem]),
        sim_ai::case!(0x26fbf0, "no room, no flags", seed: bare, args: gather(0), compare: [Ret, Mem]),
        sim_ai::case!(0x26fe20, "no room, no flags", seed: bare, args: gather(0), compare: [Ret, Mem]),
        sim_ai::case!(0x26f990, "an actor with no movement block", seed: lone, args: pick(), compare: [Ret, Mem]),
        sim_ai::case!(0x26fc80, "an actor with no movement block", seed: lone, args: pick_ebx(), compare: [Ret, Mem]),
        sim_ai::case!(0x26fe90, "an actor with no movement block", seed: lone, args: pick_ebx(), compare: [Ret, Mem]),
        sim_ai::case!(0x270130, "the point is clamped along the segment", seed: bare, args: segment(&up, [4.0, 2.0, 0.0]), compare: [Ret, Mem]),
        sim_ai::case!(0x270130, "before the start, a step in", seed: bare, args: segment(&up, [-3.0, 2.0, 0.0]), compare: [Ret, Mem]),
        sim_ai::case!(0x270130, "a segment with no length", seed: bare, args: segment(&along, [4.0, 0.0, 0.0]), compare: [Ret, Mem]),
        sim_ai::case!(
            0x270240,
            "a unit with no node",
            seed: bare,
            args: frame(
                Args::none()
                    .with_mem(Slot::Reg(Reg::Esi), &[0; 3])
                    .with_stack(0, NONE)
                    .with_mem(Slot::Stack(1), &[0, 0x3f80_0000, 0])
                    .with_mem(Slot::Stack(2), &[0; 13])
            ),
            compare: [Ret, Mem]
        ),
        sim_ai::case!(
            0x2702a0,
            "an actor whose unit has no node",
            seed: lone,
            args: Args::none()
                .with_reg(Reg::Eax, 0)
                .with_stack(0, 1)
                .with_stack(1, 2)
                .with_stack(2, 3)
                .with_stack(3, 4)
                .with_mem(Slot::Stack(4), &[0; 3])
                .with_mem(Slot::Stack(5), &[0, 0x3f80_0000, 0])
                .with_stack(6, 0)
                .with_stack(7, 0)
                .with_stack(8, 0)
                .with_stack(9, 0),
            compare: [Ret, Mem]
        ),
        sim_ai::case!(
            0x270590,
            "a leg's first record",
            seed: bare,
            args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[1, 2, 3, 4]).with_mem(Slot::Reg(Reg::Ecx), &[0; 10]).with_stack(0, 0x55),
            compare: [Mem]
        ),
        sim_ai::case!(
            0x2705c0,
            "a leg's second record",
            seed: bare,
            args: {
                let mut a = Args::none()
                    .with_mem(Slot::Reg(Reg::Eax), &[0; 18])
                    .with_mem(Slot::Reg(Reg::Ecx), &[7, 8, 9])
                    .with_stack(0, 0x66)
                    .with_stack(1, f(3.5))
                    .with_stack(2, 9);
                a.xmm0 = f(2.5);
                a
            },
            compare: [Mem]
        ),
        sim_ai::case!(
            0x270600,
            "a key whose entry's bit is set",
            seed: bare,
            args: Args::none().with_reg(Reg::Ebx, 92).with_mem(Slot::Reg(Reg::Edx), &[0x0003_0004, 0xffff, 90, 0xffff, 91, 0xffff, 92]),
            compare: [Ret]
        ),
        sim_ai::case!(
            0x270600,
            "a key whose entry's bit is clear",
            seed: bare,
            args: Args::none().with_reg(Reg::Ebx, 91).with_mem(Slot::Reg(Reg::Edx), &[0x0003_0004, 0xffff, 90, 0xffff, 91, 0xffff, 92]),
            compare: [Ret]
        ),
        sim_ai::case!(
            0x270640,
            "a state with no record for the sector",
            seed: state,
            args: Args::none()
                .with_reg(Reg::Eax, STATE)
                .with_mem(Slot::Stack(0), &[0, 0, 0, 0])
                .with_stack(1, 3)
                .with_mem(Slot::Stack(2), &[0])
                .with_mem(Slot::Stack(3), &[0; 4]),
            compare: [Ret, Mem, Raw]
        ),
    ]
}
