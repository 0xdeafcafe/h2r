//! The object delete `0xb8540` ([`sim_objects::object_delete`]) against the
//! lifted body on one memory (`crate::lifted_diff`; needs `H2_XBE`, else
//! the test passes without running). Every guest callee is a stub; the
//! header, the body and the frame are compared. The seeds pick the two
//! answers of `b9ce0` and `b9d20`, the type (6 on some) and the body's link
//! byte (none on some).

use super::physics_tests::{regs, world};
use super::*;
use crate::lifted_diff::{Case, Stub, check_masked};
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use sim_objects::object_delete::callee as a;

const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const OBJECT: u32 = 0xe200_0001;

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    sim_objects::object_delete::delete(&mut rt, e.esp, object, e.ebx).await;
    Ok(Ret::new(0, 4))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

fn check(seed: u32) -> bool {
    let mut w = world(seed, 0x40);
    let r = seed.wrapping_mul(0x9e37_79b1) ^ (seed << 7);
    let header = DATA_PTR + 12;
    w.push((header + 2, vec![(r >> 4) as u8 & 0x0f]));
    w.push((header + 3, vec![if r & 4 != 0 { 6 } else { (r >> 8) as u8 % 5 }]));
    w.push((BODY + 0xaf, vec![[0xff, 0x05, 0x85][(r >> 12) as usize % 3]]));
    let yes = |bit: u32| (r >> bit) & 1;
    let stubs = [
        Stub::new(a::EXEMPT, 0, 0, yes(0)),
        Stub::new(a::REPORTED, 0, 0, yes(1)),
        Stub { check_live_in: true, ..Stub::new(a::REPORT, 5, 20, 0) },
        Stub::new(a::MARK, 0, 0, 0),
        Stub::new(a::TYPE6, 1, 4, 0),
        Stub::new(a::BODY, 0, 0, 0),
        Stub::new(a::LINK, 1, 4, 0),
        Stub::new(a::UNLINK, 1, 4, 0),
        Stub::new(a::WAKE, 2, 8, 0),
        Stub::new(a::CELLS, 0, 0, 0),
        Stub::new(a::TAIL, 0, 0, 0),
    ];
    let case = Case {
        point: a::DELETE,
        writes: &w,
        regs: regs(),
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(header, 12), (BODY, 0x400)],
    };
    check_masked(&format!("delete seed {seed}"), &case, &entry_fn, 0)
}

#[test]
fn the_typed_object_delete_matches_the_lifted_one() {
    for seed in 1..=64 {
        if !check(seed) {
            return;
        }
    }
}
