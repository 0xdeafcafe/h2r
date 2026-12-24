//! Parts of the Havok component, as native Rust: its shape properties, the
//! bodies' activation and saved state, phantom notifications and the small
//! records it keeps. Guest memory is read and written in the retail order,
//! every register and flag is left as the original leaves it, and every
//! callee is still called.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-component";
pub(crate) const NAME: &str = "Havok component";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The Havok component table: 160-byte entries, as above.
const COMPONENTS: u32 = 0x51e9b8;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e3b44;
const ACTIVE_COUNT: u32 = 0x51e9a0;
const ZERO_VECTOR: u32 = 0x4687a4;
const ZERO_TRANSLATION: u32 = 0x468788;
const HITS_ENABLED: u32 = 0x47f06f;
const PHANTOM_VTABLE: u32 = 0x455950;
const SHAPE_GROUP_TARGETS: u32 = 0x1d6ab0;
const SHAPE_GROUP_INDEX: u32 = 0x1d6ac4;

type Step = Result<TransferAbi, GuestFault>;
/// A body from its entry or one of its resume points, named by `pc`.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: Run,
}

const fn site(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

// In address order.
static SITES: &[Site] = &[
    site(
        0x1cec80,
        125,
        0x91a27cfa375f3eac,
        &[0x1cecf5],
        dispose_marked,
    ),
    site(
        0x1cf0b0,
        98,
        0xbc4e69d9f7f89824,
        &[0x1cf0bf, 0x1cf0da],
        component_new,
    ),
    site(
        0x1cf220,
        94,
        0xdad96ddaac4c0b1e,
        &[0x1cf241, 0x1cf24e],
        component_delete,
    ),
    site(0x1cf280, 42, 0xcbb116575acef264, &[], component_index),
    site(
        0x1cf2b0,
        72,
        0x043b1bb5717608c6,
        &[0x1cf2e3, 0x1cf2f4],
        set_component_index,
    ),
    site(0x1cf300, 42, 0xa6146314a8f38f0f, &[], body_index),
    site(
        0x1cf330,
        72,
        0x011c7cdba1e14e84,
        &[0x1cf363, 0x1cf374],
        set_body_index,
    ),
    site(0x1cf380, 45, 0x4f0c635e2db3ca1c, &[], surface_velocity),
    site(
        0x1cf3b0,
        72,
        0xd42603a30b04ac86,
        &[0x1cf3e3, 0x1cf3f4],
        set_surface_velocity,
    ),
    site(
        0x1cf8b0,
        151,
        0x17a80adf9d9878b7,
        &[],
        contact_point_properties,
    ),
    site(
        0x1d0080,
        195,
        0xa499d009776c3f24,
        &[
            0x1d00c9, 0x1d00f6, 0x1d0100, 0x1d0110, 0x1d011a, 0x1d0122, 0x1d012f,
        ],
        add_rigid_body,
    ),
    site(
        0x1d0150,
        102,
        0x6378b8da2fa5d700,
        &[0x1d018c],
        add_constraint,
    ),
    site(
        0x1d0c00,
        30,
        0x49464cca28734979,
        &[0x1d0c15],
        body_is_keyframed,
    ),
    site(0x1d1230, 37, 0xd165729bdc909b10, &[0x1d1251], body_radius),
    site(0x1d1820, 78, 0xf7fa573246fe7c49, &[0x1d182b], phantom_new),
    site(
        0x1d18c0,
        67,
        0x3d6a80df69e17426,
        &[0x1d18cb, 0x1d18f6],
        deactivate_low_frequency,
    ),
    site(
        0x1d1b60,
        162,
        0x6c7565ce3e73b89f,
        &[0x1d1bc3, 0x1d1bd6, 0x1d1be9],
        restore_body_state,
    ),
    site(
        0x1d2460,
        63,
        0x0edb993aaebf8acb,
        &[0x1d2488, 0x1d249e],
        update_phantom_version,
    ),
    site(
        0x1d4880,
        108,
        0x8767dcabd7c05edc,
        &[0x1d48ae],
        add_cd_body_pair,
    ),
    site(0x1d5460, 149, 0x5773986a3d2f986d, &[0x1d54cf], find_impact),
    site(0x1d56a0, 72, 0x84dff1974830b166, &[0x1d56c5], build_crate),
    site(0x1d69d0, 256, 0x7690fb6fe5f027e8, &[], shape_group),
    site(
        0x1d6ad0,
        165,
        0x1ed12ab2572af234,
        &[0x1d6b5f, 0x1d6b73],
        postprocess_model,
    ),
    site(
        0x1d6ca0,
        84,
        0x73be09a1806ede84,
        &[0x1d6cf3],
        build_creature,
    ),
    site(
        0x1d7300,
        139,
        0xe4630115042f9d05,
        &[0x1d7316, 0x1d7323, 0x1d733b, 0x1d734e, 0x1d7377],
        build_sweep_shape,
    ),
    site(
        0x1d86d0,
        221,
        0xbe069e938789f8a5,
        &[0x1d8755, 0x1d8774],
        rigid_body_record,
    ),
    site(
        0x1d8df0,
        80,
        0x55c42408c8a09697,
        &[0x1d8e19, 0x1d8e37],
        set_deactivator,
    ),
    site(
        0x1d8e40,
        51,
        0x42e6a4d8ad8ea9de,
        &[0x1d8e4e, 0x1d8e61, 0x1d8e6e],
        set_linear_velocity,
    ),
    site(
        0x1d8e80,
        63,
        0x81d7de989d006d9e,
        &[0x1d8e8d, 0x1d8ea0, 0x1d8ebb],
        set_transform,
    ),
    site(
        0x1d8ec0,
        54,
        0xebf404052767d8c8,
        &[0x1d8ecd, 0x1d8ee0, 0x1d8ef2],
        apply_point_impulse,
    ),
];

/// The callees called directly, which the lift must keep.
const TARGETS: &[u32] = &[
    0x16b840, 0x16ba40, 0x182aa0, 0x1c3770, 0x1cefb0, 0x1cf2b0, 0x1cf330, 0x1cf3b0, 0x1cf950,
    0x1cf9f0, 0x1d0c20, 0x1d0dd0, 0x1d0e50, 0x1d1910, 0x1d5940, 0x1d6d00, 0x1d7400, 0x1d77d0,
    0x1d86d0, 0x2274f0, 0x279740, 0x2d9160, 0x2d91d0, 0x30bc40, 0x30bc60, 0x3123a0, 0x312530,
    0x314580, 0x314710,
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep. Virtual callees come from the image's
/// vtables, which the lift already follows.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    TARGETS.iter().copied()
}

/// The stack word at `esp + offset`.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// The word at `base + offset`.
fn at(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(base.wrapping_add(offset))
}

fn half(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn set_byte(mem: &mut Guest, addr: u32, value: u8) -> Result<(), GuestFault> {
    mem.write(addr, [value])
}

fn set_half(mem: &mut Guest, addr: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(addr, value.to_le_bytes())
}

fn set_low(register: &mut u32, value: u8) {
    *register = (*register & !0xff) | u32::from(value);
}

fn set_word(register: &mut u32, value: u16) {
    *register = (*register & !0xffff) | u32::from(value);
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `test`, `and` or `or` with an 8-bit result.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

fn or(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a | b);
    a | b
}

/// `inc` or `dec`: CF keeps its value and its definedness.
fn keep_carry(cpu: &mut CpuAbi, flags: impl FnOnce(&mut CpuAbi)) {
    let (value, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    flags(cpu);
    cpu.eflags = (cpu.eflags & !1) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

/// The flags a shift by two or more leaves, `carry` being the last bit out.
fn shift_flags(cpu: &mut CpuAbi, result: u32, carry: u32) {
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | (carry & 1);
    cpu.eflags_defined &= !0x800;
}

fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shift_flags(cpu, value << count, value >> (32 - count));
    value << count
}

/// `0x1cec80`, leaving a map: delete every component in the bit array.
fn dispose_marked(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1cec80 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(COMPONENTS)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ebx;
        cpu.ebp = or(cpu, cpu.ebp, u32::MAX);
    } else {
        cpu.ebx = mem.u32(COMPONENTS)?;
    }
    cpu.eax = cpu.ebp.wrapping_add(1);
    logic_flags(cpu, cpu.eax);
    let mut found = false;
    if cpu.eax as i32 >= 0 {
        cpu.esi = at(mem, cpu.edi, 0x38)?;
        cmp(cpu, cpu.eax, cpu.esi);
        if (cpu.eax as i32) < cpu.esi as i32 {
            cpu.edx = at(mem, cpu.edi, 0x48)?;
            loop {
                cpu.ebp = 1 << (cpu.eax & 31);
                cpu.ecx = (cpu.eax as i32 >> 5) as u32;
                let bits = at(mem, cpu.edx, cpu.ecx.wrapping_mul(4))?;
                and(cpu, bits, cpu.ebp);
                if bits & cpu.ebp != 0 {
                    found = true;
                    break;
                }
                cpu.eax = cpu.eax.wrapping_add(1);
                cmp(cpu, cpu.eax, cpu.esi);
                if cpu.eax as i32 >= cpu.esi as i32 {
                    break;
                }
            }
        }
    }
    if found {
        cmp(cpu, cpu.eax, u32::MAX);
        found = cpu.eax != u32::MAX;
    }
    if !found {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        set_byte(mem, cpu.ebx.wrapping_add(0x29), 0)?;
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.ecx = at(mem, cpu.edi, 0x24)?;
    cpu.esi = at(mem, cpu.edi, 0x44)?;
    cpu.ecx = cpu.ecx.wrapping_mul(cpu.eax).wrapping_add(cpu.esi);
    let salt = half(mem, cpu.ecx)?;
    cpu.ecx = ((u32::from(salt) << 16) | cpu.eax) & 0xffff;
    cpu.esi = cpu.ecx * 5;
    cpu.ebp = cpu.eax;
    cpu.eax = at(mem, cpu.ebx, 0x44)?;
    cpu.esi = add(cpu, cpu.esi << 5, cpu.eax);
    mem.call(cpu, 0x1cf9f0, 0x1cecf5)
}

/// `0x1cf0b0`, `eax` an object: create its component and count it active.
fn component_new(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1cf0b0 {
        cpu.edx = mem.u32(COMPONENTS)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = cpu.eax;
        return mem.call(cpu, 0x16b840, 0x1cf0bf);
    }
    if pc == 0x1cf0bf {
        cpu.ecx = at(mem, cpu.edx, 0x44)?;
        cpu.edi = cpu.eax;
        cpu.eax = (cpu.eax & 0xffff) * 5;
        cpu.eax = add(cpu, cpu.eax << 5, cpu.ecx);
        if cpu.eax != 0 {
            cpu.edx = cpu.esi;
            return mem.call(cpu, 0x1cf950, 0x1cf0da);
        }
    }
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = at(mem, cpu.ecx, 0x44)?;
    cpu.esi &= 0xffff;
    cpu.eax = cpu.esi * 3;
    cpu.eax = at(mem, cpu.edx, cpu.eax * 4 + 8)?;
    let flags = cpu.eax.wrapping_add(0xc0);
    let low = mem.u8(flags)?;
    set_low(&mut cpu.edx, low);
    cpu.ecx = 1;
    logic8(cpu, u32::from(low & 1));
    if low & 1 == 0 {
        let value = half(mem, flags)? | 1;
        set_half(mem, flags, value)?;
        logic_flags(cpu, value as i16 as u32);
        cpu.eax = mem.u32(ACTIVE_COUNT)?;
        let count = mem.u32(cpu.eax)?;
        let count = inc(cpu, count);
        mem.set_u32(cpu.eax, count)?;
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x1cf220`, `ebx` a component: release it and its object's mark.
fn component_delete(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1cf220 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.ebx & 0xffff;
            cpu.esi = cpu.eax * 5;
            cpu.eax = mem.u32(COMPONENTS)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = at(mem, cpu.eax, 0x44)?;
            cpu.esi = add(cpu, cpu.esi << 5, cpu.edi);
            cpu.edi = at(mem, cpu.esi, 8)?;
            mem.call(cpu, 0x1cf9f0, 0x1cf241)
        }
        0x1cf241 => {
            cpu.edx = mem.u32(COMPONENTS)?;
            cpu.eax = cpu.ebx;
            mem.call(cpu, 0x16ba40, 0x1cf24e)
        }
        _ => {
            cpu.edx = mem.u32(OBJECTS)?;
            cpu.eax = at(mem, cpu.edx, 0x44)?;
            cpu.edi &= 0xffff;
            cpu.ecx = cpu.edi * 3;
            cpu.eax = at(mem, cpu.eax, cpu.ecx * 4 + 8)?;
            let flags = cpu.eax.wrapping_add(0xc0);
            let low = mem.u8(flags)?;
            logic8(cpu, u32::from(low & 1));
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            if low & 1 != 0 {
                let value = mem.u8(flags)? & 0xfe;
                set_byte(mem, flags, value)?;
                logic8(cpu, u32::from(value));
                cpu.eax = mem.u32(ACTIVE_COUNT)?;
                let count = mem.u32(cpu.eax)?;
                let count = dec(cpu, count);
                mem.set_u32(cpu.eax, count)?;
            }
            mem.ret(cpu, 0)
        }
    }
}

/// Find the property keyed `key` on the object in `ecx`: its value, or zero.
fn property(cpu: &mut CpuAbi, mem: &mut Guest, key: u32) -> Step {
    cpu.edx = at(mem, cpu.ecx, 0x34)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = 0;
    logic_flags(cpu, cpu.edx);
    if cpu.edx as i32 > 0 {
        cpu.esi = at(mem, cpu.ecx, 0x30)?;
        cpu.ecx = cpu.esi;
        loop {
            let found = mem.u32(cpu.ecx)?;
            cmp(cpu, found, key);
            if found == key {
                cpu.eax = at(mem, cpu.esi, cpu.eax.wrapping_mul(8).wrapping_add(4))?;
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            cpu.eax = cpu.eax.wrapping_add(1);
            cpu.ecx = cpu.ecx.wrapping_add(8);
            cmp(cpu, cpu.eax, cpu.edx);
            if cpu.eax as i32 >= cpu.edx as i32 {
                break;
            }
        }
    }
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn component_index(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    property(cpu, mem, 0x2001)
}

fn body_index(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    property(cpu, mem, 0x2002)
}

/// `0x1cf380`: the object is a stack argument.
fn surface_velocity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 4)?;
    property(cpu, mem, 0x2003)
}

/// Set the property keyed `key` on the object in `esi` to the stack
/// argument, removing the old one first. `removed` and `added` are the
/// resume points after the two calls.
fn set_property(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    key: u32,
    removed: u32,
    added: u32,
) -> Step {
    if pc == added {
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    if pc != removed {
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = at(mem, cpu.esi, 0x34)?;
        cpu.eax = 0;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            cpu.edx = at(mem, cpu.esi, 0x30)?;
            loop {
                let found = mem.u32(cpu.edx)?;
                cmp(cpu, found, key);
                if found == key {
                    push(cpu, mem, key)?;
                    cpu.eax = cpu.esp.wrapping_add(4);
                    push(cpu, mem, cpu.eax)?;
                    cpu.ecx = cpu.esi;
                    return mem.call(cpu, 0x3123a0, removed);
                }
                cpu.eax = cpu.eax.wrapping_add(1);
                cpu.edx = cpu.edx.wrapping_add(8);
                cmp(cpu, cpu.eax, cpu.ecx);
                if cpu.eax as i32 >= cpu.ecx as i32 {
                    break;
                }
            }
        }
    }
    cpu.ecx = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, key)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x312530, added)
}

fn set_component_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_property(pc, cpu, mem, 0x2001, 0x1cf2e3, 0x1cf2f4)
}

fn set_body_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_property(pc, cpu, mem, 0x2002, 0x1cf363, 0x1cf374)
}

fn set_surface_velocity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_property(pc, cpu, mem, 0x2003, 0x1cf3e3, 0x1cf3f4)
}

/// `0x1cf8b0`, `eax` a component, `edi` its settings, `esi` the output:
/// some bipeds and vehicles get zero in the contact's `+8`.
fn contact_point_properties(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(COMPONENTS)?;
    cpu.edx = at(mem, cpu.ecx, 0x44)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.eax = (cpu.eax & 0xffff) * 5;
    cpu.eax = at(mem, cpu.edx, (cpu.eax << 5).wrapping_add(8))?;
    cpu.edx = at(mem, cpu.ecx, 0x44)?;
    cpu.eax = (cpu.eax & 0xffff) * 3;
    let kind = mem.u8(cpu.edx.wrapping_add(cpu.eax * 4 + 3))?;
    set_low(&mut cpu.ecx, kind);
    cpu.eax = cpu.edx.wrapping_add(cpu.eax * 4);
    cpu.edx = 1u32.wrapping_shl(u32::from(kind));
    let unit = cpu.edx & 2 != 0;
    logic8(cpu, cpu.edx & 2);
    let mut floats = false;
    if unit {
        cpu.eax = at(mem, cpu.eax, 8)?;
        cpu.ecx = mem.u32(cpu.eax)?;
        cpu.edx = mem.u32(TAGS)?;
        cpu.ecx = (cpu.ecx & 0xffff) << 4;
        cpu.ecx = at(mem, cpu.ecx, cpu.edx.wrapping_add(8))?;
        cpu.edx = at(mem, cpu.ecx, 0x1ec)? >> 0x13;
        let flying = cpu.edx & 1;
        logic8(cpu, flying);
        if flying != 0 {
            let seat = at(mem, cpu.eax, 0x248)?;
            cmp(cpu, seat, u32::MAX);
            floats = seat != u32::MAX;
            if !floats {
                cpu.eax = at(mem, cpu.eax, 0x134)? >> 1;
                floats = cpu.eax & 1 != 0;
                logic8(cpu, cpu.eax & 1);
            }
        }
    }
    let scale = if floats { 0 } else { at(mem, cpu.edi, 0x3c)? };
    cpu.xmm[0] = [0; 16];
    cpu.xmm[0][..4].copy_from_slice(&scale.to_le_bytes());
    mem.set_u32(cpu.esi.wrapping_add(8), scale)?;
    cpu.ecx = at(mem, cpu.edi, 0x40)?;
    mem.set_u32(cpu.esi.wrapping_add(0xc), cpu.ecx)?;
    mem.ret(cpu, 0)
}

/// `0x1d0080`, `eax` a rigid body and the component, then the record's
/// three arguments on the stack: append the body and label its shape.
fn add_rigid_body(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d0080 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = at(mem, cpu.ecx, 0x44)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0x10)?;
            cpu.ecx = at(mem, cpu.ebp, 0x74)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = (at(mem, cpu.ebp, 8)? & 0xffff) * 3;
            cpu.eax = at(mem, cpu.edx, cpu.eax * 4 + 8)?;
            cpu.edx = at(mem, cpu.ebp, 0x78)?;
            cpu.ebx = cpu.ebp.wrapping_add(0x70);
            mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
            cpu.eax = at(mem, cpu.ebx, 4)?;
            cpu.edx = and(cpu, cpu.edx, 0x7fff_ffff);
            cmp(cpu, cpu.eax, cpu.edx);
            let full = cpu.eax == cpu.edx;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.ecx)?;
            if full {
                push(cpu, mem, 0x60)?;
                push(cpu, mem, cpu.ebx)?;
                return mem.call(cpu, 0x2d91d0, 0x1d00c9);
            }
            append_rigid_body(cpu, mem)
        }
        0x1d00c9 => {
            cpu.esp = add(cpu, cpu.esp, 8);
            append_rigid_body(cpu, mem)
        }
        0x1d00f6 => save_appended_body(cpu, mem),
        0x1d0100 => {
            cpu.eax = stack(cpu, mem, 0x10)?;
            cpu.ecx = at(mem, cpu.eax, 0xb4)?;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, 0x1cf2b0, 0x1d0110)
        }
        0x1d0110 => {
            cpu.edx = stack(cpu, mem, 0x18)?;
            push(cpu, mem, cpu.edx)?;
            mem.call(cpu, 0x1cf330, 0x1d011a)
        }
        0x1d011a => {
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            let kind = at(mem, cpu.eax, 0x18)?;
            mem.call(cpu, kind, 0x1d0122)
        }
        0x1d0122 => {
            cmp(cpu, cpu.eax, 7);
            if cpu.eax == 7 {
                return add_rigid_body_done(cpu, mem);
            }
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            let kind = at(mem, cpu.edx, 0x18)?;
            mem.call(cpu, kind, 0x1d012f)
        }
        _ => {
            cmp(cpu, cpu.eax, 6);
            if cpu.eax != 6 {
                let flags = cpu.ebp.wrapping_add(4);
                let value = mem.u32(flags)?;
                let value = or(cpu, value, 0x8000);
                mem.set_u32(flags, value)?;
            }
            add_rigid_body_done(cpu, mem)
        }
    }
}

fn append_rigid_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = at(mem, cpu.ebx, 4)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.edi = add(cpu, (cpu.eax * 3) << 5, cpu.ecx);
    cpu.eax = cpu.eax.wrapping_add(1);
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
    if cpu.edi == 0 {
        return save_appended_body(cpu, mem);
    }
    cpu.eax = stack(cpu, mem, 0x24)?;
    cpu.ecx = stack(cpu, mem, 0x20)?;
    cpu.edx = stack(cpu, mem, 0x1c)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, 0x1d86d0, 0x1d00f6)
}

fn save_appended_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x18)?;
    push(cpu, mem, cpu.ebp)?;
    mem.call(cpu, 0x1cefb0, 0x1d0100)
}

fn add_rigid_body_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// `0x1d0150`, `edx` a component: append a constraint and its two indices.
fn add_constraint(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d0150 {
        cpu.esp = cpu.esp.wrapping_sub(0xc);
        let first = half(mem, cpu.esp.wrapping_add(0x14))?;
        set_word(&mut cpu.eax, first);
        let second = half(mem, cpu.esp.wrapping_add(0x18))?;
        set_word(&mut cpu.ecx, second);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.edx;
        cpu.edx = at(mem, cpu.esi, 0x84)?;
        cpu.esi = cpu.esi.wrapping_add(0x7c);
        set_half(mem, cpu.esp.wrapping_add(4), first)?;
        cpu.eax = at(mem, cpu.esi, 4)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edx = and(cpu, cpu.edx, 0x7fff_ffff);
        cpu.edi = u32::MAX;
        logic_flags(cpu, cpu.edi);
        cmp(cpu, cpu.eax, cpu.edx);
        set_half(mem, cpu.esp.wrapping_add(0xa), second)?;
        if cpu.eax == cpu.edx {
            push(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, 0x2d91d0, 0x1d018c);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.eax = at(mem, cpu.esi, 4)?;
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.ecx = cpu.eax.wrapping_mul(3);
    cpu.eax = cpu.eax.wrapping_add(1);
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
    cpu.eax = stack(cpu, mem, 8)?;
    cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    cpu.edx = stack(cpu, mem, 0x18)?;
    mem.set_u32(cpu.ecx, cpu.eax)?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edi)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0xc)
}

/// `eax = bodies[eax].body` of the component in `ecx`, through `edx`.
fn component_body(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.edx = at(mem, cpu.ecx, 0x70)?;
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.eax = at(mem, cpu.eax, cpu.edx.wrapping_add(0x40))?;
    Ok(())
}

/// `0x1d0c00`: whether a body's motion is of kind 6.
fn body_is_keyframed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d0c00 {
        component_body(cpu, mem)?;
        cpu.ecx = at(mem, cpu.eax, 0x3c)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        let kind = at(mem, cpu.edx, 0x18)?;
        return mem.call(cpu, kind, 0x1d0c15);
    }
    // sub eax,6; neg eax; sbb eax,eax; inc eax
    let other = u32::from(cpu.eax != 6);
    cpu.eflags = (cpu.eflags & !1) | other;
    cpu.eflags_defined |= 1;
    cpu.eax = inc(cpu, 0u32.wrapping_sub(other));
    mem.ret(cpu, 0)
}

/// `0x1d1230`: a body's radius, from its shape through two stack outputs.
fn body_radius(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d1230 {
        component_body(cpu, mem)?;
        cpu.eax = at(mem, cpu.eax, 0xc)?;
        sub_flags(cpu, cpu.esp, 8, 32);
        cpu.esp = cpu.esp.wrapping_sub(8);
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = cpu.esp.wrapping_add(4);
        cpu.edx = cpu.esp.wrapping_add(8);
        return mem.call(cpu, 0x182aa0, 0x1d1251);
    }
    cpu.esp = add(cpu, cpu.esp, 8);
    mem.ret(cpu, 0)
}

/// `0x1d1820`, `esi` the phantom, `eax` its owner: construct it and keep the
/// owner's `0x2002` property.
fn phantom_new(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d1820 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
        push(cpu, mem, cpu.edi)?;
        cpu.ecx = cpu.esi;
        return mem.call(cpu, 0x314710, 0x1d182b);
    }
    cpu.eax = stack(cpu, mem, 8)?;
    mem.set_u32(cpu.esi.wrapping_add(0x60), cpu.eax)?;
    mem.set_u32(cpu.esi, PHANTOM_VTABLE)?;
    cpu.ecx = at(mem, cpu.edi, 0x34)?;
    cpu.eax = 0;
    logic_flags(cpu, cpu.ecx);
    let mut value = None;
    if cpu.ecx as i32 > 0 {
        cpu.edi = at(mem, cpu.edi, 0x30)?;
        cpu.edx = cpu.edi;
        loop {
            let key = mem.u32(cpu.edx)?;
            cmp(cpu, key, 0x2002);
            if key == 0x2002 {
                value = Some(at(mem, cpu.edi, cpu.eax.wrapping_mul(8).wrapping_add(4))?);
                break;
            }
            cpu.eax = cpu.eax.wrapping_add(1);
            cpu.edx = cpu.edx.wrapping_add(8);
            cmp(cpu, cpu.eax, cpu.ecx);
            if cpu.eax as i32 >= cpu.ecx as i32 {
                break;
            }
        }
    }
    cpu.eax = match value {
        Some(value) => value,
        None => {
            logic_flags(cpu, 0);
            0
        }
    };
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(0x64), cpu.eax)?;
    cpu.eax = cpu.esi;
    mem.ret(cpu, 4)
}

/// `0x1d18c0`, a result byte and a collidable on the stack: whether the
/// phantom should deactivate.
fn deactivate_low_frequency(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d18c0 {
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = cpu.esi;
        return mem.call(cpu, 0x1d1910, 0x1d18cb);
    }
    if pc == 0x1d18cb {
        let belongs = cpu.eax as u8;
        logic8(cpu, u32::from(belongs));
        if belongs == 0 {
            cpu.eax = stack(cpu, mem, 0x10)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esp.wrapping_add(0xb);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            return mem.call(cpu, 0x314580, 0x1d18f6);
        }
        cpu.eax = cpu.esp.wrapping_add(0x10);
        set_byte(mem, cpu.eax, 0)?;
    }
    let result = mem.u8(cpu.eax)?;
    set_low(&mut cpu.edx, result);
    cpu.eax = stack(cpu, mem, 0xc)?;
    set_byte(mem, cpu.eax, result)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x1d1b60`, `edi` a component, a saved state on the stack: restore each
/// masked body's transform and velocities.
fn restore_body_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d1b60 => {
            cpu.eax = at(mem, cpu.edi, 0x74)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = 0;
            logic_flags(cpu, cpu.eax);
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0xc)?;
            if cpu.eax as i32 <= 0 {
                return restore_body_state_done(cpu, mem);
            }
            cpu.eax = 0;
            logic_flags(cpu, 0);
            mem.set_u32(cpu.esp.wrapping_add(0xc), 0)?;
            push(cpu, mem, cpu.esi)?;
            restore_node(cpu, mem)
        }
        0x1d1bc3 => {
            cpu.eax = cpu
                .ebp
                .wrapping_add((cpu.esi.wrapping_mul(3).wrapping_add(0x342)).wrapping_mul(4));
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.ebx;
            mem.call(cpu, 0x1d0dd0, 0x1d1bd6)
        }
        0x1d1bd6 => {
            cpu.ecx = cpu
                .ebp
                .wrapping_add((cpu.esi.wrapping_mul(3).wrapping_add(0x402)).wrapping_mul(4));
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.ebx;
            mem.call(cpu, 0x1d0e50, 0x1d1be9)
        }
        _ => {
            if next_node(cpu, mem)? {
                restore_node(cpu, mem)
            } else {
                cpu.esi = pop(cpu, mem)?;
                restore_body_state_done(cpu, mem)
            }
        }
    }
}

/// From the loop head at `0x1d1b80` to the next call or the return.
fn restore_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.ecx = at(mem, cpu.edi, 0x70)?;
        cpu.eax = cpu.eax.wrapping_add(cpu.ecx);
        cpu.ecx = at(mem, cpu.eax, 0x4c)?;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            cpu.edx = at(mem, cpu.eax, 0x48)?;
            cpu.esi = mem.u8(cpu.edx)? as i8 as u32;
            logic_flags(cpu, cpu.esi);
            if cpu.esi as i32 >= 0 {
                cmp(cpu, cpu.esi, 0x40);
                if (cpu.esi as i32) < 0x40 {
                    cpu.eax = 1 << (cpu.esi & 31);
                    cpu.ecx = cpu.esi >> 5;
                    let mask = at(mem, cpu.ebp, cpu.ecx * 4)?;
                    and(cpu, mask, cpu.eax);
                    if mask & cpu.eax != 0 {
                        // imul edx,34h cannot overflow: CF and OF clear.
                        cpu.edx = cpu.esi * 0x34;
                        cpu.eflags &= !0x8d5;
                        cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
                        cpu.eax = cpu.edx.wrapping_add(cpu.ebp).wrapping_add(8);
                        push(cpu, mem, cpu.edi)?;
                        cpu.ecx = cpu.ebx;
                        return mem.call(cpu, 0x1d0c20, 0x1d1bc3);
                    }
                }
            }
        }
        if !next_node(cpu, mem)? {
            cpu.esi = pop(cpu, mem)?;
            return restore_body_state_done(cpu, mem);
        }
    }
}

fn next_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x10)?;
    cpu.ecx = at(mem, cpu.edi, 0x74)?;
    cpu.ebx = cpu.ebx.wrapping_add(1);
    cpu.eax = cpu.eax.wrapping_add(0x60);
    cmp(cpu, cpu.ebx, cpu.ecx);
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    Ok((cpu.ebx as i32) < cpu.ecx as i32)
}

fn restore_body_state_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x1d2460`: refresh the phantom's physics when
/// the changed flags call for it.
fn update_phantom_version(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x1d2460 {
        return mem.ret(cpu, 0);
    }
    cpu.eax = at(mem, cpu.ecx, 4)?;
    let flags = cpu.eax;
    if and(cpu, flags, 0x104000) == 0 {
        return mem.ret(cpu, 0);
    }
    logic8(cpu, (flags >> 8) & 0x20);
    if flags & 0x2000 == 0 {
        if and(cpu, flags, 0x80000) == 0 || and(cpu, flags, 0x100000) != 0 {
            return mem.ret(cpu, 0);
        }
        cpu.eax = at(mem, cpu.ecx, 8)?;
        push(cpu, mem, 0)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, 0x1c3770, 0x1d2488);
    }
    if and(cpu, flags, 0x100000) == 0 {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = at(mem, cpu.ecx, 8)?;
    push(cpu, mem, 0x2000)?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, 0x1c3770, 0x1d249e)
}

/// `0x1d4880`, two collidables on the stack: mark the component when it
/// penetrates something that moves it.
fn add_cd_body_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d4880 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = stack(cpu, mem, 0xc)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.ecx = at(mem, cpu.esi, 0xc)?;
        logic_flags(cpu, cpu.ecx);
        cpu.eax = cpu.esi;
        while cpu.ecx != 0 {
            cpu.eax = cpu.ecx;
            cpu.ecx = at(mem, cpu.eax, 0xc)?;
            logic_flags(cpu, cpu.ecx);
        }
        let kind = at(mem, cpu.eax, 0x18)?;
        cmp(cpu, kind, 1);
        if kind == 1 {
            cpu.ecx = at(mem, cpu.eax, 0x20)?;
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                cpu.ecx = mem.u32(cpu.esi)?;
                cpu.eax = mem.u32(cpu.ecx)?;
                let method = at(mem, cpu.eax, 0x14)?;
                return mem.call(cpu, method, 0x1d48ae);
            }
        }
    } else if penetration_counts(cpu, mem)? {
        set_byte(mem, cpu.edi.wrapping_add(4), 1)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn penetration_counts(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cmp(cpu, cpu.eax, 0x18);
    if cpu.eax == 0x18 {
        return Ok(true);
    }
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.eax = at(mem, cpu.ecx, 8)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(true);
    }
    cmp(cpu, cpu.eax, 1);
    cpu.ecx = 1;
    if cpu.eax as i32 >= 1 {
        cmp(cpu, cpu.eax, 0x10);
        cpu.ecx = 0x10;
        if cpu.eax as i32 <= 0x10 {
            cpu.ecx = cpu.eax;
        }
    }
    cmp(cpu, cpu.ecx, cpu.eax);
    if cpu.ecx == cpu.eax {
        return Ok(true);
    }
    // Out of range, the value is a pointer.
    let kind = mem.u8(cpu.eax.wrapping_add(0x1e))?;
    sub_flags(cpu, u32::from(kind), 0xff, 8);
    let keyed = u8::from(kind != 0xff);
    set_low(&mut cpu.eax, keyed);
    logic8(cpu, u32::from(keyed));
    Ok(keyed == 0)
}

/// `0x1d5460`, `eax` a definition and `ecx` a contact: the first impact
/// entry that includes it, or -1.
fn find_impact(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d5460 {
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = at(mem, cpu.eax, 0x20)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.ecx = 0;
        push(cpu, mem, cpu.edi)?;
        mem.set_u32(cpu.esp.wrapping_add(0x10), 0)?;
    } else {
        let found = cpu.eax as u8;
        logic8(cpu, u32::from(found));
        if found != 0 {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        cpu.eax = stack(cpu, mem, 0x10)?.wrapping_add(1);
        mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
        cpu.ecx = cpu.eax;
    }
    cmp(cpu, cpu.ebp, u32::MAX);
    if cpu.ebp == u32::MAX {
        cpu.eax = 0;
    } else {
        cpu.eax = mem.u32(0x51ec00)?;
        cpu.eax = at(mem, cpu.eax, 0x44)?;
        cpu.edx = (cpu.ebp & 0xffff) << 6;
        cpu.eax = half(mem, cpu.edx.wrapping_add(cpu.eax).wrapping_add(2))? as i16 as u32;
    }
    cmp(cpu, cpu.ecx, cpu.eax);
    if cpu.ecx as i32 >= cpu.eax as i32 {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.eax = u32::MAX;
        logic_flags(cpu, u32::MAX);
        cpu.ebx = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    cpu.eax = mem.u32(0x51ec00)?;
    cpu.edx = ((cpu.ebp & 0xffff) << 4).wrapping_add(cpu.ecx);
    cpu.ecx = at(mem, cpu.eax, 0x44)?;
    cpu.edi = at(mem, cpu.ecx, cpu.edx.wrapping_mul(4).wrapping_add(4))?;
    cpu.edx = stack(cpu, mem, 0x18)?;
    cpu.eax = cpu.edi & 0xffff;
    cpu.ebx = cpu.eax * 5;
    cpu.eax = mem.u32(0x51ebfc)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = at(mem, cpu.eax, 0x44)?;
    cpu.ebx = add(cpu, cpu.ebx << 5, cpu.edx);
    mem.call(cpu, 0x2274f0, 0x1d54cf)
}

/// `0x1d56a0`, `esi` a component: build a crate's bodies, and flag an object
/// left with at most one.
fn build_crate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d56a0 {
        cpu.eax = at(mem, cpu.esi, 8)?;
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = at(mem, cpu.ecx, 0x44)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, 1)?;
        push(cpu, mem, 0)?;
        cpu.eax = and(cpu, cpu.eax, 0xffff);
        push(cpu, mem, 0)?;
        cpu.eax *= 3;
        cpu.edi = at(mem, cpu.edx, cpu.eax * 4 + 8)?;
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, 0x1d5940, 0x1d56c5);
    }
    let count = cpu.eax as u8;
    set_byte(mem, cpu.esi.wrapping_add(0x1c), count)?;
    let flags = cpu.edi.wrapping_add(0x12c);
    cpu.eax = mem.u32(flags)?;
    cpu.eax = if count as i8 > 1 {
        and(cpu, cpu.eax, !1)
    } else {
        or(cpu, cpu.eax, 1)
    };
    mem.set_u32(flags, cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x1d69d0`, `eax` an object record, `ecx` a body, `edi` its shape type:
/// the collision group of a model's rigid body.
fn shape_group(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = at(mem, cpu.edx, 0x44)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0xc)?;
    cpu.ebp = at(mem, cpu.ebp, 0x48)?;
    cpu.ebp = at(mem, cpu.ebp, 0x3c)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = at(mem, cpu.eax, 8)?;
    cpu.esi = (cpu.esi.wrapping_mul(9) << 4).wrapping_add(cpu.ebp);
    cpu.eax = (cpu.ecx & 0xffff) * 3;
    cpu.eax = u32::from(mem.u8(cpu.edx.wrapping_add(cpu.eax * 4 + 3))?);
    cmp(cpu, cpu.edi, 7);
    if cpu.edi == 7 {
        cpu.eax = dec(cpu, cpu.eax);
        let group = if cpu.eax == 0 { 0xc } else { 1 };
        return shape_group_done(cpu, mem, group);
    }
    cpu.eax = u32::from(mem.u8(cpu.eax.wrapping_add(SHAPE_GROUP_INDEX))?);
    let target = at(mem, SHAPE_GROUP_TARGETS, cpu.eax * 4)?;
    let group = match target {
        0x1d6a32 => {
            cmp(cpu, cpu.ebx, 1);
            if cpu.ebx as i32 <= 1 {
                4
            } else {
                cmp(cpu, cpu.ebx, 5);
                u32::from(cpu.ebx as i32 >= 5) * 2 + 3
            }
        }
        0x1d6a54 => shifted_group(cpu, mem, 2)?,
        0x1d6a67 => {
            cpu.ecx = (cpu.ecx & 0xffff) * 3;
            cpu.edx = at(mem, cpu.edx, cpu.ecx * 4 + 8)?;
            let mode = mem.u8(cpu.edx.wrapping_add(0x10a))? >> 2;
            cpu.eax = (u32::from(mode & 1) << 1) | 9;
            logic_flags(cpu, cpu.eax);
            cpu.eax
        }
        0x1d6a8d => {
            cmp(cpu, cpu.edi, 6);
            if cpu.edi == 6 {
                8
            } else {
                shifted_group(cpu, mem, 3)?
            }
        }
        // The retail table's empty entry, and anything else it could hold.
        _ => return Ok(TransferAbi::jump(target)),
    };
    shape_group_done(cpu, mem, group)
}

/// `(body.flags & 8 | 0x30) >> count`.
fn shifted_group(cpu: &mut CpuAbi, mem: &Guest, count: u32) -> Result<u32, GuestFault> {
    let value = (u32::from(mem.u8(cpu.esi.wrapping_add(0x18))?) & 8) | 0x30;
    shift_flags(cpu, value >> count, value >> (count - 1));
    Ok(value >> count)
}

fn shape_group_done(cpu: &mut CpuAbi, mem: &mut Guest, group: u32) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = group;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x1d6ad0`, `ecx` a component, `edi` its model: find the body on the
/// lowest node, then update the component's root.
fn postprocess_model(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x1d6ad0 {
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = at(mem, cpu.ecx, 0x74)?;
    cpu.ebx = 0;
    logic_flags(cpu, cpu.ebp);
    set_byte(mem, cpu.ecx.wrapping_add(0x18), 0xff)?;
    set_byte(mem, cpu.ecx.wrapping_add(0x19), 0xff)?;
    mem.set_u32(cpu.esp.wrapping_add(8), 0x7fff_ffff)?;
    if cpu.ebp as i32 > 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = at(mem, cpu.ecx, 0x70)?.wrapping_add(0x48);
        loop {
            cpu.eax = at(mem, cpu.esi, 4)?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.eax = mem.u8(cpu.eax)? as i8 as u32;
                cpu.edx = at(mem, cpu.edi, 0x48)?;
                cpu.eax = cpu.eax.wrapping_mul(9) << 4;
                cpu.eax = cpu.eax.wrapping_add(at(mem, cpu.edx, 0x3c)?);
                let node = half(mem, cpu.eax)?;
                set_word(&mut cpu.edx, node);
                sub_flags(cpu, u32::from(node), 0xffff, 16);
                if node == 0xffff {
                    set_byte(mem, cpu.ecx.wrapping_add(0x18), cpu.ebx as u8)?;
                    let low = mem.u8(cpu.eax)?;
                    set_low(&mut cpu.eax, low);
                    set_byte(mem, cpu.ecx.wrapping_add(0x19), low)?;
                    break;
                }
                cpu.edx = node as i16 as u32;
                let lowest = stack(cpu, mem, 0xc)?;
                cmp(cpu, cpu.edx, lowest);
                if (cpu.edx as i32) < lowest as i32 {
                    set_byte(mem, cpu.ecx.wrapping_add(0x18), cpu.ebx as u8)?;
                    cpu.eax = half(mem, cpu.eax)? as i16 as u32;
                    mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
                    set_byte(mem, cpu.ecx.wrapping_add(0x19), cpu.eax as u8)?;
                }
            }
            cpu.eax = at(mem, cpu.ecx, 0x74)?;
            cpu.ebx = cpu.ebx.wrapping_add(1);
            cpu.esi = cpu.esi.wrapping_add(0x60);
            cmp(cpu, cpu.ebx, cpu.eax);
            if cpu.ebx as i32 >= cpu.eax as i32 {
                break;
            }
        }
        cpu.esi = pop(cpu, mem)?;
    }
    cmp(cpu, cpu.ebp, 1);
    let single = cpu.ebp == 1;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    let mut rootless = false;
    if single {
        let root = mem.u8(cpu.ecx.wrapping_add(0x19))?;
        sub_flags(cpu, u32::from(root), 0xff, 8);
        rootless = root == 0xff;
    }
    cpu.eax = at(mem, cpu.ecx, 4)?;
    push(cpu, mem, cpu.edi)?;
    let resume = if rootless {
        cpu.eax = or(cpu, cpu.eax, 0x200);
        0x1d6b5f
    } else {
        cpu.eax = and(cpu, cpu.eax, !0x200);
        0x1d6b73
    };
    push(cpu, mem, cpu.ecx)?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
    mem.call(cpu, 0x1d77d0, resume)
}

/// `0x1d6ca0`, `esi` a component: build a creature's from its physics model.
fn build_creature(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x1d6ca0 {
        return mem.ret(cpu, 0);
    }
    cpu.eax = at(mem, cpu.esi, 8)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = at(mem, cpu.ecx, 0x44)?;
    cpu.eax = at(mem, cpu.edx, (cpu.eax & 0xffff) * 12 + 8)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0x17c))?;
    cpu.ecx = cpu.eax.wrapping_add(0x17c);
    cpu.eax = mem.u32(cpu.eax)?;
    set_low(&mut cpu.edx, u8::from(kind == 3));
    cpu.eax = (cpu.eax & 0xffff) << 4;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, 0xf)?;
    push(cpu, mem, 0xf)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.edx = at(mem, cpu.eax, cpu.ecx.wrapping_add(8))?;
    cpu.edx = add(cpu, cpu.edx, 0xd4);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, 0x1d6d00, 0x1d6cf3)
}

/// `0x1d7300`, `edi` the body's record: wrap its shape in a sweep shape.
fn build_sweep_shape(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d7300 => {
            let enabled = mem.u8(HITS_ENABLED)?;
            set_low(&mut cpu.eax, enabled);
            logic8(cpu, u32::from(enabled));
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 8)?;
            if enabled == 0 {
                return build_sweep_shape_done(cpu, mem);
            }
            cpu.ecx = at(mem, cpu.edi, 0x3c)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            let kind = at(mem, cpu.eax, 0x18)?;
            mem.call(cpu, kind, 0x1d7316)
        }
        0x1d7316 => {
            cmp(cpu, cpu.eax, 7);
            if cpu.eax == 7 {
                return build_sweep_shape_done(cpu, mem);
            }
            cpu.ecx = at(mem, cpu.edi, 0x3c)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            let kind = at(mem, cpu.edx, 0x18)?;
            mem.call(cpu, kind, 0x1d7323)
        }
        0x1d7323 => {
            cmp(cpu, cpu.eax, 6);
            if cpu.eax == 6 {
                return build_sweep_shape_done(cpu, mem);
            }
            cpu.eax = stack(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = at(mem, cpu.edi, 0xc)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            mem.call(cpu, 0x1d7400, 0x1d733b)
        }
        0x1d733b => {
            let last = drop_reference(cpu, mem)?;
            cpu.ebp = cpu.eax;
            if !last {
                return sweep_shape_stored(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x279740, 0x1d734e)
        }
        0x1d734e => {
            cpu.esp = add(cpu, cpu.esp, 4);
            let kept = cpu.eax as u8;
            logic8(cpu, u32::from(kept));
            if kept != 0 {
                set_half(mem, cpu.esi.wrapping_add(6), 1)?;
                mem.set_u32(cpu.edi.wrapping_add(0xc), cpu.ebp)?;
                cpu.eax = at(mem, cpu.ebx, 4)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.eax = or(cpu, cpu.eax, 0x10);
                mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
                cpu.ebp = pop(cpu, mem)?;
                return build_sweep_shape_done(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.esi)?;
            push(cpu, mem, 1)?;
            cpu.ecx = cpu.esi;
            let destroy = mem.u32(cpu.edx)?;
            mem.call(cpu, destroy, 0x1d7377)
        }
        _ => sweep_shape_stored(cpu, mem),
    }
}

fn sweep_shape_stored(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.edi.wrapping_add(0xc), cpu.ebp)?;
    cpu.eax = at(mem, cpu.ebx, 4)?;
    cpu.eax = or(cpu, cpu.eax, 0x10);
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
    cpu.ebp = pop(cpu, mem)?;
    build_sweep_shape_done(cpu, mem)
}

fn build_sweep_shape_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.edi;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x1d86d0`, `edi` a component's body record: the body, its node bytes
/// and whether it is the default, with zero offsets and its shape set.
fn rigid_body_record(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d86d0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
            sub_flags(cpu, cpu.esp, 8, 32);
            cpu.esp = cpu.esp.wrapping_sub(8);
            cpu.eax = at(mem, cpu.ebp, 8)?;
            mem.set_u32(cpu.edi.wrapping_add(0x40), cpu.eax)?;
            cpu.eax = mem.u32(ZERO_VECTOR)?;
            set_byte(mem, cpu.edi.wrapping_add(0x44), 0)?;
            set_byte(mem, cpu.edi.wrapping_add(0x45), 0)?;
            mem.set_u32(cpu.edi.wrapping_add(0x4c), 0)?;
            mem.set_u32(cpu.edi.wrapping_add(0x50), 0x8000_0004)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.edi.wrapping_add(0x48);
            cpu.ecx = cpu.ebx.wrapping_add(0xc);
            mem.set_u32(cpu.ebx, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ecx)?;
            cpu.edx = cpu.edi.wrapping_add(0xc);
            mem.set_u32(cpu.edx, cpu.esi)?;
            cpu.esi = at(mem, cpu.ecx, 4)?;
            mem.set_u32(cpu.edx.wrapping_add(4), cpu.esi)?;
            cpu.ecx = at(mem, cpu.ecx, 8)?;
            cpu.esi = at(mem, cpu.ebp, 8)?;
            mem.set_u32(cpu.edx.wrapping_add(8), cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.edx = cpu.edi.wrapping_add(0x18);
            mem.set_u32(cpu.edx, cpu.ecx)?;
            cpu.ecx = at(mem, cpu.eax, 4)?;
            mem.set_u32(cpu.edx.wrapping_add(4), cpu.ecx)?;
            cpu.eax = at(mem, cpu.eax, 8)?;
            cpu.ecx = mem.u32(ZERO_TRANSLATION)?;
            mem.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
            cpu.edx = cpu.edi;
            cpu.eax = mem.u32(cpu.ecx)?;
            mem.set_u32(cpu.edx, cpu.eax)?;
            cpu.eax = at(mem, cpu.ecx, 4)?;
            mem.set_u32(cpu.edx.wrapping_add(4), cpu.eax)?;
            cpu.ecx = at(mem, cpu.ecx, 8)?;
            cpu.xmm[0] = [0; 16];
            push(cpu, mem, 0)?;
            mem.set_u32(cpu.edx.wrapping_add(8), cpu.ecx)?;
            mem.write(cpu.edi.wrapping_add(0x30), [0u8; 16])?;
            mem.call(cpu, 0x1cf3b0, 0x1d8755)
        }
        0x1d8755 => {
            cpu.eax = at(mem, cpu.ebx, 8)?;
            cpu.esi = at(mem, cpu.ebp, 0x10)?;
            cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
            cmp(cpu, cpu.eax, cpu.esi);
            if (cpu.eax as i32) < cpu.esi as i32 {
                cpu.eax = add(cpu, cpu.eax, cpu.eax);
                cmp(cpu, cpu.esi, cpu.eax);
                push(cpu, mem, 1)?;
                if cpu.esi as i32 >= cpu.eax as i32 {
                    cpu.eax = cpu.esi;
                }
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.ebx)?;
                return mem.call(cpu, 0x2d9160, 0x1d8774);
            }
            fill_nodes(cpu, mem)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            fill_nodes(cpu, mem)
        }
    }
}

fn fill_nodes(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let default = mem.u8(cpu.ebp.wrapping_add(0x14))?;
    set_low(&mut cpu.eax, default);
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.esi)?;
    let flags = mem.u8(cpu.edi.wrapping_add(0x45))?;
    let flags = if default == 0 {
        flags & 0xfe
    } else {
        flags | 1
    };
    logic8(cpu, u32::from(flags));
    set_low(&mut cpu.eax, flags);
    set_byte(mem, cpu.edi.wrapping_add(0x45), flags)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    logic_flags(cpu, cpu.esi);
    if cpu.esi as i32 > 0 {
        loop {
            cpu.ecx = at(mem, cpu.ebp, 0xc)?;
            let node = mem.u8(cpu.eax.wrapping_add(cpu.ecx))?;
            set_low(&mut cpu.ecx, node);
            cpu.edx = mem.u32(cpu.ebx)?;
            set_byte(mem, cpu.eax.wrapping_add(cpu.edx), node)?;
            cpu.eax = cpu.eax.wrapping_add(1);
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.edi;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// Drop a reference to the shape in `esi`: whether it was the last.
fn drop_reference(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let count = cpu.esi.wrapping_add(6);
    let references = half(mem, count)?.wrapping_sub(1);
    set_half(mem, count, references)?;
    sub_flags(cpu, u32::from(references), 0, 16);
    Ok(references == 0)
}

/// `0x1d8df0`, the new deactivator on the stack: swap the reference at
/// `+0x54`.
fn set_deactivator(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d8df0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 8)?;
            logic_flags(cpu, cpu.ebx);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if cpu.ebx != 0 {
                let count = cpu.ebx.wrapping_add(6);
                let references = half(mem, count)?.wrapping_add(1);
                set_half(mem, count, references)?;
            }
            cpu.esi = at(mem, cpu.edi, 0x54)?;
            logic_flags(cpu, cpu.esi);
            if cpu.esi != 0 && drop_reference(cpu, mem)? {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x279740, 0x1d8e19);
            }
        }
        0x1d8e19 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            let kept = cpu.eax as u8;
            logic8(cpu, u32::from(kept));
            if kept != 0 {
                set_half(mem, cpu.esi.wrapping_add(6), 1)?;
            } else {
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.esi;
                let destroy = mem.u32(cpu.eax)?;
                return mem.call(cpu, destroy, 0x1d8e37);
            }
        }
        _ => {}
    }
    mem.set_u32(cpu.edi.wrapping_add(0x54), cpu.ebx)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// After the inactivity query: whether the entity in `esi` is in a world
/// and must be activated, with `ecx` then holding it.
fn needs_activation(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let active = mem.u8(cpu.eax)?;
    sub_flags(cpu, u32::from(active), 0, 8);
    if active != 0 {
        return Ok(false);
    }
    cpu.eax = at(mem, cpu.esi, 0x44)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(false);
    }
    cpu.ecx = cpu.esi;
    Ok(true)
}

/// `0x1d8e40`, a rigid body in `ecx`: wake it and set its linear velocity.
fn set_linear_velocity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d8e40 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.esp.wrapping_add(7);
            push(cpu, mem, cpu.eax)?;
            cpu.esi = cpu.ecx;
            return mem.call(cpu, 0x30bc40, 0x1d8e4e);
        }
        0x1d8e4e => {
            if needs_activation(cpu, mem)? {
                return mem.call(cpu, 0x30bc60, 0x1d8e61);
            }
        }
        0x1d8e6e => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        _ => {}
    }
    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
    cpu.eax = stack(cpu, mem, 0xc)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    let method = at(mem, cpu.edx, 0x50)?;
    mem.call(cpu, method, 0x1d8e6e)
}

/// `0x1d8e80`, a rigid body in `esi`: wake it and set its transform, unless
/// it is fixed in place.
fn set_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d8e80 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.esp.wrapping_add(3);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            return mem.call(cpu, 0x30bc40, 0x1d8e8d);
        }
        0x1d8e8d => {
            if needs_activation(cpu, mem)? {
                return mem.call(cpu, 0x30bc60, 0x1d8ea0);
            }
        }
        0x1d8ebb => {
            cpu.ecx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        _ => {}
    }
    let fixed = mem.u8(cpu.esi.wrapping_add(0x40))?;
    set_low(&mut cpu.eax, fixed);
    logic8(cpu, u32::from(fixed));
    if fixed != 0 {
        cpu.eax = at(mem, cpu.esi, 8)?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.ecx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
    }
    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
    cpu.eax = stack(cpu, mem, 8)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    let method = at(mem, cpu.edx, 0x4c)?;
    mem.call(cpu, method, 0x1d8ebb)
}

/// `0x1d8ec0`, a rigid body in `esi`: wake it and apply a point impulse.
fn apply_point_impulse(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d8ec0 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.esp.wrapping_add(3);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            return mem.call(cpu, 0x30bc40, 0x1d8ecd);
        }
        0x1d8ecd => {
            if needs_activation(cpu, mem)? {
                return mem.call(cpu, 0x30bc60, 0x1d8ee0);
            }
        }
        0x1d8ef2 => {
            cpu.ecx = pop(cpu, mem)?;
            return mem.ret(cpu, 8);
        }
        _ => {}
    }
    cpu.eax = stack(cpu, mem, 0xc)?;
    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.eax)?;
    let method = at(mem, cpu.edx, 0x60)?;
    mem.call(cpu, method, 0x1d8ef2)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown Havok component site at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok component site or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok component bytes at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
