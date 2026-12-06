//! `sim_effects::particle::inputs` against the original property evaluator
//! `0x00173ba0` (with the input function `0x248df0`), lifted and run on the
//! IR interpreter from the same seeded state, to its `ret 0x14`.
//!
//! No call is answered by the harness. Each case seeds the three records the
//! inputs read (place, colour, particle: each null now and then), the clock
//! block, the effects pool and a random mask over inputs 0 to 11 and 14 to
//! 16 (12 and 13 read the nine view words at `0x485618`, seeded finite,
//! and need the particle and the colour record both; inputs above 16 give
//! 0). At the return the output array and the stack pointer must be the
//! typed side's, bit for bit; the floats include edge values (zero, signed
//! zero, infinities, NaNs of random payload).
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it particle_inputs_differential:: -- --nocapture
//! ```

#![cfg(feature = "differential")]

use std::collections::BTreeMap;

mod common;

use common::{IMAGE_SHA256, sha256, xbe_path};
use ir::IrInsn;
use ir::interp::{self, Cpu, FlatMemory};
use sim_effects::particle::inputs::{self, Records};
use sim_effects::particle::shape::Retail;

const RAM: usize = 64 << 20;
const HARNESS_EXIT: u32 = 0xFFFF_FFFC;
const STACK_TOP: u32 = 0x03ff_0000;
const STEP_LIMIT: u64 = 1_000_000;
const ENTRY: u32 = 0x0017_3ba0;
const MXCSR: u32 = 0x1f80;

const OUT: u32 = 0x0300_0000;
const PLACE: u32 = 0x0300_0100;
const COLOUR: u32 = 0x0300_0200;
const PARTICLE: u32 = 0x0300_0300;
const CLOCK_BLOCK: u32 = 0x0300_0400;
const POOL: u32 = 0x0300_0500;
const ARRAY: u32 = 0x0300_1000;

const CLOCK: u32 = 0x0051_0c54;
const EFFECTS: u32 = 0x004e_a93c;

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
            7 => ((self.below(100_000) as f32 - 50_000.0) / 3.0).to_bits(),
            _ => ((self.below(3000) as f32 - 1000.0) / 1000.0).to_bits(),
        }
    }
}

fn put(mem: &mut FlatMemory, a: u32, v: u32) {
    mem.bytes[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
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

#[test]
fn inputs_match_the_lifted_original() {
    if !with_image(cases) {
        eprintln!("SKIPPED inputs_match_the_lifted_original: no XBE (set H2_XBE)");
    }
}

fn cases(image: &FlatMemory, mut l: Lifted<'_>) {
    l.lift(ENTRY);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for seed in seeds() {
        for n in 0..2048u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let mut mem = image.clone();
            let at = format!("seed {seed} case {n}");

            // The records: random words, each record absent one time in six.
            for base in [PLACE, COLOUR, PARTICLE] {
                for o in (0..0x80).step_by(4) {
                    let v = r.float();
                    put(&mut mem, base + o, v);
                }
            }
            // The place's effect handle: none, or a slot of the pool.
            let handle = if r.chance(3) { u32::MAX } else { r.below(3) | r.below(4) << 16 };
            put(&mut mem, PLACE + 0x18, handle);
            put(&mut mem, EFFECTS, POOL);
            put(&mut mem, POOL + 0x44, ARRAY);
            for o in (0..3 * 0x190).step_by(4) {
                let v = r.float();
                put(&mut mem, ARRAY + o, v);
            }
            put(&mut mem, CLOCK, CLOCK_BLOCK);
            let v = r.float();
            put(&mut mem, CLOCK_BLOCK + 4, v);
            let ticks = r.u32();
            put(&mut mem, CLOCK_BLOCK + 8, ticks);
            let rec = Records {
                place: if r.chance(6) { 0 } else { PLACE },
                colour: if r.chance(6) { 0 } else { COLOUR },
                particle: if r.chance(6) { 0 } else { PARTICLE },
            };
            // A mask over the inputs the typed side carries.
            let mut mask = r.u32() & 0x1_ffff;
            if r.chance(4) {
                mask = 0xf80f | (r.u32() & 0x1_0000);
            }
            // The view's nine words (inputs 12 and 13): finite floats.
            for i in 0..9 {
                let v = ((r.below(4000) as f32 - 2000.0) / 100.0).to_bits();
                put(&mut mem, 0x0048_5618 + 4 * i, v);
            }
            for i in 0..17 {
                let w = r.u32();
                put(&mut mem, OUT + 4 * i, w);
            }

            // The typed side, from the same bytes.
            let mut out: Vec<u32> = (0..17).map(|i| word(&mem, OUT + 4 * i)).collect();
            inputs::evaluate(&Image_(&mem), mask, &rec, &mut out);

            // The original.
            let esp = STACK_TOP - 0x400;
            put(&mut mem, esp, HARNESS_EXIT);
            for (i, v) in [mask, rec.place, rec.colour, rec.particle, OUT].into_iter().enumerate() {
                put(&mut mem, esp + 4 + 4 * i as u32, v);
            }
            let mut c = Cpu {
                gpr: [r.u32(), r.u32(), r.u32(), r.u32(), esp, r.u32(), r.u32(), r.u32()],
                fs_base: RAM as u32,
                eip: ENTRY,
                ..Cpu::default()
            };
            c.mxcsr = MXCSR;
            c.x87.control = 0x027f;
            l.run(&mut c, &mut mem, &[HARNESS_EXIT]).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
            assert_eq!(c.gpr[4], esp + 4 + 0x14, "{at}: ret 0x14");
            for (i, want) in out.iter().enumerate() {
                assert_eq!(word(&mem, OUT + 4 * i as u32), *want, "{at}: mask {mask:#x}: output {i}");
            }
            for bit in 0..17 {
                if mask >> bit & 1 != 0 {
                    *seen.entry(format!("input {bit}")).or_default() += 1;
                }
            }
        }
    }
    eprintln!("inputs: all equal; {seen:#?}");
    for bit in 0..17 {
        assert!(seen.contains_key(&format!("input {bit}")), "input {bit} never seen");
    }
}
