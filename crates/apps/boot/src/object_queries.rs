//! Small object table queries and setters, as native Rust: scenario object
//! and structure lightprobe lookup, the cluster walk, the name list, shield
//! and change colour setters. Guest memory is read and written in the retail
//! order, and every register and flag is left as the original leaves it.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use sim_objects::object_names;
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:object-query";
pub(crate) const NAME: &str = "Object table query";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e3b44;
/// The structure BSP, with its fake lightprobes at `+0x22c`.
const STRUCTURE: u32 = 0x4e0348;
const SCENARIO: u32 = 0x4e0350;
/// Per object type, where the scenario keeps its placements.
const OBJECT_TYPES: u32 = 0x468630;
const NAME_LIST: u32 = 0x4de2d0;
const COLLIDEABLE_CLUSTERS: u32 = 0x4de2d4;
const NONCOLLIDEABLE_CLUSTERS: u32 = 0x4de2e0;
/// A handle indexes 16 bits, so a longer parent chain is a cycle.
const MAX_PARENTS: u32 = 0x1_0000;

const COLOUR_CHANGED: u32 = 0x03dd10;
const COLOUR_CHANGED_RESUME: u32 = 0x0bad42;
const ITERATOR_NEXT: u32 = 0x0baeb0;
const FIRST_OBJECT_RESUME: u32 = 0x0bf7b3;
const NEXT_OBJECT_RESUME: u32 = 0x0bf812;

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
    pcs: &'static [u32],
    target: u32,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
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
    leaf(0x0b7a40, 252, 0x798056ce7cd7f97e, find_scenario_object),
    leaf(0x0b8a80, 151, 0x9449a40ca1eff38c, first_cluster),
    leaf(0x0b8b20, 71, 0xbbc2d3dfe89cfa17, next_cluster),
    Site {
        entry: 0x0bacc0,
        len: 143,
        hash: 0x64f75e4afdf7897c,
        run: set_change_colour,
        resume: Some(Resume {
            pcs: &[COLOUR_CHANGED_RESUME],
            target: COLOUR_CHANGED,
            run: colour_changed,
        }),
    },
    leaf(0x0bbf40, 61, 0x32bc5a44f4b3bf28, set_cinematic_lod),
    leaf(0x0bf050, 54, 0xa53cfc0197592042, name_list_add),
    Site {
        entry: 0x0bf760,
        len: 195,
        hash: 0xbbd63ec38147bd84,
        run: find_object_index,
        resume: Some(Resume {
            pcs: &[FIRST_OBJECT_RESUME, NEXT_OBJECT_RESUME],
            target: ITERATOR_NEXT,
            run: visit_object,
        }),
    },
    leaf(0x0bf830, 83, 0xf7e9eba0ef6040f4, set_shield_vitality),
    leaf(0x0bfd20, 242, 0xe10df6d66e261040, find_lightprobe),
    leaf(0x0bfe40, 31, 0x9b9b8698e0d85f5d, set_word_bit),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().filter_map(|s| Some(s.resume.as_ref()?.target))
}

/// `add esp, bytes`.
fn release(cpu: &mut CpuAbi, bytes: u32) {
    add_flags(cpu, cpu.esp, bytes);
    cpu.esp = cpu.esp.wrapping_add(bytes);
}

fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// The flags of an 8-bit `test` or `and` result: the sign is bit 7.
fn test8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

fn set_low(register: &mut u32, byte: u8) {
    *register = (*register & !0xff) | u32::from(byte);
}

fn set_low_word(register: &mut u32, value: u16) {
    *register = (*register & !0xffff) | u32::from(value);
}

/// The record of the object `handle`, through the header table at `table`.
fn record(mem: &Guest, table: u32, handle: u32) -> Result<u32, GuestFault> {
    let entries = mem.u32(table.wrapping_add(0x44))?;
    mem.u32(entries.wrapping_add((handle & 0xffff) * 12).wrapping_add(8))
}

/// `0x0b7a40`: the scenario placement matching the object id on the stack,
/// its index through the second argument when that isn't null.
fn find_scenario_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x18))?;
    let source = mem.u8(cpu.esi.wrapping_add(7))?;
    set_low(&mut cpu.ecx, source);
    mem.write(cpu.esp.wrapping_add(0xb), [source])?;
    cpu.ecx = source as i8 as u32;
    cpu.ebx = 0;
    cmp(cpu, cpu.ecx, 1);
    if cpu.ecx != 1 {
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            return scenario_object_absent(cpu, mem);
        }
    }
    let kind = mem.u8(cpu.esi.wrapping_add(6))?;
    set_low(&mut cpu.eax, kind);
    cpu.ecx = kind as i8 as u32;
    cpu.edx = mem.u32(OBJECT_TYPES.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
    let block = word(mem, cpu.edx.wrapping_add(0xa))?;
    sub_flags(cpu, u32::from(block), 0xffff, 16);
    mem.write(cpu.esp.wrapping_add(0xa), [kind])?;
    if block == 0xffff {
        return scenario_object_absent(cpu, mem);
    }
    cpu.ecx = cpu.edx;
    cpu.edx = mem.u32(SCENARIO)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.ecx.wrapping_add(0xe))? as i16 as u32;
    cpu.ecx = word(mem, cpu.ecx.wrapping_add(0xa))? as i16 as u32;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edx);
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = 0;
    logic_flags(cpu, cpu.edx);
    mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.edx)?;
    if cpu.edx as i32 > 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(4))?;
        cpu.ebx = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ecx)?;
        cpu.esi = cpu.ecx.wrapping_add(0x2f);
        loop {
            if placement_matches(cpu, mem)? {
                return scenario_object_found(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.esp.wrapping_add(0x14))?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x18))?;
            cpu.edi = cpu.edi.wrapping_add(1);
            cpu.edx = cpu.edx.wrapping_add(cpu.ebp);
            cpu.esi = cpu.esi.wrapping_add(cpu.ebp);
            cmp(cpu, cpu.edi, cpu.eax);
            mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.edx)?;
            if cpu.edi as i32 >= cpu.eax as i32 {
                break;
            }
            let kind = mem.u8(cpu.esp.wrapping_add(0x12))?;
            set_low(&mut cpu.eax, kind);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    // The failed scan clears EAX at 0xb7b05. EBX holds the searched ID.
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xc);
    mem.ret(cpu, 8)
}

/// Whether the placement at `esi - 0x2f` has the id, kind and source.
fn placement_matches(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.esi.wrapping_sub(7))?;
    let source = mem.u8(cpu.esi)?;
    set_low(&mut cpu.edx, source);
    let same_id = cpu.ecx == cpu.ebx;
    set_low(&mut cpu.ecx, u8::from(same_id));
    let same_kind = mem.u8(cpu.esi.wrapping_sub(1))? == cpu.eax as u8;
    set_low(&mut cpu.eax, u8::from(same_kind));
    let same = same_id & same_kind;
    let same_source = source == mem.u8(cpu.esp.wrapping_add(0x13))?;
    set_low(&mut cpu.eax, u8::from(same_source));
    let mut same = same & same_source;
    set_low(&mut cpu.ecx, u8::from(same));
    test8(cpu, u8::from(same));
    if !same {
        return Ok(false);
    }
    test8(cpu, source);
    if source == 0 {
        // Editor placements also match on the BSP.
        let bsp = word(mem, cpu.esi.wrapping_sub(3))?;
        set_low_word(&mut cpu.edx, bsp);
        cpu.eax = mem.u32(cpu.esp.wrapping_add(0x20))?;
        let wanted = word(mem, cpu.eax.wrapping_add(4))?;
        same = bsp == wanted;
        set_low(&mut cpu.edx, u8::from(same));
        set_low(&mut cpu.ecx, u8::from(same));
    }
    test8(cpu, u8::from(same));
    Ok(same)
}

fn scenario_object_found(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x24))?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        mem.set_u32(cpu.eax, cpu.edi)?;
    }
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x14))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xc);
    mem.ret(cpu, 8)
}

fn scenario_object_absent(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xc);
    mem.ret(cpu, 8)
}

/// `0x0b8a80`, `eax` an object and `ebx` an iterator: start at the clusters
/// of its topmost parent. The first cluster in `ax`, or -1.
fn first_cluster(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = u32::MAX;
    cmp(cpu, cpu.eax, u32::MAX);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    let mut parents = 0;
    while cpu.eax != u32::MAX {
        if parents == MAX_PARENTS {
            return Err(GuestFault {
                addr: cpu.eax,
                len: 4,
                access: Access::Read,
                reason: FaultReason::InvalidOperation,
            });
        }
        parents += 1;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x44))?;
        cpu.ecx = cpu.eax;
        cpu.eax = (cpu.eax & 0xffff) * 3;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x14))?;
        cmp(cpu, cpu.eax, u32::MAX);
    }
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x44))?;
    cpu.ecx = (cpu.ecx & 0xffff) * 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))? >> 9;
    let collideable = cpu.ecx & 1 == 0;
    test8(cpu, cpu.ecx as u8 & 1);
    cpu.ecx = if collideable {
        COLLIDEABLE_CLUSTERS
    } else {
        NONCOLLIDEABLE_CLUSTERS
    };
    mem.set_u32(cpu.ebx, cpu.ecx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x60))?;
    cmp(cpu, cpu.eax, u32::MAX);
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    if cpu.eax == u32::MAX {
        return no_cluster(cpu, mem);
    }
    step_cluster(cpu, mem)
}

/// `0x0b8b20`, `ebx` the iterator: the next cluster in `ax`, or -1.
fn next_cluster(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ebx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.esi)?;
    step_cluster(cpu, mem)
}

/// `or eax, -1; pop esi; ret`.
fn no_cluster(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The tail both walks share, with `esi` pushed: read the reference `eax`
/// of the array `ecx`, move the iterator on and return its cluster.
fn step_cluster(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x24))?;
    cpu.eax = (cpu.eax & 0xffff).wrapping_mul(cpu.esi);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.edi).wrapping_add(8))?;
    add_flags(cpu, cpu.eax, cpu.edi);
    cpu.eax = cpu.eax.wrapping_add(cpu.edi);
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx != u32::MAX {
        cpu.ecx = (cpu.edx & 0xffff).wrapping_mul(cpu.esi);
        add_flags(cpu, cpu.ecx, cpu.edi);
        cpu.ecx = cpu.ecx.wrapping_add(cpu.edi);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.edx)?;
    let cluster = word(mem, cpu.eax.wrapping_add(4))?;
    set_low_word(&mut cpu.eax, cluster);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x0bacc0`, `esi` a colour index, `edi` the colour and the object on the
/// stack: write both copies of a change colour. `al` says whether the
/// object has that colour.
fn set_change_colour(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.eax &= 0xffff;
    cpu.eax = record(mem, cpu.ecx, cpu.eax)?;
    cpu.ecx = word(mem, cpu.eax.wrapping_add(0x126))? as i16 as u32;
    let size = word(mem, cpu.eax.wrapping_add(0x124))? as i16 as u32;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.eax);
    // The block holds two 12-byte colours per slot.
    let slots = ((u64::from(size) * 0xaaaa_aaab) >> 32) as u32 >> 3;
    cpu.edx = 0;
    push(cpu, mem, cpu.ebx)?;
    set_low(&mut cpu.ebx, 0);
    cpu.eax = slots >> 1;
    logic_flags(cpu, cpu.esi);
    let mut inside = (cpu.esi as i32) >= 0;
    if inside {
        cmp(cpu, cpu.esi, cpu.eax);
        inside = (cpu.esi as i32) < cpu.eax as i32;
    }
    if !inside {
        set_low(&mut cpu.eax, 0);
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.edx = cpu.ecx.wrapping_add(cpu.esi.wrapping_mul(12));
    cpu.ebx = cpu.edi;
    cpu.ebp = mem.u32(cpu.ebx)?;
    mem.set_u32(cpu.edx, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.ebx.wrapping_add(4))?;
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.ebp)?;
    cpu.ebx = mem.u32(cpu.ebx.wrapping_add(8))?;
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.ebx)?;
    cpu.edx = mem.u32(cpu.edi)?;
    add_flags(cpu, cpu.eax, cpu.esi);
    cpu.eax = cpu.eax.wrapping_add(cpu.esi).wrapping_mul(3);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0xc))?;
    cpu.edx = mem.u32(cpu.edi.wrapping_add(8))?;
    push(cpu, mem, 1)?;
    push(cpu, mem, cpu.eax)?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    mem.call(cpu, COLOUR_CHANGED, COLOUR_CHANGED_RESUME)
}

fn colour_changed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    set_low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x0bbf40`, `eax` an object or -1: set or clear bit 19 of its flags.
fn set_cinematic_lod(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        let set = mem.u8(cpu.esp.wrapping_add(4))?;
        set_low(&mut cpu.ecx, set);
        cpu.eax = (cpu.eax & 0xffff) * 3;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
        cpu.eax = cpu.eax.wrapping_add(4);
        test8(cpu, set);
        cpu.ecx = mem.u32(cpu.eax)?;
        cpu.ecx = if set != 0 {
            cpu.ecx | 0x8_0000
        } else {
            cpu.ecx & !0x8_0000
        };
        logic_flags(cpu, cpu.ecx);
        mem.set_u32(cpu.eax, cpu.ecx)?;
    }
    mem.ret(cpu, 4)
}

/// `0x0bf050`, `edx` an object and `cx` a name: claim the name if free.
/// The original writes a name past the table over what comes after it; here
/// the object stays unnamed.
fn name_list_add(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if object_names::index(cpu.ecx as i16).is_none() {
        logging::log_once!(
            error,
            target: "objects",
            "object name {} has no place: this game holds {}",
            cpu.ecx as i16,
            object_names::limit()
        );
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0x44))?;
    cpu.eax = (cpu.edx & 0xffff) * 3;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(NAME_LIST)?;
    cpu.eax = cpu.ecx as i16 as u32;
    cpu.eax = cpu.edi.wrapping_add(cpu.eax.wrapping_mul(4));
    let owner = mem.u32(cpu.eax)?;
    cmp(cpu, owner, u32::MAX);
    if owner == u32::MAX {
        mem.set_u32(cpu.eax, cpu.edx)?;
        mem.write(cpu.esi.wrapping_add(0xac), (cpu.ecx as u16).to_le_bytes())?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x0bf760`, `edi` an object id: the handle of the last object the
/// iterator finds with it, or -1.
fn find_object_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0x18);
    push(cpu, mem, cpu.ebx)?;
    let source = mem.u8(cpu.edi.wrapping_add(7))?;
    set_low(&mut cpu.ebx, source);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = u32::MAX;
    sub_flags(cpu, u32::from(source), 0xff, 8);
    if source == 0xff {
        return object_index_done(cpu, mem);
    }
    let kind = mem.u8(cpu.edi.wrapping_add(6))?;
    set_low(&mut cpu.ecx, kind);
    cpu.eax = 1u32.wrapping_shl(u32::from(kind));
    mem.write(cpu.esp.wrapping_add(0xb), [kind])?;
    mem.set_u32(cpu.esp.wrapping_add(0x1c), 0x8686_8686)?;
    logic_flags(cpu, cpu.eax);
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    cpu.eax = cpu.esp.wrapping_add(0x10);
    push(cpu, mem, cpu.eax)?;
    mem.write(cpu.esp.wrapping_add(0x18), [0])?;
    mem.write(cpu.esp.wrapping_add(0x1a), [0; 2])?;
    mem.set_u32(cpu.esp.wrapping_add(0x1c), u32::MAX)?;
    mem.call(cpu, ITERATOR_NEXT, FIRST_OBJECT_RESUME)
}

/// After each iterator step, with `esp` as before the argument was pushed.
fn visit_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    if pc == FIRST_OBJECT_RESUME {
        mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
        if cpu.eax == 0 {
            return object_index_done(cpu, mem);
        }
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.edi)?;
    } else {
        mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
        if cpu.eax == 0 {
            cpu.esi = pop(cpu, mem)?;
            return object_index_done(cpu, mem);
        }
    }
    let object = cpu.eax;
    let kind = mem.u8(object.wrapping_add(0xaa))?;
    set_low(&mut cpu.edx, kind);
    let wanted = mem.u8(cpu.esp.wrapping_add(0xf))?;
    let same_kind = wanted == kind;
    set_low(&mut cpu.ecx, u8::from(same_kind));
    let source = mem.u8(object.wrapping_add(0xab))?;
    let same_source = cpu.ebx as u8 == source;
    set_low(&mut cpu.edx, u8::from(same_source));
    let same_id = cpu.esi == mem.u32(object.wrapping_add(0xa4))?;
    set_low(&mut cpu.edx, u8::from(same_id));
    let mut same = same_kind & same_source & same_id;
    set_low(&mut cpu.ecx, u8::from(same));
    test8(cpu, u8::from(same));
    if same {
        test8(cpu, cpu.ebx as u8);
        if cpu.ebx as u8 == 0 {
            let bsp = word(mem, cpu.edi.wrapping_add(4))?;
            set_low_word(&mut cpu.edx, bsp);
            same = bsp == word(mem, object.wrapping_add(0xa8))?;
            set_low(&mut cpu.eax, u8::from(same));
            set_low(&mut cpu.ecx, u8::from(same));
        }
        test8(cpu, u8::from(same));
        if same {
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x1c))?;
        }
    }
    cpu.ecx = cpu.esp.wrapping_add(0x14);
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, ITERATOR_NEXT, NEXT_OBJECT_RESUME)
}

/// `mov eax, ebp` and the epilogue of `0x0bf760`.
fn object_index_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x18);
    mem.ret(cpu, 0)
}

/// `0x0bf830`, thiscall-like: `eax` an object, `xmm0` its shield and the
/// stun ticks on the stack, held to 0..=0x7ffe.
fn set_shield_vitality(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = (cpu.eax & 0xffff) * 12;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    let shield: [u8; 4] = [cpu.xmm[0][0], cpu.xmm[0][1], cpu.xmm[0][2], cpu.xmm[0][3]];
    mem.write(cpu.ecx.wrapping_add(0xf0), shield)?;
    cpu.ecx = word(mem, cpu.esp.wrapping_add(4))? as i16 as u32;
    logic_flags(cpu, cpu.ecx);
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
    if (cpu.ecx as i32) < 0 {
        cpu.ecx = 0;
        logic_flags(cpu, 0);
    } else {
        cmp(cpu, cpu.ecx, 0x7ffe);
        if cpu.ecx as i32 > 0x7ffe {
            cpu.ecx = 0x7ffe;
        }
    }
    mem.write(cpu.eax.wrapping_add(0x104), (cpu.ecx as u16).to_le_bytes())?;
    mem.ret(cpu, 4)
}

/// `0x0bfd20`, `eax` an object: store the index of the structure's fake
/// lightprobe for its placement, or -1.
fn find_lightprobe(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(STRUCTURE)?;
    cpu.eax = (cpu.eax & 0xffff) * 3;
    cpu.esp = cpu.esp.wrapping_sub(8);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
    let flags = mem.u8(cpu.eax.wrapping_add(3))?;
    test8(cpu, flags & 1);
    let result = cpu.edi.wrapping_add(0xd0);
    if flags & 1 == 0 {
        mem.write(result, [0xff; 2])?;
    } else {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x22c))?;
        logic_flags(cpu, cpu.eax);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        let index = cpu.esp.wrapping_add(0x10);
        mem.set_u32(index, 0)?;
        mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.eax)?;
        let mut found = false;
        if cpu.eax as i32 > 0 {
            let kind = mem.u8(cpu.edi.wrapping_add(0xab))?;
            set_low(&mut cpu.edx, kind);
            cpu.ebp = mem.u32(cpu.edi.wrapping_add(0xa4))?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x230))?;
            loop {
                if lightprobe_matches(cpu, mem)? {
                    found = true;
                    break;
                }
                cpu.eax = mem.u32(index)?;
                cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
                cpu.eax = cpu.eax.wrapping_add(1);
                cpu.esi = cpu.esi.wrapping_add(0x5c);
                cmp(cpu, cpu.eax, cpu.ecx);
                mem.set_u32(index, cpu.eax)?;
                if cpu.eax as i32 >= cpu.ecx as i32 {
                    break;
                }
            }
        }
        if found {
            let low = word(mem, index)?;
            set_low_word(&mut cpu.edx, low);
        }
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        let value = if found { cpu.edx as u16 } else { u16::MAX };
        mem.write(result, value.to_le_bytes())?;
    }
    cpu.edi = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 0)
}

/// The record at `esi` against the object's id (`ebp`), its kind and its
/// source (`dl`). Editor records also match on the BSP.
fn lightprobe_matches(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let kind = mem.u8(cpu.esi.wrapping_add(6))?;
    set_low(&mut cpu.ebx, kind);
    let object_kind = mem.u8(cpu.edi.wrapping_add(0xaa))?;
    let source = mem.u8(cpu.esi.wrapping_add(7))?;
    set_low(&mut cpu.ecx, source);
    let same_kind = kind == object_kind;
    set_low(&mut cpu.eax, u8::from(same_kind));
    let same_source = source == cpu.edx as u8;
    set_low(&mut cpu.ebx, u8::from(same_source));
    let same_id = mem.u32(cpu.esi)? == cpu.ebp;
    set_low(&mut cpu.ebx, u8::from(same_id));
    let mut same = same_kind & same_source & same_id;
    set_low(&mut cpu.eax, u8::from(same));
    test8(cpu, u8::from(same));
    if !same {
        return Ok(false);
    }
    test8(cpu, source);
    if source == 0 {
        let bsp = word(mem, cpu.esi.wrapping_add(4))?;
        set_low_word(&mut cpu.ecx, bsp);
        same = bsp == word(mem, cpu.edi.wrapping_add(0xa8))?;
        set_low(&mut cpu.ecx, u8::from(same));
        set_low(&mut cpu.eax, u8::from(same));
    }
    test8(cpu, u8::from(same));
    Ok(same)
}

/// `0x0bfe40`, `eax` a word of flags and `cl` a bit: set or clear it.
fn set_word_bit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let set = mem.u8(cpu.esp.wrapping_add(4))?;
    test8(cpu, set);
    cpu.edx = 1u32.wrapping_shl(cpu.ecx);
    if set == 0 {
        cpu.edx = !cpu.edx;
    }
    let old = word(mem, cpu.eax)?;
    let new = if set != 0 {
        old | cpu.edx as u16
    } else {
        old & cpu.edx as u16
    };
    mem.write(cpu.eax, new.to_le_bytes())?;
    logic_flags(cpu, new as i16 as u32);
    mem.ret(cpu, 4)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown object query at {entry:#x}"))?;
        let site = &SITES[index];
        let resumes = site.resume.as_ref().map_or(&[][..], |r| r.pcs);
        ensure!(
            dispatch.override_name(entry).is_none()
                && !resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate object query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected object query at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some(resume) = &site.resume {
            let run = resume.run;
            dispatch.implement_resumes(entry, resume.pcs, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
