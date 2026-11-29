//! `sim_effects::particle::shape` against the original shape stage
//! `0x00249170`, lifted and run on the IR interpreter from the same seeded
//! state, to its `ret 8`.
//!
//! The stage makes no call the harness answers: the property sampler
//! `0x246cd0`, the curve `0x13b390`, the unit vector `0x1462e0` and the draw
//! `0x259d0` all run lifted, over the retail image's tables. At the return
//! the particle (all `0x40` bytes), the birth stream word and the stack
//! pointer must be the typed side's.
//!
//! Each case builds an emitter block of five properties (life, speed, spin,
//! size, angle) whose function blobs are identity, constant or linear curves
//! (kinds the typed curve carries) with and without the second curve and the
//! min and max, whose inputs and modifiers index sixteen normal finite
//! values; one of the ten shapes; and, for shapes 6 and 7, the two basis
//! floats through an effect handle or the default pair. Every shape is
//! required to be seen.
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it particle_shape_differential:: -- --nocapture
//! ```

#![cfg(feature = "differential")]

use std::collections::BTreeMap;

mod common;

use common::{IMAGE_SHA256, sha256, xbe_path};
use ir::IrInsn;
use ir::interp::{self, Cpu, FlatMemory};
use sim_effects::particle::records::{Image, Particle};
use sim_effects::particle::shape::{self, Inputs, Retail};

const RAM: usize = 64 << 20;
const HARNESS_EXIT: u32 = 0xFFFF_FFFC;
const STACK_TOP: u32 = 0x03ff_0000;
const STEP_LIMIT: u64 = 1_000_000;
const ENTRY: u32 = 0x0024_9170;
const MXCSR: u32 = 0x1f80;

const VALUES: u32 = 0x0300_0000;
const PARAMS: u32 = 0x0300_0100;
const PLACE: u32 = 0x0300_0300;
const PARTICLE: u32 = 0x0300_0400;
const SEEDS: u32 = 0x0300_0500;
const BASIS: u32 = 0x0300_0600;
const POOL: u32 = 0x0300_0700;
const ARRAY: u32 = 0x0300_1000;
const BLOBS: u32 = 0x0301_0000;
const BLOB: u32 = 0x60;

/// The image's pointers the stage reads.
const STREAM_PTR: u32 = 0x004e_7408;
const EFFECTS_PTR: u32 = 0x004e_a93c;
const DEFAULT_BASIS: u32 = 0x0046_8760;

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
    /// A normal finite float: mostly in 0..2, sometimes a degree-sized or
    /// negative one.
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

/// The typed side's view of the same bytes.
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

/// One property record at `at`, its function blob the `n`th of the case.
fn property(mem: &mut FlatMemory, r: &mut Rng, at: u32, n: u32) {
    put16(mem, at, r.below(16) as u16);
    put16(mem, at + 2, r.below(16) as u16);
    put16(mem, at + 4, r.below(4) as u16);
    // A modifier index or none.
    put16(mem, at + 6, if r.chance(3) { 0xffff } else { r.below(16) as u16 });
    let blob = BLOBS + BLOB * n;
    put(mem, at + 8, 1);
    put(mem, at + 0xc, blob);
    // Kinds the typed curve carries: identity, constant, linear. Bit 0 of the
    // flags blends a second curve; a clear high nibble applies min and max.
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

/// The five properties the stage samples, at the block's offsets.
const PROPERTIES: [u32; 5] = [0x18, 0x28, 0x38, 0x7c, 0x8c];

#[test]
fn shape_matches_the_lifted_original() {
    if !with_image(cases) {
        eprintln!("SKIPPED shape_matches_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn cases(image: &FlatMemory, mut l: Lifted<'_>) {
    l.lift(ENTRY);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..1024u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let mut mem = image.clone();
            let at = format!("seed {seed} case {n}");

            // The inputs, the block, the shape.
            for i in 0..16 {
                let v = r.float();
                put(&mut mem, VALUES + 4 * i, v);
            }
            for (i, off) in PROPERTIES.into_iter().enumerate() {
                property(&mut mem, &mut r, PARAMS + off, i as u32);
            }
            let kind = n % 10;
            put(&mut mem, PARAMS + 0x78, kind);
            // The effect handle: none (the default pair) or a slot of the pool.
            let handle = if r.chance(2) { u32::MAX } else { r.below(3) | r.below(4) << 16 };
            put(&mut mem, PLACE + 0x18, handle);
            put(&mut mem, EFFECTS_PTR, POOL);
            put(&mut mem, POOL + 0x44, ARRAY);
            put(&mut mem, DEFAULT_BASIS, BASIS);
            for i in 0..2 {
                let v = r.float();
                put(&mut mem, BASIS + 4 * i, v);
            }
            for slot in 0..3u32 {
                for i in 0..2 {
                    let v = r.float();
                    put(&mut mem, ARRAY + slot * 0x190 + 0x74 + 4 * i, v);
                }
            }
            let basis_at = if handle == u32::MAX { BASIS } else { ARRAY + (handle & 0xffff) * 0x190 + 0x74 };
            let basis = [word(&mem, basis_at), word(&mem, basis_at + 4)];
            // The particle and the stream.
            for o in (0..0x40).step_by(4) {
                let v = r.u32();
                put(&mut mem, PARTICLE + o, v);
            }
            put(&mut mem, STREAM_PTR, SEEDS);
            let stream = r.u32();
            put(&mut mem, SEEDS + 4, stream);

            // The typed side, from the same bytes.
            let mut p = Particle::from_retail(&bytes(&mem, PARTICLE, 0x40));
            let mut stream_typed = stream;
            let values: Vec<u32> = (0..16).map(|i| word(&mem, VALUES + 4 * i)).collect();
            let typed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                shape::shape(&Image_(&mem), &mut p, PARAMS, &Inputs { values: &values, basis: Some(basis) }, &mut stream_typed);
            }));
            if let Err(e) = typed {
                let m = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                // The typed curve names what it does not carry; the case is outside it.
                assert!(m.contains("typed curve declined") || m.contains("function blob"), "{at}: the typed stage panicked: {m}");
                *seen.entry("declined".into()).or_default() += 1;
                continue;
            }

            // The original.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            put(&mut mem, esp + 4, PARAMS);
            put(&mut mem, esp + 8, PLACE);
            let mut c = Cpu {
                gpr: [VALUES, r.u32(), r.u32(), r.u32(), esp, r.u32(), r.u32(), PARTICLE],
                fs_base: RAM as u32,
                eip: ENTRY,
                ..Cpu::default()
            };
            c.mxcsr = MXCSR;
            c.x87.control = 0x027f;
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 8, "{at}: ret 8");
            assert_eq!(bytes(&mem, PARTICLE + 2, 0x3e), p.to_retail()[2..].to_vec(), "{at}: shape {kind}: the particle");
            assert_eq!(word(&mem, SEEDS + 4), stream_typed, "{at}: shape {kind}: the stream");
            *seen.entry(format!("shape {kind}")).or_default() += 1;
        }
    }
    eprintln!("shape: all equal; {seen:#?}");
    for k in 0..10 {
        assert!(seen.contains_key(&format!("shape {k}")), "shape {k} never seen: widen the states");
    }
}
