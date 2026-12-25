//! Merging one sorted array of broad phase pair records into another: ESI is
//! the destination `{data, size, capacity}` and the argument the source. The
//! destination's own records are first copied to a scratch buffer. A record is
//! ordered by the key at `+4` of the object its first word points to, then of
//! its second; a source record equal to a copied one releases its agent
//! (`+8`) and is dropped.
//!
//! Every pass of the merge advances one of the two read indices towards its
//! count.
//!
//! Stack slots, from ESP after the frame: `+0xc` records written, `+0x10`
//! source offset, `+0x14` copy index, `+0x18` destination offset, `+0x1c` copy
//! offset, `+0x20` duplicates, `+0x24` the scratch buffer.

use super::*;

pub(super) fn merge(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_ed40 => start(cpu, mem),
        0x30_ed68 => size_scratch(cpu, mem),
        0x30_ed93 => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            copy_out(cpu, mem)
        }
        0x30_edff => {
            cpu.edx = stack(cpu, mem, pc, 0x34)?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            walk(cpu, mem, true)
        }
        0x30_eed9 => {
            cpu.eax = read(cpu, mem, pc, cpu.edi)?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, 0x30_eedd, cpu.eax, 0x10, 0x30_eee0)
        }
        0x30_eee0 => {
            cpu.ecx = stack(cpu, mem, pc, 0x10)?;
            cpu.eax = stack(cpu, mem, 0x30_eee4, 0x20)?;
            cpu.ecx = add(cpu, cpu.ecx, 0x10);
            cpu.ebp = inc(cpu, cpu.ebp);
            cpu.eax = inc(cpu, cpu.eax);
            write(cpu, mem, 0x30_eeed, cpu.esp.wrapping_add(0x10), cpu.ecx)?;
            write(cpu, mem, 0x30_eef1, cpu.esp.wrapping_add(0x20), cpu.eax)?;
            if more_copies(cpu, mem)? {
                walk(cpu, mem, false)
            } else {
                size_tail(cpu, mem)
            }
        }
        0x30_ef6f => {
            cpu.edx = stack(cpu, mem, pc, 0x34)?;
            cpu.ecx = stack(cpu, mem, 0x30_ef73, 0x18)?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            copy_tail(cpu, mem)
        }
        _ => finish(cpu, mem),
    }
}

fn start(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    enter_frame(cpu, mem, 0x30_ed40, REFERENCES[2])?;
    cpu.esp = sub(cpu, cpu.esp, 0x2c);
    cpu.eax = read(cpu, mem, 0x30_ed58, cpu.esi.wrapping_add(4))?;
    push_at(cpu, mem, 0x30_ed5b, cpu.ebx)?;
    push_at(cpu, mem, 0x30_ed5c, cpu.ebp)?;
    push_at(cpu, mem, 0x30_ed5d, cpu.edi)?;
    push_at(cpu, mem, 0x30_ed5e, cpu.eax)?;
    cpu.ecx = cpu.esp.wrapping_add(0x28);
    call(cpu, mem, 0x30_ed63, NEW_PAIR_BUFFER, 0x30_ed68)
}

fn size_scratch(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x30_ed68, 0x2c)?;
    cpu.edi = read(cpu, mem, 0x30_ed6c, cpu.esi.wrapping_add(4))?;
    cpu.ebp = zero(cpu);
    cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
    let fits = !compare_less(cpu, cpu.eax, cpu.edi);
    write(cpu, mem, 0x30_ed78, cpu.esp.wrapping_add(0x40), cpu.ebp)?;
    if !fits {
        cpu.eax = add(cpu, cpu.eax, cpu.eax);
        if !compare_less(cpu, cpu.edi, cpu.eax) {
            cpu.eax = cpu.edi;
        }
        push_at(cpu, mem, 0x30_ed86, 0x10)?;
        push_at(cpu, mem, 0x30_ed88, cpu.eax)?;
        cpu.eax = cpu.esp.wrapping_add(0x2c);
        push_at(cpu, mem, 0x30_ed8d, cpu.eax)?;
        return call(cpu, mem, 0x30_ed8e, RESERVE, 0x30_ed93);
    }
    copy_out(cpu, mem)
}

fn copy_out(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x30_ed96, cpu.esi.wrapping_add(4))?;
    cpu.edx = cpu.edi;
    cpu.ecx = zero(cpu);
    sub_flags(cpu, cpu.eax, cpu.ebp, 32);
    let empty = cpu.eax as i32 <= cpu.ebp as i32;
    write(cpu, mem, 0x30_ed9f, cpu.esp.wrapping_add(0x28), cpu.edx)?;
    if !empty {
        cpu.eax = zero(cpu);
        loop {
            cpu.edx = read(cpu, mem, 0x30_eda7, cpu.esi)?;
            cpu.edi = stack(cpu, mem, 0x30_eda9, 0x24)?;
            cpu.edx = add(cpu, cpu.edx, cpu.eax);
            cpu.ebx = read(cpu, mem, 0x30_edaf, cpu.edx)?;
            cpu.edi = add(cpu, cpu.edi, cpu.eax);
            write(cpu, mem, 0x30_edb3, cpu.edi, cpu.ebx)?;
            for (load, store, at) in [(0x30_edb5, 0x30_edb8, 4), (0x30_edbb, 0x30_edbe, 8)] {
                cpu.ebx = read(cpu, mem, load, cpu.edx.wrapping_add(at))?;
                write(cpu, mem, store, cpu.edi.wrapping_add(at), cpu.ebx)?;
            }
            cpu.edx = read(cpu, mem, 0x30_edc1, cpu.edx.wrapping_add(0xc))?;
            write(cpu, mem, 0x30_edc4, cpu.edi.wrapping_add(0xc), cpu.edx)?;
            cpu.edx = read(cpu, mem, 0x30_edc7, cpu.esi.wrapping_add(4))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, 0x10);
            if !compare_less(cpu, cpu.ecx, cpu.edx) {
                break;
            }
        }
        cpu.edx = stack(cpu, mem, 0x30_edd2, 0x28)?;
    }
    cpu.ebx = stack(cpu, mem, 0x30_edd6, 0x48)?;
    cpu.eax = read(cpu, mem, 0x30_edda, cpu.esi.wrapping_add(4))?;
    cpu.edi = read(cpu, mem, 0x30_eddd, cpu.ebx.wrapping_add(4))?;
    cpu.edi = add(cpu, cpu.edi, cpu.eax);
    cpu.eax = read(cpu, mem, 0x30_ede2, cpu.esi.wrapping_add(8))?;
    if let Some(out) = reserve_for(cpu, mem, cpu.edi, 0x10, cpu.esi, 0x30_edf6)? {
        return Ok(out);
    }
    walk(cpu, mem, true)
}

/// Compares the copy index with the copy count, reloading the registers the
/// loop head and tail expect.
fn more_copies(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = stack(cpu, mem, 0x30_ef31, 0x28)?;
    let index = stack(cpu, mem, 0x30_ef35, 0x14)?;
    let more = compare_less(cpu, index, cpu.edx);
    cpu.ecx = stack(cpu, mem, 0x30_ef39, 0xc)?;
    cpu.ebx = stack(cpu, mem, 0x30_ef3d, 0x48)?;
    Ok(more)
}

/// The merge loop, entered for the first time when `enter` is set.
fn walk(cpu: &mut CpuAbi, mem: &mut Guest, enter: bool) -> Step {
    if enter {
        cpu.ecx = zero(cpu);
        sub_flags(cpu, cpu.edx, cpu.ebp, 32);
        let empty = cpu.edx as i32 <= cpu.ebp as i32;
        write(cpu, mem, 0x30_ee0a, cpu.esi.wrapping_add(4), cpu.edi)?;
        for (pc, slot, value) in [
            (0x30_ee0d, 0x14, cpu.ebp),
            (0x30_ee11, 0xc, cpu.ecx),
            (0x30_ee15, 0x20, cpu.ebp),
        ] {
            write(cpu, mem, pc, cpu.esp.wrapping_add(slot), value)?;
        }
        if empty {
            return size_tail(cpu, mem);
        }
        for (pc, slot) in [(0x30_ee1f, 0x18), (0x30_ee23, 0x10), (0x30_ee27, 0x1c)] {
            write(cpu, mem, pc, cpu.esp.wrapping_add(slot), cpu.ebp)?;
        }
    }
    loop {
        let count = read(cpu, mem, 0x30_ee30, cpu.ebx.wrapping_add(4))?;
        if !compare_less(cpu, cpu.ebp, count) {
            break;
        }
        cpu.eax = read(cpu, mem, 0x30_ee39, cpu.ebx)?;
        cpu.ecx = stack(cpu, mem, 0x30_ee3b, 0x10)?;
        cpu.edx = stack(cpu, mem, 0x30_ee3f, 0x24)?;
        cpu.edi = read(cpu, mem, 0x30_ee43, cpu.eax.wrapping_add(cpu.ecx))?;
        cpu.eax = add(cpu, cpu.eax, cpu.ecx);
        cpu.ecx = stack(cpu, mem, 0x30_ee48, 0x1c)?;
        cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
        cpu.edx = read(cpu, mem, 0x30_ee4e, cpu.ecx)?;
        cpu.ebx = read(cpu, mem, 0x30_ee50, cpu.edx.wrapping_add(4))?;
        let key = read(cpu, mem, 0x30_ee53, cpu.edi.wrapping_add(4))?;
        sub_flags(cpu, cpu.ebx, key, 32);
        let mut copy_first = cpu.ebx < key;
        if !copy_first {
            cpu.edx = cpu.ebx;
            let key = read(cpu, mem, 0x30_ee5a, cpu.edi.wrapping_add(4))?;
            sub_flags(cpu, cpu.edx, key, 32);
            if cpu.edx == key {
                cpu.edx = read(cpu, mem, 0x30_ee5f, cpu.ecx.wrapping_add(4))?;
                cpu.edi = read(cpu, mem, 0x30_ee62, cpu.eax.wrapping_add(4))?;
                cpu.edx = read(cpu, mem, 0x30_ee65, cpu.edx.wrapping_add(4))?;
                let key = read(cpu, mem, 0x30_ee68, cpu.edi.wrapping_add(4))?;
                sub_flags(cpu, cpu.edx, key, 32);
                copy_first = cpu.edx < key;
                cpu.edx = cpu.edx & !0xff | u32::from(copy_first);
                test_byte(cpu, copy_first.into());
            }
        }
        if copy_first {
            take_copy(cpu, mem)?;
        } else if duplicate(cpu, mem)? {
            cpu.eax = read(cpu, mem, 0x30_eecc, cpu.eax.wrapping_add(8))?;
            cpu.edx = read(cpu, mem, 0x30_eecf, cpu.eax)?;
            cpu.edi = read(cpu, mem, 0x30_eed1, cpu.eax.wrapping_add(8))?;
            cpu.ecx = cpu.eax;
            return virtual_call(cpu, mem, 0x30_eed6, cpu.edx, 0x14, 0x30_eed9);
        } else {
            take_source(cpu, mem)?;
        }
        if !more_copies(cpu, mem)? {
            break;
        }
    }
    size_tail(cpu, mem)
}

/// Whether both keys of the copied record at ECX and the source record at EAX
/// match.
fn duplicate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = read(cpu, mem, 0x30_eeb2, cpu.ecx)?;
    cpu.edi = read(cpu, mem, 0x30_eeb4, cpu.eax)?;
    cpu.edx = read(cpu, mem, 0x30_eeb6, cpu.edx.wrapping_add(4))?;
    let key = read(cpu, mem, 0x30_eeb9, cpu.edi.wrapping_add(4))?;
    sub_flags(cpu, cpu.edx, key, 32);
    if cpu.edx != key {
        return Ok(false);
    }
    cpu.ecx = read(cpu, mem, 0x30_eebe, cpu.ecx.wrapping_add(4))?;
    cpu.edx = read(cpu, mem, 0x30_eec1, cpu.eax.wrapping_add(4))?;
    cpu.ecx = read(cpu, mem, 0x30_eec4, cpu.ecx.wrapping_add(4))?;
    let key = read(cpu, mem, 0x30_eec7, cpu.edx.wrapping_add(4))?;
    sub_flags(cpu, cpu.ecx, key, 32);
    Ok(cpu.ecx == key)
}

fn take_copy(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.edx = read(cpu, mem, 0x30_ee72, cpu.esi)?;
    cpu.edi = read(cpu, mem, 0x30_ee74, cpu.ecx)?;
    cpu.eax = stack(cpu, mem, 0x30_ee76, 0x18)?;
    cpu.ebx = stack(cpu, mem, 0x30_ee7a, 0x14)?;
    cpu.edx = add(cpu, cpu.edx, cpu.eax);
    write(cpu, mem, 0x30_ee80, cpu.edx, cpu.edi)?;
    for (load, store, at) in [(0x30_ee82, 0x30_ee85, 4), (0x30_ee88, 0x30_ee8b, 8)] {
        cpu.edi = read(cpu, mem, load, cpu.ecx.wrapping_add(at))?;
        write(cpu, mem, store, cpu.edx.wrapping_add(at), cpu.edi)?;
    }
    cpu.ecx = read(cpu, mem, 0x30_ee8e, cpu.ecx.wrapping_add(0xc))?;
    cpu.edi = stack(cpu, mem, 0x30_ee91, 0x1c)?;
    write(cpu, mem, 0x30_ee95, cpu.edx.wrapping_add(0xc), cpu.ecx)?;
    cpu.edx = stack(cpu, mem, 0x30_ee98, 0xc)?;
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.edi = add(cpu, cpu.edi, 0x10);
    cpu.edx = inc(cpu, cpu.edx);
    cpu.eax = add(cpu, cpu.eax, 0x10);
    write(cpu, mem, 0x30_eea4, cpu.esp.wrapping_add(0x14), cpu.ebx)?;
    write(cpu, mem, 0x30_eea8, cpu.esp.wrapping_add(0x1c), cpu.edi)?;
    write(cpu, mem, 0x30_eeac, cpu.esp.wrapping_add(0x18), cpu.eax)?;
    write(cpu, mem, 0x30_ef2d, cpu.esp.wrapping_add(0xc), cpu.edx)
}

fn take_source(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.edx = read(cpu, mem, 0x30_eef7, cpu.esi)?;
    cpu.edi = read(cpu, mem, 0x30_eef9, cpu.eax)?;
    cpu.ecx = stack(cpu, mem, 0x30_eefb, 0x18)?;
    cpu.edx = add(cpu, cpu.edx, cpu.ecx);
    write(cpu, mem, 0x30_ef01, cpu.edx, cpu.edi)?;
    for (load, store, at) in [(0x30_ef03, 0x30_ef06, 4), (0x30_ef09, 0x30_ef0c, 8)] {
        cpu.edi = read(cpu, mem, load, cpu.eax.wrapping_add(at))?;
        write(cpu, mem, store, cpu.edx.wrapping_add(at), cpu.edi)?;
    }
    cpu.eax = read(cpu, mem, 0x30_ef0f, cpu.eax.wrapping_add(0xc))?;
    cpu.edi = stack(cpu, mem, 0x30_ef12, 0x10)?;
    write(cpu, mem, 0x30_ef16, cpu.edx.wrapping_add(0xc), cpu.eax)?;
    cpu.edx = stack(cpu, mem, 0x30_ef19, 0xc)?;
    cpu.edi = add(cpu, cpu.edi, 0x10);
    cpu.ebp = inc(cpu, cpu.ebp);
    cpu.edx = inc(cpu, cpu.edx);
    cpu.ecx = add(cpu, cpu.ecx, 0x10);
    write(cpu, mem, 0x30_ef25, cpu.esp.wrapping_add(0x10), cpu.edi)?;
    write(cpu, mem, 0x30_ef29, cpu.esp.wrapping_add(0x18), cpu.ecx)?;
    write(cpu, mem, 0x30_ef2d, cpu.esp.wrapping_add(0xc), cpu.edx)
}

/// Sizes the destination for what either side has left, less the duplicates.
fn size_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x30_ef47, cpu.ebx.wrapping_add(4))?;
    cpu.edi = cpu.edx;
    let duplicates = stack(cpu, mem, 0x30_ef4c, 0x20)?;
    cpu.edi = sub(cpu, cpu.edi, duplicates);
    cpu.edi = add(cpu, cpu.edi, cpu.eax);
    cpu.eax = read(cpu, mem, 0x30_ef52, cpu.esi.wrapping_add(8))?;
    if let Some(out) = reserve_for(cpu, mem, cpu.edi, 0x10, cpu.esi, 0x30_ef66)? {
        return Ok(out);
    }
    copy_tail(cpu, mem)
}

fn copy_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x30_ef7a, 0x14)?;
    sub_flags(cpu, cpu.eax, cpu.edx, 32);
    let (index, total) = (cpu.eax, cpu.edx);
    write(cpu, mem, 0x30_ef80, cpu.esi.wrapping_add(4), cpu.edi)?;
    if index == total {
        let count = read(cpu, mem, 0x30_ef85, cpu.ebx.wrapping_add(4))?;
        if compare_less(cpu, cpu.ebp, count) {
            cpu.eax = cpu.ebp;
            cpu.ecx = shl(cpu, cpu.ecx, 4);
            cpu.eax = shl(cpu, cpu.eax, 4);
            let mut first = true;
            loop {
                if !first {
                    cpu.ebx = stack(cpu, mem, 0x30_ef94, 0x48)?;
                }
                first = false;
                cpu.edx = read(cpu, mem, 0x30_ef98, cpu.ebx)?;
                cpu.edi = read(cpu, mem, 0x30_ef9a, cpu.esi)?;
                cpu.edx = add(cpu, cpu.edx, cpu.eax);
                cpu.ebx = read(cpu, mem, 0x30_ef9e, cpu.edx)?;
                cpu.edi = add(cpu, cpu.edi, cpu.ecx);
                write(cpu, mem, 0x30_efa2, cpu.edi, cpu.ebx)?;
                for (load, store, at) in [(0x30_efa4, 0x30_efa7, 4), (0x30_efaa, 0x30_efad, 8)] {
                    cpu.ebx = read(cpu, mem, load, cpu.edx.wrapping_add(at))?;
                    write(cpu, mem, store, cpu.edi.wrapping_add(at), cpu.ebx)?;
                }
                cpu.edx = read(cpu, mem, 0x30_efb0, cpu.edx.wrapping_add(0xc))?;
                write(cpu, mem, 0x30_efb3, cpu.edi.wrapping_add(0xc), cpu.edx)?;
                cpu.edx = stack(cpu, mem, 0x30_efb6, 0x48)?;
                cpu.edi = read(cpu, mem, 0x30_efba, cpu.edx.wrapping_add(4))?;
                cpu.ebp = inc(cpu, cpu.ebp);
                cpu.eax = add(cpu, cpu.eax, 0x10);
                cpu.ecx = add(cpu, cpu.ecx, 0x10);
                if !compare_less(cpu, cpu.ebp, cpu.edi) {
                    break;
                }
            }
        }
    } else if less(index, total) {
        cpu.edx = stack(cpu, mem, 0x30_efcc, 0x14)?;
        cpu.eax = cpu.edx;
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.eax = shl(cpu, cpu.eax, 4);
        loop {
            cpu.edi = stack(cpu, mem, 0x30_efd8, 0x24)?;
            cpu.ebx = read(cpu, mem, 0x30_efdc, cpu.esi)?;
            cpu.edi = add(cpu, cpu.edi, cpu.eax);
            cpu.ebp = read(cpu, mem, 0x30_efe0, cpu.edi)?;
            cpu.ebx = add(cpu, cpu.ebx, cpu.ecx);
            write(cpu, mem, 0x30_efe4, cpu.ebx, cpu.ebp)?;
            for (load, store, at) in [(0x30_efe6, 0x30_efe9, 4), (0x30_efec, 0x30_efef, 8)] {
                cpu.ebp = read(cpu, mem, load, cpu.edi.wrapping_add(at))?;
                write(cpu, mem, store, cpu.ebx.wrapping_add(at), cpu.ebp)?;
            }
            cpu.edi = read(cpu, mem, 0x30_eff2, cpu.edi.wrapping_add(0xc))?;
            write(cpu, mem, 0x30_eff5, cpu.ebx.wrapping_add(0xc), cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x30_eff8, 0x28)?;
            cpu.edx = inc(cpu, cpu.edx);
            cpu.eax = add(cpu, cpu.eax, 0x10);
            cpu.ecx = add(cpu, cpu.ecx, 0x10);
            if !compare_less(cpu, cpu.edx, cpu.edi) {
                break;
            }
        }
    }
    cpu.ecx = cpu.esp.wrapping_add(0x24);
    write(cpu, mem, 0x30_f00b, cpu.esp.wrapping_add(0x40), u32::MAX)?;
    call(cpu, mem, 0x30_f013, FREE_PAIR_BUFFER, 0x30_f018)
}

fn finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 0x30_f018, 0x38)?;
    cpu.edi = pop_at(cpu, mem, 0x30_f01c)?;
    cpu.ebp = pop_at(cpu, mem, 0x30_f01d)?;
    cpu.ebx = pop_at(cpu, mem, 0x30_f01e)?;
    write(cpu, mem, 0x30_f01f, cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x38);
    ret(cpu, mem, 0x30_f029, 0)
}
