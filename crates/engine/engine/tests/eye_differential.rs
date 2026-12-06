//! The eye test of `objects_can_see_object` and `objects_can_see_flag`
//! (`engine::hs_runtime::eye::sees`) against the lifted `0x000cc2b0`: the
//! observer's marker lookup `b8d30` (parent resolver, kernel, root frame),
//! the vector subtraction, `30bf0`'s normalise and the cosine test run on
//! the IR interpreter as the oracle, from the same synthetic world. Private
//! XBE; without `H2_XBE` the test skips.
#![cfg(feature = "differential")]

mod common;

use engine::hs_runtime::eye;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use ir::interp::{self, Cpu};
use lift::harness::HARNESS_EXIT;
use lifted::cpu::to_interp as ir_cpu;
use runtime::CpuAbi;
use std::collections::BTreeMap;

const CC2B0: u32 = 0x000c_c2b0;
const STACK: u32 = 0x007f_f000;
const HEADER: u32 = 0x0050_0000;
const SLOTS: u32 = 0x0050_1000;
const OBJECT: u32 = 0x0060_0000;
const TAGS: u32 = 0x0061_0000;
const DEF: u32 = 0x0061_1000;
const MODEL_A: u32 = 0x0061_2000;
const RENDER: u32 = 0x0061_3000;
const GROUPS_AT: u32 = 0x0061_4000;
const INSTANCES_AT: u32 = 0x0061_5000;
const NODE_ARRAY: u32 = OBJECT + 0x4000;
const MATRICES: u32 = OBJECT + 0x6000;
const POINT: u32 = 0x0063_0000;
const HANDLE: u32 = 4;
const DEF_HANDLE: u32 = 1;
const MODEL_HANDLE: u32 = 2;
const RENDER_HANDLE: u32 = 3;
const EYE: u32 = 0x0400_0095;

#[derive(Clone)]
struct Ram<'a> {
    image: &'a [u8],
    overlay: BTreeMap<u32, u8>,
}

impl Ram<'_> {
    fn get(&self, p: u32) -> u8 {
        self.overlay.get(&p).copied().unwrap_or(self.image[p as usize])
    }
    fn store(&mut self, a: u32, data: &[u8]) {
        for (i, &byte) in data.iter().enumerate() {
            let p = a + i as u32;
            assert!((p as usize) < self.image.len());
            self.overlay.insert(p, byte);
        }
    }
    fn word(&mut self, a: u32, v: u32) {
        self.store(a, &v.to_le_bytes());
    }
}

impl interp::Memory for Ram<'_> {
    fn read(&mut self, a: u32, dst: &mut [u8]) -> Result<(), interp::MemFault> {
        for (i, byte) in dst.iter_mut().enumerate() {
            *byte = self.get(a + i as u32);
        }
        Ok(())
    }
    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), interp::MemFault> {
        Ram::store(self, a, data);
        Ok(())
    }
}

impl GuestMemory for Ram<'_> {
    fn read(&self, a: u32, dst: &mut [u8]) -> Result<(), MemFault> {
        for (i, byte) in dst.iter_mut().enumerate() {
            *byte = self.get(a + i as u32);
        }
        Ok(())
    }
    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), MemFault> {
        Ram::store(self, a, data);
        Ok(())
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// A magnitude in `[0.25, 4)`, either sign.
    fn value(&mut self) -> u32 {
        let r = self.next();
        let sign = ((r >> 40) as u32 & 1) << 31;
        sign | (125 + (r % 4) as u32) << 23 | (r >> 8) as u32 & 0x7f_ffff
    }
}

/// One observer: the object array, a model with 0 to 3 eye markers (or no
/// model, or no group: the root frame), a forward vector.
fn world(rng: &mut Rng, n: u32, m: &mut Ram<'_>) {
    m.word(points::OBJECTS.base, HEADER);
    m.word(HEADER + 0x44, SLOTS);
    m.word(SLOTS + 12 * HANDLE + 8, OBJECT);
    m.word(points::TAG_ENTRIES.base, TAGS);
    for (h, data) in [(DEF_HANDLE, DEF), (MODEL_HANDLE, MODEL_A), (RENDER_HANDLE, RENDER)] {
        m.word(TAGS + 16 * h + 8, data);
    }
    let instances = (n % 4) as u32;
    m.word(RENDER + 0x58, 1);
    m.word(RENDER + 0x5c, GROUPS_AT);
    // Every fifth case names a different group: no eye marker.
    m.word(GROUPS_AT, if n % 5 == 4 { EYE + 1 } else { EYE });
    m.word(GROUPS_AT + 4, instances);
    m.word(GROUPS_AT + 8, INSTANCES_AT);
    let node_count = 4u32;
    for i in 0..instances {
        let at = INSTANCES_AT + 0x24 * i;
        let node = (rng.next() % u64::from(node_count)) as u8;
        m.store(at, &[node, 0x40 + node, 0, 0]);
        for k in 1..9 {
            m.word(at + 4 * k, rng.value());
        }
    }
    for i in 0..node_count {
        m.store(NODE_ARRAY + i, &[0x40 + i as u8]);
    }
    for i in 0..5u32 {
        for k in 0..13u32 {
            m.word(MATRICES + 0x34 * i + 4 * k, rng.value());
        }
    }
    let mirror = rng.next() % 2 == 0;
    m.word(OBJECT, DEF_HANDLE);
    m.word(OBJECT + 4, if mirror { 1 << 10 } else { 0 });
    m.word(OBJECT + 0x14, u32::MAX);
    m.store(OBJECT + 0x114, &(0x34u16 * 5).to_le_bytes());
    m.store(OBJECT + 0x116, &((MATRICES - OBJECT) as u16).to_le_bytes());
    m.store(OBJECT + 0x11a, &((NODE_ARRAY - OBJECT) as u16).to_le_bytes());
    m.word(DEF + 0x38, if n % 11 == 10 { u32::MAX } else { MODEL_HANDLE });
    m.word(MODEL_A + 4, RENDER_HANDLE);
    for k in 0..3 {
        m.word(OBJECT + 0x18c + 4 * k, rng.value());
    }
    // The constants the guest reads: the length floor and the numerator
    // are in the image's data; nothing to seed.
}

#[test]
fn the_eye_test_matches_the_guest() {
    let Some(path) = common::xbe_path() else {
        assert!(std::env::var_os("H2_XBE").is_none(), "H2_XBE does not name a readable file");
        eprintln!("SKIPPED eye differential test: set H2_XBE");
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(common::sha256(&bytes), common::IMAGE_SHA256);
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let analysis = analyze::analyze(&xbe).unwrap();
    let lifter = lift::Lifter::new(&analysis, &xbe).unwrap();
    let image = lift::harness::load_image(&xbe).unwrap().bytes;
    let mut cache: BTreeMap<u32, ir::IrInsn> = BTreeMap::new();

    const CASES: u32 = 300;
    let (mut seen, mut unseen) = (0u32, 0u32);
    for n in 0..CASES {
        let mut rng = Rng(0x9e37_79b9 ^ u64::from(n).wrapping_mul(0x2545_f491) | 1);
        let mut m = Ram { image: &image, overlay: BTreeMap::new() };
        world(&mut rng, n, &mut m);
        // The point: random, or the eye itself plus a hair (a vector
        // under the length floor), or the eye exactly.
        let eye_at = eye::marker_position(&m, HANDLE, EYE).unwrap();
        let point: [u32; 3] = match n % 7 {
            0 => eye_at,
            1 => eye_at.map(|b| (f32::from_bits(b) + 1.0e-9).to_bits()),
            _ => [rng.value(), rng.value(), rng.value()],
        };
        // The angle in radians: small to wide, the sign sometimes negative.
        let angle = match n % 5 {
            0 => 0.0f32,
            1 => 0.3,
            2 => 1.2,
            3 => 2.9,
            _ => (rng.value() as i32 & 0xff) as f32 / 40.0,
        }
        .to_bits();
        for (k, v) in point.iter().enumerate() {
            m.word(POINT + 4 * k as u32, *v);
        }
        m.word(STACK, HARNESS_EXIT);
        m.word(STACK + 4, angle);

        let mut c = CpuAbi {
            eax: 0x1234_5678,
            ecx: HANDLE,
            edx: 0x2345_6789,
            ebx: 0x0070_0000,
            esp: STACK,
            ebp: STACK - 0x80,
            esi: 0x1773_5566,
            edi: POINT,
            eip: CC2B0,
            eflags: 0x293,
            mxcsr: 0x1f80,
            ..CpuAbi::default()
        };
        c.x87.control = 0x027f;
        let mut guest_mem = m.clone();
        let mut gc: Cpu = ir_cpu(&c);
        let mut pc = CC2B0;
        for _ in 0..200_000 {
            gc.eip = pc;
            if pc == HARNESS_EXIT {
                break;
            }
            if !cache.contains_key(&pc) {
                let f = lifter.lift(pc).unwrap_or_else(|| panic!("function at {pc:#x}"));
                for insn in f.blocks.into_values().flat_map(|b| b.insns) {
                    cache.insert(insn.pc, insn);
                }
            }
            pc = interp::step(&mut gc, &mut guest_mem, &cache[&pc])
                .unwrap_or_else(|e| panic!("at {pc:#x}: {e:?}"))
                .target();
        }
        assert_eq!(pc, HARNESS_EXIT, "case {n}: the guest returns");
        let expected = gc.gpr[0] as u8 != 0;
        let got = eye::sees(&mut m, HANDLE, point, angle).unwrap();
        assert_eq!(got, expected, "case {n}: point {point:x?} angle {angle:#x}");
        if expected { seen += 1 } else { unseen += 1 }
    }
    eprintln!("eye test: {seen} seen, {unseen} not seen of {CASES}");
    assert!(seen > 20 && unseen > 20, "both answers occur: {seen} seen, {unseen} not");
}
