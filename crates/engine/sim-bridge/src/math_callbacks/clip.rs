//! `0x11fc80(plane, keep, epsilon, count, points, limit, out)`: the part of a
//! polygon on one side of a plane, at most `limit` points, their number in
//! `eax`. Retail unrolls four points a turn; the registers each of the four
//! keeps differ, and are retail's here.

use runtime::{GuestFault, TransferAbi};

use super::cpu::*;

type Exit = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

/// The dot product in `xmm{r}`, less the plane's distance and the epsilon:
/// whether the point is inside, into `byte`.
fn side(o: &mut Op<'_>, r: usize, byte: Reg) -> Result<u8, GuestFault> {
    o.subm(r, o.c.eax, 0xc)?;
    o.sub(r, 5)?;
    o.comiss(r, o.lane(6))?;
    let inside = o.c.eflags & 1 == 0;
    if !inside {
        logic_flags(o.c, 0);
    }
    let value = byte(o.c);
    *value = (*value & !0xff) | u32::from(inside);
    Ok(u8::from(inside))
}

/// `cmp a, byte [esp + off]`; whether they are equal.
fn matches(o: &mut Op<'_>, a: u8, off: u32) -> Result<bool, GuestFault> {
    let b = o.m.u8(o.c.esp.wrapping_add(off))?;
    sub_flags(o.c, a.into(), b.into(), 8);
    Ok(a == b)
}

fn set_byte(o: &mut Op<'_>, off: u32, value: u8) -> Done {
    o.m.write(o.c.esp.wrapping_add(off), [value])
}

fn low_byte(o: &mut Op<'_>, reg: Reg, off: u32) -> Done {
    let byte = o.m.u8(o.c.esp.wrapping_add(off))?;
    let value = reg(o.c);
    *value = (*value & !0xff) | u32::from(byte);
    Ok(())
}

/// `cmp ebp, limit; jge`: whether the output is full.
fn full(o: &mut Op<'_>) -> Result<bool, GuestFault> {
    let limit = o.word(o.c.esp, 0x30)?;
    sub_flags(o.c, o.c.ebp, limit, 32);
    Ok(o.c.ebp as i32 >= limit as i32)
}

/// Count the point just written.
fn advance(o: &mut Op<'_>) {
    o.inc(ebp);
    o.add_to(esi, 0xc);
}

/// Write where the edge from `prev` to `cur` meets the plane, their signed
/// distances in `xmm{p}` and `xmm{c}`.
fn cross(o: &mut Op<'_>, prev: u32, cur: u32, p: usize, c: usize) -> Done {
    o.load(1, cur, 0)?;
    o.subm(1, prev, 0)?;
    o.load(3, cur, 4)?;
    o.load(4, cur, 8)?;
    o.subm(3, prev, 4)?;
    o.subm(4, prev, 8)?;
    o.mov(7, p);
    o.sub(7, c)?;
    o.div(p, 7)?;
    let out = o.c.esi;
    o.mul(1, p)?;
    o.addm(1, prev, 0)?;
    o.store(out, 0, 1)?;
    o.mov(1, p);
    o.mul(1, 3)?;
    o.addm(1, prev, 4)?;
    o.store(out, 4, 1)?;
    o.mul(p, 4)?;
    o.addm(p, prev, 8)?;
    o.store(out, 8, p)?;
    advance(o);
    Ok(())
}

/// The first and third points' copy: the source in `edx`, the output in
/// `edi`.
fn keep_through_edx(o: &mut Op<'_>, cur: u32) -> Done {
    o.c.edx = cur;
    o.c.ebx = o.word(cur, 0)?;
    o.c.edi = o.c.esi;
    o.set(o.c.edi, 0, o.c.ebx)?;
    o.copy(ebx, (cur, 4), (o.c.edi, 4))?;
    o.copy(edx, (cur, 8), (o.c.edi, 8))?;
    low_byte(o, edx, 0x24)?;
    advance(o);
    Ok(())
}

/// One unrolled turn; `false` when the output is full.
fn four(o: &mut Op<'_>) -> Result<bool, GuestFault> {
    let (plane, ecx_at) = (o.c.eax, o.c.ecx);
    let at = |off: i32| ecx_at.wrapping_add_signed(off);

    o.load(2, plane, 0)?;
    o.mulm(2, at(-0x14), 0)?;
    o.load(1, plane, 8)?;
    o.mulm(1, at(-0xc), 0)?;
    o.add(2, 1)?;
    o.load(1, at(-0x10), 0)?;
    o.mulm(1, plane, 4)?;
    o.add(2, 1)?;
    let inside = side(o, 2, edx)?;
    let changed = !matches(o, inside, 0x13)?;
    set_byte(o, 0x24, inside)?;
    if changed {
        if full(o)? {
            return Ok(false);
        }
        cross(o, o.c.edi, at(-0x14), 0, 2)?;
    }
    if matches(o, o.c.edx as u8, 0x20)? {
        if full(o)? {
            return Ok(false);
        }
        keep_through_edx(o, at(-0x14))?;
    }

    o.load(0, plane, 0)?;
    o.mulm(0, at(-8), 0)?;
    o.load(1, at(-4), 0)?;
    o.mulm(1, plane, 4)?;
    o.add(0, 1)?;
    o.load(1, at(0), 0)?;
    o.mulm(1, plane, 8)?;
    o.c.edi = at(-8);
    o.add(0, 1)?;
    let inside = side(o, 0, ebx)?;
    sub_flags(o.c, inside.into(), o.c.edx & 0xff, 8);
    set_byte(o, 0x24, inside)?;
    if inside != o.c.edx as u8 {
        if full(o)? {
            return Ok(false);
        }
        cross(o, at(-0x14), o.c.edi, 2, 0)?;
    }
    if matches(o, o.c.ebx as u8, 0x20)? {
        if full(o)? {
            return Ok(false);
        }
        o.c.ebx = o.word(o.c.edi, 0)?;
        o.c.edx = o.c.esi;
        o.set(o.c.edx, 0, o.c.ebx)?;
        o.copy(ebx, (o.c.edi, 4), (o.c.edx, 4))?;
        o.c.edi = o.word(o.c.edi, 8)?;
        low_byte(o, ebx, 0x24)?;
        o.inc(ebp);
        o.set(o.c.edx, 8, o.c.edi)?;
        o.add_to(esi, 0xc);
    }

    o.load(1, at(8), 0)?;
    o.mulm(1, plane, 4)?;
    o.mov(2, 0);
    o.load(0, plane, 0)?;
    o.mulm(0, at(4), 0)?;
    o.add(0, 1)?;
    o.load(1, at(0xc), 0)?;
    o.mulm(1, plane, 8)?;
    o.add(0, 1)?;
    let inside = side(o, 0, edx)?;
    sub_flags(o.c, inside.into(), o.c.ebx & 0xff, 8);
    set_byte(o, 0x24, inside)?;
    if inside != o.c.ebx as u8 {
        if full(o)? {
            return Ok(false);
        }
        cross(o, at(-8), at(4), 2, 0)?;
    }
    if matches(o, o.c.edx as u8, 0x20)? {
        if full(o)? {
            return Ok(false);
        }
        keep_through_edx(o, at(4))?;
    }

    o.load(1, at(0x14), 0)?;
    o.mulm(1, plane, 4)?;
    o.mov(2, 0);
    o.load(0, plane, 0)?;
    o.mulm(0, at(0x10), 0)?;
    o.add(0, 1)?;
    o.load(1, at(0x18), 0)?;
    o.mulm(1, plane, 8)?;
    o.c.edi = at(0x10);
    o.add(0, 1)?;
    let inside = side(o, 0, ebx)?;
    sub_flags(o.c, inside.into(), o.c.edx & 0xff, 8);
    set_byte(o, 0x24, inside)?;
    if inside != o.c.edx as u8 {
        if full(o)? {
            return Ok(false);
        }
        cross(o, at(4), o.c.edi, 2, 0)?;
    }
    if matches(o, o.c.ebx as u8, 0x20)? {
        if full(o)? {
            return Ok(false);
        }
        o.c.eax = o.c.edi;
        o.c.ebx = o.word(o.c.eax, 0)?;
        o.c.edx = o.c.esi;
        o.set(o.c.edx, 0, o.c.ebx)?;
        o.copy(ebx, (o.c.eax, 4), (o.c.edx, 4))?;
        o.c.eax = o.word(o.c.eax, 8)?;
        low_byte(o, ebx, 0x24)?;
        o.set(o.c.edx, 8, o.c.eax)?;
        o.c.eax = o.word(o.c.esp, 0x1c)?;
        advance(o);
    }
    Ok(true)
}

/// The points left after the unrolled turns; `ebp` counts the output.
fn rest(o: &mut Op<'_>) -> Done {
    o.c.ecx = o.word(o.c.esp, 0x2c)?;
    o.c.esi = o.word(o.c.esp, 0x28)?;
    sub_flags(o.c, o.c.edx, o.c.esi, 32);
    if o.c.edx as i32 >= o.c.esi as i32 {
        return Ok(());
    }
    o.c.ebx = o.word(o.c.esp, 0x34)?;
    o.c.esi = o.c.ebp.wrapping_mul(3);
    o.c.edx = o.c.edx.wrapping_mul(3);
    o.c.esi = o.c.ebx.wrapping_add(o.c.esi.wrapping_mul(4));
    low_byte(o, ebx, 0x13)?;
    o.c.ecx = o.c.ecx.wrapping_add(o.c.edx.wrapping_mul(4));
    loop {
        let (plane, cur) = (o.c.eax, o.c.ecx);
        o.load(2, plane, 0)?;
        o.mulm(2, cur, 0)?;
        o.load(1, cur, 8)?;
        o.mulm(1, plane, 8)?;
        o.add(2, 1)?;
        o.load(1, cur, 4)?;
        o.mulm(1, plane, 4)?;
        o.add(2, 1)?;
        let inside = side(o, 2, edx)?;
        sub_flags(o.c, inside.into(), o.c.ebx & 0xff, 8);
        set_byte(o, 0x24, inside)?;
        if inside != o.c.ebx as u8 {
            if full(o)? {
                return Ok(());
            }
            cross(o, o.c.edi, cur, 0, 2)?;
        }
        if matches(o, o.c.edx as u8, 0x20)? {
            if full(o)? {
                return Ok(());
            }
            keep_through_edx(o, cur)?;
        }
        o.c.ebx = (o.c.ebx & !0xff) | (o.c.edx & 0xff);
        o.c.edx = o.word(o.c.esp, 0x14)?;
        o.inc(edx);
        o.c.edi = o.c.ecx;
        o.add_to(ecx, 0xc);
        let count = o.word(o.c.esp, 0x28)?;
        sub_flags(o.c, o.c.edx, count, 32);
        o.mov(0, 2);
        o.set(o.c.esp, 0x14, o.c.edx)?;
        if o.c.edx as i32 >= count as i32 {
            return Ok(());
        }
    }
}

/// The body between the pushes of `ebx` and `edi` and their pops.
fn clip(o: &mut Op<'_>) -> Done {
    o.c.edi = o.c.esi.wrapping_mul(3);
    let (points, plane) = (o.c.ecx, o.c.eax);
    let last = points
        .wrapping_add(o.c.edi.wrapping_mul(4))
        .wrapping_sub(0xc);
    o.load(0, last, 8)?;
    o.mulm(0, plane, 8)?;
    o.load(1, last, 4)?;
    o.mulm(1, plane, 4)?;
    o.c.edi = last;
    o.add(0, 1)?;
    o.load(1, plane, 0)?;
    o.mulm(1, last, 0)?;
    o.add(0, 1)?;
    o.subm(0, plane, 0xc)?;
    o.sub(0, 5)?;
    o.comiss(0, o.lane(6))?;
    set_byte(o, 0x13, 1)?;
    if o.c.eflags & 1 != 0 {
        set_byte(o, 0x13, o.c.edx as u8)?;
    }
    sub_flags(o.c, o.c.esi, 4, 32);
    o.set(o.c.esp, 0x14, o.c.edx)?;
    if o.c.esi as i32 >= 4 {
        o.c.esi = o.word(o.c.esp, 0x34)?;
        o.add_to(ecx, 0x14);
        loop {
            if !four(o)? {
                return Ok(());
            }
            o.c.edx = o.word(o.c.esp, 0x14)?;
            set_byte(o, 0x13, o.c.ebx as u8)?;
            o.c.ebx = o.word(o.c.esp, 0x28)?;
            o.add_to(edx, 4);
            o.add_to(ebx, -3i32 as u32);
            o.add_to(ecx, 0x30);
            sub_flags(o.c, o.c.edx, o.c.ebx, 32);
            let more = (o.c.edx as i32) < o.c.ebx as i32;
            o.set(o.c.esp, 0x14, o.c.edx)?;
            if !more {
                break;
            }
        }
    }
    rest(o)
}

pub(super) fn clip_polygon(o: &mut Op<'_>) -> Exit {
    o.c.ecx = o.word(o.c.esp, 0x14)?;
    o.c.eax = o.word(o.c.esp, 4)?;
    o.sub_from(esp, 8);
    o.push(o.c.ebp)?;
    o.push(o.c.esi)?;
    o.c.esi = o.word(o.c.esp, 0x20)?;
    o.c.edx = 0;
    o.c.ebp = 0;
    logic_flags(o.c, 0);
    sub_flags(o.c, o.c.esi, 0, 32);
    if o.c.esi as i32 > 0 {
        o.zero(6);
        o.push(o.c.ebx)?;
        // `cmp byte [esp+1Ch], dl`, with `dl` zero.
        let keep = o.m.u8(o.c.esp.wrapping_add(0x1c))?;
        sub_flags(o.c, keep.into(), 0, 8);
        if keep == 0 {
            // The other side of the plane.
            o.mov(5, 6);
            o.subm(5, o.c.esp, 0x20)?;
        } else {
            o.load(5, o.c.esp, 0x20)?;
        }
        o.push(o.c.edi)?;
        clip(o)?;
        o.c.edi = o.pop()?;
        o.c.ebx = o.pop()?;
    }
    o.c.esi = o.pop()?;
    o.c.eax = o.c.ebp;
    o.c.ebp = o.pop()?;
    o.add_to(esp, 8);
    o.ret(0x1c)
}
