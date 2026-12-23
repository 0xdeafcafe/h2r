//! The vehicle physics types ([`sim_objects::vehicle_physics`]) against the
//! lifted bodies on one memory (`crate::lifted_diff`; needs `H2_XBE`, else
//! each test passes without running). Every guest callee but the slide
//! `2053c0` (a Rust leaf the typed side runs and the lifted side runs as
//! the original) and the contact solver `2056e0` (the kernel on the typed
//! side, the lifted body on the other, its callees stubbed as in
//! `solve_tests`) is a stub; what a callee would leave in the frame (the
//! velocity, the matrices) is written into it first, on both sides. The
//! body, the buffer and the frame are compared.
//!
//! The body, the definition, the buffer and the frame are filled with
//! pseudo-random floats (zeros, signs and sizes chosen to reach every
//! branch), then the words the bodies branch on are set by the case.

use super::*;
use super::forces_tests::{below_solve, forces_frame};
use super::solve_tests::{SET, fill_stack, solve_stubs, solve_world};
use crate::lifted_diff::{Case, STACK, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
pub(super) const CLOCK_AT: u32 = 0x0064_2c00;
const BUF: u32 = 0x0064_8000;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;

type Writes = Vec<(u32, Vec<u8>)>;

pub(super) fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

pub(super) fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

/// A xorshift generator, so a failing case names its seed.
pub(super) struct Rng(pub u32);

impl Rng {
    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// A float that reaches the branches: often zero, either sign, from
    /// small to a few units.
    pub fn float(&mut self) -> f32 {
        let r = self.next();
        match r % 8 {
            0 => 0.0,
            1 => -0.0,
            2 => (r >> 8) as f32 / 4_194_304.0 - 2.0,
            _ => ((r >> 8) % 4097) as f32 / 1024.0 - 2.0,
        }
    }
}

/// `words` random floats from `at`.
pub(super) fn fill(w: &mut Writes, at: u32, bytes: u32, rng: &mut Rng) {
    for i in 0..bytes / 4 {
        putf(w, at + 4 * i, rng.float());
    }
}

/// The retail image's constants the physics types read, as this case sets
/// them (both sides see the same).
pub(super) fn constants(w: &mut Writes) {
    for (at, v) in [
        (0x0045_dbc0u32, 1.0f32),
        (0x0045_dbcc, -1.0),
        (0x0045_dbdc, 1.0e-4),
        (0x0045_dc70, 1.0e-3),
        (0x0045_dbf8, 0.5),
        (0x0045_e60c, 0.25),
        (0x0041_23ec, 1.0),
        (0x0047_ff30, 2.0),
        (0x0045_e01c, 0.75),
        (0x0044_08a4, 0.1),
        (0x0044_5634, 3.0),
        (0x0045_e608, 0.3),
        (0x0045_dc68, 0.5),
    ] {
        putf(w, at, v);
    }
}

/// Retail's object, body, definition, clock and buffer, filled from `seed`.
pub(super) fn world(seed: u32, def_len: u32) -> Writes {
    let mut rng = Rng(seed.wrapping_mul(2_654_435_761) | 1);
    let mut w = Writes::new();
    constants(&mut w);
    fill(&mut w, BODY, 0x400, &mut rng);
    fill(&mut w, DEF, def_len, &mut rng);
    fill(&mut w, BUF, 0x100, &mut rng);
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(&mut w, 0x0051_0c54, CLOCK_AT);
    putf(&mut w, CLOCK_AT + 4, 0.0333);
    w.push((CLOCK_AT + 2, 30u16.to_le_bytes().to_vec()));
    // The flag words the bodies branch on.
    let r = rng.next();
    put(&mut w, BODY + 0x134, r);
    put(&mut w, BODY + 0x148, rng.next());
    w.push((BODY + 0x348, vec![rng.next() as u8]));
    w.push((DEF + 0x218, [3u16, 4, 4][(r >> 28) as usize % 3].to_le_bytes().to_vec()));
    // Retail's first-use cache.
    w.push((0x0055_eff8, vec![(r >> 3) as u8 & 1]));
    putf(&mut w, 0x0055_eff4, 0.0166);
    // The lean cells are zero often enough to take their pull toward zero.
    for at in [0x354u32, 0x358, 0x370] {
        if rng.next() % 3 == 0 {
            putf(&mut w, BODY + at, 0.0);
        }
    }
    // The rest of the buffer (the contact forces' anti-gravity points),
    // from its own generator so the draws above stay as they were.
    let mut more = Rng(seed.wrapping_mul(0x6c8e_9cf5) | 1);
    fill(&mut w, BUF + 0x100, 0x300, &mut more);
    w
}

pub(super) fn regs() -> Regs {
    Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

mod human_plane_case {
    use super::*;
    use sim_objects::vehicle_physics::human_plane::{FRAME_BYTES, callee as a};

    async fn entry(cx: Cx) -> EntryResult {
        let e = cx.entry();
        let (object, buffer) = (cx.arg(0)?, cx.arg(1)?);
        let mut rt = Rt::new(&cx, e.esp);
        vehicle_physics::human_plane::human_plane(&mut rt, e.esp, object, buffer).await;
        Ok(Ret::new(0, 8))
    }

    fn entry_fn(cx: Cx) -> EntryFuture {
        Box::pin(entry(cx))
    }

    pub fn check(seed: u32) -> bool {
        let t = STACK - FRAME_BYTES;
        let mut w = world(seed, 0x300);
        let mut rng = Rng(seed ^ 0x9e37_79b9 | 1);
        // The frame: whatever the callees leave there; below it, the
        // solver's (`solve_tests`).
        fill(&mut w, t, FRAME_BYTES, &mut rng);
        solve_world(&mut w, &mut rng, SET, true, seed % 4);
        fill_stack(&mut w, &mut rng, t);
        forces_frame(&mut w, &mut rng, below_solve(t - 0x18));
        let mut stubs = vec![
            Stub { xmm0: 0.7f32.to_bits(), ..Stub::new(a::IMPORT_FRACTION, 0, 0, 0) },
            Stub::new(a::ROOT_VELOCITY, 1, 4, 0),
            Stub::new(a::MATRIX_INVERT, 0, 0, 0),
            Stub::new(a::MATRIX_MULTIPLY, 1, 4, 0),
            Stub::new(a::MATRIX_TO_QUATERNION, 0, 0, 0),
            Stub::new(a::QUATERNION_TO_AXIS_ANGLE, 0, 0, 0),
        ];
        stubs.extend(solve_stubs(seed));
        let case = Case {
            point: 0x000f_2360,
            writes: &w,
            regs: regs(),
            stack: &[OBJECT, BUF],
            stubs: &stubs,
            // The frame's locals; the four saved registers below them are the
            // caller's, which the typed kernel never sees.
            watch: &[(t + 0x10, FRAME_BYTES - 0x10), (BODY, 0x400), (BUF, 0x400), (0x0055_eff4, 8)],
        };
        check_masked(&format!("human plane f2360 seed {seed}"), &case, &entry_fn, 0)
    }
}

#[test]
fn the_typed_human_plane_matches_the_lifted_one() {
    for seed in 1..=400 {
        if !human_plane_case::check(seed) {
            return;
        }
    }
}
