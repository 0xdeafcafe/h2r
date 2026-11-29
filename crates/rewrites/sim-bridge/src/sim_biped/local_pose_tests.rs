//! The pose unwake's leaves ([`sim_objects::biped::local_pose`]) against the
//! lifted originals on one memory (`crate::lifted_diff`). Needs the base XBE
//! (`H2_XBE`); without it the cases pass untested.

use guest_layout::entry::{Cx, EntryFuture, Regs, Ret};
use sim_objects::biped::local_pose::{self, QuatK};

use crate::lifted_diff::{Case, check_masked};

const MATRIX: u32 = 0x0060_0000;
const OUT: u32 = 0x0060_0100;
const FRAME: u32 = 0x0060_0200;
const ELEMENT: u32 = 0x0060_0300;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    /// A unit quaternion's rotation matrix, row-major, as `f32`.
    fn rotation(&mut self) -> [f32; 9] {
        let mut q: [f64; 4] = std::array::from_fn(|_| f64::from(self.next() % 2001) / 1000.0 - 1.0);
        let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        if n < 1e-3 {
            q = [0.0, 0.0, 0.0, 1.0];
        } else {
            q = q.map(|v| v / n);
        }
        let [x, y, z, w] = q;
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ]
        .map(|v| v as f32)
    }
}

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn constants() -> Vec<(u32, Vec<u8>)> {
    vec![
        (local_pose::K_ONE, le(1.0f32.to_bits())),
        (local_pose::K_HALF, le(0.5f32.to_bits())),
        (local_pose::K_QUARTER, le(0.25f32.to_bits())),
    ]
}

fn k() -> QuatK {
    QuatK { one: 1.0f32.to_bits(), half: 0.5f32.to_bits(), quarter: 0.25f32.to_bits() }
}

/// `141f60 (matrix: ecx, out: ebx)`.
fn quat_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let (m, out) = (cx.entry().ecx, cx.entry().ebx);
        let (words, mut q) = cx
            .read(|g| -> Result<_, guest_layout::memory::MemFault> {
                let mut w = [0u32; 9];
                for (i, v) in w.iter_mut().enumerate() {
                    *v = g.u32(m + 4 * i as u32)?;
                }
                let mut q = [0u32; 4];
                for (i, v) in q.iter_mut().enumerate() {
                    *v = g.u32(out + 4 * i as u32)?;
                }
                Ok((w, q))
            })
            .unwrap_or_else(|e| panic!("141f60: {e:?}"));
        local_pose::matrix_to_quat(&words, &mut q, &k());
        let bytes: Vec<u8> = q.iter().flat_map(|w| w.to_le_bytes()).collect();
        cx.write(|g| g.write(out, &bytes)).unwrap_or_else(|e| panic!("141f60: {e:?}"));
        Ok(Ret::new(0, 0))
    })
}

#[test]
fn the_quaternion_matches_the_lifted_141f60() {
    let mut rng = Rng(0x0141_f600_5eed_0001);
    for n in 0..800 {
        let m = rng.rotation();
        let mut writes = constants();
        let bytes: Vec<u8> = m.iter().flat_map(|v| v.to_bits().to_le_bytes()).collect();
        // The matrix sits at `+4` of a node matrix: three rows of three.
        writes.push((MATRIX, bytes));
        writes.push((OUT, vec![0x5a; 16]));
        let case = Case {
            point: 0x0014_1f60,
            writes: &writes,
            regs: Regs { ecx: MATRIX, ebx: OUT, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[(OUT, 16)],
        };
        check_masked(&format!("141f60 case {n}"), &case, &quat_entry, 0);
    }
}

/// `142360 (frame: esi, out: eax)`.
fn element_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let (f, out) = (cx.entry().esi, cx.entry().eax);
        let (frame, mut element) = cx
            .read(|g| -> Result<_, guest_layout::memory::MemFault> {
                let mut fr = [0u32; 13];
                for (i, v) in fr.iter_mut().enumerate() {
                    *v = g.u32(f + 4 * i as u32)?;
                }
                let mut e = [0u32; 8];
                for (i, v) in e.iter_mut().enumerate() {
                    *v = g.u32(out + 4 * i as u32)?;
                }
                Ok((fr, e))
            })
            .unwrap_or_else(|e| panic!("142360: {e:?}"));
        local_pose::frame_to_element(&frame, &mut element, &k());
        let bytes: Vec<u8> = element.iter().flat_map(|w| w.to_le_bytes()).collect();
        cx.write(|g| g.write(out, &bytes)).unwrap_or_else(|e| panic!("142360: {e:?}"));
        Ok(Ret::new(0, 0))
    })
}

#[test]
fn the_element_matches_the_lifted_142360() {
    let mut rng = Rng(0x0142_3600_5eed_0002);
    for n in 0..400 {
        let m = rng.rotation();
        let mut frame = vec![0u32; 13];
        frame[0] = f32::from_bits(0x3f80_0000 + (rng.next() % 1000)).to_bits();
        for (i, v) in m.iter().enumerate() {
            frame[1 + i] = v.to_bits();
        }
        for w in &mut frame[10..13] {
            *w = ((rng.next() % 2000) as f32 / 100.0 - 10.0).to_bits();
        }
        let mut writes = constants();
        writes.push((FRAME, frame.iter().flat_map(|w| w.to_le_bytes()).collect()));
        writes.push((ELEMENT, vec![0xa5; 0x20]));
        let case = Case {
            point: 0x0014_2360,
            writes: &writes,
            regs: Regs { eax: ELEMENT, esi: FRAME, ebx: 0x7777, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[(ELEMENT, 0x20)],
        };
        check_masked(&format!("142360 case {n}"), &case, &element_entry, 0);
    }
}
