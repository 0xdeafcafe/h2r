//! `SIM_MOPP_BOX` `0x2ff8b0`: the integer MOPP box interpreter, answered
//! standalone for every caller (the setup `0x00300150`'s, the wrapper
//! `0x002fff90`'s and its own recursive calls). The body replays the
//! bytecode handler for handler, register and stack effect for effect;
//! the low-side subtree of a two-child branch runs as a call transfer
//! resumed at the retail site, and the array's grow `0x002d91d0` is a
//! guest call. The decoded tree the world holds validates the program
//! and versions its bytes; a program the interpreter would trap or
//! assert on is `unimplemented!` by name.
use crate::bsp::Read;
use crate::glue::{Memory, add_flags, inc_flags, pop, push, ret, sub_flags};
use sim_collision::mopp::HEADER_BYTES;
use crate::preflight::CollisionMemory;
use sim_collision::{Bail, CollisionWorld, Entry};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, GuestFault, TransferAbi};

/// The hkArray grow.
const GROW: u32 = 0x002d_91d0;

/// The retail PC after each call the walk makes: the sites the hook
/// resumes at.
pub const SITES: &[u32] = &[
    RESUME_SPLIT,
    RESUME_TWO_PLANE,
    RESUME_ONE_PLANE,
    RESUME_WIDE,
    AFTER_GROW,
];
/// After the two-plane diagonal split's low-side call (`add ebx, edi`).
const RESUME_SPLIT: u32 = 0x002f_fa7e;
/// After the axis two-plane split's low-side call.
const RESUME_TWO_PLANE: u32 = 0x002f_fac2;
/// After the one-plane split's low-side call.
const RESUME_ONE_PLANE: u32 = 0x002f_faf9;
/// After the wide split's low-side call.
const RESUME_WIDE: u32 = 0x002f_fb6e;
/// After the array grow (`add esp, 8`).
const AFTER_GROW: u32 = 0x002f_fe82;

/// The opcode to handler-case byte table, at `0x2fff20` in the image.
const CASE: [u8; 0x6c] = [
    0x00, 0x01, 0x01, 0x01, 0x01, 0x02, 0x03, 0x04, 0x1f, 0x05, 0x06, 0x07,
    0x1f, 0x1f, 0x1f, 0x1f, 0x08, 0x08, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
    0x0e, 0x0f, 0x10, 0x11, 0x12, 0x1f, 0x1f, 0x1f, 0x13, 0x13, 0x13, 0x14,
    0x14, 0x14, 0x15, 0x15, 0x15, 0x16, 0x16, 0x16, 0x1f, 0x1f, 0x1f, 0x1f,
    0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17,
    0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17,
    0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x18, 0x19, 0x1a, 0x1b,
    0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f,
    0x1c, 0x1c, 0x1c, 0x1c, 0x1d, 0x1d, 0x1d, 0x1d, 0x1e, 0x1e, 0x1e, 0x1e,
];

/// How one handler ends: fall to the back-edge, return a frame, or call.
enum Next {
    BackEdge,
    Call(TransferAbi),
}

/// The interpreter state as the handlers read it: `L` at +0, +4, +8, `H`
/// at +0x10, +0x14, +0x18, the offsets at +0x20, +0x24, +0x28, the key
/// offset at +0x2c, the scale at +0x30 and the bits at +0x34.
struct Frame<'a> {
    c: &'a mut CpuAbi,
    bytecode: &'a [u8],
    /// Guest address of bytecode byte 0 (the root program pointer).
    base: u32,
}

impl Frame<'_> {
    fn byte(&self, _g: &impl Memory, pc: u32) -> Result<u32, GuestFault> {
        let offset = pc.wrapping_sub(self.base) as usize;
        let Some(&b) = self.bytecode.get(offset) else {
            return Err(GuestFault {
                addr: pc,
                len: 1,
                access: Access::Read,
                reason: FaultReason::Unmapped,
            });
        };
        Ok(u32::from(b))
    }

    fn be(&self, g: &impl Memory, pc: u32, n: u32) -> Result<u32, GuestFault> {
        let mut v = self.byte(g, pc)?;
        for k in 1..n {
            v = (v << 8) | self.byte(g, pc + k)?;
        }
        Ok(v)
    }

    fn u32(&self, g: &impl Memory, a: u32) -> Result<u32, GuestFault> {
        g.u32(a)
    }

    /// `rep movsd`: the 14-word state copy homing ESI to the frame block. A copy
    /// leaves ECX zero and EDI past the block (`mov ecx, 0Eh; rep movsd`); when
    /// ESI is already home the registers are untouched.
    fn rehome(&mut self, g: &mut impl Memory) -> Result<(), GuestFault> {
        let block = self.c.esp.wrapping_add(0x10);
        if self.c.esi != block {
            for k in 0..14u32 {
                let w = self.u32(g, self.c.esi + 4 * k)?;
                g.set_u32(block + 4 * k, w)?;
            }
            self.c.ecx = 0;
            self.c.edi = block.wrapping_add(0x38);
            self.c.esi = block;
        }
        Ok(())
    }

    /// The dispatch at `0x2ffdc4`: opcode in ECX, the case byte in EAX.
    fn dispatch(&mut self, g: &mut impl Memory) -> Result<Next, GuestFault> {
        let op = self.byte(g, self.c.ebx)?;
        self.c.ecx = op;
        sub_flags(self.c, op, 0x6b, 32);
        if op > 0x6b {
            unimplemented!("collision: mopp_box_walk: opcode {op:#x} at {:#x}", self.c.ebx);
        }
        self.c.eax = u32::from(CASE[op as usize]);
        self.handler(g, op)
    }

    fn handler(&mut self, g: &mut impl Memory, op: u32) -> Result<Next, GuestFault> {
        let case = CASE[op as usize];
        match case {
            0x00 => self.end_frame(g),
            // 0x01..0x04: `shl eax, cl` with cl the opcode.
            0x01 => self.rescale(g, op),
            // 0x05..0x07: the forward jumps.
            0x02 => {
                let v = self.byte(g, self.c.ebx + 1)?;
                self.c.eax = v;
                self.c.ebx = self.c.ebx.wrapping_add(v).wrapping_add(2);
                Ok(Next::BackEdge)
            }
            0x03 => {
                let hi = self.byte(g, self.c.ebx + 1)?;
                let lo = self.byte(g, self.c.ebx + 2)?;
                self.c.ecx = hi << 8;
                self.c.edx = lo.wrapping_add(self.c.ebx);
                self.c.ebx = self.c.edx.wrapping_add(hi << 8).wrapping_add(3);
                Ok(Next::BackEdge)
            }
            0x04 => {
                let b1 = self.byte(g, self.c.ebx + 1)?;
                let b2 = self.byte(g, self.c.ebx + 2)?;
                let b3 = self.byte(g, self.c.ebx + 3)?;
                self.c.eax = ((b1 << 8) | b2) << 8;
                self.c.ecx = b2;
                self.c.edx = b3.wrapping_add(self.c.ebx);
                self.c.ebx = self.c.edx.wrapping_add((b1 << 16) | (b2 << 8)).wrapping_add(4);
                Ok(Next::BackEdge)
            }
            // 0x09..0x0b: the key offset, added (one, two bytes) or set (four).
            0x05 => {
                self.c.eax = self.byte(g, self.c.ebx + 1)?;
                self.c.edx = self.c.esp.wrapping_add(0x10);
                self.rehome(g)?;
                let at = self.c.esp.wrapping_add(0x3c);
                g.set_u32(at, self.u32(g, at)?.wrapping_add(self.c.eax))?;
                self.c.ebx += 2;
                Ok(Next::BackEdge)
            }
            0x06 => {
                let b1 = self.byte(g, self.c.ebx + 1)?;
                let b2 = self.byte(g, self.c.ebx + 2)?;
                self.c.eax = (b1 << 8) | b2;
                self.c.ecx = b2;
                self.c.edx = self.c.esp.wrapping_add(0x10);
                self.rehome(g)?;
                let at = self.c.esp.wrapping_add(0x3c);
                g.set_u32(at, self.u32(g, at)?.wrapping_add(self.c.eax))?;
                self.c.ebx += 3;
                Ok(Next::BackEdge)
            }
            0x07 => {
                self.c.eax = self.be(g, self.c.ebx + 1, 4)?;
                self.c.ecx = self.byte(g, self.c.ebx + 4)?;
                self.c.edx = self.c.esp.wrapping_add(0x10);
                self.rehome(g)?;
                g.set_u32(self.c.esp.wrapping_add(0x3c), self.c.eax)?;
                self.c.ebx += 5;
                Ok(Next::BackEdge)
            }
            // 0x10..0x12.
            0x08 => self.axis_split(g, op - 0x10),
            // 0x13..0x1c.
            0x09..=0x12 => self.diagonal(g, op),
            0x13 => self.one_plane(g, op - 0x20),
            0x14 => self.wide_split(g, op - 0x23),
            0x15 => self.bounds(g, op - 0x26),
            0x16 => self.full_bounds(g, op - 0x29),
            0x17 => {
                // 0x30..0x53: the one-byte-key terminals.
                self.c.ecx = op.wrapping_add(0xffff_ffd0);
                self.terminal(g)
            }
            0x18 => {
                self.c.ecx = self.byte(g, self.c.ebx + 1)?;
                self.terminal(g)
            }
            0x19 => {
                let b1 = self.byte(g, self.c.ebx + 1)?;
                let b2 = self.byte(g, self.c.ebx + 2)?;
                self.c.ecx = (b1 << 8) | b2;
                self.c.edx = b2;
                self.terminal(g)
            }
            0x1a => {
                let b1 = self.byte(g, self.c.ebx + 1)?;
                let b2 = self.byte(g, self.c.ebx + 2)?;
                let b3 = self.byte(g, self.c.ebx + 3)?;
                self.c.ecx = (((b1 << 8) | b2) << 8) | b3;
                self.c.eax = b2;
                self.c.edx = b3;
                self.terminal(g)
            }
            0x1b => {
                let b1 = self.byte(g, self.c.ebx + 1)?;
                let b2 = self.byte(g, self.c.ebx + 2)?;
                let b3 = self.byte(g, self.c.ebx + 3)?;
                let b4 = self.byte(g, self.c.ebx + 4)?;
                self.c.ecx = ((((b1 << 8) | b2) << 8) | b3) << 8 | b4;
                self.c.eax = b4;
                self.c.edx = b3;
                self.terminal(g)
            }
            0x1c => {
                self.c.eax = self.byte(g, self.c.ebx + 1)?;
                self.c.ebx += 2;
                self.property(g, self.c.esp + 4 * op - 0x13c)
            }
            0x1d => {
                let b1 = self.byte(g, self.c.ebx + 1)?;
                let b2 = self.byte(g, self.c.ebx + 2)?;
                self.c.eax = (b1 << 8) | b2;
                self.c.edx = b2;
                self.c.ebx += 3;
                self.property(g, self.c.esp + 4 * op - 0x14c)
            }
            0x1e => {
                self.c.eax = self.be(g, self.c.ebx + 1, 4)?;
                self.c.edx = self.byte(g, self.c.ebx + 4)?;
                self.c.ebx += 5;
                self.property(g, self.c.esp + 4 * op - 0x15c)
            }
            _ => unimplemented!("collision: mopp_box_walk: opcode {op:#x} at {:#x}", self.c.ebx),
        }
    }

    /// The property-0 write and the `0x2ffda5` state re-home.
    fn property(&mut self, g: &mut impl Memory, at: u32) -> Result<Next, GuestFault> {
        g.set_u32(at, self.c.eax)?;
        self.c.eax = self.u32(g, self.c.esp.wrapping_add(0x44))?;
        // `lea ecx, [esp+10h]` before the `cmp esi, ecx`; a copy then zeroes it.
        self.c.ecx = self.c.esp.wrapping_add(0x10);
        self.rehome(g)?;
        g.set_u32(self.c.esp.wrapping_add(0x44), self.c.eax)?;
        Ok(Next::BackEdge)
    }

    /// The rescale (0x01..0x04): the child state lands in the frame block.
    fn rescale(&mut self, g: &mut impl Memory, k: u32) -> Result<Next, GuestFault> {
        let (ebx, esi, ebp) = (self.c.ebx, self.c.esi, self.c.ebp);
        let offset_x = self.byte(g, ebx + 1)?.wrapping_add(self.u32(g, esi + 0x20)?) << k;
        g.set_u32(self.c.esp + 0x30, offset_x)?;
        let edx = self.byte(g, ebx + 2)?.wrapping_add(self.u32(g, esi + 0x24)?) << k;
        g.set_u32(self.c.esp + 0x34, edx)?;
        let offset_z = self.byte(g, ebx + 3)?.wrapping_add(self.u32(g, esi + 0x28)?) << k;
        g.set_u32(self.c.esp + 0x38, offset_z)?;
        let scale = self.u32(g, esi + 0x30)?.wrapping_add(k);
        g.set_u32(self.c.esp + 0x40, scale)?;
        let cl = 0x10u32.wrapping_sub(scale);
        let sar = |v: u32| (v as i32) >> (cl & 31);
        g.set_u32(self.c.esp + 0x20, (sar(self.u32(g, ebp + 0x20)?) as u32).wrapping_sub(offset_x))?;
        g.set_u32(self.c.esp + 0x24, (sar(self.u32(g, ebp + 0x24)?) as u32).wrapping_sub(edx))?;
        g.set_u32(self.c.esp + 0x28, (sar(self.u32(g, ebp + 0x28)?) as u32).wrapping_sub(offset_z))?;
        g.set_u32(self.c.esp + 0x10, (sar(self.u32(g, ebp + 0x10)?) as u32).wrapping_add(1).wrapping_sub(offset_x))?;
        g.set_u32(self.c.esp + 0x14, (sar(self.u32(g, ebp + 0x14)?) as u32).wrapping_add(1).wrapping_sub(edx))?;
        g.set_u32(self.c.esp + 0x18, (sar(self.u32(g, ebp + 0x18)?) as u32).wrapping_add(1).wrapping_sub(offset_z))?;
        let eax = self.u32(g, esi + 0x34)?;
        g.set_u32(self.c.esp + 0x44, eax)?;
        let ecx = self.u32(g, esi + 0x2c)?;
        g.set_u32(self.c.esp + 0x3c, ecx)?;
        self.c.eax = eax;
        self.c.ecx = ecx;
        self.c.edx = edx;
        self.c.edi = (sar(self.u32(g, ebp + 0x10)?) as u32)
            .wrapping_add(1)
            .wrapping_sub(offset_x);
        self.c.esi = self.c.esp.wrapping_add(0x10);
        self.c.ebx += 4;
        Ok(Next::BackEdge)
    }

    /// The two-plane compare the axis and diagonal handlers share
    /// (`0x2ffa52`): (lower, upper) against (low_max, high_min).
    fn two_plane(
        &mut self,
        g: &mut impl Memory,
        lower: u32,
        upper: u32,
        low_max: u32,
        high_min: u32,
    ) -> Result<Next, GuestFault> {
        self.c.ecx = lower;
        self.c.eax = upper;
        self.c.edi = low_max;
        self.c.edx = high_min;
        self.c.ebx += 4;
        sub_flags(self.c, lower, low_max, 32);
        if (lower as i32) > (low_max as i32) {
            // High or both: the skip byte selects.
            sub_flags(self.c, upper, high_min, 32);
            self.c.edi = self.byte(g, self.c.ebx - 1)?;
            if (upper as i32) < (high_min as i32) {
                push(self.c, g, self.c.ebx)?;
                push(self.c, g, self.c.esi)?;
                self.c.ecx = self.c.ebp;
                return call(self.c, g, guest_layout::points::SIM_MOPP_BOX.base, RESUME_SPLIT);
            }
            self.c.ebx = self.c.ebx.wrapping_add(self.c.edi);
            return Ok(Next::BackEdge);
        }
        sub_flags(self.c, upper, high_min, 32);
        if (upper as i32) >= (high_min as i32) {
            return self.end_frame(g);
        }
        Ok(Next::BackEdge)
    }

    /// 0x10..0x12: the axis two-plane split.
    fn axis_split(&mut self, g: &mut impl Memory, a: u32) -> Result<Next, GuestFault> {
        let high_min = self.byte(g, self.c.ebx + 2)?;
        let low_max = self.byte(g, self.c.ebx + 1)?;
        let upper = self.u32(g, self.c.esi + 0x10 + 4 * a)?;
        let lower = self.u32(g, self.c.esi + 4 * a)?;
        self.c.eax = high_min;
        self.c.edx = low_max;
        self.c.edi = upper;
        self.c.ebx += 4;
        sub_flags(self.c, lower, high_min, 32);
        if (lower as i32) > (high_min as i32) {
            let skip = self.byte(g, self.c.ebx - 1)?;
            self.c.eax = skip;
            self.c.ebx = self.c.ebx.wrapping_add(skip);
            sub_flags(self.c, upper, low_max, 32);
            if (upper as i32) >= (low_max as i32) {
                return Ok(Next::BackEdge);
            }
            let first = self.c.ebx.wrapping_sub(skip);
            self.c.ecx = first;
            push(self.c, g, first)?;
            push(self.c, g, self.c.esi)?;
            self.c.ecx = self.c.ebp;
            return call(self.c, g, guest_layout::points::SIM_MOPP_BOX.base, RESUME_TWO_PLANE);
        }
        sub_flags(self.c, upper, low_max, 32);
        if (upper as i32) >= (low_max as i32) {
            return self.end_frame(g);
        }
        Ok(Next::BackEdge)
    }

    /// 0x13..0x1c: the diagonal two-plane splits and their masks.
    fn diagonal(&mut self, g: &mut impl Memory, op: u32) -> Result<Next, GuestFault> {
        let b1 = self.byte(g, self.c.ebx + 1)?;
        let b2 = self.byte(g, self.c.ebx + 2)?;
        let (lower, upper, low_max, high_min) = match op {
            0x13 => {
                let h = self.u32(g, self.c.esi + 0x18)?.wrapping_add(self.u32(g, self.c.esi + 0x14)?);
                let l = self.u32(g, self.c.esi + 0x8)?.wrapping_add(self.u32(g, self.c.esi + 0x4)?);
                (l, h, 2 * b2, 2 * b1)
            }
            0x14 => {
                let h = self.u32(g, self.c.esi + 0x14)?.wrapping_sub(self.u32(g, self.c.esi + 0x8)?);
                let l = self.u32(g, self.c.esi + 0x4)?.wrapping_sub(self.u32(g, self.c.esi + 0x18)?);
                (l, h, (2 * b2).wrapping_sub(0xff), (2 * b1).wrapping_sub(0xff))
            }
            0x15 => {
                let h = self.u32(g, self.c.esi + 0x18)?.wrapping_add(self.u32(g, self.c.esi + 0x10)?);
                let l = self.u32(g, self.c.esi + 0x8)?.wrapping_add(self.u32(g, self.c.esi)?);
                (l, h, 2 * b2, 2 * b1)
            }
            0x16 => {
                let h = self.u32(g, self.c.esi + 0x10)?.wrapping_sub(self.u32(g, self.c.esi + 0x8)?);
                let l = self.u32(g, self.c.esi)?.wrapping_sub(self.u32(g, self.c.esi + 0x18)?);
                (l, h, (2 * b2).wrapping_sub(0xff), (2 * b1).wrapping_sub(0xff))
            }
            0x17 => {
                let h = self.u32(g, self.c.esi + 0x14)?.wrapping_add(self.u32(g, self.c.esi + 0x10)?);
                let l = self.u32(g, self.c.esi + 0x4)?.wrapping_add(self.u32(g, self.c.esi)?);
                (l, h, 2 * b2, 2 * b1)
            }
            0x18 => {
                let h = self.u32(g, self.c.esi + 0x10)?.wrapping_sub(self.u32(g, self.c.esi + 0x4)?);
                let l = self.u32(g, self.c.esi)?.wrapping_sub(self.u32(g, self.c.esi + 0x14)?);
                (l, h, (2 * b2).wrapping_sub(0xff), (2 * b1).wrapping_sub(0xff))
            }
            0x19 => {
                let h = self.u32(g, self.c.esi + 0x18)?
                    .wrapping_add(self.u32(g, self.c.esi + 0x14)?)
                    .wrapping_add(self.u32(g, self.c.esi + 0x10)?);
                let l = self.u32(g, self.c.esi + 0x8)?
                    .wrapping_add(self.u32(g, self.c.esi + 0x4)?)
                    .wrapping_add(self.u32(g, self.c.esi)?);
                (l, h, 3 * b2, 3 * b1)
            }
            0x1a => {
                let h = self.u32(g, self.c.esi + 0x14)?
                    .wrapping_sub(self.u32(g, self.c.esi + 0x8)?)
                    .wrapping_add(self.u32(g, self.c.esi + 0x10)?);
                let l = self.u32(g, self.c.esi + 0x4)?
                    .wrapping_sub(self.u32(g, self.c.esi + 0x18)?)
                    .wrapping_add(self.u32(g, self.c.esi)?);
                (l, h, (3 * b2).wrapping_sub(0xff), (3 * b1).wrapping_sub(0xff))
            }
            0x1b => {
                let h = self.u32(g, self.c.esi + 0x18)?
                    .wrapping_sub(self.u32(g, self.c.esi + 0x4)?)
                    .wrapping_add(self.u32(g, self.c.esi + 0x10)?);
                let l = self.u32(g, self.c.esi + 0x8)?
                    .wrapping_sub(self.u32(g, self.c.esi + 0x14)?)
                    .wrapping_add(self.u32(g, self.c.esi)?);
                (l, h, (3 * b2).wrapping_sub(0xff), (3 * b1).wrapping_sub(0xff))
            }
            0x1c => {
                let h = self.u32(g, self.c.esi + 0x10)?
                    .wrapping_sub(self.u32(g, self.c.esi + 0x8)?)
                    .wrapping_sub(self.u32(g, self.c.esi + 0x4)?);
                let l = self.u32(g, self.c.esi)?
                    .wrapping_sub(self.u32(g, self.c.esi + 0x18)?)
                    .wrapping_sub(self.u32(g, self.c.esi + 0x14)?);
                (l, h, (3 * b2).wrapping_sub(0x1fe), (3 * b1).wrapping_sub(0x1fe))
            }
            _ => unreachable!(),
        };
        self.two_plane(g, lower, upper, low_max, high_min)
    }

    /// 0x20..0x22: the one-plane split.
    fn one_plane(&mut self, g: &mut impl Memory, a: u32) -> Result<Next, GuestFault> {
        let split = self.byte(g, self.c.ebx + 1)?;
        let value = self.u32(g, self.c.esi + 4 * a)?;
        self.c.eax = value;
        self.c.edx = split;
        self.c.ebx += 3;
        sub_flags(self.c, value, split, 32);
        if (value as i32) <= (split as i32) {
            return Ok(Next::BackEdge);
        }
        let skip = self.byte(g, self.c.ebx - 1)?;
        self.c.eax = skip;
        self.c.edi = self.u32(g, self.c.esi + 0x10 + 4 * a)?;
        self.c.ebx = self.c.ebx.wrapping_add(skip);
        sub_flags(self.c, self.c.edi, split, 32);
        if (self.c.edi as i32) > (split as i32) {
            return Ok(Next::BackEdge);
        }
        let first = self.c.ebx.wrapping_sub(skip);
        self.c.edx = first;
        push(self.c, g, first)?;
        push(self.c, g, self.c.esi)?;
        self.c.ecx = self.c.ebp;
        call(self.c, g, guest_layout::points::SIM_MOPP_BOX.base, RESUME_ONE_PLANE)
    }

    /// 0x23..0x25: the wide two-plane split with two-byte offsets.
    fn wide_split(&mut self, g: &mut impl Memory, a: u32) -> Result<Next, GuestFault> {
        let b1 = self.byte(g, self.c.ebx + 1)?;
        let b4 = self.byte(g, self.c.ebx + 4)?;
        let b2 = self.byte(g, self.c.ebx + 2)?;
        g.set_u32(self.c.esp + 0x50, b1)?;
        let upper = self.u32(g, self.c.esi + 0x10 + 4 * a)?;
        g.set_u32(self.c.esp + 0x4c, upper)?;
        let offset = ((self.byte(g, self.c.ebx + 3)?) << 8).wrapping_add(b4);
        let lower = self.u32(g, self.c.esi + 4 * a)?;
        self.c.eax = offset;
        self.c.edi = lower;
        self.c.edx = b2;
        self.c.ebx += 7;
        sub_flags(self.c, lower, b2, 32);
        if (lower as i32) > (b2 as i32) {
            let skip = self.be(g, self.c.ebx - 2, 2)?;
            self.c.ecx = skip;
            self.c.edx = b1;
            self.c.edi = upper;
            self.c.ebx = self.c.ebx.wrapping_add(skip);
            // `cmp edi, edx` with `edi` the upper bound (`[esp+4Ch]`).
            sub_flags(self.c, upper, b1, 32);
            if (upper as i32) >= (b1 as i32) {
                return Ok(Next::BackEdge);
            }
            let first = offset.wrapping_sub(skip).wrapping_add(self.c.ebx);
            self.c.eax = first;
            push(self.c, g, first)?;
            push(self.c, g, self.c.esi)?;
            self.c.ecx = self.c.ebp;
            return call(self.c, g, guest_layout::points::SIM_MOPP_BOX.base, RESUME_WIDE);
        }
        self.c.ecx = b1;
        sub_flags(self.c, upper, b1, 32);
        if (upper as i32) >= (b1 as i32) {
            return self.end_frame(g);
        }
        self.c.ebx = self.c.ebx.wrapping_add(offset);
        Ok(Next::BackEdge)
    }

    /// 0x26..0x28: the one-byte bounds test.
    fn bounds(&mut self, g: &mut impl Memory, a: u32) -> Result<Next, GuestFault> {
        let min = self.byte(g, self.c.ebx + 1)?;
        let low = self.u32(g, self.c.esi + 4 * a)?;
        self.c.eax = min;
        sub_flags(self.c, low, min, 32);
        if (low as i32) < (min as i32) {
            return self.end_frame(g);
        }
        let max = self.byte(g, self.c.ebx + 2)?;
        let high = self.u32(g, self.c.esi + 0x10 + 4 * a)?;
        self.c.edx = max;
        sub_flags(self.c, high, max, 32);
        if (high as i32) >= (max as i32) {
            return self.end_frame(g);
        }
        self.c.ebx += 3;
        Ok(Next::BackEdge)
    }

    /// 0x29..0x2b: the full-precision bounds test against the VM corners.
    fn full_bounds(&mut self, g: &mut impl Memory, a: u32) -> Result<Next, GuestFault> {
        let min = self.be(g, self.c.ebx + 1, 3)?;
        let high_corner = self.u32(g, self.c.ebp + 0x10 + 4 * a)?;
        self.c.eax = min;
        self.c.edx = self.byte(g, self.c.ebx + 3)?;
        sub_flags(self.c, high_corner, min, 32);
        if (high_corner as i32) < (min as i32) {
            return self.end_frame(g);
        }
        let max = self.be(g, self.c.ebx + 4, 3)?;
        let low_corner = self.u32(g, self.c.ebp + 0x20 + 4 * a)?;
        self.c.eax = max;
        self.c.edx = self.byte(g, self.c.ebx + 6)?;
        sub_flags(self.c, low_corner, max, 32);
        if (low_corner as i32) > (max as i32) {
            return self.end_frame(g);
        }
        self.c.ebx += 7;
        Ok(Next::BackEdge)
    }

    /// The shared terminal body at `0x2ffe62`: key, grow check, append.
    fn terminal(&mut self, g: &mut impl Memory) -> Result<Next, GuestFault> {
        self.c.esi = self.u32(g, self.c.esi + 0x2c)?.wrapping_add(self.c.ecx);
        self.c.ebp = self.u32(g, self.c.ebp)?;
        let size = self.u32(g, self.c.ebp + 4)?;
        self.c.eax = size;
        let capacity = self.u32(g, self.c.ebp + 8)? & 0x7fff_ffff;
        self.c.ecx = capacity;
        sub_flags(self.c, size, capacity, 32);
        if size == capacity {
            push(self.c, g, 4)?;
            push(self.c, g, self.c.ebp)?;
            return call(self.c, g, GROW, AFTER_GROW);
        }
        self.append(g, size)
    }

    /// `0x2ffe85`: the key write, the size increment and the frame.
    fn append(&mut self, g: &mut impl Memory, size: u32) -> Result<Next, GuestFault> {
        self.c.edx = size;
        let data = self.u32(g, self.c.ebp)?;
        self.c.eax = data;
        g.set_u32(data + 4 * size, self.c.esi)?;
        let new_size = size.wrapping_add(1);
        self.c.eax = new_size;
        inc_flags(self.c, size);
        g.set_u32(self.c.ebp + 4, new_size)?;
        self.end_frame(g)
    }

    /// `0x2ffe07`: pop the frame and return to the caller.
    fn end_frame(&mut self, g: &mut impl Memory) -> Result<Next, GuestFault> {
        self.c.edi = pop(self.c, g)?;
        self.c.esi = pop(self.c, g)?;
        self.c.ebp = pop(self.c, g)?;
        self.c.ebx = pop(self.c, g)?;
        // `add esp, 38h` (`0x2ffe0b`, and `0x2ffe99` on the append path) is the last
        // flag writer before the `ret`.
        let esp = self.c.esp;
        add_flags(self.c, esp, 0x38);
        self.c.esp = esp.wrapping_add(0x38);
        ret(g, self.c, 8).map(Next::Call)
    }
}

/// A `call` from the walk: push the retail return PC, then hand the call
/// out. The runner's callout replaces that slot with its continuation.
fn call(c: &mut CpuAbi, g: &mut impl Memory, target: u32, site: u32) -> Result<Next, GuestFault> {
    push(c, g, site)?;
    Ok(Next::Call(TransferAbi::call(target, site)))
}

/// The prologue and the dispatch loop, run from the entry.
fn entry(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
) -> Result<TransferAbi, GuestFault> {
    c.esp = c.esp.wrapping_sub(0x38);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(c.esp + 0x44)?;
    push(c, g, c.ebp)?;
    c.ebp = c.ecx;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.esi = g.u32(c.esp + 0x4c)?;
    walk(c, g, world)
}

/// The dispatch loop from the back-edge, after the prologue or a resume.
fn walk(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
) -> Result<TransferAbi, GuestFault> {
    let code = g.u32(c.ebp + 0x30)?;
    let bail = |b: Bail| -> ! { panic!("collision: mopp_box_walk: tree at {code:#x}: {b:?}") };
    let revision = g.mopp_revision(code).unwrap_or_else(|b| bail(b));
    let m = Read(&*g, (0, 0));
    let tree = world.mopp(&m, code, revision).unwrap_or_else(|b| bail(b));
    let bytecode = tree.source().bytecode.clone();
    let base = code.wrapping_add(HEADER_BYTES);
    let mut frame = Frame { c, bytecode: &bytecode, base };
    loop {
        match frame.dispatch(g) {
            Ok(Next::BackEdge) => {}
            Ok(Next::Call(transfer)) => return Ok(transfer),
            Err(fault) => return Err(fault),
        }
    }
}

/// `SIM_MOPP_BOX` `0x2ff8b0`, from its entry or from a resume site after
/// one of its calls. Registers and stack are the guest's at that PC.
pub fn run(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    world.observe_environment(Entry::MoppBox, c.mxcsr, c.x87.control);
    if pc == guest_layout::points::SIM_MOPP_BOX.base {
        return entry(c, g, world);
    }
    if pc == RESUME_SPLIT {
        c.ebx = c.ebx.wrapping_add(c.edi);
        return walk(c, g, world);
    }
    if pc == RESUME_TWO_PLANE || pc == RESUME_ONE_PLANE || pc == RESUME_WIDE {
        return walk(c, g, world);
    }
    if pc == AFTER_GROW {
        c.esp += 8;
        let size = g.u32(c.ebp + 4)?;
        let mut frame = Frame { c, bytecode: &[], base: 0 };
        return match frame.append(g, size) {
            Ok(Next::Call(transfer)) => Ok(transfer),
            // append ends in end_frame's ret (0x2ffe07); it never falls to the back-edge.
            Ok(Next::BackEdge) => unreachable!("collision: mopp_box_walk: append fell to the back-edge"),
            Err(fault) => Err(fault),
        };
    }
    unimplemented!("collision: mopp_box_walk: entered at {pc:#x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::{Guest, guest::Permissions};
    use sim_core::Epoch;

    const BASE: u32 = 0x0010_0000;
    const VM: u32 = BASE + 0x1000;
    const ARRAY: u32 = BASE + 0x1100;
    const DATA: u32 = BASE + 0x1200;
    const STATE: u32 = BASE + 0x1400;
    const CODE: u32 = BASE + 0x2000;
    const ENTRY_SP: u32 = BASE + 0x8000;
    const RETURN: u32 = 0x00de_ad00;

    /// Run the walk from its entry over `bytecode` with the state
    /// `L = (1, 1, 1)`, `H = (2, 2, 2)` and an empty array of room 4. The
    /// program must finish without a low-side call or a grow.
    fn walk_keys(bytecode: &[u8]) -> Vec<u32> {
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        let mut g = Guest::new();
        g.map(BASE, 0x1_0000, 0, Permissions::RW).unwrap();
        g.set_u32(CODE + 0xc, 1.0f32.to_bits()).unwrap();
        g.set_u32(CODE + sim_collision::mopp::SIZE, HEADER_BYTES + bytecode.len() as u32).unwrap();
        for (k, &b) in bytecode.iter().enumerate() {
            g.set_u8(CODE + HEADER_BYTES + k as u32, b).unwrap();
        }
        g.set_u32(ARRAY, DATA).unwrap();
        g.set_u32(ARRAY + 4, 0).unwrap();
        g.set_u32(ARRAY + 8, 4).unwrap();
        g.set_u32(VM, ARRAY).unwrap();
        g.set_u32(VM + 0x30, CODE).unwrap();
        for k in 0..3 {
            g.set_u32(STATE + 4 * k, 1).unwrap();
            g.set_u32(STATE + 0x10 + 4 * k, 2).unwrap();
        }
        g.set_u32(ENTRY_SP, RETURN).unwrap();
        g.set_u32(ENTRY_SP + 4, STATE).unwrap();
        g.set_u32(ENTRY_SP + 8, CODE + HEADER_BYTES).unwrap();
        let mut c = CpuAbi {
            esp: ENTRY_SP,
            ecx: VM,
            mxcsr: 0x1f80,
            ..CpuAbi::default()
        };
        run(&mut c, &mut g, &world, guest_layout::points::SIM_MOPP_BOX.base).unwrap();
        assert_eq!(c.esp, ENTRY_SP + 12, "ret 8 past the return address");
        // The frame's `add esp, 38h` on `ENTRY_SP - 0x38` (`0x107fc8 + 0x38`): result `0x108000`,
        // so PF and AF, with CF, ZF, SF and OF clear; all six status flags are defined.
        assert_eq!(c.eflags & 0x8d5, 0x14, "status flags after `add esp, 38h`");
        assert_eq!(c.eflags_defined & 0x8d5, 0x8d5, "every status flag is defined");
        let size = g.u32(ARRAY + 4).unwrap();
        (0..size).map(|k| g.u32(DATA + 4 * k).unwrap()).collect()
    }

    #[test]
    fn diagonal_splits_below_the_bias_take_the_high_branch() {
        // Negative thresholds are signed comparisons of 32-bit guest words.
        for op in [0x1a, 0x1b, 0x1c] {
            assert_eq!(walk_keys(&[op, 0, 0, 1, 0x31, 0x32]), vec![2], "opcode {op:#x}");
            assert_eq!(walk_keys(&[op, 255, 255, 1, 0x31, 0x32]), vec![1], "opcode {op:#x}");
        }
    }

    /// The handlers go by the case byte `0x2fff20` gives the opcode
    /// (`h2 disasm 0x2ff8b0`): case 2 is the jump `05` (`0x2ffbeb`), cases
    /// 5..7 the key offsets `09..0b` (`0x2ffcc9`, `0x2ffcec`, `0x2ffd18`),
    /// case 9 the diagonal `13` (`0x2ff8de`). Matched on the opcode's
    /// number instead, `05` ran as a rescale and `13` as a key offset, and
    /// the walk appended keys for surfaces that do not exist (a level key's
    /// polygon ring then never closed in `0x1edd00`).
    #[test]
    fn handlers_follow_the_case_table() {
        let program = [
            0x05, 0x01, 0xff, // jump over one byte
            0x0b, 0xa0, 0x00, 0x00, 0x00, // key = 0xa0000000
            0x09, 0x05, // key += 5
            0x0a, 0x01, 0x00, // key += 0x100
            // L.z + L.y = 2 against 2 * 0x10, H.z + H.y = 4 against 2 * 0x10:
            // the low side only, the next opcode.
            0x13, 0x10, 0x10, 0x01, //
            0x31, // terminal 1
            0x30, // the high side (skipped)
        ];
        assert_eq!(walk_keys(&program), vec![0xa000_0106]);
    }
}
