//! `hkSerializable` object names, held in a pointer map at `+8h` of the name
//! pool, and the pool's lifetime.

use super::*;

const POOL_VTABLE: u32 = 0x41_1d14;
const CONSTRUCT_HANDLER: u32 = 0x37_3b98;
const DESTROY_HANDLER: u32 = 0x37_3bc3;
const CREATE_HANDLER: u32 = 0x37_3bdb;
/// The name pool global.
const POOL: u32 = 0x48_011c;
/// The head of the list of registered types.
const REGISTRY: u32 = 0x48_0174;

/// Tail call that frees the map's entries.
pub(super) fn release_entries(m: &mut M, pc: u32) -> Step {
    m.jump(pc, 0x2d_94b0)
}

/// `(object, buffer, capacity)`: copy the object's name out and return its
/// length, or zero when it has none.
pub(super) fn object_name(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_7120 => {
            m.c.eax = m.stack(pc, 4)?;
            m.push(0x2d_7124, m.c.esi)?;
            m.push(0x2d_7125, m.c.edi)?;
            m.c.esi = m.c.ecx.wrapping_add(8);
            m.push(0x2d_7129, m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_712c, 0x2d_9370, 0x2d_7131)
        }
        0x2d_7131 => {
            m.c.edi = m.c.eax;
            m.push(0x2d_7133, m.c.edi)?;
            m.c.ecx = m.sp(0x10);
            m.push(0x2d_7138, m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_713b, 0x2d_92d0, 0x2d_7140)
        }
        0x2d_7140 => {
            let found = m.r8(pc, m.sp(0xc))?;
            m.c.eax = m.c.eax & !0xff | u32::from(found);
            if !m.test8(found) {
                m.c.edi = m.pop(0x2d_7170)?;
                m.c.eax = 0;
                m.test(0);
                m.c.esi = m.pop(0x2d_7173)?;
                return m.ret(0x2d_7174, 0xc);
            }
            m.push(0x2d_7148, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_714b, 0x2d_9260, 0x2d_7150)
        }
        0x2d_7150 => {
            m.c.edx = m.stack(pc, 0x14)?;
            m.c.esi = m.c.eax;
            m.c.eax = m.stack(0x2d_7156, 0x10)?;
            m.push(0x2d_715a, m.c.edx)?;
            m.push(0x2d_715b, m.c.esi)?;
            m.push(0x2d_715c, m.c.eax)?;
            m.call(0x2d_715d, 0x2d_8d60, 0x2d_7162)
        }
        0x2d_7162 => {
            m.push(pc, m.c.esi)?;
            m.call(0x2d_7163, 0x2d_8d80, 0x2d_7168)
        }
        _ => {
            m.c.esp = m.add(m.c.esp, 0x10);
            m.c.edi = m.pop(0x2d_716b)?;
            m.c.esi = m.pop(0x2d_716c)?;
            m.ret(0x2d_716d, 0xc)
        }
    }
}

/// `(object, name)`: free any old name, then store a copy of the new one or
/// drop the object's entry for null.
pub(super) fn set_object_name(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_7180 => {
            m.push(pc, m.c.ebx)?;
            m.c.ebx = m.stack(0x2d_7181, 8)?;
            m.push(0x2d_7185, m.c.esi)?;
            m.push(0x2d_7186, m.c.edi)?;
            m.c.esi = m.c.ecx.wrapping_add(8);
            m.push(0x2d_718a, m.c.ebx)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_718d, 0x2d_9370, 0x2d_7192)
        }
        0x2d_7192 => {
            m.c.edi = m.c.eax;
            m.push(0x2d_7194, m.c.edi)?;
            m.c.eax = m.sp(0x14);
            m.push(0x2d_7199, m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_719c, 0x2d_92d0, 0x2d_71a1)
        }
        0x2d_71a1 => {
            let found = m.r8(pc, m.sp(0x10))?;
            m.c.eax = m.c.eax & !0xff | u32::from(found);
            if m.test8(found) {
                m.push(0x2d_71a9, m.c.edi)?;
                m.c.ecx = m.c.esi;
                return m.call(0x2d_71ac, 0x2d_9260, 0x2d_71b1);
            }
            m.c.eax = m.stack(0x2d_71eb, 0x14)?;
            if !m.test(m.c.eax) {
                return name_done(m, 0x2d_7205);
            }
            m.push(0x2d_71f3, m.c.eax)?;
            m.call(0x2d_71f4, 0x2d_8e10, 0x2d_71f9)
        }
        0x2d_71b1 => {
            m.c.ecx = m.r32(pc, MEMORY)?;
            m.c.edx = m.r32(0x2d_71b7, m.c.ecx)?;
            m.push(0x2d_71b9, m.c.eax)?;
            m.call_slot(0x2d_71ba, m.c.edx, 4, 0x2d_71bd)
        }
        0x2d_71bd => {
            m.c.eax = m.stack(pc, 0x14)?;
            if !m.test(m.c.eax) {
                m.push(0x2d_71dd, m.c.edi)?;
                m.c.ecx = m.c.esi;
                return m.call(0x2d_71e0, 0x2d_93b0, 0x2d_71e5);
            }
            m.push(0x2d_71c5, m.c.eax)?;
            m.call(0x2d_71c6, 0x2d_8e10, 0x2d_71cb)
        }
        0x2d_71cb => {
            m.c.esp = m.add(m.c.esp, 4);
            m.push(0x2d_71ce, m.c.eax)?;
            m.push(0x2d_71cf, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_71d2, 0x2d_9280, 0x2d_71d7)
        }
        0x2d_71d7 => name_done(m, pc),
        0x2d_71e5 => name_done(m, pc),
        0x2d_71f9 => {
            m.c.esp = m.add(m.c.esp, 4);
            m.push(0x2d_71fc, m.c.eax)?;
            m.push(0x2d_71fd, m.c.ebx)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_7200, 0x2d_92f0, 0x2d_7205)
        }
        _ => name_done(m, 0x2d_7205),
    }
}

/// The three exits share `pop edi; pop esi; pop ebx; ret 8`.
fn name_done(m: &mut M, pc: u32) -> Step {
    m.c.edi = m.pop(pc)?;
    m.c.esi = m.pop(pc + 1)?;
    m.c.ebx = m.pop(pc + 2)?;
    m.ret(pc + 3, 8)
}

/// `name(buffer, capacity)`: only objects flagged as named look it up.
pub(super) fn name(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_7210 {
        return m.ret(pc, 8);
    }
    let flags = m.r8(pc, m.c.ecx.wrapping_add(5))?;
    if !m.test8(flags & 0x80) {
        m.c.eax = 0;
        m.test(0);
        return m.ret(0x2d_7231, 8);
    }
    m.c.eax = m.stack(0x2d_7216, 8)?;
    m.c.edx = m.stack(0x2d_721a, 4)?;
    m.push(0x2d_721e, m.c.eax)?;
    m.push(0x2d_721f, m.c.edx)?;
    m.push(0x2d_7220, m.c.ecx)?;
    m.c.ecx = m.r32(0x2d_7221, POOL)?;
    m.call(0x2d_7227, 0x2d_7120, 0x2d_722c)
}

/// `set_name(name)`: update the pool and the named flag.
pub(super) fn set_name(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_7240 {
        m.push(pc, m.c.esi)?;
        m.push(0x2d_7241, m.c.edi)?;
        m.c.edi = m.stack(0x2d_7242, 0xc)?;
        m.c.esi = m.c.ecx;
        m.c.ecx = m.r32(0x2d_7248, POOL)?;
        m.push(0x2d_724e, m.c.edi)?;
        m.push(0x2d_724f, m.c.esi)?;
        return m.call(0x2d_7250, 0x2d_7180, 0x2d_7255);
    }
    let flags = m.c.esi.wrapping_add(5);
    let end = if m.test(m.c.edi) {
        m.mask_byte(0x2d_7259, flags, 0xff, 0x80)?;
        0x2d_725d
    } else {
        m.mask_byte(0x2d_7262, flags, 0x7f, 0)?;
        0x2d_7266
    };
    m.c.edi = m.pop(end)?;
    m.c.esi = m.pop(end + 1)?;
    m.ret(end + 2, 4)
}

pub(super) fn construct_pool(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_7270 {
        m.c.ecx = m.stack(pc, 8)?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop(0x2d_72af)?;
        m.w32(0x2d_72b0, m.c.fs_base, m.c.ecx)?;
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(0x2d_72ba, 0);
    }
    m.link_unwind(pc, CONSTRUCT_HANDLER)?;
    m.push(0x2d_7285, m.c.ecx)?;
    m.push(0x2d_7286, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.w32(0x2d_7289, m.sp(4), m.c.esi)?;
    m.w16(0x2d_728d, m.c.esi.wrapping_add(6), 1)?;
    m.c.ecx = m.c.esi.wrapping_add(8);
    m.w32(0x2d_7296, m.sp(0x10), 0)?;
    m.w32(0x2d_729e, m.c.esi, POOL_VTABLE)?;
    m.call(0x2d_72a4, 0x2d_9470, 0x2d_72a9)
}

/// Free every name in the map, then the map.
pub(super) fn destroy_pool(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_72f0 => {
            m.link_unwind(pc, DESTROY_HANDLER)?;
            m.c.esp = m.sub(m.c.esp, 8);
            m.push(0x2d_7308, m.c.ebx)?;
            m.c.ebx = m.c.ecx;
            m.push(0x2d_730b, m.c.esi)?;
            m.push(0x2d_730c, m.c.edi)?;
            m.w32(0x2d_730d, m.sp(0x10), m.c.ebx)?;
            m.w32(0x2d_7311, m.c.ebx, POOL_VTABLE)?;
            m.c.edi = m.c.ebx.wrapping_add(8);
            m.c.ecx = m.c.edi;
            m.w32(0x2d_731c, m.sp(0x1c), 1)?;
            m.call(0x2d_7324, 0x2d_9240, 0x2d_7329)
        }
        0x2d_7329 => {
            m.c.esi = m.c.eax;
            valid(m, 0x2d_732b, 0x2d_7338)
        }
        0x2d_7338 => {
            if !entry_found(m, pc)? {
                return free_map(m);
            }
            free_entry(m)
        }
        0x2d_7348 => {
            m.c.ecx = m.r32(pc, MEMORY)?;
            m.c.edx = m.r32(0x2d_734e, m.c.ecx)?;
            m.push(0x2d_7350, m.c.eax)?;
            m.call_slot(0x2d_7351, m.c.edx, 4, 0x2d_7354)
        }
        0x2d_7354 => {
            m.push(pc, m.c.esi)?;
            m.c.ecx = m.c.edi;
            m.call(0x2d_7357, 0x2d_92a0, 0x2d_735c)
        }
        0x2d_735c => {
            m.c.esi = m.c.eax;
            valid(m, 0x2d_735e, 0x2d_736b)
        }
        0x2d_736b => {
            if entry_found(m, pc)? {
                return free_entry(m);
            }
            free_map(m)
        }
        _ => {
            m.c.ecx = m.stack(pc, 0x14)?;
            m.c.edi = m.pop(0x2d_7383)?;
            m.w32(0x2d_7384, m.c.ebx, DESTROYED_VTABLE)?;
            m.c.esi = m.pop(0x2d_738a)?;
            m.c.ebx = m.pop(0x2d_738b)?;
            m.w32(0x2d_738c, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x14);
            m.ret(0x2d_7396, 0)
        }
    }
}

/// `map.is_valid(&flag, index)`, from its `push esi` at `pc`.
fn valid(m: &mut M, pc: u32, resume: u32) -> Step {
    m.push(pc, m.c.esi)?;
    m.c.eax = m.sp(0x13);
    m.push(pc + 5, m.c.eax)?;
    m.c.ecx = m.c.edi;
    m.call(pc + 8, 0x2d_92d0, resume)
}

fn entry_found(m: &mut M, pc: u32) -> R<bool> {
    let found = m.r8(pc, m.sp(0xf))?;
    m.c.eax = m.c.eax & !0xff | u32::from(found);
    Ok(m.test8(found))
}

fn free_entry(m: &mut M) -> Step {
    m.push(0x2d_7340, m.c.esi)?;
    m.c.ecx = m.c.edi;
    m.call(0x2d_7343, 0x2d_9260, 0x2d_7348)
}

fn free_map(m: &mut M) -> Step {
    m.c.ecx = m.c.edi;
    m.w8(0x2d_7375, m.sp(0x1c), 0)?;
    m.call(0x2d_737a, 0x2d_94b0, 0x2d_737f)
}

/// Allocate and construct a pool.
pub(super) fn create_pool(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_73a0 => {
            m.link_unwind(pc, CREATE_HANDLER)?;
            m.push(0x2d_73b5, m.c.ecx)?;
            m.c.ecx = m.r32(0x2d_73b6, MEMORY)?;
            m.c.eax = m.r32(0x2d_73bc, m.c.ecx)?;
            m.push(0x2d_73be, 0x13)?;
            m.push(0x2d_73c0, 0x14)?;
            m.call_slot(0x2d_73c2, m.c.eax, 0x10, 0x2d_73c5)
        }
        0x2d_73c5 => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x14)?;
            m.w32(0x2d_73cb, m.c.esp, m.c.eax)?;
            m.c.ecx = m.c.eax;
            m.w32(0x2d_73d0, m.sp(0xc), 0)?;
            m.call(0x2d_73d8, 0x2d_7270, 0x2d_73dd)
        }
        _ => {
            m.c.ecx = m.stack(pc, 4)?;
            m.w32(0x2d_73e1, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.ret(0x2d_73eb, 0)
        }
    }
}

/// The static initialiser: build the pool's singleton entry and register its
/// exit callback.
pub(super) fn initialise_pool(m: &mut M, pc: u32) -> Step {
    match pc {
        0x37_8aa0 => {
            m.c.eax = m.r32(pc, 0x46_1de0)?;
            for push in [
                0x37_8aa5, 0x37_8aa7, 0x37_8aa9, 0x37_8aab, 0x37_8aad, 0x37_8aaf, 0x37_8ab1,
            ] {
                m.push(push, 0)?;
            }
            m.push(0x37_8ab3, m.c.eax)?;
            m.c.ecx = 0x48_0120;
            m.call(0x37_8ab9, 0x2d_9750, 0x37_8abe)
        }
        0x37_8abe => {
            m.push(pc, 0x37_98e0)?;
            m.call(0x37_8ac3, 0x32_0fb4, 0x37_8ac8)
        }
        _ => {
            m.c.ecx = m.pop(pc)?;
            m.ret(0x37_8ac9, 0)
        }
    }
}

/// Link the type's record at the head of the registry.
pub(super) fn register_pool(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.r32(pc, REGISTRY)?;
    m.w32(0x37_8ad5, 0x46_1de8, m.c.eax)?;
    m.w32(0x37_8ada, REGISTRY, 0x46_1de4)?;
    m.ret(0x37_8ae4, 0)
}
