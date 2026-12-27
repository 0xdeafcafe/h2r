//! The display-surface pair `0x002133a1` (refresh) and `0x00213484`
//! (centre): the 640 x 480 centring layout of the full-screen notice
//! surface (`0x51ea04`). Both call the size lookup `0x21350e` (ECX the
//! out record, EDX the index; AL the success), which fills five dwords at
//! the record: width at `+0`, height at `+4`.
//!
//! Each body replays retail register and stack effect for effect and makes
//! its guest calls as call transfers resumed at the retail site after each
//! (the pattern of [`super::bsp_switch`]).
use crate::glue::{Memory, Result, add_flags, call, inc_flags, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault};
use sim_core::controller_buttons::{Controllers, Pad, any_button_down};
use sim_core::dirty_message::{self, Bounds, Display};

pub const SHARED_PAD: u32 = 0x004e_61b9;
pub const HANDLES: u32 = 0x004e_61cc;

pub fn pad_record(pad: Pad) -> u32 {
    match pad {
        Pad::Local(slot) => 0x004e_61dc + 72 * slot,
        Pad::Shared => 0x004e_630c,
    }
}

struct Pads<'a, M>(&'a M);

impl<M: Memory> Controllers for Pads<'_, M> {
    type Error = GuestFault;

    fn connected(&mut self, slot: u32, _: bool) -> Fault<bool> {
        Ok(self.0.u32(HANDLES + slot * 4)? != 0)
    }

    fn button(&mut self, pad: Pad, button: u32) -> Fault<bool> {
        Ok(self.0.u8((pad_record(pad) + 16).wrapping_add(button))? != 0)
    }
}

type Fault<T> = std::result::Result<T, GuestFault>;

/// The surface layer's enable byte and the surface pointer.
const ENABLED: u32 = 0x0051_ea00;
const SURFACE: u32 = 0x0051_ea04;
/// The language cache word and its "filled" bit word.
const LANG_CACHE: u32 = 0x0055_ee50;
const LANG_FILLED: u32 = 0x0055_ee54;
/// The size index the surface was last laid out for.
const LAST_INDEX: u32 = 0x0047_004c;

const UI_LANGUAGE: u32 = 0x0011_cae0;
const SIZE_LOOKUP: u32 = 0x0021_350e;
const SURFACE_RELEASE: u32 = 0x0021_357d;
const SURFACE_ALLOC: u32 = 0x0012_d400;
const SURFACE_UNPACK: u32 = 0x0019_9740;
const NOTICE_SHOW: u32 = 0x0022_38f4;

/// `test r8, r8`: SF, ZF and PF of the byte, CF and OF clear.
fn test8_flags(c: &mut CpuAbi, v: u32) {
    let v = v & 0xff;
    logic_flags(c, v);
    c.eflags = (c.eflags & !0x80) | (v & 0x80);
}

fn low8(reg: u32, v: u32) -> u32 {
    (reg & !0xff) | (v & 0xff)
}

fn rel(base: u32, back: u32) -> u32 {
    base.wrapping_sub(back)
}

/// `leave; ret`.
fn leave_ret(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.esp = c.ebp;
    c.ebp = pop(c, g)?;
    ret(g, c, 0)
}

/// `push ebp; mov ebp, esp; sub esp, 1Ch`.
fn prologue(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
    push(c, g, c.ebp)?;
    c.ebp = c.esp;
    c.esp = c.esp.wrapping_sub(0x1c);
    Ok(())
}

/// `0x2133a1`: no arguments, `ret 0`.
pub mod refresh {
    use super::*;
    pub const ENTRY: u32 = 0x0021_33a1;
    pub const SITES: &[u32] = &[AFTER_LANGUAGE, AFTER_RELEASE, AFTER_LOOKUP, AFTER_ALLOC, AFTER_FIT, FIT_FAILED, AFTER_SHOW];
    const AFTER_LANGUAGE: u32 = 0x0021_33c9;
    const AFTER_RELEASE: u32 = 0x0021_33f3;
    const AFTER_LOOKUP: u32 = 0x0021_340f;
    const AFTER_ALLOC: u32 = 0x0021_3425;
    const AFTER_FIT: u32 = 0x0021_343e;
    /// The release after a failed fit returns here, `xor bl, bl`.
    const FIT_FAILED: u32 = 0x0021_344e;
    const AFTER_SHOW: u32 = 0x0021_347f;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => entry(c, g),
            AFTER_LANGUAGE => {
                g.set_u32(LANG_CACHE, c.eax)?;
                saved(c, g)
            }
            AFTER_RELEASE => {
                c.eax = g.u32(LANG_CACHE)?;
                relaid(c, g)
            }
            AFTER_LOOKUP => {
                test8_flags(c, c.eax);
                if c.eax & 0xff == 0 {
                    return clear(c, g);
                }
                alloc(c, g)
            }
            AFTER_ALLOC => {
                sub_flags(c, c.eax, c.edi, 32);
                g.set_u32(SURFACE, c.eax)?;
                if c.eax == c.edi {
                    return alloc(c, g);
                }
                c.ecx = rel(c.ebp, 4);
                push(c, g, c.ecx)?;
                push(c, g, c.eax)?;
                let v = g.u32(rel(c.ebp, 0x10))?;
                push(c, g, v)?;
                let v = g.u32(rel(c.ebp, 0x0c))?;
                push(c, g, v)?;
                call(c, g, SURFACE_UNPACK, AFTER_FIT)
            }
            AFTER_FIT => {
                test8_flags(c, c.eax);
                if c.eax & 0xff != 0 {
                    return clear(c, g);
                }
                push(c, g, c.edi)?;
                let v = g.u32(SURFACE)?;
                push(c, g, v)?;
                call(c, g, SURFACE_RELEASE, FIT_FAILED)
            }
            FIT_FAILED => clear(c, g),
            AFTER_SHOW => exit(c, g),
            _ => unimplemented!("collision: display refresh: entered at {pc:#x}"),
        }
    }

    fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        prologue(c, g)?;
        let enabled = u32::from(g.u8(ENABLED)?);
        sub_flags(c, enabled, 0, 8);
        if enabled == 0 {
            return leave_ret(c, g);
        }
        let filled = g.u32(LANG_FILLED)?;
        logic_flags(c, filled & 1);
        if filled & 1 == 0 {
            let v = filled | 1;
            g.set_u32(LANG_FILLED, v)?;
            logic_flags(c, v);
            return call(c, g, UI_LANGUAGE, AFTER_LANGUAGE);
        }
        c.eax = g.u32(LANG_CACHE)?;
        saved(c, g)
    }

    /// `0x2133d5`: save the callee-saved registers and release the old
    /// surface when the language moved.
    fn saved(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.ecx = g.u32(SURFACE)?;
        push(c, g, c.ebx)?;
        push(c, g, c.esi)?;
        push(c, g, c.edi)?;
        c.edi = 0;
        logic_flags(c, 0);
        sub_flags(c, c.ecx, c.edi, 32);
        if c.ecx != c.edi {
            let last = g.u32(LAST_INDEX)?;
            sub_flags(c, last, c.eax, 32);
            if last != c.eax {
                push(c, g, c.edi)?;
                push(c, g, c.ecx)?;
                return call(c, g, SURFACE_RELEASE, AFTER_RELEASE);
            }
        }
        relaid(c, g)
    }

    /// `0x2133f8`: record the language and look the size up when no
    /// surface stands.
    fn relaid(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        let surface = g.u32(SURFACE)?;
        sub_flags(c, surface, c.edi, 32);
        g.set_u32(LAST_INDEX, c.eax)?;
        if surface != c.edi {
            return clear(c, g);
        }
        c.ecx = rel(c.ebp, 0x1c);
        c.edx = c.eax;
        call(c, g, SIZE_LOOKUP, AFTER_LOOKUP)
    }

    /// `0x213413`: allocate the surface; a null answer tries again.
    fn alloc(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        push(c, g, SURFACE_RELEASE)?;
        push(c, g, c.edi)?;
        push(c, g, c.edi)?;
        let v = g.u32(rel(c.ebp, 0x14))?;
        push(c, g, v)?;
        push(c, g, 2)?;
        c.ecx = pop(c, g)?;
        call(c, g, SURFACE_ALLOC, AFTER_ALLOC)
    }

    /// `0x21344e`: `xor bl, bl`, then the two-slot notice loop.
    fn clear(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.ebx = low8(c.ebx, 0);
        logic_flags(c, 0);
        g.set_u32(rel(c.ebp, 8), c.edi)?;
        g.set_u32(rel(c.ebp, 4), 0x0c)?;
        loop {
            c.esi = g.u32(rel(c.ebp, 8).wrapping_add(c.edi.wrapping_mul(4)))?;
            // The caller's scratch frame remains observable after returning.
            g.set_u32(c.esp.wrapping_sub(4), 0x0021_3463)?;
            g.set_u32(c.esp.wrapping_sub(8), c.ebx)?;
            let shared = g.u8(SHARED_PAD)? != 0;
            g.set_u32(c.esp.wrapping_sub(12), c.edi)?;
            let down = any_button_down(&mut Pads(g), shared, c.esi)?;
            c.ecx = u32::MAX;
            c.edx = u32::MAX;
            c.eax = low8(c.eax, u32::from(down));
            if down {
                c.ebx = low8(c.ebx, 1);
            }
            inc_flags(c, c.edi);
            c.edi = c.edi.wrapping_add(1);
            sub_flags(c, c.edi, 2, 32);
            if c.edi >= 2 {
                return finish(c, g);
            }
        }
    }

    /// `0x21346f`: show the notice when any slot answered.
    fn finish(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        test8_flags(c, c.ebx);
        if c.ebx & 0xff == 0 {
            return exit(c, g);
        }
        c.eax = 0;
        logic_flags(c, 0);
        push(c, g, 0)?;
        push(c, g, 0)?;
        push(c, g, 0)?;
        c.esi = 0;
        logic_flags(c, 0);
        call(c, g, NOTICE_SHOW, AFTER_SHOW)
    }

    /// `0x21347f`.
    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        leave_ret(c, g)
    }
}

/// `0x213484`: no arguments, `ret 0`.
pub mod centre {
    use super::*;
    pub const ENTRY: u32 = 0x0021_3484;
    pub const SITES: &[u32] = &[AFTER_LOOKUP];
    const AFTER_LOOKUP: u32 = 0x0021_34ac;
    const AFTER_SET: u32 = 0x0021_34f4;
    const AFTER_SET_EMPTY: u32 = 0x0021_350a;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                prologue(c, g)?;
                let enabled = u32::from(g.u8(ENABLED)?);
                sub_flags(c, enabled, 0, 8);
                if enabled == 0 {
                    return leave_ret(c, g);
                }
                push(c, g, c.esi)?;
                c.esi = g.u32(SURFACE)?;
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    return empty(c, g);
                }
                c.edx = g.u32(LAST_INDEX)?;
                c.ecx = rel(c.ebp, 0x1c);
                call(c, g, SIZE_LOOKUP, AFTER_LOOKUP)
            }
            AFTER_LOOKUP => {
                test8_flags(c, c.eax);
                if c.eax & 0xff == 0 {
                    return empty(c, g);
                }
                centred(c, g)
            }
            _ => unimplemented!("collision: display centre: entered at {pc:#x}"),
        }
    }

    /// `(extent - size) / 2` rounded toward zero, as `cdq; sub; sar`.
    fn half(c: &mut CpuAbi, extent: u32, size: u32) {
        c.eax = extent.wrapping_sub(size);
        c.edx = ((c.eax as i32) >> 31) as u32;
        c.eax = c.eax.wrapping_sub(c.edx);
        c.eax = ((c.eax as i32) >> 1) as u32;
    }

    /// `0x2134b0`: the rect `(top, left, bottom, right)` words at
    /// `[ebp-8]`, centred on 640 x 480.
    fn centred(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.ecx = g.u32(rel(c.ebp, 0x1c))?;
        half(c, 0x280, c.ecx);
        g.set_u16(rel(c.ebp, 6), c.eax as u16)?;
        c.eax = g.u32(rel(c.ebp, 6))?;
        c.ecx = c.ecx.wrapping_add(c.eax);
        g.set_u16(rel(c.ebp, 2), c.ecx as u16)?;
        c.ecx = g.u32(rel(c.ebp, 0x18))?;
        half(c, 0x1e0, c.ecx);
        g.set_u16(rel(c.ebp, 8), c.eax as u16)?;
        c.eax = g.u32(rel(c.ebp, 8))?;
        add_flags(c, c.ecx, c.eax);
        c.ecx = c.ecx.wrapping_add(c.eax);
        g.set_u16(rel(c.ebp, 4), c.ecx as u16)?;
        push(c, g, 0x55)?;
        c.ecx = c.esi;
        c.eax = rel(c.ebp, 8);
        publish(c, g, AFTER_SET)?;
        c.esi = pop(c, g)?;
        leave_ret(c, g)
    }

    /// `0x2134f6`: no surface or no size; set the empty rect.
    fn empty(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        push(c, g, c.edi)?;
        c.eax = 0;
        logic_flags(c, 0);
        c.edi = rel(c.ebp, 8);
        // stosd twice; DF clear walks up.
        let step = if c.eflags & 0x400 == 0 { 4u32 } else { 4u32.wrapping_neg() };
        for _ in 0..2 {
            g.set_u32(c.edi, c.eax)?;
            c.edi = c.edi.wrapping_add(step);
        }
        push(c, g, 0x55)?;
        c.ecx = 0;
        logic_flags(c, 0);
        c.eax = rel(c.ebp, 8);
        publish(c, g, AFTER_SET_EMPTY)?;
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        leave_ret(c, g)
    }

    struct Notice<'a, M>(&'a mut CpuAbi, &'a mut M);

    impl<M: Memory> Display for Notice<'_, M> {
        type Error = GuestFault;

        fn select_image(&mut self, image: u32) -> Fault<()> {
            self.1.set_u32(0x0050_93c8, image)
        }

        fn requested_scale(&mut self) -> Fault<i32> {
            self.0.ecx = self.1.u32(self.0.esp.wrapping_add(4))?;
            Ok(self.0.ecx as i32)
        }

        fn set_bounds(&mut self, bounds: Bounds) -> Fault<()> {
            self.1.set_u32(0x0050_93c0, bounds.top_left)?;
            self.1.set_u32(0x0050_93c4, bounds.bottom_right)
        }

        fn set_scale(&mut self, scale: i32) -> Fault<()> {
            self.1.set_u32(0x0050_93cc, scale as u32)
        }
    }

    // Keep the frame's two scratch words visible to the caller.
    fn publish(c: &mut CpuAbi, g: &mut impl Memory, saved_return: u32) -> Fault<()> {
        push(c, g, saved_return)?;
        c.edx = g.u32(c.eax)?;
        c.eax = g.u32(c.eax.wrapping_add(4))?;
        let bounds = Bounds { top_left: c.edx, bottom_right: c.eax };
        let image = c.ecx;
        dirty_message::publish(&mut Notice(c, g), image, bounds)?;
        c.esp = c.esp.wrapping_add(8);
        Ok(())
    }
}

/// The guest functions the pair calls.
pub const CALLEES: &[(u32, &str)] = &[
    (UI_LANGUAGE, "display-ui-language"),
    (SIZE_LOOKUP, "display-size-lookup"),
    (SURFACE_RELEASE, "display-surface-release"),
    (SURFACE_ALLOC, "display-surface-alloc"),
    (SURFACE_UNPACK, "display-surface-unpack"),
    (NOTICE_SHOW, "display-notice-show"),
];
