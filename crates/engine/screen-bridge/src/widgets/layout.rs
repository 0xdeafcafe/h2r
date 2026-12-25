use super::*;

// ---- list layout ----

/// Stretch the rectangle at `left`'s block by its width: the content sits one
/// width to the side until the list places it. ECX is the right edge and EAX
/// the left one; `pc` is the first `movsx`.
fn shift_by_width(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, rect: u32) -> Step {
    cpu.ecx = word(cpu, mem, pc, rect.wrapping_add(4))? as i16 as u32;
    cpu.eax = word(cpu, mem, pc + 4, rect)? as i16 as u32;
    cpu.edx = cpu.ecx;
    compare(cpu, cpu.edx, cpu.eax);
    cpu.edx = cpu.edx.wrapping_sub(cpu.eax);
    if (cpu.edx as i32) < 0 {
        compare(cpu, cpu.eax, cpu.ecx);
        cpu.eax = cpu.eax.wrapping_sub(cpu.ecx);
    } else {
        cpu.eax = cpu.edx;
    }
    Ok(())
}

/// `shift_by_width` and its two `add [edge], ax`.
fn normalize(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, rect: u32) -> Step {
    shift_by_width(cpu, mem, pc, rect)?;
    add_to_word(cpu, mem, pc + 0x14, rect, cpu.eax as u16)?;
    add_to_word(cpu, mem, pc + 0x18, rect.wrapping_add(4), cpu.eax as u16)
}

/// Offset the rectangle at `ebp - 14h` by the point at EDI and store it as
/// the widget's bounds.
fn place(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, widget: u32) -> Step {
    let rect = cpu.ebp.wrapping_sub(0x14);
    let across = word(cpu, mem, pc, cpu.edi.wrapping_add(2))?;
    set_low(&mut cpu.eax, across);
    let down = word(cpu, mem, pc + 4, cpu.edi)?;
    set_low(&mut cpu.ecx, down);
    add_to_word(cpu, mem, pc + 7, rect, across)?;
    add_to_word(cpu, mem, pc + 0xb, rect.wrapping_add(2), down)?;
    add_to_word(cpu, mem, pc + 0xf, rect.wrapping_add(6), down)?;
    add_to_word(cpu, mem, pc + 0x13, rect.wrapping_add(4), across)?;
    cpu.eax = read(cpu, mem, pc + 0x17, rect)?;
    write(cpu, mem, pc + 0x1a, widget.wrapping_add(0x20), cpu.eax)?;
    cpu.eax = read(cpu, mem, pc + 0x1d, rect.wrapping_add(4))?;
    write(cpu, mem, pc + 0x20, widget.wrapping_add(0x24), cpu.eax)
}

/// `mov ax, [ebp - 4]; mov [widget + 0ah], ax`.
fn set_index(cpu: &mut CpuAbi, mem: &mut Guest, load: u32, store: u32, widget: u32) -> Step {
    let index = word(cpu, mem, load, cpu.ebp.wrapping_sub(4))?;
    set_low(&mut cpu.eax, index);
    set_word(cpu, mem, store, widget.wrapping_add(0xa), index)
}

/// Build one list row from its block: the bitmaps, shaders, models and player
/// rows, each placed at the point in EDI.
pub(super) fn build_item(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    match pc {
        0x2b_acbc => {
            frame(cpu, mem, pc, 0x1c)?;
            push_at(cpu, mem, 0x2b_acc2, cpu.ebx)?;
            cpu.ebx = read(cpu, mem, 0x2b_acc3, cpu.ebp.wrapping_add(0xc))?;
            cpu.eax = zero(cpu);
            let count = read(cpu, mem, 0x2b_acc8, cpu.ebx.wrapping_add(0x24))?;
            compare(cpu, count, cpu.eax);
            push_at(cpu, mem, 0x2b_accb, cpu.esi)?;
            write(cpu, mem, 0x2b_accc, local(cpu, 4), cpu.eax)?;
            if le(count, 0) {
                return shaders(cpu, mem);
            }
            write(cpu, mem, 0x2b_acd1, local(cpu, 8), cpu.eax)?;
            next_bitmap(cpu, mem)
        }
        0x2b_ace3 => {
            cpu.esi = cpu.eax;
            if test(cpu, cpu.esi) {
                cpu.eax = local(cpu, 0x14);
                cpu.ecx = cpu.esi;
                return call(cpu, mem, 0x2b_acee, BOUNDS, 0x2b_acf3);
            }
            bitmap_done(cpu, mem)
        }
        0x2b_acf3 => {
            let rect = local(cpu, 0x14);
            normalize(cpu, mem, pc, rect)?;
            place(cpu, mem, 0x2b_ad0f, cpu.esi)?;
            set_index(cpu, mem, 0x2b_ad32, 0x2b_ad36, cpu.esi)?;
            bitmap_done(cpu, mem)
        }
        0x2b_ad64 => {
            cpu.ebx = cpu.eax;
            if test(cpu, cpu.ebx) {
                cpu.eax = local(cpu, 0x14);
                cpu.ecx = cpu.ebx;
                return call(cpu, mem, 0x2b_ad6f, BOUNDS, 0x2b_ad74);
            }
            shader_done(cpu, mem)
        }
        0x2b_ad74 => {
            let rect = local(cpu, 0x14);
            normalize(cpu, mem, pc, rect)?;
            place(cpu, mem, 0x2b_ad90, cpu.ebx)?;
            set_index(cpu, mem, 0x2b_adb3, 0x2b_adb7, cpu.ebx)?;
            shader_done(cpu, mem)
        }
        0x2b_adf8 => {
            cpu.ecx = cpu.eax;
            test(cpu, cpu.ecx);
            write(cpu, mem, 0x2b_adfc, local(cpu, 0x10), cpu.ecx)?;
            if cpu.ecx != 0 {
                cpu.eax = local(cpu, 0x1c);
                return call(cpu, mem, 0x2b_ae04, BOUNDS, 0x2b_ae09);
            }
            model_done(cpu, mem)
        }
        0x2b_ae09 => {
            let rect = local(cpu, 0x1c);
            shift_by_width(cpu, mem, pc, rect)?;
            add_to_word(cpu, mem, 0x2b_ae1d, rect, cpu.eax as u16)?;
            add_to_word(cpu, mem, 0x2b_ae21, rect.wrapping_add(4), cpu.eax as u16)?;
            let index = word(cpu, mem, 0x2b_ae25, local(cpu, 4))?;
            set_low(&mut cpu.eax, index);
            cpu.ecx = read(cpu, mem, 0x2b_ae29, local(cpu, 0x10))?;
            set_word(cpu, mem, 0x2b_ae2c, cpu.ecx.wrapping_add(0xa), index)?;
            model_done(cpu, mem)
        }
        0x2b_ae6b => {
            cpu.ebx = cpu.eax;
            if test(cpu, cpu.ebx) {
                cpu.eax = local(cpu, 0x14);
                cpu.ecx = cpu.ebx;
                return call(cpu, mem, 0x2b_ae76, BOUNDS, 0x2b_ae7b);
            }
            player_done(cpu, mem)
        }
        _ => {
            place(cpu, mem, pc, cpu.ebx)?;
            player_done(cpu, mem)
        }
    }
}

/// The bitmap array at `+28h`, `38h` bytes each.
fn next_bitmap(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_acd4, cpu.ebx.wrapping_add(0x28))?;
    let offset = read(cpu, mem, 0x2b_acd7, cpu.ebp.wrapping_sub(8))?;
    cpu.eax = add(cpu, cpu.eax, offset);
    cpu.esi = read(cpu, mem, 0x2b_acda, cpu.ebp.wrapping_add(8))?;
    push_at(cpu, mem, 0x2b_acdd, cpu.eax)?;
    call(cpu, mem, 0x2b_acde, 0x22_fa30, 0x2b_ace3)
}

fn bitmap_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    count_up(cpu, mem, 0x2b_ad3a, cpu.ebp.wrapping_sub(4))?;
    cpu.eax = read(cpu, mem, 0x2b_ad3d, cpu.ebp.wrapping_sub(4))?;
    advance(cpu, mem, 0x2b_ad40, cpu.ebp.wrapping_sub(8), 0x38)?;
    let count = read(cpu, mem, 0x2b_ad44, cpu.ebx.wrapping_add(0x24))?;
    compare(cpu, cpu.eax, count);
    if (cpu.eax as i32) < count as i32 {
        return next_bitmap(cpu, mem);
    }
    cpu.eax = zero(cpu);
    shaders(cpu, mem)
}

fn shaders(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let count = read(cpu, mem, 0x2b_ad4b, cpu.ebx.wrapping_add(0x2c))?;
    compare(cpu, count, cpu.eax);
    write(cpu, mem, 0x2b_ad4e, cpu.ebp.wrapping_sub(4), cpu.eax)?;
    if le(count, 0) {
        return models(cpu, mem);
    }
    write(cpu, mem, 0x2b_ad53, cpu.ebp.wrapping_sub(8), cpu.eax)?;
    next_shader(cpu, mem)
}

/// The shader array at `+30h`, `24h` bytes each.
fn next_shader(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ebx = read(cpu, mem, 0x2b_ad56, cpu.ebx.wrapping_add(0x30))?;
    let offset = read(cpu, mem, 0x2b_ad59, cpu.ebp.wrapping_sub(8))?;
    cpu.ebx = add(cpu, cpu.ebx, offset);
    cpu.esi = read(cpu, mem, 0x2b_ad5c, cpu.ebp.wrapping_add(8))?;
    call(cpu, mem, 0x2b_ad5f, 0x2b_af38, 0x2b_ad64)
}

fn shader_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    count_up(cpu, mem, 0x2b_adbb, cpu.ebp.wrapping_sub(4))?;
    cpu.eax = read(cpu, mem, 0x2b_adbe, cpu.ebp.wrapping_add(0xc))?;
    cpu.ecx = read(cpu, mem, 0x2b_adc1, cpu.ebp.wrapping_sub(4))?;
    advance(cpu, mem, 0x2b_adc4, cpu.ebp.wrapping_sub(8), 0x24)?;
    let count = read(cpu, mem, 0x2b_adc8, cpu.eax.wrapping_add(0x2c))?;
    compare(cpu, cpu.ecx, count);
    cpu.ebx = cpu.eax;
    if (cpu.ecx as i32) < count as i32 {
        return next_shader(cpu, mem);
    }
    cpu.eax = zero(cpu);
    models(cpu, mem)
}

fn models(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let count = read(cpu, mem, 0x2b_add1, cpu.ebx.wrapping_add(0x34))?;
    compare(cpu, count, cpu.eax);
    write(cpu, mem, 0x2b_add4, cpu.ebp.wrapping_sub(4), cpu.eax)?;
    if le(count, 0) {
        return players(cpu, mem);
    }
    write(cpu, mem, 0x2b_add9, cpu.ebp.wrapping_sub(0xc), cpu.eax)?;
    next_model_group(cpu, mem)
}

/// The model groups at `+38h`, `18h` bytes each with a count at `+11h`.
fn next_model_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loop {
        cpu.esi = read(cpu, mem, 0x2b_addc, cpu.ebx.wrapping_add(0x38))?;
        let offset = read(cpu, mem, 0x2b_addf, cpu.ebp.wrapping_sub(0xc))?;
        cpu.esi = add(cpu, cpu.esi, offset);
        write(cpu, mem, 0x2b_ade2, cpu.ebp.wrapping_sub(8), cpu.eax)?;
        let count = byte(cpu, mem, 0x2b_ade5, cpu.esi.wrapping_add(0x11))?;
        compare_byte(cpu, count, 0);
        if count as i8 > 0 {
            return next_model(cpu, mem);
        }
        if !model_group_step(cpu, mem)? {
            return players(cpu, mem);
        }
    }
}

fn next_model(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_at(cpu, mem, 0x2b_adeb, cpu.esi)?;
    push_word(cpu, mem, 0x2b_adec, cpu.ebp.wrapping_sub(8))?;
    push_at(cpu, mem, 0x2b_adef, cpu.edi)?;
    push_word(cpu, mem, 0x2b_adf0, cpu.ebp.wrapping_add(8))?;
    call(cpu, mem, 0x2b_adf3, 0x2b_af5d, 0x2b_adf8)
}

fn model_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let count = byte(cpu, mem, 0x2b_ae30, cpu.esi.wrapping_add(0x11))?;
    cpu.eax = count as i8 as u32;
    count_up(cpu, mem, 0x2b_ae34, cpu.ebp.wrapping_sub(8))?;
    let index = read(cpu, mem, 0x2b_ae37, cpu.ebp.wrapping_sub(8))?;
    compare(cpu, index, cpu.eax);
    if (index as i32) < cpu.eax as i32 {
        return next_model(cpu, mem);
    }
    cpu.eax = zero(cpu);
    if model_group_step(cpu, mem)? {
        next_model_group(cpu, mem)
    } else {
        players(cpu, mem)
    }
}

fn model_group_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    count_up(cpu, mem, 0x2b_ae3e, cpu.ebp.wrapping_sub(4))?;
    cpu.ecx = read(cpu, mem, 0x2b_ae41, cpu.ebp.wrapping_sub(4))?;
    advance(cpu, mem, 0x2b_ae44, cpu.ebp.wrapping_sub(0xc), 0x18)?;
    let count = read(cpu, mem, 0x2b_ae48, cpu.ebx.wrapping_add(0x34))?;
    compare(cpu, cpu.ecx, count);
    Ok((cpu.ecx as i32) < count as i32)
}

fn players(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.esi = zero(cpu);
    let count = read(cpu, mem, 0x2b_ae4f, cpu.ebx.wrapping_add(0x1c))?;
    compare(cpu, count, cpu.eax);
    if le(count, cpu.eax) {
        return item_built(cpu, mem);
    }
    write(cpu, mem, 0x2b_ae54, cpu.ebp.wrapping_sub(0xc), cpu.eax)?;
    next_player(cpu, mem)
}

/// The player array at `+20h`, `2ch` bytes each.
fn next_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ebx = read(cpu, mem, 0x2b_ae5c, cpu.ebx.wrapping_add(0x20))?;
    let offset = read(cpu, mem, 0x2b_ae5f, cpu.ebp.wrapping_sub(0xc))?;
    cpu.ebx = add(cpu, cpu.ebx, offset);
    push_at(cpu, mem, 0x2b_ae62, cpu.esi)?;
    push_word(cpu, mem, 0x2b_ae63, cpu.ebp.wrapping_add(8))?;
    call(cpu, mem, 0x2b_ae66, 0x2b_aeb1, 0x2b_ae6b)
}

fn player_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_ae9e, cpu.ebp.wrapping_add(0xc))?;
    advance(cpu, mem, 0x2b_aea1, cpu.ebp.wrapping_sub(0xc), 0x2c)?;
    cpu.esi = inc(cpu, cpu.esi);
    let count = read(cpu, mem, 0x2b_aea6, cpu.eax.wrapping_add(0x1c))?;
    compare(cpu, cpu.esi, count);
    if (cpu.esi as i32) < count as i32 {
        cpu.ebx = read(cpu, mem, 0x2b_ae59, cpu.ebp.wrapping_add(0xc))?;
        return next_player(cpu, mem);
    }
    item_built(cpu, mem)
}

fn item_built(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.esi = pop_at(cpu, mem, 0x2b_aeab)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_aeac)?;
    leave_ret(cpu, mem, 0x2b_aead, 8)
}

/// Lay out the list in ESI: build each row below the last, size the list and,
/// when `[ebp + 8]` asks, initialize the rows beyond the visible count.
pub(super) fn lay_out_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    match pc {
        0x24_bc12 => {
            frame(cpu, mem, pc, 0x28)?;
            cpu.eax = read(cpu, mem, 0x24_bc18, cpu.esi)?;
            pushes(cpu, mem, &[(0x24_bc1a, cpu.ebx), (0x24_bc1b, cpu.edi)])?;
            cpu.ecx = cpu.esi;
            let method = read(cpu, mem, 0x24_bc1e, cpu.eax.wrapping_add(0x44))?;
            call(cpu, mem, 0x24_bc1e, method, 0x24_bc21)
        }
        0x24_bc21 => {
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x24_bc23, 0x24_bbf3, 0x24_bc28)
        }
        0x24_bc28 => list_header(cpu, mem),
        0x24_bc79 => {
            write(cpu, mem, pc, local(cpu, 0x10), cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x24_bc7c, cpu.ebx.wrapping_add(8))?;
            write(cpu, mem, 0x24_bc7f, local(cpu, 0x1c), cpu.eax)?;
            cpu.eax = zero(cpu);
            let rows = word(cpu, mem, 0x24_bc84, cpu.ebx.wrapping_add(6))?;
            compare16(cpu, rows, 0);
            write(cpu, mem, 0x24_bc88, local(cpu, 8), cpu.eax)?;
            if rows as i16 <= 0 {
                return size_list(cpu, mem);
            }
            next_row(cpu, mem)
        }
        0x24_bca1 => {
            let across = word(cpu, mem, pc, cpu.esi.wrapping_add(0x68))?;
            set_low(&mut cpu.ecx, across);
            cpu.eax = read(cpu, mem, 0x24_bca5, local(cpu, 4))?;
            set_word(cpu, mem, 0x24_bca8, cpu.eax.wrapping_add(0x68), across)?;
            cpu.ecx = read(cpu, mem, 0x24_bcac, cpu.esi.wrapping_add(0x78))?;
            write(cpu, mem, 0x24_bcaf, cpu.eax.wrapping_add(0x74), cpu.ecx)?;
            cpu.ecx = local(cpu, 0x28);
            call(cpu, mem, 0x24_bcb5, 0x2b_afa4, 0x24_bcba)
        }
        0x24_bcba => row_done(cpu, mem),
        _ => {
            logic_flags(cpu, cpu.edi);
            write(cpu, mem, 0x24_bd30, local(cpu, 4), cpu.edi)?;
            if cpu.edi != 0 {
                return initialize_row(cpu, mem);
            }
            list_done(cpu, mem)
        }
    }
}

/// Copy the list block's flags, column count and spacing into the list.
fn list_header(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ebx = cpu.eax;
    cpu.eax = read(cpu, mem, 0x24_bc2a, cpu.esi.wrapping_add(0x14))?;
    cpu.edi = zero(cpu);
    compare(cpu, cpu.ebx, cpu.edi);
    write(cpu, mem, 0x24_bc31, cpu.ebp.wrapping_sub(4), cpu.eax)?;
    let block = cpu.ebx;
    if block != 0 {
        cpu.eax = read(cpu, mem, 0x24_bc36, block)? & 1;
        logic_flags(cpu, cpu.eax);
    } else {
        cpu.eax = zero(cpu);
    }
    compare(cpu, block, cpu.edi);
    set_byte(
        cpu,
        mem,
        0x24_bc41,
        cpu.esi.wrapping_add(0x7c),
        cpu.eax as u8,
    )?;
    if block != 0 {
        let columns = word(cpu, mem, 0x24_bc46, block.wrapping_add(0xc))? as i16 as u32;
        cpu.eax = dec(cpu, columns);
    } else {
        cpu.eax = zero(cpu);
    }
    compare(cpu, block, cpu.edi);
    set_word(
        cpu,
        mem,
        0x24_bc51,
        cpu.esi.wrapping_add(0x68),
        cpu.eax as u16,
    )?;
    if block != 0 {
        cpu.eax = word(cpu, mem, 0x24_bc57, block.wrapping_add(0xe))? as i16 as u32;
    } else {
        cpu.eax = zero(cpu);
    }
    compare(cpu, block, cpu.edi);
    write(cpu, mem, 0x24_bc61, cpu.esi.wrapping_add(0x78), cpu.eax)?;
    if block == 0 {
        return initialize_rows(cpu, mem);
    }
    cpu.eax = zero(cpu);
    let skin = word(cpu, mem, 0x24_bc6c, block.wrapping_add(4))?;
    set_low(&mut cpu.eax, skin);
    write(cpu, mem, 0x24_bc70, cpu.ebp.wrapping_sub(0xc), cpu.edi)?;
    push_at(cpu, mem, 0x24_bc73, cpu.eax)?;
    call(cpu, mem, 0x24_bc74, 0x14_837a, 0x24_bc79)
}

fn next_row(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let row = read(cpu, mem, 0x24_bc8d, cpu.ebp.wrapping_sub(4))?;
    compare(cpu, row, 0);
    if row == 0 {
        return size_list(cpu, mem);
    }
    push_word(cpu, mem, 0x24_bc93, cpu.ebp.wrapping_sub(0x10))?;
    cpu.edi = cpu.ebp.wrapping_sub(0x1c);
    push_word(cpu, mem, 0x24_bc99, cpu.ebp.wrapping_sub(4))?;
    call(cpu, mem, 0x24_bc9c, 0x2b_acbc, 0x24_bca1)
}

/// Advance the build point by the row's height and go to the next row.
fn row_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    cpu.eax = read(cpu, mem, 0x24_bcba, local(cpu, 0x28))?;
    let bottom = read(cpu, mem, 0x24_bcbd, local(cpu, 0x24))?;
    compare(cpu, cpu.eax, bottom);
    cpu.eax = cpu.eax.wrapping_sub(bottom);
    cpu.edi = read(cpu, mem, 0x24_bcc0, local(cpu, 0x22))?;
    let y = word(cpu, mem, 0x24_bcc3, local(cpu, 0x1a))?;
    compare16(cpu, y, cpu.eax as u16);
    set_word(
        cpu,
        mem,
        0x24_bcc3,
        local(cpu, 0x1a),
        y.wrapping_sub(cpu.eax as u16),
    )?;
    let top = read(cpu, mem, 0x24_bcc7, local(cpu, 0x26))?;
    compare(cpu, cpu.edi, top);
    cpu.edi = cpu.edi.wrapping_sub(top);
    count_up(cpu, mem, 0x24_bcca, local(cpu, 8))?;
    write(cpu, mem, 0x24_bccd, local(cpu, 0xc), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x24_bcd0, local(cpu, 4))?;
    cpu.eax = read(cpu, mem, 0x24_bcd3, cpu.eax.wrapping_add(0x18))?;
    write(cpu, mem, 0x24_bcd6, local(cpu, 4), cpu.eax)?;
    cpu.eax = word(cpu, mem, 0x24_bcd9, cpu.ebx.wrapping_add(6))? as i16 as u32;
    let index = read(cpu, mem, 0x24_bcdd, local(cpu, 8))?;
    compare(cpu, index, cpu.eax);
    let more = (index as i32) < cpu.eax as i32;
    cpu.eax = read(cpu, mem, 0x24_bce0, local(cpu, 8))?;
    if more {
        return next_row(cpu, mem);
    }
    size_list(cpu, mem)
}

/// The list's bounds: the build point plus one row height per row.
fn size_list(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    let height = read(cpu, mem, 0x24_bce5, local(cpu, 0xc))?;
    cpu.eax = imul(cpu, cpu.eax, height);
    let x = word(cpu, mem, 0x24_bce9, local(cpu, 0x1c))?;
    set_low(&mut cpu.ecx, x);
    set_word(cpu, mem, 0x24_bced, local(cpu, 0x12), x)?;
    cpu.ecx = read(cpu, mem, 0x24_bcf1, local(cpu, 0x1c))?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
    let y = read(cpu, mem, 0x24_bcf6, local(cpu, 0x1a))?;
    cpu.eax = add(cpu, cpu.eax, y);
    set_word(cpu, mem, 0x24_bcf9, local(cpu, 0xe), cpu.ecx as u16)?;
    let y = word(cpu, mem, 0x24_bcfd, local(cpu, 0x1a))?;
    set_low(&mut cpu.ecx, y);
    set_word(cpu, mem, 0x24_bd01, local(cpu, 0x10), cpu.eax as u16)?;
    set_word(cpu, mem, 0x24_bd05, local(cpu, 0x14), y)?;
    cpu.eax = read(cpu, mem, 0x24_bd09, local(cpu, 0x14))?;
    write(cpu, mem, 0x24_bd0c, cpu.esi.wrapping_add(0x20), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x24_bd0f, local(cpu, 0x10))?;
    write(cpu, mem, 0x24_bd12, cpu.esi.wrapping_add(0x24), cpu.eax)?;
    initialize_rows(cpu, mem)
}

fn initialize_rows(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let wanted = byte(cpu, mem, 0x24_bd15, cpu.ebp.wrapping_add(8))?;
    compare_byte(cpu, wanted, 0);
    if wanted == 0 {
        return list_done(cpu, mem);
    }
    let row = read(cpu, mem, 0x24_bd1b, cpu.ebp.wrapping_sub(4))?;
    compare(cpu, row, 0);
    if row == 0 {
        return list_done(cpu, mem);
    }
    initialize_row(cpu, mem)
}

fn initialize_row(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x24_bd21, cpu.ebp.wrapping_sub(4))?;
    cpu.edi = read(cpu, mem, 0x24_bd24, cpu.eax.wrapping_add(0x18))?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x24_bd29, 0x24_c102, 0x24_bd2e)
}

fn list_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x24_bd35)?;
    cpu.ebx = pop_at(cpu, mem, 0x24_bd36)?;
    leave_ret(cpu, mem, 0x24_bd37, 4)
}
