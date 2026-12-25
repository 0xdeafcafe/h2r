//! `hkWorldObject`: the `{key, value}` property list at `+0x30`, the user data
//! at `+0x28` and the base constructor. Copy and search loops walk a guest
//! `i32` count once.

use super::*;

/// Removes the property with the key, closing up those after it, and returns
/// its value through the first argument, or zero.
pub(super) fn remove_property(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 8);
    push_at(cpu, mem, pc + 3, cpu.ebx)?;
    push_at(cpu, mem, 0x31_23a4, cpu.ebp)?;
    push_at(cpu, mem, 0x31_23a5, cpu.esi)?;
    cpu.esi = read(cpu, mem, 0x31_23a6, cpu.ecx.wrapping_add(0x34))?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.esi);
    push_at(cpu, mem, 0x31_23ad, cpu.edi)?;
    if cpu.esi as i32 > 0 {
        cpu.edi = read(cpu, mem, 0x31_23b0, cpu.ecx.wrapping_add(0x30))?;
        cpu.ebx = stack(cpu, mem, 0x31_23b3, 0x20)?;
        cpu.edx = cpu.edi;
        loop {
            let key = read(cpu, mem, 0x31_23c0, cpu.edx)?;
            sub_flags(cpu, key, cpu.ebx, 32);
            if key == cpu.ebx {
                return close_up(cpu, mem);
            }
            cpu.eax = inc(cpu, cpu.eax);
            cpu.edx = add(cpu, cpu.edx, 8);
            if !compare_less(cpu, cpu.eax, cpu.esi) {
                break;
            }
        }
    }
    cpu.eax = stack(cpu, mem, 0x31_23cc, 0x1c)?;
    cpu.edi = pop_at(cpu, mem, 0x31_23d0)?;
    cpu.esi = pop_at(cpu, mem, 0x31_23d1)?;
    cpu.ebp = pop_at(cpu, mem, 0x31_23d2)?;
    write(cpu, mem, 0x31_23d3, cpu.eax, 0)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_23d9)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, 0x31_23dd, 8)
}

fn close_up(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let count = cpu.ecx.wrapping_add(0x34);
    cpu.ebp = read(cpu, mem, 0x31_23e0, count)?;
    let at = cpu.edi.wrapping_add(cpu.eax.wrapping_mul(8));
    cpu.edx = read(cpu, mem, 0x31_23e3, at)?;
    cpu.edi = read(cpu, mem, 0x31_23e6, at.wrapping_add(4))?;
    cpu.ebp = dec(cpu, cpu.ebp);
    cpu.esi = cpu.ebp;
    sub_flags(cpu, cpu.eax, cpu.esi, 32);
    let last = !less(cpu.eax, cpu.esi);
    write(cpu, mem, 0x31_23ef, cpu.esp.wrapping_add(0x10), cpu.edx)?;
    write(cpu, mem, 0x31_23f3, count, cpu.ebp)?;
    cpu.edx = cpu.eax;
    if !last {
        loop {
            cpu.eax = read(cpu, mem, 0x31_2400, cpu.ecx.wrapping_add(0x30))?;
            let at = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(8));
            cpu.esi = read(cpu, mem, 0x31_2403, at.wrapping_add(8))?;
            cpu.eax = at;
            write(cpu, mem, 0x31_240a, cpu.eax, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x31_240c, cpu.eax.wrapping_add(0xc))?;
            write(cpu, mem, 0x31_240f, cpu.eax.wrapping_add(4), cpu.esi)?;
            cpu.eax = read(cpu, mem, 0x31_2412, count)?;
            cpu.edx = inc(cpu, cpu.edx);
            if !compare_less(cpu, cpu.edx, cpu.eax) {
                break;
            }
        }
    }
    cpu.eax = stack(cpu, mem, 0x31_241a, 0x1c)?;
    write(cpu, mem, 0x31_241e, cpu.eax, cpu.edi)?;
    cpu.edi = pop_at(cpu, mem, 0x31_2420)?;
    cpu.esi = pop_at(cpu, mem, 0x31_2421)?;
    cpu.ebp = pop_at(cpu, mem, 0x31_2422)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_2423)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, 0x31_2427, 8)
}

/// Fills a construction info with the user data, the type byte and the
/// properties, appended to those it holds.
pub(super) fn get_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x31_2430 {
        push_at(cpu, mem, pc, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x31_2431, 8)?;
        push_at(cpu, mem, 0x31_2435, cpu.esi)?;
        push_at(cpu, mem, 0x31_2436, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.eax = read(cpu, mem, 0x31_2439, cpu.edi.wrapping_add(0xc))?;
        write(cpu, mem, 0x31_243c, cpu.ebx.wrapping_add(4), cpu.eax)?;
        let kind = byte(cpu, mem, 0x31_243f, cpu.edi.wrapping_add(0x24))?;
        cpu.ecx = cpu.ecx & !0xff | u32::from(kind);
        set_byte(cpu, mem, 0x31_2442, cpu.ebx.wrapping_add(8), kind)?;
        cpu.eax = read(cpu, mem, 0x31_2445, cpu.ebx.wrapping_add(0x14))?;
        cpu.ecx = read(cpu, mem, 0x31_2448, cpu.edi.wrapping_add(0x34))?;
        cpu.esi = cpu.ebx.wrapping_add(0xc);
        if let Some(out) = reserve_for(cpu, mem, cpu.ecx, 8, cpu.esi, 0x31_245f)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    cpu.ecx = read(cpu, mem, 0x31_246b, cpu.edi.wrapping_add(0x34))?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.ecx);
    if cpu.ecx as i32 <= 0 {
        cpu.edx = read(cpu, mem, 0x31_24a8, cpu.edi.wrapping_add(0x28))?;
        cpu.edi = pop_at(cpu, mem, 0x31_24ab)?;
        cpu.esi = pop_at(cpu, mem, 0x31_24ac)?;
        write(cpu, mem, 0x31_24ad, cpu.ebx, cpu.edx)?;
        cpu.ebx = pop_at(cpu, mem, 0x31_24af)?;
        return ret(cpu, mem, 0x31_24b0, 4);
    }
    push_at(cpu, mem, 0x31_2474, cpu.ebp)?;
    loop {
        cpu.edx = read(cpu, mem, 0x31_2475, cpu.edi.wrapping_add(0x30))?;
        cpu.ebx = read(cpu, mem, 0x31_2478, cpu.esi.wrapping_add(4))?;
        cpu.ebp = read(cpu, mem, 0x31_247b, cpu.esi)?;
        cpu.ecx = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(8));
        cpu.edx = read(cpu, mem, 0x31_2480, cpu.ecx)?;
        cpu.ecx = read(cpu, mem, 0x31_2482, cpu.ecx.wrapping_add(4))?;
        let to = cpu.ebp.wrapping_add(cpu.ebx.wrapping_mul(8));
        write(cpu, mem, 0x31_2485, to, cpu.edx)?;
        write(cpu, mem, 0x31_2489, to.wrapping_add(4), cpu.ecx)?;
        let size = read(cpu, mem, 0x31_248d, cpu.esi.wrapping_add(4))?;
        let grown = inc(cpu, size);
        write(cpu, mem, 0x31_248d, cpu.esi.wrapping_add(4), grown)?;
        cpu.ecx = read(cpu, mem, 0x31_2490, cpu.edi.wrapping_add(0x34))?;
        cpu.eax = inc(cpu, cpu.eax);
        if !compare_less(cpu, cpu.eax, cpu.ecx) {
            break;
        }
    }
    cpu.eax = read(cpu, mem, 0x31_2498, cpu.edi.wrapping_add(0x28))?;
    cpu.ecx = stack(cpu, mem, 0x31_249b, 0x14)?;
    cpu.ebp = pop_at(cpu, mem, 0x31_249f)?;
    cpu.edi = pop_at(cpu, mem, 0x31_24a0)?;
    cpu.esi = pop_at(cpu, mem, 0x31_24a1)?;
    write(cpu, mem, 0x31_24a2, cpu.ecx, cpu.eax)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_24a4)?;
    ret(cpu, mem, 0x31_24a5, 4)
}

/// Takes the user data and replaces the properties from a construction info.
pub(super) fn update_from_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x31_24c0 {
        cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(0x28))?;
        push_at(cpu, mem, 0x31_24c3, cpu.ebx)?;
        push_at(cpu, mem, 0x31_24c4, cpu.esi)?;
        cpu.esi = stack(cpu, mem, 0x31_24c5, 0xc)?;
        cpu.eax = read(cpu, mem, 0x31_24c9, cpu.esi)?;
        sub_flags(cpu, cpu.edx, cpu.eax, 32);
        let same = cpu.edx == cpu.eax;
        push_at(cpu, mem, 0x31_24cd, cpu.edi)?;
        if !same {
            write(cpu, mem, 0x31_24d0, cpu.ecx.wrapping_add(0x28), cpu.eax)?;
        }
        cpu.eax = read(cpu, mem, 0x31_24d3, cpu.ecx.wrapping_add(0x38))?;
        cpu.ebx = read(cpu, mem, 0x31_24d6, cpu.esi.wrapping_add(0x10))?;
        cpu.edi = cpu.ecx.wrapping_add(0x30);
        if let Some(out) = reserve_for(cpu, mem, cpu.ebx, 8, cpu.edi, 0x31_24ed)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    write(cpu, mem, 0x31_24f9, cpu.edi.wrapping_add(4), cpu.ebx)?;
    cpu.ecx = read(cpu, mem, 0x31_24fc, cpu.esi.wrapping_add(0x10))?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.ecx);
    if cpu.ecx as i32 > 0 {
        loop {
            cpu.ecx = read(cpu, mem, 0x31_2505, cpu.esi.wrapping_add(0xc))?;
            let offset = cpu.eax.wrapping_mul(8);
            cpu.edx = read(cpu, mem, 0x31_2508, cpu.ecx.wrapping_add(offset))?;
            cpu.ebx = read(cpu, mem, 0x31_250b, cpu.edi)?;
            cpu.ecx = cpu.ecx.wrapping_add(offset);
            cpu.ecx = read(cpu, mem, 0x31_2510, cpu.ecx.wrapping_add(4))?;
            let to = cpu.ebx.wrapping_add(offset);
            write(cpu, mem, 0x31_2513, to, cpu.edx)?;
            write(cpu, mem, 0x31_2516, to.wrapping_add(4), cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x31_251a, cpu.esi.wrapping_add(0x10))?;
            cpu.eax = inc(cpu, cpu.eax);
            if !compare_less(cpu, cpu.eax, cpu.ecx) {
                break;
            }
        }
    }
    cpu.edi = pop_at(cpu, mem, 0x31_2522)?;
    cpu.esi = pop_at(cpu, mem, 0x31_2523)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_2524)?;
    ret(cpu, mem, 0x31_2525, 4)
}

/// Appends `(key, value)` unless the key is already held.
pub(super) fn add_property(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x31_2530 {
        cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(0x34))?;
        push_at(cpu, mem, 0x31_2533, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x31_2534, 8)?;
        push_at(cpu, mem, 0x31_2538, cpu.esi)?;
        cpu.eax = zero(cpu);
        test(cpu, cpu.edx);
        push_at(cpu, mem, 0x31_253d, cpu.edi)?;
        if cpu.edx as i32 > 0 {
            cpu.esi = read(cpu, mem, 0x31_2540, cpu.ecx.wrapping_add(0x30))?;
            loop {
                let key = read(cpu, mem, 0x31_2543, cpu.esi)?;
                sub_flags(cpu, key, cpu.ebx, 32);
                if key == cpu.ebx {
                    return added(cpu, mem);
                }
                cpu.eax = inc(cpu, cpu.eax);
                cpu.esi = add(cpu, cpu.esi, 8);
                if !compare_less(cpu, cpu.eax, cpu.edx) {
                    break;
                }
            }
        }
        cpu.eax = read(cpu, mem, 0x31_254f, cpu.ecx.wrapping_add(0x38))?;
        cpu.edi = stack(cpu, mem, 0x31_2552, 0x14)?;
        cpu.esi = cpu.ecx.wrapping_add(0x30);
        cpu.ecx = read(cpu, mem, 0x31_2559, cpu.esi.wrapping_add(4))?;
        if let Some(out) = reserve_if_full(cpu, mem, 8, cpu.esi, 0x31_2565)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.ecx = read(cpu, mem, 0x31_2570, cpu.esi.wrapping_add(4))?;
    cpu.edx = read(cpu, mem, 0x31_2573, cpu.esi)?;
    let to = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
    write(cpu, mem, 0x31_2575, to, cpu.ebx)?;
    write(cpu, mem, 0x31_2578, to.wrapping_add(4), cpu.edi)?;
    let size = read(cpu, mem, 0x31_257c, cpu.esi.wrapping_add(4))?;
    let grown = inc(cpu, size);
    write(cpu, mem, 0x31_257c, cpu.esi.wrapping_add(4), grown)?;
    added(cpu, mem)
}

fn added(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x31_257f)?;
    cpu.esi = pop_at(cpu, mem, 0x31_2580)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_2581)?;
    ret(cpu, mem, 0x31_2582, 8)
}

/// The base constructor: empty arrays, a reference on the shape, then the
/// construction info's user data and properties.
pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x31_2590 {
        cpu.ecx = stack(cpu, mem, 0x31_2615, 0xc)?;
        cpu.edi = pop_at(cpu, mem, 0x31_2619)?;
        cpu.eax = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x31_261c)?;
        write(cpu, mem, 0x31_261d, cpu.fs_base, cpu.ecx)?;
        cpu.esp = add(cpu, cpu.esp, 0x10);
        return ret(cpu, mem, 0x31_2627, 4);
    }
    enter_frame(cpu, mem, pc, REFERENCES[5])?;
    push_at(cpu, mem, 0x31_25a5, cpu.ecx)?;
    push_at(cpu, mem, 0x31_25a6, cpu.esi)?;
    cpu.esi = cpu.ecx;
    push_at(cpu, mem, 0x31_25a9, cpu.edi)?;
    write(cpu, mem, 0x31_25aa, cpu.esp.wrapping_add(8), cpu.esi)?;
    set_word(cpu, mem, 0x31_25ae, cpu.esi.wrapping_add(6), 1)?;
    cpu.edx = stack(cpu, mem, 0x31_25b4, 0x1c)?;
    write(cpu, mem, 0x31_25b8, cpu.esi, 0x41_3790)?;
    cpu.eax = zero(cpu);
    write(cpu, mem, 0x31_25c0, cpu.esi.wrapping_add(8), cpu.eax)?;
    let kind = byte(cpu, mem, 0x31_25c3, cpu.edx.wrapping_add(8))?;
    cpu.ecx = kind as i8 as u32;
    cpu.edi = read(cpu, mem, 0x31_25c7, cpu.edx.wrapping_add(4))?;
    for (pc, offset, value) in [
        (0x31_25ca, 0xc, cpu.edi),
        (0x31_25cd, 0x14, 0),
        (0x31_25d0, 0x18, 0),
        (0x31_25d3, 0x10, u32::MAX),
        (0x31_25da, 0x1c, 0),
        (0x31_25dd, 0x24, cpu.ecx),
        (0x31_25e0, 0x20, 0),
        (0x31_25e3, 0x28, 0),
        (0x31_25e6, 0x2c, 0),
    ] {
        write(cpu, mem, pc, cpu.esi.wrapping_add(offset), value)?;
    }
    write(cpu, mem, 0x31_25e9, cpu.esp.wrapping_add(0x14), cpu.eax)?;
    write(cpu, mem, 0x31_25ed, cpu.esi.wrapping_add(0x30), cpu.eax)?;
    write(cpu, mem, 0x31_25f0, cpu.esi.wrapping_add(0x34), cpu.eax)?;
    write(cpu, mem, 0x31_25f3, cpu.esi.wrapping_add(0x38), 0x8000_0000)?;
    cpu.ecx = read(cpu, mem, 0x31_25fa, cpu.esi.wrapping_add(0xc))?;
    sub_flags(cpu, cpu.ecx, cpu.eax, 32);
    let shaped = cpu.ecx != cpu.eax;
    set_byte(cpu, mem, 0x31_25ff, cpu.esp.wrapping_add(0x14), 1)?;
    write(cpu, mem, 0x31_2604, cpu.esi.wrapping_add(0x2c), cpu.esi)?;
    if shaped {
        increment_word(cpu, mem, 0x31_2609, cpu.ecx.wrapping_add(6))?;
    }
    push_at(cpu, mem, 0x31_260d, cpu.edx)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x31_2610, UPDATE_FROM_INFO, 0x31_2615)
}
