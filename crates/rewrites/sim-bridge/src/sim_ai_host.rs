//! The AI's host over guest memory (docs/rewrites/sim-ai/ai-port-plan.md, "How `x::` is bound"): the
//! [`sim_ai::x::Host`] a port reaches the guest through.
//!
//! A callout is one awaited guest call ([`crate::callouts`]). The arguments are `Args`: the
//! registers `eax` to `edi`, the stack words (all eight are pushed; a callee that takes fewer reads
//! the lowest, and the stack is put back after the call whatever the callee pops) and `xmm0`. A
//! pointer argument is a `Mem` block: the host writes its words in a [`Scratch`] below the entry's
//! `ESP`, passes the address in the block's slot, and reads the words back when the callee returns.
//! `ebp` is not a register a guest call sets; a callout that needs it is a named crash.
//!
//! `read_mem` and `write_mem` are the guest's memory at a pointer an entry received.

use guest_layout::entry::{Cx, GuestCall};
use guest_layout::{Mem, MemMut};
use sim_ai::entry::{Args, MEMS, Ret, Slot};
use sim_ai::x::{Host, HostFuture, Stores};

use crate::callouts::{Scratch, call};

/// The `after` hooks of `265d30` that a Rust caller of the port also runs: `(memory, actor, reference,
/// score) -> score`. A feature sets it when it builds (`h1_ai_control` adds the Halo 1 preference
/// bonus); with none set, a Rust call returns the port's score.
pub type TargetScoreAfter = fn(&dyn guest_layout::memory::GuestMemory, u32, u32, f32) -> f32;

/// The registered [`TargetScoreAfter`].
pub static TARGET_SCORE_AFTER: std::sync::OnceLock<TargetScoreAfter> = std::sync::OnceLock::new();

/// The host of one AI entry: the entry's [`Cx`].
pub struct GuestHost {
    cx: Cx,
}

impl GuestHost {
    pub fn new(cx: Cx) -> Self {
        Self { cx }
    }
}

/// The bytes a block of `words` takes in scratch, each block on a 16-byte boundary.
fn block_bytes(len: u16) -> u32 {
    (u32::from(len) * 4).next_multiple_of(16)
}

/// The `f32` a callee's `st(0)` holds: the 80-bit register (64-bit significand, then sign and exponent),
/// rounded to nearest even as `fstp dword` does.
pub fn f32_from_f80(v: [u8; 10]) -> f32 {
    let mant = u64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]);
    let se = u16::from_le_bytes([v[8], v[9]]);
    let neg = se & 0x8000 != 0;
    let exp = i32::from(se & 0x7fff);
    let sign = if neg { 0x8000_0000u32 } else { 0 };
    if exp == 0 && mant == 0 {
        return f32::from_bits(sign);
    }
    if exp == 0x7fff {
        return if mant << 1 == 0 { f32::from_bits(sign | 0x7f80_0000) } else { f32::from_bits(sign | 0x7fc0_0000) };
    }
    let e = exp - 16383;
    if (-126..=127).contains(&e) && mant >> 63 == 1 {
        // 24 significant bits kept of 64: round to nearest even on the 40 below.
        let keep = mant >> 40;
        let rest = mant & ((1u64 << 40) - 1);
        let half = 1u64 << 39;
        let mut q = keep;
        if rest > half || (rest == half && keep & 1 == 1) {
            q += 1;
        }
        let mut e = e;
        if q == 1 << 24 {
            q >>= 1;
            e += 1;
        }
        if e > 127 {
            return f32::from_bits(sign | 0x7f80_0000);
        }
        return f32::from_bits(sign | (((e + 127) as u32) << 23) | (q as u32 & 0x7f_ffff));
    }
    // Out of the normal range: through f64, which is exact for the exponent range retail uses.
    let m = mant as f64 * 2f64.powi(e - 63);
    (if neg { -m } else { m }) as f32
}

/// Puts the stores where the guest sees them: the AI's dirty slots and blocks, the objects' dirty
/// slots and the shared random stream's word. Only the objects' dirty slots are written, so the
/// pages of the bodies the port left alone stay unwritten for the next entry
/// ([`crate::object_writes`]).
pub fn put_stores(cx: &Cx, st: &mut Stores<'_>, what: &str) {
    cx.write(|mem| {
        st.ai.scatter(&mut *mem).unwrap_or_else(|e| panic!("{what}: scatter the AI: {e:?}"));
        if st.objects.is_dirty() {
            st.objects
                .scatter_slots_at(&mut *mem, &st.objects.dirty_slots(), "sim-ai callout")
                .unwrap_or_else(|e| panic!("{what}: scatter the objects: {e:?}"));
            st.objects.clear_dirty();
        }
        engine::players_seam::scatter_seed(st.rng, mem).unwrap_or_else(|e| panic!("{what}: scatter the stream: {e:?}"));
    });
}

/// Reads back what the callee wrote: the AI's arrays and blocks, the objects and the stream. The
/// objects are read in place over the entries' write watch ([`crate::object_writes::sync`]), the
/// callee's allocations and frees included: a body on a page the callee left alone is kept when the
/// table was read at the watch's last drain, and compared otherwise.
pub fn take_stores(cx: &Cx, st: &mut Stores<'_>, what: &str) {
    cx.write(|mem| {
        crate::object_writes::sync(&mut *mem, st.objects);
        let mem: &dyn guest_layout::memory::GuestMemory = &*mem;
        st.ai.refresh(mem).unwrap_or_else(|e| panic!("{what}: refresh the AI: {e:?}"));
        *st.rng = engine::players_seam::read_seed(mem).unwrap_or_else(|e| panic!("{what}: read the stream: {e:?}"));
    });
}

impl Host for GuestHost {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, mut st: Stores<'a>) -> HostFuture<'a> {
        Box::pin(async move {
            assert_eq!(args.regs[6], 0, "sim-ai: callout {addr:#x} needs ebp, which a guest call does not set");
            // Each guest function a port calls is a counter of its own (`sim_ai_callout_<addr>`), the
            // stores put and taken around it included; the moves alone are the `sim-ai callout stores` seam.
            let _timed = engine::store_stats::callout_at("sim_ai_callout_", addr).time();
            let what = format!("sim-ai callout {addr:#x}");
            let total: u32 = args.mem.iter().flatten().map(|m| block_bytes(m.words.len() as u16)).sum();
            let scratch = Scratch::new(&self.cx, total);
            let mut regs = args.regs;
            let mut stack = args.stack;
            let mut at = [0u32; MEMS];
            let mut next = 0;
            for (i, m) in args.mem.iter().enumerate() {
                let Some(m) = m else { continue };
                at[i] = scratch.at(next);
                next += block_bytes(m.words.len() as u16);
                match m.at {
                    Slot::Reg(r) => regs[r as usize] = at[i],
                    Slot::Stack(s) => stack[usize::from(s)] = at[i],
                }
            }
            self.cx.write(|mem| {
                for (i, m) in args.mem.iter().enumerate() {
                    let Some(m) = m else { continue };
                    let bytes: Vec<u8> = m.words.iter().flat_map(|w| w.to_le_bytes()).collect();
                    mem.write_bytes(at[i], &bytes).unwrap_or_else(|e| panic!("{what}: scratch write: {e:?}"));
                }
            });
            let mut g = GuestCall::new(addr)
                .eax(regs[0])
                .ecx(regs[1])
                .edx(regs[2])
                .ebx(regs[3])
                .esi(regs[4])
                .edi(regs[5])
                .args(stack);
            if args.xmm0 != 0 {
                g = g.xmm0(u128::from(args.xmm0));
            }
            let stores = engine::seam_static!("sim-ai callout stores", "write", "");
            {
                let _moving = stores.time();
                put_stores(&self.cx, &mut st, &what);
            }
            let r = call(&self.cx, &what, scratch.below(g)).await;
            {
                let _moving = stores.time();
                take_stores(&self.cx, &mut st, &what);
            }
            self.cx.read(|mem| {
                for (i, m) in args.mem.iter_mut().enumerate() {
                    let Some(m) = m else { continue };
                    let mut bytes = vec![0u8; m.words.len() * 4];
                    mem.read_bytes(at[i], &mut bytes).unwrap_or_else(|e| panic!("{what}: scratch read: {e:?}"));
                    for (w, c) in m.words.iter_mut().zip(bytes.chunks_exact(4)) {
                        *w = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                    }
                }
            });
            let float = match r.st0 {
                Some(v) => f32_from_f80(v),
                None => f32::from_bits(r.xmm0 as u32),
            };
            Ret { eax: r.eax, float }
        })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        self.cx.read(|m| m.read_bytes(addr, out)).unwrap_or_else(|e| panic!("sim-ai: guest read at {addr:#x}: {e:?}"));
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write_bytes(addr, bytes)).unwrap_or_else(|e| panic!("sim-ai: guest write at {addr:#x}: {e:?}"));
    }

    fn target_score_after(&mut self, actor: u32, reference: u32, score: f32) -> f32 {
        match TARGET_SCORE_AFTER.get() {
            Some(after) => self.cx.read(|m| after(m, actor, reference, score)),
            None => score,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f80(v: f64) -> [u8; 10] {
        let bits = v.to_bits();
        let sign = (bits >> 63) as u16;
        let exp = ((bits >> 52) & 0x7ff) as i32;
        let frac = bits & ((1 << 52) - 1);
        if exp == 0 && frac == 0 {
            let mut o = [0u8; 10];
            o[9] = (sign << 7) as u8;
            return o;
        }
        let mant = (1u64 << 63) | (frac << 11);
        let e = (exp - 1023 + 16383) as u16 | (sign << 15);
        let mut o = [0u8; 10];
        o[..8].copy_from_slice(&mant.to_le_bytes());
        o[8..].copy_from_slice(&e.to_le_bytes());
        o
    }

    #[test]
    fn st0_rounds_to_the_f32_fstp_stores() {
        for v in [0.0f64, 1.0, -1.0, 0.1, 3.5, -123.456, 1.0e-3, 65536.0, 1.0 / 3.0] {
            assert_eq!(f32_from_f80(f80(v)), v as f32, "{v}");
        }
    }
}
