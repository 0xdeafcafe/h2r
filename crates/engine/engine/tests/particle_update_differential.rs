//! `sim_effects::particle::update` against the original
//! `PARTICLE_SYSTEM_UPDATE` `0x00247140`, lifted and run on the IR
//! interpreter from the same seeded state, to its `ret 0x18`.
//!
//! The original's guest calls are answered by the harness, and the typed
//! side's [`Env`](sim_effects::particle::update::Env) records the same
//! things: the tag singleton lookup `0x137bd0` (returns one object), the
//! rest query (`[[object] + 0x34]`, answers from a seeded sequence both
//! sides consume in order), the death callback `0x248340` (the particle's
//! bytes at the call), the datum delete `0x16ba40` (the slot) and the
//! movement stage `0x2ba3a0` (its first particle and arguments). At the
//! return the bounds, each surviving particle, the emitter's head and the
//! system's flags must be the typed side's bit for bit, and the freed
//! slots, the deaths, the rest queries and the movement call the same.
//!
//! Each case seeds one to eight particles with flags, ages, rates,
//! positions, velocities, spins and angles drawn from edge values (zero,
//! signed zero, infinities, NaNs of random payload, one) as well as
//! ordinary ones, a list through a random subset in a random order with
//! random salts, a system whose flags include the active, loop and wrap
//! bits, definition bytes `+0x16` and `+0x17`, a location emission and a
//! step of `1/30`, `0.5`, zero or an edge. The game's MXCSR `0x1f80` is the
//! one the typed side models.
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it particle_update_differential:: -- --nocapture
//! ```

#![cfg(feature = "differential")]

use std::collections::BTreeMap;

mod common;

use common::{IMAGE_SHA256, sha256, xbe_path};
use ir::IrInsn;
use ir::interp::{self, Cpu, FlatMemory};
use sim_effects::particle::records::{Emitter, Image, Particle, System};
use sim_effects::particle::table::ParticleTable;
use sim_effects::particle::update::{self, Call};
use sim_world::Handle;

const RAM: usize = 64 << 20;
const HARNESS_EXIT: u32 = 0xFFFF_FFFC;
const STACK_TOP: u32 = 0x03ff_0000;
const STEP_LIMIT: u64 = 1_000_000;
const ENTRY: u32 = 0x0024_7140;
const TAGS: u32 = 0x004e_3b44;
const POOL: u32 = 0x0051_ec84;
const MXCSR: u32 = 0x1f80;

const DEF: u32 = 0x0300_0000;
const TAG_DEF: u32 = 0x0300_0100;
const EMITTER: u32 = 0x0300_0200;
const SYSTEM: u32 = 0x0300_0300;
const LOCATION: u32 = 0x0300_0400;
const BOUNDS: u32 = 0x0300_0500;
const TAG_TABLE: u32 = 0x0300_0600;
const TAG_DATA: u32 = 0x0300_0700;
const TAG_OBJECT: u32 = 0x0300_0800;
const VTABLE: u32 = 0x0300_0900;
const HEADER: u32 = 0x0300_1000;
const PARTICLES: u32 = 0x0301_0000;
/// The rest query's address in the vtable; no lifted code lives there.
const REST: u32 = 0x0310_0000;

/// The calls the harness answers.
const LOOKUP: u32 = 0x0013_7bd0;
const DEATH: u32 = 0x0024_8340;
const FREE: u32 = 0x0016_ba40;
const MOVEMENT: u32 = 0x002b_a3a0;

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
    /// A float in -1..2 mostly, and now and then an edge.
    fn float(&mut self) -> u32 {
        match self.below(24) {
            0 => 0,
            1 => 0x8000_0000,
            2 => 0x7f80_0000,
            3 => 0x7fc0_0000 | (self.u32() & 0x803f_ffff),
            4 => self.u32() & 0x807f_ffff,
            5 => 0x3f80_0000,
            6 => 0xff80_0000,
            _ => ((self.below(3000) as f32 - 1000.0) / 1000.0).to_bits(),
        }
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

    /// From `cpu.eip` to the first of `exits`.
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

/// What one run did that the harness can see.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Trace {
    /// Each death's particle bytes (after the salt).
    deaths: Vec<Vec<u8>>,
    /// The freed slots, in order.
    freed: Vec<u16>,
    rest_asked: u32,
    /// Movement: first word, location, step bits.
    moved: Vec<(u32, u32, u32)>,
}

/// The typed side's callouts.
struct Typed<'a> {
    answers: &'a [bool],
    trace: Trace,
}

impl update::Env for Typed<'_> {
    fn rest_query(&mut self, _: &Particle) -> bool {
        let n = self.trace.rest_asked as usize;
        self.trace.rest_asked += 1;
        self.answers.get(n).copied().unwrap_or(false)
    }
    fn death(&mut self, p: &Particle, _: Handle, _: Handle) {
        self.trace.deaths.push(p.to_retail()[2..].to_vec());
    }
    fn movement(&mut self, first: u32, _: Handle, location: u32, dt: f32) {
        self.trace.moved.push((first, location, dt.to_bits()));
    }
}

/// A case: the guest's memory, the particle count, the step and the rest
/// answers.
struct Case {
    mem: FlatMemory,
    count: u32,
    answers: Vec<bool>,
    no_tag: bool,
}

fn case(image: &FlatMemory, r: &mut Rng) -> Case {
    let mut a = image.clone();
    let count = 1 + r.below(8);
    // The tag the definition names: slot 0 with data, or none.
    let no_tag = r.chance(4);
    put(&mut a, TAGS, TAG_TABLE);
    put(&mut a, TAG_TABLE + 8, TAG_DATA);
    put(&mut a, DEF + 4, if no_tag { u32::MAX } else { r.u32() & 0xffff_0000 });
    put(&mut a, TAG_DEF + 4, r.u32());
    a.bytes[TAG_DEF as usize + 0x16] = r.u32() as u8;
    a.bytes[TAG_DEF as usize + 0x17] = r.u32() as u8;
    put(&mut a, TAG_OBJECT, VTABLE);
    put(&mut a, VTABLE + 0x34, REST);
    // The system: active most of the time, loop and wrap bits at random.
    for o in (0..0x54).step_by(4) {
        put(&mut a, SYSTEM + o, r.u32());
    }
    let mut flags = r.u32() as u16;
    if !r.chance(8) {
        flags |= 8;
    }
    put16(&mut a, SYSTEM + 0xc, flags);
    put(&mut a, LOCATION + 0x1c, r.float());
    for o in (0..0x18).step_by(4) {
        let v = r.float();
        put(&mut a, BOUNDS + o, v);
    }
    // The particle array's header, and each record.
    put(&mut a, POOL, HEADER);
    put(&mut a, HEADER + 0x44, PARTICLES);
    let flag_sets = [0u16, 1, 8, 0x10, 0x11, 0x18, 9, 0x19];
    for slot in 0..count {
        let at = PARTICLES + 0x40 * slot;
        for o in (0..0x40).step_by(4) {
            let v = r.float();
            put(&mut a, at + o, v);
        }
        put16(&mut a, at, r.u32() as u16 | 1);
        let flags = flag_sets[r.below(8) as usize] | (r.u32() as u16 & 0xe000);
        put16(&mut a, at + 2, flags);
    }
    // The list: a random subset in a random order, random salts.
    let mut order: Vec<u32> = (0..count).collect();
    for i in 0..order.len() {
        let j = i + r.below((order.len() - i) as u32) as usize;
        order.swap(i, j);
    }
    order.truncate(1 + r.below(count) as usize);
    for w in order.windows(2) {
        put(&mut a, PARTICLES + 0x40 * w[0] + 4, w[1] | (r.below(4) << 16));
    }
    put(&mut a, PARTICLES + 0x40 * order[order.len() - 1] + 4, u32::MAX);
    put(&mut a, EMITTER + 4, order[0] | (r.below(4) << 16));
    let answers = (0..16).map(|_| r.chance(2)).collect();
    Case { mem: a, count, answers, no_tag }
}

fn dt(r: &mut Rng) -> u32 {
    match r.below(6) {
        0 => (1.0f32 / 30.0).to_bits(),
        1 => 0.5f32.to_bits(),
        2 => 0,
        3 => r.float(),
        _ => (1.0f32 / 30.0).to_bits(),
    }
}

/// Run the original to its return, answering its calls.
fn lifted(l: &mut Lifted<'_>, c: &mut Cpu, a: &mut FlatMemory, answers: &[bool]) -> Result<Trace, String> {
    let mut t = Trace::default();
    let exits = [HARNESS_EXIT, LOOKUP, DEATH, FREE, MOVEMENT, REST];
    loop {
        let pc = l.run(c, a, &exits)?;
        let esp = c.gpr[4];
        let ret = word(a, esp);
        match pc {
            HARNESS_EXIT => return Ok(t),
            LOOKUP => {
                c.gpr[0] = TAG_OBJECT;
                c.eip = ret;
                c.gpr[4] = esp + 4;
            }
            DEATH => {
                // `ebx` the particle, one stack argument (`ret 4`).
                t.deaths.push(bytes(a, c.gpr[3], 0x40)[2..].to_vec());
                c.eip = ret;
                c.gpr[4] = esp + 4 + 4;
            }
            FREE => {
                t.freed.push(c.gpr[0] as u16);
                c.eip = ret;
                c.gpr[4] = esp + 4;
            }
            MOVEMENT => {
                // `eax` the first particle; the system, the location, the
                // step on the stack (`ret 0xc`).
                t.moved.push((c.gpr[0], word(a, esp + 8), word(a, esp + 12)));
                c.eip = ret;
                c.gpr[4] = esp + 4 + 0xc;
            }
            REST => {
                let n = t.rest_asked as usize;
                t.rest_asked += 1;
                c.gpr[0] = u32::from(answers.get(n).copied().unwrap_or(false));
                c.eip = ret;
                c.gpr[4] = esp + 4;
            }
            _ => return Err(format!("{pc:#x}")),
        }
    }
}

/// The typed table the guest's state stands for: one live slot to a
/// particle, in slot order, so the pool's slots are the guest's.
fn table(a: &FlatMemory, count: u32) -> (ParticleTable, Handle, Handle) {
    let mut t = ParticleTable::with_capacity(64, 8, 8);
    let system = t.systems.alloc(System::from_retail(&bytes(a, SYSTEM, 0x54))).unwrap();
    let emitter = t.emitters.alloc(Emitter::from_retail(&bytes(a, EMITTER, 0x4c))).unwrap();
    for slot in 0..count {
        let h = t.particles.alloc(Particle::from_retail(&bytes(a, PARTICLES + 0x40 * slot, 0x40))).unwrap();
        assert_eq!(usize::from(h.index()), slot as usize);
    }
    (t, system, emitter)
}

#[test]
fn update_matches_the_lifted_original() {
    if !with_image(cases) {
        eprintln!("SKIPPED update_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn cases(image: &FlatMemory, mut l: Lifted<'_>) {
    l.lift(ENTRY);
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..1024u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let Case { mut mem, count, answers, no_tag } = case(image, &mut r);
            let step = dt(&mut r);
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            for (i, v) in [EMITTER, SYSTEM, LOCATION, TAG_DEF, step, BOUNDS].into_iter().enumerate() {
                put(&mut mem, esp + 4 + 4 * i as u32, v);
            }
            let at = format!("seed {seed} case {n}");

            // The typed side, from the same bytes.
            let (mut t, system, emitter) = table(&mem, count);
            let wrap_flags = word(&mem, TAG_DEF + 0x14);
            let mut bounds: [f32; 6] = std::array::from_fn(|i| f32::from_bits(word(&mem, BOUNDS + 4 * i as u32)));
            let call = Call {
                emitter,
                system,
                tag_data: if no_tag { 0 } else { TAG_DATA },
                expire_emitter: wrap_flags >> 16 & 1 != 0,
                wrap_on_emission: wrap_flags >> 24 & 1 != 0,
                emission: f32::from_bits(word(&mem, LOCATION + 0x1c)),
                location: LOCATION,
                dt: f32::from_bits(step),
            };
            let mut env = Typed { answers: &answers, trace: Trace::default() };
            let did = update::update(&mut t, &mut env, &call, &mut bounds);

            // The original.
            let mut c = Cpu {
                gpr: [DEF, r.u32(), r.u32(), r.u32(), esp, r.u32(), r.u32(), r.u32()],
                fs_base: RAM as u32,
                eip: ENTRY,
                ..Cpu::default()
            };
            c.mxcsr = MXCSR;
            c.x87.control = 0x027f;
            let trace = lifted(&mut l, &mut c, &mut mem, &answers).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 0x18, "{at}: ret 0x18");

            // The typed side frees slots itself: only the callouts it makes.
            let mut want = trace.clone();
            want.freed.clear();
            assert_eq!(want, env.trace, "{at}: the callouts");
            for (i, b) in bounds.iter().enumerate() {
                assert_eq!(word(&mem, BOUNDS + 4 * i as u32), b.to_bits(), "{at}: bounds word {i}");
            }
            let e = t.emitters.get(emitter).unwrap();
            assert_eq!(word(&mem, EMITTER + 4), e.first(), "{at}: the emitter's head");
            assert_eq!(bytes(&mem, SYSTEM + 2, 0x52), t.systems.get(system).unwrap().to_retail()[2..].to_vec(), "{at}: the system");
            let mut freed: Vec<u16> = trace.freed.clone();
            freed.sort_unstable();
            let mut gone: Vec<u16> = (0..count as u16).filter(|&s| t.particles.at_chain(u32::from(s)).is_none()).collect();
            gone.sort_unstable();
            assert_eq!(freed, gone, "{at}: the freed slots");
            assert_eq!(freed.len() as u32, did.died, "{at}: the count");
            for slot in 0..count {
                if let Some(p) = t.particles.at_chain(slot).and_then(|h| t.particles.get(h)) {
                    assert_eq!(bytes(&mem, PARTICLES + 0x40 * slot + 2, 0x3e), p.to_retail()[2..].to_vec(), "{at}: particle {slot}");
                }
            }
            *seen.entry(if did.skipped { "inactive system" } else { "ran" }).or_default() += 1;
            if did.died > 0 {
                *seen.entry("deaths").or_default() += 1;
            }
            if trace.rest_asked > 0 {
                *seen.entry("rest queries").or_default() += 1;
            }
            if !trace.moved.is_empty() {
                *seen.entry("movement stage").or_default() += 1;
            }
        }
    }
    eprintln!("update: all equal; {seen:#?}");
    for k in ["inactive system", "ran", "deaths", "rest queries", "movement stage"] {
        assert!(seen.contains_key(k), "{k} never seen: widen the states");
    }
}
