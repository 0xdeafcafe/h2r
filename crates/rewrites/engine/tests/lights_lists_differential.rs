//! The light cluster lists' removal `0x001cae40` (with the datum free
//! `0x0016ba40` inside) against [`engine::lights_seam::lists::remove`], on
//! the IR interpreter over the image's RAM (docs/rewrites/sim-bridge/lifted-to-rust-map.md,
//! "Objects, units, weapons, vehicles"). The lists are seeded: lights in
//! several clusters, chains pushed at the head or the tail of each cluster,
//! slots in shuffled order. Every light is removed in turn from a fresh copy
//! (and the lights in no cluster too); the arrays, the cluster table and the
//! light's list cell must agree byte for byte.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use engine::lights_seam::lists;
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, FlatMemory, Flow, Memory};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const NONE: u32 = u32::MAX;

/// The synthetic lists, in one window of RAM.
const BASE: u32 = 0x0078_4000;
const SPAN: u32 = 0x2000;
const RECORD: u32 = BASE;
const CLUSTERS: u32 = BASE + 0x100;
const CLUSTER_COUNT: u32 = 8;
const ELEMENTS: u32 = BASE + 0x200;
const ELEMENT_DATA: u32 = BASE + 0x400;
const ELEMENT_BITS: u32 = BASE + 0x800;
const CELLS: u32 = BASE + 0x900;
const CELL_DATA: u32 = BASE + 0xb00;
const CELL_BITS: u32 = BASE + 0x1000;
const LIGHT_CELL: u32 = BASE + 0x1100;
const STRIDE: u32 = 12;
const SLOTS: u32 = 40;

struct Seed(u64);

impl Seed {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

/// A list state: the bytes of [`BASE`]`..+`[`SPAN`], each light's first cell.
struct Lists {
    bytes: Vec<u8>,
    lights: Vec<(u32, u32)>,
}

impl Lists {
    fn put(&mut self, at: u32, v: u32) {
        let o = (at - BASE) as usize;
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put16(&mut self, at: u32, v: u16) {
        let o = (at - BASE) as usize;
        self.bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn get(&self, at: u32) -> u32 {
        let o = (at - BASE) as usize;
        u32::from_le_bytes(self.bytes[o..o + 4].try_into().unwrap())
    }
}

/// The datum array header at `at` with `live` slots below `high`.
fn header(l: &mut Lists, at: u32, data: u32, bits: u32, high: u32, live: u32) {
    l.put16(at, 0x6c6c);
    l.put(at + 0x20, SLOTS);
    l.put(at + 0x24, STRIDE);
    l.put(at + 0x34, high);
    l.put(at + 0x38, high);
    l.put(at + 0x3c, live);
    l.put(at + 0x40, 0x8100);
    l.put(at + 0x44, data);
    l.put(at + 0x48, bits);
}

fn build(seed: &mut Seed) -> Lists {
    let mut l = Lists { bytes: vec![0; SPAN as usize], lights: Vec::new() };
    l.put(RECORD, CLUSTERS);
    l.put(RECORD + 4, ELEMENTS);
    l.put(RECORD + 8, CELLS);
    for c in 0..CLUSTER_COUNT {
        l.put(CLUSTERS + 4 * c, NONE);
    }
    // Shuffled slots for the elements and the cells.
    let shuffled = |seed: &mut Seed| {
        let mut v: Vec<u32> = (0..SLOTS).collect();
        for i in (1..v.len()).rev() {
            v.swap(i, seed.next() as usize % (i + 1));
        }
        v
    };
    let (mut element_slots, mut cell_slots) = (shuffled(seed).into_iter(), shuffled(seed).into_iter());
    let (mut elements, mut cells) = (0u32, 0u32);
    let mut chains: Vec<Vec<u32>> = vec![Vec::new(); CLUSTER_COUNT as usize];
    let handle = |salt: u32, slot: u32| (salt << 16) | slot;
    let lights = 3 + seed.next() % 4;
    for i in 0..lights {
        let light = 0x0007_0000 | (0x100 + 7 * i);
        // The clusters this light is in: none, or up to four distinct ones.
        let mut mine = Vec::new();
        for _ in 0..seed.next() % 5 {
            let c = seed.next() % CLUSTER_COUNT;
            if !mine.contains(&c) {
                mine.push(c);
            }
        }
        let mut cell_handles = Vec::new();
        for c in mine {
            let (es, cs) = (element_slots.next().unwrap(), cell_slots.next().unwrap());
            elements += 1;
            cells += 1;
            let (eh, ch) = (handle(es + 1, es), handle(cs + 1, cs));
            l.put16(ELEMENT_DATA + STRIDE * es, (es + 1) as u16);
            l.put(ELEMENT_DATA + STRIDE * es + 4, light);
            l.put16(CELL_DATA + STRIDE * cs, (cs + 1) as u16);
            l.put16(CELL_DATA + STRIDE * cs + 4, c as u16);
            // The element goes at the head or the tail of its cluster's chain.
            let chain = &mut chains[c as usize];
            if seed.next() % 2 == 0 {
                chain.insert(0, eh);
            } else {
                chain.push(eh);
            }
            cell_handles.push((ch, cs));
        }
        // The light's cells chain in order.
        for (k, &(ch, cs)) in cell_handles.iter().enumerate() {
            let next = cell_handles.get(k + 1).map_or(NONE, |&(n, _)| n);
            l.put(CELL_DATA + STRIDE * cs + 8, next);
            let _ = ch;
        }
        l.lights.push((light, cell_handles.first().map_or(NONE, |&(h, _)| h)));
    }
    // Link each cluster's chain through the elements' `next`.
    for (c, chain) in chains.iter().enumerate() {
        l.put(CLUSTERS + 4 * c as u32, chain.first().copied().unwrap_or(NONE));
        for (k, &h) in chain.iter().enumerate() {
            let next = chain.get(k + 1).copied().unwrap_or(NONE);
            l.put(ELEMENT_DATA + STRIDE * (h & 0xffff) + 8, next);
        }
    }
    // The bitmaps and headers: the live slots, the high-water marks.
    let high = |slots: &[u32]| slots.iter().max().map_or(0, |m| m + 1);
    let live_elements: Vec<u32> = (0..SLOTS).filter(|&s| l.get(ELEMENT_DATA + STRIDE * s) & 0xffff != 0).collect();
    let live_cells: Vec<u32> = (0..SLOTS).filter(|&s| l.get(CELL_DATA + STRIDE * s) & 0xffff != 0).collect();
    for (live, bits) in [(&live_elements, ELEMENT_BITS), (&live_cells, CELL_BITS)] {
        let mut word = 0u32;
        for &s in live {
            word |= 1 << s;
        }
        l.put(bits, word);
    }
    header(&mut l, ELEMENTS, ELEMENT_DATA, ELEMENT_BITS, high(&live_elements), elements);
    header(&mut l, CELLS, CELL_DATA, CELL_BITS, high(&live_cells), cells);
    l
}

/// The lifted function at `entry` run to its return on `mem`.
fn lifted_call(entry: u32, mem: &mut FlatMemory, args: &[u32], setup: impl FnOnce(&mut Cpu)) -> Cpu {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    for f in [entry, 0x16ba40] {
        lifted::Code::prime(&mut code, f);
    }
    for (at, v) in [(STACK, EXIT)].into_iter().chain(args.iter().enumerate().map(|(i, &a)| (STACK + 4 + 4 * i as u32, a))) {
        assert!(mem.load(at, &v.to_le_bytes()));
    }
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    setup(&mut cpu);
    for _ in 0..200_000 {
        if cpu.eip == EXIT {
            return cpu;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return cpu,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

#[test]
fn remove_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else {
        eprintln!("SKIPPED remove_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    let mut seed = Seed(0x0123_4567_89ab_cdef);
    let (mut removed, mut with_cells) = (0, 0);
    for _ in 0..300 {
        let lists_state = build(&mut seed);
        // The lifted pass: removes the lights one after another from one
        // memory, the Rust pass the same from another.
        let mut lifted_mem = ram.clone();
        assert!(lifted_mem.load(BASE, &lists_state.bytes));
        let mut typed = FakeGuest::new();
        typed.map(BASE, SPAN).map(STACK - 0x100, 0x200);
        typed.put(BASE, &lists_state.bytes);
        let mut order: Vec<usize> = (0..lists_state.lights.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, seed.next() as usize % (i + 1));
        }
        for i in order {
            let (light, _) = lists_state.lights[i];
            // The light's first cell as the lists now hold it: the record's
            // word is set by the build, not changed by other lights' removal.
            let first = lists_state.lights[i].1;
            let mut word = [0; 4];
            word.copy_from_slice(&first.to_le_bytes());
            assert!(lifted_mem.load(LIGHT_CELL, &word));
            lifted_call(0x001c_ae40, &mut lifted_mem, &[light, LIGHT_CELL], |cpu| cpu.gpr[7] = RECORD);
            let mut cell = [0; 4];
            lifted_mem.read(LIGHT_CELL, &mut cell).unwrap();
            assert_eq!(u32::from_le_bytes(cell), NONE, "the lifted body clears the light's cell");
            lists::remove(&mut typed, RECORD, light, first).expect("the lists");
            let mut want = vec![0; SPAN as usize];
            lifted_mem.read(BASE, &mut want).unwrap();
            let mut got = typed.bytes(BASE, SPAN as usize).unwrap();
            // The light's cell is the caller's: the lifted body writes it, the
            // Rust leaves it to the host.
            got[(LIGHT_CELL - BASE) as usize..(LIGHT_CELL - BASE) as usize + 4].copy_from_slice(&NONE.to_le_bytes());
            assert_eq!(want, got, "after removing light {light:#x} (first cell {first:#x})");
            removed += 1;
            with_cells += usize::from(first != NONE);
        }
    }
    assert!(removed > 800 && with_cells > 500, "{removed} removed, {with_cells} with cells");
}
