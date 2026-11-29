//! The event clock's guest entries: what each reads from the registers and
//! the stack, what it returns and pops, and that none calls the guest.
//! The kernels' behaviour is `sim_effects::event::tests` and, against the
//! lifted functions, `event_leaves_match_lifted`
//! (`engine/tests/sim_effects_differential.rs`).

use super::*;
use guest_layout::entry::{self, Regs};
use guest_layout::testing::FakeGuest;
use guest_layout::GuestMemory;
use sim_effects::random;

const STACK: u32 = 0x0030_0000;
const HEADER: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_1000;
const TAG_TABLE: u32 = 0x0061_0000;
const DEF: u32 = 0x0061_1000;
const EVENTS: u32 = 0x0061_2000;
const STREAM: u32 = 0x0062_0000;
const SYSTEM_ARRAY: u32 = 0x0063_0000;
const SYSTEM_DATA: u32 = 0x0063_1000;
const EFFECT: u32 = DATA + 2 * 0x190;
const HANDLE: u32 = 0x8001_0002;

/// An effect in slot 2 with three events (event 1 has duration 2.0 to 2.0)
/// and one particle system on event 1.
fn image() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x100, 0x200);
    g.put_u32(sim_effects::table::ARRAY, HEADER).put_u32(HEADER + 0x24, 0x190).put_u32(HEADER + 0x38, 3);
    g.put_u32(HEADER + 0x44, DATA);
    g.put_u16(EFFECT, 0x8001).put_u16(EFFECT + 2, 1).put_u32(EFFECT + 4, 1);
    g.put_u16(EFFECT + 0x5c, 0).put_u16(EFFECT + 0x5e, 0xffff).put_u32(EFFECT + 0xfc, 0x8000_0000);
    g.put_u32(event::TAGS, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, DEF);
    g.put_u32(DEF, 0).put_u32(DEF + 0x14, 3).put_u32(DEF + 0x18, EVENTS);
    for e in 0..3u32 {
        let at = EVENTS + e * event::EVENT;
        g.put_f32(at + 4, 0.0).put_f32(at + 8, 2.0).put_f32(at + 0xc, 2.0);
    }
    g.put_u32(random::STREAM, STREAM).put_u32(random::SCALE, 0x3780_0000);
    g.put_u32(event::SYSTEMS, SYSTEM_ARRAY).put_u32(SYSTEM_ARRAY + 0x44, SYSTEM_DATA);
    g.put_u32(event::ONE, 1.0f32.to_bits());
    g.put_u32(SYSTEM_DATA + 0x14, 1).put_u32(SYSTEM_DATA + 0x38, u32::MAX);
    g
}

fn next(cx: Cx) -> EntryFuture {
    Box::pin(next_event_entry(cx))
}

fn start(cx: Cx) -> EntryFuture {
    Box::pin(start_event_entry(cx))
}

fn beams(cx: Cx) -> EntryFuture {
    Box::pin(beams_entry(cx))
}

fn run(entry_fn: fn(Cx) -> EntryFuture, g: FakeGuest, regs: Regs) -> entry::testing::Run {
    let run = entry::testing::run(&entry_fn, g, regs, |_, _| Regs::default());
    assert!(run.calls.is_empty(), "no guest call");
    run
}

#[test]
fn the_next_event_entry_answers_the_index_and_pops_its_argument() {
    let mut g = image();
    g.put_u32(STACK + 4, EFFECT);
    let r = run(next, g, Regs { esp: STACK, ..Default::default() });
    assert_eq!(r.result, Ok(Ret::new(1, 4)));
}

#[test]
fn the_start_entry_starts_the_event_in_edx_and_di_and_keeps_eax() {
    let g = image();
    // The high half of `edi` is not the event.
    let regs = Regs { esp: STACK, edx: HANDLE, edi: 0xabcd_0001, eax: 0x77, ..Default::default() };
    let r = run(start, g, regs);
    assert_eq!(r.result, Ok(Ret::new(0x77, 0)));
    assert_eq!(r.guest.u16(EFFECT + 0x5c), Ok(1));
    assert_eq!(r.guest.u32(EFFECT + 0x64), Ok(2.0f32.to_bits()));
    assert_eq!(r.guest.u8(EFFECT + 2), Ok(0), "flag bit 0 cleared");
    // It ended in the systems' clock: the system of event 1 runs at 1 / 2.
    assert_eq!((r.guest.u8(SYSTEM_DATA + 0xc), r.guest.u32(SYSTEM_DATA + 8)), (Ok(1), Ok(0.5f32.to_bits())));
}

#[test]
fn the_beams_entry_reads_the_datum_from_edx() {
    let mut g = image();
    g.put_u16(EFFECT + 0x5c, 1).put_f32(EFFECT + 0x64, 4.0);
    let r = run(beams, g, Regs { esp: STACK, edx: EFFECT, ..Default::default() });
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert_eq!(r.guest.u32(SYSTEM_DATA + 8), Ok(0.25f32.to_bits()));
}

#[test]
fn every_entry_replaces_its_guest_body() {
    let mut registry = hooks::Registry::new(hooks::Switches::defaults());
    registry
        .add(&hooks::from_fn("effect-event-clock-test", |b| {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            install(b);
            Ok(())
        }))
        .unwrap();
    let plan = registry.build(&hooks::Base).unwrap();
    for point in REPLACED {
        let implement = plan.chains[&point.base].implement.as_ref().expect("an implementation");
        assert_eq!(implement.label, LABEL, "{}", point.name);
        assert!(implement.replaces_guest(), "{}", point.name);
    }
}
