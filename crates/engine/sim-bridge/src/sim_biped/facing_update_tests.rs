//! `e01d0` ([`sim_objects::biped::facing_update`]) against the lifted body
//! on one memory (`crate::lifted_diff`; needs `H2_XBE`, else each test
//! passes without running). Every guest callee is a stub; the body, the
//! definition and the frame's locals are compared. Each seed fills the
//! body, the definition and the frame with pseudo-random words, sets the
//! words the update branches on (the movement state byte most of all) and
//! picks the stubs' answers.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use guest_layout::points;
use sim_objects::biped::facing_update::{self, FRAME_BYTES, callee as a};

use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_masked, fill, put, putf};
use crate::sim_damage_appliers::callees::Rt;

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const CLOCK_AT: u32 = 0x0064_2c00;
const VEC: u32 = 0x0064_2e00;
const RECORD: u32 = 0x0064_3000;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, record) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let al = facing_update::facing_update(&mut rt, e.esp, object, record).await;
    Ok(Ret::new(u32::from(al), 8))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

fn check(seed: u32, state: u8) -> bool {
    let t = STACK - 0x78;
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x400, &mut rng);
    fill(&mut w, DEF, 0x300, &mut rng);
    fill(&mut w, RECORD, 0x40, &mut rng);
    fill(&mut w, VEC, 0x40, &mut rng);
    fill(&mut w, t, 0x78, &mut rng);
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(&mut w, 0x0051_0c54, CLOCK_AT);
    putf(&mut w, CLOCK_AT + 4, 0.0333);
    w.push((CLOCK_AT + 2, 30u16.to_le_bytes().to_vec()));
    put(&mut w, 0x0046_87b0, VEC);
    w.push((BODY + 0x3dc, vec![state]));
    // The body's own words, kept small where the update indexes with them.
    w.push((BODY + 0x12a, 0x300u16.to_le_bytes().to_vec()));
    put(&mut w, BODY + 0x3ec, rng.pick(&[0, 1, 5]));
    put(&mut w, BODY + 0x148, rng.pick(&[0, 8, 0x10, 0x18]));
    for (at, v) in [
        (0x0045_dbc0u32, 1.0f32),
        (0x0045_dbd8, 0.0),
        (0x0045_dbdc, 1.0e-4),
        (0x0045_e0dc, 0.5),
        (0x0045_e3a0, 2.0),
        (0x0045_e3a4, 0.25),
        (0x0045_dc9c, 0.1),
    ] {
        putf(&mut w, at, v);
    }
    let stubs = [
        Stub::new(a::NORMALIZE_FLAT, 0, 0, 0),
        Stub { xmm0: rng.pick(&[0, 1.0f32.to_bits(), 0.5f32.to_bits()]), ..Stub::new(a::NORMALIZE, 0, 0, 0) },
        Stub::new(a::NODE_TURN_GATE, 0, 0, rng.pick(&[0, 1])),
        Stub::new(a::SLOT_WEAPON, 0, 0, rng.pick(&[0, 1])),
        Stub::new(a::SIGHT_FRAME, 3, 12, rng.pick(&[0, 1])),
        Stub::new(a::SEAT_AIM_TEST, 0, 0, rng.pick(&[0, 1])),
        Stub::new(a::WEAPON_AIM_BYTE, 0, 0, rng.pick(&[0, 1])),
        Stub::new(a::REFERENCE, 0, 0, rng.pick(&[0, 1])),
        Stub::new(a::NODE_APPLY, 2, 8, 0),
        Stub::new(a::TURN_MATRIX, 1, 4, 0),
        Stub::new(a::MATRIX_ORIENTATION, 0, 0, 0),
        Stub::new(a::STATE2_FACING, 4, 16, rng.pick(&[0, 1])),
    ];
    let case = Case {
        point: 0x000e_01d0,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[OBJECT, RECORD],
        stubs: &stubs,
        watch: &[(t, 0x78), (BODY, 0x400), (RECORD, 0x40)],
    };
    let _ = FRAME_BYTES;
    check_masked(&format!("e01d0 seed {seed} state {state}"), &case, &entry_fn, 0xff)
}

#[test]
fn the_typed_facing_update_matches_the_lifted_one() {
    for seed in 1..=60 {
        for state in [0u8, 1, 2, 3, 6] {
            if !check(seed, state) {
                return;
            }
        }
    }
}
