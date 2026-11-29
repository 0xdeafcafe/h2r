//! `sim_effects::particle::place` and `inputs::unit` against the original
//! leaves `0x00143070` (matrix times vector), `0x00142eb0` (matrix product),
//! `0x00142da0` (the matrix of three angles), `0x001201a0` (unit or
//! fallback), `0x002ba3e0` (the placement) and `0x0004efb0` (the view
//! inputs' unit scale), lifted and run on the IR interpreter from the same
//! seeded state, to their returns.
//!
//! No call is answered by the harness. Each case seeds finite floats now and
//! then replaced by an edge (zero, signed zero, tiny, huge), and compares
//! every output word and the stack pointer, with the output aliasing an
//! input where the original allows it (`0x143070` and `0x142eb0` copy an
//! input that is also the output).
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine --features differential \
//!     --test it particle_place_differential:: -- --nocapture
//! ```

#![cfg(feature = "differential")]

use std::collections::BTreeMap;

mod common;

use common::{IMAGE_SHA256, sha256, xbe_path};
use ir::IrInsn;
use ir::interp::{self, Cpu, FlatMemory};
use sim_effects::particle::{inputs, place};

const RAM: usize = 64 << 20;
const HARNESS_EXIT: u32 = 0xFFFF_FFFC;
const STACK_TOP: u32 = 0x03ff_0000;
const STEP_LIMIT: u64 = 100_000;
const MXCSR: u32 = 0x1f80;

const A: u32 = 0x0300_0000;
const B: u32 = 0x0300_0100;
const C: u32 = 0x0300_0200;
const OUT: u32 = 0x0300_0300;
const FALLBACK: u32 = 0x0300_0400;
const UP: u32 = 0x0300_0500;
/// `[0x4687bc]`: the pointer `0x2ba3e0` loads its fallback from.
const FALLBACK_POINTER: u32 = 0x0046_87bc;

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
    /// A finite float: mostly -3..3, now and then an edge.
    fn float(&mut self) -> f32 {
        match self.below(16) {
            0 => 0.0,
            1 => -0.0,
            2 => 1.0e-30,
            3 => 1.0e18,
            4 => -2.5e-5,
            _ => (self.below(6000) as f32 - 3000.0) / 1000.0,
        }
    }
    fn angle(&mut self) -> f32 {
        (self.below(14000) as f32 - 7000.0) / 1000.0
    }
}

fn put(mem: &mut FlatMemory, a: u32, v: u32) {
    mem.bytes[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
}

fn word(mem: &FlatMemory, a: u32) -> u32 {
    u32::from_le_bytes(mem.bytes[a as usize..a as usize + 4].try_into().unwrap())
}

fn put_f(mem: &mut FlatMemory, a: u32, v: &[f32]) {
    for (i, x) in v.iter().enumerate() {
        put(mem, a + 4 * i as u32, x.to_bits());
    }
}

fn read_f(mem: &FlatMemory, a: u32, n: usize) -> Vec<u32> {
    (0..n).map(|i| word(mem, a + 4 * i as u32)).collect()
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

    fn run(&mut self, cpu: &mut Cpu, mem: &mut FlatMemory) -> Result<(), String> {
        let mut pc = cpu.eip;
        let mut steps = 0;
        while pc != HARNESS_EXIT {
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
        Ok(())
    }

    /// Call `entry` with the registers `(eax, ecx, edx, ebx, edi)` and the
    /// stack words; returns the stack pointer left.
    fn call(&mut self, mem: &mut FlatMemory, entry: u32, regs: [u32; 5], stack: &[u32], at: &str) -> u32 {
        let esp = STACK_TOP - 0x400;
        put(mem, esp, HARNESS_EXIT);
        for (i, v) in stack.iter().enumerate() {
            put(mem, esp + 4 + 4 * i as u32, *v);
        }
        let mut c = Cpu { gpr: [regs[0], regs[1], regs[2], regs[3], esp, 0, 0, regs[4]], fs_base: RAM as u32, eip: entry, ..Cpu::default() };
        c.mxcsr = MXCSR;
        c.x87.control = 0x027f;
        self.run(&mut c, mem).unwrap_or_else(|e| panic!("{at}: the original stopped at {e}"));
        c.gpr[4].wrapping_sub(esp)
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

fn arr<const N: usize>(v: &[f32]) -> [f32; N] {
    v.try_into().unwrap()
}

#[test]
fn the_placement_leaves_match_the_lifted_originals() {
    if !with_image(cases) {
        eprintln!("SKIPPED the_placement_leaves_match_the_lifted_originals: no XBE (set H2_XBE)");
    }
}

fn cases(image: &FlatMemory, mut l: Lifted<'_>) {
    for seed in seeds() {
        for n in 0..1024u32 {
            let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(n));
            let at = format!("seed {seed} case {n}");
            let m: Vec<f32> = (0..9).map(|_| r.float()).collect();
            let m2: Vec<f32> = (0..9).map(|_| r.float()).collect();
            let v: Vec<f32> = (0..3).map(|_| r.float()).collect();
            let alias = r.below(3);

            // 0x143070(eax = out, ecx = v, edx = m): out may be v.
            {
                let mut mem = image.clone();
                put_f(&mut mem, A, &m);
                put_f(&mut mem, B, &v);
                let out = if alias == 0 { B } else { OUT };
                let esp = l.call(&mut mem, 0x0014_3070, [out, B, A, 0, 0], &[], &at);
                assert_eq!(esp, 4, "{at}: 143070 ret");
                let want = place::mat3_vec(&arr(&m), arr(&v)).map(f32::to_bits);
                assert_eq!(read_f(&mem, out, 3), want, "{at}: 143070");
            }

            // 0x142eb0(eax = out, edx = a, ecx = b): out may be either.
            {
                let mut mem = image.clone();
                put_f(&mut mem, A, &m);
                put_f(&mut mem, B, &m2);
                let out = match alias {
                    0 => A,
                    1 => B,
                    _ => OUT,
                };
                let esp = l.call(&mut mem, 0x0014_2eb0, [out, B, A, 0, 0], &[], &at);
                assert_eq!(esp, 4, "{at}: 142eb0 ret");
                let want = place::mat3_mul(&arr(&m), &arr(&m2)).map(f32::to_bits);
                assert_eq!(read_f(&mem, out, 9), want, "{at}: 142eb0");
            }

            // 0x142da0(eax = out; stack a1, a2, a3), ret 0xc.
            {
                let mut mem = image.clone();
                let (a1, a2, a3) = (r.angle(), r.angle(), if r.below(3) == 0 { 0.0 } else { r.angle() });
                let esp = l.call(&mut mem, 0x0014_2da0, [OUT, 0, 0, 0, 0], &[a1.to_bits(), a2.to_bits(), a3.to_bits()], &at);
                assert_eq!(esp, 4 + 0xc, "{at}: 142da0 ret 0xc");
                let want = place::euler(a1, a2, a3).map(f32::to_bits);
                assert_eq!(read_f(&mem, OUT, 9), want, "{at}: 142da0({a1}, {a2}, {a3})");
            }

            // 0x1201a0(eax = v, ecx = fallback): in place.
            {
                let mut mem = image.clone();
                let fb: Vec<f32> = (0..3).map(|_| r.float()).collect();
                put_f(&mut mem, A, &v);
                put_f(&mut mem, FALLBACK, &fb);
                let esp = l.call(&mut mem, 0x0012_01a0, [A, FALLBACK, 0, 0, 0], &[], &at);
                assert_eq!(esp, 4, "{at}: 1201a0 ret");
                let want = place::normalise(arr(&v), arr(&fb)).map(f32::to_bits);
                assert_eq!(read_f(&mem, A, 3), want, "{at}: 1201a0");
            }

            // 0x2ba3e0(eax = direction, ebx = position, edi = up, ecx = out;
            // stack marker), ret 4: the record's 0x28 bytes.
            {
                let mut mem = image.clone();
                let (position, up, fb): (Vec<f32>, Vec<f32>, Vec<f32>) =
                    ((0..3).map(|_| r.float()).collect(), (0..3).map(|_| r.float()).collect(), (0..3).map(|_| r.float()).collect());
                put_f(&mut mem, A, &v);
                put_f(&mut mem, B, &position);
                put_f(&mut mem, UP, &up);
                put_f(&mut mem, FALLBACK, &fb);
                put(&mut mem, FALLBACK_POINTER, FALLBACK);
                let seeded: Vec<u32> = (0..10).map(|_| r.u32()).collect();
                for (i, w) in seeded.iter().enumerate() {
                    put(&mut mem, OUT + 4 * i as u32, *w);
                }
                let marker = r.u32();
                let esp = l.call(&mut mem, 0x002b_a3e0, [A, OUT, 0, B, UP], &[marker], &at);
                assert_eq!(esp, 4 + 4, "{at}: 2ba3e0 ret 4");
                let p = place::placement(arr(&v), arr(&position), arr(&up), arr(&fb), marker as u16);
                let mut want = Vec::new();
                for part in [p.position, p.forward, p.up] {
                    want.extend(part.map(f32::to_bits));
                }
                assert_eq!(read_f(&mem, OUT, 9), want, "{at}: 2ba3e0 vectors");
                assert_eq!(word(&mem, OUT + 0x24), (seeded[9] & 0xffff_0000) | u32::from(p.marker), "{at}: 2ba3e0 marker");
            }

            // 0x4efb0(ecx = v): in place; the original pops its own save.
            {
                let mut mem = image.clone();
                put_f(&mut mem, A, &v);
                let esp = l.call(&mut mem, 0x0004_efb0, [0, A, 0, 0, 0], &[], &at);
                assert_eq!(esp, 4, "{at}: 4efb0 ret");
                let mut u = arr::<3>(&v);
                inputs::unit(&mut u);
                assert_eq!(read_f(&mem, A, 3), u.map(f32::to_bits), "{at}: 4efb0");
            }
        }
    }
    eprintln!("place: all equal");
}
