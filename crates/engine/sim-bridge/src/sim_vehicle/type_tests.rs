//! The vehicle physics types `f3010` and `f4800` (the alien scout and
//! fighter, [`sim_objects::vehicle_physics`]) against the lifted bodies on one
//! memory (`crate::lifted_diff`; needs `H2_XBE`, else each test passes
//! without running). Every guest callee is a stub but the contact solver
//! `2056e0`: the kernel on the typed side, the lifted body on the other,
//! its callees stubbed as in `solve_tests`. What a callee would leave in
//! the frame is written into it first, on both sides. The frame
//! (its locals, not the registers the function saves), the body, the
//! buffer and the definition are compared.
//!
//! The body, the definition, the buffer and the rows are pseudo-random
//! floats (zeros, signs and sizes chosen to reach the branches); the words
//! the bodies index with are set small by the case, so a read the case did
//! not write names itself as a fault.

use super::physics_tests::{Rng, fill, put, putf, regs, world};
use super::forces_tests::{below_solve, forces_frame};
use super::solve_tests::{SET, fill_stack, solve_stubs, solve_world};
use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check_masked};
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};

const BODY: u32 = 0x0064_1000;
const DEF: u32 = 0x0064_2400;
const BUF: u32 = 0x0064_8000;
const ROWS: u32 = 0x0064_a000;
const GLOBAL_RECORD: u32 = 0x0064_9000;
const OBJECT: u32 = 0xe200_0001;

/// The image's constants these functions read (beyond `physics_tests`'s),
/// as this case sets them: both sides see the same.
fn more_constants(w: &mut Vec<(u32, Vec<u8>)>, rng: &mut Rng, ats: &[u32]) {
    const PICK: [f32; 8] = [1.0, 0.5, 0.01, 2.0, 3.0, 0.3, 10.0, 0.0001];
    for &at in ats {
        let v = PICK[(rng.next() >> 5) as usize % PICK.len()];
        putf(w, at, v);
    }
}

pub(super) fn f3010_world(seed: u32) -> Vec<(u32, Vec<u8>)> {
    let mut w = world(seed, 0x400);
    let mut rng = Rng(seed.wrapping_mul(0x85eb_ca6b) | 1);
    fill(&mut w, BUF, 0x400, &mut rng);
    fill(&mut w, ROWS, 0x1000, &mut rng);
    fill(&mut w, GLOBAL_RECORD, 0x40, &mut rng);
    more_constants(
        &mut w,
        &mut rng,
        &[
            0x0045_dbbc, 0x0046_78bc, 0x0046_78c0, 0x0045_e5fc, 0x0045_e26c, 0x0045_e01c, 0x0045_dddc, 0x0045_dbf4,
            0x0041_23ec, 0x0045_e604, 0x0045_e600, 0x0045_e5f8, 0x0045_e5f4, 0x0045_e5f0,
            0x0045_e5ec, 0x0045_e5e8, 0x0045_e564, 0x0045_e1f4, 0x0045_debc, 0x0045_dd30, 0x0045_dc9c, 0x0045_dc84,
            0x0045_dc1c, 0x0045_dc0c, 0x0044_ae90, 0x0044_ae88, 0x0044_5630, 0x0045_dbd8,
        ],
    );
    for at in [0x0046_87a4u32, 0x0046_8774, 0x0046_87b0] {
        put(&mut w, at, GLOBAL_RECORD);
    }
    // The definition's contact rows and the body's model words.
    put(&mut w, DEF + 0x2e8, seed % 4);
    put(&mut w, DEF + 0x2ec, ROWS);
    for i in 0..4 {
        w.push((ROWS + 0x4c * i + 4, vec![(rng.next() & 1) as u8]));
        w.push((ROWS + 0x4c * i + 0x32, (rng.next() as u16 % 4).to_le_bytes().to_vec()));
    }
    w.push((BODY + 0x118, (rng.next() as u16 % 40).to_le_bytes().to_vec()));
    w.push((BODY + 0x11a, 0x200u16.to_le_bytes().to_vec()));
    // The buffer's per-contact flag bytes.
    for i in 0..4 {
        w.push((BUF + 0x110 + 0xa8 * i, vec![(rng.next() & 1) as u8]));
    }
    w
}

mod alien_scout_case {
    use super::*;
    use sim_objects::vehicle_physics::alien_scout::callee as a;

    async fn entry(cx: Cx) -> EntryResult {
        let e = cx.entry();
        let (object, buffer, cell) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
        let mut rt = Rt::new(&cx, e.esp);
        vehicle_physics::alien_scout::alien_scout(&mut rt, e.esp, object, buffer, cell).await;
        Ok(Ret::new(0, 12))
    }

    fn entry_fn(cx: Cx) -> EntryFuture {
        Box::pin(entry(cx))
    }

    pub fn check(seed: u32) -> bool {
        let mut w = f3010_world(seed);
        let mut rng = Rng(seed ^ 0x9e37_79b9 | 1);
        // The locals sit at `[STACK - 0x74, STACK)`; the saved registers
        // below them are not compared.
        let locals = STACK - 0x74;
        fill(&mut w, locals, 0x74, &mut rng);
        solve_world(&mut w, &mut rng, SET, true, seed % 4);
        fill_stack(&mut w, &mut rng, locals);
        // The forces' frame below the solver's (`f3010` enters it at
        // `ESP - 9c`).
        forces_frame(&mut w, &mut rng, below_solve(STACK - 0x9c));
        let length = [0.0f32, 1.3, -1.0, 0.0001][seed as usize % 4];
        let mut stubs = vec![
            Stub::new(a::ROOT_VELOCITY, 1, 4, 0),
            Stub { xmm0: 0.7f32.to_bits(), ..Stub::new(a::IMPORT_FRACTION, 0, 0, 0) },
            Stub { xmm0: length.to_bits(), ..Stub::new(a::NORMALISE, 0, 0, 0) },
        ];
        stubs.extend(solve_stubs(seed));
        let cell = 0.04f32 + (seed % 5) as f32 * 0.01;
        let case = Case {
            point: 0x000f_3010,
            writes: &w,
            regs: regs(),
            stack: &[OBJECT, BUF, cell.to_bits()],
            stubs: &stubs,
            watch: &[(locals, 0x74), (BODY, 0x400), (BUF, 0x400), (DEF, 0x400), (0x0055_eff4, 8)],
        };
        check_masked(&format!("alien scout f3010 seed {seed}"), &case, &entry_fn, 0)
    }
}

#[test]
fn the_typed_alien_scout_matches_the_lifted_one() {
    for seed in 1..=400 {
        if !alien_scout_case::check(seed) {
            return;
        }
    }
}

mod alien_fighter_case {
    use super::*;
    use sim_objects::vehicle_physics::alien_fighter::callee as a;

    async fn entry(cx: Cx) -> EntryResult {
        let e = cx.entry();
        let (object, buffer) = (cx.arg(0)?, cx.arg(1)?);
        let mut rt = Rt::new(&cx, e.esp);
        vehicle_physics::alien_fighter::alien_fighter(&mut rt, e.esp, object, buffer).await;
        Ok(Ret::new(0, 8))
    }

    fn entry_fn(cx: Cx) -> EntryFuture {
        Box::pin(entry(cx))
    }

    pub fn check(seed: u32) -> bool {
        let mut w = f3010_world(seed);
        let mut rng = Rng(seed ^ 0x7f4a_7c15 | 1);
        more_constants(
            &mut w,
            &mut rng,
            &[
                0x0045_dc70, 0x0045_dc5c, 0x0045_dc54, 0x0045_dc1c, 0x0046_78d0, 0x0054_76c4, 0x0054_76c8, 0x0046_78d8,
                0x0046_78cc, 0x0046_78c8, 0x0046_78c4, 0x0046_78b8, 0x0045_e5e4, 0x0045_e5e0, 0x0045_e5dc, 0x0045_e21c,
                0x0045_df80, 0x0045_dc7c, 0x0045_dc0c,
            ],
        );
        for at in [0x0051_e9c4u32, 0x0046_87a8] {
            put(&mut w, at, GLOBAL_RECORD);
        }
        // The body's parent: a second object (slot 2) on some seeds.
        const BODY2: u32 = 0x0064_1800;
        fill(&mut w, BODY2, 0x300, &mut rng);
        put(&mut w, 0x0064_0100 + 24 + 8, BODY2);
        put(&mut w, BODY + 0x248, if seed % 3 == 0 { u32::MAX } else { 0xe200_0002 });
        // The buffer's contact set: a record with a small count at `+3c`.
        const SET_F4800: u32 = 0x0064_9400;
        fill(&mut w, SET_F4800, 0x80, &mut rng);
        put(&mut w, BUF + 4, SET_F4800);
        put(&mut w, SET_F4800 + 0x3c, seed % 4);
        // The locals sit at `[STACK - 0xd8, STACK)`; the saved registers
        // below them are not compared.
        let locals = STACK - 0xd8;
        fill(&mut w, locals, 0xd8, &mut rng);
        solve_world(&mut w, &mut rng, SET_F4800, false, seed % 4);
        fill_stack(&mut w, &mut rng, locals);
        // The forces' frame below the solver's (`f4800` enters it at
        // `ESP - 100`).
        forces_frame(&mut w, &mut rng, below_solve(STACK - 0x100));
        let pick = |bit: u32| (seed >> bit) & 1;
        let mut stubs = vec![
            Stub::new(a::TRICK_START, 0, 0, pick(0)),
            Stub::new(a::TRICK_STARTED, 2, 8, 0),
            Stub::new(a::TRICK_STEP, 2, 8, pick(1)),
            Stub { xmm0: 0.7f32.to_bits(), ..Stub::new(a::IMPORT_FRACTION, 0, 0, 0) },
            Stub::new(a::ROOT_VELOCITY, 1, 4, 0),
            Stub::new(a::ACCELERATION_TOWARD, 3, 12, 0),
            Stub { xmm0: [0.0f32, 1.3, 0.0001, -1.0][seed as usize % 4].to_bits(), ..Stub::new(a::NORMALISE, 0, 0, 0) },
            Stub::new(a::TRICK_TEST, 0, 0, pick(2)),
            Stub { xmm0: [0.0f32, 0.3, 1.0, 0.8][(seed >> 3) as usize % 4].to_bits(), ..Stub::new(a::TRICK_FRACTION, 0, 0, 0) },
            Stub::new(a::MATRIX_PRODUCT, 0, 0, locals),
            Stub::new(a::MATRIX_TO_QUATERNION, 0, 0, 0),
        ];
        stubs.extend(solve_stubs(seed));
        let case = Case {
            point: 0x000f_4800,
            writes: &w,
            regs: regs(),
            stack: &[OBJECT, BUF],
            stubs: &stubs,
            watch: &[(locals, 0xd8), (BODY, 0x400), (BUF, 0x400), (DEF, 0x400), (0x0055_eff4, 8)],
        };
        check_masked(&format!("alien fighter f4800 seed {seed}"), &case, &entry_fn, 0)
    }
}

#[test]
fn the_typed_alien_fighter_matches_the_lifted_one() {
    for seed in 1..=400 {
        if !alien_fighter_case::check(seed) {
            return;
        }
    }
}
