//! `sim_effects::particle::clock` against the originals, lifted and run on
//! the IR interpreter from the same seeded state:
//!
//! - `new_location` and `link_location` against `0x00248620` and
//!   `0x00248d90`: the location pool and the system's list must be the
//!   typed side's, byte for byte, with the effects stream word, the handle
//!   `0x248620` returns, and the stack pointer. The datum allocator
//!   `0x0016b840` runs lifted inside. Some cases fill the pool, so the
//!   original returns -1 and links nothing.
//! - `fade` against `0x00248970` with an entry that has no emitter blocks,
//!   so it runs from its entry to its return without the emitter step: the
//!   location's `+2`, `+0x10..+0x1c` and `+0x1c`, and the evaluator block's
//!   input 7 must be the port's. The entry lookup `0x001751d0` is answered
//!   by the harness (it returns the seeded entry). Each case seeds the
//!   entry's six ramp words (now and then NaN), the system's flags, up to
//!   three observers, the director word, the no-LOD block and the
//!   `always` byte.
//!
//! - the owner's pairs (`owner::Pairs`) against `0x178af0`, `0x178b30` and
//!   `0x178b80`, the node copy (`walk::copy_node`) against `0x175180`, and
//!   the walk's location filter (`walk::accepts`, `walk::flagged`) against
//!   `0x17ae50`, over seeded effect, system and location pools. The walk's
//!   surface test and loop (`0x178c80`) are the typed code's over those
//!   leaves and `clock::system_tick`.
//!
//! - the system colour (`colour::system_colour`) against `0x175a80` with
//!   its unpack and pack, the place record (`walk::place_record`) against
//!   `0x178bc0` with `0x3eb20` answering no (the view's shift is a logged
//!   gap), and the event start (`stepper::event_duration`, `begin_system`)
//!   against `0x1782a0` with `0x17add0`: the duration from the effect's
//!   stream, the effect's event words and each system's flags, age and rate.
//!
//! The emitter step `0x247470` inside `0x248970` and `0x175270` itself are
//! not run here: the step has its own differential
//! (`particle_emitter_differential.rs`) and the tick's own words are the
//! typed code's (`clock::system_tick` over those leaves).
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it particle_clock_differential:: -- --nocapture
//! ```

#![cfg(feature = "differential")]

use std::collections::BTreeMap;

mod common;

use common::{IMAGE_SHA256, sha256, xbe_path};
use ir::IrInsn;
use ir::interp::{self, Cpu, FlatMemory};
use sim_effects::particle::clock::{self, Lod, Observer};
use sim_effects::particle::records::{LocationRecord, NONE, System};
use sim_effects::particle::shape::Retail;
use sim_effects::particle::table::ParticleTable;

const RAM: usize = 64 << 20;
const HARNESS_EXIT: u32 = 0xFFFF_FFFC;
const STACK_TOP: u32 = 0x03ff_0000;
const STEP_LIMIT: u64 = 200_000;
const MXCSR: u32 = 0x1f80;

const NEW_LOCATION: u32 = 0x0024_8620;
const LINK_LOCATION: u32 = 0x0024_8d90;
const FADE: u32 = 0x0024_8970;
const LOOKUP_ENTRY: u32 = 0x0017_51d0;

// The seeded records.
const SEEDS: u32 = 0x0300_0000;
const ORIGIN: u32 = 0x0300_0100;
const SYSTEM_REC: u32 = 0x0300_0200;
const ENTRY: u32 = 0x0300_0300;
const LOC: u32 = 0x0300_0400;
const PROPS: u32 = 0x0300_0500;
const PREV: u32 = 0x0300_0600;
const OBSERVER_HEADER: u32 = 0x0300_0700;
const NO_LOD_BLOCK: u32 = 0x0300_0800;
const ARRAYS: u32 = 0x0310_0000;

/// The image's globals the code reads.
const STREAM_PTR: u32 = 0x004e_7408;
const SYSTEMS: u32 = 0x0051_0c74;
const LOCATIONS: u32 = 0x0051_ec8c;
const ORIGIN_PTR: u32 = 0x0046_8788;
const FRAME_COUNTER: u32 = 0x004b_a034;
const OBSERVER_COUNT_PTR: u32 = 0x004e_8c20;
const OBSERVERS: u32 = 0x004e_9c8c;
const OBSERVER_SIZE: u32 = 0x358;
const DIRECTOR: u32 = 0x0046_86c4;
const NO_LOD_PTR: u32 = 0x0051_0c50;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn u32(&mut self) -> u32 {
        self.next() as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.u32() % n
    }
    fn chance(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }
    /// A float in `[0, max)` to a thousandth.
    fn up_to(&mut self, max: u32) -> f32 {
        self.below(max * 1000) as f32 / 1000.0
    }
    /// A float in `(-max, max)`.
    fn signed(&mut self, max: u32) -> f32 {
        self.up_to(max) - self.up_to(max)
    }
}

fn put(mem: &mut FlatMemory, a: u32, v: u32) {
    mem.bytes[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
}

fn put16(mem: &mut FlatMemory, a: u32, v: u16) {
    mem.bytes[a as usize..a as usize + 2].copy_from_slice(&v.to_le_bytes());
}

fn word(mem: &FlatMemory, a: u32) -> u32 {
    u32::from_le_bytes(mem.bytes[a as usize..a as usize + 4].try_into().unwrap())
}

fn bytes(mem: &FlatMemory, a: u32, n: u32) -> Vec<u8> {
    mem.bytes[a as usize..(a + n) as usize].to_vec()
}

struct Image_<'a>(&'a FlatMemory);

impl Retail for Image_<'_> {
    fn byte(&self, at: u32) -> u8 {
        self.0.bytes[at as usize]
    }
}

struct Lifted<'a> {
    lifter: &'a lift::Lifter<'a>,
    cache: BTreeMap<u32, IrInsn>,
}

impl Lifted<'_> {
    fn lift(&mut self, entry: u32) {
        if let Some(f) = self.lifter.lift(entry) {
            for insn in f.blocks.into_values().flat_map(|b| b.insns) {
                self.cache.entry(insn.pc).or_insert(insn);
            }
        }
    }

    fn run(&mut self, cpu: &mut Cpu, mem: &mut FlatMemory, exits: &[u32]) -> Result<u32, String> {
        let mut pc = cpu.eip;
        let mut steps = 0;
        while !exits.contains(&pc) {
            steps += 1;
            if steps > STEP_LIMIT {
                return Err("step limit".into());
            }
            if !self.cache.contains_key(&pc) {
                self.lift(pc);
            }
            let insn = self.cache.get(&pc).ok_or_else(|| format!("not lifted: {pc:#x}"))?;
            pc = interp::step(cpu, mem, insn).map_err(|e| format!("{pc:#x}: {e:?}"))?.target();
        }
        cpu.eip = pc;
        Ok(pc)
    }
}

fn with_image(f: impl FnOnce(&FlatMemory, Lifted<'_>)) -> bool {
    let Some(path) = xbe_path() else {
        return false;
    };
    let data = std::fs::read(&path).unwrap();
    assert_eq!(sha256(&data), IMAGE_SHA256, "the retail XBE only");
    let x = xbe::Xbe::parse(&data).unwrap();
    let analysis = analyze::analyze(&x).unwrap();
    let lifter = lift::Lifter::new(&analysis, &x).unwrap();
    let image = lift::harness::load_image(&x).unwrap();
    f(&image, Lifted { lifter: &lifter, cache: BTreeMap::new() });
    true
}

fn seeds() -> Vec<u64> {
    std::env::var("H2_DIFF_SEEDS")
        .map(|s| s.split(',').map(|v| v.trim().parse().unwrap()).collect())
        .unwrap_or_else(|_| vec![1, 7, 99])
}

/// A guest datum array of `capacity` slots of `size` bytes at `header`,
/// its data and bitmap after it.
fn array(mem: &mut FlatMemory, global: u32, header: u32, capacity: u32, size: u32) {
    put(mem, global, header);
    put(mem, header + 0x20, capacity);
    put(mem, header + 0x24, size);
    put(mem, header + 0x44, header + 0x100);
    put(mem, header + 0x48, header + 0x100 + capacity * size);
}

fn cpu(r: &mut Rng, eip: u32, esp: u32) -> Cpu {
    let mut c = Cpu { gpr: [r.u32(), r.u32(), r.u32(), r.u32(), esp, r.u32(), r.u32(), r.u32()], fs_base: RAM as u32, eip, ..Cpu::default() };
    c.mxcsr = MXCSR;
    c.x87.control = 0x027f;
    c
}

#[test]
fn a_location_and_its_link_match_the_lifted_original() {
    if !with_image(locations) {
        eprintln!("SKIPPED a_location_and_its_link_match_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn locations(image: &FlatMemory, mut l: Lifted<'_>) {
    l.lift(NEW_LOCATION);
    l.lift(LINK_LOCATION);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..256u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();

            // One system, with up to four locations already linked (four is a full pool).
            let mut table = ParticleTable::with_capacity(4, 4, 4);
            let mut sys = System::default();
            for o in (0..0x54).step_by(4) {
                sys.set_word(o, r.u32());
            }
            sys.set_word(0x30, NONE);
            sys.set_word(0x34, NONE);
            let system = table.systems.alloc(sys).unwrap();
            let before = r.below(5);
            let mut last: Option<sim_world::Handle> = None;
            for _ in 0..before {
                let mut rec = LocationRecord::default();
                for o in (4..0x34).step_by(4) {
                    rec.set_word(o, r.u32());
                }
                rec.set_next(NONE);
                let h = table.locations.alloc(rec).unwrap();
                match last {
                    Some(prev) => table.locations.get_mut(prev).unwrap().set_next(h.raw()),
                    None => table.systems.get_mut(system).unwrap().set_word(0x30, h.raw()),
                }
                table.systems.get_mut(system).unwrap().set_word(0x34, h.raw());
                last = Some(h);
            }

            array(&mut mem, SYSTEMS, ARRAYS, 4, 0x54);
            array(&mut mem, LOCATIONS, ARRAYS + 0x4000, 4, 0x34);
            table.scatter(&mut RamMut(&mut mem)).unwrap();
            put(&mut mem, STREAM_PTR, SEEDS);
            let stream = r.u32();
            put(&mut mem, SEEDS + 4, stream);
            put(&mut mem, ORIGIN_PTR, ORIGIN);
            for i in 0..3 {
                put(&mut mem, ORIGIN + 4 * i, r.u32());
            }
            let frame = r.u32();
            put(&mut mem, FRAME_COUNTER, frame);

            // The typed side, from the same bytes.
            let mut t_table = ParticleTable::import(&RamRef(&mem)).unwrap();
            let mut t_stream = stream;
            let made = clock::new_location(&mut t_table, &Image_(&mem), &mut t_stream, frame);
            if let Some(h) = made {
                clock::link_location(&mut t_table, system, h);
            }

            // The original: the location, then (if there is one) its link.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            let mut c = cpu(&mut r, NEW_LOCATION, esp);
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4, "{at}: ret");
            assert_eq!(c.gpr[0], made.map_or(NONE, |h| h.raw()), "{at}: the handle 0x248620 returns");
            if let Some(h) = made {
                let loc_addr = word(&mem, word(&mem, LOCATIONS) + 0x44) + (h.raw() & 0xffff) * 0x34;
                let sys_addr = word(&mem, word(&mem, SYSTEMS) + 0x44) + (system.raw() & 0xffff) * 0x54;
                let esp = STACK_TOP - 0x500;
                put(&mut mem, esp, HARNESS_EXIT);
                put(&mut mem, esp + 4, sys_addr + 0x34);
                let mut c = cpu(&mut r, LINK_LOCATION, esp);
                c.gpr[6] = loc_addr;
                c.gpr[7] = sys_addr + 0x30;
                l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
                assert_eq!(c.gpr[4], esp + 4 + 4, "{at}: ret 4");
                *seen.entry(format!("linked after {before}")).or_default() += 1;
            } else {
                *seen.entry("pool full".into()).or_default() += 1;
            }
            let guest = ParticleTable::import(&RamRef(&mem)).unwrap_or_else(|e| panic!("{at}: the guest's arrays: {e:?}"));
            assert_eq!(guest.locations.encode(), t_table.locations.encode(), "{at}: the locations");
            assert_eq!(guest.systems.encode(), t_table.systems.encode(), "{at}: the systems");
            assert_eq!(word(&mem, SEEDS + 4), t_stream, "{at}: the stream");
        }
    }
    eprintln!("locations: all equal; {seen:#?}");
}

#[test]
fn the_emission_fade_matches_the_lifted_original() {
    if !with_image(fades) {
        eprintln!("SKIPPED the_emission_fade_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn fades(image: &FlatMemory, mut l: Lifted<'_>) {
    l.lift(FADE);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..512u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();

            // The entry: the ramp's six words (one now and then not a number), no emitters.
            let near = r.up_to(50);
            let ramp_in = r.up_to(30);
            let ramp_out = r.up_to(30);
            let far = near + ramp_in + ramp_out + r.up_to(100);
            let mut ramp = [near, ramp_in, if r.chance(4) { 1.0 / ramp_in.max(0.5) } else { r.up_to(2) }, far, ramp_out, if r.chance(4) { 1.0 / ramp_out.max(0.5) } else { r.up_to(2) }];
            if r.chance(16) {
                ramp[r.below(6) as usize] = f32::NAN;
            }
            for (i, v) in ramp.iter().enumerate() {
                put(&mut mem, ENTRY + 0x18 + 4 * i as u32, v.to_bits());
            }
            put(&mut mem, ENTRY + 0x30, 0);

            // The system's flags (bit 10 floors the fade), the location, the evaluator block.
            let flags = r.u32() as u16;
            put16(&mut mem, SYSTEM_REC + 0xc, flags);
            for o in (0..0x34).step_by(4) {
                put(&mut mem, LOC + o, r.u32());
            }
            put(&mut mem, LOC + 4, NONE);
            for o in (0..0x54).step_by(4) {
                put(&mut mem, PROPS + o, r.u32());
            }
            let place = [r.signed(100), r.signed(100), r.signed(100)];
            for (i, v) in place.iter().enumerate() {
                put(&mut mem, PREV + 0x28 + 4 * i as u32, v.to_bits());
            }

            // The observers, the director and the no-LOD block.
            let count = r.below(4);
            put(&mut mem, OBSERVER_COUNT_PTR, OBSERVER_HEADER);
            put16(&mut mem, OBSERVER_HEADER + 8, count as u16);
            let mut observers = Vec::new();
            for i in 0..count {
                let o = Observer { position: [r.signed(100), r.signed(100), r.signed(100)], scale: if r.chance(3) { 1.0 } else { r.up_to(3) } };
                let at = OBSERVERS + i * OBSERVER_SIZE;
                for (k, v) in o.position.iter().enumerate() {
                    put(&mut mem, at + 4 * k as u32, v.to_bits());
                }
                put(&mut mem, at + 0x50, o.scale.to_bits());
                observers.push(o);
            }
            put16(&mut mem, DIRECTOR, r.below(4) as u16);
            let no_lod = r.chance(5);
            put(&mut mem, NO_LOD_PTR, if r.chance(3) || no_lod { NO_LOD_BLOCK } else { 0 });
            mem.bytes[(NO_LOD_BLOCK + 5) as usize] = u8::from(no_lod);
            let no_lod = word(&mem, NO_LOD_PTR) != 0 && mem.bytes[(NO_LOD_BLOCK + 5) as usize] != 0;
            let always = r.chance(3);
            let b = r.signed(10);

            // The typed side.
            let lod = Lod { observers: Some(observers), no_lod, frame: 0, always };
            let emission = clock::fade(&Image_(&mem), ENTRY, flags, &lod, place);

            // The expected bytes: the location's byte, position and emission, and input 7.
            let mut expect = mem.clone();
            expect.bytes[(LOC + 2) as usize] = u8::from(always);
            for (i, v) in place.iter().enumerate() {
                put(&mut expect, LOC + 0x10 + 4 * i as u32, v.to_bits());
            }
            put(&mut expect, LOC + 0x1c, emission.to_bits());
            put(&mut expect, PROPS + 0x1c, emission.to_bits());

            // The original, with the entry lookup answered.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            for (i, v) in [LOC, b.to_bits(), SYSTEM_REC, PROPS, PREV].into_iter().enumerate() {
                put(&mut mem, esp + 4 + 4 * i as u32, v);
            }
            let mut c = cpu(&mut r, FADE, esp);
            c.gpr[0] = (c.gpr[0] & !0xff) | u32::from(always);
            loop {
                let pc = l.run(&mut c, &mut mem, &[HARNESS_EXIT, LOOKUP_ENTRY]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
                if pc == HARNESS_EXIT {
                    break;
                }
                assert_eq!(c.gpr[1], SYSTEM_REC, "{at}: the entry lookup is given the system");
                let esp = c.gpr[4];
                let ret = word(&mem, esp);
                c.gpr[0] = ENTRY;
                c.eip = ret;
                c.gpr[4] = esp + 4;
            }
            assert_eq!(c.gpr[4], esp + 4 + 0x14, "{at}: ret 0x14");
            assert_eq!(bytes(&mem, LOC, 0x34), bytes(&expect, LOC, 0x34), "{at}: the location (emission {emission})");
            assert_eq!(bytes(&mem, PROPS, 0x54), bytes(&expect, PROPS, 0x54), "{at}: the evaluator block");
            assert_eq!(bytes(&mem, ENTRY, 0x38), bytes(&expect, ENTRY, 0x38), "{at}: the entry");
            assert_eq!(bytes(&mem, SYSTEM_REC, 0x10), bytes(&expect, SYSTEM_REC, 0x10), "{at}: the system");
            let kind = if always {
                "always"
            } else if emission == 0.0 {
                "zero"
            } else if emission == 1.0 {
                "one"
            } else {
                "ramp"
            };
            *seen.entry(kind.into()).or_default() += 1;
            if no_lod {
                *seen.entry("no lod".into()).or_default() += 1;
            }
            if flags & clock::FLOOR != 0 {
                *seen.entry("floored".into()).or_default() += 1;
            }
        }
    }
    eprintln!("fade: all equal; {seen:#?}");
}

/// The interpreter's RAM as `guest_layout` memory, for the store's import and scatter.
fn span(m: &FlatMemory, addr: u32, len: usize) -> Option<std::ops::Range<usize>> {
    let off = addr.checked_sub(m.base)? as usize;
    let end = off.checked_add(len)?;
    (end <= m.bytes.len()).then_some(off..end)
}

struct RamRef<'a>(&'a FlatMemory);

impl guest_layout::Mem for RamRef<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
        let r = span(self.0, addr, buf.len()).ok_or(guest_layout::Fault { addr, len: buf.len() as _, write: false })?;
        buf.copy_from_slice(&self.0.bytes[r]);
        Ok(())
    }
}

struct RamMut<'a>(&'a mut FlatMemory);

impl guest_layout::Mem for RamMut<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
        let r = span(self.0, addr, buf.len()).ok_or(guest_layout::Fault { addr, len: buf.len() as _, write: false })?;
        buf.copy_from_slice(&self.0.bytes[r]);
        Ok(())
    }
}

impl guest_layout::MemMut for RamMut<'_> {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::Fault> {
        let r = span(self.0, addr, data.len()).ok_or(guest_layout::Fault { addr, len: data.len() as _, write: true })?;
        self.0.bytes[r].copy_from_slice(data);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The owner's pairs, the node copy and the location filter of the walk
// `0x178c80` (`particle::owner`, `particle::walk`) against `0x178af0`,
// `0x178b30`, `0x178b80`, `0x175180` and `0x17ae50`, lifted.
// ---------------------------------------------------------------------------

const EFFECT_POOL: u32 = 0x004e_a93c;
const LOCATION_POOL: u32 = 0x004e_a938;
const HAS_FREE: u32 = 0x0017_8af0;
const ADD_PAIR: u32 = 0x0017_8b30;
const FORGET_PAIR: u32 = 0x0017_8b80;
const NODE_COPY: u32 = 0x0017_5180;
const FILTER: u32 = 0x0017_ae50;
const WORDS: u32 = 0x0300_0a00;
const CURSOR: u32 = 0x0300_0b00;

fn pairs_at(mem: &FlatMemory, base: u32) -> [(u32, u32); 16] {
    std::array::from_fn(|i| (word(mem, base + 8 * i as u32), word(mem, base + 8 * i as u32 + 4)))
}

#[test]
fn the_owner_pairs_match_the_lifted_original() {
    if !with_image(owner_pairs) {
        eprintln!("SKIPPED the_owner_pairs_match_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn owner_pairs(image: &FlatMemory, mut l: Lifted<'_>) {
    use sim_effects::particle::owner::Pairs;
    for f in [HAS_FREE, ADD_PAIR, FORGET_PAIR] {
        l.lift(f);
    }
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..256u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();
            let header = ARRAYS + 0x1_0000;
            array(&mut mem, EFFECT_POOL, header, 4, 0x190);
            let slot = r.below(4);
            let handle = slot | (r.below(0x7fff) + 1) << 16;
            let base = header + 0x100 + slot * 0x190 + 0x110;
            // Free, in use, a system with key 0, a key with no system.
            let mut slots = [(0, NONE); 16];
            let free_bias = r.below(4);
            for pair in &mut slots {
                *pair = match r.below(4 + free_bias) {
                    0 => (r.u32() | 1, r.below(0x100)),
                    1 => (0, r.below(0x100)),
                    2 => (r.u32() | 1, NONE),
                    _ => (0, NONE),
                };
            }
            for (i, s) in slots.iter().enumerate() {
                put(&mut mem, base + 8 * i as u32, s.0);
                put(&mut mem, base + 8 * i as u32 + 4, s.1);
            }
            let typed = Pairs::from_slots(slots);

            // 0x178af0 (eax: the effect) -> al.
            let mut m = mem.clone();
            let esp = STACK_TOP - 0x400;
            put(&mut m, esp, HARNESS_EXIT);
            let mut c = cpu(&mut r, HAS_FREE, esp);
            c.gpr[0] = handle;
            l.run(&mut c, &mut m, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[0] & 0xff, u32::from(typed.has_free()), "{at}: the free pair test");
            *seen.entry(format!("free {}", typed.has_free())).or_default() += 1;

            // 0x178b30 (eax: the effect; stack: key, system), ret 8.
            let (key, system) = (r.u32(), r.below(0x100));
            let mut m = mem.clone();
            put(&mut m, esp, HARNESS_EXIT);
            put(&mut m, esp + 4, key);
            put(&mut m, esp + 8, system);
            let mut c = cpu(&mut r, ADD_PAIR, esp);
            c.gpr[0] = handle;
            l.run(&mut c, &mut m, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 8, "{at}: ret 8");
            let mut added = typed;
            added.add(key, system);
            assert_eq!(pairs_at(&m, base), added.slots(), "{at}: the pairs after the add");

            // 0x178b80 (eax: the effect, edx: the system).
            let wanted = if r.chance(2) { slots[r.below(16) as usize].1 } else { r.below(0x100) };
            let mut m = mem.clone();
            put(&mut m, esp, HARNESS_EXIT);
            let mut c = cpu(&mut r, FORGET_PAIR, esp);
            c.gpr[0] = handle;
            c.gpr[2] = wanted;
            l.run(&mut c, &mut m, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            let mut gone = typed;
            gone.forget(wanted);
            assert_eq!(pairs_at(&m, base), gone.slots(), "{at}: the pairs after the forget");
        }
    }
    eprintln!("owner pairs: all equal; {seen:#?}");
}

#[test]
fn the_node_copy_matches_the_lifted_original() {
    if !with_image(node_copy) {
        eprintln!("SKIPPED the_node_copy_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn node_copy(image: &FlatMemory, mut l: Lifted<'_>) {
    use sim_effects::particle::walk;
    l.lift(NODE_COPY);
    for seed in seeds() {
        for n in 0..128u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();
            // Four systems; s0's children are s1 then s2, s1's child is s3 (or fewer).
            let mut table = ParticleTable::with_capacity(4, 4, 4);
            let mut handles = Vec::new();
            for _ in 0..4 {
                let mut sys = System::default();
                for o in (0..0x54).step_by(4) {
                    sys.set_word(o, r.u32());
                }
                for link in [0x38, 0x40] {
                    sys.set_word(link, NONE);
                }
                handles.push(table.systems.alloc(sys).unwrap());
            }
            let shape = r.below(3);
            if shape < 2 {
                table.systems.get_mut(handles[0]).unwrap().set_word(0x40, handles[1].raw());
                if shape == 0 {
                    table.systems.get_mut(handles[1]).unwrap().set_word(0x38, handles[2].raw());
                }
                table.systems.get_mut(handles[1]).unwrap().set_word(0x40, handles[3].raw());
            }
            array(&mut mem, SYSTEMS, ARRAYS, 4, 0x54);
            table.scatter(&mut RamMut(&mut mem)).unwrap();
            let words = [r.u32(), r.u32()];
            put(&mut mem, WORDS, words[0]);
            put(&mut mem, WORDS + 4, words[1]);

            let mut typed = ParticleTable::import(&RamRef(&mem)).unwrap();
            walk::copy_node(&mut typed, handles[0], words);

            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            put(&mut mem, esp + 4, WORDS);
            let mut c = cpu(&mut r, NODE_COPY, esp);
            c.gpr[1] = word(&mem, ARRAYS + 0x44) + (handles[0].raw() & 0xffff) * 0x54;
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 4, "{at}: ret 4");
            let guest = ParticleTable::import(&RamRef(&mem)).unwrap_or_else(|e| panic!("{at}: the guest's arrays: {e:?}"));
            assert_eq!(guest.systems.encode(), typed.systems.encode(), "{at}: the systems");
        }
    }
}

#[test]
fn the_location_filter_matches_the_lifted_original() {
    if !with_image(location_filter) {
        eprintln!("SKIPPED the_location_filter_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn location_filter(image: &FlatMemory, mut l: Lifted<'_>) {
    use sim_effects::particle::walk;
    l.lift(FILTER);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..256u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();
            let header = ARRAYS + 0x2_0000;
            array(&mut mem, LOCATION_POOL, header, 8, 0x3c);
            let data = header + 0x100;
            // A chain of locations 0..count with random node words.
            let count = r.below(5) + 1;
            let mut nodes: Vec<u16> = Vec::new();
            for i in 0..count {
                let node = match r.below(3) {
                    0 => 0xffff,
                    1 => 0x8000 | r.u32() as u16,
                    _ => r.u32() as u16 & 0x7fff,
                };
                nodes.push(node);
                put16(&mut mem, data + i * 0x3c + 2, node);
                put(&mut mem, data + i * 0x3c + 4, if i + 1 < count { i + 1 } else { NONE });
            }
            let mode = [0i16, 1, 2, 3, -1, 5][r.below(6) as usize];
            let first = if r.chance(8) { NONE } else { r.below(count) };
            put(&mut mem, CURSOR, first);

            // The typed filter over the same chain.
            let (mut found, mut cursor) = (None, first);
            while cursor != NONE && found.is_none() {
                let i = cursor;
                cursor = if i + 1 < count { i + 1 } else { NONE };
                if walk::accepts(mode, walk::flagged(nodes[i as usize])) {
                    found = Some(i);
                }
            }

            // 0x17ae50 (stack: effect, &cursor, mode), ret 12.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            put(&mut mem, esp + 4, r.u32());
            put(&mut mem, esp + 8, CURSOR);
            put(&mut mem, esp + 12, (r.u32() & 0xffff_0000) | u32::from(mode as u16));
            let mut c = cpu(&mut r, FILTER, esp);
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 12, "{at}: ret 12");
            assert_eq!(c.gpr[0], found.map_or(0, |i| data + i * 0x3c), "{at}: the location (mode {mode}, nodes {nodes:x?}, from {first:#x})");
            assert_eq!(word(&mem, CURSOR), cursor, "{at}: the cursor");
            *seen.entry(format!("mode {mode} {}", if found.is_some() { "found" } else { "none" })).or_default() += 1;
        }
    }
    eprintln!("location filter: all equal; {seen:#?}");
}

// ---------------------------------------------------------------------------
// The system colour `0x175a80`, the place record `0x178bc0` and the event
// start `0x1782a0` with `0x17add0` (`particle::colour`, `walk::place_record`,
// `stepper::event_duration` and `begin_system`) against the lifted
// originals.
// ---------------------------------------------------------------------------

const SYSTEM_COLOUR: u32 = 0x0017_5a80;
const PLACE_RECORD: u32 = 0x0017_8bc0;
const CLUSTER_VISIBLE: u32 = 0x0003_eb20;
const EVENT_START: u32 = 0x0017_82a0;
const OBJECT_POOL: u32 = 0x004e_0300;
const TAG_TABLE_PTR: u32 = 0x004e_3b44;

const EV_TAGS: u32 = 0x0320_0000;
const EV_TAG_DATA: u32 = 0x0320_0100;
const EV_EVENTS: u32 = 0x0320_0200;
const EV_STREAMS: u32 = 0x0320_0400;
const PR_EFFECT: u32 = 0x0320_0500;
const PR_LOCATION: u32 = 0x0320_0a00;
const PR_OUT: u32 = 0x0320_0b00;
const PR_BODY: u32 = 0x0320_1000;

#[test]
fn the_system_colour_matches_the_lifted_original() {
    if !with_image(system_colour) {
        eprintln!("SKIPPED the_system_colour_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn system_colour(image: &FlatMemory, mut l: Lifted<'_>) {
    use sim_effects::particle::colour::{self, Tint};
    l.lift(SYSTEM_COLOUR);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..512u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();
            let before = r.u32();
            put(&mut mem, SYSTEM_REC + 0x50, before);
            // Colours with every byte value reachable, the top byte included.
            let (a, b) = (r.u32(), r.u32());
            let (slot44, slot48) = (r.chance(2), r.chance(2));
            let by_effect = u32::from(slot44) * (1 + r.below(255));
            let modulate = u32::from(slot48) * (1 + r.below(255));

            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            put(&mut mem, esp + 4, (r.u32() & 0xffff_ff00) | by_effect);
            let mut c = cpu(&mut r, SYSTEM_COLOUR, esp);
            c.gpr[0] = (r.u32() & 0xffff_ff00) | modulate;
            c.gpr[1] = a;
            c.gpr[6] = SYSTEM_REC;
            c.gpr[7] = b;
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 4, "{at}: ret 4");

            let tint = Tint { by_effect: slot44, modulate: slot48, colours: [a, b] };
            let typed = colour::system_colour(&Image_(&mem), &tint).unwrap_or(before);
            assert_eq!(word(&mem, SYSTEM_REC + 0x50), typed, "{at}: the colour ({tint:x?}, was {before:#x})");
            *seen.entry(format!("by_effect {slot44} modulate {slot48}")).or_default() += 1;
        }
    }
    eprintln!("system colour: all equal; {seen:#?}");
}

#[test]
fn the_place_record_matches_the_lifted_original() {
    if !with_image(place_record) {
        eprintln!("SKIPPED the_place_record_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn place_record(image: &FlatMemory, mut l: Lifted<'_>) {
    use sim_effects::particle::emitter::PlaceRecord;
    use sim_effects::particle::walk::{self, Mounted};
    l.lift(PLACE_RECORD);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    let to_place = |w: &[u32; 13]| {
        let f = |i: usize| f32::from_bits(w[i]);
        PlaceRecord { scale: f(0), matrix: [f(1), f(2), f(3), f(4), f(5), f(6), f(7), f(8), f(9)], position: [f(10), f(11), f(12)] }
    };
    let to_words = |p: &PlaceRecord| -> [u32; 13] {
        let m = p.matrix.map(f32::to_bits);
        [p.scale.to_bits(), m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], p.position[0].to_bits(), p.position[1].to_bits(), p.position[2].to_bits()]
    };
    for seed in seeds() {
        for n in 0..256u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();

            // The object pool: slot 3 holds one body, its node table at +0x200.
            let header = ARRAYS + 0x8_0000;
            array(&mut mem, OBJECT_POOL, header, 8, 12);
            put(&mut mem, header + 0x100 + 3 * 12 + 8, PR_BODY);
            let count = 1 + r.below(6);
            put16(&mut mem, PR_BODY + 0x116, 0x200);
            let mut nodes = Vec::new();
            for i in 0..count {
                let w: [u32; 13] = std::array::from_fn(|_| r.signed(8).to_bits());
                for (k, v) in w.iter().enumerate() {
                    put(&mut mem, PR_BODY + 0x200 + i * 0x34 + 4 * k as u32, *v);
                }
                nodes.push(to_place(&w));
            }

            // The effect: its object (or none), no view-model (+0x58 is -1).
            let object = if r.chance(5) { NONE } else { 0x0001_0003 };
            for o in (0..0x190).step_by(4) {
                put(&mut mem, PR_EFFECT + o, r.u32());
            }
            put(&mut mem, PR_EFFECT + 0x48, object);
            put(&mut mem, PR_EFFECT + 0x58, NONE);

            // The location: a node (none, flagged or plain, in range) and its own place.
            let node = match r.below(4) {
                0 => 0xffff,
                1 => 0x8000 | r.below(count) as u16,
                _ => r.below(count) as u16,
            };
            put16(&mut mem, PR_LOCATION + 2, node);
            let local: [u32; 13] = std::array::from_fn(|_| r.signed(8).to_bits());
            for (k, v) in local.iter().enumerate() {
                put(&mut mem, PR_LOCATION + 8 + 4 * k as u32, *v);
            }

            let typed = walk::place_record(node, &to_place(&local), &Mounted { object, nodes: &nodes });

            // 0x3eb20 (the view's cluster test) answers no: nothing is shifted.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            put(&mut mem, esp + 4, r.u32());
            let mut c = cpu(&mut r, PLACE_RECORD, esp);
            c.gpr[3] = PR_LOCATION;
            c.gpr[6] = PR_EFFECT;
            c.gpr[7] = PR_OUT;
            loop {
                let stopped = l.run(&mut c, &mut mem, &[HARNESS_EXIT, CLUSTER_VISIBLE]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
                if stopped == HARNESS_EXIT {
                    break;
                }
                c.gpr[0] &= !0xff;
                c.eip = word(&mem, c.gpr[4]);
                c.gpr[4] += 4;
            }
            assert_eq!(c.gpr[4], esp + 4 + 4, "{at}: ret 4");
            let out: [u32; 13] = std::array::from_fn(|k| word(&mem, c.gpr[0] + 4 * k as u32));
            assert_eq!(out, to_words(&typed), "{at}: the place (node {node:#x}, object {object:#x})");
            let kind = if node == 0xffff || object == NONE {
                "own place"
            } else if node & 0x8000 != 0 {
                "flagged node"
            } else {
                "node"
            };
            *seen.entry(kind.into()).or_default() += 1;
        }
    }
    eprintln!("place record: all equal; {seen:#?}");
}

#[test]
fn the_event_start_matches_the_lifted_original() {
    if !with_image(event_start) {
        eprintln!("SKIPPED the_event_start_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn event_start(image: &FlatMemory, mut l: Lifted<'_>) {
    use sim_effects::particle::stepper::{EventSpan, begin_system, event_duration};
    l.lift(EVENT_START);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..256u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();

            // The tag table: tag 1's data has `+0x14` events at `+0x18`; bit 2 of
            // its first word picks the stream word.
            put(&mut mem, TAG_TABLE_PTR, EV_TAGS);
            put(&mut mem, EV_TAGS + 16 + 8, EV_TAG_DATA);
            let second = r.chance(2);
            put(&mut mem, EV_TAG_DATA, (r.u32() & !4) | if second { 0 } else { 4 });
            let events = 1 + r.below(3);
            put(&mut mem, EV_TAG_DATA + 0x14, events);
            put(&mut mem, EV_TAG_DATA + 0x18, EV_EVENTS);
            let mut spans = Vec::new();
            for e in 0..events {
                let lo = r.up_to(6);
                let hi = if r.chance(3) { lo } else { lo + r.up_to(6) };
                put(&mut mem, EV_EVENTS + e * 0x38 + 8, lo.to_bits());
                put(&mut mem, EV_EVENTS + e * 0x38 + 0xc, hi.to_bits());
                spans.push(EventSpan { lo, hi });
            }
            put(&mut mem, STREAM_PTR, EV_STREAMS);
            let streams = [r.u32(), r.u32()];
            put(&mut mem, EV_STREAMS, streams[0]);
            put(&mut mem, EV_STREAMS + 4, streams[1]);

            // The event asked for, and the one the effect had ended.
            let di: i32 = if r.chance(8) { events as i32 + r.below(3) as i32 } else if r.chance(8) { -1 } else { r.below(events) as i32 };
            let valid = di >= 0 && (di as u32) < events;
            let ended = r.below(events) as i32;

            // Up to four systems of one effect, linked by `+0x38`, each of an event `+0x14`.
            let mut table = ParticleTable::with_capacity(4, 4, 4);
            let mut handles = Vec::new();
            let count = 1 + r.below(4) as usize;
            for _ in 0..count {
                let mut sys = System::default();
                for o in (0..0x54).step_by(4) {
                    sys.set_word(o, r.u32());
                }
                let of = match r.below(3) {
                    0 => di,
                    1 => ended,
                    _ => r.below(5) as i32,
                };
                sys.set_word(0x14, of as u32);
                sys.set_word(0x38, NONE);
                handles.push(table.systems.alloc(sys).unwrap());
            }
            for w in handles.windows(2) {
                table.systems.get_mut(w[0]).unwrap().set_word(0x38, w[1].raw());
            }
            array(&mut mem, SYSTEMS, ARRAYS, 4, 0x54);
            table.scatter(&mut RamMut(&mut mem)).unwrap();

            // The effect pool: slot 0, salt 1; its tag is tag 1 (the low half).
            let header = ARRAYS + 0x4_0000;
            array(&mut mem, EFFECT_POOL, header, 2, 0x190);
            put(&mut mem, header + 0x38, 2);
            let datum = header + 0x100;
            for o in (0..0x190).step_by(4) {
                put(&mut mem, datum + o, r.u32());
            }
            put16(&mut mem, datum, 1);
            put(&mut mem, datum + 4, 0x0001_0001);
            put16(&mut mem, datum + 0x5e, ended as u16);
            put(&mut mem, datum + 0xfc, handles[0].raw());

            // The typed side, from the same bytes.
            let mut t_table = ParticleTable::import(&RamRef(&mem)).unwrap();
            let mut t_stream = streams[usize::from(second)];
            let mut t_effect = bytes(&mem, datum, 0x190);
            if valid {
                let span = spans[di as usize];
                t_effect[2] &= 0xfe;
                t_effect[0x5c..0x5e].copy_from_slice(&(di as i16).to_le_bytes());
                t_effect[0x60..0x64].copy_from_slice(&0.0f32.to_bits().to_le_bytes());
                let duration = event_duration(&Image_(&mem), span, &mut t_stream);
                t_effect[0x64..0x68].copy_from_slice(&duration.to_bits().to_le_bytes());
                for &h in &handles {
                    let s = t_table.systems.get_mut(h).unwrap();
                    let of = s.word(0x14) as i32;
                    if of == i32::from(di as i16) {
                        begin_system(s, duration);
                    } else if of == i32::from(ended as i16) {
                        s.set_flags(s.flags() & !1);
                    }
                }
            }

            // 0x1782a0(edx = the effect's handle, di = the event).
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            let mut c = cpu(&mut r, EVENT_START, esp);
            c.gpr[2] = 0x0001_0000;
            c.gpr[7] = (r.u32() & 0xffff_0000) | u32::from(di as i16 as u16);
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4, "{at}: ret");
            assert_eq!(bytes(&mem, datum, 0x190), t_effect, "{at}: the effect (event {di})");
            let guest = ParticleTable::import(&RamRef(&mem)).unwrap_or_else(|e| panic!("{at}: the guest's arrays: {e:?}"));
            assert_eq!(guest.systems.encode(), t_table.systems.encode(), "{at}: the systems");
            assert_eq!(word(&mem, EV_STREAMS + 4 * u32::from(second)), t_stream, "{at}: the stream");
            let kind = if !valid {
                "no event"
            } else if spans[di as usize].lo == spans[di as usize].hi {
                "fixed"
            } else {
                "drawn"
            };
            *seen.entry(kind.into()).or_default() += 1;
        }
    }
    eprintln!("event start: all equal; {seen:#?}");
}
