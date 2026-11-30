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
