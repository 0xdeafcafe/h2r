//! Creation, component updates and weapon event payloads.
use super::*;

pub(super) fn encode_creation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_2380 {
        push(c, m, c.ecx)?;
        c.eax = stack(c, m, 12)?;
        push(c, m, c.edi)?;
        c.edi = stack(c, m, 0x18)?;
        push(c, m, c.eax)?;
        m.set_u32(local(c, 8), c.ecx)?;
        return m.call(c, 0x0a_6660, 0x0a_2394);
    }
    c.edi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn decode_creation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_23a0 {
        push(c, m, c.ecx)?;
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 16)?;
        push(c, m, c.edi)?;
        c.edi = stack(c, m, 0x18)?;
        c.eax = c.edi;
        m.set_u32(local(c, 8), c.ecx)?;
        return m.call(c, 0x0a_6810, 0x0a_23b6);
    }
    c.ecx = m.u32(at(c.edi, 4))?;
    c.edi = m.u32(at(c.edi, 16))?;
    c.ecx = shl(c, c.ecx, 3);
    let ok = c.edi as i32 <= c.ecx as i32 && c.eax as u8 != 0;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    set_low(&mut c.eax, ok as u8);
    logic8(c, ok as u8);
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn update_bits(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_23f0 {
        push(c, m, c.ecx)?;
        c.ecx = stack(c, m, 12)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(c.ecx)?;
        c.edx = local(c, 16);
        return m.call(c, 0x0a_6900, 0x0a_2404);
    }
    let mask = c.esi;
    let mut bits = (stack(c, m, 16)? as i32).wrapping_add(1);
    if mask & 0x400 != 0 {
        bits = bits.min(12)
    }
    bits = bits.wrapping_add(3);
    if mask & FLAGS != 0 {
        bits = bits.min(18)
    }
    if mask & REGISTRATION != 0 {
        bits = bits.min(19)
    }
    c.esi = pop(c, m)?;
    logic(c, mask & AMMO);
    let output = stack(c, m, 16)?;
    if mask & AMMO != 0 {
        cmp(c, bits as u32, 40);
        if bits <= 40 {
            c.edx = output;
        }
        bits = bits.min(40)
    }
    c.eax = bits as u32;
    m.set_u32(output, c.eax)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn fire_bits(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = stack(c, m, 4)?;
    c.eax = m.u32(at(c.eax, 0x18))?;
    c.ecx = stack(c, m, 12)?;
    m.set_u32(c.ecx, 15)?;
    let node = m.u8(at(c.eax, 12))?;
    set_low(&mut c.edx, node);
    if node != 0 {
        m.set_u32(c.ecx, 59)?
    }
    let linked = m.u8(at(c.eax, 0x38))?;
    set_low(&mut c.edx, linked);
    logic8(c, linked);
    if linked != 0 {
        let bits = add(c, m.u32(c.ecx)?, 19);
        m.set_u32(c.ecx, bits)?;
    }
    m.ret(c, 12)
}

pub(super) fn lossy(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_27f0 {
        push(c, m, c.ecx)?;
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 16)?;
        push(c, m, c.edi)?;
        c.edi = stack(c, m, 16)?;
        m.set_u32(local(c, 8), c.ecx)?;
        c.eax = c.esi;
        c.ecx = c.edi;
        return m.call(c, 0x0a_7180, 0x0a_2808);
    }
    let a = at(c.esi, 0x9c);
    let b = at(c.edi, 0x9c);
    // Compare |a-b| strictly below one quantization step in x87 precision.
    if test_al(c) {
        x87(c, m, 0x0a_280c, &[0xd9, 0x86, 0x9c, 0, 0, 0], a)?;
        x87(c, m, 0x0a_2812, &[0xd8, 0xa7, 0x9c, 0, 0, 0], b)?;
        x87(c, m, 0x0a_2818, &[0xd9, 0xe1], b)?;
        x87(c, m, 0x0a_281a, &[0xd9, 5, 0x64, 0xe2, 0x45, 0], 0x45_e264)?;
        x87(c, m, 0x0a_2820, &[0xdf, 0xf1], 0x45_e264)?;
        x87(c, m, 0x0a_2822, &[0xdd, 0xd8], 0x45_e264)?;
        if c.eflags & 0x41 == 0 {
            set_low(&mut c.eax, 1)
        } else {
            clear_low(c, |c| &mut c.eax)
        }
    } else {
        clear_low(c, |c| &mut c.eax)
    }
    c.xmm[0] = [0; 16];
    store(c, m, a, 0)?;
    store(c, m, b, 0)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}

fn read_bits(c: &mut CpuAbi, m: &mut Guest, bits: u32, resume: u32) -> Step {
    push(c, m, bits)?;
    m.call(c, 0x19_59c0, resume)
}

fn mark(c: &mut CpuAbi, m: &mut Guest, mask: u32) -> Fault {
    let value = logic(c, m.u32(c.esi)? | mask);
    m.set_u32(c.esi, value)
}

pub(super) fn decode_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_26d0 => {
            c.eax = stack(c, m, 4)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x18)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x14)?;
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 0x24)?;
            for v in [c.ebp, c.eax, c.ecx] {
                push(c, m, v)?
            }
            c.eax = c.edi;
            return m.call(c, 0x0a_0640, 0x0a_26ee);
        }
        0x0a_26ee => {
            let ok = test_al(c);
            set_low(&mut c.ebx, ok as u8);
            return m.call(c, 0x19_57d0, 0x0a_26f8);
        }
        0x0a_26f8 | 0x0a_2703 => {
            if pc == 0x0a_26f8 {
                if test_al(c) {
                    return read_bits(c, m, 4, 0x0a_2703);
                }
            } else {
                m.set_u8(at(c.ebp, 0x94), c.eax as u8)?;
                mark(c, m, FLAGS)?;
            }
            return m.call(c, 0x19_57d0, 0x0a_2714);
        }
        0x0a_2714 | 0x0a_271f => {
            if pc == 0x0a_2714 {
                if test_al(c) {
                    return read_bits(c, m, 5, 0x0a_271f);
                }
            } else {
                c.eax = dec(c, c.eax);
                set_word(m, at(c.ebp, 0x96), c.eax as u16)?;
                mark(c, m, REGISTRATION)?;
                let id = word(m, at(c.ebp, 0x96))?;
                set_low_word(&mut c.eax, id);
                cmp16(c, id, 0xffff);
                if id != 0xffff {
                    if c.ebx as u8 == 0 || id >= 9 {
                        clear_low(c, |c| &mut c.ebx)
                    } else {
                        cmp16(c, id, 9);
                        set_low(&mut c.ebx, 1)
                    }
                }
            }
            return m.call(c, 0x19_57d0, 0x0a_2754);
        }
        0x0a_2754 => {
            if test_al(c) {
                return read_bits(c, m, 8, 0x0a_275f);
            }
        }
        0x0a_275f | 0x0a_276d => {
            let (bits, field, resume) = if pc == 0x0a_275f {
                (11, 0x98, 0x0a_276d)
            } else {
                (7, 0x9a, 0x0a_277b)
            };
            push(c, m, bits)?;
            set_word(m, at(c.ebp, field), c.eax as u16)?;
            return m.call(c, 0x19_59c0, resume);
        }
        _ => {
            if c.eax == 0 {
                c.xmm[0] = [0; 16]
            } else if c.eax as i32 >= 126 {
                load(c, m, 0, 0x45_dbc0)?;
            } else {
                c.ecx = 126u32.wrapping_sub(c.eax);
                sse(c, 0x0a_279a, SseOp::Cvtsi2ss, 0, c.ecx)?;
                sse(c, 0x0a_279e, SseOp::MulSs, 0, m.u32(0x45_dbd8)?)?;
                sse(c, 0x0a_27a6, SseOp::Cvtsi2ss, 1, c.eax)?;
                sse(
                    c,
                    0x0a_27aa,
                    SseOp::AddSs,
                    0,
                    u128::from_le_bytes(c.xmm[1]) as u32,
                )?;
                sse(c, 0x0a_27ae, SseOp::MulSs, 0, m.u32(0x45_e264)?)?;
            }
            store(c, m, at(c.ebp, 0x9c), 0)?;
            mark(c, m, AMMO)?;
        }
    }
    let mut ok = c.ebx as u8 != 0;
    if ok {
        c.edx = m.u32(at(c.edi, 4))?;
        c.eax = m.u32(at(c.edi, 16))?;
        c.edx = shl(c, c.edx, 3);
        cmp(c, c.eax, c.edx);
        ok = c.eax as i32 <= c.edx as i32;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    if ok {
        set_low(&mut c.eax, 1)
    } else {
        clear_low(c, |c| &mut c.eax)
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 20)
}

/// Fixed-width payload writes all use the same out-of-range diagnostic.
/// Its scratch string and the caller's stack cleanup remain observable.
#[derive(Clone, Copy)]
enum Stream {
    Update,
    Fire,
    Slot,
    Effect,
}

fn write_field(
    c: &mut CpuAbi,
    m: &mut Guest,
    stream: Stream,
    bits: u32,
    warned: u32,
    resume: u32,
    pc: u32,
) -> Step {
    if pc == warned {
        release(c, 12);
    } else {
        let limit = 1 << bits;
        cmp(c, c.edi, limit);
        if c.edi >= limit {
            for v in [limit, c.edi, 0x45_3e78] {
                push(c, m, v)?;
            }
            let (offset, byte) = match stream {
                Stream::Update => (0x58, c.ebx as u8),
                Stream::Effect => (0x18, 0),
                _ => (0x1c, 0),
            };
            c.esi = local(c, offset);
            m.set_u8(c.esi, byte)?;
            return m.call(c, 0x0b_66f0, warned);
        }
    }
    let output = match stream {
        Stream::Update => c.ebp,
        Stream::Fire => {
            if matches!(resume, 0x0a_2925 | 0x0a_3316) {
                c.ebx = stack(c, m, 0x11c)?;
            }
            c.ebx
        }
        Stream::Slot => {
            if resume == 0x0a_2fc4 {
                c.ebp = stack(c, m, 0x11c)?;
            }
            c.ebp
        }
        Stream::Effect => {
            c.esi = stack(c, m, 0x118)?;
            c.esi
        }
    };
    push(c, m, bits)?;
    c.edx = c.edi;
    c.eax = output;
    m.call(c, 0x19_5720, resume)
}

fn finish_component(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    c.edi = local(c, 0x18);
    m.call(c, 0x0b_5760, resume)
}

pub(super) fn encode_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_2470 => {
            c.eax = stack(c, m, 0x14)?;
            c.edx = stack(c, m, 12)?;
            reserve(c, 0x13c);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x160)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x150)?;
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 0x16c)?;
            c.edi = add(c, c.edi, 3);
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            c.eax = stack(c, m, 0x158)?;
            push(c, m, c.edx)?;
            c.edx = c.esi & 0x7ff;
            push(c, m, c.eax)?;
            c.eax = c.ebp;
            c.ebx = logic(c, 0);
            return m.call(c, 0x0a_0540, 0x0a_24b6);
        }
        0x0a_24b6 => {
            if test_al(c) && begin_components(c, m)? {
                c.edx = 0x45_2740;
                c.esi = local(c, 0x18);
                return m.call(c, 0x0b_56e0, 0x0a_2530);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            clear_low(c, |c| &mut c.eax);
        }
        0x0a_2530 | 0x0a_255c => {
            if pc == 0x0a_2530 {
                if !test_al(c) {
                    return finish_component(c, m, 0x0a_2573);
                }
                c.ecx = stack(c, m, 0x160)?;
                c.edi = m.u8(at(c.ecx, 0x94))?.into();
            }
            return write_field(c, m, Stream::Update, 4, 0x0a_255c, 0x0a_256a, pc);
        }
        0x0a_256a => return finish_component(c, m, 0x0a_2573),
        0x0a_2573 | 0x0a_25c8 => {
            let (label, index, resume) = if pc == 0x0a_2573 {
                (0x45_2728, 12, 0x0a_2584)
            } else {
                (0x45_2714, 13, 0x0a_25d9)
            };
            c.edx = label;
            c.ecx = index;
            c.esi = c.edi;
            return m.call(c, 0x0b_56e0, resume);
        }
        0x0a_2584 | 0x0a_25b1 => {
            if pc == 0x0a_2584 {
                if !test_al(c) {
                    return finish_component(c, m, 0x0a_25c8);
                }
                c.edx = stack(c, m, 0x160)?;
                c.edi = (word(m, at(c.edx, 0x96))? as i16 as i32 + 1) as u32;
            }
            return write_field(c, m, Stream::Update, 5, 0x0a_25b1, 0x0a_25bf, pc);
        }
        0x0a_25bf => return finish_component(c, m, 0x0a_25c8),
        0x0a_25d9 | 0x0a_260f => {
            if pc == 0x0a_25d9 {
                if !test_al(c) {
                    return finish_component(c, m, 0x0a_2692);
                }
                c.eax = stack(c, m, 0x160)?;
                c.edi = word(m, at(c.eax, 0x98))? as i16 as u32;
            }
            return write_field(c, m, Stream::Update, 8, 0x0a_260f, 0x0a_261d, pc);
        }
        0x0a_261d | 0x0a_264b => {
            if pc == 0x0a_261d {
                c.ecx = stack(c, m, 0x160)?;
                c.edi = word(m, at(c.ecx, 0x9a))? as i16 as u32;
            }
            return write_field(c, m, Stream::Update, 11, 0x0a_264b, 0x0a_2659, pc);
        }
        0x0a_2659 => {
            c.edx = stack(c, m, 0x160)?;
            load(c, m, 0, at(c.edx, 0x9c))?;
            sse(c, 0x0a_2668, SseOp::MulSs, 0, m.u32(0x45_e268)?)?;
            store(c, m, local(c, 0x14), 0)?;
            x87(c, m, 0x0a_2676, &[0xd9, 0x44, 0x24, 0x14], local(c, 0x14))?;
            x87(c, m, 0x0a_267a, &[0xdb, 0x5c, 0x24, 0x10], local(c, 0x10))?;
            c.edx = stack(c, m, 16)?;
            push(c, m, 7)?;
            return m.call(c, 0x19_5720, 0x0a_2689);
        }
        0x0a_2689 => return finish_component(c, m, 0x0a_2692),
        _ => {
            c.eax = stack(c, m, 0x158)?;
            c.edx = m.u32(c.eax)?;
            c.ecx = stack(c, m, 0x2c)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.edx = logic(c, c.edx | c.ecx);
            c.ebp = pop(c, m)?;
            m.set_u32(c.eax, c.edx)?;
            set_low(&mut c.eax, 1);
        }
    }
    c.ebx = pop(c, m)?;
    release(c, 0x13c);
    m.ret(c, 32)
}

fn begin_components(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.edx = stack(c, m, 0x16c)?;
    c.eax = m.u32(at(c.ebp, 4))? << 3;
    m.set_u32(local(c, 0x44), c.edx)?;
    c.eax = c.eax.wrapping_sub(m.u32(at(c.ebp, 16))?);
    c.esi &= 0x3800;
    let fits = c.eax as i32 >= c.edi as i32;
    set_low(&mut c.eax, fits as u8);
    cmp8(c, c.eax as u8, c.ebx as u8);
    c.ecx = 11;
    for (offset, value) in [
        (0x18, c.ebp),
        (0x1c, 11),
        (0x20, 3),
        (0x24, c.esi),
        (0x48, c.edi),
        (0x28, c.ebx),
        (0x2c, c.ebx),
        (0x30, c.ebx),
        (0x34, c.ebx),
        (0x3c, NONE),
        (0x40, c.ebx),
    ] {
        m.set_u32(local(c, offset), value)?;
    }
    m.set_u8(local(c, 0x38), c.eax as u8)?;
    Ok(c.eax as u8 != c.ebx as u8)
}

fn begin_event(c: &mut CpuAbi, m: &mut Guest, stream: Stream) -> Fault {
    reserve(c, 0x100);
    push(c, m, c.ebx)?;
    if matches!(stream, Stream::Slot | Stream::Effect) {
        c.ebx = stack(c, m, 0x10c)?
    }
    if !matches!(stream, Stream::Effect) {
        push(c, m, c.ebp)?;
    }
    if matches!(stream, Stream::Fire) {
        c.ebp = stack(c, m, 0x110)?
    }
    push(c, m, c.esi)?;
    push(c, m, c.edi)
}

fn end_event(c: &mut CpuAbi, m: &Guest) -> Step {
    restore(c, m)?;
    release(c, 0x100);
    m.ret(c, 12)
}

pub(super) fn encode_effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_3600 | 0x0a_362d => {
            if pc == 0x0a_3600 {
                begin_event(c, m, Stream::Effect)?;
                c.edi = m.u32(c.ebx)?;
            }
            write_field(c, m, Stream::Effect, 1, 0x0a_362d, 0x0a_3642, pc)
        }
        0x0a_3642 => {
            push(c, m, 1)?;
            c.eax = at(c.ebx, 4);
            push(c, m, c.esi)?;
            c.edi = 12;
            m.call(c, 0x08_6d20, 0x0a_3652)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            release(c, 0x100);
            m.ret(c, 12)
        }
    }
}

pub(super) fn encode_pickup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let (bits, warn, resume) = match pc {
        0x0a_32d0 | 0x0a_3301 => {
            if pc == 0x0a_32d0 {
                begin_event(c, m, Stream::Fire)?;
                c.edi = (word(m, c.ebp)? as i16 as i32 + 1) as u32;
            }
            (5, 0x0a_3301, 0x0a_3316)
        }
        0x0a_3316 | 0x0a_3336 => {
            if pc == 0x0a_3316 {
                c.edi = (m.u8(at(c.ebp, 2))? as i8 as i32 + 1) as u32
            }
            (3, 0x0a_3336, 0x0a_3344)
        }
        0x0a_3344 | 0x0a_3364 => {
            if pc == 0x0a_3344 {
                c.edi = (m.u8(at(c.ebp, 3))? as i8 as i32 + 1) as u32
            }
            (3, 0x0a_3364, 0x0a_3372)
        }
        0x0a_3372 | 0x0a_3390 => {
            if pc == 0x0a_3372 {
                c.edi = m.u32(at(c.ebp, 4))?
            }
            (3, 0x0a_3390, 0x0a_339e)
        }
        _ => return end_event(c, m),
    };
    write_field(c, m, Stream::Fire, bits, warn, resume, pc)
}

pub(super) fn encode_slot(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_2f80 | 0x0a_2faf => {
            if pc == 0x0a_2f80 {
                begin_event(c, m, Stream::Slot)?;
                c.edi = word(m, c.ebx)? as i16 as u32;
            }
            write_field(c, m, Stream::Slot, 1, 0x0a_2faf, 0x0a_2fc4, pc)
        }
        0x0a_2fc4 | 0x0a_2fe3 => {
            if pc == 0x0a_2fc4 {
                c.edi = word(m, at(c.ebx, 2))? as i16 as u32
            }
            write_field(c, m, Stream::Slot, 3, 0x0a_2fe3, 0x0a_2ff1, pc)
        }
        0x0a_2ff1 => {
            c.ecx = m.u32(at(c.ebx, 4))?;
            push(c, m, c.ebp)?;
            m.call(c, 0x0a_a8e0, 0x0a_2ffa)
        }
        _ => end_event(c, m),
    }
}

/// A flag always consumes one bit. Only a true flag in a stream with space
/// writes a byte. Bit positions use signed division, including for bad input.
fn write_presence(c: &mut CpuAbi, m: &mut Guest, field: u32) -> Result<bool, GuestFault> {
    let capacity = m.u32(at(c.ebx, 4))? << 3;
    c.ecx = m.u32(at(c.ebx, 16))?;
    let remaining = capacity.wrapping_sub(c.ecx);
    if field == 12 {
        c.eax = remaining
    } else {
        c.edx = remaining
    }
    if remaining as i32 >= 1 {
        set_low(&mut c.eax, m.u8(at(c.ebp, field))?);
        if c.eax as u8 != 0 {
            let bit = c.ecx as i32;
            c.edx = m.u32(c.ebx)?;
            c.eax = (bit / 8) as u32;
            c.ecx = (bit % 8) as u32;
            c.esi = at(c.eax, c.edx);
            let mask = 1u32.wrapping_shl(c.ecx) as u8;
            set_low(&mut c.eax, mask);
            m.set_u8(c.esi, m.u8(c.esi)? | mask)?;
        }
    }
    let pos = at(c.ebx, 16);
    let next = inc(c, m.u32(pos)?);
    m.set_u32(pos, next)?;
    set_low(&mut c.eax, m.u8(at(c.ebp, field))?);
    Ok(test_al(c))
}

pub(super) fn encode_fire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_28e0 | 0x0a_2910 => {
            if pc == 0x0a_28e0 {
                begin_event(c, m, Stream::Fire)?;
                c.edi = m.u32(c.ebp)?.wrapping_add(1);
            }
            write_field(c, m, Stream::Fire, 3, 0x0a_2910, 0x0a_2925, pc)
        }
        0x0a_2925 => {
            c.ecx = m.u32(at(c.ebp, 4))?;
            push(c, m, c.ebx)?;
            m.call(c, 0x0a_a8e0, 0x0a_292e)
        }
        0x0a_292e | 0x0a_294c => {
            if pc == 0x0a_292e {
                c.edi = m.u32(at(c.ebp, 8))?
            }
            write_field(c, m, Stream::Fire, 1, 0x0a_294c, 0x0a_295a, pc)
        }
        0x0a_295a | 0x0a_29c3 | 0x0a_29df => {
            if pc == 0x0a_29c3 || pc == 0x0a_295a && write_presence(c, m, 12)? {
                if pc == 0x0a_295a {
                    c.edi = word(m, at(c.ebp, 14))? as i16 as u32
                }
                return write_field(c, m, Stream::Fire, 8, 0x0a_29c3, 0x0a_29d1, pc);
            }
            c.eax = at(c.ebp, 0x28);
            c.edi = c.ebx;
            m.call(c, 0x0a_b5e0, 0x0a_29e9)
        }
        0x0a_29d1 => {
            c.ecx = at(c.ebp, 16);
            push(c, m, c.ecx)?;
            c.edi = 12;
            m.call(c, 0x08_6f10, 0x0a_29df)
        }
        0x0a_29e9 => {
            c.ecx = at(c.ebp, 0x1c);
            push(c, m, c.ebx)?;
            m.call(c, 0x19_4bc0, 0x0a_29f2)
        }
        0x0a_29f2 | 0x0a_2a54 => {
            if pc == 0x0a_29f2 {
                if !write_presence(c, m, 0x38)? {
                    return end_event(c, m);
                }
                c.edi = m.u32(at(c.ebp, 0x40))?;
            }
            write_field(c, m, Stream::Fire, 5, 0x0a_2a54, 0x0a_2a62, pc)
        }
        0x0a_2a62 => {
            c.eax = m.u32(at(c.ebp, 0x3c))?;
            push(c, m, c.ebx)?;
            m.call(c, 0x0b_5650, 0x0a_2a6b)
        }
        _ => end_event(c, m),
    }
}

fn begin_decode(c: &mut CpuAbi, m: &mut Guest, bits: u32, resume: u32) -> Step {
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = stack(c, m, 20)?;
    read_bits(c, m, bits, resume)
}

pub(super) fn decode_effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_3660 => begin_decode(c, m, 1, 0x0a_366d),
        0x0a_366d => {
            c.esi = stack(c, m, 16)?;
            m.set_u32(c.esi, c.eax)?;
            push(c, m, 12)?;
            c.eax = at(c.esi, 4);
            push(c, m, c.eax)?;
            c.eax = c.edi;
            m.call(c, 0x08_6e40, 0x0a_3680)
        }
        _ => {
            c.esi = m.u32(c.esi)?;
            c.eax = c.esi.min(1);
            cmp(c, c.eax, c.esi);
            c.edi = pop(c, m)?;
            c.eax = u32::from(c.esi <= 1);
            c.esi = pop(c, m)?;
            m.ret(c, 12)
        }
    }
}

fn dec_al(c: &mut CpuAbi) {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    let v = c.eax as u8;
    cmp8(c, v, 1);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    set_low(&mut c.eax, v.wrapping_sub(1));
}

pub(super) fn decode_pickup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_33b0 => begin_decode(c, m, 5, 0x0a_33bd),
        0x0a_33bd => {
            c.esi = stack(c, m, 16)?;
            c.eax = dec(c, c.eax);
            push(c, m, 3)?;
            set_word(m, c.esi, c.eax as u16)?;
            m.call(c, 0x19_59c0, 0x0a_33cc)
        }
        0x0a_33cc | 0x0a_33d8 => {
            let (field, resume) = if pc == 0x0a_33cc {
                (2, 0x0a_33d8)
            } else {
                (3, 0x0a_33e4)
            };
            dec_al(c);
            push(c, m, 3)?;
            m.set_u8(at(c.esi, field), c.eax as u8)?;
            m.call(c, 0x19_59c0, resume)
        }
        _ => {
            set_low(&mut c.ecx, m.u8(at(c.esi, 2))?);
            m.set_u32(at(c.esi, 4), c.eax)?;
            let slot_ok = |v: u8| v == 0xff || v < 4;
            let mut ok = slot_ok(c.ecx as u8);
            if ok {
                set_low(&mut c.ecx, m.u8(at(c.esi, 3))?);
                ok = slot_ok(c.ecx as u8) && c.eax < 8;
            }
            c.edi = pop(c, m)?;
            if ok {
                cmp(c, c.eax, 8);
                set_low(&mut c.eax, 1)
            } else {
                clear_low(c, |c| &mut c.eax)
            }
            c.esi = pop(c, m)?;
            m.ret(c, 12)
        }
    }
}

/// The nine-bit definition is one-based. Missing, empty and out-of-range
/// scenario tables all leave the definition handle at NONE.
fn definition_index(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.eax = dec(c, c.eax);
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(());
    }
    c.ecx = m.u32(SCENARIO)?;
    c.esi = NONE;
    logic(c, c.ecx);
    if c.ecx == 0 {
        return Ok(());
    }
    c.edx = m.u32(at(c.ecx, 0x3d8))?;
    logic(c, c.edx);
    if c.edx as i32 <= 0 {
        return Ok(());
    }
    if (c.eax as i32) < 0 {
        c.edx = 0;
        cmp(c, c.edx, c.eax);
        return Ok(());
    }
    c.edx -= 1;
    cmp(c, c.eax, c.edx);
    if c.eax > c.edx {
        cmp(c, c.edx, c.eax);
        return Ok(());
    }
    c.ecx = m.u32(at(c.ecx, 0x3dc))?;
    c.esi = m.u32(at(c.ecx, c.eax.wrapping_mul(4)))?;
    Ok(())
}

pub(super) fn decode_slot(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_3010 => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 0x18)?;
            read_bits(c, m, 1, 0x0a_301e)
        }
        0x0a_301e => {
            c.ebx = stack(c, m, 20)?;
            push(c, m, 3)?;
            set_word(m, c.ebx, c.eax as u16)?;
            m.call(c, 0x19_59c0, 0x0a_302c)
        }
        0x0a_302c => {
            push(c, m, 9)?;
            set_word(m, at(c.ebx, 2), c.eax as u16)?;
            c.esi = logic(c, NONE);
            m.call(c, 0x19_59c0, 0x0a_303a)
        }
        _ => {
            definition_index(c, m)?;
            set_low_word(&mut c.eax, word(m, c.ebx)?);
            m.set_u32(at(c.ebx, 4), c.esi)?;
            let ok = (c.eax as u16) < 2 && word(m, at(c.ebx, 2))? < 4;
            if ok {
                cmp16(c, word(m, at(c.ebx, 2))?, 4);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            if ok {
                set_low(&mut c.eax, 1)
            } else {
                clear_low(c, |c| &mut c.eax)
            }
            c.ebx = pop(c, m)?;
            m.ret(c, 12)
        }
    }
}

pub(super) fn decode_fire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_2a80 => {
            for v in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, v)?
            }
            c.edi = stack(c, m, 0x1c)?;
            push(c, m, 3)?;
            set_low(&mut c.ebx, 1);
            m.call(c, 0x19_59c0, 0x0a_2a91)
        }
        0x0a_2a91 => {
            c.ebp = stack(c, m, 0x18)?;
            c.eax = dec(c, c.eax);
            m.set_u32(c.ebp, c.eax)?;
            if c.eax != NONE && c.eax >= 4 {
                set_low(&mut c.ebx, 0)
            }
            push(c, m, 9)?;
            c.esi = logic(c, NONE);
            m.call(c, 0x19_59c0, 0x0a_2ab5)
        }
        0x0a_2ab5 => {
            definition_index(c, m)?;
            push(c, m, 1)?;
            m.set_u32(at(c.ebp, 4), c.esi)?;
            m.call(c, 0x19_59c0, 0x0a_2af6)
        }
        0x0a_2af6 => {
            m.set_u32(at(c.ebp, 8), c.eax)?;
            if c.ebx as u8 != 0 && c.eax < 2 {
                cmp(c, c.eax, 2);
                set_low(&mut c.ebx, 1)
            } else {
                clear_low(c, |c| &mut c.ebx)
            }
            m.call(c, 0x19_57d0, 0x0a_2b11)
        }
        0x0a_2b11 | 0x0a_2b33 => {
            if pc == 0x0a_2b11 {
                let node = test_al(c);
                m.set_u8(at(c.ebp, 12), c.eax as u8)?;
                if node {
                    return read_bits(c, m, 8, 0x0a_2b1f);
                }
            }
            c.esi = at(c.ebp, 0x28);
            c.eax = c.edi;
            m.call(c, 0x0a_b700, 0x0a_2b3d)
        }
        0x0a_2b1f => {
            c.edx = at(c.ebp, 16);
            set_word(m, at(c.ebp, 14), c.eax as u16)?;
            push(c, m, c.edx)?;
            c.eax = 12;
            c.ecx = c.edi;
            m.call(c, 0x08_6f50, 0x0a_2b33)
        }
        0x0a_2b3d => {
            if c.ebx as u8 != 0 && test_al(c) {
                set_low(&mut c.ebx, 1)
            } else {
                clear_low(c, |c| &mut c.ebx)
            }
            read_bits(c, m, 17, 0x0a_2b52)
        }
        0x0a_2b52 => {
            c.edx = at(c.ebp, 0x1c);
            c.ecx = c.eax;
            m.call(c, 0x24_f6b0, 0x0a_2b5c)
        }
        0x0a_2b5c => m.call(c, 0x19_57d0, 0x0a_2b61),
        0x0a_2b61 | 0x0a_2b82 => {
            if pc == 0x0a_2b61 {
                let linked = test_al(c);
                m.set_u8(at(c.ebp, 0x38), c.eax as u8)?;
                if linked {
                    return read_bits(c, m, 5, 0x0a_2b6f);
                }
            } else {
                c.eax = logic(c, ((c.eax & 0xff) << 28) | c.esi);
                m.set_u32(at(c.ebp, 0x3c), c.eax)?;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            set_low(&mut c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            m.ret(c, 12)
        }
        0x0a_2b6f => {
            push(c, m, 10)?;
            m.set_u32(at(c.ebp, 0x40), c.eax)?;
            m.call(c, 0x19_59c0, 0x0a_2b79)
        }
        _ => {
            push(c, m, 4)?;
            c.esi = c.eax;
            m.call(c, 0x19_59c0, 0x0a_2b82)
        }
    }
}
