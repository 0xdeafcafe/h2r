//! Parts of the Havok world and its 3-axis sweep broadphase, as native Rust:
//! listener and entity arrays, deferred adds and removes, island walks,
//! collision pairs and the sweep's endpoint sorting. Guest memory is read and
//! written in the retail order, every register and flag is left as the
//! original leaves it, and every callee is still called.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:havok-world";
pub(crate) const NAME: &str = "Havok world method";

/// The Havok memory manager; `+0x10` allocates, `+0x14` frees.
const MEMORY: u32 = 0x480118;
/// The direction flag in `eflags`.
const DF: u32 = 0x400;
const ARRAY_RESERVE: u32 = 0x2d9160;
const ARRAY_GROW: u32 = 0x2d91d0;
const RELEASE_REFERENCE: u32 = 0x279740;
const IS_CLASS: u32 = 0x2d9710;
const NODE_AABB: u32 = 0x2e0020;
const DESTRUCT_BASE: u32 = 0xdc370;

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
    site(0x2dfec0, 82, 0x0bcdb96c724b377b, &[], lower_bound),
    site(
        0x2dff20,
        125,
        0x0fb4e9ce1bc82b9f,
        &[0x2dff88],
        sort_batch_query,
    ),
    site(0x2dffa0, 83, 0x4cf54510eaa13153, &[], remove_endpoints),
    site(0x2e01c0, 129, 0x774eb52c27ae250d, &[0x2e022c], sort_keys),
    site(
        0x2e0250,
        125,
        0x0fb4e9ce1bc82b9f,
        &[0x2e02b8],
        sort_batch_add,
    ),
    site(
        0x2e02d0,
        125,
        0x0fb4e9ce1bc82b9f,
        &[0x2e0338],
        sort_defragment,
    ),
    site(
        0x2e0f80,
        157,
        0x63d505c9ff2586bc,
        &[0x2e0fa7],
        insert_endpoints,
    ),
    site(
        0x2e1020,
        107,
        0x4eee018b8ed8e8a4,
        &[0x2e1042, 0x2e1076],
        all_aabbs,
    ),
    site(0x2e1090, 23, 0x21a2343aeb40ad99, &[], get_aabb),
    site(0x2e1830, 23, 0x21ecf62c096174a1, &[], empty_array),
    site(
        0x30c0e0,
        38,
        0x307542744f4fe999,
        &[0x30c100],
        delete_listener,
    ),
    site(
        0x30c1a0,
        81,
        0xdb1053b86b15956d,
        &[0x30c1c4, 0x30c1e5],
        set_step_filter,
    ),
    site(
        0x30c3e0,
        63,
        0x0ae360fd146de2aa,
        &[],
        remove_activation_listener,
    ),
    site(
        0x30c420,
        75,
        0xb7fa4cd4fbfa4ff0,
        &[],
        remove_collision_listener,
    ),
    site(
        0x30c470,
        63,
        0xf3f9675e700ee2da,
        &[],
        remove_deletion_listener,
    ),
    site(0x30c4b0, 23, 0xddac80c095c0187d, &[], new_backstepper),
    site(
        0x30c500,
        89,
        0xb114c420c70cf5d4,
        &[0x30c536, 0x30c54d],
        disable_backstepping,
    ),
    site(
        0x30c560,
        171,
        0x0df191ae2c982182,
        &[0x30c5db, 0x30c5f6],
        remove_referenced,
    ),
    site(0x30c650, 199, 0x5832263d2ff5af4c, &[0x30c690], array_insert),
    site(0x30c720, 6, 0x8117f951340fc605, &[], contact_manager),
    site(
        0x30cab0,
        52,
        0xccb5eb48d62f4154,
        &[0x30cace],
        add_activation_listener,
    ),
    site(
        0x30caf0,
        55,
        0xf5440c6fbf4a984c,
        &[0x30cb11],
        add_collision_listener,
    ),
    site(
        0x30cb30,
        49,
        0x04252fd7bce34a26,
        &[0x30cb4b],
        add_deletion_listener,
    ),
    site(
        0x30cb70,
        164,
        0x9949bc7299b15e80,
        &[0x30cba1, 0x30cbae, 0x30cbee],
        enable_backstepping,
    ),
    site(
        0x30cc20,
        59,
        0x7b01c4ac19272212,
        &[0x30cc41],
        deactivate_entity,
    ),
    site(
        0x30ced0,
        147,
        0x960211c65f35a258,
        &[0x30cee4, 0x30cf21, 0x30cf51],
        all_entities,
    ),
    site(
        0x30d0c0,
        99,
        0x81f5738f59358c43,
        &[0x30d0e1, 0x30d111],
        all_actions,
    ),
    site(0x30d1b0, 71, 0x44194dbcdaf9ed38, &[], new_collision_filter),
    site(0x30d280, 48, 0x5004d90352296359, &[], destruct_filter),
    site(
        0x30dad0,
        197,
        0x778d5834ed38ec41,
        &[0x30db30, 0x30db80],
        add_collision_pair,
    ),
    site(
        0x30dba0,
        141,
        0x9e49b7fa7152439c,
        &[0x30dbdf, 0x30dc1a],
        remove_collision_pair,
    ),
    site(0x30dc30, 70, 0x6e5bb7d956d44528, &[0x30dc52], add_old_pair),
    site(
        0x30f340,
        49,
        0xd8dce4be95d5bc27,
        &[0x30f35d, 0x30f365],
        readd_as_fixed,
    ),
    site(
        0x30f710,
        235,
        0x107d65aedfb6ff40,
        &[0x30f743, 0x30f74b, 0x30f79d, 0x30f7a5, 0x30f7ea],
        refilter_world,
    ),
    site(
        0x30f8d0,
        134,
        0x5b663398bae801b4,
        &[0x30f8ff, 0x30f92e, 0x30f93b, 0x30f942, 0x30f94a],
        remove_without_callbacks,
    ),
    site(
        0x30fb40,
        225,
        0x379b161e1a688893,
        &[0x30fb97, 0x30fbba, 0x30fbcd, 0x30fc17],
        remove_dynamic_to_fixed,
    ),
    site(
        0x310900,
        165,
        0xecce77005c954ec8,
        &[0x31091b, 0x310928, 0x310948, 0x31095f, 0x3109a0],
        set_collision_filter,
    ),
    site(
        0x3109b0,
        180,
        0x8f43105e8228d48c,
        &[
            0x3109c8, 0x3109d5, 0x3109e9, 0x3109f6, 0x310a0a, 0x310a17, 0x310a2b, 0x310a38,
            0x310a4c, 0x310a5f,
        ],
        add_object,
    ),
];

/// The callees reached directly, which the lift must keep.
const TARGETS: &[u32] = &[
    DESTRUCT_BASE,
    RELEASE_REFERENCE,
    ARRAY_RESERVE,
    ARRAY_GROW,
    IS_CLASS,
    0x2dff20,
    NODE_AABB,
    0x2e01c0,
    0x2e0250,
    0x2e02d0,
    0x30c420,
    0x30c4b0,
    0x30c650,
    0x30c8e0,
    0x30d1b0,
    0x30d2b0,
    0x30d320,
    0x30dc30,
    0x30dce0,
    0x30df80,
    0x30e140,
    0x30e2c0,
    0x30e3b0,
    0x30e4b0,
    0x30f2d0,
    0x30f6b0,
    0x30f710,
    0x30f8d0,
    0x310900,
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep. Virtual callees come from the image's
/// vtables, which the lift already follows.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    TARGETS.iter().copied()
}

/// The word at `base + offset`.
fn at(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(base.wrapping_add(offset))
}

/// The stack word at `esp + offset`.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    at(mem, cpu.esp, offset)
}

fn half(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn set_half(mem: &mut Guest, addr: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(addr, value.to_le_bytes())
}

fn set_byte(mem: &mut Guest, addr: u32, value: u8) -> Result<(), GuestFault> {
    mem.write(addr, [value])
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

fn cmp16(cpu: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(cpu, u32::from(a), u32::from(b), 16);
}

fn cmp8(cpu: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(cpu, u32::from(a), u32::from(b), 8);
}

/// `test` or `and` with an 8-bit result.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    cmp(cpu, a, b);
    a.wrapping_sub(b)
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

fn or(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a | b);
    a | b
}

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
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

/// `inc word [addr]`.
fn inc_half(cpu: &mut CpuAbi, mem: &mut Guest, addr: u32) -> Result<(), GuestFault> {
    let old = half(mem, addr)?;
    let new = old.wrapping_add(1);
    set_half(mem, addr, new)?;
    keep_carry(cpu, |c| {
        logic_flags(c, new as i16 as u32);
        c.eflags |= u32::from(old & 0xf == 0xf) << 4 | u32::from(old == 0x7fff) << 11;
        c.eflags_defined |= 0x10;
    });
    Ok(())
}

/// The flags a shift by two leaves, `carry` being the last bit out.
fn shift_flags(cpu: &mut CpuAbi, result: u32, carry: u32) {
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | (carry & 1);
    cpu.eflags_defined &= !0x800;
}

/// The pointer `p + offset`, or null for a null `p`, as the compiler's base
/// class adjustment leaves it.
fn adjust(cpu: &mut CpuAbi, p: u32, offset: u32) -> u32 {
    if p == 0 {
        zero(cpu)
    } else {
        p.wrapping_add(offset)
    }
}

/// `0x2dfec0`, endpoints from and to and a key on the stack: the first
/// endpoint not below the key.
fn lower_bound(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = stack(cpu, mem, 8)?;
    cpu.eax = stack(cpu, mem, 4)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = sub(cpu, cpu.edx, cpu.eax);
    cpu.esi = and(cpu, cpu.ecx, !3);
    cmp(cpu, cpu.esi, 0x40);
    let long = cpu.esi as i32 > 0x40;
    let key = half(mem, cpu.esp.wrapping_add(0x10))?;
    set_word(&mut cpu.esi, key);
    if long {
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.ecx = (cpu.ecx as i32 >> 3) as u32;
            let middle = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
            let found = half(mem, middle)?;
            cpu.ecx = middle;
            if found < key {
                cpu.eax = middle;
            } else {
                cpu.edx = middle;
            }
            cpu.ecx = cpu.edx.wrapping_sub(cpu.eax);
            cpu.edi = cpu.ecx & !3;
            cmp(cpu, cpu.edi, 0x40);
            if cpu.edi as i32 <= 0x40 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    let mut found = half(mem, cpu.eax)?;
    cmp16(cpu, found, key);
    while found < key {
        cpu.eax = add(cpu, cpu.eax, 4);
        found = half(mem, cpu.eax)?;
        cmp16(cpu, found, key);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// `rep movsd`: `ecx` words from `esi` to `edi`, downwards when DF is set.
/// The registers count only completed words, so a fault leaves the progress
/// made; the flags are untouched.
fn move_words(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step: u32 = if cpu.eflags & DF != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `ecx = the words left from eax`, for the copy that follows.
fn words_left(cpu: &mut CpuAbi) {
    cpu.ecx = sub(cpu, cpu.ecx, cpu.eax);
    cpu.ecx = dec(cpu, cpu.ecx);
    shift_flags(cpu, cpu.ecx >> 2, cpu.ecx >> 1);
    cpu.ecx >>= 2;
}

/// `0x2dffa0`, an array in `ecx` and two indices on the stack: close up
/// over both.
fn remove_endpoints(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.edx = cpu.ecx;
    cpu.ecx = mem.u32(cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
    cpu.ecx = cpu
        .ecx
        .wrapping_add(cpu.esi.wrapping_mul(4))
        .wrapping_sub(4);
    cmp(cpu, cpu.eax, cpu.ecx);
    push(cpu, mem, cpu.edi)?;
    if cpu.eax < cpu.ecx {
        words_left(cpu);
        cpu.ecx = inc(cpu, cpu.ecx);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.ecx;
        cpu.esi = cpu.eax.wrapping_add(4);
        cpu.edi = cpu.eax;
        cpu.eax = cpu.eax.wrapping_add(cpu.ebx.wrapping_mul(4));
        move_words(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.ecx = at(mem, cpu.edx, 4)?;
    cpu.esi = cpu.ecx.wrapping_sub(2);
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.esi.wrapping_mul(4));
    cmp(cpu, cpu.eax, cpu.ecx);
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.esi)?;
    if cpu.eax < cpu.ecx {
        words_left(cpu);
        cpu.esi = cpu.eax.wrapping_add(8);
        cpu.ecx = inc(cpu, cpu.ecx);
        cpu.edi = cpu.eax;
        move_words(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// A recursive quicksort of the elements `[ebp+0xc, ebp+0x10]` of the array
/// at `[ebp+8]`, by their low 16 bits. `wide` elements are four bytes, the
/// others two.
struct Sort {
    entry: u32,
    resume: u32,
    wide: bool,
}

impl Sort {
    fn run(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        if pc == self.entry {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = and(cpu, cpu.esp, !0xf);
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = at(mem, cpu.ebp, 0xc)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = at(mem, cpu.ebp, 0x10)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = at(mem, cpu.ebp, 8)?;
            push(cpu, mem, cpu.edi)?;
        } else {
            cpu.esp = add(cpu, cpu.esp, 0x10);
            if !self.more(cpu, mem)? {
                return self.done(cpu, mem);
            }
        }
        loop {
            self.partition(cpu, mem)?;
            cmp(cpu, cpu.edx, cpu.eax);
            if (cpu.edx as i32) < cpu.eax as i32 {
                cpu.ecx = at(mem, cpu.ebp, 0x14)?;
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.edx)?;
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, self.entry, self.resume);
            }
            if !self.more(cpu, mem)? {
                return self.done(cpu, mem);
            }
        }
    }

    /// Carry on with the right-hand part, if there is one.
    fn more(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
        cmp(cpu, cpu.edi, cpu.ebx);
        if cpu.edi as i32 >= cpu.ebx as i32 {
            return Ok(false);
        }
        cpu.edx = cpu.edi;
        mem.set_u32(cpu.ebp.wrapping_add(0xc), cpu.edx)?;
        Ok(true)
    }

    fn element(&self, cpu: &CpuAbi, index: u32) -> u32 {
        let size = if self.wide { 4 } else { 2 };
        cpu.esi.wrapping_add(index.wrapping_mul(size))
    }

    fn load(&self, mem: &Guest, addr: u32, register: &mut u32) -> Result<(), GuestFault> {
        if self.wide {
            *register = mem.u32(addr)?;
        } else {
            set_word(register, half(mem, addr)?);
        }
        Ok(())
    }

    fn store(&self, mem: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
        if self.wide {
            mem.set_u32(addr, value)
        } else {
            set_half(mem, addr, value as u16)
        }
    }

    fn partition(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        let middle = (cpu.edx.wrapping_add(cpu.ebx) as i32 >> 1) as u32;
        cpu.ecx = middle;
        let addr = self.element(cpu, middle);
        self.load(mem, addr, &mut cpu.ecx)?;
        cpu.eax = cpu.ebx;
        cpu.edi = cpu.edx;
        loop {
            let pivot = cpu.ecx as u16;
            let mut left = half(mem, self.element(cpu, cpu.edi))?;
            cmp16(cpu, left, pivot);
            while left < pivot {
                cpu.edi = inc(cpu, cpu.edi);
                left = half(mem, self.element(cpu, cpu.edi))?;
                cmp16(cpu, left, pivot);
            }
            let mut right = half(mem, self.element(cpu, cpu.eax))?;
            cmp16(cpu, pivot, right);
            while pivot < right {
                cpu.eax = dec(cpu, cpu.eax);
                right = half(mem, self.element(cpu, cpu.eax))?;
                cmp16(cpu, pivot, right);
            }
            cmp(cpu, cpu.eax, cpu.edi);
            if (cpu.eax as i32) < cpu.edi as i32 {
                return Ok(());
            }
            if cpu.eax != cpu.edi {
                let (i, j) = (self.element(cpu, cpu.edi), self.element(cpu, cpu.eax));
                self.load(mem, i, &mut cpu.ebx)?;
                self.load(mem, j, &mut cpu.edx)?;
                self.store(mem, j, cpu.ebx)?;
                cpu.ebx = at(mem, cpu.ebp, 0x10)?;
                self.store(mem, i, cpu.edx)?;
                cpu.edx = at(mem, cpu.ebp, 0xc)?;
            }
            cpu.eax = dec(cpu, cpu.eax);
            cpu.edi = inc(cpu, cpu.edi);
            cmp(cpu, cpu.edi, cpu.eax);
            if cpu.edi as i32 > cpu.eax as i32 {
                return Ok(());
            }
        }
    }

    fn done(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.esp = cpu.ebp;
        cpu.ebp = pop(cpu, mem)?;
        mem.ret(cpu, 0)
    }
}

fn sort_batch_query(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let sort = Sort {
        entry: 0x2dff20,
        resume: 0x2dff88,
        wide: true,
    };
    sort.run(pc, cpu, mem)
}

fn sort_keys(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let sort = Sort {
        entry: 0x2e01c0,
        resume: 0x2e022c,
        wide: false,
    };
    sort.run(pc, cpu, mem)
}

fn sort_batch_add(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let sort = Sort {
        entry: 0x2e0250,
        resume: 0x2e02b8,
        wide: true,
    };
    sort.run(pc, cpu, mem)
}

fn sort_defragment(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let sort = Sort {
        entry: 0x2e02d0,
        resume: 0x2e0338,
        wide: true,
    };
    sort.run(pc, cpu, mem)
}

/// `0x2e0f80`, an endpoint array in `ecx`: insert a minimum and a maximum,
/// reporting where each landed.
fn insert_endpoints(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2e0f80 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.esi = at(mem, cpu.edi, 4)?;
        cpu.eax = at(mem, cpu.edi, 8)?;
        cpu.esi = add(cpu, cpu.esi, 2);
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        cmp(cpu, cpu.eax, cpu.esi);
        if (cpu.eax as i32) < cpu.esi as i32 {
            cpu.eax = add(cpu, cpu.eax, cpu.eax);
            cmp(cpu, cpu.esi, cpu.eax);
            if cpu.esi as i32 >= cpu.eax as i32 {
                cpu.eax = cpu.esi;
            }
            push(cpu, mem, 4)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, ARRAY_RESERVE, 0x2e0fa7);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    cpu.eax = mem.u32(cpu.edi)?;
    let max = half(mem, cpu.esp.wrapping_add(0x18))?;
    set_word(&mut cpu.ecx, max);
    cpu.eax = cpu
        .eax
        .wrapping_add(cpu.esi.wrapping_mul(4))
        .wrapping_sub(0xc);
    mem.set_u32(cpu.edi.wrapping_add(4), cpu.esi)?;
    let mut key = half(mem, cpu.eax)?;
    cmp16(cpu, max, key);
    if max <= key {
        loop {
            cpu.edx = mem.u32(cpu.eax)?;
            mem.set_u32(cpu.eax.wrapping_add(8), cpu.edx)?;
            cpu.eax = cpu.eax.wrapping_sub(4);
            key = half(mem, cpu.eax)?;
            cmp16(cpu, max, key);
            if max > key {
                break;
            }
        }
    }
    cpu.edx = stack(cpu, mem, 0x10)?;
    set_half(mem, cpu.eax.wrapping_add(8), max)?;
    set_half(mem, cpu.eax.wrapping_add(0xa), cpu.edx as u16)?;
    cpu.esi = mem.u32(cpu.edi)?;
    cpu.ecx = cpu.eax.wrapping_sub(cpu.esi);
    cpu.esi = stack(cpu, mem, 0x20)?;
    cpu.ecx = ((cpu.ecx as i32 >> 2) as u32).wrapping_add(2);
    set_half(mem, cpu.esi, cpu.ecx as u16)?;
    let min = half(mem, cpu.esp.wrapping_add(0x14))?;
    set_word(&mut cpu.ecx, min);
    key = half(mem, cpu.eax)?;
    cmp16(cpu, min, key);
    if min < key {
        loop {
            cpu.esi = mem.u32(cpu.eax)?;
            mem.set_u32(cpu.eax.wrapping_add(4), cpu.esi)?;
            cpu.eax = cpu.eax.wrapping_sub(4);
            key = half(mem, cpu.eax)?;
            cmp16(cpu, min, key);
            if min >= key {
                break;
            }
        }
    }
    set_half(mem, cpu.eax.wrapping_add(6), cpu.edx as u16)?;
    cpu.edx = stack(cpu, mem, 0x1c)?;
    set_half(mem, cpu.eax.wrapping_add(4), min)?;
    cpu.eax = cpu.eax.wrapping_sub(mem.u32(cpu.edi)?);
    let carry = cpu.eax >> 1;
    cpu.eax = (cpu.eax as i32 >> 2) as u32;
    shift_flags(cpu, cpu.eax, carry);
    cpu.eax = inc(cpu, cpu.eax);
    cpu.edi = pop(cpu, mem)?;
    set_half(mem, cpu.edx, cpu.eax as u16)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0x18)
}

/// `0x2e1020`, a broadphase in `ecx` and an array on the stack: the bounds
/// of every node.
fn all_aabbs(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2e1020 => {
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x10)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = at(mem, cpu.edi, 8)?;
            cpu.eax = at(mem, cpu.esi, 0x44)?;
            cpu.ecx = and(cpu, cpu.ecx, 0x7fff_ffff);
            cmp(cpu, cpu.ecx, cpu.eax);
            if (cpu.ecx as i32) < cpu.eax as i32 {
                push(cpu, mem, 0x20)?;
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, ARRAY_RESERVE, 0x2e1042);
            }
        }
        0x2e1042 => cpu.esp = add(cpu, cpu.esp, 0xc),
        _ => {
            cpu.eax = at(mem, cpu.esi, 0x44)?;
            cpu.ebp = inc(cpu, cpu.ebp);
            cpu.edi = cpu.edi.wrapping_add(0x20);
            cpu.ebx = cpu.ebx.wrapping_add(0x10);
            cmp(cpu, cpu.ebp, cpu.eax);
            if (cpu.ebp as i32) < cpu.eax as i32 {
                return next_aabb(cpu, mem);
            }
            cpu.ebx = pop(cpu, mem)?;
            return all_aabbs_done(cpu, mem);
        }
    }
    cpu.edx = at(mem, cpu.esi, 0x44)?;
    mem.set_u32(cpu.edi.wrapping_add(4), cpu.edx)?;
    cpu.eax = at(mem, cpu.esi, 0x44)?;
    cpu.ebp = 0;
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 <= 0 {
        return all_aabbs_done(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = 0;
    cpu.edi = zero(cpu);
    next_aabb(cpu, mem)
}

fn next_aabb(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x14)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = at(mem, cpu.esi, 0x40)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = add(cpu, cpu.edx, cpu.ebx);
    push(cpu, mem, cpu.edx)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, NODE_AABB, 0x2e1076)
}

fn all_aabbs_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x2e1090`, a node on the stack: tail into the node's bounds.
fn get_aabb(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = stack(cpu, mem, 4)?;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.edx = at(mem, cpu.ecx, 0x40)?;
    cpu.eax = add(cpu, cpu.eax << 4, cpu.edx);
    mem.set_u32(cpu.esp.wrapping_add(4), cpu.eax)?;
    Ok(TransferAbi::jump(NODE_AABB))
}

/// `0x2e1830`: an empty array that owns no storage.
fn empty_array(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    mem.set_u32(cpu.eax, 0)?;
    mem.set_u32(cpu.eax.wrapping_add(4), 0)?;
    mem.set_u32(cpu.eax.wrapping_add(8), 0x8000_0000)?;
    mem.ret(cpu, 0)
}

/// `0x30c0e0`, a listener's scalar deleting destructor.
fn delete_listener(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30c0e0 {
        let free = mem.u8(cpu.esp.wrapping_add(4))? & 1;
        logic8(cpu, free);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        mem.set_u32(cpu.esi, 0x41387c)?;
        if free != 0 {
            cpu.ecx = mem.u32(MEMORY)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, 0x1c)?;
            push(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            let method = at(mem, cpu.eax, 0x14)?;
            return mem.call(cpu, method, 0x30c100);
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x30c1a0`, a filter on the stack: swap the counted reference at `+0x250`.
fn set_step_filter(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30c1a0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 8)?;
            inc_half(cpu, mem, cpu.ebx.wrapping_add(6))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.esi = at(mem, cpu.edi, 0x250)?;
            if drop_reference(cpu, mem, cpu.esi)? {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, RELEASE_REFERENCE, 0x30c1c4);
            }
        }
        0x30c1c4 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            let kept = cpu.eax as u8;
            logic8(cpu, kept);
            if kept != 0 {
                set_half(mem, cpu.esi.wrapping_add(6), 1)?;
            } else {
                return destroy(cpu, mem, 0x30c1e5);
            }
        }
        _ => {}
    }
    mem.set_u32(cpu.edi.wrapping_add(0x250), cpu.ebx)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Drop a counted reference to `object`: whether it was the last.
fn drop_reference(cpu: &mut CpuAbi, mem: &mut Guest, object: u32) -> Result<bool, GuestFault> {
    let count = object.wrapping_add(6);
    let references = half(mem, count)?.wrapping_sub(1);
    set_half(mem, count, references)?;
    cmp16(cpu, references, 0);
    Ok(references == 0)
}

/// `(**esi)(1)`, `esi`'s deleting destructor, through `edx` or `eax`.
fn destroy(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.eax = mem.u32(cpu.esi)?;
    push(cpu, mem, 1)?;
    cpu.ecx = cpu.esi;
    let method = mem.u32(cpu.eax)?;
    mem.call(cpu, method, resume)
}

/// Clear the entry of the listener array at `ecx + array` that holds the
/// listener on the stack.
fn remove_listener(cpu: &mut CpuAbi, mem: &mut Guest, array: u32) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = at(mem, cpu.ecx, array + 4)?;
    cpu.eax = zero(cpu);
    logic_flags(cpu, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    if cpu.esi as i32 > 0 {
        cpu.edx = at(mem, cpu.ecx, array)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        loop {
            let entry = mem.u32(cpu.edx)?;
            cmp(cpu, entry, cpu.edi);
            if entry == cpu.edi {
                cpu.ecx = at(mem, cpu.ecx, array)?;
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                mem.set_u32(cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4)), 0)?;
                return mem.ret(cpu, 4);
            }
            cpu.eax = cpu.eax.wrapping_add(1);
            cpu.edx = cpu.edx.wrapping_add(4);
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.edx = at(mem, cpu.ecx, array)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4)), 0)?;
    mem.ret(cpu, 4)
}

fn remove_activation_listener(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    remove_listener(cpu, mem, 0x78)
}

fn remove_collision_listener(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    remove_listener(cpu, mem, 0xb4)
}

fn remove_deletion_listener(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    remove_listener(cpu, mem, 0x6c)
}

/// `0x30c4b0`: construct the backstepping listener in `ecx`.
fn new_backstepper(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    mem.set_u32(cpu.eax.wrapping_add(8), 0x45a78c)?;
    mem.set_u32(cpu.eax, 0x4138b4)?;
    mem.set_u32(cpu.eax.wrapping_add(8), 0x4138a8)?;
    mem.ret(cpu, 0)
}

/// `0x30c500`: detach and destroy the backstepping listener.
fn disable_backstepping(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30c500 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let state = mem.u8(cpu.esi.wrapping_add(0x23e))?;
            cmp8(cpu, state, 1);
            if state != 1 {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            let listening = mem.u8(cpu.esi.wrapping_add(0x240))?;
            set_low(&mut cpu.eax, listening);
            logic8(cpu, listening);
            set_byte(mem, cpu.esi.wrapping_add(0x23e), 0)?;
            if listening != 0 {
                cpu.eax = at(mem, cpu.esi, 0x254)?;
                logic_flags(cpu, cpu.eax);
                cpu.eax = if cpu.eax == 0 {
                    zero(cpu)
                } else {
                    add(cpu, cpu.eax, 8)
                };
                push(cpu, mem, cpu.eax)?;
                cpu.ecx = cpu.esi;
                return mem.call(cpu, 0x30c420, 0x30c536);
            }
        }
        0x30c536 => set_byte(mem, cpu.esi.wrapping_add(0x240), 0)?,
        _ => return disabled(cpu, mem),
    }
    cpu.ecx = at(mem, cpu.esi, 0x254)?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, 1)?;
        let method = mem.u32(cpu.eax)?;
        return mem.call(cpu, method, 0x30c54d);
    }
    disabled(cpu, mem)
}

fn disabled(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.esi.wrapping_add(0x254), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x30c560`, an object on the stack: take every reference to it out of the
/// array at `+0x108`, dropping each.
fn remove_referenced(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30c560 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = at(mem, cpu.esi, 0x10c)?;
            cpu.ebx = zero(cpu);
            logic_flags(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return remove_referenced_done(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x10)?;
        }
        0x30c5db => {
            cpu.esp = add(cpu, cpu.esp, 4);
            let kept = cpu.eax as u8;
            logic8(cpu, kept);
            if kept == 0 {
                cpu.edx = mem.u32(cpu.edi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.edi;
                let method = mem.u32(cpu.edx)?;
                return mem.call(cpu, method, 0x30c5f6);
            }
            set_half(mem, cpu.edi.wrapping_add(6), 1)?;
            if !next_reference(cpu, mem)? {
                return remove_referenced_end(cpu, mem);
            }
        }
        _ => {
            if !next_reference(cpu, mem)? {
                return remove_referenced_end(cpu, mem);
            }
        }
    }
    loop {
        cpu.eax = at(mem, cpu.esi, 0x108)?;
        let entry = at(mem, cpu.eax, cpu.ebx.wrapping_mul(4))?;
        cmp(cpu, entry, cpu.edi);
        if entry == cpu.edi {
            cpu.edx = at(mem, cpu.esi, 0x10c)?;
            cpu.eax = zero(cpu);
            logic_flags(cpu, cpu.edx);
            let mut found = false;
            if cpu.edx as i32 > 0 {
                cpu.ecx = at(mem, cpu.esi, 0x108)?;
                loop {
                    let entry = mem.u32(cpu.ecx)?;
                    cmp(cpu, entry, cpu.edi);
                    if entry == cpu.edi {
                        found = true;
                        break;
                    }
                    cpu.eax = cpu.eax.wrapping_add(1);
                    cpu.ecx = cpu.ecx.wrapping_add(4);
                    cmp(cpu, cpu.eax, cpu.edx);
                    if cpu.eax as i32 >= cpu.edx as i32 {
                        break;
                    }
                }
            }
            cpu.edx = if found {
                cpu.eax
            } else {
                or(cpu, cpu.edx, u32::MAX)
            };
            cpu.eax = at(mem, cpu.esi, 0x10c)?;
            cpu.eax = dec(cpu, cpu.eax);
            mem.set_u32(cpu.esi.wrapping_add(0x10c), cpu.eax)?;
            cpu.ecx = cpu.eax;
            cpu.eax = at(mem, cpu.esi, 0x108)?;
            cpu.ecx = at(mem, cpu.eax, cpu.ecx.wrapping_mul(4))?;
            mem.set_u32(cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4)), cpu.ecx)?;
            if drop_reference(cpu, mem, cpu.edi)? {
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, RELEASE_REFERENCE, 0x30c5db);
            }
        }
        if !next_reference(cpu, mem)? {
            return remove_referenced_end(cpu, mem);
        }
    }
}

fn next_reference(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = at(mem, cpu.esi, 0x10c)?;
    cpu.ebx = cpu.ebx.wrapping_add(1);
    cmp(cpu, cpu.ebx, cpu.eax);
    Ok((cpu.ebx as i32) < cpu.eax as i32)
}

fn remove_referenced_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    remove_referenced_done(cpu, mem)
}

fn remove_referenced_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x30c650`, an array in `ecx`, a position and a source array on the
/// stack: insert the source's words there.
fn array_insert(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30c650 {
        cpu.esp = cpu.esp.wrapping_sub(8);
        cpu.eax = stack(cpu, mem, 0x10)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x10)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = at(mem, cpu.eax, 4)?;
        cpu.eax = at(mem, cpu.esi, 4)?;
        cpu.ecx = cpu.eax.wrapping_add(cpu.edi);
        cpu.eax = cpu.eax.wrapping_sub(cpu.ebx);
        mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.eax)?;
        cpu.eax = at(mem, cpu.esi, 8)?;
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        cmp(cpu, cpu.eax, cpu.ecx);
        mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.ecx)?;
        if (cpu.eax as i32) < cpu.ecx as i32 {
            cpu.eax = add(cpu, cpu.eax, cpu.eax);
            cmp(cpu, cpu.ecx, cpu.eax);
            if cpu.ecx as i32 >= cpu.eax as i32 {
                cpu.eax = cpu.ecx;
            }
            push(cpu, mem, 4)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, ARRAY_RESERVE, 0x30c690);
        }
    } else {
        cpu.ecx = stack(cpu, mem, 0x18)?;
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    cpu.eax = mem.u32(cpu.esi)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.ebx.wrapping_mul(4);
    cpu.edx = cpu.eax.wrapping_add(cpu.ebp);
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.edx)?;
    cpu.edx = cpu.edi.wrapping_add(cpu.ebx);
    cpu.edx = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4));
    cpu.eax = stack(cpu, mem, 0x1c)?;
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 {
        // Move the tail up, from its end.
        cpu.ebx = stack(cpu, mem, 0x14)?;
        cpu.ecx = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
        cpu.ebx = cpu.ebx.wrapping_sub(cpu.edx);
        cpu.eax = cpu.eax.wrapping_add(1);
        copy_down(cpu, mem, cpu.ebx)?;
        cpu.ecx = stack(cpu, mem, 0x10)?;
    }
    cpu.eax = stack(cpu, mem, 0x20)?;
    cpu.ebx = mem.u32(cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ebp);
    cpu.edx = cpu.edi.wrapping_sub(1);
    logic_flags(cpu, cpu.edx);
    cpu.ebp = pop(cpu, mem)?;
    if cpu.edx as i32 >= 0 {
        cpu.edi = cpu.ebx;
        cpu.ecx = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4));
        cpu.edi = cpu.edi.wrapping_sub(cpu.eax);
        cpu.eax = cpu.edx.wrapping_add(1);
        copy_down(cpu, mem, cpu.edi)?;
        cpu.eax = stack(cpu, mem, 0xc)?;
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
    } else {
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.ecx)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    mem.ret(cpu, 8)
}

/// `eax` words to `ecx` downwards, each from `offset` above its place.
fn copy_down(cpu: &mut CpuAbi, mem: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    loop {
        cpu.edx = at(mem, offset, cpu.ecx)?;
        mem.set_u32(cpu.ecx, cpu.edx)?;
        cpu.ecx = cpu.ecx.wrapping_sub(4);
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            return Ok(());
        }
    }
}

/// `0x30c720`: the contact manager factory embedded at `+8`.
fn contact_manager(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx.wrapping_add(8);
    mem.ret(cpu, 0xc)
}

/// Append the stack argument to the array at `ecx + array`. `grown` is the
/// resume point after growing it; `counted` also adds a reference.
fn append(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    array: u32,
    grown: u32,
    counted: bool,
) -> Step {
    if pc != grown {
        cpu.eax = at(mem, cpu.ecx, array + 8)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_add(array);
        cpu.ecx = at(mem, cpu.esi, 4)?;
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        cmp(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx == cpu.eax {
            push(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, ARRAY_GROW, grown);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.eax = stack(cpu, mem, 8)?;
    mem.set_u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)), cpu.eax)?;
    let length = at(mem, cpu.esi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.esi.wrapping_add(4), length)?;
    if counted {
        inc_half(cpu, mem, cpu.eax.wrapping_add(6))?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn add_activation_listener(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0x78, 0x30cace, false)
}

fn add_collision_listener(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0xb4, 0x30cb11, false)
}

fn add_deletion_listener(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0x6c, 0x30cb4b, false)
}

fn deactivate_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0x108, 0x30cc41, true)
}

/// `0x30cb70`, a flag on the stack: allocate the backstepping listener and,
/// when the flag is set, attach it.
fn enable_backstepping(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30cb70 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let enabled = mem.u8(cpu.esi.wrapping_add(0x23e))?;
            set_low(&mut cpu.eax, enabled);
            logic8(cpu, enabled);
            if enabled != 0 {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            let attach = mem.u8(cpu.esp.wrapping_add(8))?;
            set_low(&mut cpu.eax, attach);
            set_byte(mem, cpu.esi.wrapping_add(0x23e), 1)?;
            set_byte(mem, cpu.esi.wrapping_add(0x23f), attach)?;
            cpu.ecx = mem.u32(MEMORY)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, 4)?;
            push(cpu, mem, 0x14)?;
            let allocate = at(mem, cpu.edx, 0x10)?;
            mem.call(cpu, allocate, 0x30cba1)
        }
        0x30cba1 => {
            cpu.ecx = cpu.eax;
            set_half(mem, cpu.eax.wrapping_add(4), 0x14)?;
            mem.call(cpu, 0x30c4b0, 0x30cbae)
        }
        0x30cbae => {
            let attach = mem.u8(cpu.esi.wrapping_add(0x23f))?;
            set_low(&mut cpu.ecx, attach);
            logic8(cpu, attach);
            mem.set_u32(cpu.esi.wrapping_add(0x254), cpu.eax)?;
            if attach == 0 {
                set_byte(mem, cpu.esi.wrapping_add(0x240), 0)?;
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            logic_flags(cpu, cpu.eax);
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebp = adjust(cpu, cpu.eax, 8);
            cpu.eax = at(mem, cpu.esi, 0xbc)?;
            cpu.ecx = at(mem, cpu.esi, 0xb8)?;
            cpu.edi = cpu.esi.wrapping_add(0xb4);
            cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
            cmp(cpu, cpu.ecx, cpu.eax);
            if cpu.ecx == cpu.eax {
                push(cpu, mem, 4)?;
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, ARRAY_GROW, 0x30cbee);
            }
            attach_backstepper(cpu, mem)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 8);
            attach_backstepper(cpu, mem)
        }
    }
}

fn attach_backstepper(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.edi, 4)?;
    cpu.edx = mem.u32(cpu.edi)?;
    mem.set_u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)), cpu.ebp)?;
    let length = at(mem, cpu.edi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.edi.wrapping_add(4), length)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_byte(mem, cpu.esi.wrapping_add(0x240), 1)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Call the array insert with the source in `from`, at the end of the
/// output array in `this`.
fn gather(cpu: &mut CpuAbi, mem: &mut Guest, this: u32, resume: u32) -> Step {
    cpu.ecx = this;
    mem.call(cpu, 0x30c650, resume)
}

/// `0x30ced0`, `edi` an island, `esi` the output: gather its entities.
fn all_entities(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30ced0 => {
            cpu.eax = at(mem, cpu.edi, 0x2c)?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = add(cpu, cpu.eax, 0x3c);
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 0)?;
                return gather(cpu, mem, cpu.esi, 0x30cee4);
            }
        }
        0x30cee4 => {}
        0x30cf21 => {
            cpu.ecx = at(mem, cpu.edi, 0xc)?;
            cpu.edx = at(mem, cpu.edi, 8)?;
            cpu.ebx = cpu.ebx.wrapping_add(4);
            cpu.eax = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
            cmp(cpu, cpu.ebx, cpu.eax);
            if cpu.ebx != cpu.eax {
                return first_island_entity(cpu, mem);
            }
            return later_entities(cpu, mem);
        }
        _ => {
            cpu.edx = at(mem, cpu.edi, 0x18)?;
            cpu.eax = at(mem, cpu.edi, 0x14)?;
            cpu.ebx = cpu.ebx.wrapping_add(4);
            cpu.ecx = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4));
            cmp(cpu, cpu.ebx, cpu.ecx);
            if cpu.ebx != cpu.ecx {
                return later_island_entity(cpu, mem);
            }
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = at(mem, cpu.ecx, 0xc)?;
    logic_flags(cpu, cpu.edx);
    if cpu.edx == 0 {
        cpu.ecx = at(mem, cpu.esi, 4)?;
        cpu.ecx = dec(cpu, cpu.ecx);
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.ecx)?;
        cpu.edx = at(mem, cpu.eax, cpu.ecx.wrapping_mul(4))?;
        mem.set_u32(cpu.eax, cpu.edx)?;
    }
    cpu.eax = at(mem, cpu.edi, 0xc)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = at(mem, cpu.edi, 8)?;
    cpu.ecx = cpu.ebx.wrapping_add(cpu.eax.wrapping_mul(4));
    cmp(cpu, cpu.ebx, cpu.ecx);
    if cpu.ebx != cpu.ecx {
        return first_island_entity(cpu, mem);
    }
    later_entities(cpu, mem)
}

fn first_island_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.ebx)?;
    cpu.eax = at(mem, cpu.esi, 4)?;
    cpu.edx = add(cpu, cpu.edx, 0x3c);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    gather(cpu, mem, cpu.esi, 0x30cf21)
}

fn later_entities(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = at(mem, cpu.edi, 0x14)?;
    cpu.ecx = at(mem, cpu.edi, 0x18)?;
    cpu.edx = cpu.ebx.wrapping_add(cpu.ecx.wrapping_mul(4));
    cmp(cpu, cpu.ebx, cpu.edx);
    if cpu.ebx != cpu.edx {
        return later_island_entity(cpu, mem);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn later_island_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ebx)?;
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.eax = add(cpu, cpu.eax, 0x3c);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    gather(cpu, mem, cpu.esi, 0x30cf51)
}

/// `0x30d0c0`, `esi` an island, `ebx` the output: gather its actions.
fn all_actions(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30d0c0 => {
            cpu.eax = at(mem, cpu.esi, 0xc)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = at(mem, cpu.esi, 8)?;
            cpu.ecx = cpu.edi.wrapping_add(cpu.eax.wrapping_mul(4));
            cmp(cpu, cpu.edi, cpu.ecx);
            if cpu.edi != cpu.ecx {
                return first_action(cpu, mem);
            }
        }
        0x30d0e1 => {
            cpu.ecx = at(mem, cpu.esi, 0xc)?;
            cpu.edx = at(mem, cpu.esi, 8)?;
            cpu.edi = cpu.edi.wrapping_add(4);
            cpu.eax = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
            cmp(cpu, cpu.edi, cpu.eax);
            if cpu.edi != cpu.eax {
                return first_action(cpu, mem);
            }
        }
        _ => {
            cpu.edx = at(mem, cpu.esi, 0x18)?;
            cpu.eax = at(mem, cpu.esi, 0x14)?;
            cpu.edi = cpu.edi.wrapping_add(4);
            cpu.ecx = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4));
            cmp(cpu, cpu.edi, cpu.ecx);
            if cpu.edi != cpu.ecx {
                return later_action(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.edi = at(mem, cpu.esi, 0x14)?;
    cpu.ecx = at(mem, cpu.esi, 0x18)?;
    cpu.edx = cpu.edi.wrapping_add(cpu.ecx.wrapping_mul(4));
    cmp(cpu, cpu.edi, cpu.edx);
    if cpu.edi != cpu.edx {
        return later_action(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn first_action(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.edi)?;
    cpu.eax = at(mem, cpu.ebx, 4)?;
    cpu.edx = add(cpu, cpu.edx, 0x4c);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    gather(cpu, mem, cpu.ebx, 0x30d0e1)
}

fn later_action(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ecx = at(mem, cpu.ebx, 4)?;
    cpu.eax = add(cpu, cpu.eax, 0x4c);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    gather(cpu, mem, cpu.ebx, 0x30d111)
}

/// `0x30d1b0`: construct the default collision filter in `ecx`.
fn new_collision_filter(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    set_half(mem, cpu.eax.wrapping_add(6), 1)?;
    for (offset, vtable) in [
        (8, 0x412588),
        (0xc, 0x455570),
        (0x10, 0x455590),
        (0x14, 0x412588),
        (0, 0x4138dc),
        (8, 0x4138c8),
        (0xc, 0x4138d4),
        (0x10, 0x4138cc),
        (0x14, 0x4138c8),
    ] {
        mem.set_u32(cpu.eax.wrapping_add(offset), vtable)?;
    }
    mem.ret(cpu, 0)
}

/// `0x30d280`: put the filter's base vtables back, then tail into its base
/// destructor.
fn destruct_filter(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.ecx);
    cpu.eax = adjust(cpu, cpu.ecx, 0x10);
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.eax, 0x455590)?;
    cpu.eax = adjust(cpu, cpu.ecx, 0xc);
    mem.set_u32(cpu.eax, 0x455570)?;
    Ok(TransferAbi::jump(DESTRUCT_BASE))
}

/// The island of the pair on the stack's other body, in `eax`, for a world
/// whose own collidable is `own`.
fn pair_island(cpu: &mut CpuAbi, mem: &Guest, pair: u32, own: u32) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(pair)?;
    cmp(cpu, cpu.eax, own);
    if cpu.eax == own {
        cpu.eax = at(mem, pair, 4)?;
    }
    logic_flags(cpu, cpu.eax);
    cpu.eax = if cpu.eax == 0 {
        zero(cpu)
    } else {
        add(cpu, cpu.eax, 0xffff_fff0)
    };
    cpu.eax = at(mem, cpu.eax, 0x20)?;
    Ok(())
}

/// Grow the array at `esi` of `size`-byte elements when it is full.
fn grow_when_full(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    full: bool,
    size: u32,
    resume: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    if !full {
        return Ok(None);
    }
    push(cpu, mem, size)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, ARRAY_GROW, resume).map(Some)
}

/// `0x30dad0`, the fixed island's world: queue a broadphase pair on the
/// other island and mark that island as touched.
fn add_collision_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30dad0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.ecx;
            cpu.eax = at(mem, cpu.ebp, 4)?;
            logic_flags(cpu, cpu.eax);
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = adjust(cpu, cpu.eax, 0x10);
            cpu.edi = stack(cpu, mem, 0xc)?;
            pair_island(cpu, mem, cpu.edi, cpu.ecx)?;
            let fixed = mem.u8(cpu.eax.wrapping_add(0x40))?;
            set_low(&mut cpu.ecx, fixed);
            logic8(cpu, fixed);
            if fixed != 0 {
                return pair_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = at(mem, cpu.eax, 0x44)?;
            cpu.eax = at(mem, cpu.ebx, 0x88)?;
            cpu.ecx = at(mem, cpu.ebx, 0x84)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ebx.wrapping_add(0x80);
            cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
            cmp(cpu, cpu.ecx, cpu.eax);
            let full = cpu.ecx == cpu.eax;
            if let Some(call) = grow_when_full(cpu, mem, full, 8, 0x30db30)? {
                return Ok(call);
            }
        }
        0x30db30 => cpu.esp = add(cpu, cpu.esp, 8),
        _ => {
            cpu.esp = add(cpu, cpu.esp, 8);
            return touch_island(cpu, mem);
        }
    }
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.edx = mem.u32(cpu.esi)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
    mem.set_u32(slot, cpu.eax)?;
    cpu.eax = at(mem, cpu.edi, 4)?;
    mem.set_u32(slot.wrapping_add(4), cpu.eax)?;
    let length = at(mem, cpu.esi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.esi.wrapping_add(4), length)?;
    cpu.ecx = at(mem, cpu.ebp, 0xc)?;
    cpu.esi = cpu.ebp.wrapping_add(8);
    cpu.eax = zero(cpu);
    logic_flags(cpu, cpu.ecx);
    if find(cpu, mem)? {
        return touched(cpu, mem);
    }
    cpu.ecx = at(mem, cpu.esi, 8)?;
    cpu.eax = at(mem, cpu.esi, 4)?;
    cpu.ecx = and(cpu, cpu.ecx, 0x7fff_ffff);
    cmp(cpu, cpu.eax, cpu.ecx);
    let full = cpu.eax == cpu.ecx;
    if let Some(call) = grow_when_full(cpu, mem, full, 4, 0x30db80)? {
        return Ok(call);
    }
    touch_island(cpu, mem)
}

/// Whether the island in `ebx` is already in the list at `esi`, whose first
/// `ecx` entries are searched.
fn find(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    if cpu.ecx as i32 <= 0 {
        return Ok(false);
    }
    cpu.edx = mem.u32(cpu.esi)?;
    loop {
        let entry = mem.u32(cpu.edx)?;
        cmp(cpu, entry, cpu.ebx);
        if entry == cpu.ebx {
            cmp(cpu, cpu.eax, u32::MAX);
            return Ok(cpu.eax != u32::MAX);
        }
        cpu.eax = cpu.eax.wrapping_add(1);
        cpu.edx = cpu.edx.wrapping_add(4);
        cmp(cpu, cpu.eax, cpu.ecx);
        if cpu.eax as i32 >= cpu.ecx as i32 {
            return Ok(false);
        }
    }
}

fn touch_island(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = at(mem, cpu.esi, 4)?;
    cpu.eax = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4)), cpu.ebx)?;
    let length = at(mem, cpu.esi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.esi.wrapping_add(4), length)?;
    touched(cpu, mem)
}

fn touched(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    pair_done(cpu, mem)
}

fn pair_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x30dba0`: record a removed broadphase pair and mark its island as
/// touched.
fn remove_collision_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30dba0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = at(mem, cpu.esi, 4)?;
            logic_flags(cpu, cpu.eax);
            cpu.edx = adjust(cpu, cpu.eax, 0x10);
            cpu.ecx = stack(cpu, mem, 8)?;
            pair_island(cpu, mem, cpu.ecx, cpu.edx)?;
            let fixed = mem.u8(cpu.eax.wrapping_add(0x40))?;
            set_low(&mut cpu.edx, fixed);
            logic8(cpu, fixed);
            if fixed != 0 {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            push(cpu, mem, cpu.edi)?;
            cpu.edi = at(mem, cpu.eax, 0x44)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            mem.call(cpu, 0x30dc30, 0x30dbdf)
        }
        0x30dbdf => {
            cpu.ecx = at(mem, cpu.esi, 0xc)?;
            cpu.esi = add(cpu, cpu.esi, 8);
            cpu.eax = zero(cpu);
            logic_flags(cpu, cpu.ecx);
            if find_touched(cpu, mem)? {
                return removed(cpu, mem);
            }
            cpu.eax = at(mem, cpu.esi, 8)?;
            cpu.ecx = at(mem, cpu.esi, 4)?;
            cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
            cmp(cpu, cpu.ecx, cpu.eax);
            let full = cpu.ecx == cpu.eax;
            if let Some(call) = grow_when_full(cpu, mem, full, 4, 0x30dc1a)? {
                return Ok(call);
            }
            remember_island(cpu, mem)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 8);
            remember_island(cpu, mem)
        }
    }
}

/// As [`find`], with the island in `edi`.
fn find_touched(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    if cpu.ecx as i32 <= 0 {
        return Ok(false);
    }
    cpu.edx = mem.u32(cpu.esi)?;
    loop {
        let entry = mem.u32(cpu.edx)?;
        cmp(cpu, entry, cpu.edi);
        if entry == cpu.edi {
            cmp(cpu, cpu.eax, u32::MAX);
            return Ok(cpu.eax != u32::MAX);
        }
        cpu.eax = cpu.eax.wrapping_add(1);
        cpu.edx = cpu.edx.wrapping_add(4);
        cmp(cpu, cpu.eax, cpu.ecx);
        if cpu.eax as i32 >= cpu.ecx as i32 {
            return Ok(false);
        }
    }
}

fn remember_island(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.edx = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)), cpu.edi)?;
    let length = at(mem, cpu.esi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.esi.wrapping_add(4), length)?;
    removed(cpu, mem)
}

fn removed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x30dc30`, an island in `ecx`, a pair on the stack: append it.
fn add_old_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30dc30 {
        cpu.eax = at(mem, cpu.ecx, 0x94)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_add(0x8c);
        cpu.ecx = at(mem, cpu.esi, 4)?;
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        cmp(cpu, cpu.ecx, cpu.eax);
        push(cpu, mem, cpu.edi)?;
        let full = cpu.ecx == cpu.eax;
        if let Some(call) = grow_when_full(cpu, mem, full, 8, 0x30dc52)? {
            return Ok(call);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.eax = stack(cpu, mem, 0xc)?;
    cpu.edi = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(cpu.esi)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
    mem.set_u32(slot, cpu.edi)?;
    cpu.eax = at(mem, cpu.eax, 4)?;
    mem.set_u32(slot.wrapping_add(4), cpu.eax)?;
    cpu.eax = at(mem, cpu.esi, 4)?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x30f340`, an entity on the stack: add it again with the world treating
/// it as fixed.
fn readd_as_fixed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30f340 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x10)?;
            cpu.esi = cpu.ecx;
            cpu.ebx = mem.u8(cpu.esi.wrapping_add(0x12c))? as i8 as u32;
            push(cpu, mem, cpu.edi)?;
            set_byte(mem, cpu.esi.wrapping_add(0x12c), 1)?;
            mem.call(cpu, 0x30c8e0, 0x30f35d)
        }
        0x30f35d => {
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x30df80, 0x30f365)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            set_byte(mem, cpu.esi.wrapping_add(0x12c), cpu.ebx as u8)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// `0x30f710`: take every entity of both island lists out of the broadphase
/// and add it back, then refilter the phantoms.
fn refilter_world(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30f710 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = at(mem, cpu.esi, 0xc)?;
            cpu.eax = zero(cpu);
            logic_flags(cpu, cpu.ecx);
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(cpu.esp.wrapping_add(0x10), 0)?;
            if cpu.ecx as i32 > 0 {
                return islands(cpu, mem, false);
            }
            second_list(cpu, mem)
        }
        0x30f743 | 0x30f79d => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x30df80, pc + 8)
        }
        0x30f74b | 0x30f7a5 => {
            let second = pc == 0x30f7a5;
            cpu.eax = at(mem, cpu.ebp, 0x44)?;
            set_byte(mem, cpu.eax.wrapping_add(0x28), 1)?;
            cpu.eax = at(mem, cpu.edi, 4)?;
            cpu.ebx = cpu.ebx.wrapping_add(1);
            cmp(cpu, cpu.ebx, cpu.eax);
            if (cpu.ebx as i32) < cpu.eax as i32 {
                return island_entity(cpu, mem, second);
            }
            cpu.eax = stack(cpu, mem, 0x10)?;
            if next_island(cpu, mem, second)? {
                return islands(cpu, mem, second);
            }
            if second {
                phantoms(cpu, mem)
            } else {
                second_list(cpu, mem)
            }
        }
        _ => {
            cpu.eax = at(mem, cpu.esi, 0x124)?;
            cpu.edi = cpu.edi.wrapping_add(1);
            cmp(cpu, cpu.edi, cpu.eax);
            if (cpu.edi as i32) < cpu.eax as i32 {
                return phantom(cpu, mem);
            }
            refiltered(cpu, mem)
        }
    }
}

/// From the head of an island list's loop to the next call or past it.
fn islands(cpu: &mut CpuAbi, mem: &mut Guest, second: bool) -> Step {
    loop {
        cpu.ecx = at(mem, cpu.esi, if second { 0x14 } else { 8 })?;
        cpu.edi = at(mem, cpu.ecx, cpu.eax.wrapping_mul(4))?;
        cpu.ecx = at(mem, cpu.edi, 0x40)?;
        cpu.edi = cpu.edi.wrapping_add(0x3c);
        cpu.ebx = zero(cpu);
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            return island_entity(cpu, mem, second);
        }
        if !next_island(cpu, mem, second)? {
            break;
        }
    }
    if second {
        phantoms(cpu, mem)
    } else {
        second_list(cpu, mem)
    }
}

fn island_entity(cpu: &mut CpuAbi, mem: &mut Guest, second: bool) -> Step {
    cpu.edx = mem.u32(cpu.edi)?;
    cpu.ebp = at(mem, cpu.edx, cpu.ebx.wrapping_mul(4))?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x30e140, if second { 0x30f79d } else { 0x30f743 })
}

fn next_island(cpu: &mut CpuAbi, mem: &mut Guest, second: bool) -> Result<bool, GuestFault> {
    cpu.ecx = at(mem, cpu.esi, if second { 0x18 } else { 0xc })?;
    cpu.eax = cpu.eax.wrapping_add(1);
    cmp(cpu, cpu.eax, cpu.ecx);
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    Ok((cpu.eax as i32) < cpu.ecx as i32)
}

fn second_list(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.esi, 0x18)?;
    cpu.eax = zero(cpu);
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.esp.wrapping_add(0x10), 0)?;
    if cpu.ecx as i32 > 0 {
        return islands(cpu, mem, true);
    }
    phantoms(cpu, mem)
}

fn phantoms(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = at(mem, cpu.esi, 0x124)?;
    cpu.edi = zero(cpu);
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        return phantom(cpu, mem);
    }
    refiltered(cpu, mem)
}

fn phantom(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = cpu.esp;
    set_byte(mem, cpu.eax, 1)?;
    cpu.ecx = at(mem, cpu.esi, 0x120)?;
    cpu.edx = at(mem, cpu.ecx, cpu.edi.wrapping_mul(4))?;
    cpu.eax = cpu.ecx.wrapping_add(cpu.edi.wrapping_mul(4));
    push(cpu, mem, cpu.edx)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x30dce0, 0x30f7ea)
}

fn refiltered(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x30f8d0`, a result byte and an entity on the stack: queue the removal
/// while the world is locked, else remove it now.
fn remove_without_callbacks(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30f8d0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let locked = mem.u8(cpu.esi.wrapping_add(0x12c))?;
            cmp8(cpu, locked, 1);
            if locked == 1 {
                cpu.eax = at(mem, cpu.esi, 0xf8)?;
                cpu.ecx = at(mem, cpu.esi, 0xf4)?;
                cpu.esi = add(cpu, cpu.esi, 0xf0);
                cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
                cmp(cpu, cpu.ecx, cpu.eax);
                let full = cpu.ecx == cpu.eax;
                if let Some(call) = grow_when_full(cpu, mem, full, 4, 0x30f8ff)? {
                    return Ok(call);
                }
                return queue_removal(cpu, mem);
            }
            cpu.eax = at(mem, cpu.esi, 0x24)?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                cpu.ecx = cpu.esi;
                return mem.call(cpu, 0x30f6b0, 0x30f92e);
            }
            leave_broadphase(cpu, mem)
        }
        0x30f8ff => {
            cpu.esp = add(cpu, cpu.esp, 8);
            queue_removal(cpu, mem)
        }
        0x30f92e => leave_broadphase(cpu, mem),
        0x30f93b => {
            cpu.ecx = cpu.edi;
            mem.call(cpu, 0x30d320, 0x30f942)
        }
        0x30f942 => {
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x30e2c0, 0x30f94a)
        }
        _ => {
            cpu.eax = stack(cpu, mem, 0xc)?;
            cpu.edi = pop(cpu, mem)?;
            set_byte(mem, cpu.eax, 1)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 8)
        }
    }
}

fn leave_broadphase(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x30e140, 0x30f93b)
}

fn queue_removal(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.eax = stack(cpu, mem, 0xc)?;
    mem.set_u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)), cpu.eax)?;
    let length = at(mem, cpu.esi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.esi.wrapping_add(4), length)?;
    inc_half(cpu, mem, cpu.eax.wrapping_add(6))?;
    cpu.eax = stack(cpu, mem, 8)?;
    set_byte(mem, cpu.eax, 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x30fb40`, an entity and an output array on the stack: collect and drop
/// the agents it shares with the fixed island, then remove it.
fn remove_dynamic_to_fixed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30fb40 => {
            cpu.esp = cpu.esp.wrapping_sub(0x14);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebp = cpu.ecx;
            cpu.ebx = at(mem, cpu.ebp, 0x2c)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x2c)?;
            cpu.esi = zero(cpu);
            cpu.ebx = add(cpu, cpu.ebx, 0x58);
            mem.set_u32(cpu.edi.wrapping_add(4), 0)?;
            let count = at(mem, cpu.ebx, 4)?;
            cmp(cpu, count, 0);
            mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ebp)?;
            if count as i32 <= 0 {
                return fixed_remove(cpu, mem);
            }
            agents(cpu, mem)
        }
        0x30fb97 => {
            cpu.eax = stack(cpu, mem, 0x34)?;
            cpu.esp = add(cpu, cpu.esp, 8);
            collect_agent(cpu, mem)
        }
        0x30fbba => {
            cpu.ecx = at(mem, cpu.ebp, 0x2c)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            cpu.eax = cpu.esp.wrapping_add(0x14);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.eax = at(mem, cpu.eax, cpu.esi.wrapping_mul(4))?;
            push(cpu, mem, cpu.eax)?;
            let method = at(mem, cpu.edx, 0xc)?;
            mem.call(cpu, method, 0x30fbcd)
        }
        0x30fbcd => {
            drop_agent(cpu, mem)?;
            if next_agent(cpu, mem)? {
                agents(cpu, mem)
            } else {
                fixed_remove(cpu, mem)
            }
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x14);
            mem.ret(cpu, 8)
        }
    }
}

/// From the head of the agent loop to the next call.
fn agents(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = mem.u32(cpu.ebx)?;
        cpu.ecx = at(mem, cpu.eax, cpu.esi.wrapping_mul(4))?;
        cpu.edx = stack(cpu, mem, 0x28)?;
        let first = at(mem, cpu.ecx, 0xc)?;
        cmp(cpu, first, cpu.edx);
        cpu.eax = cpu.eax.wrapping_add(cpu.esi.wrapping_mul(4));
        mem.set_u32(cpu.esp.wrapping_add(0x2c), cpu.eax)?;
        let mut ours = first == cpu.edx;
        if !ours {
            let second = at(mem, cpu.ecx, 0x10)?;
            cmp(cpu, second, cpu.edx);
            ours = second == cpu.edx;
        }
        if ours {
            cpu.ecx = at(mem, cpu.edi, 8)?;
            cpu.edx = at(mem, cpu.edi, 4)?;
            cpu.ecx = and(cpu, cpu.ecx, 0x7fff_ffff);
            cmp(cpu, cpu.edx, cpu.ecx);
            if cpu.edx == cpu.ecx {
                push(cpu, mem, 4)?;
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, ARRAY_GROW, 0x30fb97);
            }
            return collect_agent(cpu, mem);
        }
        if !next_agent(cpu, mem)? {
            return fixed_remove(cpu, mem);
        }
    }
}

fn collect_agent(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.edx = at(mem, cpu.edi, 4)?;
    cpu.ecx = mem.u32(cpu.edi)?;
    mem.set_u32(cpu.ecx.wrapping_add(cpu.edx.wrapping_mul(4)), cpu.eax)?;
    let length = at(mem, cpu.edi, 4)?;
    let length = inc(cpu, length);
    mem.set_u32(cpu.edi.wrapping_add(4), length)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.ecx = at(mem, cpu.ecx, cpu.esi.wrapping_mul(4))?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = cpu.esp.wrapping_add(0x14);
    push(cpu, mem, cpu.eax)?;
    let method = at(mem, cpu.edx, 0x28)?;
    mem.call(cpu, method, 0x30fbba)
}

/// Close up the island's agent array over entry `esi`.
fn drop_agent(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = at(mem, cpu.ebp, 0x2c)?;
    cpu.ecx = at(mem, cpu.eax, 0x5c)?;
    cpu.eax = add(cpu, cpu.eax, 0x58);
    cpu.ecx = dec(cpu, cpu.ecx);
    cpu.edx = cpu.ecx;
    cmp(cpu, cpu.esi, cpu.edx);
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx)?;
    cpu.ecx = cpu.esi;
    if (cpu.esi as i32) < cpu.edx as i32 {
        loop {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ebp = at(mem, cpu.edx, cpu.ecx.wrapping_mul(4).wrapping_add(4))?;
            cpu.edx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
            mem.set_u32(cpu.edx, cpu.ebp)?;
            cpu.edx = at(mem, cpu.eax, 4)?;
            cpu.ecx = cpu.ecx.wrapping_add(1);
            cmp(cpu, cpu.ecx, cpu.edx);
            if cpu.ecx as i32 >= cpu.edx as i32 {
                break;
            }
        }
        cpu.ebp = stack(cpu, mem, 0x10)?;
    }
    cpu.esi = dec(cpu, cpu.esi);
    Ok(())
}

fn next_agent(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = at(mem, cpu.ebx, 4)?;
    cpu.esi = cpu.esi.wrapping_add(1);
    cmp(cpu, cpu.esi, cpu.eax);
    Ok((cpu.esi as i32) < cpu.eax as i32)
}

fn fixed_remove(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x28)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.esp.wrapping_add(0x2c);
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = cpu.ebp;
    mem.call(cpu, 0x30f8d0, 0x30fc17)
}

/// `0x310900`, a filter and a flag on the stack: install the filter (or a
/// new default one) and refilter if asked.
fn set_collision_filter(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x310900 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 8)?;
            logic_flags(cpu, cpu.ebx);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if cpu.ebx == 0 {
                cpu.ecx = mem.u32(MEMORY)?;
                cpu.eax = mem.u32(cpu.ecx)?;
                push(cpu, mem, 0x22)?;
                push(cpu, mem, 0x18)?;
                let allocate = at(mem, cpu.eax, 0x10)?;
                return mem.call(cpu, allocate, 0x31091b);
            }
            inc_half(cpu, mem, cpu.ebx.wrapping_add(6))?;
        }
        0x31091b => {
            cpu.ecx = cpu.eax;
            set_half(mem, cpu.eax.wrapping_add(4), 0x18)?;
            return mem.call(cpu, 0x30d1b0, 0x310928);
        }
        0x310928 => cpu.ebx = cpu.eax,
        0x310948 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            let kept = cpu.eax as u8;
            logic8(cpu, kept);
            if kept == 0 {
                cpu.edx = mem.u32(cpu.esi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.esi;
                let method = mem.u32(cpu.edx)?;
                return mem.call(cpu, method, 0x31095f);
            }
            set_half(mem, cpu.esi.wrapping_add(6), 1)?;
            return filter_installed(cpu, mem);
        }
        0x31095f => return filter_installed(cpu, mem),
        _ => return filter_done(cpu, mem),
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = at(mem, cpu.edi, 0xd0)?;
    if drop_reference(cpu, mem, cpu.esi)? {
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, RELEASE_REFERENCE, 0x310948);
    }
    filter_installed(cpu, mem)
}

fn filter_installed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.ebx);
    mem.set_u32(cpu.edi.wrapping_add(0xd0), cpu.ebx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = if cpu.ebx == 0 {
        zero(cpu)
    } else {
        add(cpu, cpu.ebx, 0xc)
    };
    cpu.eax = at(mem, cpu.edi, 0xcc)?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.ebx)?;
    cpu.eax = at(mem, cpu.edi, 0xd0)?;
    logic_flags(cpu, cpu.eax);
    cpu.eax = if cpu.eax == 0 {
        zero(cpu)
    } else {
        add(cpu, cpu.eax, 0xc)
    };
    mem.set_u32(cpu.edi.wrapping_add(0x144), cpu.eax)?;
    let refilter = mem.u8(cpu.esp.wrapping_add(0x10))?;
    set_low(&mut cpu.eax, refilter);
    logic8(cpu, refilter);
    if refilter != 0 {
        cpu.ecx = cpu.edi;
        return mem.call(cpu, 0x30f710, 0x3109a0);
    }
    filter_done(cpu, mem)
}

fn filter_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// The classes `0x3109b0` tries in turn: the class record, the register that
/// holds the result's address, the resume points after the test and after
/// the add, and the add itself.
const CLASSES: [(u32, usize, u32, u32, u32); 4] = [
    (0x480608, 0, 0x3109c8, 0x3109d5, 0x30f2d0),
    (0x480af0, 1, 0x3109e9, 0x3109f6, 0x30e4b0),
    (0x480b90, 2, 0x310a0a, 0x310a17, 0x30d2b0),
    (0x480b68, 0, 0x310a2b, 0x310a38, 0x30e3b0),
];

/// Ask whether the object on the stack is of the class at `record`.
fn ask_class(cpu: &mut CpuAbi, mem: &mut Guest, record: u32, register: usize, resume: u32) -> Step {
    let out = cpu.esp.wrapping_add(0x10);
    match register {
        0 => cpu.eax = out,
        1 => cpu.ecx = out,
        _ => cpu.edx = out,
    }
    push(cpu, mem, out)?;
    cpu.ecx = record;
    mem.call(cpu, IS_CLASS, resume)
}

/// `0x3109b0`, an object on the stack: add it by its class.
fn add_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x3109b0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = stack(cpu, mem, 8)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.esi)?;
        cpu.eax = cpu.esp.wrapping_add(0x10);
        cpu.edi = cpu.ecx;
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = CLASSES[0].0;
        return mem.call(cpu, IS_CLASS, CLASSES[0].2);
    }
    if let Some(index) = CLASSES.iter().position(|c| c.2 == pc) {
        let (.., added, add_it) = CLASSES[index];
        let is = mem.u8(cpu.eax)?;
        cmp8(cpu, is, 0);
        push(cpu, mem, cpu.esi)?;
        if is != 0 {
            cpu.ecx = cpu.edi;
            return mem.call(cpu, add_it, added);
        }
        let (record, register, asked) = match CLASSES.get(index + 1) {
            Some(&(record, register, asked, ..)) => (record, register, asked),
            None => (0x48057c, 1, 0x310a4c),
        };
        return ask_class(cpu, mem, record, register, asked);
    }
    if pc == 0x310a4c {
        let is = mem.u8(cpu.eax)?;
        cmp8(cpu, is, 0);
        if is != 0 {
            // A collision filter: install it and refilter.
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.esp;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.edi;
            set_byte(mem, cpu.eax, 1)?;
            return mem.call(cpu, 0x310900, 0x310a5f);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown Havok world method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok world method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok world method bytes at {entry:#x}"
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
