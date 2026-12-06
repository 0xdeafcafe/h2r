//! `sim_effects::particle::emitter::step` against the original emitter step
//! `0x00247470` with its birth `0x00247950`, lifted and run on the IR
//! interpreter from the same seeded state, to its return.
//!
//! The pools are seeded through `ParticleTable::scatter` into guest arrays,
//! so the original allocates, links and frees in the guest's own arrays;
//! after the run `ParticleTable::import` reads them back and the three
//! pools must be the typed side's, byte for byte, with the stream word, the
//! evaluator's cache block and the stack pointer. Lifted inside: the
//! property evaluator, the shape stage and its leaves, the placement leaves
//! and the child system create `0x173fd0`. Answered by the harness, because
//! each is a guest object or another phase: the entry lookup `0x1751d0`, the
//! particle tag's object (`0x137bd0`, whose vtable slots `+0x10`, `+0x14`,
//! `+0x18`, `+0x1c`, `+0x50` are fake addresses), the owner's free pair
//! `0x178af0`, the ground query `0x1697c0` and the birth event `0x246e60`;
//! each answer and each argument is recorded and must match.
//!
//! Each case seeds the system (flags, age, owner: none or an effect of the
//! pool), the entry (flag bytes, the word at `+0xc`), a block of six
//! properties, one of the ten shapes, the previous place or none, the
//! emitter's accumulator, matrix and positions, the clock, the view, the
//! location and the child entries.
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it particle_emitter_differential:: -- --nocapture
//! ```

#![cfg(feature = "differential")]

use std::collections::BTreeMap;

mod common;

use common::{IMAGE_SHA256, sha256, xbe_path};
use ir::IrInsn;
use ir::interp::{self, Cpu, FlatMemory};
use sim_effects::particle::emitter::{self, BirthEvent, Ctx, EffectWords, EventRef, Frame, Ground, Interface, Location, PlaceRecord, Props, Spawned, StepCall, Tail};
use sim_effects::particle::records::{Emitter, Image, NONE, Particle, System};
use sim_effects::particle::shape::Retail;
use sim_effects::particle::table::ParticleTable;
use sim_world::Handle;

const RAM: usize = 64 << 20;
const HARNESS_EXIT: u32 = 0xFFFF_FFFC;
const STACK_TOP: u32 = 0x03ff_0000;
const STEP_LIMIT: u64 = 3_000_000;
const ENTRY_POINT: u32 = 0x0024_7470;
const MXCSR: u32 = 0x1f80;

// The seeded records.
const SYSTEM_REC: u32 = 0x0300_0000;
const ENTRY: u32 = 0x0300_0100;
const PARAMS: u32 = 0x0300_0200;
const PROPS: u32 = 0x0300_0400;
const PREV: u32 = 0x0300_0500;
const LOCATION: u32 = 0x0300_0600;
const SEEDS: u32 = 0x0300_0700;
const CLOCK_BLOCK: u32 = 0x0300_0800;
const EFFECT_POOL: u32 = 0x0300_0900;
const EFFECT_ARRAY: u32 = 0x0300_1000;
const BASIS: u32 = 0x0300_0a00;
const TAG_TABLE: u32 = 0x0300_0b00;
const VTABLE: u32 = 0x0300_0c00;
const CHILDREN: u32 = 0x0300_2000;
const CHILD: u32 = 0x40;
const BLOBS: u32 = 0x0301_0000;
const BLOB: u32 = 0x60;
const ARRAYS: u32 = 0x0310_0000;

/// The image's globals the code reads.
const STREAM_PTR: u32 = 0x004e_7408;
const EFFECTS_PTR: u32 = 0x004e_a93c;
const CLOCK_PTR: u32 = 0x0051_0c54;
const TAGS_PTR: u32 = 0x004e_3b44;
const DEFAULT_BASIS: u32 = 0x0046_8760;
const PARTICLE_INTERFACE: u32 = 0x0047_9868;
const PARTICLES: u32 = 0x0051_ec84;
const EMITTERS: u32 = 0x0051_ec88;
const SYSTEMS: u32 = 0x0051_0c74;
const VIEW: u32 = 0x0048_5618;

// Calls the harness answers.
const LOOKUP_ENTRY: u32 = 0x0017_51d0;
const LOOKUP_OBJECT: u32 = 0x0013_7bd0;
const FREE_PAIR: u32 = 0x0017_8af0;
const GROUND: u32 = 0x0016_97c0;
const EVENT: u32 = 0x0024_6e60;
const VT_GROUP: u32 = 0x0320_0010;
const VT_EVENT: u32 = 0x0320_0014;
const VT_COUNT: u32 = 0x0320_0018;
const VT_ENTRY: u32 = 0x0320_001c;
const VT_SET: u32 = 0x0320_0050;

/// The particle group the tag table names.
const PARTICLE_GROUP: u32 = 0x7072_7433;
const PARENT_TAG: u32 = 0x0007;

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
    /// A normal finite float.
    fn float(&mut self) -> u32 {
        let v = match self.below(8) {
            0 => (self.below(3600) as f32) / 10.0,
            1 => -((self.below(2000) as f32 + 1.0) / 1000.0),
            _ => (self.below(2000) as f32 + 1.0) / 1000.0,
        };
        v.to_bits()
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

/// What the answered calls saw, in order.
#[derive(Clone, Debug, PartialEq, Default)]
struct Trace {
    interfaces: Vec<u32>,
    grounds: Vec<([u32; 3], [u32; 3])>,
    events: Vec<(u32, u32, Vec<u8>, u32)>,
}

/// What a case's world answers: the same on both sides.
struct World {
    children: Vec<u32>,
    event: Option<EventRef>,
    ground: Option<Ground>,
    /// Which particle tags have an object.
    objects: fn(u32) -> bool,
}

fn exists(tag: u32) -> bool {
    tag & 0x1_0000 != 0
}

struct TypedTail<'a> {
    world: &'a World,
    trace: Trace,
}

impl Tail for TypedTail<'_> {
    fn interface(&mut self, tag: u32) -> Option<Interface> {
        self.trace.interfaces.push(tag);
        (self.world.objects)(tag).then(|| Interface { children: self.world.children.clone(), event: self.world.event })
    }
    fn ground(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<Ground> {
        self.trace.grounds.push((start.map(f32::to_bits), delta.map(f32::to_bits)));
        self.world.ground
    }
    fn event(&mut self, e: BirthEvent) {
        let mut b = Vec::new();
        for part in [e.placement.position, e.placement.forward, e.placement.up] {
            for v in part {
                b.extend(v.to_bits().to_le_bytes());
            }
        }
        b.extend(e.placement.marker.to_le_bytes());
        self.trace.events.push((e.group, e.tag, b, e.definition));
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

/// One property record at `at`, its function blob the `n`th of the case.
fn property(mem: &mut FlatMemory, r: &mut Rng, at: u32, n: u32) {
    put16(mem, at, r.below(17) as u16);
    put16(mem, at + 2, r.below(17) as u16);
    put16(mem, at + 4, r.below(4) as u16);
    put16(mem, at + 6, if r.chance(3) { 0xffff } else { r.below(17) as u16 });
    let blob = BLOBS + BLOB * n;
    put(mem, at + 8, 1);
    put(mem, at + 0xc, blob);
    let kind = [0u8, 1, 4][r.below(3) as usize];
    let blended = r.chance(2);
    let ranged = r.chance(2);
    mem.bytes[blob as usize] = kind;
    mem.bytes[blob as usize + 1] = u8::from(blended) | if ranged { 0 } else { 0x10 };
    for o in (4..BLOB).step_by(4) {
        let v = r.float();
        put(mem, blob + o, v);
    }
}

/// The properties the step samples: the rate and the shape stage's five.
const PROPERTIES: [u32; 6] = [0x8, 0x18, 0x28, 0x38, 0x7c, 0x8c];

/// A guest datum array of `capacity` slots of `size` bytes at `header`,
/// its data and bitmap after it.
fn array(mem: &mut FlatMemory, global: u32, header: u32, capacity: u32, size: u32) {
    put(mem, global, header);
    put(mem, header + 0x20, capacity);
    put(mem, header + 0x24, size);
    put(mem, header + 0x44, header + 0x100);
    put(mem, header + 0x48, header + 0x100 + capacity * size);
}

fn handles<R: Image>(slab: &sim_effects::particle::table::Slab<R>) -> Vec<Handle> {
    slab.iter().map(|(h, _)| h).collect()
}

#[test]
fn the_emitter_step_matches_the_lifted_original() {
    if !with_image(cases) {
        eprintln!("SKIPPED the_emitter_step_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn cases(image: &FlatMemory, mut l: Lifted<'_>) {
    l.lift(ENTRY_POINT);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..512u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let mut mem = image.clone();

            // The pools: one system, one emitter and a few particles.
            let mut table = ParticleTable::with_capacity(32, 4, 4);
            let mut sys = System::default();
            for o in (0..0x54).step_by(4) {
                sys.set_word(o, r.u32());
            }
            let owner_effect = r.chance(3);
            let mut flags = r.u32() as u16 & 0x0e00;
            flags |= 0x8;
            sys.set_flags(flags);
            sys.set_age(f32::from_bits(r.float()));
            sys.set_owner(if owner_effect { r.below(3) | 1 << 16 } else { NONE });
            sys.set_colour(r.u32());
            for link in [0x30, 0x34, 0x38, 0x3c, 0x40, 0x44, 0x4c] {
                sys.set_word(link, NONE);
            }
            sys.set_word(0x10, PARENT_TAG);
            let system = table.systems.alloc(sys.clone()).unwrap();
            let mut em = Emitter::default();
            em.set_first(NONE);
            em.set_next(NONE);
            em.set_accumulator(if r.chance(2) { 0.0 } else { f32::from_bits(r.float()) % 1.0 });
            em.set_matrix(&std::array::from_fn(|_| f32::from_bits(r.float())));
            em.set_position(std::array::from_fn(|_| f32::from_bits(r.float())));
            em.set_previous(std::array::from_fn(|_| f32::from_bits(r.float())));
            let emitter = table.emitters.alloc(em).unwrap();
            // Particles already in the list.
            for _ in 0..r.below(3) {
                let mut p = Particle::default();
                p.flags = 4;
                p.age = f32::from_bits(r.float()) % 1.0;
                p.rate = 1.0;
                p.next = table.emitters.get(emitter).unwrap().first();
                let h = table.particles.alloc(p).unwrap();
                table.emitters.get_mut(emitter).unwrap().set_first(h.raw());
            }

            // The guest's arrays and the tables around them.
            array(&mut mem, PARTICLES, ARRAYS, 32, 0x40);
            array(&mut mem, EMITTERS, ARRAYS + 0x4000, 4, 0x4c);
            array(&mut mem, SYSTEMS, ARRAYS + 0x8000, 4, 0x54);
            table.scatter(&mut RamMut(&mut mem)).unwrap();
            put(&mut mem, STREAM_PTR, SEEDS);
            let stream = r.u32();
            put(&mut mem, SEEDS + 4, stream);
            put(&mut mem, CLOCK_PTR, CLOCK_BLOCK);
            let clock = (r.below(10_000) as i32, (1.0f32 / 30.0).to_bits());
            put(&mut mem, CLOCK_BLOCK + 8, clock.0 as u32);
            put(&mut mem, CLOCK_BLOCK + 4, clock.1);
            let view: [u32; 9] = std::array::from_fn(|_| r.float());
            for (i, v) in view.iter().enumerate() {
                put(&mut mem, VIEW + 4 * i as u32, *v);
            }
            // The effect pool: three datums.
            put(&mut mem, EFFECTS_PTR, EFFECT_POOL);
            put(&mut mem, EFFECT_POOL + 0x44, EFFECT_ARRAY);
            for o in (0..3 * 0x190).step_by(4) {
                let v = r.float();
                put(&mut mem, EFFECT_ARRAY + o, v);
            }
            for slot in 0..3u32 {
                // Bit 3 of byte +2: the effect makes no particles.
                mem.bytes[(EFFECT_ARRAY + slot * 0x190 + 2) as usize] = if r.chance(6) { 8 } else { 0 };
            }
            put(&mut mem, DEFAULT_BASIS, BASIS);
            for i in 0..2 {
                let v = r.float();
                put(&mut mem, BASIS + 4 * i, v);
            }

            // The entry, the block, the previous place, the location.
            put(&mut mem, ENTRY + 4, PARENT_TAG | 0x1_0000 | r.below(4) << 24);
            put16(&mut mem, ENTRY + 0xc, if r.chance(4) { 1 } else { 0 });
            mem.bytes[(ENTRY + 0x16) as usize] = r.u32() as u8 & !0x08;
            mem.bytes[(ENTRY + 0x17) as usize] = r.u32() as u8;
            for (i, off) in PROPERTIES.into_iter().enumerate() {
                property(&mut mem, &mut r, PARAMS + off, i as u32);
            }
            // A short rate: a birth or two a tick.
            let kind = r.below(10);
            put(&mut mem, PARAMS + 0x78, kind);
            for i in 0..3 {
                let v = r.float();
                put(&mut mem, PARAMS + 0x9c + 4 * i, v);
            }
            let (a0, a1) = match r.below(3) {
                0 => (0.0f32, 0.0f32),
                1 => (f32::from_bits(r.float()) / 100.0, 0.0),
                _ => (f32::from_bits(r.float()) / 50.0, f32::from_bits(r.float()) / 50.0),
            };
            put(&mut mem, PARAMS + 0xa8, a0.to_bits());
            put(&mut mem, PARAMS + 0xac, a1.to_bits());
            let have_prev = !r.chance(4);
            let prev = PlaceRecord {
                scale: f32::from_bits(r.float()),
                matrix: std::array::from_fn(|_| f32::from_bits(r.float())),
                position: std::array::from_fn(|_| f32::from_bits(r.float())),
            };
            put(&mut mem, PREV, prev.scale.to_bits());
            for (i, v) in prev.matrix.iter().enumerate() {
                put(&mut mem, PREV + 4 + 4 * i as u32, v.to_bits());
            }
            for (i, v) in prev.position.iter().enumerate() {
                put(&mut mem, PREV + 0x28 + 4 * i as u32, v.to_bits());
            }
            let location = Location { emission: f32::from_bits(r.float()), byte3: r.u32() as u8 };
            put(&mut mem, LOCATION + 0x1c, location.emission.to_bits());
            mem.bytes[(LOCATION + 3) as usize] = location.byte3;
            // The evaluator's block: values, mask, place, location, particle.
            let mut props = Props::default();
            for i in 0..17 {
                let v = r.float();
                props.values[i] = v;
                put(&mut mem, PROPS + 4 * i as u32, v);
            }
            props.mask = if r.chance(2) { 0 } else { r.u32() & 0x1_ffff };
            put(&mut mem, PROPS + 0x44, props.mask);
            put(&mut mem, PROPS + 0x48, SYSTEM_REC);
            put(&mut mem, PROPS + 0x4c, LOCATION);
            put(&mut mem, PROPS + 0x50, 0);

            // The child entries and the tag table.
            let child_count = r.below(3);
            let children: Vec<u32> = (0..child_count).map(|i| CHILDREN + CHILD * i).collect();
            for &c in &children {
                put(&mut mem, c + 4, if r.chance(5) { NONE } else { r.below(4) | r.below(2) << 16 });
                mem.bytes[(c + 0x16) as usize] = r.u32() as u8;
                put(&mut mem, c + 0x30, if r.chance(5) { 0 } else { 1 + r.below(3) });
            }
            put(&mut mem, TAGS_PTR, TAG_TABLE);
            put(&mut mem, TAG_TABLE + 16 * PARENT_TAG, PARTICLE_GROUP);
            put(&mut mem, PARTICLE_INTERFACE, VTABLE);
            for (slot, addr) in [(0x10, VT_GROUP), (0x14, VT_EVENT), (0x18, VT_COUNT), (0x1c, VT_ENTRY), (0x50, VT_SET)] {
                put(&mut mem, VTABLE + slot, addr);
            }
            let event = r.chance(2).then(|| EventRef { group: [0x6566_6665, 0x666f_6f74, 0x736e_6421, 0x1234_5678][r.below(4) as usize], tag: r.below(100) });
            let ground = r.chance(2).then(|| Ground { point: std::array::from_fn(|_| f32::from_bits(r.float())), normal: std::array::from_fn(|_| f32::from_bits(r.float())) });
            let world = World { children: children.clone(), event, ground, objects: exists };
            let dt = [1.0f32 / 30.0, 0.0, 0.1][r.below(3) as usize];
            let colour = r.u32();

            // The typed side, from the same bytes.
            let typed_mem = mem.clone();
            let mut t_table = ParticleTable::import(&RamRef(&typed_mem)).unwrap();
            let mut t_props = props.clone();
            let mut t_stream = stream;
            let mut tail = TypedTail { world: &world, trace: Trace::default() };
            let mut spawned: Vec<Spawned> = Vec::new();
            let mut unborn = 0u64;
            let mut owners = sim_effects::particle::owner::Owners::default();
            if owner_effect {
                owners.open(sys.owner());
            }
            let effect = owner_effect.then(|| {
                let slot = (sys.owner() & 0xffff) * 0x190;
                let w = |o: u32| word(&typed_mem, EFFECT_ARRAY + slot + o);
                EffectWords {
                    disabled: typed_mem.bytes[(EFFECT_ARRAY + slot + 2) as usize] >> 3 & 1 != 0,
                    velocity: [f32::from_bits(w(0x30)), f32::from_bits(w(0x34)), f32::from_bits(w(0x38))],
                    inputs: [w(0x6c), w(0x70)],
                    basis: [w(0x74), w(0x78)],
                }
            });
            let frame = Frame { clock, view, location, effect };
            let call = StepCall { emitter, system, entry: ENTRY, params: PARAMS, prev: have_prev.then_some(prev), colour, dt };
            let img = Image_(&typed_mem);
            let typed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut c = Ctx {
                    r: &img,
                    tail: &mut tail,
                    table: &mut t_table,
                    stream: &mut t_stream,
                    props: &mut t_props,
                    frame: &frame,
                    spawned: &mut spawned,
                    unborn: &mut unborn,
                    owners: &mut owners,
                };
                emitter::step(&mut c, &call);
            }));
            if let Err(e) = typed {
                let m = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                assert!(m.contains("typed curve declined") || m.contains("function blob"), "{at}: the typed step panicked: {m}");
                *seen.entry("declined".into()).or_default() += 1;
                continue;
            }

            // The original.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            let args = [dt.to_bits(), SYSTEM_REC, PARAMS, PROPS, if have_prev { PREV } else { 0 }, colour];
            for (i, v) in args.into_iter().enumerate() {
                put(&mut mem, esp + 4 + 4 * i as u32, v);
            }
            // The system's record lives at the guest's slot: the entry's
            // reads and the evaluator's go through the array.
            let sys_addr = {
                let header = word(&mem, SYSTEMS);
                word(&mem, header + 0x44) + (system.raw() & 0xffff) * 0x54
            };
            put(&mut mem, esp + 8, sys_addr);
            put(&mut mem, PROPS + 0x48, sys_addr);
            let emitter_addr = {
                let header = word(&mem, EMITTERS);
                word(&mem, header + 0x44) + (emitter.raw() & 0xffff) * 0x4c
            };
            let mut c = Cpu {
                gpr: [r.u32(), emitter_addr, r.u32(), r.u32(), esp, r.u32(), r.u32(), r.u32()],
                fs_base: RAM as u32,
                eip: ENTRY_POINT,
                ..Cpu::default()
            };
            c.mxcsr = MXCSR;
            c.x87.control = 0x027f;
            let mut trace = Trace::default();
            let exits = [HARNESS_EXIT, LOOKUP_ENTRY, LOOKUP_OBJECT, FREE_PAIR, GROUND, EVENT, VT_GROUP, VT_EVENT, VT_COUNT, VT_ENTRY, VT_SET];
            loop {
                let pc = l.run(&mut c, &mut mem, &exits).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
                let esp = c.gpr[4];
                let ret = word(&mem, esp);
                match pc {
                    HARNESS_EXIT => break,
                    LOOKUP_ENTRY => {
                        c.gpr[0] = ENTRY;
                        c.eip = ret;
                        c.gpr[4] = esp + 4;
                    }
                    LOOKUP_OBJECT => {
                        // `edx` the tag.
                        trace.interfaces.push(c.gpr[2]);
                        c.gpr[0] = if exists(c.gpr[2]) { PARTICLE_INTERFACE } else { 0 };
                        c.eip = ret;
                        c.gpr[4] = esp + 4;
                    }
                    FREE_PAIR => {
                        c.gpr[0] = 1;
                        c.eip = ret;
                        c.gpr[4] = esp + 4;
                    }
                    VT_GROUP => {
                        c.gpr[0] = world.event.map_or(0, |e| e.group);
                        c.eip = ret;
                        c.gpr[4] = esp + 4;
                    }
                    VT_EVENT => {
                        c.gpr[0] = world.event.map_or(NONE, |e| e.tag);
                        c.eip = ret;
                        c.gpr[4] = esp + 4;
                    }
                    VT_COUNT => {
                        c.gpr[0] = children.len() as u32;
                        c.eip = ret;
                        c.gpr[4] = esp + 4;
                    }
                    VT_ENTRY => {
                        // `ret 4`: the index on the stack.
                        let i = word(&mem, esp + 4) as usize;
                        c.gpr[0] = children[i];
                        c.eip = ret;
                        c.gpr[4] = esp + 4 + 4;
                    }
                    VT_SET => {
                        c.eip = ret;
                        c.gpr[4] = esp + 4 + 4;
                    }
                    GROUND => {
                        // flags, &start, &delta, -1, -1, &out; `ret 0x18`.
                        let (start, delta, out) = (word(&mem, esp + 8), word(&mem, esp + 12), word(&mem, esp + 24));
                        trace.grounds.push((
                            [word(&mem, start), word(&mem, start + 4), word(&mem, start + 8)],
                            [word(&mem, delta), word(&mem, delta + 4), word(&mem, delta + 8)],
                        ));
                        c.gpr[0] = u32::from(world.ground.is_some());
                        if let Some(g) = world.ground {
                            for i in 0..3 {
                                put(&mut mem, out + 8 + 4 * i, g.point[i as usize].to_bits());
                                put(&mut mem, out + 0x28 + 4 * i, g.normal[i as usize].to_bits());
                            }
                        }
                        c.eip = ret;
                        c.gpr[4] = esp + 4 + 0x18;
                    }
                    EVENT => {
                        // `eax` the event tag, `ecx` the placement, `edx` the group; the
                        // particle and the particle tag on the stack, `ret 8`.
                        if c.gpr[0] != NONE {
                            trace.events.push((c.gpr[2], c.gpr[0], bytes(&mem, c.gpr[1], 0x26), word(&mem, esp + 8)));
                        }
                        c.eip = ret;
                        c.gpr[4] = esp + 4 + 8;
                    }
                    _ => unreachable!(),
                }
            }
            assert_eq!(c.gpr[4], esp + 4 + 0x18, "{at}: ret 0x18");
            let lifted = ParticleTable::import(&RamRef(&mem)).unwrap_or_else(|e| panic!("{at}: the guest's arrays: {e:?}"));
            assert_eq!(lifted.particles.encode(), t_table.particles.encode(), "{at}: shape {kind}: the particles");
            assert_eq!(lifted.emitters.encode(), t_table.emitters.encode(), "{at}: shape {kind}: the emitters");
            assert_eq!(lifted.systems.encode(), t_table.systems.encode(), "{at}: shape {kind}: the systems");
            assert_eq!(word(&mem, SEEDS + 4), t_stream, "{at}: the stream");
            assert_eq!(word(&mem, PROPS + 0x44), t_props.mask, "{at}: the cache mask");
            for i in 0..17 {
                if t_props.mask >> i & 1 != 0 {
                    assert_eq!(word(&mem, PROPS + 4 * i), t_props.values[i as usize], "{at}: cached input {i}");
                }
            }
            // Particle handles in the events are addresses in the guest.
            let typed_trace = tail.trace.clone();
            assert_eq!(trace.interfaces, typed_trace.interfaces, "{at}: the tag lookups");
            assert_eq!(trace.grounds, typed_trace.grounds, "{at}: the ground queries");
            assert_eq!(trace.events, typed_trace.events, "{at}: the birth events");
            assert_eq!(
                handles(&lifted.systems).len(),
                handles(&t_table.systems).len(),
                "{at}: the systems made ({} spawned)",
                spawned.len()
            );
            *seen.entry(format!("shape {kind}")).or_default() += 1;
            if !spawned.is_empty() {
                *seen.entry("children".into()).or_default() += 1;
            }
            if !typed_trace.events.is_empty() {
                *seen.entry("events".into()).or_default() += 1;
            }
            if !typed_trace.grounds.is_empty() {
                *seen.entry("ground".into()).or_default() += 1;
            }
        }
    }
    eprintln!("emitter: all equal; {seen:#?}");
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
        RamRef(self.0).read_bytes(addr, buf)
    }
}

impl guest_layout::MemMut for RamMut<'_> {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::Fault> {
        let r = span(self.0, addr, data.len()).ok_or(guest_layout::Fault { addr, len: data.len() as _, write: true })?;
        self.0.bytes[r].copy_from_slice(data);
        Ok(())
    }
}
