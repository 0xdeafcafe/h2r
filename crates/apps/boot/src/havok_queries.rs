//! Small Havok component queries and notifications, as native Rust: the
//! component's activation stamps, its memory use, the phantom and cull
//! filters and the rigid body state saved before a step. Guest memory is
//! read and written in the retail order, and every register and flag is
//! left as the original leaves it.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-query";
pub(crate) const NAME: &str = "Havok component query";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The Havok component table: 160-byte entries, as above.
const COMPONENTS: u32 = 0x51e9b8;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e3b44;
const GAME_TIME: u32 = 0x510c54;
const CREATED_COUNT: u32 = 0x51e9a0;
const DAMAGE_DISABLED_TICK: u32 = 0x47f054;
const ZERO_VECTOR: u32 = 0x4687a4;

const OBJECT_IS_CULLED: u32 = 0x0a7670;
const OBJECT_IS_CULLED_RESUME: u32 = 0x1c3faf;
const BODY_POSITION: u32 = 0x1d0870;
const BODY_POSITION_RESUME: u32 = 0x1cefd1;

type Step = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    resume: Option<Resume>,
}

struct Resume {
    pc: [u32; 1],
    target: u32,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
}

const fn leaf(entry: u32, len: usize, hash: u64, run: fn(&mut CpuAbi, &mut Guest) -> Step) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: None,
    }
}

// In address order.
static SITES: &[Site] = &[
    leaf(0x1c3980, 51, 0x02bab2450a9ec91f, component_created),
    Site {
        entry: 0x1c3f30,
        len: 266,
        hash: 0xeb6b96bd10531b7a,
        run: cull_filter,
        resume: Some(Resume {
            pc: [OBJECT_IS_CULLED_RESUME],
            target: OBJECT_IS_CULLED,
            run: cull_filter_body,
        }),
    },
    leaf(0x1c4fc0, 113, 0x46cd4ca797308e26, activated),
    leaf(0x1c5040, 113, 0xe8b41b5c2abbf9ab, deactivated),
    leaf(0x1c58a0, 48, 0x167893f2ba3fa445, damage_is_disabled),
    leaf(0x1ce2e0, 12, 0xdae0c5822295b48b, get_early_out),
    Site {
        entry: 0x1cefb0,
        len: 243,
        hash: 0x26222ebb036af8de,
        run: save_body_state,
        resume: Some(Resume {
            pc: [BODY_POSITION_RESUME],
            target: BODY_POSITION,
            run: save_body_state_rest,
        }),
    },
    leaf(0x1cfe70, 269, 0x9cfa03c7cb274d12, rigid_body_of_node),
    leaf(0x1d1d00, 317, 0x5772098adeaf5832, belongs_in_phantom),
    leaf(0x1d3880, 159, 0x2b6d5f6afa848734, heap_usage),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().filter_map(|s| Some(s.resume.as_ref()?.target))
}

fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `test` of two bytes: the sign is bit 7.
fn test8(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v as u8 as i8 as u32);
}

/// The flags `shl value, count` leaves, for counts from 2 to 31.
fn shl_flags(cpu: &mut CpuAbi, value: u32, count: u32) {
    logic_flags(cpu, value << count);
    cpu.eflags = (cpu.eflags & !0x800) | ((value >> (32 - count)) & 1);
    cpu.eflags_defined &= !0x800;
}

fn set_low(register: &mut u32, byte: u8) {
    *register = (*register & !0xff) | u32::from(byte);
}

/// `eax = address of the definition of the tag in eax`, through `edx`.
fn tag(mem: &Guest, tags: u32, index: u32) -> Result<u32, GuestFault> {
    mem.u32(((index & 0xffff) << 4).wrapping_add(tags).wrapping_add(8))
}

/// `0x1c3980`, `eax` an object: mark it as having a component, once.
fn component_created(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = (cpu.eax & 0xffff) * 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    let flags = cpu.eax.wrapping_add(0xc0);
    let byte = mem.u8(flags)?;
    set_low(&mut cpu.edx, byte);
    cpu.ecx = 1;
    test8(cpu, u32::from(byte & 1));
    if byte & 1 == 0 {
        let value = word(mem, flags)? | 1;
        mem.write(flags, value.to_le_bytes())?;
        logic_flags(cpu, u32::from(value));
        cpu.eax = mem.u32(CREATED_COUNT)?;
        let count = mem.u32(cpu.eax)?;
        mem.set_u32(cpu.eax, count.wrapping_add(1))?;
        // `inc` keeps CF, which the `or` above cleared.
        add_flags(cpu, count, 1);
        cpu.eflags &= !1;
    }
    mem.ret(cpu, 0)
}

fn activated(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    stamp_bodies(cpu, mem, 1)
}

fn deactivated(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    stamp_bodies(cpu, mem, 2)
}

/// `0x1c4fc0` and `0x1c5040`, `eax` a component: record `bit` for this tick
/// on each rigid body's entity.
fn stamp_bodies(cpu: &mut CpuAbi, mem: &mut Guest, bit: u8) -> Step {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = (cpu.eax & 0xffff) * 5;
    cpu.eax = mem.u32(COMPONENTS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.ecx <<= 5;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x74))?;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edx);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = 0;
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(GAME_TIME)?;
        cpu.edx = 0;
        loop {
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x40))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
            if cpu.eax != 0 {
                cpu.ebp = mem.u32(cpu.eax.wrapping_add(0xa8))?;
                let now = mem.u32(cpu.edi.wrapping_add(8))?;
                let flags = cpu.eax.wrapping_add(0xac);
                if cpu.ebp != now {
                    mem.write(flags, 0u16.to_le_bytes())?;
                }
                let value = mem.u8(flags)? | bit;
                mem.write(flags, [value])?;
                cpu.ebp = mem.u32(cpu.edi.wrapping_add(8))?;
                mem.set_u32(cpu.eax.wrapping_add(0xa8), cpu.ebp)?;
            }
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x74))?;
            cpu.esi = cpu.esi.wrapping_add(1);
            cpu.edx = cpu.edx.wrapping_add(0x60);
            cmp(cpu, cpu.esi, cpu.eax);
            if cpu.esi as i32 >= cpu.eax as i32 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x1c58a0`: whether collision damage is off this tick. The stored tick
/// covers itself and, when ahead, at most the last three.
fn damage_is_disabled(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(DAMAGE_DISABLED_TICK)?;
    set_low(&mut cpu.eax, 0);
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx != u32::MAX {
        cpu.eax = mem.u32(GAME_TIME)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        cpu.edx = cpu.eax.wrapping_sub(3);
        if (cpu.ecx as i32) < cpu.edx as i32 {
            cpu.eax = cpu.edx;
        } else if cpu.eax as i32 >= cpu.ecx as i32 {
            cpu.eax = cpu.ecx;
        }
        cmp(cpu, cpu.eax, cpu.ecx);
        let equal = cpu.eax == cpu.ecx;
        set_low(&mut cpu.eax, u8::from(equal));
    }
    mem.ret(cpu, 0)
}

/// `0x1ce2e0`, thiscall: copy the byte at `+4` to the argument.
fn get_early_out(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(cpu.ecx.wrapping_add(4))?;
    set_low(&mut cpu.ecx, byte);
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    mem.write(cpu.eax, [byte])?;
    mem.ret(cpu, 4)
}

/// The value of the first property keyed `0x2001`, with the count in `eax`
/// and the object in `esi`. Loads the array into `base`.
fn property_2001(cpu: &mut CpuAbi, mem: &Guest, base: u32) -> Result<Option<u32>, GuestFault> {
    logic_flags(cpu, cpu.eax);
    cpu.ecx = 0;
    if cpu.eax as i32 <= 0 {
        return Ok(None);
    }
    cpu.edx = base;
    loop {
        let key = mem.u32(cpu.edx)?;
        cmp(cpu, key, 0x2001);
        if key == 0x2001 {
            return Ok(Some(mem.u32(
                base.wrapping_add(cpu.ecx.wrapping_mul(8)).wrapping_add(4),
            )?));
        }
        cpu.ecx = cpu.ecx.wrapping_add(1);
        cpu.edx = cpu.edx.wrapping_add(8);
        cmp(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx as i32 >= cpu.eax as i32 {
            return Ok(None);
        }
    }
}

/// `0x1c3f30`, `eax` the collidable's entity, `ebx` the filter mode and
/// three stack arguments: the object to cull, or -1.
fn cull_filter(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x34))?;
    cpu.ecx = 0;
    push(cpu, mem, cpu.edi)?;
    if cpu.eax as i32 > 0 {
        cpu.edi = mem.u32(cpu.esi.wrapping_add(0x30))?;
    }
    let first = property_2001(cpu, mem, cpu.edi)?;
    cpu.ecx = first.unwrap_or(0);
    cpu.edi = u32::MAX;
    cmp(cpu, cpu.ecx, cpu.edi);
    if cpu.ecx == cpu.edi {
        return cull_filter_done(cpu, mem);
    }
    if cpu.eax as i32 > 0 {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x30))?;
    }
    cpu.eax = property_2001(cpu, mem, cpu.esi)?.unwrap_or(0);
    let wanted = mem.u32(cpu.esp.wrapping_add(0x14))?;
    cmp(cpu, cpu.eax, wanted);
    if cpu.eax == wanted {
        return cull_filter_done(cpu, mem);
    }
    cpu.ecx = mem.u32(COMPONENTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = (cpu.eax & 0xffff) * 5;
    shl_flags(cpu, cpu.eax, 5);
    cpu.eax <<= 5;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.eax = cpu.esi;
    mem.call(cpu, OBJECT_IS_CULLED, OBJECT_IS_CULLED_RESUME)
}

fn cull_filter_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn cull_filter_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let culled = cpu.eax as u8;
    test8(cpu, u32::from(culled));
    if culled != 0 {
        let anyway = mem.u8(cpu.esp.wrapping_add(0x10))?;
        set_low(&mut cpu.eax, anyway);
        test8(cpu, u32::from(anyway));
        if anyway == 0 {
            return cull_filter_done(cpu, mem);
        }
    }
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    let any_object = mem.u8(cpu.esp.wrapping_add(0xc))?;
    set_low(&mut cpu.ecx, any_object);
    cpu.eax = (cpu.esi & 0xffff) * 3;
    cpu.edx = cpu.edx.wrapping_add(cpu.eax * 4);
    cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.eax >>= 14;
    let skip = cpu.eax as u8 & 1;
    set_low(&mut cpu.eax, skip);
    test8(cpu, u32::from(any_object));
    if any_object == 0 {
        let flags = mem.u8(cpu.edx.wrapping_add(2))?;
        test8(cpu, u32::from(flags & 1));
        if flags & 1 == 0 {
            return cull_filter_done(cpu, mem);
        }
    }
    test8(cpu, u32::from(skip));
    if skip == 0 {
        let kind = mem.u8(cpu.edx.wrapping_add(3))?;
        set_low(&mut cpu.ecx, kind);
        cpu.eax = 1u32.wrapping_shl(u32::from(kind));
        test8(cpu, cpu.eax & 3);
        if cpu.eax & 3 != 0 {
            // Bipeds and vehicles, from mode 2 and only unparented.
            cmp(cpu, cpu.ebx, 2);
            if (cpu.ebx as i32) < 2 {
                return cull_filter_done(cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
            let parent = mem.u32(cpu.ecx.wrapping_add(0x13c))?;
            cmp(cpu, parent, cpu.edi);
            if parent == cpu.edi {
                cpu.edi = cpu.esi;
            }
            return cull_filter_done(cpu, mem);
        }
        // `test ah, 8`: the sign is bit 7 of AH.
        test8(cpu, (cpu.eax >> 8) & 8);
        if cpu.eax & 0x800 == 0 {
            return cull_filter_done(cpu, mem);
        }
        cmp(cpu, cpu.ebx, 1);
        if (cpu.ebx as i32) < 1 {
            return cull_filter_done(cpu, mem);
        }
    }
    cpu.edi = cpu.esi;
    cull_filter_done(cpu, mem)
}

/// `0x1cefb0`, `eax` a rigid body index, the component on the stack: save
/// the body's position and both velocities.
fn save_body_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0x24);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x30))?;
    cpu.ebx = mem.u32(cpu.ebp.wrapping_add(0x70))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax.wrapping_mul(3);
    push(cpu, mem, cpu.edi)?;
    cpu.esi <<= 5;
    cpu.edi = cpu.esp.wrapping_add(0x28);
    cpu.ecx = cpu.ebp;
    add_flags(cpu, cpu.ebx, cpu.esi);
    cpu.ebx = cpu.ebx.wrapping_add(cpu.esi);
    mem.call(cpu, BODY_POSITION, BODY_POSITION_RESUME)
}

/// `movss xmm0, [addr]`.
fn load_xmm0(cpu: &mut CpuAbi, mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    let value = mem.u32(addr)?;
    cpu.xmm[0] = u128::from(value).to_le_bytes();
    Ok(value)
}

fn save_body_state_rest(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x70))?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x40))?;
    let fixed = mem.u8(cpu.esi.wrapping_add(0x40))?;
    set_low(&mut cpu.ecx, fixed);
    test8(cpu, u32::from(fixed));
    cpu.edx = mem.u32(ZERO_VECTOR)?;
    // The linear velocity.
    if fixed == 0 {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x3c))?;
        let x = load_xmm0(cpu, mem, cpu.eax.wrapping_add(0x40))?;
        add_flags(cpu, cpu.eax, 0x40);
        cpu.eax = cpu.eax.wrapping_add(0x40);
        mem.set_u32(at(cpu, 0x10), x)?;
        let y = load_xmm0(cpu, mem, cpu.eax.wrapping_add(4))?;
        cpu.edi = mem.u32(at(cpu, 0x10))?;
        mem.set_u32(at(cpu, 0x14), y)?;
        let z = load_xmm0(cpu, mem, cpu.eax.wrapping_add(8))?;
        mem.set_u32(at(cpu, 0x18), z)?;
    } else {
        cpu.eax = cpu.edx;
        cpu.edi = mem.u32(cpu.eax)?;
        cpu.ebp = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        mem.set_u32(at(cpu, 0x14), cpu.ebp)?;
        mem.set_u32(at(cpu, 0x18), cpu.eax)?;
    }
    // The angular velocity.
    test8(cpu, u32::from(fixed));
    if fixed == 0 {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x3c))?;
        let x = load_xmm0(cpu, mem, cpu.eax.wrapping_add(0x50))?;
        add_flags(cpu, cpu.eax, 0x50);
        cpu.eax = cpu.eax.wrapping_add(0x50);
        mem.set_u32(at(cpu, 0x1c), x)?;
        let y = load_xmm0(cpu, mem, cpu.eax.wrapping_add(4))?;
        mem.set_u32(at(cpu, 0x20), y)?;
        let z = load_xmm0(cpu, mem, cpu.eax.wrapping_add(8))?;
        cpu.ecx = mem.u32(at(cpu, 0x20))?;
        cpu.eax = mem.u32(at(cpu, 0x1c))?;
        mem.set_u32(at(cpu, 0x24), z)?;
        cpu.edx = mem.u32(at(cpu, 0x24))?;
    } else {
        cpu.eax = mem.u32(cpu.edx)?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(4))?;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    }
    cpu.ebp = mem.u32(at(cpu, 0x28))?;
    cpu.esi = cpu.ebx;
    mem.set_u32(cpu.esi, cpu.ebp)?;
    cpu.ebp = mem.u32(at(cpu, 0x2c))?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.ebp)?;
    cpu.ebp = mem.u32(at(cpu, 0x30))?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.ebp)?;
    cpu.esi = cpu.ebx.wrapping_add(0xc);
    mem.set_u32(cpu.esi, cpu.edi)?;
    cpu.edi = mem.u32(at(cpu, 0x14))?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edi)?;
    cpu.edi = mem.u32(at(cpu, 0x18))?;
    cpu.ebx = cpu.ebx.wrapping_add(0x18);
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.edi)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx, cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.ecx)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(8), cpu.edx)?;
    cpu.ebx = pop(cpu, mem)?;
    add_flags(cpu, cpu.esp, 0x24);
    cpu.esp = cpu.esp.wrapping_add(0x24);
    mem.ret(cpu, 4)
}

/// `0x1cfe70`, `ecx` a node index, the component on the stack. The node
/// chain is walked for a rigid body, but the value returned is the last
/// component body with a positive word at `+0x4c`, or -1.
fn rigid_body_of_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.eax &= 0xffff;
    cpu.edx = cpu.eax * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.edx)?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.edx = tag(mem, cpu.eax, cpu.edx)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x38))?;
    cpu.edx = tag(mem, cpu.eax, cpu.edx)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x24))?;
    cpu.edx &= 0xffff;
    push(cpu, mem, cpu.ebx)?;
    cpu.edx = tag(mem, cpu.eax, cpu.edx)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0xc8))?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = u32::MAX;
    cmp(cpu, cpu.ecx, cpu.eax);
    let in_range = (cpu.ecx as i32) < cpu.eax as i32;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    let found = cpu.esp.wrapping_add(0x10);
    mem.set_u32(found, cpu.ebp)?;
    let mut search_unused = true;
    if in_range {
        cpu.esi = mem.u32(cpu.edx.wrapping_add(0x38))?;
        cpu.eax = cpu.ecx.wrapping_mul(3);
        cpu.edi = cpu.ecx;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0xcc))?;
        let next = word(
            mem,
            cpu.ecx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(6),
        )?;
        cpu.ebx = (cpu.ebx & !0xffff) | u32::from(next);
        cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
        loop {
            cpu.eax = 0;
            logic_flags(cpu, cpu.esi);
            if cpu.esi as i32 > 0 {
                cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x3c))?;
                loop {
                    cpu.ebp = word(mem, cpu.ecx)? as i16 as u32;
                    cmp(cpu, cpu.ebp, cpu.edi);
                    if cpu.ebp == cpu.edi {
                        cpu.ebp = cpu.eax;
                        mem.set_u32(found, cpu.ebp)?;
                        break;
                    }
                    cpu.eax = cpu.eax.wrapping_add(1);
                    cpu.ecx = cpu.ecx.wrapping_add(0x90);
                    cmp(cpu, cpu.eax, cpu.esi);
                    if cpu.eax as i32 >= cpu.esi as i32 {
                        cpu.ebp = mem.u32(found)?;
                        break;
                    }
                }
            }
            let next = cpu.ebx as u16;
            sub_flags(cpu, cpu.ebx, 0xffff, 16);
            cpu.edi = next as i16 as u32;
            cmp(cpu, cpu.ebp, u32::MAX);
            if next == 0xffff {
                search_unused = cpu.ebp == u32::MAX;
                break;
            }
            if cpu.ebp != u32::MAX {
                search_unused = false;
                break;
            }
        }
    }
    if search_unused {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x38))?;
        cpu.eax = 0;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x3c))?;
            loop {
                let node = word(mem, cpu.edx)?;
                sub_flags(cpu, u32::from(node), 0xffff, 16);
                if node == 0xffff {
                    break;
                }
                cpu.eax = cpu.eax.wrapping_add(1);
                cpu.edx = cpu.edx.wrapping_add(0x90);
                cmp(cpu, cpu.eax, cpu.ecx);
                if cpu.eax as i32 >= cpu.ecx as i32 {
                    break;
                }
            }
        }
    }
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x18))?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x74))?;
    cpu.eax = u32::MAX;
    cpu.ecx = 0;
    logic_flags(cpu, cpu.esi);
    if cpu.esi as i32 > 0 {
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x70))?.wrapping_add(0x4c);
        loop {
            let value = mem.u32(cpu.edx)?;
            if value as i32 > 0 {
                cpu.eax = cpu.ecx;
            }
            cpu.ecx = cpu.ecx.wrapping_add(1);
            cpu.edx = cpu.edx.wrapping_add(0x60);
            cmp(cpu, cpu.ecx, cpu.esi);
            if cpu.ecx as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x1d1d00`: whether the object of component `edx` belongs in phantom
/// `eax` of component `ecx`, in `al`.
fn belongs_in_phantom(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    set_low(&mut cpu.eax, 0);
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx == u32::MAX {
        cpu.esi = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.eax = mem.u32(COMPONENTS)?;
    cpu.ecx = (cpu.ecx & 0xffff) * 5;
    cpu.ecx <<= 5;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(8))?;
    cpu.ecx &= 0xffff;
    cpu.eax = cpu.ecx * 3;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = tag(mem, cpu.ecx, cpu.eax)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x38))?;
    cpu.eax = tag(mem, cpu.ecx, cpu.eax)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
    cpu.ecx = tag(mem, cpu.ecx, cpu.eax)?;
    cpu.eax = cpu.esi.wrapping_mul(3);
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.esi = word(
        mem,
        cpu.esi
            .wrapping_add(cpu.eax.wrapping_mul(4))
            .wrapping_add(8),
    )? as i16 as u32;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
    cpu.esi = cpu.esi.wrapping_mul(0x68);
    cpu.edx &= 0xffff;
    cpu.ecx = cpu.edx * 5;
    cpu.ecx <<= 5;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(8))?;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.ebx);
    cpu.edx &= 0xffff;
    cpu.edx *= 3;
    cpu.edx <<= 2;
    cpu.esi = cpu.esi.wrapping_add(cpu.eax);
    let header = cpu.edx.wrapping_add(cpu.edi);
    cpu.eax = mem.u32(header.wrapping_add(8))?;
    // The `push ecx` slot holds the object, and the last `pop ecx` takes it.
    let object = cpu.esp.wrapping_add(0x10);
    mem.set_u32(object, cpu.eax)?;
    cpu.eax = mem.u8(cpu.ecx.wrapping_add(0x1c))? as i8 as u32;
    cpu.ecx = u32::from(mem.u8(header.wrapping_add(3))?);
    cpu.ebx = 1u32.wrapping_shl(cpu.ecx);
    let kind = cpu.ebx;
    test8(cpu, kind & 3);
    let mut unit = false;
    if kind & 3 != 0 {
        cpu.edx = mem.u32(header.wrapping_add(8))?;
        let parent = mem.u32(cpu.edx.wrapping_add(0x13c))?;
        cmp(cpu, parent, u32::MAX);
        unit = parent != u32::MAX;
    }
    set_low(&mut cpu.edx, u8::from(unit));
    test8(cpu, kind & 1);
    let mut flying = false;
    if kind & 1 != 0 {
        cpu.edi = mem.u32(object)?;
        let mut byte = mem.u8(cpu.edi.wrapping_add(0x10a))?;
        byte >>= 2;
        set_low(&mut cpu.ebx, byte);
        test8(cpu, u32::from(byte & 1));
        flying = byte & 1 != 0;
    }
    set_low(&mut cpu.ebx, u8::from(flying));
    let belongs = phantom_accepts(cpu, mem, unit, flying)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    if belongs {
        cpu.ebx = pop(cpu, mem)?;
        set_low(&mut cpu.eax, 1);
    } else {
        set_low(&mut cpu.eax, 0);
        logic_flags(cpu, 0);
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The phantom record at `esi` against the object's size in `eax` and type
/// in `ecx`.
fn phantom_accepts(
    cpu: &mut CpuAbi,
    mem: &Guest,
    unit: bool,
    flying: bool,
) -> Result<bool, GuestFault> {
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.edi = mem.u8(cpu.esi.wrapping_add(4))? as i8 as u32;
        cmp(cpu, cpu.edi, cpu.eax);
        if cpu.edi as i32 > cpu.eax as i32 {
            return Ok(false);
        }
        cpu.edi = mem.u8(cpu.esi.wrapping_add(5))? as i8 as u32;
        cmp(cpu, cpu.edi, cpu.eax);
        if (cpu.edi as i32) < cpu.eax as i32 {
            return Ok(false);
        }
    }
    test8(cpu, u32::from(unit));
    cpu.eax = mem.u32(cpu.esi)?;
    let excluded = if unit { 8 } else { 0x10 };
    test8(cpu, cpu.eax & excluded);
    if cpu.eax & excluded != 0 {
        return Ok(false);
    }
    test8(cpu, u32::from(flying));
    if flying {
        logic_flags(cpu, cpu.eax & 0x0800_0000);
        if cpu.eax & 0x0800_0000 != 0 {
            return Ok(false);
        }
    }
    add_flags(cpu, cpu.ecx, 5);
    cpu.ecx = cpu.ecx.wrapping_add(5);
    cpu.edx = 1u32.wrapping_shl(cpu.ecx);
    logic_flags(cpu, cpu.eax & cpu.edx);
    Ok(cpu.eax & cpu.edx == 0)
}

/// `0x1d3880`, `eax` a component, `ebx` and `edi` two of the four size
/// outputs and the other two on the stack: the total in `eax`.
fn heap_usage(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x8c))?;
    cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.ecx = cpu.ecx.wrapping_mul(9) << 3;
    mem.set_u32(cpu.edx, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x84))? & 0x7fff_ffff;
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(0xc))?;
    cpu.ecx <<= 2;
    mem.set_u32(cpu.ebp, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x94))?;
    push(cpu, mem, cpu.esi)?;
    if cpu.ecx != 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))? & 0x7fff_ffff;
    }
    cpu.edx = cpu.ecx.wrapping_mul(8);
    mem.set_u32(cpu.ebx, cpu.edx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x78))? & 0x7fff_ffff;
    cpu.ecx = cpu.ecx.wrapping_mul(3) << 5;
    mem.set_u32(cpu.edi, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x74))?;
    cpu.edx = 0;
    if cpu.ecx as i32 > 0 {
        cpu.esi = 0;
        loop {
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(cpu.ecx).wrapping_add(0x4c))?;
            if cpu.ecx as i32 > 4 {
                cpu.ecx = ((cpu.ecx.wrapping_add(3) as i32 >> 2) << 2) as u32;
                let sum = mem.u32(cpu.edi)?;
                mem.set_u32(cpu.edi, sum.wrapping_add(cpu.ecx))?;
            }
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x74))?;
            cpu.edx = cpu.edx.wrapping_add(1);
            cpu.esi = cpu.esi.wrapping_add(0x60);
            if cpu.edx as i32 >= cpu.ecx as i32 {
                break;
            }
        }
    }
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0xc))?;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.esi = mem.u32(cpu.edi)?;
    cpu.edx = mem.u32(cpu.ebp)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.eax = cpu.eax.wrapping_add(cpu.esi).wrapping_add(cpu.edx);
    cpu.esi = pop(cpu, mem)?;
    add_flags(cpu, cpu.eax, cpu.ecx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown Havok query at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site
                    .resume
                    .as_ref()
                    .is_some_and(|r| dispatch.resume_claimed(r.pc[0])),
            "duplicate Havok query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok query at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some(resume) = &site.resume {
            let run = resume.run;
            dispatch.implement_resumes(entry, &resume.pc, move |cpu, ctx, _| {
                run(cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
