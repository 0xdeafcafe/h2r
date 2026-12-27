//! The entries in the registry, and against the lifted functions over
//! seeded sequences (`H2_XBE`; each passes without the image): a pool made
//! by `0x13d170`, then allocations, releases, releases of every block,
//! resizes and renumbers, each op starting from the memory the last one left. The
//! owners' callbacks are stubs at addresses no owner answers in Rust, so
//! every callback is a callout compared register by register.

use guest_layout::entry::{EntryFn, EntryFuture, Regs};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use sim_effects::page_pool::{self, ARRAY_HEAP, STAMP_MAX, block, layout};

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, Stub, Writes, check_state, put};

#[test]
fn the_entries_replace_their_guest_bodies() {
    use hooks::{Base, Registry, Switches};
    let mut registry = Registry::new(Switches::defaults());
    registry.add(&crate::sim_native::SimNative::for_tests()).unwrap();
    let plan = registry.build(&Base).unwrap();
    for p in POINTS {
        let implement = plan.chains[&p.base].implement.as_ref().unwrap_or_else(|| panic!("{}", p.name));
        assert_eq!(implement.label, LABEL, "{}", p.name);
        assert!(implement.replaces_guest(), "{}", p.name);
    }
}

// The pool, in the lifted RAM above the image.
const POOL: u32 = 0x0060_0000;
const NAME: u32 = 0x0060_4000;
const BLOCKS: u32 = 32;
const RELEASED: u32 = 0x0061_0000;
const LOCKED: u32 = 0x0061_0040;
const HEAP: u32 = 0x00ab_cd00;
const ARRAY_HEAP_WORD: u32 = 0x0012_3400;

fn create_entry(cx: Cx) -> EntryFuture {
    Box::pin(create(cx))
}
fn renumber_entry(cx: Cx) -> EntryFuture {
    Box::pin(renumber(cx))
}
fn release_all_entry(cx: Cx) -> EntryFuture {
    Box::pin(release_all(cx))
}
fn allocate_entry(cx: Cx) -> EntryFuture {
    Box::pin(allocate(cx))
}
fn release_entry(cx: Cx) -> EntryFuture {
    Box::pin(release(cx))
}
fn resize_entry(cx: Cx) -> EntryFuture {
    Box::pin(resize(cx))
}

/// What the locked test answers, call by call (the last repeats).
static NEVER: [Answer; 1] = [Answer { eax: 0, effect: None }];
static SOMETIMES: [Answer; 8] = [
    Answer { eax: 0, effect: None },
    Answer { eax: 0, effect: None },
    Answer { eax: 1, effect: None },
    Answer { eax: 0, effect: None },
    Answer { eax: 0x100, effect: None },
    Answer { eax: 0, effect: None },
    Answer { eax: 0xff, effect: None },
    Answer { eax: 0, effect: None },
];
static OFTEN: [Answer; 3] = [Answer { eax: 1, effect: None }, Answer { eax: 0, effect: None }, Answer { eax: 1, effect: None }];

fn stubs(locks: &'static [Answer]) -> [Stub; 2] {
    [Stub::new(RELEASED, 1, 4, 0), Stub { script: locks, ..Stub::new(LOCKED, 1, 4, 0) }]
}

fn bytes() -> u32 {
    page_pool::record_bytes(BLOCKS)
}

/// The memory every case starts from: the name, the array heap word and
/// the record with its blocks.
fn writes(record: &[u8]) -> Writes {
    let mut w = Writes::new();
    w.push((NAME, b"page pool test\0\0".to_vec()));
    put(&mut w, ARRAY_HEAP, ARRAY_HEAP_WORD);
    w.push((POOL, record.to_vec()));
    w
}

fn word(record: &[u8], off: u32) -> u32 {
    let o = off as usize;
    u32::from_le_bytes([record[o], record[o + 1], record[o + 2], record[o + 3]])
}

fn set(record: &mut [u8], off: u32, v: u32) {
    let o = off as usize;
    record[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// The live handles, from the record's own array.
fn live(record: &[u8]) -> Vec<u32> {
    let mut g = FakeGuest::new();
    g.put(POOL, record);
    page_pool::PagePool::at(POOL).live(&g).unwrap()
}

/// One op against the lifted function; the typed side's record after it,
/// `None` without the image.
fn op(name: &str, record: &[u8], point: u32, entry: &EntryFn, regs: Regs, stack: &[u32], locks: &'static [Answer]) -> Option<Vec<u8>> {
    let w = writes(record);
    let stubs = stubs(locks);
    let watch = [(POOL, bytes())];
    let case = Case { point, writes: &w, regs, stack, stubs: &stubs, watch: &watch };
    let g = check_state(name, &case, entry, u32::MAX)?;
    Some(g.bytes(POOL, bytes() as usize).unwrap())
}

/// `0x13d170` over a zeroed record.
fn made(name: &str, units: u32, shift: u32, released: u32, locked: u32) -> Option<Vec<u8>> {
    let zero = vec![0u8; bytes() as usize];
    let stack = [POOL, NAME, units, shift, BLOCKS, released, locked, 0x5a5a, HEAP];
    op(name, &zero, points::PAGE_POOL_NEW.base, &create_entry, Regs::default(), &stack, &NEVER)
}

#[test]
fn the_constructor_is_the_lifted_one() {
    for (units, shift) in [(0x500, 6), (0x88, 0), (0, 0xb), (0x780, 4)] {
        if made(&format!("0x13d170 {units:#x} << {shift}"), units, shift, RELEASED, LOCKED).is_none() {
            return;
        }
    }
}

/// A failed request at exactly priority eight writes its bound into
/// the array pointer. Priority nine also reads that word but is clamped,
/// so the failure path does not write it. Compare each from a fresh pool.
#[test]
fn the_ninth_bound_aliases_the_array_pointer() {
    let Some(record) = made("priority boundary", 10, 0, RELEASED, LOCKED) else { return };
    assert_eq!(layout::BOUNDS + 4 * page_pool::PRIORITY_MAX, layout::BLOCKS);
    for (priority, expected) in [(8, 11), (9, POOL + layout::ARRAY)] {
        let next = op(
            &format!("eleven units in ten at priority {priority}"),
            &record,
            points::PAGE_POOL_ALLOCATE.base,
            &allocate_entry,
            Regs::default(),
            &[POOL, 11, priority],
            &NEVER,
        )
        .unwrap();
        assert_eq!(word(&next, layout::BLOCKS), expected);
    }
}

/// Seeded sequences with the owner's steps between ops (the stamp moved,
/// the bounds reset, the policy set), and every op checked.
#[test]
fn seeded_sequences_are_the_lifted_functions() {
    for seed in 0..24u32 {
        let mut r = Rng::new(seed);
        let units = 0x40 + r.next() % 0xc0;
        let shift = r.next() % 7;
        let released = if r.next() % 6 == 0 { 0 } else { RELEASED };
        let locked = if r.next() % 5 == 0 { 0 } else { LOCKED };
        let locks: &'static [Answer] = match r.next() % 3 {
            0 => &NEVER,
            1 => &SOMETIMES,
            _ => &OFTEN,
        };
        let Some(mut record) = made(&format!("seed {seed}: 0x13d170"), units, shift, released, locked) else { return };
        let policy = [0, 1, 2, 7][r.next() as usize % 4];
        set(&mut record, layout::POLICY, policy);
        for n in 0..48 {
            // The owner's step.
            let stamp = word(&record, layout::STAMP);
            match r.next() % 6 {
                0 | 1 => set(&mut record, layout::STAMP, stamp.wrapping_add(1 + r.next() % 4)),
                2 => {
                    set(&mut record, layout::STAMP, stamp.wrapping_add(1 + r.next() % 400));
                    for k in 0..8 {
                        set(&mut record, layout::BOUNDS + 4 * k, STAMP_MAX);
                    }
                }
                _ => {}
            }
            let name = format!("seed {seed} op {n}");
            let handles = live(&record);
            let pick = r.next() % 22;
            let next = if pick < 13 || handles.is_empty() {
                let total = units << shift;
                let bytes = match r.next() % 8 {
                    0 => 0,
                    1 => total + 1 + r.next() % 64,
                    2 => 1 + r.next() % total.max(1),
                    _ => 1 + r.next() % (total / 6).max(1),
                };
                let priority = [0, 1, 1, 2, 3, 8, 9, u32::MAX][r.next() as usize % 8];
                let stack = [POOL, bytes, priority];
                let result = op(&format!("{name}: 0x13d370({bytes:#x}, {priority})"), &record, points::PAGE_POOL_ALLOCATE.base, &allocate_entry, Regs::default(), &stack, locks);
                // Both sides have already compared the entire record. A
                // failed priority-eight allocation destroys this pool, so
                // start a fresh sequence instead of dereferencing its bound.
                if let Some(after) = &result
                    && word(after, layout::BLOCKS) != POOL + layout::ARRAY
                {
                    assert_eq!(priority, page_pool::PRIORITY_MAX, "{name}");
                    assert_eq!(word(after, layout::BLOCKS), bytes.div_ceil(1 << shift), "{name}");
                    let mut fresh = made(&format!("{name}: recreate"), units, shift, released, locked).unwrap();
                    set(&mut fresh, layout::POLICY, policy);
                    Some(fresh)
                } else {
                    result
                }
            } else if pick < 17 {
                let h = handles[r.next() as usize % handles.len()];
                let regs = Regs { ebx: h, edi: POOL, ..Regs::default() };
                op(&format!("{name}: 0x13d830({h:#x})"), &record, points::PAGE_POOL_RELEASE.base, &release_entry, regs, &[], locks)
            } else if pick < 18 {
                let regs = Regs { eax: POOL, ..Regs::default() };
                op(&format!("{name}: 0x13d2b0"), &record, points::PAGE_POOL_RELEASE_ALL.base, &release_all_entry, regs, &[], locks)
            } else if pick < 20 {
                // The resize, mostly down: each block past the new end goes
                // through 0x13d830, lifted on one side and Rust on the other.
                let to = r.next() % (units + 0x20);
                let regs = Regs { eax: POOL, ..Regs::default() };
                op(&format!("{name}: 0x13d8b0({to:#x})"), &record, points::PAGE_POOL_RESIZE.base, &resize_entry, regs, &[to], locks)
            } else {
                // Near the ceiling: some blocks keep their distance, some
                // go to 0.
                set(&mut record, layout::STAMP, STAMP_MAX);
                let data = word(&record, layout::ARRAY + 0x44);
                for &h in &handles {
                    let at = data.wrapping_add((h & 0xffff) * block::SIZE).wrapping_sub(POOL) + block::STAMP;
                    set(&mut record, at, STAMP_MAX - r.next() % 0x180);
                }
                let regs = Regs { eax: POOL, ..Regs::default() };
                op(&format!("{name}: 0x13d230"), &record, points::PAGE_POOL_RENUMBER.base, &renumber_entry, regs, &[], locks)
            };
            let Some(next) = next else { return };
            record = next;
        }
    }
}

/// The sequences' pool: the block array right after the record, its
/// bitmap one word.
#[test]
fn the_test_pool_is_laid_out_after_its_record() {
    let mut g = FakeGuest::new();
    g.map(POOL, bytes());
    g.put(NAME, b"page pool test\0\0");
    g.put_u32(ARRAY_HEAP, ARRAY_HEAP_WORD);
    page_pool::create(
        &mut g,
        POOL,
        &page_pool::Create { name: NAME, units: 0x100, shift: 0, blocks: BLOCKS, released: 0, locked: 0, context: 0, heap: 0 },
    )
    .unwrap();
    let m: &dyn GuestMemory = &g;
    assert_eq!(m.u32(POOL + layout::BLOCKS).unwrap(), POOL + layout::ARRAY);
    assert_eq!(m.i32(POOL + layout::ARRAY + 0x20).unwrap(), BLOCKS as i32);
    assert_eq!(bytes(), 0x70 + 0x4c + BLOCKS * 24 + 4);
}
