use super::*;

pub(super) fn allocate_work(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x21_5454 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = zero(cpu);
            call(cpu, mem, 0x21_5457, 0x13_8800, 0x21_545c)
        }
        0x21_545c => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                return allocated(cpu, mem);
            }
            push_at(cpu, mem, 0x21_5460, 0x2f4)?;
            call(cpu, mem, 0x21_5465, ALLOCATE, 0x21_546a)
        }
        0x21_546a => {
            cpu.esi = cpu.eax;
            if test(cpu, cpu.esi) {
                let kind = byte(cpu, mem, 0x21_5470, cpu.esp.wrapping_add(0xc))?;
                set_al(cpu, kind);
                let count = read(cpu, mem, 0x21_5474, SAVES_IN_FLIGHT)?;
                let count = inc(cpu, count);
                write(cpu, mem, 0x21_5474, SAVES_IN_FLIGHT, count)?;
                let work = cpu.esi;
                set_byte(cpu, mem, 0x21_547a, work, 1)?;
                set_byte(cpu, mem, 0x21_547d, work.wrapping_add(2), 0)?;
                write(cpu, mem, 0x21_5481, work.wrapping_add(4), 4)?;
                set_byte(cpu, mem, 0x21_5488, work.wrapping_add(0x10d), kind)?;
                cpu.eax = read(cpu, mem, 0x21_548e, TIME)?;
                write(cpu, mem, 0x21_5493, work.wrapping_add(0x110), cpu.eax)?;
            }
            let pool = stack(cpu, mem, 0x21_5499, 8)?;
            compare(cpu, pool, 0);
            if pool != 0 && test(cpu, cpu.esi) {
                cpu.ecx = stack(cpu, mem, 0x21_54a4, 8)?;
                push_at(cpu, mem, 0x21_54a8, cpu.esi)?;
                return call(cpu, mem, 0x21_54a9, 0x21_5541, 0x21_54ae);
            }
            allocated(cpu, mem)
        }
        _ => allocated(cpu, mem),
    }
}

fn allocated(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x21_54b0)?;
    ret(cpu, mem, 0x21_54b1, 8)
}

pub(super) fn free_work(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x21_54b4 {
        let work = stack(cpu, mem, pc, 4)?;
        compare(cpu, work, 0);
        if work != 0 {
            let at = cpu.esp.wrapping_add(4);
            push_word(cpu, mem, 0x21_54bb, at)?;
            return call(cpu, mem, 0x21_54bf, FREE, 0x21_54c4);
        }
    } else {
        let count = read(cpu, mem, pc, SAVES_IN_FLIGHT)?;
        let count = dec(cpu, count);
        write(cpu, mem, pc, SAVES_IN_FLIGHT, count)?;
    }
    ret(cpu, mem, 0x21_54ca, 4)
}

pub(super) fn start_work(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x21_54cd => {
            set_byte(cpu, mem, pc, cpu.esi.wrapping_add(0x10c), cpu.ebx as u8)?;
            call(cpu, mem, 0x21_54d3, 0x13_8800, 0x21_54d8)
        }
        0x21_54d8 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = read(cpu, mem, 0x21_54dc, GAME)?;
                let mode = read(cpu, mem, 0x21_54e1, cpu.eax.wrapping_add(8))?;
                compare(cpu, mode, 3);
                if mode == 3 {
                    push_at(cpu, mem, 0x21_54e7, 4)?;
                    cpu.eax = pop_at(cpu, mem, 0x21_54e9)?;
                    return queue_work(cpu, mem);
                }
            }
            cpu.eax = cpu.ebx;
            call(cpu, mem, 0x21_54ee, 0x19_10b8, 0x21_54f3)
        }
        0x21_54f3 => queue_work(cpu, mem),
        _ => ret(cpu, mem, 0x21_5510, 4),
    }
}

fn queue_work(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    pushes(cpu, mem, &[(0x21_54f3, cpu.esi), (0x21_54f4, 0x21_55dc)])?;
    cpu.edx = zero(cpu);
    push_at(cpu, mem, 0x21_54fb, 0x21_5593)?;
    push_word(cpu, mem, 0x21_5500, cpu.esp.wrapping_add(0x10))?;
    cpu.edx = inc(cpu, cpu.edx);
    cpu.ecx = cpu.ebx;
    cpu.edx = shl(cpu, cpu.edx);
    pushes(cpu, mem, &[(0x21_5509, cpu.edx), (0x21_550a, cpu.eax)])?;
    call(cpu, mem, 0x21_550b, 0x2a_cab4, 0x21_5510)
}

pub(super) fn free_all(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x21_5513 => {
            pushes(
                cpu,
                mem,
                &[
                    (0x21_5513, cpu.ebx),
                    (0x21_5514, cpu.ebp),
                    (0x21_5515, cpu.esi),
                    (0x21_5516, cpu.edi),
                ],
            )?;
            cpu.edi = cpu.eax;
            push_at(cpu, mem, 0x21_5519, 8)?;
            cpu.edi = add(cpu, cpu.edi, 4);
            cpu.ebp = pop_at(cpu, mem, 0x21_551e)?;
        }
        0x21_552c => {
            push_word(cpu, mem, pc, cpu.edi)?;
            return call(cpu, mem, 0x21_552e, RELEASE, 0x21_5533);
        }
        _ => {
            clear(cpu, mem, 0x21_5533, cpu.edi)?;
            if !next_work(cpu) {
                return freed_all(cpu, mem);
            }
        }
    }
    loop {
        cpu.esi = read(cpu, mem, 0x21_551f, cpu.edi)?;
        if test(cpu, cpu.esi) {
            cpu.ebx = cpu.ebx & !0xff | 1;
            return call(cpu, mem, 0x21_5527, 0x12_0d50, 0x21_552c);
        }
        if !next_work(cpu) {
            return freed_all(cpu, mem);
        }
    }
}

fn next_work(cpu: &mut CpuAbi) -> bool {
    cpu.edi = add(cpu, cpu.edi, 4);
    cpu.ebp = dec(cpu, cpu.ebp);
    cpu.ebp != 0
}

fn freed_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x21_553c)?;
    cpu.esi = pop_at(cpu, mem, 0x21_553d)?;
    cpu.ebp = pop_at(cpu, mem, 0x21_553e)?;
    cpu.ebx = pop_at(cpu, mem, 0x21_553f)?;
    ret(cpu, mem, 0x21_5540, 0)
}

pub(super) fn add_work(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edx = zero(cpu);
    cpu.eax = cpu.ecx.wrapping_add(4);
    loop {
        let slot = read(cpu, mem, 0x21_5546, cpu.eax)?;
        compare(cpu, slot, 0);
        if slot == 0 {
            break;
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.eax = add(cpu, cpu.eax, 4);
        compare(cpu, cpu.edx, 8);
        if cpu.edx as i32 >= 8 {
            return ret(cpu, mem, 0x21_555e, 4);
        }
    }
    cpu.eax = stack(cpu, mem, 0x21_5556, 4)?;
    let at = cpu
        .ecx
        .wrapping_add(cpu.edx.wrapping_mul(4))
        .wrapping_add(4);
    write(cpu, mem, 0x21_555a, at, cpu.eax)?;
    ret(cpu, mem, 0x21_555e, 4)
}

pub(super) fn reap_work(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x21_5561 {
        pushes(
            cpu,
            mem,
            &[
                (0x21_5561, cpu.ebx),
                (0x21_5562, cpu.esi),
                (0x21_5563, cpu.edi),
            ],
        )?;
        cpu.edi = zero(cpu);
        cpu.esi = cpu.eax;
        push_at(cpu, mem, 0x21_5568, 8)?;
        cpu.edi = inc(cpu, cpu.edi);
        cpu.esi = add(cpu, cpu.esi, 4);
        cpu.ebx = pop_at(cpu, mem, 0x21_556e)?;
    } else {
        clear(cpu, mem, 0x21_5580, cpu.esi)?;
        if !next_reaped(cpu) {
            return reaped(cpu, mem);
        }
    }
    loop {
        cpu.eax = read(cpu, mem, 0x21_556f, cpu.esi)?;
        if test(cpu, cpu.eax) {
            let busy = byte(cpu, mem, 0x21_5575, cpu.eax)?;
            compare8(cpu, busy, 0);
            if busy != 0 {
                push_at(cpu, mem, 0x21_557a, cpu.eax)?;
                return call(cpu, mem, 0x21_557b, RELEASE, 0x21_5580);
            }
            cpu.edi = zero(cpu);
        }
        if !next_reaped(cpu) {
            return reaped(cpu, mem);
        }
    }
}

fn next_reaped(cpu: &mut CpuAbi) -> bool {
    cpu.esi = add(cpu, cpu.esi, 4);
    cpu.ebx = dec(cpu, cpu.ebx);
    cpu.ebx != 0
}

fn reaped(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, 0x21_558f)?;
    cpu.esi = pop_at(cpu, mem, 0x21_5590)?;
    cpu.ebx = pop_at(cpu, mem, 0x21_5591)?;
    ret(cpu, mem, 0x21_5592, 0)
}

pub(super) fn update_work(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x21_5593 {
        cpu.ecx = stack(cpu, mem, pc, 4)?;
        cpu.edx = zero(cpu);
        let open = byte(cpu, mem, 0x21_5599, cpu.ecx)?;
        compare8(cpu, open, cpu.edx as u8);
        if open == cpu.edx as u8 {
            return work_pending(cpu, mem);
        }
        cpu.eax = read(cpu, mem, 0x21_559d, TIME)?;
        let started = read(cpu, mem, 0x21_55a2, cpu.ecx.wrapping_add(0x110))?;
        compare(cpu, cpu.eax, started);
        cpu.eax = cpu.eax.wrapping_sub(started);
        push_at(cpu, mem, 0x21_55a8, cpu.eax)?;
        return call(cpu, mem, 0x21_55a9, PENDING, 0x21_55ae);
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 == 0 {
        return work_pending(cpu, mem);
    }
    let failed = byte(cpu, mem, 0x21_55b2, cpu.ecx.wrapping_add(2))?;
    compare8(cpu, failed, cpu.edx as u8);
    if failed == cpu.edx as u8 {
        cpu.eax = read(cpu, mem, 0x21_55bf, cpu.ecx.wrapping_add(4))?;
        cpu.ecx = stack(cpu, mem, 0x21_55c2, 0x10)?;
        write(cpu, mem, 0x21_55c6, cpu.ecx, cpu.eax)?;
    } else {
        cpu.eax = stack(cpu, mem, 0x21_55b7, 0x10)?;
        write(cpu, mem, 0x21_55bb, cpu.eax, cpu.edx)?;
    }
    cpu.eax = zero(cpu);
    cpu.eax = inc(cpu, cpu.eax);
    ret(cpu, mem, 0x21_55d9, 0x10)
}

fn work_pending(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = stack(cpu, mem, 0x21_55cd, 8)?;
    cpu.eax = zero(cpu);
    write(cpu, mem, 0x21_55d3, cpu.ecx, 0x1300_0159)?;
    ret(cpu, mem, 0x21_55d9, 0x10)
}

pub(super) fn finish_work(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x21_55dc => {
            pushes(cpu, mem, &[(pc, cpu.ebx), (0x21_55dd, cpu.esi)])?;
            cpu.esi = stack(cpu, mem, 0x21_55de, 0xc)?;
            cpu.ebx = cpu.ebx & !0xff | 1;
            call(cpu, mem, 0x21_55e4, 0x12_0d50, 0x21_55e9)
        }
        0x21_55e9 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            call(cpu, mem, 0x21_55ea, RELEASE, 0x21_55ef)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            cpu.ebx = pop_at(cpu, mem, 0x21_55f0)?;
            ret(cpu, mem, 0x21_55f1, 4)
        }
    }
}

pub(super) fn update_pool(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x21_55f4 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x21_55f5, 8)?;
            push_at(cpu, mem, 0x21_55f9, cpu.edi)?;
            cpu.eax = cpu.esi;
            cpu.edi = zero(cpu);
            call(cpu, mem, 0x21_55fe, 0x21_5561, 0x21_5603)
        }
        0x21_5603 => {
            cpu.ecx = read(cpu, mem, pc, TIME)?;
            cpu.eax = dec(cpu, cpu.eax);
            compare(cpu, 0, cpu.eax);
            let borrow = u8::from(cpu.eax != 0);
            cpu.eax = cpu.eax.wrapping_neg();
            // `sbb al, al`.
            let mask = 0u8.wrapping_sub(borrow);
            compare8(cpu, 0, borrow);
            set_al(cpu, mask);
            let started = read(cpu, mem, 0x21_560e, cpu.esi)?;
            compare(cpu, cpu.ecx, started);
            cpu.ecx = cpu.ecx.wrapping_sub(started);
            add_flags(cpu, mask.into(), 1);
            let done = mask.wrapping_add(1);
            set_al(cpu, done);
            logic8(cpu, done);
            if done != 0 {
                push_at(cpu, mem, 0x21_5616, cpu.ecx)?;
                return call(cpu, mem, 0x21_5617, PENDING, 0x21_561c);
            }
            pool_status(cpu, mem)
        }
        _ => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.edi = inc(cpu, cpu.edi);
            }
            pool_status(cpu, mem)
        }
    }
}

fn pool_status(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = 1000;
    compare(cpu, cpu.eax, cpu.ecx);
    let borrow = u32::from(cpu.eax < cpu.ecx);
    cpu.ecx = stack(cpu, mem, 0x21_5628, 0x10)?;
    // `sbb eax, eax`.
    compare(cpu, 0, borrow);
    cpu.eax = 0u32.wrapping_sub(borrow) & 0xff00_0001;
    logic_flags(cpu, cpu.eax);
    cpu.eax = add(cpu, cpu.eax, 0x1500_0717);
    write(cpu, mem, 0x21_5638, cpu.ecx, cpu.eax)?;
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, 0x21_563c)?;
    cpu.esi = pop_at(cpu, mem, 0x21_563d)?;
    ret(cpu, mem, 0x21_563e, 0x10)
}

pub(super) fn finish_pool(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x21_564c {
        cpu.eip = pc;
        return Ok(TransferAbi::jump(FREE));
    }
    push_at(cpu, mem, pc, 0)?;
    push_word(cpu, mem, 0x21_5643, cpu.esp.wrapping_add(8))?;
    call(cpu, mem, 0x21_5647, 0x21_566f, 0x21_564c)
}

pub(super) fn keep_waiting(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let age = stack(cpu, mem, 0x21_5651, 4)?;
    compare(cpu, age, 500);
    let mut waited = age <= 500;
    if !waited {
        let age = stack(cpu, mem, 0x21_565b, 4)?;
        compare(cpu, age, 3000);
        waited = age >= 3000;
    }
    cpu.eax = zero(cpu);
    if waited {
        cpu.eax = inc(cpu, cpu.eax);
    }
    ret(cpu, mem, 0x21_566c, 4)
}

pub(super) fn destroy_pool(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x21_566f => {
            cpu.eax = stack(cpu, mem, pc, 4)?;
            call(cpu, mem, 0x21_5673, 0x21_5513, 0x21_5678)
        }
        0x21_5678 => {
            let flags = byte(cpu, mem, pc, cpu.esp.wrapping_add(8))?;
            logic8(cpu, flags & 1);
            if flags & 1 != 0 {
                push_word(cpu, mem, 0x21_567f, cpu.esp.wrapping_add(4))?;
                return call(cpu, mem, 0x21_5683, 0x32_1379, 0x21_5688);
            }
            destroyed(cpu, mem)
        }
        _ => {
            cpu.ecx = pop_at(cpu, mem, pc)?;
            destroyed(cpu, mem)
        }
    }
}

fn destroyed(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = stack(cpu, mem, 0x21_5689, 4)?;
    ret(cpu, mem, 0x21_568d, 8)
}
