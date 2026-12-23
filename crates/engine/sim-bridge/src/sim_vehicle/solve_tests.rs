//! The tread update `f1cd0`, the wheel update `f1f80` and the contact
//! solver `2056e0` ([`sim_objects::vehicle_physics`], through the entries
//! [`tread_entry`], [`wheel_entry`] and [`solve_entry`]) against the lifted
//! bodies on one memory (`crate::lifted_diff::check_balanced`; needs
//! `H2_XBE`, else each test passes without running). Every guest callee is
//! a stub, the CRT's `fmod` popping its two x87 operands and answering in
//! `st(0)`; the tread and wheel updates run the solver kernel on the typed
//! side and the lifted `2056e0` on the other, over the same stubs, and the
//! solver runs the contact forces the same way (the kernel against the
//! lifted `206090`, its callees stubbed as in `forces_tests`). Compared:
//! the callout log (registers, stack arguments, `fmod`'s x87 operands),
//! `eax` and the bytes popped, the lifted x87 stack back where it started,
//! and every byte the functions write: their locals and stack argument
//! slots, the solver's frame and the words pushed for it, the body, the
//! buffer and its contact blocks.
//!
//! The body, the definition, the buffer and the stack below the entry are
//! pseudo-random floats (zeros, signs and sizes chosen to reach the
//! branches); the words the functions branch or index on are set by the
//! case: the gear and engine bytes, the friction rows' flags, the contact
//! count, the contacts' mask bytes, the physics component and its rigid
//! body's virtual table, and the forces' words (`forces_tests`).
//!
//! Branches no seed reaches: the solver's mask loop stopping at `10000h`
//! contacts (a buffer holds far fewer), and `fmod`'s own classes (the stub
//! answers one value; the CRT is not ported here).

use super::forces_tests::{below_solve, forces_fill, forces_frame, forces_stubs, forces_world};
use super::physics_tests::{Rng, fill, put, putf, regs, world};
use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check_balanced};
use guest_layout::entry::{EntryFuture, Regs};
use sim_objects::vehicle_physics::{human_jeep, human_tank, solve};

const BODY: u32 = 0x0064_1000;
pub(super) const BUF: u32 = 0x0064_8000;
pub(super) const OBJECT: u32 = 0xe200_0001;
/// The buffer's contact set the solver and the wheels read: `+44` the
/// count, `+48` the friction rows.
pub(super) const SET: u32 = 0x0064_9800;
pub(super) const FRICTION_ROWS: u32 = 0x0064_9880;
/// The physics components' array, its data and the body's component (slot
/// 1), then the chain to the rigid body and its virtual table.
const COMPONENTS: u32 = 0x0064_9a00;
pub(super) const COMPONENT_DATA: u32 = 0x0064_9b00;
const HOLDER: u32 = 0x0064_9c80;
pub(super) const MOTION: u32 = 0x0064_9d00;
pub(super) const RIGID: u32 = 0x0064_9d80;
pub(super) const VTABLE: u32 = 0x0064_9dc0;
/// The rigid body's transform virtual: any address, a stub on both sides.
const TRANSFORM: u32 = 0x00ee_0000;
/// The solver's optional force and torque vectors.
pub(super) const FORCE: u32 = 0x0064_9e00;
pub(super) const TORQUE: u32 = 0x0064_9e10;
/// The contact blocks the types and the solver touch (`+b00` on).
pub(super) const BLOCKS: u32 = BUF + 0xb00;
pub(super) const BLOCKS_LEN: u32 = 0x400;

/// The solver's world on top of a type's: the component chain, the
/// constants, the contact set (`set`, at `[BUF + 4]` when `point_buffer`)
/// with `count` contacts and their mask bytes, the contact blocks, and the
/// contact forces' world (`forces_tests`; the case owns the set's first
/// words when `point_buffer`).
pub(super) fn solve_world(w: &mut Vec<(u32, Vec<u8>)>, rng: &mut Rng, set: u32, point_buffer: bool, count: u32) {
    const PICK: [f32; 6] = [0.01, 1.0, 100.0, 1.0e4, 3.0, 0.5];
    for at in [0x0045_e5d8u32, 0x0045_e5d4, 0x0044_56b4, 0x0044_56b8, 0x0045_dbd8] {
        putf(w, at, PICK[(rng.next() >> 7) as usize % PICK.len()]);
    }
    forces_fill(w, rng, set, point_buffer);
    put(w, BODY + 0xb4, 0xe5e5_0001);
    put(w, sim_objects::vehicle_gather::global::COMPONENTS, COMPONENTS);
    put(w, COMPONENTS + 0x44, COMPONENT_DATA);
    put(w, COMPONENT_DATA + 0xa0 + 0x70, HOLDER);
    put(w, HOLDER + 0x40, MOTION);
    put(w, MOTION + 0x3c, RIGID);
    put(w, RIGID, VTABLE);
    put(w, VTABLE + 0x34, TRANSFORM);
    fill(w, BLOCKS, BLOCKS_LEN, rng);
    if point_buffer {
        put(w, BUF + 4, set);
    }
    put(w, set + 0x44, count);
    put(w, set + 0x48, FRICTION_ROWS);
    for i in 0..4 {
        let at = BUF + 0xb90 + 0xd8 * i;
        let r = rng.next();
        w.push((at, vec![(r & 1) as u8, ((r >> 1) & 1) as u8]));
        put(w, FRICTION_ROWS + 0x4c * i + 4, [0, 4, 8, 0xc, 0x13, 0x2a][(r >> 4) as usize % 6]);
    }
    fill(w, FORCE, 0x20, rng);
    forces_world(w, rng, set, point_buffer);
}

/// The stack below `top` (a type's frame, or the entry), as random floats:
/// the solver reads what its stubbed callees would have written there.
pub(super) fn fill_stack(w: &mut Vec<(u32, Vec<u8>)>, rng: &mut Rng, top: u32) {
    let from = STACK - 0x400;
    fill(w, from, top - from, rng);
}

/// The solver's guest callees and the contact forces' (the forces run
/// as the kernel on the typed side, the lifted `206090` on the other), as
/// stubs.
pub(super) fn solve_stubs(seed: u32) -> Vec<Stub> {
    let mut stubs = vec![
        Stub::new(solve::callee::ROOT_VELOCITY, 1, 4, 0),
        Stub::new(TRANSFORM, 1, 4, 0),
        Stub::new(solve::callee::MATRIX_PRODUCT, 0, 0, 0x0070_0400),
        Stub::new(solve::callee::MATRIX_TRANSPOSE, 0, 0, 0x0070_0123),
        Stub::new(solve::callee::APPLY_IMPULSE, 1, 4, 0x0dd0_0001),
    ];
    stubs.extend(forces_stubs(seed));
    stubs
}

/// The solver's frame for an entry `ESP` of `entry`: its locals above the
/// three saved registers, `[a + c, a + d0)`.
fn solve_locals(entry: u32) -> (u32, u32) {
    let a = ((entry - 4) & !0xf) - 0xd0;
    (a + 0xc, 0xc4)
}

/// The CRT's `fmod`: pops its two operands, answers `st(0)`.
fn fmod_stub(seed: u32) -> Stub {
    let v = [0.25f32, -0.5, 0.0, 3.0][(seed >> 2) as usize % 4];
    Stub { st0: Some(f80_from_f32(v)), st_pops: 2, ..Stub::new(human_tank::callee::FMOD, 0, 0, 0x5555_00aa ^ seed) }
}

/// The engine, gear and after-step callees both types share.
fn type_stubs(seed: u32) -> Vec<Stub> {
    let power = [0.7f32, -1.25, 0.0, 2.5][seed as usize % 4];
    let fraction = [0.0f32, 0.5, -0.25, 2.0][(seed >> 3) as usize % 4];
    vec![
        Stub::new(human_tank::callee::ENGINE_LOAD, 1, 4, 0x1111_2222 ^ seed),
        Stub::new(human_tank::callee::ENGINE_GEARS, 3, 12, 0xabcd_0000 | (seed & 0xffff)),
        Stub { xmm0: power.to_bits(), ..Stub::new(human_tank::callee::GEAR_POWER, 0, 0, 0) },
        Stub { xmm0: fraction.to_bits(), ..Stub::new(human_tank::callee::SOLVER_FRACTION, 0, 0, 0) },
        Stub::new(human_tank::callee::CONTACT_SUMMARY, 0, 0, 0),
        Stub::new(human_tank::callee::AFTER_STEP, 0, 0, 0x7777_0000 | seed),
        fmod_stub(seed),
    ]
}

/// A type's world: `physics_tests::world`, the gear and engine bytes, the
/// contact count, the solver's world and the stack below `top`.
fn type_world(seed: u32, top: u32) -> (Vec<(u32, Vec<u8>)>, Rng) {
    let mut w = world(seed, 0x300);
    let mut rng = Rng(seed.wrapping_mul(0x27d4_eb2d) | 1);
    putf(&mut w, human_jeep::global::HALF, 0.5);
    let gear = [0xffu8, 0, 2, 0xfe][(rng.next() >> 3) as usize % 4];
    w.push((BODY + 0x38b, vec![gear]));
    let engine = [0u8, 1, 30, 200][(rng.next() >> 3) as usize % 4];
    w.push((BODY + 0x384, vec![engine]));
    solve_world(&mut w, &mut rng, SET, true, seed % 4);
    fill_stack(&mut w, &mut rng, top);
    (w, rng)
}

fn tread_fn(cx: Cx) -> EntryFuture {
    Box::pin(tread_entry(cx))
}

fn wheel_fn(cx: Cx) -> EntryFuture {
    Box::pin(wheel_entry(cx))
}

fn solve_fn(cx: Cx) -> EntryFuture {
    Box::pin(solve_entry(cx))
}

#[test]
fn the_typed_human_tank_matches_the_lifted_one() {
    for seed in 1..=400 {
        let a = STACK - human_tank::FRAME_BYTES;
        let (mut w, mut rng) = type_world(seed, STACK);
        // The locals hold whatever was there: random, on both sides.
        fill(&mut w, a + 0xc, 0x10, &mut rng);
        let solver = a - 0x18;
        forces_frame(&mut w, &mut rng, below_solve(solver));
        let (locals, len) = solve_locals(solver);
        let mut stubs = type_stubs(seed);
        stubs.extend(solve_stubs(seed));
        let case = Case {
            point: points::VEHICLE_TREAD_UPDATE.base,
            writes: &w,
            regs: Regs { ebx: OBJECT, ..regs() },
            stack: &[BUF],
            stubs: &stubs,
            // The return address `f1c80`'s call pushes lands on the
            // solver's last argument: four words compared.
            watch: &[
                (a + 0xc, 0x10),
                (STACK + 4, 4),
                (solver + 4, 0x10),
                (locals, len),
                (BODY, 0x400),
                (BUF, 0x400),
                (BLOCKS, BLOCKS_LEN),
            ],
        };
        if !check_balanced(&format!("f1cd0 seed {seed}"), &case, &tread_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn the_typed_human_jeep_matches_the_lifted_one() {
    for seed in 1..=400 {
        let a = STACK - human_jeep::FRAME_BYTES;
        let (mut w, mut rng) = type_world(seed, STACK);
        fill(&mut w, a + 0x10, 0x30, &mut rng);
        let solver = a - 0x18;
        forces_frame(&mut w, &mut rng, below_solve(solver));
        let (locals, len) = solve_locals(solver);
        let mut stubs = type_stubs(seed);
        stubs.extend(solve_stubs(seed));
        stubs.extend([
            Stub::new(human_jeep::callee::PRE_STEP, 0, 0, 0),
            Stub::new(human_jeep::callee::QUATERNION_TO_MATRIX, 0, 0, 0),
            Stub::new(human_jeep::callee::MATRIX_MULTIPLY, 1, 4, 0),
        ]);
        let case = Case {
            point: points::VEHICLE_WHEEL_UPDATE.base,
            writes: &w,
            regs: regs(),
            stack: &[OBJECT, BUF],
            stubs: &stubs,
            watch: &[
                (a + 0x10, 0x30),
                (STACK + 4, 8),
                (solver + 4, 0x10),
                (locals, len),
                (BODY, 0x400),
                (BUF, 0x400),
                (BLOCKS, BLOCKS_LEN),
            ],
        };
        if !check_balanced(&format!("f1f80 seed {seed}"), &case, &wheel_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn the_typed_contact_solve_matches_the_lifted_one() {
    for seed in 1..=400 {
        let (mut w, mut rng) = type_world(seed, STACK);
        forces_frame(&mut w, &mut rng, below_solve(STACK));
        let force = if seed & 0x10 != 0 { FORCE } else { 0 };
        let torque = if seed & 0x20 != 0 { TORQUE } else { 0 };
        let fraction = [0.0f32, 0.5, -1.0, 3.0, 1.0e-3, -0.0][(rng.next() >> 9) as usize % 6];
        let (locals, len) = solve_locals(STACK);
        let stubs = solve_stubs(seed);
        let case = Case {
            point: points::VEHICLE_CONTACT_SOLVE.base,
            writes: &w,
            regs: regs(),
            stack: &[OBJECT, BUF, fraction.to_bits(), force, torque],
            stubs: &stubs,
            watch: &[(STACK + 4, 0x14), (locals, len), (BODY, 0x400), (BUF, 0x400), (BLOCKS, BLOCKS_LEN)],
        };
        if !check_balanced(&format!("2056e0 seed {seed}"), &case, &solve_fn, u32::MAX) {
            return;
        }
    }
}
