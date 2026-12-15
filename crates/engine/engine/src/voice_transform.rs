//! The long complex FFTs called by XHV. The codec still chooses the
//! transform, generates the permutation and twiddles and scales the result.
//! See docs/platform/voice/live-voice-host.md, section 3.1.

use runtime::{CpuAbi, Dispatch, Event, Guest, GuestFault, TransferAbi};
use simd::{addps, mulps, subps};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub struct Kernel {
    pub entry: u32,
    pub name: &'static str,
    gather: bool,
    inverse: bool,
}

pub const KERNELS: [Kernel; 4] = [
    Kernel {
        entry: 0x0035_fba0,
        name: "XHV::Fft",
        gather: true,
        inverse: false,
    },
    Kernel {
        entry: 0x0036_0710,
        name: "XHV::FftInPlace",
        gather: false,
        inverse: false,
    },
    Kernel {
        entry: 0x0036_12c0,
        name: "XHV::InverseFft",
        gather: true,
        inverse: true,
    },
    Kernel {
        entry: 0x0036_1e30,
        name: "XHV::InverseFftInPlace",
        gather: false,
        inverse: true,
    },
];

/// Installed with the shared audio layer even on a host without a headset.
pub fn register(dispatch: &mut Dispatch) -> Result<(), String> {
    for k in KERNELS {
        if let Some(other) = dispatch.override_name(k.entry) {
            return Err(format!(
                "{} at {:#x} already handled by {other}",
                k.name, k.entry
            ));
        }
    }
    for k in KERNELS {
        dispatch.register_override(k.entry, k.name, move |cpu, ctx, _| {
            let result = k.run(cpu, &mut ctx.memory());
            match result {
                Ok(ret) => Ok(ret),
                Err(Error::Memory(fault)) => Err(fault),
                Err(Error::Simd) => Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                    pc: k.entry,
                    saved_eip: k.entry,
                    exception: runtime::events::GuestException::SimdException,
                    backtrace: ctx.backtrace(k.entry),
                }))),
            }
        });
        dispatch.mark_context_only(k.entry);
    }
    Ok(())
}

#[derive(Debug)]
enum Error {
    Memory(GuestFault),
    Simd,
}

impl From<GuestFault> for Error {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

impl From<simd::Xm> for Error {
    fn from(_: simd::Xm) -> Self {
        Self::Simd
    }
}

const ROOTS_8: u32 = 0x0046_5340;

// Four complex values, laid out as four real lanes followed by four imaginary
// lanes throughout the intermediate stages. Keep the packed SSE operation
// order, including which input wins when both operands are NaNs.
#[derive(Clone, Copy)]
struct Block {
    re: u128,
    im: u128,
}

fn pack(a: u64, b: u64) -> u128 {
    u128::from(a) | (u128::from(b) << 64)
}

fn shuffle(a: u128, b: u128, lanes: [usize; 4]) -> u128 {
    let [i, j, k, l] = lanes;
    let lane = |v: u128, n: usize| (v >> (32 * n)) & 0xffff_ffff;
    lane(a, i) | (lane(a, j) << 32) | (lane(b, k) << 64) | (lane(b, l) << 96)
}

impl Block {
    fn read(mem: &Guest, addr: u32) -> Result<Self, GuestFault> {
        let mut buf = [0; 16];
        mem.read_bytes(addr, &mut buf, 16)?;
        let re = u128::from_le_bytes(buf);
        mem.read_bytes(addr.wrapping_add(16), &mut buf, 16)?;
        Ok(Self {
            re,
            im: u128::from_le_bytes(buf),
        })
    }

    fn write(self, mem: &mut Guest, addr: u32) -> Result<(), GuestFault> {
        mem.write_bytes(addr, &self.re.to_le_bytes(), 16)?;
        mem.write_bytes(addr.wrapping_add(16), &self.im.to_le_bytes(), 16)
    }

    fn interleaved(self) -> [u128; 2] {
        let pair = |i: usize| {
            let re = (self.re >> (32 * i)) as u32;
            let im = (self.im >> (32 * i)) as u32;
            u64::from(re) | (u64::from(im) << 32)
        };
        [pack(pair(0), pair(1)), pack(pair(2), pair(3))]
    }

    fn add(self, m: &mut u32, rhs: Self) -> Result<Self, simd::Xm> {
        Ok(Self {
            re: addps(m, self.re, rhs.re)?,
            im: addps(m, self.im, rhs.im)?,
        })
    }

    fn sub(self, m: &mut u32, rhs: Self) -> Result<Self, simd::Xm> {
        Ok(Self {
            re: subps(m, self.re, rhs.re)?,
            im: subps(m, self.im, rhs.im)?,
        })
    }
}

// One four-point butterfly. The order table indexes floats, the input
// consists of (real, imaginary) pairs, and a quarter-turn uses the codec's
// sign mask. The in-place driver already permuted the input.
fn quartet(
    mem: &Guest,
    m: &mut u32,
    mask: u128,
    data: u32,
    offsets: [u32; 4],
) -> Result<Block, Error> {
    let pair = |i: usize| mem.u64(data.wrapping_add(offsets[i]));
    let a = pack(pair(0)?, pair(1)?);
    let b = pack(pair(2)?, pair(3)?);
    let d = subps(m, a, b)? ^ mask;
    let s = addps(m, b, a)?;
    let left = shuffle(s, d, [0, 1, 0, 1]);
    let right = shuffle(s, d, [2, 3, 3, 2]);
    let sum = addps(m, right, left)?;
    let diff = subps(m, left, right)?;
    Ok(Block {
        re: shuffle(sum, diff, [0, 2, 0, 2]),
        im: shuffle(sum, diff, [1, 3, 1, 3]),
    })
}

impl Kernel {
    // A twiddle and its conjugate differ in the two final signs.
    // The second return value survives in xmm5 for an eight-point FFT.
    fn rotate(
        self,
        m: &mut u32,
        x: Block,
        w: Block,
        first: bool,
    ) -> Result<(Block, u128), simd::Xm> {
        let (a, b) = if first { (w, x) } else { (x, w) };
        let rr = mulps(m, a.re, b.re)?;
        let ii = mulps(m, a.im, b.im)?;
        let (ir, ri) = if first {
            (mulps(m, x.im, w.re)?, mulps(m, x.re, w.im)?)
        } else {
            (mulps(m, w.re, x.im)?, mulps(m, w.im, x.re)?)
        };
        let value = if self.inverse {
            Block {
                re: addps(m, rr, ii)?,
                im: subps(m, ir, ri)?,
            }
        } else {
            Block {
                re: subps(m, rr, ii)?,
                im: addps(m, ir, ri)?,
            }
        };
        Ok((value, ii))
    }

    fn radix4(
        self,
        cpu: &mut CpuAbi,
        mem: &Guest,
        [a, b, c, d]: [Block; 4],
        table: u32,
        first: bool,
    ) -> Result<[Block; 4], Error> {
        let m = &mut cpu.mxcsr;
        // The table stores the first, second and third powers in order.
        // The bit-reversed input has the second power's data in block B.
        let (c, _) = self.rotate(m, c, Block::read(mem, table)?, first)?;
        let (d, _) = self.rotate(m, d, Block::read(mem, table.wrapping_add(64))?, first)?;
        let (b, _) = self.rotate(m, b, Block::read(mem, table.wrapping_add(32))?, first)?;
        let odd = d.add(m, c)?;
        let delta = c.sub(m, d)?;
        let even = b.add(m, a)?;
        let base = a.sub(m, b)?;
        let y0 = odd.add(m, even)?;
        let y2 = even.sub(m, odd)?;
        let plus = Block {
            re: addps(m, base.re, delta.im)?,
            im: subps(m, base.im, delta.re)?,
        };
        let minus = Block {
            re: subps(m, base.re, delta.im)?,
            im: addps(m, base.im, delta.re)?,
        };
        let (y1, y3) = if self.inverse {
            (minus, plus)
        } else {
            (plus, minus)
        };
        cpu.xmm = if first {
            [delta.re, delta.im, y1.im, y2.im, y1.re, y0.im, y2.re, y3.im]
        } else {
            [delta.re, delta.im, y2.re, y2.im, y1.im, y3.im, y1.re, y3.re]
        }
        .map(u128::to_le_bytes);
        Ok([y0, y1, y2, y3])
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, Error> {
        let sp = cpu.esp;
        for (i, value) in [cpu.ebx, cpu.esi, cpu.edi, cpu.ebp].into_iter().enumerate() {
            mem.set_u32(sp.wrapping_sub(4 * (i as u32 + 1)), value)?;
        }
        let arg = |offset| mem.u32(sp.wrapping_add(offset));
        let input = arg(4)?;
        let (out, n, table, mut order, interleave) = if self.gather {
            (arg(8)?, arg(12)?, arg(16)?, arg(20)?, true)
        } else {
            (input, arg(8)?, arg(12)?, 0, arg(20)? == 1)
        };
        let work = if out & 15 != 0 || (self.gather && input == out) {
            arg(if self.gather { 24 } else { 16 })?
        } else {
            out
        };
        let local = sp.wrapping_sub(20);
        if self.gather {
            mem.set_u32(local, out)?;
            if work != out {
                mem.set_u32(sp.wrapping_add(8), work)?;
            }
            cpu.ecx = input.wrapping_add(n.wrapping_mul(4));
            cpu.edx = input.wrapping_add(n.wrapping_mul(6));
        } else {
            mem.set_u32(local, work)?;
        }
        // Odd log2 sizes start at eight points, even sizes at sixteen.
        let len = if n & 0xaaaa_aaaa != 0 { 8 } else { 16 };
        if !self.gather {
            cpu.edx = if len == 8 { ROOTS_8 } else { table };
        }
        cpu.eax = n / len;
        let mask = mem.u128(if self.inverse {
            0x0046_5370
        } else {
            0x0046_5360
        })?;
        let mut dst = work;
        let mut src = input;
        let mut groups = 0;
        loop {
            let mut next = |m: &mut u32| -> Result<Block, Error> {
                if self.gather {
                    let offset = mem.u32(order)?.wrapping_mul(4);
                    order = order.wrapping_add(4);
                    let stride = n.wrapping_mul(2);
                    quartet(
                        mem,
                        m,
                        mask,
                        input.wrapping_add(offset),
                        [0, stride, stride.wrapping_mul(2), stride.wrapping_mul(3)],
                    )
                } else {
                    let data = src;
                    src = src.wrapping_add(32);
                    quartet(mem, m, mask, data, [0, 16, 8, 24])
                }
            };
            let a = next(&mut cpu.mxcsr)?;
            let b = next(&mut cpu.mxcsr)?;
            if len == 8 {
                let (b, ii) = self.rotate(&mut cpu.mxcsr, b, Block::read(mem, ROOTS_8)?, true)?;
                let lo = a.add(&mut cpu.mxcsr, b)?;
                let hi = a.sub(&mut cpu.mxcsr, b)?;
                lo.write(mem, dst)?;
                hi.write(mem, dst.wrapping_add(32))?;
                cpu.xmm[..6]
                    .copy_from_slice(&[hi.im, hi.re, b.re, b.im, lo.im, ii].map(u128::to_le_bytes));
            } else {
                let c = next(&mut cpu.mxcsr)?;
                let d = next(&mut cpu.mxcsr)?;
                let y = self.radix4(cpu, mem, [a, b, c, d], table, true)?;
                for (i, block) in y.into_iter().enumerate() {
                    block.write(mem, dst.wrapping_add(i as u32 * 32))?;
                }
            }
            dst = dst.wrapping_add(len * 8);
            groups += 1;
            let done = if self.gather {
                mem.u32(order)? as i32 <= 0
            } else {
                groups >= cpu.eax
            };
            if done {
                break;
            }
        }

        self.combine(cpu, mem, work, table, len)?;
        write_output(cpu, mem, work, out, n, interleave)?;

        // The common cdecl epilogue's ADD ESP,4 defines all six flags.
        let (end, carry) = local.overflowing_add(4);
        let parity = (end as u8).count_ones() % 2 == 0;
        let overflow = ((local ^ end) & (4 ^ end)) >> 31;
        cpu.eflags = (cpu.eflags & !0x8d5)
            | u32::from(carry)
            | (u32::from(parity) << 2)
            | ((local ^ end) & 16)
            | (u32::from(end == 0) << 6)
            | ((end >> 31) << 7)
            | (overflow << 11);
        cpu.eflags_defined |= 0x8d5;
        Ok(mem.ret(cpu, 0)?)
    }

    fn combine(
        self,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
        work: u32,
        table: u32,
        mut len: u32,
    ) -> Result<(), Error> {
        // The XHV long transforms have at most three further radix-4
        // stages. Each table is reused across all groups at its stage.
        let mut roots = if len == 8 {
            table
        } else {
            table.wrapping_add(96)
        };
        for _ in 0..3 {
            if cpu.eax < 4 {
                break;
            }
            cpu.eax /= 4;
            let stride = len * 8;
            let mut base = work;
            for _ in 0..cpu.eax {
                cpu.edx = roots;
                for j in 0..len / 4 {
                    let p = base.wrapping_add(32 * j);
                    let [a, b, c, d] = [0, 1, 2, 3].map(|i| p.wrapping_add(i * stride));
                    let x = [
                        Block::read(mem, a)?,
                        Block::read(mem, b)?,
                        Block::read(mem, c)?,
                        Block::read(mem, d)?,
                    ];
                    let roots_at = cpu.edx;
                    let y = self.radix4(cpu, mem, x, roots_at, false)?;
                    for (addr, value) in [a, b, c, d].into_iter().zip(y) {
                        value.write(mem, addr)?;
                    }
                    cpu.edx = cpu.edx.wrapping_add(96);
                }
                base = base.wrapping_add(4 * stride);
            }
            cpu.ecx = 0;
            roots = cpu.edx;
            len *= 4;
        }

        Ok(())
    }
}

// The in-place driver can consume split output directly. The others
// need the two halves of each block zipped back into complex pairs.
fn write_output(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    work: u32,
    out: u32,
    n: u32,
    interleave: bool,
) -> Result<(), GuestFault> {
    if interleave {
        for i in 0..n.div_ceil(8).max(1) {
            for slot in [0, 4] {
                let offset = (64u32.wrapping_mul(i)).wrapping_add(8 * slot);
                let block = Block::read(mem, work.wrapping_add(offset))?;
                let [lo, hi] = block.interleaved();
                let addr = out.wrapping_add(offset);
                mem.set_u128(addr, lo)?;
                mem.set_u128(addr.wrapping_add(16), hi)?;
                let r = slot as usize;
                cpu.xmm[r..r + 3].copy_from_slice(&[lo, hi, block.im].map(u128::to_le_bytes));
            }
        }
    } else if out != work {
        cpu.eax = n.wrapping_mul(2);
        for i in 0..cpu.eax.div_ceil(4).max(1) {
            let offset = 16u32.wrapping_mul(i);
            let bytes = mem.read::<16>(work.wrapping_add(offset))?;
            mem.write(out.wrapping_add(offset), bytes)?;
            if out & 7 == 0 {
                cpu.xmm[0] = bytes;
            } else {
                cpu.xmm[0][..8].copy_from_slice(&bytes[4..12]);
                cpu.ecx = u32::from_le_bytes(bytes[12..].try_into().unwrap());
            }
        }
    }

    Ok(())
}
