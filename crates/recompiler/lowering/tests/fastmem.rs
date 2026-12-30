//! The access recipe against the rules it states (`lowering::fastmem`), on
//! both layouts, through the model: every check sends the access to the
//! helper having changed nothing, a passing access counts, expires the
//! slice at the budget, marks a written page dirty while watching and
//! answers `ram + physical + offset`; the gate is taken only on a gated
//! layout and is never left held; a page already marked is not marked
//! again.

use lowering::fastmem::{self, Layout, Need, access};
use lowering::model::{Memory, Ran, run, run_with};

const VIEW: u64 = 0x1000;
const PREEMPT: u64 = 0x1800;
const SHARED: u64 = 0x2000;
const PAGES: u64 = 0x0100_0000;
const RAM: u64 = 0x4000_0000;

/// A runtime's view over a model memory: page `page` of guest address
/// space mapped by [`World::map`].
struct World {
    l: Layout,
    mem: Memory,
}

impl World {
    fn new(l: Layout) -> World {
        let mut mem = Memory::default();
        let w = |m: &mut Memory, at: u64, v: u64, ptr: bool| m.write(at, if ptr { l.pointer } else { 4 }, v);
        w(&mut mem, VIEW + u64::from(l.view_memory), SHARED, true);
        mem.set_u64(VIEW + u64::from(l.view_budget), u64::MAX);
        w(&mut mem, VIEW + u64::from(l.view_preempt), PREEMPT, true);
        w(&mut mem, SHARED + u64::from(l.pages), PAGES, true);
        w(&mut mem, SHARED + u64::from(l.ram), RAM, true);
        mem.set_u32(SHARED + u64::from(l.dirty_lo), fastmem::DIRTY_WORDS);
        World { l, mem }
    }

    fn map(&mut self, page: u32, physical: u32, permissions: u32) {
        let e = PAGES + u64::from(page) * u64::from(self.l.page_size);
        self.mem.set_u32(e + u64::from(self.l.page_physical), physical);
        self.mem.set_u32(e + u64::from(self.l.page_permissions), permissions);
    }

    fn accesses(&self) -> u64 {
        self.mem.u64(VIEW + u64::from(self.l.view_accesses))
    }

    fn preempt(&self) -> u32 {
        self.mem.u32(PREEMPT)
    }

    fn gate(&self) -> u32 {
        self.mem.u32(SHARED + u64::from(self.l.gate))
    }

    fn set(&mut self, off: u32, v: u32) {
        self.mem.set_u32(SHARED + u64::from(off), v);
    }

    fn dirty(&self) -> (Vec<(u32, u64)>, u32, u32) {
        let words = (0..fastmem::DIRTY_WORDS)
            .map(|w| (w, self.mem.u64(SHARED + u64::from(self.l.dirty) + 8 * u64::from(w))))
            .filter(|(_, b)| *b != 0)
            .collect();
        (words, self.mem.u32(SHARED + u64::from(self.l.dirty_lo)), self.mem.u32(SHARED + u64::from(self.l.dirty_hi)))
    }

    /// One access of `n` bytes at `addr`, through the constant recipe.
    fn access(&mut self, addr: u32, n: u32, write: bool) -> Ran {
        let need = if write { Need::Write } else { Need::Read };
        let r = access(&self.l, need, n);
        let gate = SHARED + u64::from(self.l.gate);
        let gated = self.l.gated;
        run_with(&r, &mut self.mem, &[VIEW, u64::from(addr)], |m, _| {
            // The access runs holding the gate on a gated layout.
            if gated {
                assert_eq!(m.u32(gate), fastmem::GATE_HELD, "the gate during the access");
            }
        })
    }
}

const LAYOUTS: [Layout; 2] = [Layout::WASM32, Layout::NATIVE64];
const WIDTHS: [u32; 6] = fastmem::WIDTHS;

#[test]
fn the_layouts_are_the_runtimes() {
    // One dirty bit a page of the guest's RAM, 64 to a word.
    const WORDS: u32 = map::arena::RAM / 0x1000 / 64;
    assert_eq!(fastmem::DIRTY_WORDS, WORDS);
    // The wasm32 runtime's, as the wasm tier's contract states them.
    let w = Layout::WASM32;
    assert_eq!((w.view_memory, w.view_accesses, w.view_budget, w.view_preempt), (0, 8, 16, 24));
    assert_eq!((w.pages, w.ram, w.dirty), (8, 12, 16));
    assert_eq!((w.dirty_lo, w.dirty_hi, w.watching), (16 + 8 * WORDS, 16 + 8 * WORDS + 4, 16 + 8 * WORDS + 8));
    assert!(!w.gated);
    // A 64-bit host's, as h2fastmem.h's H2FastAccess and H2MemoryShared.
    let n = Layout::NATIVE64;
    assert_eq!((n.view_memory, n.view_accesses, n.view_budget, n.view_preempt), (0, 8, 16, 24));
    assert_eq!((n.gate, n.pages, n.ram, n.dirty), (0, 8, 16, 24));
    assert_eq!((n.dirty_lo, n.dirty_hi, n.watching), (24 + 8 * WORDS, 24 + 8 * WORDS + 4, 24 + 8 * WORDS + 8));
    assert!(n.gated);
    for l in LAYOUTS {
        assert_eq!((l.page_physical, l.page_permissions, l.page_size), (0, 4, 8));
    }
}

#[test]
fn an_access_in_place_answers_ram_plus_physical_plus_offset_and_counts_it() {
    for l in LAYOUTS {
        for n in WIDTHS {
            for write in [false, true] {
                let mut w = World::new(l);
                w.map(0x12345, 0x7000, fastmem::READ | fastmem::WRITE);
                for off in [0, 1, 0x800, 4096 - n] {
                    let before = w.accesses();
                    let r = w.access(0x1234_5000 + off, n, write);
                    assert_eq!(r, Ran::Done(RAM + 0x7000 + u64::from(off)), "{l:?} n {n} off {off:#x}");
                    assert_eq!(w.accesses(), before + 1);
                    assert_eq!(w.gate(), 0, "the gate is let go");
                    assert_eq!(w.preempt(), 0);
                }
            }
        }
    }
}

#[test]
fn every_failed_check_leaves_for_the_helper_having_changed_nothing() {
    for l in LAYOUTS {
        for n in WIDTHS {
            for write in [false, true] {
                let need = if write { fastmem::WRITE } else { fastmem::READ };
                let other = if write { fastmem::READ } else { fastmem::WRITE };
                let cases: Vec<(&str, Box<dyn Fn(&mut World) -> u32>)> = vec![
                    ("no view", Box::new(|w| {
                        w.mem.write(0, 0, 0);
                        0x5000
                    })),
                    ("crosses its page", Box::new(move |_| 0x5000 + 4097 - n)),
                    ("no page table", Box::new(|w| {
                        let p = w.l.pages;
                        w.mem.write(SHARED + u64::from(p), w.l.pointer, 0);
                        0x5000
                    })),
                    ("unmapped", Box::new(|w| {
                        w.map(5, 0x3000, 0);
                        0x5000
                    })),
                    ("lacks the permission", Box::new(move |w| {
                        w.map(5, 0x3000, other);
                        0x5000
                    })),
                    ("physical page past RAM", Box::new(|w| {
                        w.map(5, fastmem::RAM_SIZE - 4096 + 1, fastmem::READ | fastmem::WRITE);
                        0x5000
                    })),
                    ("physical page at RAM's end", Box::new(|w| {
                        w.map(5, fastmem::RAM_SIZE, fastmem::READ | fastmem::WRITE);
                        0x5000
                    })),
                ];
                for (what, setup) in cases {
                    let mut w = World::new(l);
                    w.map(5, 0x3000, need);
                    w.set(w.l.watching, 1);
                    let addr = setup(&mut w);
                    let view = if what == "no view" { 0 } else { VIEW };
                    let before = w.mem.snapshot();
                    let r = access(&l, if write { Need::Write } else { Need::Read }, n);
                    assert_eq!(run(&r, &mut w.mem, &[view, u64::from(addr)]), Ran::Fallback, "{l:?} {what} n {n} write {write}");
                    assert_eq!(w.mem.snapshot(), before, "{l:?} {what}: nothing changed");
                }
            }
        }
    }
}

#[test]
fn the_gate_is_taken_only_entirely_clear_and_only_where_the_layout_is_gated() {
    for l in LAYOUTS {
        for gate in [1, 2, 3] {
            let mut w = World::new(l);
            w.map(5, 0x3000, fastmem::READ | fastmem::WRITE);
            w.set(l.gate, gate);
            let r = w.access(0x5000, 4, true);
            if l.gated {
                assert_eq!(r, Ran::Fallback, "gate {gate}");
                assert_eq!(w.gate(), gate, "the gate is left as found");
                assert_eq!(w.accesses(), 0);
            } else {
                assert_eq!(r, Ran::Done(RAM + 0x3000), "an ungated layout ignores the gate");
                assert_eq!(w.gate(), gate);
            }
        }
    }
}

#[test]
fn the_access_that_reaches_the_budget_expires_the_slice() {
    for l in LAYOUTS {
        for (budget, set) in [(1, true), (2, false), (0, false), (u64::MAX, false)] {
            let mut w = World::new(l);
            w.map(5, 0x3000, fastmem::READ);
            w.mem.set_u64(VIEW + u64::from(l.view_budget), budget);
            w.mem.set_u32(PREEMPT, 0x10);
            assert_eq!(w.access(0x5000, 4, false), Ran::Done(RAM + 0x3000));
            assert_eq!(w.preempt(), 0x10 | if set { fastmem::SLICE } else { 0 }, "budget {budget}");
        }
    }
}

#[test]
fn a_write_while_watching_marks_its_physical_page_and_nothing_else_does() {
    for l in LAYOUTS {
        let mut w = World::new(l);
        // Two guest pages on one physical page, a third elsewhere.
        w.map(5, 0x41000, fastmem::READ | fastmem::WRITE);
        w.map(6, 0x41000, fastmem::READ | fastmem::WRITE);
        w.map(7, 0x0200_0000, fastmem::READ | fastmem::WRITE);
        w.access(0x5000, 4, true);
        assert_eq!(w.dirty(), (vec![], fastmem::DIRTY_WORDS, 0), "not watching");
        w.set(l.watching, 1);
        w.access(0x5000, 4, false);
        assert_eq!(w.dirty(), (vec![], fastmem::DIRTY_WORDS, 0), "a load");
        w.access(0x6ffc, 4, true);
        let frame = 0x41000u32 >> 12;
        assert_eq!(w.dirty(), (vec![(frame >> 6, 1 << (frame & 63))], frame >> 6, (frame >> 6) + 1));
        w.access(0x7000, 16, true);
        let f2 = 0x0200_0000u32 >> 12;
        assert_eq!(
            w.dirty(),
            (vec![(frame >> 6, 1 << (frame & 63)), (f2 >> 6, 1 << (f2 & 63))], frame >> 6, (f2 >> 6) + 1)
        );
        // Again: the same words, no wider.
        w.access(0x5000, 1, true);
        assert_eq!(w.dirty().1..w.dirty().2, frame >> 6..(f2 >> 6) + 1);
    }
}

/// A write to a page whose bit is set writes nothing: the drain clears a
/// page's bit and its words together, so a set bit already lies in them.
/// Here the words are left empty on purpose, to show nothing is written.
#[test]
fn a_write_to_a_page_already_marked_writes_nothing() {
    for l in LAYOUTS {
        let mut w = World::new(l);
        w.map(5, 0x41000, fastmem::READ | fastmem::WRITE);
        w.set(l.watching, 1);
        let frame = 0x41000u32 >> 12;
        let word = SHARED + u64::from(l.dirty) + 8 * u64::from(frame >> 6);
        w.mem.set_u64(word, 1 << (frame & 63));
        let before = w.mem.snapshot();
        assert_eq!(w.access(0x5000, 4, true), Ran::Done(RAM + 0x41000));
        w.mem.set_u64(VIEW + u64::from(l.view_accesses), 0);
        assert_eq!(w.mem.snapshot(), before, "{l:?}: only the count changed");
    }
}

#[test]
fn every_tier_finds_each_width_and_direction_at_its_index() {
    for l in LAYOUTS {
        let all = fastmem::all(&l);
        assert_eq!(all.len(), 2 * WIDTHS.len());
        for n in WIDTHS {
            for (write, need) in [(false, Need::Read), (true, Need::Write)] {
                assert_eq!(all[fastmem::recipe_index(write, n)], access(&l, need, n), "{l:?} n {n} write {write}");
            }
        }
    }
}

#[test]
fn an_access_is_one_or_two_host_pieces_of_its_width() {
    for n in WIDTHS {
        let p = fastmem::pieces(n);
        assert_eq!(p.iter().map(|(_, b)| b).sum::<u32>(), n);
        assert_eq!(p[0].0, 0);
        assert!(p.windows(2).all(|w| w[1].0 == w[0].0 + w[0].1));
    }
}
