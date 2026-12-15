//! `engine::render::prt::build` against the original: `0x00023690` and
//! every callee (`0x00023540`, `0x000235a0`, `0x00023600`, `0x00022cf0`,
//! `0x00022750`, `0x00022c30`, `0x00146020`, `0x00143360`, `0x00142bf0`,
//! `0x00143600`, `0x00143250`, `0x00023ca0`), lifted and run on the IR
//! interpreter from the same seeded state, must leave memory byte for byte
//! as the port does, and return the same AL.
//!
//! One seam: `0x0012de70` (ECX the block info, EAX the flags) answers AL 1
//! for the sections the case makes resident, 0 otherwise; the port's
//! `GuestMaps` asks the same set. Each case seeds the entry table (some
//! naming the object, some full), a PRT block (orders 3 and 4, its levels
//! and basis), the object's node block in the render pool (regions with 0
//! to 3 matrices, the pool's cursor near its end now and then), the model's
//! sections and node maps, the object's node matrices, and a lightmap
//! that is or is not the active structure's, with 0 to 5 probes or the
//! fixed coefficients' flag, under several MXCSR and x87 control words.
//! The stack below the entry is not compared.
//!
//! Not compared: a lit entry whose first sample is not resident (the
//! guest projects its stack's leftovers; the port refuses), counted.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`), pinned by hash;
//! skips without it. Nothing is copied from it. It needs no `differential`
//! feature (`lifted` and `ir` are dev-dependencies), so it is one of the
//! normal engine tests:
//!
//! ```sh
//! H2_XBE=/abs/path/default.xbe cargo xtask test -p engine -E 'test(prt_differential)'
//! ```

use std::collections::{BTreeMap, BTreeSet};

use engine::light_constants::Fpu;
use engine::render::prt::{self, Built, Call, GuestMaps};
use guest_layout::memory::{GuestMemory, MemFault};
use ir::interp::{Cpu, FlatMemory};

const STACK_TOP: u32 = 0x03ff_0000;
const STACK_LO: u32 = STACK_TOP - 0x1_0000;
const RETURN: u32 = 0x0bad_0000;
const BUILD: u32 = 0x0002_3690;
const RESIDENT: u32 = 0x0012_de70;
const STEP_LIMIT: u64 = 2_000_000;

/// The globals the build reads.
const TAGS: u32 = 0x004e_3b44;
const OBJECTS: u32 = 0x004e_0300;
const LIGHTMAP: u32 = 0x004e_0344;
const ACTIVE_BSP: u32 = 0x004e_0348;
const FIXED_FLAG: u32 = 0x0050_93f4;
const FIXED: u32 = 0x004b_8940;

/// The seeded structures.
const TABLE: u32 = 0x0200_0000;
const MODEL: u32 = 0x0200_1000;
const SECTIONS: u32 = 0x0200_2000;
const RUNTIME: u32 = 0x0200_3000;
const MAPS: u32 = 0x0200_4000;
const OBJECT_HEADER: u32 = 0x0200_5000;
const HEADERS: u32 = 0x0200_5100;
const BODY: u32 = 0x0200_6000;
const NODES_AT: u32 = 0x200;
const PRT: u32 = 0x0200_8000;
const LEVELS: u32 = 0x0200_8100;
const BASIS: u32 = 0x0200_9000;
const BASIS_WORDS: u32 = 0x600;
const REGION_SECTIONS: u32 = 0x0200_c000;
const LM: u32 = 0x0200_d000;
const GROUP: u32 = 0x0200_d100;
const BSP: u32 = 0x0200_d200;
const PROBES: u32 = 0x0200_e000;

const MODEL_DATUM: u32 = 0xe000_0005;
const OBJECT: u32 = 0xe123_0003;
const MODEL_SECTIONS: u32 = 8;
const NODES: u32 = 16;

struct Eng<'a>(&'a mut FlatMemory);

impl GuestMemory for Eng<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let a = addr as usize;
        let src = self.0.bytes.get(a..a + buf.len()).ok_or(MemFault { addr, len: buf.len() as u32, write: false })?;
        buf.copy_from_slice(src);
        Ok(())
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        let a = addr as usize;
        let dst = self.0.bytes.get_mut(a..a + data.len()).ok_or(MemFault { addr, len: data.len() as u32, write: true })?;
        dst.copy_from_slice(data);
        Ok(())
    }
}

/// SplitMix64.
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
    /// Uniform in `(-r, r)`.
    fn span(&mut self, r: f32) -> u32 {
        let unit = (self.u32() >> 8) as f32 / (1u32 << 24) as f32;
        ((unit * 2.0 - 1.0) * r).to_bits()
    }
    /// Mostly modest floats, now and then an edge.
    fn float(&mut self) -> u32 {
        match self.below(200) {
            0 => 0,
            1 => 0x8000_0000,
            2 => 0x7f80_0000 | (self.u32() & 0x8000_0000),
            3 => 0x7fc0_0000 | (self.u32() & 0x803f_ffff),
            4 => self.u32() & 0x807f_ffff,
            _ => self.span(4.0),
        }
    }
}

fn put(mem: &mut FlatMemory, a: u32, v: u32) {
    mem.bytes[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
}

fn put16(mem: &mut FlatMemory, a: u32, v: u16) {
    mem.bytes[a as usize..a as usize + 2].copy_from_slice(&v.to_le_bytes());
}

fn put8(mem: &mut FlatMemory, a: u32, v: u8) {
    mem.bytes[a as usize] = v;
}

fn word(mem: &FlatMemory, a: u32) -> u32 {
    u32::from_le_bytes(mem.bytes[a as usize..a as usize + 4].try_into().unwrap())
}

struct Case {
    mem: FlatMemory,
    call: Call,
    sections: Vec<u8>,
    resident: BTreeSet<u32>,
    fpu: Fpu,
    /// What the case is meant to reach, for the coverage tally.
    lit: bool,
    probes: u32,
    flagged: bool,
    /// The entry count the case seeded.
    count: u32,
}

fn case(image: &FlatMemory, seed: u64, n: u32) -> Case {
    let mut mem = image.clone();
    let mut r = Rng(seed.wrapping_mul(0x51_7cc1_b727_220a) ^ u64::from(n));

    // The entry table: stale words throughout, then a count; now and then
    // the object already has an entry, or the table is full.
    for i in 0..prt::MAX_ENTRIES * prt::ENTRY_SIZE / 4 {
        let v = r.u32();
        put(&mut mem, prt::ENTRIES + 4 * i, v);
    }
    let count = match r.below(12) {
        0 => prt::MAX_ENTRIES,
        1 => prt::MAX_ENTRIES + r.below(3),
        _ => r.below(6),
    };
    put(&mut mem, prt::ENTRY_COUNT, count);
    if count > 0 && count <= prt::MAX_ENTRIES && r.below(10) == 0 {
        let i = r.below(count);
        put(&mut mem, prt::ENTRIES + i * prt::ENTRY_SIZE, OBJECT);
    }

    // The model and its sections, each with a node map.
    put(&mut mem, TAGS, TABLE);
    put(&mut mem, TABLE + 16 * (MODEL_DATUM & 0xffff) + 8, MODEL);
    put(&mut mem, MODEL + 0x28, SECTIONS);
    let mut resident = BTreeSet::new();
    for k in 0..MODEL_SECTIONS {
        let section = SECTIONS + k * 0x5c;
        put(&mut mem, section + 0x34, RUNTIME + k * 0x100);
        put(&mut mem, RUNTIME + k * 0x100 + 0x68, MAPS + k * 0x10);
        for j in 0..2 {
            let node = r.below(NODES) as u8;
            put8(&mut mem, MAPS + k * 0x10 + j, node);
        }
        if r.below(12) != 0 {
            resident.insert(section + 0x38);
        }
    }

    // The object's node matrices.
    put(&mut mem, OBJECTS, OBJECT_HEADER);
    put(&mut mem, OBJECT_HEADER + 0x44, HEADERS);
    put(&mut mem, HEADERS + (OBJECT & 0xffff) * 12 + 8, BODY);
    put16(&mut mem, BODY + 0x116, NODES_AT as u16);
    for i in 0..NODES * 0x34 / 4 {
        let v = r.span(6.0);
        put(&mut mem, BODY + NODES_AT + 4 * i, v);
    }

    // The PRT block: order 3 mostly, 4 sometimes; its levels and basis.
    let order: u16 = if r.below(5) == 0 { 4 } else { 3 };
    let clusters = 1 + r.below(3) as u16;
    let pca = r.below(4) as u16;
    put16(&mut mem, PRT, order);
    put16(&mut mem, PRT + 2, clusters);
    put16(&mut mem, PRT + 4, pca);
    let levels = 1 + r.below(4);
    put(&mut mem, PRT + 0x14, levels);
    put(&mut mem, PRT + 0x18, LEVELS);
    put(&mut mem, PRT + 0x20, BASIS);
    for l in 0..levels {
        let offset = r.below(16);
        put(&mut mem, LEVELS + 12 * l, offset);
    }
    for i in 0..BASIS_WORDS {
        let v = if r.below(300) == 0 { r.float() } else { r.span(1.0) };
        put(&mut mem, BASIS + 4 * i, v);
    }

    // The node block in the render pool: regions of 0 to 3 matrices.
    let regions = r.below(prt::REGIONS + 1);
    let mut matrices = 0u32;
    let mut sections = Vec::new();
    let offset = 4 * r.below(0x400);
    let palette = prt::POOL + offset;
    let mut pairs = Vec::new();
    for _ in 0..regions {
        let k = match r.below(8) {
            0 => 0,
            1 | 2 => 2,
            3 => 3,
            _ => 1,
        };
        pairs.push((matrices, k));
        matrices += k;
        sections.push(if k == 0 { 0xff } else { r.below(MODEL_SECTIONS) as u8 });
    }
    put16(&mut mem, palette, matrices as u16);
    put16(&mut mem, palette + 2, regions as u16);
    for (i, &(first, k)) in pairs.iter().enumerate() {
        put16(&mut mem, palette + 4 + 4 * i as u32, first as u16);
        put16(&mut mem, palette + 6 + 4 * i as u32, k as u16);
    }
    for i in 0..matrices * 12 {
        let v = if r.below(4) == 0 { r.float() } else { r.span(1.5) };
        put(&mut mem, palette + 0x44 + 4 * i, v);
    }
    let end = (offset + 0x44 + matrices * 0x30 + 3) & !3;
    let cursor = if r.below(8) == 0 { (prt::POOL_LIMIT as u32).saturating_sub(4 * r.below(0x80)) } else { end + 4 * r.below(8) };
    put(&mut mem, prt::POOL_CURSOR, cursor);
    for (i, &s) in sections.iter().enumerate() {
        put8(&mut mem, REGION_SECTIONS + i as u32, s);
    }

    // The lightmap: absent, another structure's, or the active one's with
    // 0 to 5 probes, or the fixed coefficients' flag.
    let lit = r.below(4) != 0;
    let mut probes = 0;
    let mut flagged = false;
    match r.below(10) {
        0 => put(&mut mem, LIGHTMAP, 0),
        _ => {
            put(&mut mem, LIGHTMAP, LM);
            put(&mut mem, LM + 0x80, 1);
            put(&mut mem, LM + 0x84, GROUP);
            put(&mut mem, ACTIVE_BSP, BSP);
            put(&mut mem, BSP + 8, 0x1234);
            put(&mut mem, GROUP + 0x1c, if lit { 7 } else { u32::MAX });
            put(&mut mem, GROUP + 4, 0x1234);
            probes = if r.below(6) == 0 { r.below(2) } else { 2 + r.below(4) };
            put(&mut mem, GROUP + 0x38, probes);
            put(&mut mem, GROUP + 0x3c, PROBES);
            for p in 0..probes {
                for i in 0..0xdc / 4 {
                    let v = if i < 3 { r.span(6.0) } else { r.float() };
                    put(&mut mem, PROBES + p * 0xdc + 4 * i, v);
                }
            }
            flagged = r.below(8) == 0;
            put8(&mut mem, FIXED_FLAG, flagged as u8);
            for i in 0..27 {
                let v = r.float();
                put(&mut mem, FIXED + 4 * i, v);
            }
        }
    }

    let (mxcsr, x87_control) = match r.below(8) {
        0 => (0x1f80 | 0x6000, 0x027f),
        1 => (0x1f80 | 0x2000, 0x037f),
        2 => (0x1f80, 0x037f),
        _ => (0x1f80, 0x027f),
    };
    let call = Call {
        prt: PRT,
        step: r.below(6),
        object: OBJECT,
        palette,
        regions,
        model: MODEL_DATUM,
    };
    let lit = lit && word(&mem, LIGHTMAP) != 0;
    Case { mem, call, sections, resident, fpu: Fpu { mxcsr, x87_control }, lit, probes, flagged, count }
}

/// The original over the case's memory; its AL.
fn original(code: &mut lifted::Original, c: &mut Case) -> Result<u8, String> {
    let esp = STACK_TOP - 0x800;
    let args = [c.call.prt, c.call.step, c.call.object, c.call.palette, c.call.regions, REGION_SECTIONS, c.call.model];
    put(&mut c.mem, esp, RETURN);
    for (i, a) in args.into_iter().enumerate() {
        put(&mut c.mem, esp + 4 + 4 * i as u32, a);
    }
    let mut cpu = Cpu { eip: BUILD, eflags: 0x2, ..Cpu::default() };
    cpu.gpr[4] = esp;
    cpu.mxcsr = c.fpu.mxcsr;
    cpu.x87.control = c.fpu.x87_control;
    for _ in 0..STEP_LIMIT {
        match cpu.eip {
            RETURN => {
                if cpu.gpr[4] != esp + 4 + 0x1c {
                    return Err(format!("returned with ESP {:#x}", cpu.gpr[4]));
                }
                return Ok(cpu.gpr[0] as u8);
            }
            RESIDENT => {
                let resident = c.resident.contains(&cpu.gpr[1]);
                cpu.gpr[0] = (cpu.gpr[0] & !0xff) | u32::from(resident);
                cpu.eip = word(&c.mem, cpu.gpr[4]);
                cpu.gpr[4] += 4;
            }
            _ => {
                lifted::code::step_original(code, &mut cpu, &mut c.mem).map_err(|e| e.to_string())?;
            }
        }
    }
    Err("step limit".into())
}

#[test]
fn prt_entries_match_the_lifted_original() {
    let Some(image) = lifted::image::Image::get() else {
        eprintln!("SKIPPED prt_entries_match_the_lifted_original: no XBE (set H2_XBE)");
        return;
    };
    let mut code = image.original();
    let seeds: Vec<u64> = std::env::var("H2_DIFF_SEEDS")
        .map(|s| s.split(',').map(|v| v.trim().parse().unwrap()).collect())
        .unwrap_or_else(|_| vec![1, 7, 99]);
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for &seed in &seeds {
        let started = std::time::Instant::now();
        for n in 0..160 {
            let mut a = case(&image.ram, seed, n);
            let mut b = FlatMemory { base: a.mem.base, bytes: a.mem.bytes.clone() };
            let al = original(&mut code, &mut a).unwrap_or_else(|e| panic!("seed {seed} case {n}: {e}"));
            let resident = a.resident.clone();
            let answer = |info: u32| resident.contains(&info);
            let built = prt::build(&mut Eng(&mut b), a.fpu, &a.call, &a.sections, &GuestMaps(&answer));
            let built = match built {
                Ok(built) => built,
                Err(why) => {
                    *seen.entry(format!("refused {why:?}")).or_default() += 1;
                    continue;
                }
            };
            let want = match built {
                Built::Made => 1,
                Built::PoolFull => 0,
            };
            assert_eq!(al, want, "seed {seed} case {n}: AL");
            let (lo, hi) = (STACK_LO as usize, STACK_TOP as usize);
            a.mem.bytes[lo..hi].fill(0);
            b.bytes[lo..hi].fill(0);
            // Slice equality is one memcmp; the byte search runs only on a
            // difference (64 MiB a case is too slow element by element).
            if a.mem.bytes != b.bytes {
                let i = a.mem.bytes.chunks(4096).zip(b.bytes.chunks(4096)).position(|(x, y)| x != y).map_or(0, |c| {
                    let (x, y) = (&a.mem.bytes[c * 4096..], &b.bytes[c * 4096..]);
                    c * 4096 + x.iter().zip(y).position(|(p, q)| p != q).unwrap_or(0)
                });
                let at = (i & !3) as u32;
                panic!(
                    "seed {seed} case {n}: memory differs first at {i:#x}: word {:#010x} (original) vs {:#010x} (port); {:?}",
                    word(&a.mem, at),
                    word(&b, at),
                    a.call
                );
            }
            let added = word(&a.mem, prt::ENTRY_COUNT) != a.count;
            let key = match (built, added) {
                (Built::PoolFull, _) => "pool full",
                (Built::Made, true) if a.lit && a.flagged => "added, fixed coefficients",
                (Built::Made, true) if a.lit && a.probes >= 2 => "added, probes",
                (Built::Made, true) if a.lit => "added, one probe or none",
                (Built::Made, true) => "added, unlit",
                (Built::Made, false) => "not added",
            };
            *seen.entry(key.into()).or_default() += 1;
        }
        eprintln!("prt entries: seed {seed} equal in {:.1} s", started.elapsed().as_secs_f64());
    }
    eprintln!("prt entries: all equal; {seen:#?}");
    for k in ["pool full", "added, fixed coefficients", "added, probes", "added, one probe or none", "added, unlit", "not added"] {
        assert!(seen.contains_key(k), "{k} never seen: widen the states");
    }
}
