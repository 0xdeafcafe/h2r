use super::*;
use crate::lights::block_on;
use std::cell::Cell;
use std::collections::HashMap;

const ARRAY: u32 = 0x0060_0000;
const DATA_AT: u32 = 0x0061_0000;
const BITMAP_AT: u32 = 0x0062_0000;
const OWNER: u32 = 0x0063_0000;
const STATE: u32 = 0x0064_0000;
const BODIES: u32 = 0x0065_0000;

/// A sparse byte memory and a log of the callouts.
#[derive(Default)]
struct Fake {
    mem: HashMap<u32, u8>,
    log: Vec<String>,
    visits: Vec<PreVisit>,
    read_batches: Cell<usize>,
    single_step: bool,
    /// What a callout of this name does to a header's flags (address, value).
    after: HashMap<&'static str, (u32, u8)>,
}

impl Fake {
    fn put(&mut self, at: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(at + i as u32, *b);
        }
    }
    fn put32(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }
    fn header(slot: u32) -> u32 {
        DATA_AT + 12 * slot
    }
    /// A pool with `high` slots, those in `live` occupied with their flags
    /// and a body each (`+c0` bit 3 set for those in `skip`).
    fn pool(live: &[(u32, u8)], skip: &[u32], high: u32) -> Self {
        let mut f = Fake::default();
        f.put32(OBJECTS, ARRAY);
        f.put32(ARRAY + layout::ELEMENT_SIZE, 12);
        f.put32(ARRAY + layout::HIGH_WATER, high);
        f.put32(ARRAY + layout::DATA, DATA_AT);
        f.put32(ARRAY + layout::BITMAP, BITMAP_AT);
        f.put32(LIST_OWNER, OWNER);
        f.put32(PHASE_STATE, STATE);
        for &(slot, flags) in live {
            let word = BITMAP_AT + 4 * (slot >> 5);
            let old = u32::from_le_bytes([0, 1, 2, 3].map(|i| *f.mem.get(&(word + i)).unwrap_or(&0)));
            f.put32(word, old | 1 << (slot & 31));
            let h = Self::header(slot);
            f.put(h, &(0x8000u16 + slot as u16).to_le_bytes());
            f.put(h + 2, &[flags]);
            f.put32(h + 8, BODIES + 0x100 * slot);
            f.put(BODIES + 0x100 * slot + 0xc0, &[if skip.contains(&slot) { 8 } else { 0 }]);
        }
        f
    }
    fn handle(slot: u32) -> u32 {
        ((0x8000 + slot) << 16) | slot
    }
    fn note(&mut self, what: &'static str, line: String) {
        self.log.push(line);
        if let Some(&(at, v)) = self.after.get(what) {
            self.put(at, &[v]);
        }
    }
}

impl GuestMemory for Fake {
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        for (i, byte) in buf.iter_mut().enumerate() {
            *byte = *self.mem.get(&(at + i as u32)).unwrap_or(&0);
        }
        Ok(())
    }

    fn write(&mut self, at: u32, bytes: &[u8]) -> Result<(), MemFault> {
        self.put(at, bytes);
        Ok(())
    }
}

impl WalkRead for Fake {
    fn read<T>(&self, visit: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        self.read_batches.set(self.read_batches.get() + 1);
        visit(self)
    }
}

impl WalkHost for Fake {
    fn batch_reads(&self) -> bool {
        !self.single_step
    }

    fn set_u8(&mut self, at: u32, v: u8) {
        self.put(at, &[v]);
    }

    async fn pre_object(&mut self, handle: u32, visit: PreVisit) {
        self.visits.push(visit);
        self.note("pre", format!("pre {handle:#x}"));
    }
    async fn early_mover(&mut self, handle: u32, list: u32) {
        assert_eq!(list, OWNER + LIST);
        self.note("mover", format!("mover {handle:#x}"));
    }
    async fn post_object(&mut self, handle: u32) {
        self.note("post", format!("post {handle:#x}"));
    }
    async fn post_visit(&mut self, handle: u32, index: u32) {
        self.note("visit", format!("visit {handle:#x} {index}"));
    }
    async fn deferred_fire(&mut self) -> u32 {
        self.log.push("fire".into());
        7
    }
    async fn delete_tree(&mut self, handle: u32) {
        self.log.push(format!("tree {handle:#x}"));
    }
    async fn delete_finish(&mut self, handle: u32) {
        self.log.push(format!("finish {handle:#x}"));
    }
    async fn collect(&mut self) -> u32 {
        self.log.push("collect".into());
        9
    }
    fn deleted(&mut self, handle: u32, _header: u32) {
        self.log.push(format!("deleted {handle:#x}"));
    }
}

impl TypeHost for Fake {
    async fn type_slot(&mut self, target: u32, object: u32) -> u32 {
        self.log.push(format!("slot {target:#x} {object:#x}"));
        target & 0xf0
    }
}

const ACTIVE: u8 = header::ACTIVE | header::AWAKE;

#[test]
fn the_pre_walk_runs_the_list_then_the_awake_headers_and_skips_the_flagged() {
    let mut h = Fake::pool(&[(1, ACTIVE), (2, ACTIVE | header::NEW), (3, ACTIVE), (40, ACTIVE)], &[3], 41);
    h.put32(OWNER + LIST_COUNT, 2);
    h.put32(OWNER + LIST, Fake::handle(1));
    h.put32(OWNER + LIST + 4, Fake::handle(2));
    // The pre-update of slot 1 leaves it due a post update.
    h.after.insert("pre", (Fake::header(1) + 2, ACTIVE | header::POST));
    let eax = block_on(pre_physics(&mut h));
    let (one, forty) = (Fake::handle(1), Fake::handle(40));
    assert_eq!(
        h.log,
        [format!("pre {one:#x}"), format!("mover {one:#x}"), format!("pre {one:#x}"), format!("pre {forty:#x}")]
    );
    assert_eq!(
        h.visits,
        [
            PreVisit::Mover { list: OWNER + LIST, header: Fake::header(1) },
            PreVisit::Live { objects: ARRAY, slot: 1 },
            PreVisit::Live { objects: ARRAY, slot: 40 },
        ]
    );
    assert_eq!(eax, 41);
    assert_eq!(h.u8(STATE + 3).unwrap(), 0);
}

#[test]
fn the_next_visit_reads_the_high_water_mark_after_a_callback() {
    // Slot 33 becomes visible to the scan only after slot 1's update.
    let mut h = Fake::pool(&[(1, ACTIVE), (33, ACTIVE)], &[], 2);
    h.after.insert("pre", (ARRAY + layout::HIGH_WATER, 34));

    assert_eq!(block_on(pre_physics(&mut h)), 34);
    assert_eq!(h.log, [format!("pre {:#x}", Fake::handle(1)), format!("pre {:#x}", Fake::handle(33))]);
    assert!(h.read_batches.get() <= 6, "each visit reads its scan and header in one borrow");
}

#[test]
fn the_post_walk_visits_the_early_movers_then_the_due_headers() {
    let mut h = Fake::pool(&[(1, header::POST), (2, header::POST | header::NEW), (5, header::POST)], &[5], 6);
    h.put32(OWNER + LIST_COUNT, 1);
    h.put32(OWNER + LIST, Fake::handle(1));
    let eax = block_on(post_physics(&mut h));
    let one = Fake::handle(1);
    assert_eq!(
        h.log,
        [format!("post {one:#x}"), format!("visit {one:#x} 0"), format!("post {one:#x}"), "fire".to_string()]
    );
    assert_eq!(eax, 7);
}

#[test]
fn finalize_clears_defer_runs_the_new_objects_and_deletes_the_flagged() {
    let new = ACTIVE | header::NEW | header::DEFER;
    let mut h = Fake::pool(&[(0, new), (1, header::DELETE | header::DEFER), (2, new | header::DELETE)], &[], 3);
    let eax = block_on(finalize(&mut h));
    let zero = Fake::handle(0);
    let (one, two) = (Fake::handle(1), Fake::handle(2));
    assert_eq!(
        h.log,
        [
            format!("pre {zero:#x}"),
            "fire".to_string(),
            format!("deleted {one:#x}"),
            format!("tree {one:#x}"),
            format!("finish {one:#x}"),
            format!("deleted {two:#x}"),
            format!("tree {two:#x}"),
            format!("finish {two:#x}"),
            "collect".to_string(),
        ]
    );
    assert_eq!(h.visits, [PreVisit::New { slot: 0, header: Fake::header(0) }]);
    assert_eq!(eax, 9);
    // DEFER is gone from every header, NEW from the one that ran.
    assert_eq!(h.u8(Fake::header(0) + 2).unwrap(), ACTIVE);
    assert_eq!(h.u8(Fake::header(1) + 2).unwrap(), header::DELETE);
}

#[test]
fn the_type_update_calls_every_level_with_a_slot_and_ors_the_answers() {
    let mut h = Fake::pool(&[(4, ACTIVE)], &[], 5);
    h.put(BODIES + 0x100 * 4 + 0xaa, &[2]);
    let descriptor = 0x0066_0000;
    h.put32(DESCRIPTORS + 8, descriptor);
    let levels = [0x0067_0000u32, 0x0067_1000, 0x0067_2000];
    for (i, level) in levels.iter().enumerate() {
        h.put32(descriptor + ANCESTRY + 4 * i as u32, *level);
    }
    h.put32(levels[0] + TYPE_SLOT, 0x1000_0010);
    h.put32(levels[2] + TYPE_SLOT, 0x1000_0020);
    let al = block_on(type_update(&mut h, Fake::handle(4)));
    // The terminating entry's address over the OR of the answers.
    assert_eq!(al, ((descriptor + ANCESTRY + 12) & !0xff) | 0x30);
    let o = Fake::handle(4);
    assert_eq!(h.log, [format!("slot 0x10000010 {o:#x}"), format!("slot 0x10000020 {o:#x}")]);
}

#[test]
fn batched_scans_match_single_steps_across_words_callbacks_and_flag_writes() {
    fn run(single_step: bool) -> (Fake, [u32; 3]) {
        let mut slots = (0..100).map(|i| (i, 0)).collect::<Vec<_>>();
        slots[31].1 = ACTIVE;
        slots[63].1 = header::POST;
        slots[64].1 = header::DEFER;
        slots[95].1 = ACTIVE | header::NEW;
        slots[99].1 = header::DELETE;
        let mut h = Fake::pool(&slots, &[], 100);
        h.single_step = single_step;
        h.after.insert("pre", (Fake::header(32) + HEADER_FLAGS, ACTIVE));
        let eax = [block_on(pre_physics(&mut h)), block_on(post_physics(&mut h)), block_on(finalize(&mut h))];
        (h, eax)
    }
    let (one, reference) = run(true);
    let (batch, actual) = run(false);
    assert_eq!(actual, reference);
    assert_eq!(batch.log, one.log);
    assert_eq!(batch.visits, one.visits);
    assert_eq!(batch.mem, one.mem);
    assert!(batch.log.contains(&format!("pre {:#x}", Fake::handle(32))));
    assert!(batch.read_batches.get() * 10 < one.read_batches.get());
}

#[test]
fn a_run_of_sleeping_objects_takes_one_borrow_between_callbacks() {
    let mut live = (0..96).map(|i| (i, header::ACTIVE)).collect::<Vec<_>>();
    live[2].1 = ACTIVE | header::POST;
    live[8].1 = ACTIVE | header::POST;
    for post in [false, true] {
        let mut h = Fake::pool(&live, &[8], 96);
        // Callback wakes a slot in the last bitmap word. The early mover
        // at 8 remains excluded, even though both its flags are set.
        let name = if post { "post" } else { "pre" };
        h.after.insert(name, (Fake::header(91) + 2, ACTIVE | header::POST));
        if post {
            block_on(post_physics(&mut h));
            assert_eq!(h.log.pop().as_deref(), Some("fire"));
        } else {
            assert_eq!(block_on(pre_physics(&mut h)), 96);
        }
        assert_eq!(h.log, [format!("{name} {:#x}", Fake::handle(2)), format!("{name} {:#x}", Fake::handle(91))]);
        assert!(h.read_batches.get() <= 7, "{name} took {} borrows", h.read_batches.get());
    }
}
