//! `e24f0` ([`sim_objects::biped::movement_step`]) against the lifted body
//! on one memory (`crate::lifted_diff`; needs `H2_XBE`, else each test
//! passes without running). `ddfb0`, `dd300`, `e0dc0` and `e4050` run in the lifted body;
//! `e2e90` and `e0c70` run there too, and as kernels on the typed side.
//! Other callees are stubs. The test compares the body, the
//! out block, the record and the frame's locals and each
//! callee's registers and stack arguments. A seed fills the body, the
//! definition and the frame with pseudo-random words, sets the words the
//! step branches on and picks the stubs' answers; the movement state (the
//! body's `+3dc`: 4 and 5 take the block vector, 6 the crouch gates) is
//! swept.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::entry::Regs;
use guest_layout::points;
use sim_objects::biped::movement_callees::callee as mc;
use sim_objects::biped::movement_step::{self, FRAME_BYTES, callee as a};

use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_masked, fill, put, putf};
use crate::sim_damage_appliers::callees::Rt;

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const CLOCK_AT: u32 = 0x0064_2c00;
const VEC: u32 = 0x0064_2e00;
const UNIT_TABLE: u32 = 0x0064_3200;
const UNITS: u32 = 0x0064_3400;
const CELLS: u32 = 0x0064_4000;
const OUT: u32 = 0x0064_5000;
const RECORD: u32 = 0x0064_5400;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
/// The unit record's index (`+b4`) and its offset (`160` bytes apiece).
const UNIT_INDEX: u32 = 5;

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, record, out) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    // The operand values the outer update reads from dd300.
    let ids = sim_objects::biped_leaves::KindIds {
        a: 0x0a00_000f,
        b: 0x0900_000e,
        c: 0x0400_000c,
        d: 0x0800_001e,
        e: 0x0900_0015,
        f: 0x0900_0016,
        g: 0x0a00_0014,
        step: 3,
        i: 0x0300_002b,
    };
    let al = movement_step::movement_step(&mut rt, e.esp, object, record, out, &ids).await;
    Ok(Ret::new(u32::from(al), 12))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

fn check(seed: u32, state: u8) -> bool {
    let t = STACK - FRAME_BYTES;
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x600, &mut rng);
    fill(&mut w, DEF, 0x300, &mut rng);
    fill(&mut w, OUT, 0x180, &mut rng);
    fill(&mut w, RECORD, 0x40, &mut rng);
    fill(&mut w, VEC, 0x40, &mut rng);
    fill(&mut w, CELLS, 0x200, &mut rng);
    fill(&mut w, t, FRAME_BYTES, &mut rng);
    // The object table: the object in slot 1, a biped.
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    w.push((DATA_PTR + 12 + 3, vec![0]));
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    // The tick (its word `+2` and float `+4`), the unit table and the
    // zero vector.
    put(&mut w, 0x0051_0c54, CLOCK_AT);
    w.push((CLOCK_AT + 2, 30u16.to_le_bytes().to_vec()));
    putf(&mut w, CLOCK_AT + 4, 0.0333);
    put(&mut w, 0x0051_e9b8, UNIT_TABLE);
    put(&mut w, UNIT_TABLE + 0x44, UNITS);
    put(&mut w, UNITS + UNIT_INDEX * 160 + 4, rng.pick(&[0, 0x800, 1 << 18]));
    put(&mut w, UNITS + UNIT_INDEX * 160 + 0x70, CELLS);
    // The unit's current record for `e0c70`.
    w.push((UNITS + UNIT_INDEX * 160 + 0x18, vec![rng.pick(&[0, 1, 0x80]) as u8]));
    put(&mut w, UNITS + UNIT_INDEX * 160 + 0x74, rng.pick(&[2, 0]));
    w.push((CELLS + 0x44, vec![rng.pick(&[0, 1]) as u8]));
    put(&mut w, 0x0046_87a4, rng.pick(&[0, VEC]));
    // The game mode record.
    put(&mut w, 0x004e_6948, CELLS + 0x100);
    put(&mut w, CELLS + 0x100 + 8, rng.pick(&[1, 2]));
    // The body's own words, kept small where the step indexes with them.
    w.push((BODY + 0x12a, 0x300u16.to_le_bytes().to_vec()));
    w.push((BODY + 0x33e, 0x380u16.to_le_bytes().to_vec()));
    w.push((BODY + 0x346, 0x3c0u16.to_le_bytes().to_vec()));
    put(&mut w, BODY + 0xb4, UNIT_INDEX);
    w.push((BODY + 0x3dc, vec![state]));
    w.push((BODY + 0xc1, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x10a, vec![rng.pick(&[0, 4]) as u8]));
    w.push((BODY + 0xc0, vec![rng.pick(&[0, 0x40]) as u8]));
    w.push((BODY + 0xb3, vec![rng.pick(&[0, 0, 1]) as u8]));
    w.push((BODY + 0x34a, vec![rng.pick(&[0, 1, 1]) as u8]));
    w.push((BODY + 0x34b, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x3a8, vec![rng.pick(&[0, 1, 5, 200]) as u8]));
    w.push((BODY + 0x3a9, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x3aa, vec![rng.pick(&[0, 3, 0xfd]) as u8]));
    w.push((BODY + 0x3f8, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x348, rng.pick(&[0, 1, 0x2000, 0x4001, 0x2002, 0xe003]).to_le_bytes()[..2].to_vec()));
    w.push((BODY + 0x399, vec![rng.pick(&[2, 3, 0xff]) as u8]));
    putf(&mut w, BODY + 0x1b0, [0.0, 0.009, 0.01, 1.0, f32::NAN][seed as usize % 5]);
    putf(&mut w, BODY + 0x1b4, 0.0);
    putf(&mut w, BODY + 0x1b8, 0.0);
    putf(&mut w, 0x0045_dbdc, 0.0001);
    put(&mut w, BODY + 0x4, rng.pick(&[0, 0x100]));
    put(&mut w, BODY + 0x14, rng.pick(&[u32::MAX, 0]));
    put(&mut w, BODY + 0xd4, rng.pick(&[u32::MAX, 7]));
    put(&mut w, BODY + 0x134, rng.pick(&[0, 1 << 23]));
    put(&mut w, BODY + 0x148, rng.pick(&[0, 1, 0x80, 0x100, 0x81, 0x101]));
    w.push((BODY + 0x2c4, rng.pick(&[0, 0x3f80_0000, 0xbf80_0000]).to_le_bytes().to_vec()));
    w.push((BODY + 0x3a4, rng.pick(&[0, 0x3f00_0000, 0x3f80_0000, 0xbf00_0000, 0x3c00_0000]).to_le_bytes().to_vec()));
    // The part (`BODY + 0x300`) and the extra part `+346` names.
    put(&mut w, BODY + 0x300, rng.pick(&[0, u32::MAX]));
    w.push((BODY + 0x306, rng.pick(&[0, 0xffff]).to_le_bytes()[..2].to_vec()));
    put(&mut w, BODY + 0x368, rng.pick(&[0, 0, u32::MAX]));
    put(&mut w, BODY + 0x37c, rng.pick(&[0, 0, 0x0e00_00c2]));
    w.push((BODY + 0x36c, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x380, vec![rng.pick(&[0, 4]) as u8]));
    put(&mut w, BODY + 0x3ec, rng.pick(&[0, u32::MAX]));
    w.push((BODY + 0x3f2, vec![rng.pick(&[0, 5, 0xfb]) as u8]));
    w.push((BODY + 0x3f3, vec![rng.pick(&[0, 3]) as u8]));
    // The record's step word.
    put(&mut w, RECORD + 4, rng.pick(&[0x0400_000c, 0x0400_000c, 0x0800_001e, 7]));
    // The definition's flag words.
    put(&mut w, DEF + 0x264, rng.pick(&[0, 2, 4, 6]));
    for (at, v) in [
        (0x0045_dbc0u32, 1.0f32),
        (0x0045_dbd8, 0.0),
        (0x0045_dc68, 0.2),
        (0x0044_07b8, 30.0),
        (0x0045_dbbc, 0.5),
        (0x0045_e4ac, -0.5),
        (0x0045_dffc, 0.5),
        (0x0045_dc10, 0.5),
        (0x0045_dbcc, 0.0),
        (0x0045_dbfc, 2.0),
        (0x0045_df20, 0.1),
    ] {
        putf(&mut w, at, v);
    }
    let stubs = [
        Stub { edx_low: true, ..Stub::new(a::SETTLE, 1, 4, 0) },
        Stub::new(a::PHYSICS, 2, 8, 0),
        Stub::new(a::MOVE_VECTORS, 1, 4, 0),
        Stub::new(mc::BLOCK_HAS, 0, 0, rng.pick(&[0, 1])),
        Stub::new(a::BLOCK_VECTOR, 3, 12, 0),
        Stub { effect: Some((t + 0x24, rng.pick(&[0xffff_0001, 0x0001_0002]))), ..Stub::new(a::ANIMATION_FIND, 2, 8, 0) },
        Stub::new(a::ANIMATION_START, 1, 4, 0),
        Stub::new(a::AIM_CROSS, 0, 0, 0),
        Stub::new(a::AIM_BASIS, 0, 0, 0),
        Stub::new(a::AIM_APPLY, 1, 4, 0),
        Stub::new(a::PART_APPLY, 2, 8, 0),
        Stub::new(a::STATE4_FINISH, 0, 0, 0),
        Stub::new(a::STATE_TIMER, 0, 0, 0),
        Stub::new(mc::WALK, 6, 0x18, rng.pick(&[0, 1])),
        Stub::new(a::REQUEST, 2, 8, 0),
        Stub { xmm0: rng.pick(&[0, 0.5f32.to_bits(), 1.0f32.to_bits()]), ..Stub::new(a::CROUCH_RATE, 0, 0, 0) },
        Stub::new(a::POSE_CHECK, 1, 4, 0),
        Stub::new(a::ENTITY_EVENT, 2, 8, 0),
        Stub::new(a::ROOT_UPDATE, 2, 8, 0x1234_5678),
        Stub::new(a::ROOT_SETTLE, 2, 8, 0),
        Stub::new(a::WAKE, 0, 0, 0),
        Stub::new(a::CLAMP_VELOCITY, 2, 8, 0),
    ];
    let case = Case {
        point: 0x000e_24f0,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[OBJECT, RECORD, OUT],
        stubs: &stubs,
        // The frame lowest 0x10 bytes hold retail pushed callee-saved registers
        // (the caller's, dead after return); the kernel has none to spill.
        watch: &[(t + 0x10, FRAME_BYTES - 0x10), (BODY, 0x600), (OUT, 0x180), (RECORD, 0x40), (CELLS, 0x200)],
    };
    check_masked(&format!("e24f0 seed {seed} state {state}"), &case, &entry_fn, 0xff)
}

#[test]
fn the_typed_movement_step_matches_the_lifted_one() {
    for seed in 1..=80 {
        for state in [1u8, 2, 3, 4, 5, 6] {
            if !check(seed, state) {
                return;
            }
        }
    }
}
