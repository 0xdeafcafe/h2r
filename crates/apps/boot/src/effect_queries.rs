//! Effect system queries and lifecycle, as native Rust: particle definition
//! accessors, the particle location and effect caches, breakable surface
//! masks, the game state allocators and the liquid, contrail, rumble and
//! effect table resets. Guest memory is read and written in the retail order,
//! callees stay guest calls with their retail return addresses, and every
//! register and flag is left as the original leaves it.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:effect-query";
pub(crate) const NAME: &str = "Effect system query";

const EFFECTS: u32 = 0x4ea93c;
const EFFECT_LOCATIONS: u32 = 0x4ea938;
const CONTRAILS: u32 = 0x4ea944;
const CONTRAIL_POINTS: u32 = 0x4ea940;
const PARTICLE_SYSTEMS: u32 = 0x510c74;
const PARTICLES: u32 = 0x51ec84;
const PARTICLE_LOCATIONS: u32 = 0x51ec88;
const PARTICLE_EMITTERS: u32 = 0x51ec8c;
const LIQUIDS: u32 = 0x4e031c;
const OBJECTS: u32 = 0x4e0300;
const TAGS: u32 = 0x4e3b44;
const PLAYERS: u32 = 0x4e8c24;
const PLAYER_GLOBALS: u32 = 0x4e8c20;
const PLAYER_EFFECTS: u32 = 0x510c5c;
const GAME_GLOBALS: u32 = 0x4e6948;
const SCENARIO: u32 = 0x4e0340;
const STRUCTURE: u32 = 0x4e0348;
const RUMBLE: u32 = 0x502120;
const SOUND_EFFECTS: u32 = 0x51ebf4;
const BREAKABLE: u32 = 0x4ed280;
const BREAKABLE_BSP: u32 = 0x4686c4;
const DAMAGED_GROUPS: u32 = 0x4eca60;
const DAMAGED_COUNT: u32 = 0x4ea95c;
const GAME_STATE_BASE: u32 = 0x4e6080;
const GAME_STATE_USED: u32 = 0x4e6084;
const GAME_STATE_CRC: u32 = 0x4e608c;
const RANDOM_SEED: u32 = 0x4e7408;
/// The float one, in `.rdata`.
const ONE: u32 = 0x45dbc0;

const DATA_DELETE_ALL: u32 = 0x16b7a0;
const DATUM_DELETE: u32 = 0x16ba40;
const CRC: u32 = 0x163ba0;
const OBJECT_GET: u32 = 0x0badc0;
const OBJECT_HIDDEN: u32 = 0x0b9ce0;
const EFFECT_DESTROY: u32 = 0x1774f0;
const GROUP_DISPOSE: u32 = 0x0b5920;
const PARTICLE_SUBMIT: u32 = 0x2243c0;
const NEAREST_ANCESTOR: u32 = 0x0c4280;

type Step = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and [`emit::fnv64`], so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    resume: Option<Resume>,
}

struct Resume {
    pcs: &'static [u32],
    targets: &'static [u32],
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

const fn calls(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    resume: Resume,
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: Some(resume),
    }
}

const fn resume(
    pcs: &'static [u32],
    targets: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Resume {
    Resume { pcs, targets, run }
}

fn arg(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

fn half(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    mem.read::<2>(addr).map(u16::from_le_bytes)
}

fn low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

/// The flags a test of a byte or word leaves: SF from its top bit.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `dec`, which preserves the carry.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let carry = cpu.eflags & 1;
    sub_flags(cpu, value, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    value.wrapping_sub(1)
}

fn fill(mem: &mut Guest, addr: u32, words: u32, value: u32) -> Result<(), GuestFault> {
    for i in 0..words {
        mem.set_u32(addr.wrapping_add(i * 4), value)?;
    }
    Ok(())
}

/// The signed step of a string instruction: down with DF set.
fn string_step(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

/// `rep stosd`. A fault leaves EDI and ECX at the dword it stopped on.
fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 4);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

// ---- particle definition accessors ----

/// `[[ecx+8]+OFFSET]`.
fn definition<const OFFSET: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(OFFSET))?;
    mem.ret(cpu, 0)
}

/// Bit `BIT` of the definition's flags.
fn definition_flag<const BIT: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    cpu.eax = (mem.u32(cpu.eax)? >> BIT) & 1;
    logic_flags(cpu, cpu.eax);
    mem.ret(cpu, 0)
}

/// Element `[esp+4]` of the 56-byte block at `[[ecx+8]+OFFSET]`.
fn element<const OFFSET: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 4)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    cpu.eax = cpu.eax.wrapping_mul(0x38);
    let base = mem.u32(cpu.ecx.wrapping_add(OFFSET))?;
    cpu.eax = add(cpu, cpu.eax, base);
    mem.ret(cpu, 4)
}

/// `eax + OFFSET`.
fn member<const OFFSET: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = add(cpu, cpu.eax, OFFSET);
    mem.ret(cpu, 0)
}

/// Bit `BIT` of the field of `SIZE` bytes at `eax+OFFSET`.
fn field_bit<const OFFSET: u32, const SIZE: u32, const BIT: u32>(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Step {
    let at = cpu.eax.wrapping_add(OFFSET);
    let value = if SIZE == 1 {
        u32::from(mem.u8(at)?)
    } else {
        u32::from(half(mem, at)?)
    };
    cpu.eax = (value >> BIT) & 1;
    logic_flags(cpu, cpu.eax);
    mem.ret(cpu, 0)
}

/// `0x2242b0`: the particle model's render, forwarded with its definition.
fn submit_particle(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 0x10)?;
    cpu.edx = arg(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = arg(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.call(cpu, PARTICLE_SUBMIT, 0x2242d0)
}

fn submitted(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.ret(cpu, 0x10)
}

// ---- game state allocators ----

/// Take `SIZE` bytes of the game state and add the size to its checksum.
fn allocate<const SIZE: u32, const RESUME: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(GAME_STATE_USED)?;
    cpu.ecx = mem.u32(GAME_STATE_BASE)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax.wrapping_add(cpu.ecx);
    cpu.eax = add(cpu, cpu.eax, SIZE);
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(GAME_STATE_USED, cpu.eax)?;
    push(cpu, mem, GAME_STATE_CRC)?;
    cpu.edi = 4;
    cpu.eax = cpu.esp.wrapping_add(0xc);
    mem.set_u32(cpu.eax, SIZE)?;
    mem.call(cpu, CRC, RESUME)
}

/// Keep the block in `GLOBAL`.
fn allocated<const GLOBAL: u32>(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(GLOBAL, cpu.esi)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn breakable_allocated(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(BREAKABLE, cpu.esi)?;
    mem.set_u32(DAMAGED_COUNT, 0)?;
    fill(mem, DAMAGED_GROUPS, 8, cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// ---- liquid ----

fn liquid_initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(LIQUIDS)?;
    mem.set_u8(cpu.esi.wrapping_add(0x29), 1)?;
    mem.call(cpu, DATA_DELETE_ALL, 0x0c3a90)
}

fn liquid_initialized(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn liquid_dispose(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(LIQUIDS)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        mem.set_u32(LIQUIDS, 0)?;
    }
    mem.ret(cpu, 0)
}

fn liquid_delete(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(LIQUIDS)?;
    logic_flags(cpu, cpu.edx);
    if cpu.edx != 0 {
        let active = mem.u8(cpu.edx.wrapping_add(0x29))?;
        low(&mut cpu.eax, active);
        logic8(cpu, active);
        if active != 0 {
            cpu.eax = arg(cpu, mem, 4)?;
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            if cpu.eax != u32::MAX {
                return mem.call(cpu, DATUM_DELETE, 0x0c3cdf);
            }
        }
    }
    mem.ret(cpu, 4)
}

fn liquid_deleted(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.ret(cpu, 4)
}

/// `0xc4280`: the first weapon up the object's children and siblings.
fn find_ancestor(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = arg(cpu, mem, 4)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = arg(cpu, mem, 0xc)?;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    sub_flags(cpu, cpu.ecx, cpu.edi, 32);
    if cpu.ecx == cpu.edi {
        cpu.eax = cpu.ecx;
        cpu.edi = pop(cpu, mem)?;
        return mem.ret(cpu, 8);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx &= 0xffff;
    logic_flags(cpu, cpu.ecx);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(
        cpu.edx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x10))?;
    sub_flags(cpu, cpu.ecx, u32::MAX, 32);
    if cpu.ecx != u32::MAX {
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.ecx)?;
        return mem.call(cpu, NEAREST_ANCESTOR, 0x0c42bc);
    }
    ancestor_sibling(cpu, mem)
}

fn ancestor_sibling(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0xc))?;
    sub_flags(cpu, cpu.esi, u32::MAX, 32);
    if cpu.esi != u32::MAX {
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, NEAREST_ANCESTOR, 0x0c42d0);
    }
    ancestor_done(cpu, mem)
}

fn ancestor_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn ancestor_resumed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0c42bc {
        sub_flags(cpu, cpu.eax, u32::MAX, 32);
        if cpu.eax == u32::MAX {
            return ancestor_sibling(cpu, mem);
        }
    }
    ancestor_done(cpu, mem)
}

// ---- effect system and particle tables ----

/// The six tables [`effects_initialize_for_new_map`] empties, in order, with
/// the return address of each call.
const TABLES: [(u32, u32); 6] = [
    (EFFECTS, 0x175c22),
    (EFFECT_LOCATIONS, 0x175c30),
    (PARTICLE_SYSTEMS, 0x175c3e),
    (PARTICLES, 0x175c4c),
    (PARTICLE_LOCATIONS, 0x175c5a),
    (PARTICLE_EMITTERS, 0x175c68),
];

fn empty_table(index: usize, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (table, pc) = TABLES[index];
    cpu.esi = mem.u32(table)?;
    mem.set_u8(cpu.esi.wrapping_add(0x29), cpu.ebx as u8)?;
    mem.call(cpu, DATA_DELETE_ALL, pc)
}

fn effects_initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(EFFECTS)?;
    low(&mut cpu.ebx, 1);
    mem.set_u8(cpu.esi.wrapping_add(0x29), 1)?;
    mem.call(cpu, DATA_DELETE_ALL, TABLES[0].1)
}

fn effects_table_emptied(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match TABLES.iter().position(|&(_, at)| at == pc) {
        Some(index) if index + 1 < TABLES.len() => empty_table(index + 1, cpu, mem),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn effects_dispose(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(EFFECTS)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    sub_flags(cpu, cpu.ecx, 0, 32);
    for table in [
        PARTICLE_EMITTERS,
        PARTICLE_LOCATIONS,
        PARTICLES,
        PARTICLE_SYSTEMS,
    ] {
        mem.set_u32(table, 0)?;
    }
    if cpu.ecx != 0 {
        mem.set_u32(EFFECTS, 0)?;
    }
    let locations = mem.u32(EFFECT_LOCATIONS)?;
    sub_flags(cpu, locations, 0, 32);
    if locations != 0 {
        mem.set_u32(EFFECT_LOCATIONS, 0)?;
    }
    mem.ret(cpu, 0)
}

fn effects_dispose_from_old_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(PARTICLE_EMITTERS)?;
    cpu.edx = mem.u32(PARTICLE_LOCATIONS)?;
    low(&mut cpu.eax, 0);
    logic8(cpu, 0);
    mem.set_u8(cpu.ecx.wrapping_add(0x29), 0)?;
    cpu.ecx = mem.u32(PARTICLES)?;
    mem.set_u8(cpu.edx.wrapping_add(0x29), 0)?;
    cpu.edx = mem.u32(PARTICLE_SYSTEMS)?;
    mem.set_u8(cpu.ecx.wrapping_add(0x29), 0)?;
    cpu.ecx = mem.u32(EFFECTS)?;
    mem.set_u8(cpu.edx.wrapping_add(0x29), 0)?;
    cpu.edx = mem.u32(EFFECT_LOCATIONS)?;
    mem.set_u8(cpu.ecx.wrapping_add(0x29), 0)?;
    mem.set_u8(cpu.edx.wrapping_add(0x29), 0)?;
    mem.ret(cpu, 0)
}

/// Fill the effect creation data at EDX with its defaults.
fn creation_data_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let one = mem.u32(ONE)?;
    cpu.xmm[0] = [0; 16];
    cpu.xmm[0][..4].copy_from_slice(&one.to_le_bytes());
    push(cpu, mem, cpu.edi)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.ecx = 0x18;
    cpu.edi = cpu.edx;
    rep_stosd(cpu, mem)?;
    cpu.eax = u32::MAX;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    let base = cpu.edx;
    let at = |offset: u32| base.wrapping_add(offset);
    let none = u32::MAX.to_le_bytes();
    mem.set_u32(at(4), u32::MAX)?;
    mem.write(at(0x18), [none[0], none[1]])?;
    mem.set_u32(at(8), u32::MAX)?;
    mem.set_u32(at(0x10), u32::MAX)?;
    mem.set_u32(at(0xc), u32::MAX)?;
    mem.write(at(0x14), [none[0], none[1]])?;
    cpu.eax = 0xff80_8080;
    mem.set_u32(at(0x34), 0)?;
    mem.set_u32(at(0x38), 0)?;
    mem.set_u32(at(0x40), one)?;
    mem.set_u32(at(0x44), one)?;
    mem.write(at(0x3c), [0; 2])?;
    mem.set_u32(at(0x30), 0)?;
    mem.set_u32(at(0x54), cpu.eax)?;
    mem.set_u32(at(0x58), cpu.eax)?;
    mem.set_u32(at(0x5c), 0)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x175f50`: whether the effect's object is a corpse past its age.
fn object_is_corpse(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, 1)?;
    low(&mut cpu.ebx, 0);
    logic8(cpu, 0);
    mem.call(cpu, OBJECT_GET, 0x175f5a)
}

fn object_is_corpse_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    let mut answer = cpu.ebx as u8;
    if cpu.eax != 0 {
        let flags = mem.u8(cpu.eax.wrapping_add(0x10a))? >> 2;
        low(&mut cpu.ecx, flags);
        logic8(cpu, flags & 1);
        if flags & 1 != 0 {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x2e0))?;
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            let mut old = false;
            if cpu.eax != u32::MAX {
                cpu.ecx = mem.u32(0x510c54)?;
                cpu.edx = half(mem, cpu.ecx.wrapping_add(2))? as i16 as u32;
                cpu.edx = add(cpu, cpu.edx, cpu.eax);
                let now = mem.u32(cpu.ecx.wrapping_add(8))?;
                sub_flags(cpu, cpu.edx, now, 32);
                old = (cpu.edx as i32) < now as i32;
            }
            if old {
                answer = 1;
            } else {
                answer = 0;
                logic8(cpu, 0);
            }
        }
    }
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x177590`: forget the effect ESI in its object's attachments.
fn effect_detach(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.esi, u32::MAX, 32);
    if cpu.esi == u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(EFFECTS)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x38))?;
    cpu.ecx = cpu.esi & 0xffff;
    logic_flags(cpu, cpu.ecx);
    sub_flags(cpu, cpu.ecx, cpu.eax, 32);
    if cpu.ecx as i32 >= cpu.eax as i32 {
        return mem.ret(cpu, 0);
    }
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x24))?.wrapping_mul(cpu.ecx);
    let entries = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = add(cpu, cpu.eax, entries);
    let salt = half(mem, cpu.eax)?;
    cpu.ecx = cpu.ecx & !0xffff | u32::from(salt);
    logic_flags(cpu, salt as i16 as u32);
    if salt == 0 {
        return mem.ret(cpu, 0);
    }
    cpu.edx = cpu.esi;
    cpu.ecx = salt as i16 as u32;
    cpu.edx = ((cpu.edx as i32) >> 16) as u32;
    sub_flags(cpu, cpu.ecx, cpu.edx, 32);
    if cpu.ecx != cpu.edx {
        return mem.ret(cpu, 0);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x48))?;
    push(cpu, mem, u32::MAX)?;
    mem.call(cpu, OBJECT_GET, 0x1775d1)
}

fn effect_detach_object(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return mem.ret(cpu, 0);
    }
    cpu.edx = half(mem, cpu.eax.wrapping_add(0x11c))? as i16 as u32;
    cpu.ecx = half(mem, cpu.eax.wrapping_add(0x11e))? as i16 as u32;
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    cpu.edx >>= 3;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    logic_flags(cpu, cpu.edx);
    if cpu.edx as i32 <= 0 {
        return mem.ret(cpu, 0);
    }
    loop {
        let slot = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
        let effect = mem.u32(slot.wrapping_add(4))?;
        sub_flags(cpu, effect, cpu.esi, 32);
        if effect == cpu.esi {
            let kind = mem.u8(slot)?;
            sub_flags(cpu, u32::from(kind), 2, 8);
            if kind == 2 {
                mem.set_u32(slot.wrapping_add(4), u32::MAX)?;
                return mem.ret(cpu, 0);
            }
        }
        cpu.eax = cpu.eax.wrapping_add(1);
        sub_flags(cpu, cpu.eax, cpu.edx, 32);
        if cpu.eax as i32 >= cpu.edx as i32 {
            return mem.ret(cpu, 0);
        }
    }
}

/// `0x177c20`: the address of the random seed the effect EAX's tag asks for.
fn random_seed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.edx)? >> 2;
    let local = cpu.eax as u8 & 1;
    logic8(cpu, local);
    cpu.eax = mem.u32(RANDOM_SEED)?;
    if local == 0 {
        cpu.eax = add(cpu, cpu.eax, 4);
    }
    mem.ret(cpu, 0)
}

fn cache_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = add(cpu, cpu.eax, 0x110);
    cpu.ecx = 0x10;
    cpu.edx = u32::MAX;
    logic_flags(cpu, cpu.edx);
    loop {
        mem.set_u32(cpu.eax, 0)?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
        cpu.eax = add(cpu, cpu.eax, 8);
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            return mem.ret(cpu, 0);
        }
    }
}

/// The effect's 16 particle system slots: `(system, location)`.
fn cache_slots(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = mem.u32(EFFECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    Ok((cpu.eax & 0xffff).wrapping_mul(0x190))
}

fn cache_free_space(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let offset = cache_slots(cpu, mem)?;
    cpu.eax = add(cpu, offset, cpu.edx);
    push(cpu, mem, cpu.ebx)?;
    low(&mut cpu.ebx, 0);
    logic8(cpu, 0);
    cpu.edx = 0;
    logic_flags(cpu, 0);
    cpu.ecx = cpu.eax.wrapping_add(0x110);
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    let found = loop {
        let location = mem.u32(cpu.ecx.wrapping_add(4))?;
        sub_flags(cpu, location, cpu.eax, 32);
        if location == cpu.eax {
            let system = mem.u32(cpu.ecx)?;
            sub_flags(cpu, system, 0, 32);
            if system == 0 {
                break true;
            }
        }
        cpu.edx = cpu.edx.wrapping_add(1);
        cpu.ecx = cpu.ecx.wrapping_add(8);
        sub_flags(cpu, cpu.edx, 0x10, 32);
        if cpu.edx >= 0x10 {
            break false;
        }
    };
    let answer = if found { 1 } else { cpu.ebx as u8 };
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn cache_add(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let offset = cache_slots(cpu, mem)?;
    cpu.eax = add(cpu, offset, cpu.edx);
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    cpu.eax = add(cpu, cpu.eax, 0x110);
    cpu.edx = u32::MAX;
    logic_flags(cpu, cpu.edx);
    loop {
        let location = mem.u32(cpu.eax.wrapping_add(4))?;
        sub_flags(cpu, location, cpu.edx, 32);
        if location == cpu.edx {
            let system = mem.u32(cpu.eax)?;
            sub_flags(cpu, system, 0, 32);
            if system == 0 {
                cpu.edx = arg(cpu, mem, 8)?;
                cpu.ecx = arg(cpu, mem, 4)?;
                mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
                mem.set_u32(cpu.eax, cpu.ecx)?;
                return mem.ret(cpu, 8);
            }
        }
        cpu.ecx = cpu.ecx.wrapping_add(1);
        cpu.eax = cpu.eax.wrapping_add(8);
        sub_flags(cpu, cpu.ecx, 0x10, 32);
        if cpu.ecx >= 0x10 {
            return mem.ret(cpu, 8);
        }
    }
}

fn cache_remove(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(EFFECTS)?;
    cpu.eax = (cpu.eax & 0xffff).wrapping_mul(0x190);
    let entries = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = add(cpu, cpu.eax, entries);
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    cpu.eax = add(cpu, cpu.eax, 0x110);
    loop {
        let location = mem.u32(cpu.eax.wrapping_add(4))?;
        sub_flags(cpu, location, cpu.edx, 32);
        if location == cpu.edx {
            mem.set_u32(cpu.eax.wrapping_add(4), u32::MAX)?;
            mem.set_u32(cpu.eax, 0)?;
            return mem.ret(cpu, 0);
        }
        cpu.ecx = cpu.ecx.wrapping_add(1);
        cpu.eax = cpu.eax.wrapping_add(8);
        sub_flags(cpu, cpu.ecx, 0x10, 32);
        if cpu.ecx >= 0x10 {
            return mem.ret(cpu, 0);
        }
    }
}

/// `0x1794a0`: whether object EAX may take effects. The callee's answer is
/// inverted.
fn object_should_create_effects(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = (cpu.eax & 0xffff).wrapping_mul(3);
    let flags = mem.u8(cpu
        .edx
        .wrapping_add(cpu.eax.wrapping_mul(4))
        .wrapping_add(2))?;
    low(&mut cpu.ecx, flags);
    push(cpu, mem, cpu.ebx)?;
    low(&mut cpu.ebx, 0);
    logic8(cpu, 0);
    logic8(cpu, flags & 1);
    if flags & 1 != 0 {
        cpu.ecx = arg(cpu, mem, 8)?;
        return mem.call(cpu, OBJECT_HIDDEN, 0x1794c6);
    }
    let answer = cpu.ebx as u8;
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn object_hidden_answered(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let hidden = cpu.eax as u8;
    logic8(cpu, hidden);
    let answer = if hidden == 0 { 1 } else { cpu.ebx as u8 };
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x179810`: destroy a finished effect; EAX is 1 when there is none.
fn update_destruction(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(EFFECTS)?;
    cpu.ecx = (cpu.eax & 0xffff).wrapping_mul(0x190);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    let flags = mem.u8(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(2))? >> 6;
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    low(&mut cpu.edx, flags);
    logic8(cpu, flags & 1);
    cpu.esi = pop(cpu, mem)?;
    if flags & 1 != 0 {
        let part = mem.u32(cpu.ecx.wrapping_add(0xfc))?;
        sub_flags(cpu, part, u32::MAX, 32);
        if part == u32::MAX {
            return mem.call(cpu, EFFECT_DESTROY, 0x179845);
        }
    }
    destruction_answer(cpu, mem)
}

fn destroyed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    destruction_answer(cpu, mem)
}

fn destruction_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = 0;
    logic_flags(cpu, 0);
    logic_flags(cpu, cpu.ecx);
    cpu.eax = u32::from(cpu.ecx == 0);
    mem.ret(cpu, 0)
}

/// `0x17afd0`: whether effect EAX hangs off a unit of user `[esp+4]`.
fn effect_attached_to_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(EFFECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = (cpu.eax & 0xffff).wrapping_mul(0x190);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x48))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, 3)?;
    low(&mut cpu.ebx, 0);
    logic8(cpu, 0);
    mem.call(cpu, OBJECT_GET, 0x17aff2)
}

fn attached_object_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x13c))?;
        sub_flags(cpu, cpu.eax, u32::MAX, 32);
        if cpu.eax != u32::MAX {
            cpu.ecx = mem.u32(PLAYERS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.ecx = arg(cpu, mem, 8)?;
            cpu.eax = (cpu.eax & 0xffff).wrapping_mul(0x21c);
            cpu.eax = half(mem, cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x28))? as i16 as u32;
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            let same = u8::from(cpu.eax == cpu.ecx);
            low(&mut cpu.eax, same);
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
    }
    let answer = cpu.ebx as u8;
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x17b270`: whether the particle system ECX is drawn in this view, by the
/// effect flags at EDX and the split screen count.
fn particle_system_allowed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let flags = mem.u8(cpu.edx.wrapping_add(2))?;
    low(&mut cpu.edx, flags);
    let environment = half(mem, cpu.ecx.wrapping_add(0x10))?;
    cpu.eax = cpu.eax & !0xffff | u32::from(environment);
    let flags = flags >> 5;
    low(&mut cpu.edx, flags);
    logic8(cpu, flags & 1);
    let excluded = if flags & 1 != 0 { 1 } else { 2 };
    sub_flags(cpu, u32::from(environment), excluded, 16);
    cpu.edx = mem.u32(PLAYER_GLOBALS)?;
    let allowed = u8::from(u32::from(environment) != excluded);
    low(&mut cpu.eax, allowed);
    logic8(cpu, allowed);
    let players = half(mem, cpu.edx.wrapping_add(8))?;
    sub_flags(cpu, u32::from(players), 1, 16);
    if players != 1 {
        return mem.ret(cpu, 0);
    }
    logic8(cpu, allowed);
    let mut answer = false;
    if allowed != 0 {
        let view = half(mem, cpu.ecx.wrapping_add(0x12))?;
        cpu.eax = cpu.eax & !0xffff | u32::from(view);
        sub_flags(cpu, u32::from(view), 2, 16);
        let mut blocked = false;
        if view == 2 {
            logic_flags(cpu, cpu.esi);
            blocked = cpu.esi != 0;
        }
        if !blocked {
            sub_flags(cpu, u32::from(view), 1, 16);
            if view == 1 {
                sub_flags(cpu, cpu.esi, 1, 32);
                blocked = cpu.esi != 1;
            }
        }
        answer = !blocked;
    }
    low(&mut cpu.eax, u8::from(answer));
    if !answer {
        logic8(cpu, 0);
    }
    mem.ret(cpu, 0)
}

/// `0x17b750`: the 32 words at ECX set to EAX.
fn set_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    fill(mem, cpu.ecx, 32, cpu.eax)?;
    mem.ret(cpu, 0)
}

// ---- contrails ----

fn contrails_dispose(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(CONTRAIL_POINTS)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    sub_flags(cpu, cpu.ecx, 0, 32);
    if cpu.ecx != 0 {
        mem.set_u32(CONTRAIL_POINTS, 0)?;
    }
    let contrails = mem.u32(CONTRAILS)?;
    sub_flags(cpu, contrails, 0, 32);
    if contrails != 0 {
        mem.set_u32(CONTRAILS, 0)?;
    }
    mem.ret(cpu, 0)
}

fn contrails_initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(CONTRAILS)?;
    mem.set_u8(cpu.esi.wrapping_add(0x29), 1)?;
    mem.call(cpu, DATA_DELETE_ALL, 0x17b880)
}

fn contrail_table_emptied(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x17b880 {
        cpu.esi = mem.u32(CONTRAIL_POINTS)?;
        mem.set_u8(cpu.esi.wrapping_add(0x29), 1)?;
        return mem.call(cpu, DATA_DELETE_ALL, 0x17b88f);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn contrails_dispose_from_old_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(CONTRAIL_POINTS)?;
    cpu.edx = mem.u32(CONTRAILS)?;
    low(&mut cpu.eax, 0);
    logic8(cpu, 0);
    mem.set_u8(cpu.ecx.wrapping_add(0x29), 0)?;
    mem.set_u8(cpu.edx.wrapping_add(0x29), 0)?;
    mem.ret(cpu, 0)
}

// ---- breakable surfaces ----

/// `0x183ec0`: every surface of every structure intact.
fn breakable_initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(BREAKABLE)?;
    cpu.ecx = 0x1080;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    rep_stosd(cpu, mem)?;
    mem.set_u8(cpu.edi, 0xff)?;
    cpu.edi = cpu.edi.wrapping_add(string_step(cpu, 1));
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn breakable_detach(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    mem.set_u32(DAMAGED_COUNT, 0)?;
    fill(mem, DAMAGED_GROUPS, 8, cpu.eax)?;
    mem.ret(cpu, 0)
}

/// `0x183f50`: whether surface ESI of instance ECX has material group
/// `[esp+4]`.
fn breakable_surface_valid(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    low(&mut cpu.eax, 0);
    logic8(cpu, 0);
    sub_flags(cpu, cpu.ecx, u32::MAX, 32);
    push(cpu, mem, cpu.edi)?;
    if cpu.ecx == u32::MAX {
        cpu.ecx = mem.u32(SCENARIO)?;
    } else {
        logic_flags(cpu, cpu.ecx);
        cpu.edx = mem.u32(STRUCTURE)?;
        if (cpu.ecx as i32) < 0 {
            return surface_done(cpu, mem);
        }
        let count = mem.u32(cpu.edx.wrapping_add(0x140))?;
        sub_flags(cpu, cpu.ecx, count, 32);
        if cpu.ecx as i32 >= count as i32 {
            return surface_done(cpu, mem);
        }
        cpu.edi = mem.u32(cpu.edx.wrapping_add(0x144))?;
        cpu.ecx = cpu.ecx.wrapping_mul(0x58);
        let bsp = half(mem, cpu.edi.wrapping_add(cpu.ecx).wrapping_add(0x34))?;
        cpu.ecx = bsp as i16 as u32;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x13c))?;
        cpu.ecx = cpu.ecx.wrapping_mul(0xc8);
        cpu.ecx = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x70);
    }
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        return surface_done(cpu, mem);
    }
    logic_flags(cpu, cpu.esi);
    if (cpu.esi as i32) < 0 {
        return surface_done(cpu, mem);
    }
    let surfaces = mem.u32(cpu.ecx.wrapping_add(0x28))?;
    sub_flags(cpu, cpu.esi, surfaces, 32);
    if cpu.esi as i32 >= surfaces as i32 {
        return surface_done(cpu, mem);
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
    let at = cpu.ecx.wrapping_add(cpu.esi.wrapping_mul(8));
    let flags = mem.u8(at.wrapping_add(4))?;
    low(&mut cpu.edx, flags);
    logic8(cpu, flags & 8);
    cpu.ecx = at;
    if flags & 8 == 0 {
        return surface_done(cpu, mem);
    }
    cpu.edx = u32::from(mem.u8(cpu.ecx.wrapping_add(5))?);
    let group = arg(cpu, mem, 8)?;
    sub_flags(cpu, cpu.edx, group, 32);
    if cpu.edx == group {
        low(&mut cpu.eax, 1);
    }
    surface_done(cpu, mem)
}

fn surface_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x184000`: whether surface EAX of structure instance ECX is whole.
fn breakable_surface_extant(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.eax, u32::MAX, 32);
    if cpu.eax != u32::MAX {
        sub_flags(cpu, cpu.ecx, u32::MAX, 32);
        push(cpu, mem, cpu.esi)?;
        if cpu.ecx == u32::MAX {
            cpu.ecx = half(mem, BREAKABLE_BSP)? as i16 as u32;
            cpu.edx = mem.u32(BREAKABLE)?;
            cpu.ecx <<= 5;
            cpu.edx = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(1);
        } else {
            cpu.edx = half(mem, BREAKABLE_BSP)? as i16 as u32;
            cpu.esi = mem.u32(BREAKABLE)?;
            cpu.edx <<= 10;
            cpu.edx = add(cpu, cpu.edx, cpu.esi);
            cpu.edx = cpu.edx.wrapping_add(cpu.ecx).wrapping_add(0x201);
        }
        cpu.ecx = cpu.eax & 0x1f;
        cpu.esi = 1u32 << cpu.ecx;
        cpu.eax = ((cpu.eax as i32) >> 5) as u32;
        let word = mem.u32(cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4)))?;
        let broken = word & cpu.esi;
        logic_flags(cpu, broken);
        cpu.esi = pop(cpu, mem)?;
        if broken == 0 {
            cpu.eax = 0;
            logic_flags(cpu, 0);
            return mem.ret(cpu, 0);
        }
    }
    cpu.eax = 1;
    mem.ret(cpu, 0)
}

/// `0x185a30`: drop the networking groups of the damaged surfaces.
fn destroy_damaged_groups(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = 0;
    logic_flags(cpu, 0);
    damaged_group(cpu, mem)
}

fn damaged_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = mem.u32(DAMAGED_GROUPS + cpu.esi * 4)?;
        sub_flags(cpu, cpu.eax, u32::MAX, 32);
        if cpu.eax != u32::MAX {
            cpu.ecx = mem.u32(GAME_GLOBALS)?;
            let engine = mem.u8(cpu.ecx.wrapping_add(0xc))?;
            sub_flags(cpu, u32::from(engine), 4, 8);
            if engine != 4 {
                return mem.call(cpu, GROUP_DISPOSE, 0x185a50);
            }
        }
        if damaged_group_cleared(cpu, mem)? {
            break;
        }
    }
    damaged_groups_done(cpu, mem)
}

/// Empty slot ESI and step on; true past the last.
fn damaged_group_cleared(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    mem.set_u32(DAMAGED_GROUPS + cpu.esi * 4, u32::MAX)?;
    cpu.esi += 1;
    sub_flags(cpu, cpu.esi, 8, 32);
    Ok(cpu.esi >= 8)
}

fn damaged_group_dropped(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if damaged_group_cleared(cpu, mem)? {
        damaged_groups_done(cpu, mem)
    } else {
        damaged_group(cpu, mem)
    }
}

fn damaged_groups_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(DAMAGED_COUNT, 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x185a70`: no local breakable surfaces.
fn initialize_local_surfaces(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = 0x4eca80;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    loop {
        mem.set_u32(cpu.ecx + 4, cpu.eax)?;
        mem.set_u32(cpu.ecx, cpu.eax)?;
        cpu.ecx += 8;
        sub_flags(cpu, cpu.ecx, BREAKABLE, 32);
        if cpu.ecx >= BREAKABLE {
            break;
        }
    }
    push(cpu, mem, cpu.edi)?;
    for (at, words) in [(0x4ea960, 0x40), (0x4eaa60, 0x800)] {
        cpu.ecx = words;
        cpu.edi = at;
        rep_stosd(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// ---- rumble and player effects ----

/// `0x222a10`: clear the rumble state and set its curves to one.
fn rumble_initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(RUMBLE)?;
    let one = mem.u32(ONE)?;
    cpu.xmm[0] = [0; 16];
    cpu.xmm[0][..4].copy_from_slice(&one.to_le_bytes());
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edi = cpu.edx;
    cpu.ecx = 0x8b;
    rep_stosd(cpu, mem)?;
    cpu.esi = cpu.edx.wrapping_add(8);
    cpu.edi = 4;
    cpu.edx = u32::MAX;
    logic_flags(cpu, cpu.edx);
    loop {
        cpu.eax = cpu.esi;
        cpu.ecx = 8;
        while cpu.ecx != 0 {
            mem.set_u32(cpu.eax.wrapping_sub(8), cpu.edx)?;
            mem.set_u32(cpu.eax.wrapping_sub(4), cpu.edx)?;
            mem.set_u32(cpu.eax, one)?;
            cpu.eax = add(cpu, cpu.eax, 0xc);
            cpu.ecx = dec(cpu, cpu.ecx);
        }
        cpu.esi = add(cpu, cpu.esi, 0x88);
        cpu.edi = dec(cpu, cpu.edi);
        if cpu.edi == 0 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn sound_effects_initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SOUND_EFFECTS)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    fill(mem, cpu.ecx, 10, 0)?;
    mem.ret(cpu, 0)
}

/// `0x153b80`: stop the screen flash of local player EAX.
fn screen_flash_stop(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.eax, u32::MAX, 32);
    if cpu.eax == u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = mem.u32(PLAYER_EFFECTS)?;
    cpu.eax = cpu.eax.wrapping_mul(5);
    cpu.edx = 0;
    logic_flags(cpu, 0);
    cpu.eax = (cpu.eax << 5).wrapping_add(cpu.ecx).wrapping_add(0x30);
    cpu.ecx = cpu.eax.wrapping_add(0x18);
    fill(mem, cpu.ecx, 8, 0)?;
    let flags = mem.u8(cpu.eax.wrapping_add(0x88))? & !1;
    low(&mut cpu.ecx, flags);
    logic8(cpu, flags);
    mem.write(cpu.eax.wrapping_add(0x7e), [0; 2])?;
    mem.set_u8(cpu.eax.wrapping_add(0x88), flags)?;
    mem.ret(cpu, 0)
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    calls(0x0c3a80, 18, 0x19f1_48d2_6b03_930a, liquid_initialize_for_new_map, resume(&[0x0c3a90], &[DATA_DELETE_ALL], liquid_initialized)),
    leaf(0x0c3ab0, 20, 0xa01f_dd14_95b0_8ad0, liquid_dispose),
    calls(0x0c3cc0, 34, 0x62f7_5103_ad0c_7af5, liquid_delete, resume(&[0x0c3cdf], &[DATUM_DELETE], liquid_deleted)),
    calls(0x0c4280, 85, 0xa268_65b5_e411_09e9, find_ancestor, resume(&[0x0c42bc, 0x0c42d0], &[NEAREST_ANCESTOR], ancestor_resumed)),
    calls(0x153870, 64, 0xa07d_42f6_7508_c731, allocate::<0x2b0, 0x1538a6>, resume(&[0x1538a6], &[CRC], allocated::<PLAYER_EFFECTS>)),
    leaf(0x153b80, 69, 0x77f7_4dca_f2ca_e3f2, screen_flash_stop),
    leaf(0x173b80, 11, 0xc06a_98f3_a851_32b8, field_bit::<0x16, 1, 2>),
    leaf(0x173b90, 11, 0x050e_d80d_2e07_7f63, field_bit::<0xc, 2, 10>),
    leaf(0x175bd0, 51, 0x7605_58fb_02fb_900c, effects_dispose),
    calls(0x175c10, 91, 0x9f30_4198_8e00_2ce2, effects_initialize_for_new_map, resume(&[0x175c22, 0x175c30, 0x175c3e, 0x175c4c, 0x175c5a, 0x175c68], &[DATA_DELETE_ALL], effects_table_emptied)),
    leaf(0x175c70, 57, 0x9228_54de_8ada_dad5, effects_dispose_from_old_map),
    leaf(0x175ee0, 84, 0x0b2a_bc00_e63c_a26c, creation_data_initialize),
    calls(0x175f50, 68, 0x2066_f19a_4c9d_935c, object_is_corpse, resume(&[0x175f5a], &[OBJECT_GET], object_is_corpse_found)),
    calls(0x177590, 123, 0x458f_8747_80ee_086a, effect_detach, resume(&[0x1775d1], &[OBJECT_GET], effect_detach_object)),
    leaf(0x177c20, 36, 0x8891_c1f3_d31c_79f5, random_seed),
    leaf(0x178ad0, 32, 0xd846_b28b_0cc6_31ef, cache_initialize),
    leaf(0x178af0, 63, 0xdeaf_1c48_d5ca_049e, cache_free_space),
    leaf(0x178b30, 70, 0xecda_2c72_fa0b_7cdf, cache_add),
    leaf(0x178b80, 61, 0xa1e2_8613_f387_e9b0, cache_remove),
    calls(0x1794a0, 50, 0xa14f_6373_befc_67d8, object_should_create_effects, resume(&[0x1794c6], &[OBJECT_HIDDEN], object_hidden_answered)),
    calls(0x179810, 63, 0x033f_f3af_dbee_e6fb, update_destruction, resume(&[0x179845], &[EFFECT_DESTROY], destroyed)),
    calls(0x17afd0, 93, 0xc733_96a2_89b3_1029, effect_attached_to_user, resume(&[0x17aff2], &[OBJECT_GET], attached_object_found)),
    leaf(0x17b270, 81, 0xa268_48b1_e6fe_ad11, particle_system_allowed),
    leaf(0x17b750, 96, 0x79e9_5ac2_a628_8058, set_all),
    leaf(0x17b850, 31, 0x404f_55e4_0c49_4de0, contrails_dispose),
    calls(0x17b870, 33, 0x645d_b5a2_3dad_61e5, contrails_initialize_for_new_map, resume(&[0x17b880, 0x17b88f], &[DATA_DELETE_ALL], contrail_table_emptied)),
    leaf(0x17b8a0, 21, 0xafbb_4c7c_cbaf_9001, contrails_dispose_from_old_map),
    calls(0x183e40, 117, 0xd665_b199_0361_5617, allocate::<0x4204, 0x183e76>, resume(&[0x183e76], &[CRC], breakable_allocated)),
    leaf(0x183ec0, 20, 0xefb0_5ca2_b6ae_8b33, breakable_initialize_for_new_map),
    leaf(0x183f10, 54, 0xe930_9390_c3e1_0b23, breakable_detach),
    leaf(0x183f50, 108, 0x4b5c_be51_3788_962e, breakable_surface_valid),
    leaf(0x184000, 88, 0x14b7_f404_9a4d_b0c3, breakable_surface_extant),
    calls(0x185a30, 61, 0x3d70_9679_5e01_22f6, destroy_damaged_groups, resume(&[0x185a50], &[GROUP_DISPOSE], damaged_group_dropped)),
    leaf(0x185a70, 51, 0x9365_e26f_1319_8660, initialize_local_surfaces),
    calls(0x2229d0, 64, 0xa458_221a_b2a3_884e, allocate::<0x22c, 0x222a06>, resume(&[0x222a06], &[CRC], allocated::<RUMBLE>)),
    leaf(0x222a10, 76, 0xd0e1_3956_5a2d_2046, rumble_initialize_for_new_map),
    leaf(0x224250, 10, 0x5536_61d2_25e7_78f5, definition::<0x84>),
    leaf(0x224260, 19, 0xd410_46f4_dbba_9ddf, element::<0x88>),
    leaf(0x224280, 7, 0xbef0_8c2d_752e_c545, definition::<0x7c>),
    leaf(0x224290, 10, 0x227b_5528_30aa_a8e9, definition::<0x80>),
    leaf(0x2242a0, 10, 0x578d_2280_5bb4_02b9, definition::<0x90>),
    calls(0x2242b0, 35, 0xce1c_ce2b_86a3_cb8b, submit_particle, resume(&[0x2242d0], &[PARTICLE_SUBMIT], submitted)),
    leaf(0x2242e0, 12, 0xee5f_e739_5336_2c4a, definition_flag::<14>),
    leaf(0x2242f0, 12, 0xce69_c37e_2428_d17f, definition_flag::<9>),
    leaf(0x224300, 12, 0x8a2a_22eb_b5b3_697e, definition_flag::<10>),
    leaf(0x224310, 12, 0xbe63_5dac_ddf4_9c4d, definition_flag::<11>),
    leaf(0x224320, 12, 0x7f75_acc4_39bf_2fb4, definition_flag::<12>),
    leaf(0x224330, 12, 0x64d5_88b2_d4f8_b781, definition_flag::<7>),
    leaf(0x224340, 12, 0x2093_e020_667f_dbe8, definition_flag::<8>),
    leaf(0x224cf0, 7, 0xbefe_a42d_753b_2b69, definition::<0x60>),
    leaf(0x224d00, 7, 0xbf0c_bc2d_7547_918d, definition::<0x64>),
    leaf(0x224d10, 7, 0xbf1a_542d_7553_1e31, definition::<0x68>),
    leaf(0x224d20, 7, 0xbf28_6c2d_755f_8455, definition::<0x6c>),
    leaf(0x224d30, 7, 0xbee4_742d_7525_c521, definition::<0x78>),
    leaf(0x224d40, 16, 0x2ce9_e728_6e83_b0d9, element::<0x7c>),
    leaf(0x224d50, 7, 0xbec8_442d_750c_f8d9, definition::<0x70>),
    leaf(0x224d60, 7, 0xbed6_5c2d_7519_5efd, definition::<0x74>),
    calls(0x225a40, 62, 0xf900_5704_6fd1_3a98, allocate::<0x28, 0x225a74>, resume(&[0x225a74], &[CRC], allocated::<SOUND_EFFECTS>)),
    leaf(0x225a80, 38, 0xfb3f_8652_257f_f2b7, sound_effects_initialize_for_new_map),
    leaf(0x2470e0, 6, 0x4387_38df_e048_fecd, member::<0x9c>),
    leaf(0x2470f0, 6, 0xb001_943e_6c28_3c31, member::<0xa8>),
    leaf(0x247120, 11, 0xfb0e_80a7_997c_495b, field_bit::<0x16, 1, 7>),
    leaf(0x247130, 11, 0xbb79_3fd0_f54b_4262, field_bit::<0xc, 2, 9>),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep. [`NEAREST_ANCESTOR`] is one of the
/// entries: it calls itself.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .filter_map(|s| s.resume.as_ref())
        .flat_map(|r| r.targets.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown effect query at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site
                    .resume
                    .iter()
                    .flat_map(|r| r.pcs)
                    .any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate effect query or resume at {entry:#x}"
        );
        ensure!(
            emit::fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected effect query at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (site.run)(cpu, &mut ctx.memory())
        });
        if let Some(resume) = &site.resume {
            dispatch.implement_resumes(entry, resume.pcs, move |cpu, ctx, pc| {
                (resume.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
