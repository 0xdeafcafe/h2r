//! Region walks: damaged-region queries, child propagation and destruction.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;

/// Whether an object, a sibling or (when asked) a child is a living one.
pub(super) fn attached(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x18);
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.ecx = at(c.edx, c.ecx.wrapping_mul(4));
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ecx, 8))?;
    let object_type = byte(g, at(c.ecx, 3))?;
    set_low8(&mut c.ecx, object_type);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    push(c, g, c.edi)?;
    c.edi = or(c, c.edi, u32::MAX);
    set_byte(g, at(c.esp, 0x24), 0)?;
    test8(c, c.edx & 2);
    if equal(c) {
        return attached_sibling(c, g);
    }
    push(c, g, c.ebx)?;
    c.ebx = at(c.esp, 0xc);
    g.call(c, 0x0d_0620, 0xdb154).map_err(Into::into)
}

fn attached_seat(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let team = half(g, at(c.esp, 0x1c))?;
    cmp16(c, team, c.edi);
    if equal(c) {
        return attached_next(c, g);
    }
    let players = byte(g, at(c.esp, 0x28))?;
    set_low8(&mut c.eax, players);
    test8(c, players);
    if equal(c) {
        return attached_hit(c, g);
    }
    c.eax = g.u32(at(c.esp, 0x18))?;
    push(c, g, 3)?;
    g.call(c, 0x0b_adc0, 0xdb17a).map_err(Into::into)
}

fn attached_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = at(c.esp, 8);
    g.call(c, 0x0d_0690, 0xdb18f).map_err(Into::into)
}

fn attached_hit(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_byte(g, at(c.esp, 0x24), 1)?;
    attached_sibling(c, g)
}

fn attached_sibling(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esi, 0x10))?;
    cmp(c, c.eax, c.edi);
    if equal(c) {
        return attached_child(c, g);
    }
    let found = byte(g, at(c.esp, 0x24))?;
    set_low8(&mut c.ecx, found);
    test8(c, found);
    if equal(c) {
        c.ecx = g.u32(at(c.esp, 0x28))?;
        push(c, g, 1)?;
        push(c, g, c.ecx)?;
        push(c, g, c.eax)?;
        return g.call(c, 0x0d_b110, 0xdb1b6).map_err(Into::into);
    }
    set_byte(g, at(c.esp, 0x24), 1)?;
    attached_child(c, g)
}

fn attached_child(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esi, 0xc))?;
    cmp(c, c.eax, c.edi);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    if !equal(c) {
        let found = byte(g, at(c.esp, 0x24))?;
        set_low8(&mut c.ecx, found);
        test8(c, found);
        if !equal(c) {
            let recurse = byte(g, at(c.esp, 0x1c))?;
            set_low8(&mut c.ecx, recurse);
            test8(c, recurse);
            if !equal(c) {
                return attached_found(c, g);
            }
            c.edx = g.u32(at(c.esp, 0x20))?;
            push(c, g, 1)?;
            push(c, g, c.edx)?;
            push(c, g, c.eax)?;
            return g.call(c, 0x0d_b110, 0xdb1ea).map_err(Into::into);
        }
    }
    let answer = byte(g, at(c.esp, 0x1c))?;
    set_low8(&mut c.eax, answer);
    attached_end(c, g)
}

fn attached_found(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_low8(&mut c.eax, 1);
    attached_end(c, g)
}

fn attached_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x18);
    g.ret(c, 0xc).map_err(Into::into)
}

pub(super) fn attached_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xdb154 => {
            c.edx = c.ebx;
            g.call(c, 0x0d_0690, 0xdb15b).map_err(Into::into)
        }
        0xdb15b => {
            test8(c, c.eax);
            c.ebx = pop(c, g)?;
            if equal(c) {
                attached_sibling(c, g)
            } else {
                attached_seat(c, g)
            }
        }
        0xdb17a => {
            test(c, c.eax);
            if !equal(c) {
                let player = g.u32(at(c.eax, 0x13c))?;
                cmp(c, player, c.edi);
                if !equal(c) {
                    return attached_hit(c, g);
                }
            }
            attached_next(c, g)
        }
        0xdb18f => {
            test8(c, c.eax);
            if equal(c) {
                attached_sibling(c, g)
            } else {
                attached_seat(c, g)
            }
        }
        0xdb1b6 => {
            test8(c, c.eax);
            set_byte(g, at(c.esp, 0x24), 0)?;
            if !equal(c) {
                set_byte(g, at(c.esp, 0x24), 1)?;
            }
            attached_child(c, g)
        }
        _ => {
            test8(c, c.eax);
            if equal(c) {
                attached_end(c, g)
            } else {
                attached_found(c, g)
            }
        }
    }
}

fn region_flag(c: &mut CpuAbi, g: &mut Guest, resume: u32) -> Step {
    push(c, g, c.esi)?;
    c.esi = c.eax;
    push(c, g, c.edi)?;
    c.ecx = c.esi;
    g.call(c, 0x0d_5b60, resume).map_err(Into::into)
}

pub(super) fn damaged(c: &mut CpuAbi, g: &mut Guest) -> Step {
    region_flag(c, g, 0xdb4cb)
}

pub(super) fn destroyed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    region_flag(c, g, 0xdb54b)
}

/// Find the constraint naming the two arguments and test its bit in the
/// object's mask at `+0xe0` (`+0xe2` for the second entry).
pub(super) fn region_flag_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    let mask = if pc == 0xdb4cb { 0xe0 } else { 0xe2 };
    c.ecx = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.ecx, 0x44))?;
    c.edx = c.eax;
    c.esi = and(c, c.esi, 0xffff);
    c.eax = c.esi.wrapping_mul(3);
    c.edi = g.u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    let cleared = zero(c);
    set_low8(&mut c.eax, cleared);
    test(c, c.edx);
    if !equal(c) {
        c.esi = g.u32(at(c.edx, 0xe0))?;
        c.ecx = zero(c);
        test(c, c.esi);
        if !less_or_equal(c) {
            c.edx = g.u32(at(c.edx, 0xe4))?;
            push(c, g, c.ebx)?;
            c.edx = add(c, c.edx, 0x10);
            loop {
                c.ebx = sx16(half(g, at(c.edx, 2))?);
                let second = g.u32(at(c.esp, 0x14))?;
                cmp(c, c.ebx, second);
                if equal(c) {
                    c.ebx = sx16(half(g, c.edx)?);
                    let first = g.u32(at(c.esp, 0x10))?;
                    cmp(c, c.ebx, first);
                    if equal(c) {
                        c.edx = half(g, at(c.edi, mask))?;
                        c.eax = 1;
                        c.eax = shl(c, c.eax, c.ecx);
                        c.ebx = pop(c, g)?;
                        test(c, c.eax & c.edx);
                        let set = u32::from(!equal(c));
                        set_low8(&mut c.eax, set);
                        break;
                    }
                }
                c.ecx = inc(c, c.ecx);
                c.edx = add(c, c.edx, 0x14);
                cmp(c, c.ecx, c.esi);
                if !less(c) {
                    c.ebx = pop(c, g)?;
                    break;
                }
            }
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 8).map_err(Into::into)
}

pub(super) fn restore(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(0x4e_6948)?;
    let mode = byte(g, at(c.eax, 0xc))?;
    cmp8(c, mode, 4);
    if equal(c) {
        return g.ret(c, 4).map_err(Into::into);
    }
    c.ecx = g.u32(at(c.esp, 4))?;
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    c.edx = c.eax.wrapping_mul(3);
    c.eax = g.u32(OBJECTS)?;
    c.eax = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.eax, c.edx.wrapping_mul(4).wrapping_add(8)))?;
    push(c, g, c.edi)?;
    g.call(c, 0x0d_5b60, 0xdb5f1).map_err(Into::into)
}

fn restore_start(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = zero(c);
    c.edi = c.eax;
    cmp(c, c.edi, c.ebx);
    set_half(g, at(c.esi, 0x10a), c.ebx)?;
    if equal(c) {
        return restore_end(c, g);
    }
    c.eax = g.u32(at(c.edi, 0xbc))?;
    push(c, g, c.ebp)?;
    c.ebp = sx16(half(g, at(c.esi, 0x122))?);
    c.ebp = add(c, c.ebp, c.esi);
    c.esi = zero(c);
    cmp(c, c.eax, c.ebx);
    if less_or_equal(c) {
        c.ebp = pop(c, g)?;
        return restore_end(c, g);
    }
    restore_sections(c, g)
}

fn restore_sections(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.eax = g.u32(at(c.edi, 0xc0))?;
        let flags = byte(g, at(at(c.eax, c.ebx), 4))?;
        set_low8(&mut c.ecx, flags);
        c.eax = add(c, c.eax, c.ebx);
        test8(c, flags & 0x10);
        if !equal(c) {
            set_half(g, at(c.ebp, c.esi.wrapping_mul(8)), 0)?;
            let effect = half(g, at(c.eax, 0x34))?;
            set_low16(&mut c.eax, effect);
            cmp16(c, c.eax, 0xffff);
            if !equal(c) {
                c.edx = g.u32(at(c.esp, 0x14))?;
                push(c, g, 1)?;
                c.ecx = sx16(c.eax);
                for value in [0, c.ecx, c.edx] {
                    push(c, g, value)?;
                }
                return g.call(c, 0x0b_a6f0, 0xdb654).map_err(Into::into);
            }
        }
        if !restore_advance(c, g)? {
            c.ebp = pop(c, g)?;
            return restore_end(c, g);
        }
    }
}

fn restore_advance(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.edi, 0xbc))?;
    c.esi = inc(c, c.esi);
    c.ebx = add(c, c.ebx, 0x38);
    cmp(c, c.esi, c.eax);
    Ok(less(c))
}

fn restore_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn restore_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0xdb5f1 {
        return restore_start(c, g);
    }
    if restore_advance(c, g)? {
        restore_sections(c, g)
    } else {
        c.ebp = pop(c, g)?;
        restore_end(c, g)
    }
}

pub(super) fn destroy(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.esp = sub(c, c.esp, 0x18);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x20))?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ecx, 0x44))?;
    c.edx = c.eax.wrapping_mul(3);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esi, c.edx.wrapping_mul(4).wrapping_add(8)))?;
    let flags = byte(g, at(c.edi, 0x10a))?;
    set_low8(&mut c.eax, flags >> 2);
    test8(c, c.eax & 1);
    if !equal(c) {
        return destroy_end(c, g);
    }
    push(c, g, c.ebx)?;
    c.eax = c.ebp;
    c.ebx = at(c.esp, 0x10);
    set_byte(g, at(c.esp, 0x2c), 1)?;
    g.call(c, 0x0d_0620, 0xdb6b1).map_err(Into::into)
}

/// Look at one child: a biped among them clears the "none alive" byte.
fn destroy_child(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x20))?;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(3);
    c.edx = g.u32(at(c.esi, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    let object_type = byte(g, at(c.edx, 0xaa))?;
    set_low8(&mut c.ecx, object_type);
    c.eax = 1;
    c.eax = shl(c, c.eax, c.ecx);
    test8(c, c.eax & 1);
    if !equal(c) {
        set_byte(g, at(c.esp, 0x2c), c.ebx)?;
    }
    c.edx = at(c.esp, 0x10);
    g.call(c, 0x0d_0690, 0xdb6ee).map_err(Into::into)
}

fn destroy_object(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, 0x45_dc20)?;
    c.ebp = and(c, c.ebp, 0xffff);
    c.eax = c.ebp;
    c.ecx = c.eax.wrapping_mul(3);
    c.esi = g.u32(at(c.esi, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    let flags = byte(g, at(c.esi, 0x10b))? & 0xef;
    set_byte(g, at(c.esi, 0x10b), flags)?;
    test8(c, flags);
    let body = g.u32(at(c.esi, 0xec))?;
    comiss(c, 0xdb716, 0, body)?;
    if above(c) {
        store_ss(c, g, 0, at(c.esi, 0xec))?;
    }
    c.ecx = sx16(half(g, at(c.edi, 0x120))?);
    c.eax = sx16(half(g, at(c.edi, 0x122))?);
    c.ecx >>= 3;
    c.eax = add(c, c.eax, c.edi);
    cmp(c, c.ecx, c.ebx);
    if !less_or_equal(c) {
        c.eax = add(c, c.eax, 2);
        loop {
            let state = byte(g, c.eax)?;
            cmp8(c, state, c.ebx);
            if above(c) {
                set_byte(g, c.eax, c.ebx)?;
                set_half(g, at(c.eax, 4), c.ebx)?;
            }
            c.eax = add(c, c.eax, 8);
            c.ecx = dec(c, c.ecx, 32);
            if equal(c) {
                break;
            }
        }
    }
    destroy_tail(c, g)
}

fn destroy_tail(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = pop(c, g)?;
    destroy_end(c, g)
}

fn destroy_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x18);
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn destroy_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xdb6b1 => {
            c.edx = c.ebx;
            g.call(c, 0x0d_0690, 0xdb6b8).map_err(Into::into)
        }
        0xdb6b8 => {
            c.ebx = zero(c);
            test8(c, c.eax);
            if equal(c) {
                destroy_object(c, g)
            } else {
                destroy_child(c, g)
            }
        }
        _ => {
            test8(c, c.eax);
            if !equal(c) {
                return destroy_child(c, g);
            }
            let alone = byte(g, at(c.esp, 0x2c))?;
            cmp8(c, alone, c.ebx);
            if equal(c) {
                destroy_tail(c, g)
            } else {
                destroy_object(c, g)
            }
        }
    }
}

pub(super) fn collision_regions(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = 0x447c;
    g.call(c, 0x32_0560, 0xdb81a).map_err(Into::into)
}

fn collision_setup(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x4488))?;
    c.eax = c.ebp;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.ecx = g.u32(c.eax)?;
    c.edx = g.u32(TAGS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.eax = g.u32(at(at(c.ecx, c.edx), 8))?;
    c.ecx = g.u32(at(c.esp, 0x448c))?;
    push(c, g, c.edi)?;
    c.edi = 1;
    c.edi = shl(c, c.edi, c.ecx);
    g.set_u32(at(c.esp, 0x34), c.eax)?;
    c.eax = g.u32(at(c.eax, 0x38))?;
    cmp(c, c.eax, u32::MAX);
    c.ebx = c.edi;
    if equal(c) {
        return collision_end(c, g);
    }
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(at(c.eax, c.edx), 8))?;
    let model = g.u32(at(c.eax, 0x24))?;
    cmp(c, model, u32::MAX);
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    if equal(c) {
        return collision_end(c, g);
    }
    push(c, g, c.esi)?;
    push(c, g, 1)?;
    push(c, g, c.ebp)?;
    c.esi = at(c.esp, 0x4c);
    g.call(c, 0x18_1a80, 0xdb897).map_err(Into::into)
}

fn collision_pass(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x28))?;
    c.ecx = g.u32(at(c.eax, 0x24))?;
    c.edx = g.u32(TAGS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.eax = g.u32(at(at(c.ecx, c.edx), 8))?;
    c.edi = at(c.esp, 0x20);
    set_byte(g, at(c.esp, 0x13), 0)?;
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    g.call(c, 0x1e_b110, 0xdb8ec).map_err(Into::into)
}

fn collision_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x20))?;
    c.ecx = at(c.esp, 0x30);
    c.edx = at(c.esp, 0x24);
    g.call(c, 0x1e_b1b0, 0xdb901).map_err(Into::into)
}

/// The end of one walk: another pass while the last one set a new bit.
fn collision_pass_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let changed = byte(g, at(c.esp, 0x13))?;
    set_low8(&mut c.eax, changed);
    test8(c, changed);
    if !equal(c) {
        return collision_pass(c, g);
    }
    c.esi = pop(c, g)?;
    collision_end(c, g)
}

fn collision_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.eax = c.ebx;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x447c);
    g.ret(c, 8).map_err(Into::into)
}

fn collision_step(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = at(c.esp, 0x20);
    g.call(c, 0x1e_b160, 0xdbb13).map_err(Into::into)
}

fn collision_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = sx16(half(g, at(c.esp, 0x26))?);
    let count = g.u32(c.eax)?;
    cmp(c, c.ecx, count);
    if !less(c) {
        return collision_pass_end(c, g);
    }
    c.edx = g.u32(at(c.eax, 4))?;
    c.esi = c.ecx;
    let stride = g.u32(at(c.esp, 0x30))?;
    c.esi = imul(c, c.esi, stride);
    c.esi = add(c, c.esi, c.edx);
    if equal(c) {
        return collision_pass_end(c, g);
    }
    push(c, g, c.ecx)?;
    c.ecx = sx16(half(g, at(c.esp, 0x28))?);
    push(c, g, c.ecx)?;
    c.eax = c.ebp;
    g.call(c, 0x0d_b4c0, 0xdb92e).map_err(Into::into)
}

fn collision_nodes(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax);
    if !equal(c) {
        return collision_step(c, g);
    }
    let first = half(g, at(c.esi, 4))?;
    set_low16(&mut c.eax, first);
    cmp16(c, first, 0xffff);
    if equal(c) {
        return collision_step(c, g);
    }
    c.edx = zero(c);
    let second = half(g, at(c.esi, 6))?;
    set_low16(&mut c.edx, second);
    cmp16(c, second, 0xffff);
    g.set_u32(at(c.esp, 0x34), c.edx)?;
    if equal(c) {
        return collision_step(c, g);
    }
    c.edi = sx16(c.eax);
    c.ebp = zero(c);
    g.set_u32(at(c.esp, 0x2c), c.edi)?;
    collision_pairs(c, g)?;
    c.ebp = g.u32(at(c.esp, 0x4490))?;
    collision_step(c, g)
}

/// Load the number of bodies in `region` (`-1`: the whole model), with the
/// flags of the caller's test for `-1`.
fn region_count(c: &mut CpuAbi, g: &Guest, region: u32) -> Fault {
    c.eax = if equal(c) {
        g.u32(at(c.esp, 0x4488))?
    } else {
        c.eax = region;
        c.eax = imul(c, c.eax, 0x44);
        g.u32(at(at(c.esp, c.eax), 0x88))?
    };
    Ok(())
}

/// Join the two regions of one constraint: each pair of their bodies.
fn collision_pairs(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    loop {
        cmp(c, c.edi, u32::MAX);
        g.set_u32(at(c.esp, 0x14), c.ebp)?;
        region_count(c, g, c.edi)?;
        cmp(c, c.ebp, c.eax);
        if !less(c) {
            return Ok(());
        }
        c.esi = zero(c);
        loop {
            c.ecx = sx16(c.edx);
            cmp(c, c.ecx, u32::MAX);
            g.set_u32(at(c.esp, 0x18), c.esi)?;
            region_count(c, g, c.ecx)?;
            cmp(c, c.esi, c.eax);
            if !less(c) {
                break;
            }
            collision_pair(c, g)?;
            c.edx = g.u32(at(c.esp, 0x34))?;
            c.esi = inc(c, c.esi);
        }
        c.ebp = inc(c, c.ebp);
    }
}

/// One pair of bodies: set both bits when exactly one is already set.
fn collision_pair(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    cmp(c, c.edi, u32::MAX);
    let first = if equal(c) {
        byte(g, at(at(c.esp, c.ebp), 0x4448))?
    } else {
        c.edx = c.edi;
        c.edx = imul(c, c.edx, 0x44);
        c.edx = add(c, c.edx, c.ebp);
        byte(g, at(at(c.esp, c.edx), 0x48))?
    };
    set_low8(&mut c.eax, first);
    cmp(c, c.ecx, u32::MAX);
    c.eax = sx8(c.eax);
    let second = if equal(c) {
        byte(g, at(at(c.esp, c.esi), 0x4448))?
    } else {
        c.ecx = imul(c, c.ecx, 0x44);
        c.ecx = add(c, c.ecx, c.esi);
        byte(g, at(at(c.esp, c.ecx), 0x48))?
    };
    set_low8(&mut c.ecx, second);
    cmp(c, c.eax, u32::MAX);
    c.edx = sx8(c.ecx);
    if equal(c) {
        return Ok(());
    }
    cmp(c, c.edx, u32::MAX);
    if equal(c) {
        return Ok(());
    }
    c.ecx = g.u32(at(c.esp, 0x3c))?;
    c.ecx = g.u32(at(c.ecx, 0x3c))?;
    c.esi = g.u32(TAGS)?;
    c.eax = c.eax.wrapping_mul(9);
    c.edx = c.edx.wrapping_mul(9);
    c.eax = shl(c, c.eax, 4);
    c.eax = add(c, c.eax, c.ecx);
    c.edx = shl(c, c.edx, 4);
    c.edx = add(c, c.edx, c.ecx);
    c.ecx = g.u32(at(c.esp, 0x38))?;
    c.ecx = g.u32(at(c.ecx, 0x38))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.esi = g.u32(at(at(c.ecx, c.esi), 8))?;
    c.ecx = g.u32(at(c.esi, 0x70))?;
    c.ebx = or(c, c.ebx, u32::MAX);
    c.edi = zero(c);
    test(c, c.ecx);
    g.set_u32(at(c.esp, 0x40), c.ebx)?;
    if !less_or_equal(c) {
        c.ebp = g.u32(at(c.esi, 0x74))?;
        let name = half(g, at(c.eax, 2))?;
        set_low16(&mut c.eax, name);
        c.ebp = add(c, c.ebp, 5);
        loop {
            let entry = sx8(byte(g, c.ebp)?);
            set_low16(&mut c.ebx, entry);
            cmp16(c, c.ebx, c.eax);
            if equal(c) {
                c.ebx = c.edi;
                break;
            }
            c.edi = inc(c, c.edi);
            c.ebp = add(c, c.ebp, 0x10);
            cmp(c, c.edi, c.ecx);
            if !less(c) {
                c.ebx = g.u32(at(c.esp, 0x40))?;
                break;
            }
        }
    }
    c.edi = g.u32(at(c.esi, 0x70))?;
    c.ecx = or(c, c.ecx, u32::MAX);
    c.eax = zero(c);
    test(c, c.edi);
    if !less_or_equal(c) {
        c.esi = g.u32(at(c.esi, 0x74))?;
        let name = half(g, at(c.edx, 2))?;
        set_low16(&mut c.edx, name);
        c.esi = add(c, c.esi, 5);
        loop {
            let entry = sx8(byte(g, c.esi)?);
            set_low16(&mut c.ebp, entry);
            cmp16(c, c.ebp, c.edx);
            if equal(c) {
                c.ecx = c.eax;
                break;
            }
            c.eax = inc(c, c.eax);
            c.esi = add(c, c.esi, 0x10);
            cmp(c, c.eax, c.edi);
            if !less(c) {
                break;
            }
        }
    }
    cmp(c, c.ebx, u32::MAX);
    let mut known = !equal(c);
    if known {
        cmp(c, c.ecx, u32::MAX);
        known = !equal(c);
    }
    let mut join = false;
    if known {
        c.edx = 1;
        c.edx = shl(c, c.edx, c.ecx);
        c.ecx = c.ebx;
        c.ebx = g.u32(at(c.esp, 0x1c))?;
        c.eax = 1;
        c.eax = shl(c, c.eax, c.ecx);
        c.esi = c.edx;
        c.ecx = c.eax;
        c.ecx = and(c, c.ecx, c.ebx);
        c.ecx = neg(c, c.ecx);
        c.ecx = sbb_self(c);
        c.esi = and(c, c.esi, c.ebx);
        c.ecx = neg(c, c.ecx);
        c.esi = neg(c, c.esi);
        c.esi = sbb_self(c);
        c.esi = neg(c, c.esi);
        c.ecx ^= c.esi;
        test(c, c.ecx);
        join = !equal(c);
    } else {
        c.ebx = g.u32(at(c.esp, 0x1c))?;
    }
    c.ebp = g.u32(at(c.esp, 0x14))?;
    c.esi = g.u32(at(c.esp, 0x18))?;
    c.edi = g.u32(at(c.esp, 0x2c))?;
    if join {
        c.eax = or(c, c.eax, c.edx);
        c.edx = g.u32(at(c.esp, 0x34))?;
        c.ebx = or(c, c.ebx, c.eax);
        g.set_u32(at(c.esp, 0x1c), c.ebx)?;
        set_byte(g, at(c.esp, 0x13), 1)?;
    }
    Ok(())
}

pub(super) fn collision_regions_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xdb81a => collision_setup(c, g),
        0xdb897 => {
            c.edx = g.u32(at(c.esp, 0x28))?;
            c.eax = g.u32(at(c.edx, 0x24))?;
            c.ecx = g.u32(TAGS)?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = shl(c, c.eax, 4);
            c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
            c.ebx = or(c, c.ebx, c.edi);
            g.set_u32(at(c.esp, 0x3c), c.edx)?;
            g.set_u32(at(c.esp, 0x1c), c.ebx)?;
            collision_pass(c, g)
        }
        0xdb901 => collision_entry(c, g),
        0xdb92e => collision_nodes(c, g),
        _ => collision_next(c, g),
    }
}

/// The least material damage rank over the object's model permutations.
pub(super) fn weakest(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x1c);
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.ecx = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(c.ecx)?;
    push(c, g, c.ebx)?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebp)?;
    c.eax = shl(c, c.eax, 4);
    push(c, g, c.esi)?;
    c.esi = g.u32(TAGS)?;
    c.eax = g.u32(at(at(c.eax, c.esi), 8))?;
    c.eax = g.u32(at(c.eax, 0x38))?;
    cmp(c, c.eax, u32::MAX);
    c.ebp = 0x7fff_ffff;
    g.set_u32(at(c.esp, 0xc), c.ebp)?;
    c.ebx = c.ebp;
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    if equal(c) {
        return weakest_none(c, g);
    }
    c.edx = g.u32(at(c.ecx, 0xb4))?;
    cmp(c, c.edx, u32::MAX);
    if equal(c) {
        return weakest_none(c, g);
    }
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = g.u32(at(at(c.ecx, c.esi), 8))?;
    c.ecx = g.u32(at(c.ecx, 0x24))?;
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return weakest_none(c, g);
    }
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = g.u32(at(at(c.ecx, c.esi), 8))?;
    c.edx = and(c, c.edx, 0xffff);
    g.set_u32(at(c.esp, 0x18), c.ecx)?;
    c.ecx = c.edx.wrapping_mul(5);
    c.edx = g.u32(0x51_e9b8)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.edx, 0x44))?;
    c.ecx = shl(c, c.ecx, 5);
    c.edx = g.u32(at(at(c.ecx, c.edi), 0x74))?;
    c.ecx = add(c, c.ecx, c.edi);
    test(c, c.edx);
    if less_or_equal(c) {
        return weakest_end(c, g);
    }
    c.edi = g.u32(at(c.ecx, 0x70))?;
    c.edi = add(c, c.edi, 0x48);
    g.set_u32(at(c.esp, 0x14), c.edi)?;
    g.set_u32(at(c.esp, 0x18), c.edx)?;
    weakest_region(c, g)
}

fn weakest_region(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.edi, 4))?;
        c.esi = zero(c);
        test(c, c.ecx);
        g.set_u32(at(c.esp, 0x28), c.ecx)?;
        if !less_or_equal(c) {
            c.ecx = g.u32(at(c.esp, 0x1c))?;
            c.edx = g.u32(c.edi)?;
            c.ebp = g.u32(at(c.ecx, 0x3c))?;
            g.set_u32(at(c.esp, 0x20), c.edx)?;
            return weakest_body(c, g);
        }
        if !weakest_advance(c, g)? {
            return weakest_end(c, g);
        }
    }
}

fn weakest_body(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.esp, 0x20))?;
        c.ecx = sx8(byte(g, at(c.ecx, c.esi))?);
        c.ecx = c.ecx.wrapping_mul(9);
        c.ecx = shl(c, c.ecx, 4);
        c.edx = sx16(half(g, at(c.ecx, c.ebp))?);
        c.ecx = add(c, c.ecx, c.ebp);
        cmp(c, c.edx, c.ebx);
        if less(c) {
            c.edi = sx16(half(g, at(c.ecx, 2))?);
            c.ebx = c.edx;
            return g.call(c, 0x16_d890, 0xdbc33).map_err(Into::into);
        }
        if !weakest_next_body(c, g)? {
            return weakest_region_end(c, g);
        }
    }
}

fn weakest_next_body(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.esp, 0x28))?;
    c.esi = inc(c, c.esi);
    cmp(c, c.esi, c.ecx);
    Ok(less(c))
}

fn weakest_region_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = g.u32(at(c.esp, 0x10))?;
    if weakest_advance(c, g)? {
        weakest_region(c, g)
    } else {
        weakest_end(c, g)
    }
}

fn weakest_advance(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.esp, 0x18))?;
    c.edi = add(c, c.edi, 0x60);
    c.ecx = dec(c, c.ecx, 32);
    g.set_u32(at(c.esp, 0x14), c.edi)?;
    g.set_u32(at(c.esp, 0x18), c.ecx)?;
    Ok(!equal(c))
}

fn weakest_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    weakest_none(c, g)
}

fn weakest_none(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.eax = c.ebp;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x1c);
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn weakest_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.edi = g.u32(at(c.esp, 0x14))?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x24))?;
    if weakest_next_body(c, g)? {
        weakest_body(c, g)
    } else {
        weakest_region_end(c, g)
    }
}
