//! Row 15 over a World holding the effects (and, for the alive test, the
//! objects) store: the callouts it makes, in retail's order, with retail's
//! arguments, and what it leaves in the store. The fake guest answers each
//! callout; nothing here compares against the lifted functions (they are
//! the guest the callees run in, and `sim_effects::bodies` pins each
//! kernel's call order).

use std::any::Any;
use std::sync::{Arc, Mutex};

use ::sim_effects::table::{Effect, EffectTable, EffectsStore, NONE, Shared, flag};
use ::sim_objects::{ObjectCore, ObjectRecord, ObjectTable};
use guest_layout::entry::{self, Cx, EntryFuture, GuestCall, Regs, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use sim_world::{RestoreError, Store, Tick, World, kind};

use super::rows::{self, EFFECTS_ROW};
use crate::sim_tick::{EFFECTS, Ledger, NoSeam, Rows, SYSTEMS, WorldLend, run_world_row};

pub(crate) const STACK: u32 = 0x0030_0000;
const TIME: u32 = 0x0052_0000;
const TAG_TABLE: u32 = 0x0053_0000;
const TAG_DATA: u32 = 0x0053_1000;
const TAGS: u32 = 0x004e_3b44;
const VISIBILITY: u32 = 0x0054_0000;

/// A guest with the stack and the game-time record, where the tick driver's
/// tests put what they need of the effects phase.
pub(crate) fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000).map(TIME, 0x1000);
    g.map(guest_layout::points::GAME_TIME.base & !0xfff, 0x1000);
    g.put_u32(guest_layout::points::GAME_TIME.base, TIME).put_f32(TIME + 4, 1.0 / 30.0);
    g
}

/// Every callout answers 0.
pub(crate) fn answer(_: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    Regs::default()
}

/// The guest the row's peeks read: the tag table (tag 1's data holds the
/// definition flags `4`: the cull asks the second seen test) and a zero
/// split-screen pointer.
fn row_guest() -> FakeGuest {
    let mut g = guest();
    g.map(TAGS & !0xfff, 0x1000).map(TAG_TABLE, 0x1000).map(TAG_DATA, 0x1000);
    // The default marker and colour, the split-screen pointer and the render-state cache: zero words.
    g.map(0x0046_8000, 0x1000).map(0x0051_0000, 0x1000).map(0x0050_9000, 0x1000);
    // The cull's tests: no viewer cluster, and a visibility record (`[4e6948]`) with no bit set.
    g.map(0x004b_9000, 0x1000).map(0x004e_6000, 0x1000).map(VISIBILITY, 0x3000);
    g.put_u32(0x004e_6948, VISIBILITY);
    g.put_u32(TAGS, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, TAG_DATA).put_u32(TAG_DATA, 4);
    g
}

/// The world's objects store, as the bridge's `ObjectStore` is.
struct Objects(Arc<Mutex<ObjectTable>>);

impl Store for Objects {
    fn kind(&self) -> u16 {
        kind::OBJECTS
    }
    fn version(&self) -> u16 {
        ObjectTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        self.0.lock().unwrap().encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(self.0.lock().unwrap().decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<ObjectTable>() {
            *self.0.lock().unwrap() = *table;
        }
    }
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}

struct Lend(Mutex<Option<World>>);

impl WorldLend for Lend {
    fn take(&self) -> World {
        self.0.lock().unwrap().take().expect("the world is lent once at a time")
    }
    fn put(&self, world: World) {
        *self.0.lock().unwrap() = Some(world);
    }
}

/// An effect that is seen (no cull call), with no object, in tag 1.
fn effect(extra: u16) -> Effect {
    let mut e = Effect::default();
    e.set_flags(flag::SEEN | extra);
    e.set_cluster(0xffff);
    e.set_definition(1);
    e.set_object(NONE);
    e.set_attachment(NONE);
    e
}

struct Ran {
    calls: Vec<GuestCall>,
    effects: Shared,
    ledger: Ledger,
}

/// The row over `effects` (and `objects`), answering callouts with `answer`.
fn run_row(
    effects: EffectTable,
    objects: Option<Arc<Mutex<ObjectTable>>>,
    answer: impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs,
) -> Ran {
    let shared: Shared = Arc::new(Mutex::new(effects));
    let mut world = World::new(1);
    world.attach(Box::new(EffectsStore(Arc::clone(&shared)))).unwrap();
    if let Some(objects) = objects {
        world.attach(Box::new(Objects(objects))).unwrap();
    }
    world.attach(Box::new(sim_players::PlayersState::default())).unwrap();
    let lend: &'static Lend = Box::leak(Box::new(Lend(Mutex::new(Some(world)))));
    let ledger: &'static Mutex<Ledger> = Box::leak(Box::new(Mutex::new(Ledger::new())));
    let rows: &'static Rows<'static> =
        Box::leak(Box::new(Rows { rate_hz: 4, after: Rows::TESTS.after, seam: &NoSeam, world: Some(lend) }));
    let (index, row) =
        SYSTEMS.iter().enumerate().find(|(_, r)| r.entry == EFFECTS).expect("row 15 is in the table");
    let f = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            run_world_row(&cx, rows, ledger, index, row, EFFECTS_ROW, &Tick::new(1, 4)).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(&f, row_guest(), Regs { esp: STACK, ..Default::default() }, answer);
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    let ledger = *ledger.lock().unwrap();
    Ran { calls: run.calls, effects: shared, ledger }
}

fn targets(r: &Ran) -> Vec<u32> {
    r.calls.iter().map(|c| c.target).collect()
}

#[test]
fn row_15_is_a_world_row_declaring_its_callees() {
    let row = SYSTEMS.iter().find(|r| r.entry == EFFECTS).unwrap();
    assert!(!row.is_seam());
    assert_eq!(row.callees().len(), 3);
    for callee in row.callees() {
        let covered = row.reads.union(row.writes);
        assert!(callee.reads.union(callee.writes).iter().all(|s| covered.contains(s)), "{}", callee.name);
    }
    let mut entries: Vec<u32> = row.callees().iter().map(|c| c.entry).collect();
    entries.sort_unstable();
    entries.dedup();
    assert_eq!(entries.len(), 3, "a callee is declared once");
    assert!(super::GUEST_CALLS.contains(&rows::UPDATE.entry));
}

/// Four effects in slots 0 to 3: a plain one (the update), one that
/// retires (the delete), one whose object is gone (the alive test deletes
/// it) and one that is culled (the end test stops it, and it updates).
#[test]
fn the_walk_calls_the_callees_in_retail_order() {
    let mut t = EffectTable::new(0x100, 0x6566);
    let plain = t.alloc(effect(0)).unwrap();
    let mut retiring = effect(flag::RETIRES);
    retiring.set_lifetime(NONE);
    retiring.set_systems(NONE);
    t.alloc(retiring).unwrap();
    let mut orphan = effect(0);
    orphan.set_object(0x7001_0002);
    orphan.set_systems(NONE);
    t.alloc(orphan).unwrap();
    let mut hidden = effect(0);
    hidden.set_flags(0);
    hidden.set_cluster(3);
    // Event systems left and no second list: the end test only marks it.
    hidden.set_lifetime(0x8000_0000);
    hidden.set_systems(NONE);
    let hidden = t.alloc(hidden).unwrap();
    // The orphan's object is not in the objects store, so the alive test
    // deletes it in Rust.
    let r = run_row(t, Some(Arc::new(Mutex::new(ObjectTable::default()))), answer);
    // The two deletes make no callout: the clear `177460` is Rust
    // (`sim_effects::systems::clear`). The cluster, seen and end tests are
    // Rust: the hidden effect's cull marks it stopped and it is updated.
    let want = vec![rows::UPDATE.entry, rows::UPDATE.entry];
    assert_eq!(targets(&r), want);
    // The update gets the handle on the stack and in `ebx`, and the tick length.
    let update = &r.calls[0];
    assert_eq!((update.args.as_slice(), update.ebx), ([plain.raw(), 0.25f32.to_bits()].as_slice(), Some(plain.raw())));
    // Every callee is made below the phase's frame.
    assert!(r.calls.iter().all(|c| c.reserve >= super::RESERVE));
    // The ledger counts each as a callout of row 15, and no guest phase.
    let index = SYSTEMS.iter().position(|r| r.entry == EFFECTS).unwrap();
    assert_eq!((r.ledger.callouts(index), r.ledger.total_calls()), (want.len() as u32, 0));
    // The two deleted effects are free, the culled one is marked seen,
    // stopped and retiring.
    let t = r.effects.lock().unwrap();
    assert_eq!((t.len(), t.handle_at(1), t.handle_at(2)), (2, None, None));
    let marks = flag::SEEN | flag::STOPPED | flag::RETIRES;
    assert_eq!(t.get(hidden).unwrap().flags() & marks, marks);
    assert!(t.get(plain).is_some());
}

/// With the object there, the effect takes its placement from the object's
/// body: its velocity and location words.
#[test]
fn the_alive_test_takes_the_objects_placement() {
    let mut objects = ObjectTable::default();
    let mut body = ObjectRecord::with_core(0, 1, 0x140);
    body.set_field(ObjectCore::BODY_FLAGS, 0x100);
    body.set_field(ObjectCore::VELOCITY, [1.0, 2.0, 3.0]);
    body.set_field(ObjectCore::LOCATION, [1, 2, 3, 4, 0xff, 0xff, 7, 8]);
    let object = objects.alloc(body).unwrap();
    let mut t = EffectTable::new(0x100, 0x6566);
    let mut e = effect(0);
    e.set_object(object.raw());
    let h = t.alloc(e).unwrap();
    let r = run_row(t, Some(Arc::new(Mutex::new(objects))), answer);
    // The object tests are Rust: the only callout is the update.
    assert_eq!(targets(&r), [rows::UPDATE.entry]);
    let t = r.effects.lock().unwrap();
    let e = t.get(h).unwrap();
    assert_eq!(e.offset(), [1.0, 2.0, 3.0]);
    assert_eq!((e.location(), e.cluster(), e.marker()), (0x0403_0201, 0xffff, 0x0807));
}

/// The alive test's object is in the store, but its parent is not: the root
/// walk panics by name.
#[test]
#[should_panic(expected = "is not in the objects store")]
fn a_parent_the_store_lacks_panics_by_name() {
    let mut objects = ObjectTable::default();
    let mut body = ObjectRecord::with_core(0, 1, 0x140);
    body.set_field(ObjectCore::PARENT, guest_layout::Datum(0x7001_0009));
    let object = objects.alloc(body).unwrap();
    let mut t = EffectTable::new(0x100, 0x6566);
    let mut e = effect(0);
    e.set_object(object.raw());
    t.alloc(e).unwrap();
    run_row(t, Some(Arc::new(Mutex::new(objects))), answer);
}

#[test]
fn a_nested_write_is_repaired_before_the_next_effect_even_on_the_last_partial_page() {
    use super::host::publish_view;
    let mut players = sim_players::PlayersState::default();
    let address = 0x600ffdu32;
    players.first_person.addr = address;
    players.first_person.bytes.fill(0x5a);
    let len = players.first_person.bytes.len();
    let mut guest = FakeGuest::new();
    guest.map(address & !4095, 0xb000);
    assert_eq!(publish_view(&mut guest, &players, false), Ok(len));
    assert_eq!(publish_view(&mut guest, &players, true), Ok(0));

    let nested = |m: &mut dyn GuestMemory, offset: usize| m.write(address + offset as u32, &[0x11]).unwrap();
    for offset in [0, 3, 0x2060, len - 1] {
        nested(&mut guest, offset);
        let mut reference = guest.clone();
        assert_eq!(publish_view(&mut reference, &players, false), Ok(len));
        assert_eq!(publish_view(&mut guest, &players, true), Ok(len));
        assert_eq!(guest.bytes(address, len), reference.bytes(address, len));
        assert_eq!(publish_view(&mut guest, &players, true), Ok(0));
    }
    // A refused comparison must take the same fault as a full publication.
    let mut missing = FakeGuest::new();
    let error = publish_view(&mut missing, &players, true).unwrap_err();
    assert!(error.write);
    assert_eq!(publish_view(&mut missing, &players, false), Err(error));
}
