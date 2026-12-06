//! Differential cases for `props::first`: the table roots `25e430` to `25f7b0`. They are not entries,
//! so the harness counts them; each passes a context block and candidates (`0x78` bytes each) by pointer.

use sim_ai::case::{Case, Cmp};
use sim_ai::entry::{Args, Slot};

use crate::seed::{self, NONE};

/// A context block of `0x6a0` bytes with the words `(offset, value)` set.
fn context(words: &[(usize, u32)]) -> Vec<u32> {
    let mut w = vec![0u32; 0x6a0 / 4];
    for &(at, v) in words {
        w[at / 4] = v;
    }
    w
}

/// Two candidates (the second all zero) with the words `(offset, value)` set in the first.
fn candidates(words: &[(usize, u32)]) -> Vec<u32> {
    let mut w = vec![0u32; 0xf0 / 4];
    for &(at, v) in words {
        w[at / 4] = v;
    }
    w
}

fn call(ctx: &[(usize, u32)], n: u32, elems: &[(usize, u32)]) -> Args {
    Args::none()
        .with_stack(0, 0)
        .with_mem(Slot::Stack(1), &context(ctx))
        .with_stack(2, n)
        .with_mem(Slot::Stack(3), &candidates(elems))
}

/// An actor in slot 0 with no unit, no weapon and no target.
fn bare(f: &mut sim_ai::case::Fixture) {
    let h = seed::actor(f, NONE, seed::CHAR);
    f.ai.actors.get_mut(h).expect("live").set_o26c(NONE);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let f = f32::to_bits;
    // Word 0x4c is the live byte.
    let live = (0x4c, 1u32);
    vec![
        sim_ai::case!(0x25e430, "a context without +0x55", seed: |_| {}, args: call(&[], 2, &[live]), compare: [Mem]),
        sim_ai::case!(0x25e780, "no candidates", seed: |_| {}, args: call(&[(0x684, 3)], 0, &[live]), compare: [Mem]),
        sim_ai::case!(0x25e780, "a live candidate under the reach", seed: |_| {}, args: call(&[(0x684, 3), (0x688, 30)], 1, &[live, (0x28, f(50.0)), (0x2c, f(50.0))]), compare: [Mem]),
        sim_ai::case!(0x25e800, "no flags", seed: |_| {}, args: call(&[(0x18, f(10.0))], 1, &[live, (0x18, f(2.0))]), compare: [Mem]),
        sim_ai::case!(0x25eb00, "no plane", seed: |_| {}, args: call(&[], 1, &[live]), compare: [Mem]),
        sim_ai::case!(0x25eb00, "a plane and a vector", seed: |_| {}, args: call(&[(0x618, 1), (0x54, 1), (0x668, 1), (0x66c, f(1.0))], 1, &[live, (0x34, f(1.0)), (0x54, f(2.0))]), compare: [Mem]),
        sim_ai::case!(0x25eb70, "inside the first reach", seed: |_| {}, args: call(&[(0x8, f(5.0)), (0x18, f(20.0))], 1, &[live, (0x18, f(1.0))]), compare: [Mem]),
        sim_ai::case!(0x25eb70, "between the reaches with a plane", seed: |_| {}, args: call(&[(0x8, f(5.0)), (0x18, f(20.0)), (0x618, 1), (0xc, f(1.0)), (0x10, f(4.0))], 1, &[live, (0x18, f(7.0)), (0x30, f(9.0))]), compare: [Mem]),
        sim_ai::case!(0x25ec90, "a reach", seed: |_| {}, args: call(&[(0x18, f(10.0))], 1, &[live, (0x18, f(4.0))]), compare: [Mem]),
        sim_ai::case!(0x25ec90, "a word that differs", seed: |_| {}, args: call(&[(0x68c, 1), (0x68e, 7)], 1, &[live, (0x4, 0x0001_0000)]), compare: [Mem]),
        sim_ai::case!(0x25ed60, "a distance", seed: |_| {}, args: call(&[], 1, &[live, (0x28, f(10.0))]), compare: [Mem]),
        sim_ai::case!(0x25edd0, "no plane", seed: |_| {}, args: call(&[], 1, &[live]), compare: [Mem]),
        sim_ai::case!(0x25edd0, "under a half", seed: |_| {}, args: call(&[(0x618, 1), (0x61c, f(10.0))], 1, &[live, (0x2c, f(1.0))]), compare: [Mem]),
        sim_ai::case!(0x25eea0, "no weapon and no target", seed: bare, args: call(&[], 1, &[live]), compare: [Mem]),
        sim_ai::case!(0x25f290, "a context with +0x5b", seed: |_| {}, args: call(&[(0x5b, 1)], 1, &[live]), compare: [Mem]),
        sim_ai::case!(0x25f7b0, "kind 5 and a view too far for the line", seed: bare, args: Args::none().with_stack(0, 0).with_mem(Slot::Stack(1), &context(&[(0x0, 5)])).with_mem(Slot::Stack(2), &candidates(&[(0x18, f(9.0))])), compare: [Mem]),
    ]
}
