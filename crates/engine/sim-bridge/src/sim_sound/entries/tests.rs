use super::*;
use guest_layout::entry::{self, EntryFuture, Regs};
use guest_layout::testing::FakeGuest;
use hooks::{Base, Registry, Switches};
use sim_sound::instances::{Flat, Permutation, PitchRange, Request, Scale, SoundTag, SourceParams, TagTable};
use sim_sound::looping::{LoopTag, Segment, TrackTag};
use sim_sound::owners::{NullOwners, Own, Owner};
use sim_sound::starts::{LOOP_GROUP, OWNER_BIT, SOUND_GROUP, SOUND_TABLE, STARTED_TABLE, StartOf};

use crate::sim_sound::request;

const STACK: u32 = 0x0030_0000;
const TIME: u32 = 0x0052_0000;
const SEEDS: u32 = 0x0052_0100;
const GLOBALS: u32 = TIME + 0x2800;
const RECORD: u32 = 0x0060_0000;
/// The map's tag entries and tag data ([`guest`], [`with_effect`]).
const TAGS: u32 = 0x0062_0000;
const SOUND_DEF: u32 = TAGS + 0x100;
const GESTALT_AT: u32 = TAGS + 0x200;
const BANKS: u32 = TAGS + 0x300;
const LIST_DEF: u32 = TAGS + 0x400;
const LIST_ROWS: u32 = TAGS + 0x500;
const SCENARIO_AT: u32 = TAGS + 0x800;
const TAG: TagIndex = TagIndex(0xe100_0001);

/// Levels that name their source as not ready.
struct Refusing;

impl Levels for Refusing {
    fn level(&self, _: TagIndex, _: &SourceParams) -> f32 {
        f32::NAN
    }
    fn refused(&self) -> Option<&'static str> {
        Some("test")
    }
}

fn tags() -> TagTable {
    let mut t = TagTable::default();
    t.sounds.insert(TAG, SoundTag { range_count: 1, promotion: 0xff, ..SoundTag::default() });
    for n in 2..=4 {
        t.sounds.insert(TagIndex(0xe100_0000 + n), SoundTag { range_count: 1, promotion: 0xff, ..SoundTag::default() });
    }
    t.ranges.push(PitchRange { natural: [0, 0], playable: [0, 0], first_permutation: 0, count: 1 });
    t.permutations.push(Permutation { skip: 0, length_ms: Some(100) });
    t
}

fn table(levels: Arc<dyn Levels + Send + Sync>) -> Shared {
    Arc::new(Mutex::new(Table::new(Arc::new(tags()), levels)))
}

/// A guest with the tick, the seed word, the sound globals (sound on) and
/// an empty objects array.
fn guest(tick: u32) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004e_0000, 0x1_0000).map(STACK - 0x8000, 0x1_0000).map(TIME, 0x4000).map(RECORD, 0x1000);
    g.put_u32(points::GAME_TIME.base, TIME).put_u32(TIME + 8, tick);
    g.put_u32(points::RANDOM_SEEDS.base, SEEDS).put_u32(SEEDS + 4, 0x1234_5678);
    g.put_u32(points::SOUND_GLOBALS.base, GLOBALS);
    for o in sg::ON {
        g.put_u8(GLOBALS + o, 1);
    }
    g.put_u32(points::OBJECTS.base, TIME + 0x2000);
    // The map's tags: tag 1 ([`TAG`]) of no group yet, its definition with
    // bank 0 and no promotion.
    g.map(TAGS, 0x1000).put_u32(points::TAG_ENTRIES.base, TAGS).put_u32(TAGS + 16 + 8, SOUND_DEF);
    g.put_u8(SOUND_DEF + 0xc, 0xff).put_u8(SOUND_DEF + 0xd, 0);
    g
}

fn regs() -> Regs {
    Regs { esp: STACK, ..Default::default() }
}

fn entry_of(body: Body) -> &'static Entry {
    ENTRIES.iter().find(|e| e.body == body).unwrap()
}

fn run_body(
    t: &Shared,
    body: Body,
    g: FakeGuest,
    regs: Regs,
    callee: impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs,
) -> entry::testing::Run {
    let t = Arc::clone(t);
    let e = entry_of(body);
    let f = move |cx: Cx| -> EntryFuture { Box::pin(run(cx, Arc::clone(&t), e)) };
    entry::testing::run(&f, g, regs, callee)
}

fn run_phase(t: &Shared, g: FakeGuest) -> entry::testing::Run {
    let t = Arc::clone(t);
    let f = move |cx: Cx| -> EntryFuture {
        let t = Arc::clone(&t);
        Box::pin(async move { phase(&cx, &t).await })
    };
    entry::testing::run(&f, g, regs(), |_, _| Regs::default())
}

/// The addresses in the first column of the doc's "Entries" table.
fn doc_entries() -> Vec<u32> {
    let doc = include_str!("../../../../../../docs/engine/sim-sound/sound-instances.md");
    let section = doc.split_once("\n## Entries\n").expect("the Entries section").1;
    let rows = section.lines().skip_while(|line| !line.starts_with("| Entry |"))
        .take_while(|line| line.starts_with('|'));
    let mut out = Vec::new();
    for row in rows.filter(|line| line.starts_with("| `0x")) {
        let first = row.split('|').nth(1).unwrap();
        for word in first.split('`').filter(|w| w.starts_with("0x")) {
            // An address, then maybe its argument list: `0x1264c0(flags)`.
            let hex: String = word[2..].chars().take_while(char::is_ascii_hexdigit).collect();
            out.push(u32::from_str_radix(&hex, 16).unwrap());
        }
    }
    out
}

#[test]
fn every_outside_entry_has_a_rust_body() {
    let doc = doc_entries();
    assert!(doc.len() >= 20, "{doc:x?}");
    for addr in &doc {
        assert!(body(*addr).is_some(), "{addr:#x} has no body");
    }
    let mut ours: Vec<u32> = ENTRIES.iter().map(|e| e.point.base).collect();
    let mut want = doc.clone();
    ours.sort();
    want.sort();
    assert_eq!(ours, want, "ENTRIES is the doc's table");
    // Every entry is hooked by the table on every run, the defaults and
    // a spec that turns everything it can off alike.
    for spec in ["", "-impl.sim"] {
        let mut r = Registry::new(Switches::parse(spec).unwrap());
        r.add(&SoundTable::new(table(Arc::new(Refusing)))).unwrap();
        let plan = r.build(&Base).unwrap();
        for e in ENTRIES {
            let chain = plan.chains.get(&e.point.base);
            let hooked = chain.is_some_and(|c| {
                c.implement.as_ref().is_some_and(|h| h.label == "sound table")
                    || c.before.iter().any(|h| h.label == "sound table")
            });
            assert!(hooked, "{spec}: {}", e.point.name);
        }
    }
}

/// The table's sounds are the world's sound section: a save carries them
/// and a restore into another world puts them in that world's table.
#[test]
fn the_world_saves_the_tables_sounds_and_restores_them_into_its_table() {
    let a = table(Arc::new(Refusing));
    let request = Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) };
    lock(&a).sounds.admit(&mut Rng::new(1), &tags(), request, 0).unwrap();
    let saved = crate::world::with_table(Arc::clone(&a)).save();
    let b = table(Arc::new(Refusing));
    let mut world = crate::world::with_table(Arc::clone(&b));
    assert_ne!(world.save(), saved, "an empty table saves another section");
    world.restore_into(&saved).unwrap();
    assert!(!lock(&b).sounds.instances().is_empty());
    assert_eq!(lock(&b).sounds.encode(), lock(&a).sounds.encode());
    assert_eq!(world.save(), saved);
}

#[test]
fn create_and_drop_are_the_lifecycle_and_reset_the_table() {
    // The guest's create and dispose are not called: the bodies are
    // `lifecycle`'s (its tests cover the globals). With the count above 1
    // both only count, and each leaves a fresh table.
    for body in [Body::Create, Body::Drop] {
        let t = table(Arc::new(Refusing));
        lock(&t).sounds.admit(&mut Rng::new(1), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
        let mut g = guest(0);
        g.put_u32(crate::sim_sound::lifecycle::REFCOUNT, 2);
        let r = run_body(&t, body, g, regs(), |c, _| panic!("{body:?} called {:#x}", c.target));
        assert_eq!(r.result, Ok(Ret::new(0, 0)));
        assert!(r.calls.is_empty());
        assert!(lock(&t).sounds.instances().is_empty(), "{body:?}: a fresh table");
    }
}

#[test]
fn the_sound_phase_runs_once_per_tick_number() {
    let t = table(Arc::new(Flat(10.0)));
    let h = lock(&t).sounds.admit(&mut Rng::new(1), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    let r = run_phase(&t, guest(1));
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    run_phase(&t, guest(1));
    assert_eq!(lock(&t).ledger.phase_runs, 1, "the same tick number steps once");
    assert!(lock(&t).sounds.live(h));
    // 100 ms is three ticks: it plays out on tick 3.
    run_phase(&t, guest(3));
    let t = lock(&t);
    assert_eq!(t.ledger.phase_runs, 2);
    assert!(!t.sounds.live(h));
    assert_eq!(t.sounds.counters().ended(Reason::PlayedOut), 1);
    assert_eq!(t.counters()["sound.ended.played_out"], 1);
    assert_eq!(t.outbox.len(), 2, "the start and the end wait for the service");
}

/// A loop its owner never reaches again is stale to retail's `0x21b0e0` only
/// in a frame a sound pass ran (`+0x7e`).
#[test]
fn a_stale_loop_is_freed_only_after_a_sound_pass_ran() {
    let t = loop_table();
    let _ = loop_update(&t, loop_call(0, LOOP_TAG, 0x55, 0, 0, 0.0, 1));
    let h = lock(&t).sounds.loop_find(LOOP_TAG, 0x55).expect("the owner's loop");
    let pass = |tick: u32, ran: bool| {
        let mut g = guest(tick);
        g.put_u8(GLOBALS + sg::PASS, u8::from(ran));
        g
    };
    // The first check after a start finds it touched; the touch is spent.
    run_phase(&t, pass(1, true));
    assert!(lock(&t).sounds.loops().get(h).is_some());
    // No pass ran (a menu, a pause, a cinematic): nobody could reach it, so it stays.
    for tick in 2..6 {
        run_phase(&t, pass(tick, false));
    }
    assert!(lock(&t).sounds.loops().get(h).is_some_and(|l| !l.stopping), "no pass, no free");
    // A pass ran and reached nothing: now it is stale.
    run_phase(&t, pass(6, true));
    assert!(lock(&t).sounds.loops().get(h).is_none(), "a pass that missed it frees it");
    // `sim.ledger` tells a loop never asked for from one started and then
    // left: one call, one start, one stale free.
    let c = lock(&t).counters();
    assert_eq!((c["sound.loop_calls"], c["sound.loop_starts"], c["sound.loops_freed_stale"]), (1, 1, 1));
    // Its sound goes with it (`0x21bf00`: the owner is not there), so no
    // music of a loop that left plays on beside the next one.
    assert!(lock(&t).sounds.instances().is_empty(), "the freed loop's sound ends in the same step");
}

/// Map A's loop and its sound are gone when map B starts (`0x1257b0`), and
/// the same loop asked for on map B sounds once.
#[test]
fn a_loop_started_on_map_a_is_stopped_when_map_b_starts() {
    let t = loop_table();
    let _ = loop_update(&t, loop_call(0, LOOP_TAG, 0x55, 0, 0, 0.0, 1));
    let a = lock(&t).sounds.loop_find(LOOP_TAG, 0x55).expect("map A's loop");
    {
        let t = lock(&t);
        assert_eq!((t.sounds.loops().len(), t.sounds.instances().len()), (1, 1));
    }
    let driver = RECORD + 0x1000;
    let mut g = guest(1);
    g.map(RECORD + 0x1000, 0x4000).map(0x0041_0000, 0x1000).map(0x0051_e000, 0x1000).map(0x0050_2000, 0x1000);
    g.put_u32(0x0041_1690, RECORD + 0x80).put_u32(0x0051_ebe4, driver).put_u32(0x004e_d288, RECORD + 0x100);
    let r = run_body(&t, Body::MapDispose, g, regs(), |_, _| Regs::default());
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    {
        let t = lock(&t);
        assert!(t.sounds.loops().get(a).is_none(), "the loop is deleted");
        assert!(t.sounds.instances().is_empty(), "its sound is cleared");
        assert!(t.outbox.is_empty(), "the flushed loop cannot reach the next map's mixer");
        assert_eq!(t.counters()["sound.loops_deleted"], 1);
    }
    // Map B asks for the music again: one loop, one sound.
    let _ = loop_update(&t, loop_call(2, LOOP_TAG, 0x55, 0, 0, 0.0, 1));
    let t = lock(&t);
    assert_eq!((t.sounds.loops().len(), t.sounds.instances().len()), (1, 1));
}

#[test]
fn a_units_line_end_clears_its_line_slot_with_no_guest_call() {
    // Object 5, salt 1, a biped; its dialogue state at +0x100.
    const UNIT: u32 = 0x0001_0005;
    let (objects, headers, object, dialogue) = (TIME + 0x2000, TIME + 0x3000, TIME + 0x3400, TIME + 0x3800);
    let t = table(Arc::new(Flat(10.0)));
    let h = lock(&t).sounds.admit(&mut Rng::new(7), &tags(), Request { owner: Owner::Unit(UNIT), selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    let mut g = guest(3);
    g.put_u32(objects + 0x38, 16).put_u32(objects + 0x24, 12).put_u32(objects + 0x44, headers);
    g.put_u16(headers + 5 * 12, 1).put_u32(headers + 5 * 12 + 8, object);
    g.put_u16(object + 0x33e, 0x100).put_u32(object + 0x100 + 0x38, TAG.0);
    g.put_u32(units::DIALOGUE, dialogue).put_u8(dialogue + units::DIALOGUE_ON, 1);
    let t2 = Arc::clone(&t);
    let f = move |cx: Cx| -> EntryFuture {
        let t = Arc::clone(&t2);
        Box::pin(async move { phase(&cx, &t).await })
    };
    let r = entry::testing::run(&f, g, regs(), |c, _| panic!("no guest call: {:#x}", c.target));
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert!(!lock(&t).sounds.live(h), "100 ms plays out on tick 3");
    assert_eq!(r.guest.u32(object + 0x100 + 0x38), Ok(NONE), "the unit forgot its line");
}

#[test]
fn the_hash_is_the_same_with_any_host() {
    // Object 5 is live: index 5 of a 16-row array, salt 1.
    const UNIT: u32 = 0x0001_0005;
    const PERMS: u32 = TIME + 0x3c00;
    let t = table(Arc::new(Flat(10.0)));
    let mut plain = Sounds::new();
    for s in [&mut lock(&t).sounds, &mut plain] {
        for owner in [Owner::None, Owner::Unit(UNIT)] {
            s.admit(&mut Rng::new(7), &tags(), Request { owner, selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
        }
    }
    for tick in 1..5 {
        let mut g = guest(tick);
        let objects = TIME + 0x2000;
        g.put_u32(objects + 0x38, 16).put_u32(objects + 0x24, 12).put_u32(objects + 0x44, TIME + 0x3000);
        // The header names a weapon's body (type 2, not a unit) with no
        // parent and a BSP location: alive for `0x18c3b0`, which needs no
        // payload here, and not a unit for the mouth.
        g.put_u16(TIME + 0x3000 + 5 * 12, 1).put_u8(TIME + 0x3000 + 5 * 12 + 3, 2);
        g.put_u32(TIME + 0x3000 + 5 * 12 + 8, TIME + 0x3d00).put_u32(TIME + 0x3d00 + 0x14, NONE);
        // The tag's first range is 0, its permutation row at PERMS.
        g.put_u32(points::TAG_ENTRIES.base, TIME + 0x3800).put_u32(TIME + 0x3800 + 16 + 8, TIME + 0x3900);
        g.put_u32(GESTALT, TIME + 0x3a00).put_u32(TIME + 0x3a00 + 0x24, TIME + 0x3b00).put_u32(TIME + 0x3a00 + 0x2c, PERMS);
        // The unit's header names no object data, so the native mouth
        // stops at its unit test and asks the guest nothing.
        let r = run_phase(&t, g);
        assert!(r.calls.iter().all(|c| c.target != UNIT_MOUTH && c.target != crate::sim_sound::mouth::CACHE_TOUCH));
        plain.step(tick, &mut NullOwners);
    }
    // The guest host and the null one end the same sounds on the same
    // ticks: the table hashes the same.
    assert_eq!(lock(&t).sounds.section_hash(), plain.section_hash());
    assert!(lock(&t).sounds.instances().is_empty());
    assert_eq!(lock(&t).ledger.mouth_calls, 2, "ticks 1 and 2 made the unit's mouth");
    // The service hands the events over and changes nothing hashed.
    let before = lock(&t).sounds.section_hash();
    run_body(&t, Body::Service, guest(5), regs(), |_, _| Regs::default());
    assert_eq!(lock(&t).sounds.section_hash(), before);
    assert!(lock(&t).ledger.service_events > 0);
}

#[test]
fn the_null_scene_advances_the_sound_clock_and_drains_the_same_events() {
    let service = |skip| {
        let t = table(Arc::new(Flat(10.0)));
        let request = Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) };
        lock(&t).sounds.admit(&mut Rng::new(1), &tags(), request, 0).unwrap();
        run_phase(&t, guest(1));
        let mut table = lock(&t);
        table.levels = None;
        table.skip_null_scene = skip;
        let mut g = guest(1);
        let ticks = TIME + 0x3000;
        g.put_u32(crate::sim_sound::clock::TICK_COUNT_IMPORT, ticks).put_u32(ticks, 123);
        g.put_u32(GLOBALS + 0x80, 100).put_u32(GLOBALS + 0x84, 10);
        table.service(&mut g, 1, [None; 4]);
        assert_eq!(g.u32(GLOBALS + 0x84), Ok(33));
        assert!(table.outbox.is_empty());
        assert!(table.ledger.service_events > 0);
        (table.ledger.service_events, table.sounds.section_hash(), g.u32(SEEDS + 4))
    };
    assert_eq!(service(false), service(true));
}

/// What the host hears, in order.
struct Recorder(Arc<Mutex<Vec<String>>>);

impl TableHost for Recorder {
    fn event(&mut self, e: &TableEvent) {
        let kind = match e {
            TableEvent::Started { .. } => "start",
            TableEvent::Stopped { .. } => "stop",
            TableEvent::Ended { .. } => "end",
        };
        self.0.lock().unwrap().push(format!("{kind} {:#x}", e.handle().raw()));
    }
    fn frame(&mut self, s: &Scene) {
        self.0.lock().unwrap().push(format!("frame {} {}", s.tick, s.sources.len()));
    }
}

#[test]
fn the_service_hands_the_host_the_events_in_the_tables_order_then_the_scene() {
    let t = table(Arc::new(Flat(10.0)));
    let log = Arc::new(Mutex::new(Vec::new()));
    lock(&t).skip_null_scene = true; // A connected mixer still gets every frame.
    lock(&t).set_host(Box::new(Recorder(Arc::clone(&log))));
    let request = Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) };
    // 100 ms: plays out on tick 3.
    let a = lock(&t).sounds.admit(&mut Rng::new(1), &tags(), request, 0).unwrap();
    run_phase(&t, guest(1));
    let b = lock(&t).sounds.admit(&mut Rng::new(2), &tags(), request, 2).unwrap();
    assert!(lock(&t).sounds.stop(b, 2, 3, &mut NullOwners));
    run_phase(&t, guest(3));
    assert!(log.lock().unwrap().is_empty(), "the phase hands nothing over");
    run_body(&t, Body::Service, guest(3), regs(), |_, _| Regs::default());
    let (a, b) = (a.raw(), b.raw());
    assert_eq!(
        *log.lock().unwrap(),
        [format!("start {a:#x}"), format!("start {b:#x}"), format!("stop {b:#x}"), format!("end {a:#x}"), "frame 3 1".to_owned()],
        "the tick's calls, then the ends, then the scene with the one sound left",
    );
}

/// The record the start reads: explicit selection (flag bit 10).
fn record(g: &mut FakeGuest) {
    g.put_u32(RECORD, 1 << 10).put_u16(RECORD + 0x9c, 0).put_u16(RECORD + 0x9e, 0);
}

fn start(levels: Arc<dyn Levels + Send + Sync>, open: bool) -> (Shared, entry::testing::Run) {
    let t = table(levels);
    let mut g = with_tag(guest(4));
    record(&mut g);
    with_gate(&mut g, open);
    let r = run_body(&t, Body::StartRecord, g, Regs { eax: RECORD, ..regs() }, no_calls);
    (t, r)
}

/// No guest call: the gate and the rule run in Rust.
fn no_calls(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    panic!("unexpected call {:#x}", c.target)
}

const GATE_DEFAULTS: u32 = TAGS + 0xc00;
const GATE_SCALES: u32 = TAGS + 0xd00;
const GATE_ROWS: u32 = TAGS + 0xe00;
const GATE_GLOBALS: u32 = TAGS + 0xf00;
const GATE_CLASSES: u32 = TAGS + 0x1000;
const GATE_STATES: u32 = TAGS + 0x1200;
const GATE_USERS: u32 = TAGS + 0x1300;

/// What `0x126c30` reads for [`TAG`] (`crate::sim_sound::gate`), and the
/// image constants it reads (test values). Open: the class plays, a chance
/// of -1 never skips, 0 dB at the first mapped user (3), over a floor of
/// -64. Closed: the class does not play.
fn with_gate(g: &mut FakeGuest, open: bool) {
    use crate::sim_sound::gate::{CLOSE, FLOOR, ONE, SEED_SCALE, SHORTEST};
    g.put_f32(FLOOR, -64.0).put_f32(SHORTEST, 0.001).put_f32(ONE, 1.0).put_f32(CLOSE, 0.0625).put_f32(SEED_SCALE, 1.0 / 65536.0);
    g.put_u8(SOUND_DEF + 5, u8::from(open)).put_u8(SOUND_DEF + 0xa, 1);
    g.put_u32(GESTALT, GESTALT_AT).put_u32(GESTALT_AT + 4, GATE_DEFAULTS).put_u32(GESTALT_AT + 0xc, GATE_SCALES);
    g.put_u32(GESTALT_AT + 0x24, GATE_ROWS).put_u16(GATE_ROWS + 0xa, 1);
    g.put_f32(GATE_DEFAULTS, 1.0).put_f32(GATE_DEFAULTS + 4, 10.0).put_f32(GATE_DEFAULTS + 8, -1.0);
    g.put_f32(GATE_SCALES + 0xc, 1.0).put_f32(GATE_SCALES + 0x10, 1.0);
    // Class 0: the globals' sound classes are tag 5's; its runtime state
    // takes no ducking.
    g.put_u32(points::GLOBALS_TAG.base, GATE_GLOBALS).put_u32(GATE_GLOBALS + 0xc0, 1).put_u32(GATE_GLOBALS + 0xc4, GATE_GLOBALS + 0x40);
    g.put_u32(GATE_GLOBALS + 0x44, 5).put_u32(TAGS + 5 * 16 + 8, GATE_CLASSES).put_u32(GATE_CLASSES + 4, GATE_CLASSES + 0x100);
    g.map(GATE_CLASSES + 0x100, 0x100);
    g.put_u32(crate::sim_sound::levels::CLASS_STATES, GATE_STATES).put_u8(GATE_STATES + 0xc, 1);
    g.put_u32(points::PLAYER_GLOBALS.base, GATE_USERS);
    for n in 0..3 {
        g.put_u32(GATE_USERS + 0xc + 4 * n, NONE);
    }
    g.put_u32(GATE_USERS + 0x18, 0);
}

/// The record the last component admission built (its flags and `+0x58`).
fn component_record(r: &entry::testing::Run) -> (u32, u32) {
    let record = STACK - start_layer::FRAME;
    (r.guest.u32(record).unwrap(), r.guest.u32(record + 0x58).unwrap())
}

fn with_tag(mut g: FakeGuest) -> FakeGuest {
    g.put_u32(STACK + 4, TAG.0);
    g
}

#[test]
fn a_start_record_is_admitted_into_the_table() {
    let t = table(Arc::new(Flat(10.0)));
    let mut g = with_tag(guest(4));
    record(&mut g);
    with_gate(&mut g, true);
    // The sound's tag is of no group: no effect, no start row.
    let r = run_body(&t, Body::StartRecord, g, Regs { eax: RECORD, ..regs() }, no_calls);
    let handle = r.result.unwrap().eax;
    assert_ne!(handle, NONE);
    let t = lock(&t);
    let i = t.sounds.get(Handle::from_raw(handle)).unwrap();
    assert_eq!((i.tag, i.start, i.options.channel), (TAG, 4, 3));
    assert_eq!(t.ledger.draws, 2, "the gain and pitch draws");
    assert_ne!(r.guest.u32(SEEDS + 4), Ok(0x1234_5678), "the seed word moved");
    assert_eq!(t.ledger.entry_guest_calls, 0, "the gate is Rust");
    assert!(t.sounds.starts().is_empty());
}

#[test]
fn a_start_in_its_promotions_cooldown_is_refused_by_the_rule_in_rust() {
    let t = table(Arc::new(Flat(10.0)));
    let mut g = with_tag(guest(4));
    record(&mut g);
    // Promotion 0: one enabled rule, threshold 5, active and cooling down
    // to clock 50; the clock is 10.
    let (p, rules, counters) = (TAGS + 0x900, TAGS + 0xa00, TAGS + 0xb00);
    g.put_u8(SOUND_DEF + 0xc, 0).put_u32(GESTALT, GESTALT_AT).put_u32(GESTALT_AT + 0x4c, p);
    g.put_u32(p, 1).put_u32(p + 4, rules).put_u32(p + 8, 1).put_u32(p + 0xc, counters);
    g.put_u32(p + 0x10, 0).put_u32(p + 0x18, 50);
    g.put_u16(rules + 2, 1).put_u32(rules + 8, 5);
    g.put_u32(GLOBALS + 0x84, 10);
    with_gate(&mut g, true);
    let r = run_body(&t, Body::StartRecord, g, Regs { eax: RECORD, ..regs() }, no_calls);
    assert_eq!(r.result.unwrap().eax, NONE);
    assert!(lock(&t).sounds.instances().is_empty());
    assert_eq!(r.guest.u32(p + 0x14), Ok(10), "the rule kept the clock it saw");
    assert_eq!(lock(&t).ledger.refused_unreadable, 0);
    assert_eq!(lock(&t).ledger.starts.rule_refused, 1, "the rule's refusal is counted");
}

#[test]
fn a_start_refuses_by_name_when_its_levels_do() {
    let (t, r) = start(Arc::new(Refusing), true);
    assert_eq!(r.result.unwrap().eax, NONE);
    let t = lock(&t);
    assert_eq!(t.ledger.refused_no_level, 1);
    assert_eq!(t.ledger.draws, 0, "a refusal takes no draw");
    assert!(t.sounds.instances().is_empty());
    // A closed gate admits nothing and calls no rule.
    let (t, r) = start(Arc::new(Flat(10.0)), false);
    assert_eq!(r.result.unwrap().eax, NONE);
    assert!(r.calls.is_empty());
    assert!(lock(&t).sounds.instances().is_empty());
}

/// Each start the path refuses before the admission is counted by name:
/// retail's -1 (`0x21d110`) says nothing, so `audio.voices`' `starts`
/// names where a script's sound stopped.
#[test]
fn a_refused_start_is_counted_by_its_step() {
    // Admitted: one request, no refusal.
    let (t, r) = start(Arc::new(Flat(10.0)), true);
    assert_ne!(r.result.unwrap().eax, NONE);
    let p = lock(&t).start_path();
    assert_eq!(p.counters, StartCounters { requested: 1, ..StartCounters::default() });
    assert_eq!((p.admitted, p.playing, p.host_connected), (1, 1, false), "the test table has no mixer");
    let notes: Vec<_> = lock(&t).ledger.requests.iter().map(|n| n.outcome).collect();
    assert_eq!(notes, ["admitted"], "`audio.requests` keeps the request");
    // The class does not play: the gate's reason 5.
    let (t, _) = start(Arc::new(Flat(10.0)), false);
    assert_eq!(lock(&t).ledger.starts, StartCounters { requested: 1, gate_off: 1, ..StartCounters::default() });
    let notes: Vec<_> = lock(&t).ledger.requests.iter().map(|n| n.outcome).collect();
    assert_eq!(notes, ["gate_off"]);
    // The sound system off (globals `+0x7a` clear, as a map's dispose
    // leaves it): refused before the gate.
    let t = table(Arc::new(Flat(10.0)));
    let mut g = with_tag(guest(4));
    record(&mut g);
    with_gate(&mut g, true);
    g.put_u8(GLOBALS + 0x7a, 0);
    let r = run_body(&t, Body::StartRecord, g, Regs { eax: RECORD, ..regs() }, no_calls);
    assert_eq!(r.result.unwrap().eax, NONE);
    let t = lock(&t);
    assert_eq!(t.ledger.starts, StartCounters { requested: 1, sound_off: 1, ..StartCounters::default() });
    assert_eq!(t.counters().get("sound.start.sound_off"), Some(&1));
    assert_eq!(t.ledger.requests.back().map(|n| n.outcome), Some("sound_off"));
    assert_eq!(t.ledger.draws, 0, "the gate's skip draw is not taken");
}

/// An admitted sound that leaves the table is named by its end, so a run
/// whose `playing` stays 0 with `admitted` climbing says which end took
/// them (`audio.voices`' `starts`).
#[test]
fn the_start_path_names_how_admitted_sounds_ended() {
    let (t, r) = start(Arc::new(Flat(10.0)), true);
    let handle = Handle::from_raw(r.result.unwrap().eax);
    let p = lock(&t).start_path();
    assert_eq!(p.ended.len(), Reason::ALL.len(), "every end is listed, at 0");
    assert!(p.ended.values().all(|&n| n == 0));
    assert_eq!((p.loops, p.loop_calls, p.loops_freed_stale), (0, 0, 0));
    assert!(p.host.is_empty(), "the test table's host counts nothing");
    lock(&t).sounds.finish(handle, Reason::OwnerGone, 2, &mut NullOwners);
    let p = lock(&t).start_path();
    assert_eq!((p.admitted, p.playing), (1, 0));
    assert_eq!(p.ended.get("owner_gone"), Some(&1));
    assert_eq!(p.ended.get("played_out"), Some(&0));
}

#[test]
fn the_gates_answers_map_to_their_counters() {
    use crate::sim_sound::gate::{Gate, Refusal};
    let mut c = StartCounters::default();
    assert!(c.gate(&Gate { refused: None, listener: Some(0) }));
    assert_eq!(c, StartCounters::default(), "a start the gate passes counts nothing here");
    for g in [
        Gate { refused: Some(Refusal::Off), listener: None },
        Gate { refused: Some(Refusal::Skipped), listener: None },
        Gate { refused: Some(Refusal::Inaudible), listener: None },
        Gate { refused: Some(Refusal::Inaudible), listener: Some(NONE) },
        Gate { refused: Some(Refusal::Inaudible), listener: Some(2) },
    ] {
        assert!(!c.gate(&g));
    }
    assert_eq!(
        c,
        StartCounters { gate_off: 1, gate_skipped: 1, gate_no_listener: 1, gate_inaudible: 2, ..StartCounters::default() },
        "no listener is 0x127d00's -1; a class that does not play or a level under the floor is inaudible",
    );
}

#[test]
fn a_stop_fades_the_sound_and_stop_all_clears_the_playing_ones() {
    let t = table(Arc::new(Flat(10.0)));
    let h = lock(&t).sounds.admit(&mut Rng::new(1), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    lock(&t).sounds.admit(&mut Rng::new(2), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    let r = run_body(&t, Body::Stop, guest(1), Regs { ebx: h.raw(), ..regs() }, |_, _| Regs::default());
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert!(matches!(lock(&t).sounds.get(h).unwrap().phase, sim_sound::owners::Phase::Fading { since: 1, .. }));
    run_body(&t, Body::StopAll, guest(1), regs(), |_, _| Regs::default());
    // `0x126400` finishes the sounds whose state byte is 0 only: the fading one stays.
    let t = lock(&t);
    assert_eq!(t.sounds.instances().len(), 1);
    assert!(t.sounds.get(h).is_some());
    assert_eq!(t.sounds.counters().ended(Reason::Cleared), 1);
}

#[test]
fn stop_all_deletes_every_start_row_before_it_finishes_the_sounds() {
    let t = table(Arc::new(Flat(10.0)));
    lock(&t).sounds.start_new(sim_sound::starts::Start::tag(0x1000, 1.0, 0)).unwrap();
    lock(&t).sounds.start_new(sim_sound::starts::Start::tag(0x2000, 1.0, 0)).unwrap();
    run_body(&t, Body::StopAll, guest(1), regs(), |_, _| Regs::default());
    assert!(lock(&t).sounds.starts().is_empty(), "`0x21d4d0` frees the rows");
}

#[test]
fn a_refused_entry_is_counted_by_its_address() {
    let t = table(Arc::new(Flat(10.0)));
    lock(&t).refuse(0x21d390);
    let c = lock(&t).counters();
    assert_eq!(c["sound.refused_entry"], 1);
    assert_eq!(c["sound.refused_entry.0x21d390"], 1);
    // No body refuses today.
    for e in ENTRIES {
        assert_eq!(e.body.refusal(), None, "{}", e.point.name);
    }
}

#[test]
fn the_environment_and_the_first_listener_are_the_guests_words() {
    let t = table(Arc::new(Flat(10.0)));
    let mut g = guest(0);
    g.put_u32(GLOBALS + sg::ENV, 7).put_u32(GLOBALS + sg::ENV_NEXT, 9);
    let r = run_body(&t, Body::Environment, g, Regs { ecx: 8, ..regs() }, |_, _| Regs::default());
    assert_eq!((r.guest.u32(GLOBALS + sg::ENV), r.guest.u32(GLOBALS + sg::ENV_NEXT)), (Ok(8), Ok(7)));
    // User 1 is the first mapped; its listener is active.
    let mut g = guest(0);
    let users = TIME + 0x1000;
    g.put_u32(points::PLAYER_GLOBALS.base, users);
    for u in 0..4 {
        g.put_u32(users + 0xc + 4 * u, if u == 1 { 0 } else { NONE });
    }
    let listener = GLOBALS + sg::LISTENERS + sg::LISTENER;
    g.put_u8(listener + sg::LISTENER_ACTIVE, 1);
    let r = run_body(&t, Body::FirstListener, g, regs(), |_, _| Regs::default());
    assert_eq!(r.result, Ok(Ret::new(listener, 0)));
}

#[test]
fn a_pause_records_the_kernel_tick_count_with_no_guest_call() {
    let t = table(Arc::new(Flat(10.0)));
    let mut g = guest(0);
    let ticks = TIME + 0x3000;
    g.put_u32(crate::sim_sound::clock::TICK_COUNT_IMPORT, ticks).put_u32(ticks, 98_765).put_u8(GLOBALS + sg::PAUSED, 1);
    let r = run_body(&t, Body::Paused, g, Regs { eax: 1, ..regs() }, |c, _| panic!("no guest call: {:#x}", c.target));
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert_eq!(r.guest.u8(GLOBALS + sg::PAUSED), Ok(0));
    assert_eq!(r.guest.u32(GLOBALS + sg::PAUSE_TIME), Ok(98_765));
    assert_eq!(r.guest.u8(GLOBALS + sg::BUSY), Ok(0));
}

#[test]
fn the_range_word_is_read_only_for_a_class_with_flag_bit_5() {
    let t = table(Arc::new(Flat(10.0)));
    // The tag's class 0 row in the sound globals tag's classes.
    let (tag, range, classes) = (TIME + 0x3000, TIME + 0x3100, TIME + 0x3200);
    let mut g = guest(0);
    g.put_u32(points::GLOBALS_TAG.base, TIME + 0x3300).put_u32(TIME + 0x3300 + 0xc0, 1).put_u32(TIME + 0x3300 + 0xc4, TIME + 0x3400);
    g.put_u32(TIME + 0x3404, 2).put_u32(points::TAG_ENTRIES.base, TIME + 0x3500).put_u32(TIME + 0x3500 + 2 * 16 + 8, TIME + 0x3600);
    g.put_u32(TIME + 0x3604, classes).put_u16(range + 6, 12);
    let mut stack = g.clone();
    stack.put_u32(STACK + 4, range).put_u32(STACK + 8, tag);
    let r = run_body(&t, Body::HistoryLast, stack.clone(), regs(), |_, _| panic!("no guest call"));
    assert_eq!(r.result, Ok(Ret::new(NONE, 8)), "flag bit 5 clear");
    stack.put_u8(classes + 0xa, 1 << 5);
    let r = run_body(&t, Body::HistoryLast, stack, regs(), |_, _| panic!("no guest call"));
    assert_eq!(r.result, Ok(Ret::new(12, 8)));
    let _ = tag;
}

const LOOP_TAG: TagIndex = TagIndex(0xe200_0002);
const SOURCE: u32 = RECORD + 0x400;

/// One track whose loop segment is [`TAG`].
fn loop_table() -> Shared {
    let mut t = tags();
    t.scales.push(Scale { pitch: [0, 0] });
    let mut segments = [None; Segment::COUNT];
    segments[usize::from(Segment::LOOP.0)] = Some(TAG);
    let track = TrackTag { flags: 0, segments, gain: 0.0, fade_in: 0.0, crossfade: 0.0, fade_out: 0.1 };
    t.loops.insert(LOOP_TAG, LoopTag { tracks: vec![track], details: vec![] });
    Arc::new(Mutex::new(Table::new(Arc::new(t), Arc::new(Flat(10.0)))))
}

/// `0x21a250`'s eight arguments on the stack, the source record at [`SOURCE`].
fn loop_call(tick: u32, tag: TagIndex, owner: u32, mode: u32, flags: u32, fade: f32, word5: u32) -> FakeGuest {
    let mut g = guest(tick);
    g.put_u32(SOURCE + 20, word5);
    for (i, word) in [tag.0, 0, owner, 0, SOURCE, mode, flags, fade.to_bits()].into_iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, word);
    }
    g
}

fn loop_update(t: &Shared, g: FakeGuest) -> Ret {
    run_body(t, Body::LoopUpdate, g, regs(), |_, _| panic!("the loop update calls nothing")).result.unwrap()
}

#[test]
fn a_loop_update_starts_keeps_and_stops_the_loop_of_an_owner() {
    let t = loop_table();
    assert_eq!(loop_update(&t, loop_call(0, LOOP_TAG, 0x55, 0, 0, 0.0, 1)), Ret::new(0, 32), "started");
    let h = lock(&t).sounds.loop_find(LOOP_TAG, 0x55).expect("the owner's loop");
    let primary = lock(&t).sounds.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(lock(&t).sounds.get(primary).unwrap().tag, TAG);
    // Kept: the same loop, its new source.
    assert_eq!(loop_update(&t, loop_call(1, LOOP_TAG, 0x55, 1, 0, 0.0, 2)), Ret::new(0, 32));
    assert_eq!(lock(&t).sounds.loops().len(), 1);
    assert_eq!(lock(&t).sounds.loops().get(h).unwrap().source.0[5], 2);
    // Another owner has none to stop.
    assert_eq!(loop_update(&t, loop_call(1, LOOP_TAG, 0x56, 2, 0, 0.0, 2)), Ret::new(1, 32));
    // The stop fades it over the given fade; a second stop does nothing.
    assert_eq!(loop_update(&t, loop_call(2, LOOP_TAG, 0x55, 2, 0, 0.5, 2)), Ret::new(0, 32));
    assert!(lock(&t).sounds.loops().get(h).unwrap().stopping);
    assert!(matches!(lock(&t).sounds.get(primary).unwrap().phase, sim_sound::owners::Phase::Fading { since: 2, until: 17 }));
    assert_eq!(loop_update(&t, loop_call(3, LOOP_TAG, 0x55, 2, 0, 0.5, 2)), Ret::new(0, 32));
    // No tag: done, and the source is not read.
    let mut g = loop_call(3, TagIndex(NONE), 0x55, 0, 0, 0.0, 2);
    g.put_u32(STACK + 4 + 16, 0x0bad_0000);
    assert_eq!(loop_update(&t, g), Ret::new(1, 32));
    assert_eq!(lock(&t).ledger.refused_unreadable, 0);
    // Five calls with a tag (the tagless one is not counted), one start.
    assert_eq!({ let l = lock(&t); (l.ledger.loop_calls, l.ledger.loop_starts) }, (5, 1));
}

#[test]
fn a_shared_loop_with_a_spatial_source_is_one_for_every_owner() {
    let t = loop_table();
    let def = TIME + 0x3600;
    let with_def = |mut g: FakeGuest| {
        g.put_u32(points::TAG_ENTRIES.base, TIME + 0x3500).put_u32(TIME + 0x3500 + 2 * 16 + 8, def).put_u8(def, 0x80);
        g.put_u32(SOURCE, 1 << 24);
        g
    };
    for owner in [1, 2] {
        assert_eq!(loop_update(&t, with_def(loop_call(0, LOOP_TAG, owner, 0, 0, 0.0, 0))), Ret::new(0, 32));
    }
    let t = lock(&t);
    assert_eq!(t.sounds.loops().len(), 1);
    assert!(t.sounds.loop_find(LOOP_TAG, LOOP_TAG.0 | 0x6000).is_some());
}

#[test]
fn a_stop_frees_a_loop_that_holds_no_sound_at_once() {
    let t = loop_table();
    assert_eq!(loop_update(&t, loop_call(0, LOOP_TAG, 0x55, 0, 0, 0.0, 0)), Ret::new(0, 32));
    let h = lock(&t).sounds.loop_find(LOOP_TAG, 0x55).unwrap();
    let primary = lock(&t).sounds.loops().get(h).unwrap().tracks[0].primary.unwrap();
    lock(&t).sounds.finish(primary, Reason::PlayedOut, 1, &mut NullOwners);
    assert_eq!(loop_update(&t, loop_call(1, LOOP_TAG, 0x55, 2, 0, 0.0, 0)), Ret::new(1, 32));
    assert!(lock(&t).sounds.loops().is_empty());
}

#[test]
fn the_ambience_blends_its_slots_toward_the_candidates_with_no_guest_call() {
    use crate::sim_sound::ambience::{FLOOR, FRAME_TIME, FULL, PAIR_SCALE, SLOTS};
    let t = table(Arc::new(Flat(10.0)));
    let mut g = guest(0);
    g.put_f32(FLOOR, 0.0).put_f32(PAIR_SCALE, 2.0).put_f32(FULL, 1.0).put_f32(GLOBALS + FRAME_TIME, 0.1);
    // Candidate 0: id 7 over 1 s; candidate 1 and both slots empty.
    g.put_f32(RECORD, 1.0).put_u32(RECORD + 8, 7).put_u32(RECORD + 0x1c + 8, NONE);
    g.put_u32(GLOBALS + SLOTS + 8, NONE).put_u32(GLOBALS + SLOTS + 0x1c + 8, NONE);
    let r = run_body(&t, Body::Ambience, g, Regs { eax: RECORD, ..regs() }, |c, _| panic!("no guest call: {:#x}", c.target));
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert_eq!(r.guest.u32(GLOBALS + SLOTS + 0x1c + 8), Ok(7), "the last free slot");
    assert_eq!(r.guest.f32(GLOBALS + SLOTS + 0x1c + 4), Ok(0.1));
}

const EFFECT: u32 = RECORD + 0x800;
/// A custom playback word: row 9 of the scenario's list (kind 2).
const CUSTOM: u32 = (2 << 30) | 9;

/// An effect in the map: its components (group, tag, gain, flags). Both
/// [`TAG`]'s bank row (now a `snd!`) and [`CUSTOM`]'s row name it.
fn with_effect(g: &mut FakeGuest, parts: &[(u32, TagIndex, f32, u32)]) {
    g.put_u32(TAGS + 16, crate::sim_sound::playback::SOUND_GROUP);
    g.put_u32(GESTALT, GESTALT_AT).put_u32(GESTALT_AT + 0x34, BANKS);
    g.put_u32(points::SCENARIO.base, SCENARIO_AT).put_u32(SCENARIO_AT + 0x324, 3);
    g.put_u32(TAGS + 3 * 16 + 8, LIST_DEF).put_u32(LIST_DEF + 4, LIST_ROWS);
    for row in [BANKS, LIST_ROWS + 9 * 0x38 + 4] {
        g.put_u32(row + 0x2c, 1).put_u32(row + 0x30, EFFECT);
    }
    g.put_u32(EFFECT + 8, parts.len() as u32).put_u32(EFFECT + 0xc, EFFECT + 0x10);
    for (i, (group, tag, gain, flags)) in parts.iter().enumerate() {
        let c = EFFECT + 0x10 + 16 * i as u32;
        g.put_u32(c, *group).put_u32(c + 4, tag.0).put_u32(c + 8, gain.to_bits()).put_u32(c + 0xc, *flags);
    }
}

#[test]
fn a_tag_start_admits_its_sound_and_starts_its_loop_on_its_own_handle() {
    let t = loop_table();
    let mut g = guest(4);
    with_effect(&mut g, &[(SOUND_GROUP, TAG, 0.5, 0), (LOOP_GROUP, LOOP_TAG, 0.25, 0)]);
    g.put_u32(STACK + 4, 3);
    with_gate(&mut g, true);
    let regs = Regs { ecx: CUSTOM, xmm0: u128::from(2.0f32.to_bits()), ..regs() };
    let r = run_body(&t, Body::StartLayerNew, g, regs, no_calls);
    let ret = *r.result.as_ref().unwrap();
    assert_eq!(ret.pop, 4);
    let start = Handle::from_raw(ret.eax);
    // The component's record: flags 0x95 with bit 5, the start's table.
    assert_eq!(component_record(&r), (0xb5, STARTED_TABLE));
    let t = lock(&t);
    let row = *t.sounds.starts().get(start).unwrap();
    assert_eq!((row.of, row.word, row.effect, row.flags()), (StartOf::Tag { scale: 2.0 }, 3, EFFECT, 0));
    let (_, sound) = t.sounds.instances().iter().find(|(_, i)| i.owner == Owner::Started(start)).expect("the owned sound");
    assert_eq!(sound.source.0[1], 2.0f32.to_bits(), "the start's scale");
    let looping = t.sounds.loop_find(LOOP_TAG, start.raw() | OWNER_BIT).expect("the start's loop");
    let source = t.sounds.loops().get(looping).unwrap().source;
    assert_eq!((source.0[1], source.0[2]), (2.0f32.to_bits(), 0.25f32.to_bits()), "the gain on word 2");
}

#[test]
fn a_tag_start_stops_its_loop_and_the_walk_frees_it() {
    let t = loop_table();
    let mut g = guest(4);
    // The second sound plays at the stop only (component flag bit 1).
    with_effect(&mut g, &[(SOUND_GROUP, TAG, 0.0, 0), (LOOP_GROUP, LOOP_TAG, 0.0, 0), (SOUND_GROUP, TAG, 0.0, 3)]);
    with_gate(&mut g, true);
    let r = run_body(&t, Body::StartLayerNew, g.clone(), Regs { ecx: CUSTOM, ..regs() }, no_calls);
    assert_eq!(component_record(&r), (0xb5, STARTED_TABLE));
    let start = Handle::from_raw(r.result.as_ref().unwrap().eax);
    let looping = lock(&t).sounds.loop_find(LOOP_TAG, start.raw() | OWNER_BIT).unwrap();
    let r = run_body(&t, Body::StartLayerPlay, g.clone(), Regs { ecx: start.raw(), ..regs() }, no_calls);
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert_eq!(component_record(&r), (0x95, 0), "the stop's sound is not owned");
    {
        let t = lock(&t);
        assert_eq!(t.sounds.starts().get(start).unwrap().flags(), 0x19);
        assert!(t.sounds.loops().get(looping).is_none_or(|l| l.stopping));
    }
    // The walk frees the done row; the start's own sound then ends.
    let r = run_body(&t, Body::StartsUpdate, g, regs(), |c, _| panic!("a done row calls nothing: {:#x}", c.target));
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    let mut t = lock(&t);
    assert!(t.sounds.starts().is_empty());
    t.sounds.step(5, &mut NullOwners);
    assert!(t.sounds.instances().iter().all(|(_, i)| !matches!(i.owner, Owner::Started(_))));
    assert_eq!(t.sounds.counters().ended(Reason::OwnerGone), 1);
}

#[test]
fn a_sound_start_binds_its_record_and_its_stop_runs_the_starts_stop() {
    let t = loop_table();
    let mut g = with_tag(guest(4));
    record(&mut g);
    with_effect(&mut g, &[(SOUND_GROUP, TAG, 0.0, 0)]);
    g.put_u16(RECORD + 4, 0x0102);
    with_gate(&mut g, true);
    let r = run_body(&t, Body::StartRecord, g.clone(), Regs { eax: RECORD, ..regs() }, no_calls);
    let sound = Handle::from_raw(r.result.as_ref().unwrap().eax);
    // The record now names the start's table (`0x21dc60`); then the component's.
    assert_eq!((r.guest.u32(RECORD), r.guest.u32(RECORD + 0x58)), (Ok((1 << 10) | 0x20), Ok(SOUND_TABLE)));
    assert_eq!(component_record(&r), (0xb5, STARTED_TABLE));
    assert_eq!(r.guest.u32(RECORD + request::OWN_TABLE_AT), Ok(0));
    let start = {
        let t = lock(&t);
        let (start, row) = t.sounds.starts().iter().next().unwrap();
        assert_eq!((row.of, row.word, row.flags()), (StartOf::Sound(sound), 0x0102, 0x08), "no owner of its own: released");
        assert_eq!(t.sounds.get(sound).unwrap().owner, Owner::Start { start, own: Own::None });
        assert_eq!(t.sounds.instances().len(), 2);
        start
    };
    // Its sound's stop gives the sound back and stops the start, cut.
    let r = run_body(&t, Body::Stop, g, Regs { ebx: sound.raw(), ..regs() }, no_calls);
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    let t = lock(&t);
    assert_eq!(t.sounds.get(sound).unwrap().owner, Owner::None);
    assert_eq!(t.sounds.starts().get(start).unwrap().flags(), 0x1b);
    assert_eq!(component_record(&r), (0, 0), "no component plays at the stop");
}

#[test]
fn a_refused_sound_start_frees_its_row() {
    let t = loop_table();
    let mut g = with_tag(guest(4));
    record(&mut g);
    with_effect(&mut g, &[(SOUND_GROUP, TAG, 0.0, 0)]);
    with_gate(&mut g, false);
    let r = run_body(&t, Body::StartRecord, g, Regs { eax: RECORD, ..regs() }, no_calls);
    assert_eq!(r.result.unwrap().eax, NONE);
    let t = lock(&t);
    assert!(t.sounds.starts().is_empty());
    assert!(t.sounds.instances().is_empty());
}

#[test]
fn the_walk_releases_a_sound_start_whose_unit_is_gone() {
    let t = loop_table();
    let mut g = with_tag(guest(4));
    // A unit's line (flag bit 5, finish `0x18c8c0`); the objects array is empty.
    let unit_table = RECORD + 0x700;
    g.put_u32(RECORD, (1 << 10) | (1 << 5) | (1 << 3)).put_u32(RECORD + 0x58, unit_table).put_u32(RECORD + 0x50, 0xe001_0007);
    g.put_u32(unit_table + 0x10, request::UNIT_FINISH);
    with_effect(&mut g, &[(SOUND_GROUP, TAG, 0.0, 1)]);
    with_gate(&mut g, true);
    run_body(&t, Body::StartRecord, g.clone(), Regs { eax: RECORD, ..regs() }, no_calls);
    let start = lock(&t).sounds.starts().handles()[0];
    assert!(!lock(&t).sounds.starts().get(start).unwrap().released);
    let r = run_body(&t, Body::StartsUpdate, g, regs(), no_calls);
    assert!(lock(&t).sounds.starts().get(start).unwrap().released);
    assert_eq!(component_record(&r), (0, 0), "an update plays no sound");
}

/// A spatial request at `(1, 2, 3)`: source word 0's byte 3 is 1.
fn spatial_request() -> Request {
    let mut source = SourceParams::default();
    source.0[0] = 1 << 24;
    for (i, v) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
        source.0[3 + i] = v.to_bits();
    }
    Request { selection: Some((0, 0)), level: 10.0, source, ..Request::new(TAG) }
}

#[test]
fn a_new_bsp_gives_each_spatial_sound_and_listener_its_location_again() {
    use super::map_state::{CLASS_ROWS_BSP, LEAF_FIND, LOCATE, LOOPS_BSP};
    let t = table(Arc::new(Flat(10.0)));
    let near = lock(&t).sounds.admit(&mut Rng::new(1), &tags(), spatial_request(), 0).unwrap();
    let flat = lock(&t).sounds.admit(&mut Rng::new(2), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    let rows = RECORD + 0x800;
    let mut g = guest(1);
    g.put_u32(0x004e_033c, 0xb5b5).put_u32(0x004e_0348, RECORD + 0x700).put_u32(RECORD + 0x700 + 0x30, rows);
    // Leaf 3's cluster word.
    g.put_u32(rows + 24, 0x0007_0042);
    // User 1 is active; the rest are not.
    g.put_u8(GLOBALS + 0x88 + 0x48 + 6, 1);
    let r = run_body(&t, Body::BspLoaded, g, regs(), |call, m| match call.target {
        LOCATE => {
            // The point the sound's words 3 to 5 gave, in the scratch.
            let at = call.edx.unwrap();
            assert_eq!([m.u32(at).unwrap(), m.u32(at + 4).unwrap(), m.u32(at + 8).unwrap()], [1f32.to_bits(), 2f32.to_bits(), 3f32.to_bits()]);
            let out = call.esi.unwrap();
            m.set_u32(out, 0x11).unwrap();
            m.set_u32(out + 4, 0x2222_0033).unwrap();
            Regs::default()
        }
        LEAF_FIND => {
            assert_eq!((call.eax, call.ecx), (Some(0), Some(0xb5b5)));
            Regs { eax: 3, ..Default::default() }
        }
        CLASS_ROWS_BSP | LOOPS_BSP => Regs::default(),
        other => panic!("unexpected call {other:#x}"),
    });
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [LOCATE, LEAF_FIND, CLASS_ROWS_BSP, LOOPS_BSP], "one sound, one listener, then the two passes");
    let t = lock(&t);
    let s = t.sounds.get(near).unwrap().source.0;
    assert_eq!((s[10], s[11]), (0x11, 0x2222_0033));
    let s = t.sounds.get(flat).unwrap().source.0;
    assert_eq!((s[10], s[11]), (0, 0), "a sound of no spatial type keeps its words");
    let at = GLOBALS + 0x88 + 0x48;
    assert_eq!(r.guest.u32(at), Ok(3));
    assert_eq!(r.guest.u32(at + 4).map(|w| w & 0xffff), Ok(0x42));
    assert_eq!(t.ledger.entry_guest_calls, 4);
}

#[test]
fn a_new_bsp_with_sound_off_does_nothing() {
    let t = table(Arc::new(Flat(10.0)));
    let mut g = guest(1);
    g.put_u8(GLOBALS + sg::ON[1], 0);
    let r = run_body(&t, Body::BspLoaded, g, regs(), |_, _| panic!("no guest call"));
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert!(r.calls.is_empty());
}

#[test]
fn the_map_dispose_marks_the_fade_then_clears_every_sound_and_resets_the_manager() {
    use super::map_state::{DELETE_ALL, DRIVER_FLUSH, MAP_INIT};
    let t = table(Arc::new(Flat(10.0)));
    for n in 1..=2 {
        lock(&t).sounds.admit(&mut Rng::new(n), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    }
    let driver = RECORD + 0x1000;
    let mut g = guest(1);
    g.map(RECORD + 0x1000, 0x4000).map(0x0041_0000, 0x1000).map(0x0051_e000, 0x1000).map(0x0050_2000, 0x1000);
    g.put_u32(0x0041_1690, RECORD + 0x80).put_u32(RECORD + 0x80, 4242);
    g.put_u32(0x0051_ebe4, driver).put_u32(0x004e_d288, RECORD + 0x100);
    g.put_u32(0x0050_2110, 0x0066_6000).put_u32(0x0051_ebd8, 0x0077_7000).put_u32(0x0051_ebd4, 5);
    g.put_u32(GLOBALS + sg::ENV, 9).put_u32(GLOBALS + sg::ENV_NEXT, 8).put_u32(RECORD + 0x120, 7);
    let r = run_body(&t, Body::MapDispose, g, regs(), |call, _| {
        if call.target == DELETE_ALL {
            assert!([0x0066_6000, 0x0077_7000].contains(&call.esi.unwrap()));
        }
        Regs::default()
    });
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [DRIVER_FLUSH, DELETE_ALL, DELETE_ALL, MAP_INIT]);
    {
        let t = lock(&t);
        assert!(t.sounds.instances().is_empty());
        let c = t.sounds.counters();
        assert_eq!((c.ended(Reason::Faded), c.ended(Reason::Cleared)), (0, 2), "no owner hears the fade, the clear ends them");
    }
    let g = &r.guest;
    assert_eq!(g.u8(GLOBALS + sg::ON[2]), Ok(0));
    assert_eq!(g.u32(GLOBALS + sg::ENV), Ok(NONE));
    assert_eq!(g.u32(GLOBALS + sg::ENV_NEXT), Ok(NONE));
    assert_eq!(g.u32(GLOBALS + sg::PAUSE_TIME), Ok(4242));
    assert_eq!(g.u32(RECORD + 0x120), Ok(0), "the dialogue's word");
    assert_eq!(g.u32(0x0051_ebd4), Ok(0));
    assert_eq!((g.u32(driver + 0x2a98), g.u32(driver + 0x2a9c)), (Ok(NONE), Ok(NONE)));
}

#[test]
fn a_paused_map_dispose_does_not_fade_and_the_stop_unpauses() {
    let t = table(Arc::new(Flat(10.0)));
    lock(&t).sounds.admit(&mut Rng::new(1), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    let mut g = guest(1);
    g.map(RECORD + 0x1000, 0x4000).map(0x0041_0000, 0x1000).map(0x0051_e000, 0x1000).map(0x0050_2000, 0x1000);
    g.put_u32(0x0041_1690, RECORD + 0x80).put_u32(0x0051_ebe4, RECORD + 0x1000).put_u32(0x004e_d288, RECORD + 0x100);
    g.put_u8(GLOBALS + sg::PAUSED, 1);
    let r = run_body(&t, Body::MapDispose, g, regs(), |_, _| Regs::default());
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    let t = lock(&t);
    let c = t.sounds.counters();
    assert_eq!((c.ended(Reason::Faded), c.ended(Reason::Cleared)), (0, 1));
    assert_eq!(r.guest.u8(GLOBALS + sg::PAUSED), Ok(0));
}

/// A guest whose tags 1 to 4 name classes `0x20`, `0x26`, 3 and 4 (tag data
/// `+2`), the classes' row of 3 keeping a fading sound (`+0x4c` 1) and
/// 4's not, with the driver, the dialogue and the pause time `0x1264c0`
/// resets mapped.
fn stop_flags_guest() -> FakeGuest {
    let mut g = guest(1);
    g.map(RECORD + 0x1000, 0x4000).map(0x0041_0000, 0x1000).map(0x0051_e000, 0x1000).map(0x0050_2000, 0x1000);
    g.put_u32(0x0041_1690, RECORD + 0x80).put_u32(0x0051_ebe4, RECORD + 0x1000).put_u32(0x004e_d288, RECORD + 0x100);
    let (globals, block, def, classes) = (TIME + 0x3300, TIME + 0x3400, TAGS + 0x600, TIME + 0x3700);
    g.put_u32(points::GLOBALS_TAG.base, globals).put_u32(globals + 0xc0, 1).put_u32(globals + 0xc4, block);
    g.put_u32(block + 4, 8).put_u32(TAGS + 8 * 16 + 8, def).put_u32(def + 4, classes);
    g.put_u8(classes + 3 * 0x5c + 0x4c, 1).put_u8(classes + 4 * 0x5c + 0x4c, 0);
    for (n, class) in [(1, 0x20u8), (2, 0x26), (3, 3), (4, 4)] {
        let sound = TAGS + 0x200 + 0x40 * n;
        g.put_u32(TAGS + n * 16 + 8, sound).put_u8(sound + 2, class).put_u8(sound + 0xc, 0xff);
    }
    g
}

fn admit_tag(t: &Shared, n: u32, fading: bool) -> Handle {
    let tag = TagIndex(0xe100_0000 + n);
    let mut t = lock(t);
    let h = t.sounds.admit(&mut Rng::new(n), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(tag) }, 0).unwrap();
    if fading {
        assert!(t.sounds.stop(h, 0, 9, &mut NullOwners));
    }
    h
}

#[test]
fn stop_flags_zero_ends_every_sound_unpauses_and_flushes_the_driver() {
    let t = table(Arc::new(Flat(10.0)));
    let (playing, fading) = (admit_tag(&t, 1, false), admit_tag(&t, 3, true));
    let mut g = stop_flags_guest();
    g.put_u8(GLOBALS + sg::PAUSED, 1).put_u32(0x0041_1690 + 0, RECORD + 0x80).put_u32(RECORD + 0x80, 77).put_u32(RECORD + 0x120, 5);
    g.put_u32(GLOBALS + sg::ENV, 9).put_u32(GLOBALS + sg::ENV_NEXT, 8);
    g.put_u32(STACK + 4, 0);
    let r = run_body(&t, Body::StopFlags, g, regs(), |_, _| Regs::default());
    assert_eq!(r.result, Ok(Ret::new(0, 4)));
    let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [map_state::DRIVER_FLUSH]);
    let t = lock(&t);
    assert!(t.sounds.get(playing).is_none() && t.sounds.get(fading).is_none(), "no class rule without bit 5, even for class 0x20");
    assert_eq!(t.sounds.counters().ended(Reason::Cleared), 2);
    assert_eq!(r.guest.u8(GLOBALS + sg::PAUSED), Ok(0));
    assert_eq!(r.guest.u32(GLOBALS + sg::ENV), Ok(NONE));
    assert_eq!(r.guest.u32(GLOBALS + sg::PAUSE_TIME), Ok(77));
    assert_eq!(r.guest.u32(RECORD + 0x120), Ok(0));
}

/// A host that counts its clears, to see the stop's flush reach the feed.
struct Clears(Arc<Mutex<u32>>);

impl TableHost for Clears {
    fn event(&mut self, _: &TableEvent) {}
    fn frame(&mut self, _: &Scene) {}
    fn clear(&mut self) {
        *self.0.lock().unwrap() += 1;
    }
}

/// `0x21f290`'s flush clears the host as well: the feed's streams are not
/// the guest driver's, so a voice whose sound is already gone — a menu
/// track that played out over the load — stops with the sounds the stop
/// ends, in the same call, not at the next service.
#[test]
fn the_stops_flush_clears_the_host_with_the_table() {
    let t = table(Arc::new(Flat(10.0)));
    lock(&t).sounds.admit(&mut Rng::new(1), &tags(), Request { selection: Some((0, 0)), level: 10.0, ..Request::new(TAG) }, 0).unwrap();
    let clears = Arc::new(Mutex::new(0));
    lock(&t).set_host(Box::new(Clears(Arc::clone(&clears))));
    let mut g = guest(1);
    g.map(RECORD + 0x1000, 0x4000).map(0x0041_0000, 0x1000).map(0x0051_e000, 0x1000).map(0x0050_2000, 0x1000);
    g.put_u32(0x0041_1690, RECORD + 0x80).put_u32(0x0051_ebe4, RECORD + 0x1000).put_u32(0x004e_d288, RECORD + 0x100);
    let r = run_body(&t, Body::MapDispose, g, regs(), |_, _| Regs::default());
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    assert!(lock(&t).sounds.instances().is_empty());
    assert_eq!(*clears.lock().unwrap(), 1, "the flush clears the host in the stop's own call");

    // The class rules spare sounds; their voices stay, so nothing flushes.
    let t = table(Arc::new(Flat(10.0)));
    admit_tag(&t, 1, false);
    let keeps = Arc::new(Mutex::new(0));
    lock(&t).set_host(Box::new(Clears(Arc::clone(&keeps))));
    let mut g = stop_flags_guest();
    g.put_u32(STACK + 4, 1 << 5);
    run_body(&t, Body::StopFlags, g, regs(), |_, _| Regs::default());
    assert_eq!(lock(&t).sounds.instances().len(), 1, "class 0x20 is spared");
    assert_eq!(*keeps.lock().unwrap(), 0, "a stop that spares sounds flushes nothing");
}

#[test]
fn stop_flags_with_the_class_rules_keep_what_the_classes_spare() {
    let t = table(Arc::new(Flat(10.0)));
    // Class 0x20 and a fading sound of class 3 survive a class-rules stop.
    let kept = admit_tag(&t, 1, false);
    let fading_kept = admit_tag(&t, 3, true);
    let spared = admit_tag(&t, 2, false);
    let ends = [admit_tag(&t, 3, false), admit_tag(&t, 4, true), admit_tag(&t, 4, false)];
    let mut g = stop_flags_guest();
    g.put_u8(GLOBALS + sg::PAUSED, 1).put_u32(STACK + 4, 1 << 5);
    let r = run_body(&t, Body::StopFlags, g.clone(), regs(), |c, _| panic!("no guest call: {:#x}", c.target));
    assert_eq!(r.result, Ok(Ret::new(0, 4)));
    {
        let t = lock(&t);
        assert!(t.sounds.get(kept).is_some() && t.sounds.get(fading_kept).is_some());
        assert!(t.sounds.get(spared).is_none(), "cinematic music ends without bit 6");
        assert!(ends.iter().all(|h| t.sounds.get(*h).is_none()));
        assert_eq!(t.sounds.counters().ended(Reason::Cleared), 4);
        assert_eq!(t.sounds.get(kept).unwrap().start, 1, "a kept sound's clock restarts");
    }
    assert_eq!(r.guest.u8(GLOBALS + sg::PAUSED), Ok(1), "bit 5 leaves the pause");
    // At 0x12658e the two zero tests keep cinematic music when bit 6 is set.
    let t = table(Arc::new(Flat(10.0)));
    let (kept, spared) = (admit_tag(&t, 1, false), admit_tag(&t, 2, false));
    g.put_u32(STACK + 4, (1 << 5) | (1 << 6));
    run_body(&t, Body::StopFlags, g, regs(), |_, _| panic!("no guest call"));
    let t = lock(&t);
    assert!(t.sounds.get(kept).is_some() && t.sounds.get(spared).is_some());
}

#[test]
fn a_revert_preserves_event_order_and_the_next_weapon_gain() {
    use crate::sim_sound::levels::{CLASS_STATES, mix_frame};
    use crate::sim_sound::mixer_feed::{distance_db, millibels};

    for flags in [0, 0x20, 0x60] {
        let t = table(Arc::new(Flat(10.0)));
        let music = admit_tag(&t, 2, false); // cinematic music, class 0x26
        run_phase(&t, guest(1)); // its start awaits service
        let old_shot = admit_tag(&t, 4, false); // its start still awaits the phase
        let mut g = stop_flags_guest();
        g.put_u32(STACK + 4, flags);
        let r = run_body(&t, Body::StopFlags, g, regs(), |_, _| Regs::default());
        assert_eq!(r.result, Ok(Ret::new(0, 4)));
        let mut g = r.guest;
        let shot = admit_tag(&t, 4, false);
        run_phase(&t, guest(2));
        let t = lock(&t);
        let events: Vec<_> = t.outbox.iter().map(|e| (e.handle(), matches!(e, TableEvent::Started { .. }))).collect();
        let mut expected = Vec::new();
        if flags != 0 {
            expected.extend([(music, true), (old_shot, true)]);
            if flags == 0x20 {
                expected.push((music, false));
            }
            expected.push((old_shot, false));
        }
        expected.push((shot, true));
        assert_eq!(events, expected, "queued starts across revert flags {flags:#x}");

        // A fresh class-4 shot uses its -3 dB class and -2 dB permutation.
        // The revert released both ducks. The [3, 45] WU weapon at 10 WU
        // gets (35/42) * (3/10) = 0.25 gain from distance.
        let states = RECORD + 0x1800;
        let perms = TAGS + 0xb00;
        g.put_u32(GESTALT, GESTALT_AT)
            .put_u32(GESTALT_AT + 0xc, GATE_SCALES)
            .put_u32(GESTALT_AT + 0x24, GATE_ROWS)
            .put_u32(GESTALT_AT + 0x2c, perms)
            .put_u8(perms + 4, (-2i8) as u8)
            .put_u32(CLASS_STATES, states)
            .put_f32(states + 4 * 16 + 4, -3.0);
        let master = mix_frame(&mut g).unwrap().unwrap();
        let sound = t.sounds.get(shot).unwrap();
        let db = GuestLevels::new(&g).channel_gain(master, sound.tag, sound.selection, &sound.source, sound.gain).unwrap();
        for (wu, expected_mb) in [(2.0, -500), (10.0, -1704)] {
            assert_eq!(millibels(db + distance_db([0.0, 0.0, wu], [3.0, 45.0], false)), expected_mb);
        }
    }
}

/// Records the sounds the table asks the host to read ahead.
struct Reads(Arc<Mutex<Vec<(TagIndex, i8, i8)>>>);

impl TableHost for Reads {
    fn event(&mut self, _: &TableEvent) {}
    fn frame(&mut self, _: &sim_sound::feed::Scene) {}
    fn prefetch(&mut self, tag: TagIndex, range: i8, permutation: i8) {
        self.0.lock().unwrap().push((tag, range, permutation));
    }
}

/// `0x125f10` (`sound_impulse_predict`): a known sound with a range and a
/// permutation is handed to the host as its first permutation of its first
/// range, as retail requests it; no tag, an unknown tag and a sound with no
/// range are not, and the table itself does not change.
#[test]
fn the_cache_request_hands_the_first_permutation_to_the_host() {
    let t = table(Arc::new(Flat(10.0)));
    let log = Arc::new(Mutex::new(Vec::new()));
    t.lock().unwrap().set_host(Box::new(Reads(Arc::clone(&log))));
    let before = format!("{:?}", t.lock().unwrap().sounds.counters());
    for tag in [TAG.0, u32::MAX, 0xe100_0063] {
        let r = Regs { edx: tag, ..regs() };
        run_body(&t, Body::Prefetch, guest(1), r, |_, _| Regs::default());
    }
    assert_eq!(*log.lock().unwrap(), [(TAG, 0, 0)]);
    assert_eq!(format!("{:?}", t.lock().unwrap().sounds.counters()), before, "the table is not changed");
    // A sound whose tag has no range is not requested.
    let mut tags = tags();
    tags.sounds.insert(TagIndex(0xe100_0009), SoundTag { range_count: 0, promotion: 0xff, ..SoundTag::default() });
    let t = Arc::new(Mutex::new(Table::new(Arc::new(tags), Arc::new(Flat(10.0)))));
    let log = Arc::new(Mutex::new(Vec::new()));
    t.lock().unwrap().set_host(Box::new(Reads(Arc::clone(&log))));
    let r = Regs { edx: 0xe100_0009, ..regs() };
    run_body(&t, Body::Prefetch, guest(1), r, |_, _| Regs::default());
    assert!(log.lock().unwrap().is_empty());
}

/// `0x12a5c6`'s seconds for a mouth: the ticks elapsed times the game time record's tick length (`[[0x510c54] + 4]`).
#[test]
fn a_mouths_seconds_follow_the_game_tick_length() {
    let mut g = guest(1);
    g.put_f32(TIME + 4, 0.05);
    let length = tick_length(&g).expect("the record reads");
    assert_eq!(length, 0.05);
    assert_eq!(line_seconds(length, 6), 6.0 * 0.05);
    assert_eq!(line_seconds(1.0 / 30.0, 30), 30.0 * (1.0f32 / 30.0));
    assert!(tick_length(&FakeGuest::new()).is_err());
}

/// `load.fast-fade`'s menu music stop.
#[test]
fn a_hastened_stop_fades_the_loop_over_the_hosts_length_once() {
    use sim_sound::owners::Phase;
    let t = loop_table();
    assert!(!lock(&t).hasten_stop(LOOP_TAG, 15, 0), "no loop of the tag plays");
    assert_eq!(loop_update(&t, loop_call(0, LOOP_TAG, 0x55, 0, 0, 0.0, 0)), Ret::new(0, 32));
    let h = lock(&t).sounds.loop_find(LOOP_TAG, 0x55).unwrap();
    let primary = lock(&t).sounds.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert!(lock(&t).hasten_stop(LOOP_TAG, 15, 1));
    // Another tag's stop leaves it armed.
    assert_eq!(loop_update(&t, loop_call(2, TagIndex(0xe200_0003), 0x55, 2, 0, 0.0, 0)), Ret::new(1, 32));
    // The stop with no fade of its own: 15 ticks, not the track's 0.1 s.
    assert_eq!(loop_update(&t, loop_call(2, LOOP_TAG, 0x55, 2, 0, 0.0, 0)), Ret::new(0, 32));
    assert!(lock(&t).sounds.loops().get(h).unwrap().stopping);
    assert!(matches!(lock(&t).sounds.get(primary).unwrap().phase, Phase::Fading { since: 2, until: 17 }));
    assert_eq!(lock(&t).counters()["sound.loop_stops_hastened"], 1);
    // Spent: a stopping loop cannot be armed again.
    assert!(!lock(&t).hasten_stop(LOOP_TAG, 15, 3));
}

/// An arm older than `HASTEN_TICKS` leaves the stop to the tracks.
#[test]
fn a_stale_hastened_stop_leaves_the_stop_retails() {
    use sim_sound::owners::Phase;
    let t = loop_table();
    assert_eq!(loop_update(&t, loop_call(0, LOOP_TAG, 0x55, 0, 0, 0.0, 0)), Ret::new(0, 32));
    let h = lock(&t).sounds.loop_find(LOOP_TAG, 0x55).unwrap();
    let primary = lock(&t).sounds.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert!(lock(&t).hasten_stop(LOOP_TAG, 15, 1));
    assert_eq!(loop_update(&t, loop_call(17, LOOP_TAG, 0x55, 2, 0, 0.0, 0)), Ret::new(0, 32));
    assert!(lock(&t).sounds.loops().get(h).unwrap().stopping);
    let phase = lock(&t).sounds.get(primary).map(|s| s.phase);
    assert!(!matches!(phase, Some(Phase::Fading { until: 32, .. })), "{phase:?}");
    assert_eq!(lock(&t).counters()["sound.loop_stops_hastened"], 0);
}

/// The request ring keeps the last [`REQUESTS`] and drops the oldest.
#[test]
fn the_request_ring_keeps_the_last_requests() {
    let mut l = SoundLedger::default();
    for tick in 0..(REQUESTS as u32 + 5) {
        l.note_request(RequestNote { tick, tag: 1, owner: "none", object: None, outcome: "admitted" });
    }
    assert_eq!(l.requests.len(), REQUESTS);
    assert_eq!(l.requests.front().map(|n| n.tick), Some(5));
    assert_eq!(l.requests.back().map(|n| n.tick), Some(REQUESTS as u32 + 4));
}
