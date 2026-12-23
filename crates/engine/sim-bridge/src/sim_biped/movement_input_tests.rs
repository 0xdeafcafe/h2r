//! `dc5c0` ([`sim_objects::biped::movement_input`]) against the lifted body
//! on one memory (`crate::lifted_diff`; needs `H2_XBE`, else each test
//! passes without running). `e0dc0` and `e4050` run in the lifted body;
//! `dfa60` and `e59e0` run there too, and as kernels on the typed side
//! (`e59e0` with `1cdcd0` answering 0, so it reads only the matrix's
//! origin, which the stubs write; its own differential covers the rest).
//! Other callees are stubs. The test compares the body, the
//! definition, the out block and the frame's locals and each
//! callee's registers and stack arguments. A seed fills the body, the
//! definition and the frame with pseudo-random words, sets the words the
//! input branches on and picks the stubs' answers; the movement state (the
//! jump table) and the target's presence (state 6) are swept.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use guest_layout::points;
use sim_objects::biped::movement_callees::{callee as mc, global as mcg};
use sim_objects::biped::movement_input::{self, FRAME_BYTES, callee as a};

use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_masked, fill, put, putf};
use crate::sim_damage_appliers::callees::Rt;

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const BODY2: u32 = 0x0064_1800;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const CLOCK_AT: u32 = 0x0064_2c00;
const VEC: u32 = 0x0064_2e00;
const OUT: u32 = 0x0064_3000;
const UNIT_TABLE: u32 = 0x0064_3200;
const UNITS: u32 = 0x0064_3400;
const VIEW: u32 = 0x0064_3c00;
const VIEW2: u32 = 0x0064_3d00;
const VIEW3: u32 = 0x0064_3e00;
const CELLS: u32 = 0x0064_4000;
const CROUCH_TABLE: u32 = 0x0064_4300;
const CROUCH: u32 = 0x0064_4400;
const OBJECT: u32 = 0xe200_0001;
const OBJECT2: u32 = 0xe200_0002;
const TAG: u32 = 0xe3e3_0009;
/// The unit record's index (`+b4`) and its offset (`160` bytes apiece).
const UNIT_INDEX: u32 = 5;

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, out) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    movement_input::movement_input(&mut rt, e.esp, object, out).await;
    Ok(Ret::new(0, 8))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

fn check(seed: u32, state: u8) -> bool {
    let t = STACK - FRAME_BYTES;
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x600, &mut rng);
    fill(&mut w, BODY2, 0x600, &mut rng);
    fill(&mut w, DEF, 0x300, &mut rng);
    fill(&mut w, OUT, 0x180, &mut rng);
    fill(&mut w, VEC, 0x40, &mut rng);
    fill(&mut w, VIEW3, 0x80, &mut rng);
    fill(&mut w, CELLS, 0x200, &mut rng);
    fill(&mut w, t, FRAME_BYTES, &mut rng);
    // The object table: two objects, a biped each.
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, DATA_PTR + 24 + 8, BODY2);
    w.push((DATA_PTR + 12 + 3, vec![0]));
    w.push((DATA_PTR + 24 + 3, vec![0]));
    put(&mut w, BODY, TAG);
    put(&mut w, BODY2, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    // The tick, the unit table, the unit's view chain and the vector the
    // unit's view falls back to.
    put(&mut w, 0x0051_0c54, CLOCK_AT);
    w.push((CLOCK_AT + 2, 30u16.to_le_bytes().to_vec()));
    putf(&mut w, CLOCK_AT + 4, 0.0333);
    put(&mut w, 0x0051_e9b8, UNIT_TABLE);
    put(&mut w, UNIT_TABLE + 0x44, UNITS);
    let unit = UNITS + UNIT_INDEX * 160;
    put(&mut w, unit + 0x70, VIEW);
    put(&mut w, VIEW + 0x40, VIEW2);
    w.push((VIEW2 + 0x40, vec![rng.pick(&[0, 1]) as u8]));
    put(&mut w, VIEW2 + 0x3c, VIEW3);
    put(&mut w, 0x0046_87a4, VEC);
    // The clock, the game globals and the mode record.
    put(&mut w, 0x0051_e9c4, CELLS);
    put(&mut w, CELLS, rng.pick(&[0, 7, 0x1234_5678]));
    put(&mut w, 0x004e_034c, CELLS + 0x20);
    put(&mut w, CELLS + 0x20 + 0x134, CELLS + 0x80);
    putf(&mut w, CELLS + 0x80 + 0x78, 0.5);
    put(&mut w, 0x004e_6948, CELLS + 0x100);
    put(&mut w, CELLS + 0x100 + 8, rng.pick(&[1, 2]));
    w.push((CELLS + 0x100 + 0x132, 3u16.to_le_bytes().to_vec()));
    // The body's own words, kept small where the input indexes with them.
    w.push((BODY + 0x12a, 0x300u16.to_le_bytes().to_vec()));
    w.push((BODY + 0x33e, 0x380u16.to_le_bytes().to_vec()));
    put(&mut w, BODY + 0xb4, UNIT_INDEX);
    put(&mut w, BODY2 + 0xb4, UNIT_INDEX);
    w.push((BODY + 0x34c, rng.pick(&[0, 1, 2]).to_le_bytes()[..2].to_vec()));
    w.push((BODY + 0x3dc, vec![state]));
    w.push((BODY2 + 0x3dc, vec![rng.pick(&[2, 2, 3]) as u8]));
    w.push((BODY + 0x1bc, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x3f9, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x39d, vec![rng.pick(&[0, 1, 3]) as u8]));
    w.push((BODY + 0x34b, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x348, vec![rng.pick(&[0, 1, 2, 3, 0x80, 0x82]) as u8]));
    put(&mut w, BODY + 0x14, u32::MAX);
    w.push((BODY + 0x399, vec![3]));
    put(&mut w, BODY + 0x148, rng.pick(&[0, 1, 8, 0x800, 0x808, 9]));
    put(&mut w, BODY + 0x134, rng.pick(&[0, 1 << 23]));
    put(&mut w, BODY + 0x390, rng.pick(&[OBJECT2, u32::MAX]));
    put(&mut w, BODY + 0x300 + 0x70, rng.pick(&[0x0600_0085, 0]));
    put(&mut w, BODY + 0x300 + 0x7c, rng.pick(&[0x0e00_00c2, 0x0900_000e, 0x0a00_000f, 0]));
    // The definition's flag words.
    put(&mut w, DEF + 0xbc, rng.pick(&[0, 0x800]));
    put(&mut w, DEF + 0x264, rng.pick(&[0, 4]));
    put(&mut w, DEF + 0x1f0, rng.pick(&[0, 0x40]));
    put(&mut w, DEF + 0x28c, rng.pick(&[0, 1]));
    putf(&mut w, DEF + 0x214, 2.0);
    for (at, v) in [
        (0x0045_dbc0u32, 1.0f32),
        (0x0045_dbd8, 0.0),
        (0x0045_dbb8, 4_294_967_296.0),
        (0x0045_e534, 0.0073),
        (0x0044_5634, 2.0),
        (0x0045_dc84, 1.0),
        (0x0045_dc1c, 0.01),
        (0x0045_dc0c, 0.5),
        (0x0045_dbbc, 0.25),
        (0x0044_ae90, 0.75),
        (0x0045_df20, 0.1),
        (0x0045_e528, 1.0),
        (0x0045_e0dc, 0.5),
        (0x0044_aed4, 0.1),
        (0x0045_dc5c, 0.5),
        (0x0045_dbcc, -1.0),
    ] {
        putf(&mut w, at, v);
    }
    // The part plays nothing, so the prepare stops before the animation's
    // motion (`unit_differential`'s `movement_block` runs the turn). The
    // blocks' debug bytes and globals.
    put(&mut w, BODY + 0x300 + 0x68, u32::MAX);
    put(&mut w, BODY + 0x300, rng.pick(&[0, u32::MAX]));
    w.push((0x0046_fcc4, vec![0]));
    w.push((0x0051_e9bc, vec![rng.pick(&[0, 1]) as u8]));
    put(&mut w, CLOCK_AT + 8, rng.next());
    put(&mut w, UNITS + UNIT_INDEX * 160 + 4, rng.pick(&[0, 2]));
    put(&mut w, 0x0046_87b0, VEC);
    // The crouch gate `dfa60`: the crouch record, the globals' element.
    fill(&mut w, CROUCH, 0x21c * 2, &mut rng);
    put(&mut w, BODY + 0x13c, rng.pick(&[u32::MAX, 1, 1]));
    put(&mut w, mcg::PLAYERS, CROUCH_TABLE);
    put(&mut w, CROUCH_TABLE + 0x44, CROUCH);
    put(&mut w, CELLS + 0x20 + 0xf4, CELLS + 0x180);
    let stubs = [
        Stub::new(a::POSITION, 0, 0, 0),
        Stub::new(a::TARGET_ROOT, 0, 0, OBJECT2),
        Stub::new(a::TARGET_BASIS, 1, 4, 0),
        Stub::new(a::IN_SIGHT, 3, 12, rng.pick(&[0, 1])),
        Stub::new(a::SIGHT_FRAME, 3, 12, 0),
        Stub::new(a::SWEEP, 6, 24, rng.pick(&[0, 1])),
        Stub::new(a::SEAT_CLEARANCE, 2, 8, 0),
        Stub::new(a::SEAT_AIM, 3, 12, 0),
        Stub { xmm0: rng.pick(&[0, 0.5f32.to_bits(), 1.0f32.to_bits()]), ..Stub::new(mc::CURVE, 0, 0, 0) },
        Stub { xmm0: rng.pick(&[0, 0.5f32.to_bits(), 1.0f32.to_bits()]), ..Stub::new(a::IMPORT_FRACTION, 0, 0, 0) },
        // `e59e0`'s matrix origin (`ESP` at the call less `34` plus `28`).
        Stub { effect: Some((t - 0x10, rng.next())), second: Some((t - 0xc, rng.next())), ..Stub::new(mc::WORLD_MATRIX, 1, 4, 0) },
        Stub { effect: Some((t - 8, rng.next())), ..Stub::new(mc::BLOCK_FRAME, 2, 8, 0) },
        Stub { xmm0: rng.pick(&[0, 0.5f32.to_bits(), 1.0f32.to_bits()]), ..Stub::new(a::NORMALIZE, 0, 0, 0) },
        Stub::new(a::REFERENCE, 0, 0, 0),
        Stub::new(a::BODY_VELOCITY, 0, 0, 0),
        Stub::new(a::COMPONENT, 0, 0, VEC),
        Stub { xmm0: rng.pick(&[0, 0.5f32.to_bits(), 1.0f32.to_bits()]), ..Stub::new(a::DIFFICULTY_SCALE, 1, 4, 0) },
    ];
    let case = Case {
        point: 0x000d_c5c0,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[OBJECT, OUT],
        stubs: &stubs,
        // The frame lowest 0x10 bytes hold retail pushed callee-saved registers
        // (the caller's, dead after return); the kernel has none to spill.
        watch: &[(t + 0x10, FRAME_BYTES - 0x10), (BODY, 0x600), (BODY2, 0x600), (OUT, 0x180), (CELLS, 0x200)],
    };
    check_masked(&format!("dc5c0 seed {seed} state {state}"), &case, &entry_fn, 0)
}

#[test]
fn the_typed_movement_input_matches_the_lifted_one() {
    for seed in 1..=60 {
        for state in [1u8, 2, 3, 4, 5, 6] {
            if !check(seed, state) {
                return;
            }
        }
    }
}
