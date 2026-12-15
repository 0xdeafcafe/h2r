//! The typed cull and delete as guest entries (`culled_entry`,
//! `delete_entry`: the hosts that read the effect through the guest's
//! memory) against the same kernels as steps of row 15
//! (`engine::effects_seam`: the hosts that read it from the World's
//! effects store), on one guest image and one set of fake callees. Both
//! must make the same callouts with the registers and arguments the callee
//! reads, and leave the effect's flags as the cull set them. The reference
//! the entries had before, the register-level bodies of
//! `engine::effect_update`, is gone: the row is the second host now.

use super::*;
use engine::effects_seam::rows::EFFECTS_ROW;
use engine::sim_tick::{EFFECTS, Ledger, NoSeam, Rows, SYSTEMS, WorldLend, run_world_row};
use guest_layout::entry::{self, GuestCall, Regs};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use sim_effects::table::{EffectTable, EffectsStore, Shared};
use sim_world::{Tick, World};
use std::sync::{Arc, Mutex};

const STACK: u32 = 0x0030_0000;
const HEADER: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_1000;
const BITS: u32 = 0x0060_2000;
const TAG_TABLE: u32 = 0x0060_3000;
const DEFS: u32 = 0x0060_4000;
const VISIBILITY: u32 = 0x0060_8000;
const NONE: u32 = u32::MAX;
/// Slot 0's handle in the image.
const HANDLE: u32 = 0xe000_0000;

/// An image with one live effect in slot 0: `flags`, `cluster`, a tag
/// whose definition holds `definition`, and `lifetime`.
fn image(flags: u16, cluster: u16, definition: u32, lifetime: u32) -> FakeGuest {
    let mut g = FakeGuest::new();
    for (at, len) in [(0x004e_0000, 0x1_0000), (0x0051_0000, 0x1000), (0x004b_9000, 0x1000), (0x0046_8000, 0x1000), (0x0060_0000, 0x1_0000), (STACK - 0x8000, 0x10000)] {
        g.map(at, len);
    }
    g.put_u32(ARRAY, HEADER).put_u32(HEADER + 0x20, 8).put_u32(HEADER + 0x24, DATUM).put_u32(HEADER + 0x34, 1);
    g.put_u32(HEADER + 0x38, 1).put_u32(HEADER + 0x3c, 1).put_u16(HEADER + 0x40, 0xe001);
    g.put_u32(HEADER + 0x44, DATA).put_u32(HEADER + 0x48, BITS).put_u32(BITS, 1);
    g.put_u16(DATA, 0xe000).put_u16(DATA + 2, flags).put_u32(DATA + 4, 0).put_u32(DATA + 8, NONE);
    g.put_u16(DATA + 0x20, cluster).put_u32(DATA + 0x48, NONE).put_u32(DATA + 0xfc, lifetime);
    // No particle systems: the clear `177460` (Rust) walks none.
    g.put_u32(DATA + 0x100, NONE);
    g.put_u32(TAGS, TAG_TABLE).put_u32(TAG_TABLE + 8, DEFS).put_u32(DEFS, definition);
    // The visibility leaves read the render side's globals in Rust: no
    // viewer, and a visibility record whose bit arrays are all clear.
    g.put_u32(0x004e_6948, VISIBILITY);
    g
}

/// What a callee reads, as the two sides state it.
type Seen = (u32, [Option<u32>; 6], Vec<u32>);

fn seen(c: &GuestCall) -> Seen {
    (c.target, [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi], c.args.clone())
}

/// Callees answer from the registers they read.
fn answer(_: &GuestCall) -> Regs {
    Regs::default()
}

struct Lend(Mutex<Option<World>>);

impl WorldLend for Lend {
    fn take(&self) -> World {
        self.0.lock().unwrap().take().expect("lent once at a time")
    }
    fn put(&self, world: World) {
        *self.0.lock().unwrap() = Some(world);
    }
}

/// Row 15 over the effects `g` holds: its callouts and the effect's flags
/// after (`None` when the row freed it).
fn row(g: FakeGuest) -> (Vec<Seen>, Option<u16>) {
    let m: &dyn GuestMemory = &g;
    let table = EffectTable::import(m).unwrap().expect("the image holds the array");
    let shared: Shared = Arc::new(Mutex::new(table));
    let mut world = World::new(1);
    world.attach(Box::new(EffectsStore(Arc::clone(&shared)))).unwrap();
    // The row reads the Players store: the update scatters its first-person block.
    world.attach(Box::new(sim_players::PlayersState::default())).unwrap();
    let lend: &'static Lend = Box::leak(Box::new(Lend(Mutex::new(Some(world)))));
    let ledger: &'static Mutex<Ledger> = Box::leak(Box::new(Mutex::new(Ledger::new())));
    let rows: &'static Rows<'static> = Box::leak(Box::new(Rows {
        rate_hz: 4,
        after: Rows::TESTS.after,
        seam: &NoSeam,
        world: Some(lend),
    }));
    let (index, system) = SYSTEMS.iter().enumerate().find(|(_, r)| r.entry == EFFECTS).unwrap();
    let f = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            run_world_row(&cx, rows, ledger, index, system, EFFECTS_ROW, &Tick::new(1, 4)).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, _| answer(c));
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    let flags = {
        let t = shared.lock().unwrap();
        t.handle_at(0).and_then(|h| t.get(h)).map(|e| e.flags())
    };
    (run.calls.iter().map(seen).collect(), flags)
}

/// The typed delete entry on `g`: its callouts, less the free the row does
/// in the pool and the salt check `177590` the row does in Rust
/// (`sim_effects::attachment`, over the objects store; the entry has only
/// guest memory, so it still calls the lifted one).
fn delete_entry_calls(g: FakeGuest) -> Vec<Seen> {
    let f = |cx: Cx| -> EntryFuture { Box::pin(delete_entry(cx)) };
    let regs = Regs { esp: STACK, eax: HANDLE, ..Default::default() };
    let run = entry::testing::run(&f, g, regs, |c, _| answer(c));
    assert!(run.result.is_ok());
    run.calls.iter().filter(|c| c.target != FREE && c.target != SALT_CHECK).map(seen).collect()
}

/// The typed cull entry on `g`: its callouts (less the free and the salt
/// check, as [`delete_entry_calls`] leaves them out), its answer and the
/// flags the guest's effect holds after.
fn culled_entry_calls(g: FakeGuest) -> (Vec<Seen>, u32, u16) {
    let f = |cx: Cx| -> EntryFuture { Box::pin(culled_entry(cx)) };
    let regs = Regs { esp: STACK, ebx: HANDLE, ..Default::default() };
    let run = entry::testing::run(&f, g, regs, |c, _| answer(c));
    let ret = run.result.expect("the entry returns");
    let flags = run.guest.u16(DATA + 2).unwrap();
    (run.calls.iter().filter(|c| c.target != FREE && c.target != SALT_CHECK).map(seen).collect(), ret.eax, flags)
}

/// A retiring effect: neither host makes a callout for the delete (the
/// release, the unlink and the clear are Rust's), and both free it.
#[test]
fn the_row_and_the_entry_delete_with_the_same_callouts() {
    let g = || image(sim_effects::table::flag::SEEN | sim_effects::table::flag::RETIRES, 0xffff, 0, NONE);
    let (calls, flags) = row(g());
    assert_eq!(flags, None, "the row freed the effect");
    let entry = delete_entry_calls(g());
    assert!(entry.is_empty());
    assert_eq!(calls, entry);
}

/// A culled effect with no event systems (`+fc` of -1): both hosts retire it
/// in Rust and delete it with no callout (the cluster, seen and end tests
/// and the delete's leaves are Rust), and skip the effect.
#[test]
fn the_row_and_the_entry_cull_and_retire_with_the_same_callouts() {
    let g = || image(0, 3, 4, NONE);
    let (calls, flags) = row(g());
    let (entry, skipped, _) = culled_entry_calls(g());
    assert_eq!(skipped, 1);
    assert!(entry.is_empty());
    assert_eq!(calls, entry);
    assert_eq!(flags, None, "the row freed the effect");
}

/// A culled effect with event systems left: the end stops it and marks it
/// retiring on both hosts; neither deletes it, so the row goes on to the
/// update, and the cull does not skip it.
#[test]
fn a_culled_effect_with_systems_is_stopped_not_deleted() {
    let g = || {
        let mut g = image(0, 3, 4, 0x8000_0000);
        g.put_u32(DATA + 0x100, NONE);
        g
    };
    let (calls, flags) = row(g());
    let (entry, skipped, entry_flags) = culled_entry_calls(g());
    assert_eq!(skipped, 0);
    assert!(entry.is_empty());
    assert_eq!(calls.len(), 1, "only the update");
    assert_eq!(flags, Some(entry_flags));
    let marks = sim_effects::table::flag::SEEN | sim_effects::table::flag::STOPPED | sim_effects::table::flag::RETIRES;
    assert_eq!(entry_flags & marks, marks);
}
