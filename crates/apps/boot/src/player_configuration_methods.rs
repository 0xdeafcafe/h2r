//! The player configuration cache (sorted records of `0x68` bytes threaded on
//! an access chain and an update chain, their lookup, insertion and stat
//! transfer requests) and the player profile's fields: defaults, colour,
//! highest solo level, lookup and storage forwarding. Each routine runs from
//! its entry, or a return to it, up to the next call, leaving retail's
//! registers, flags, stack and memory.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, imul, pop, push};

pub(crate) const FEATURE: &str = "host:player_configuration";
pub(crate) const NAME: &str = "Player configuration";

// The cache: eight header dwords, then `0x15e` records.
const COUNT: u32 = 0x4c_f978;
const RECORDS: u32 = 0x4c_f98c;
const RECORD_SIZE: u32 = 0x68;
const CAPACITY: u32 = 0x15e;
/// Set when the cache wants saving.
const DIRTY: u32 = 0x51_055c;

const NONE: u32 = u32::MAX;
/// System time units per second.
const SECOND: u32 = 0xd693_a400;

// Callees named more than once.
const EXTRACT: u32 = 0x07_f8b0;
const SAVE_CACHE: u32 = 0x07_fb50;
const FIND: u32 = 0x07_fc80;
const UNLINK_ACCESS: u32 = 0x07_fd10;
const UNLINK_UPDATE: u32 = 0x07_fd80;
const TOUCH_ACCESS: u32 = 0x07_fdf0;
const TOUCH_UPDATE: u32 = 0x07_fe40;
const INSERT: u32 = 0x07_fe90;
const RETRIEVE: u32 = 0x08_0330;
const UPDATE_RECENT: u32 = 0x08_0490;
const DEFAULT_PROFILE: u32 = 0x1a_07b0;
const READ_PROFILE: u32 = 0x1a_0850;
const STACK_PROBE: u32 = 0x32_0560;
const SYSTEM_TIME: u32 = 0x33_03f3;
const DIVIDE: u32 = 0x32_0d00;
const COPY_NAME: u32 = 0x32_07ed;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The addresses its calls return to.
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

/// Every callee with the bytes of arguments it pops. The stack probe moves ESP
/// itself.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (EXTRACT, 4), (SAVE_CACHE, 0), (FIND, 8), (UNLINK_ACCESS, 0), (UNLINK_UPDATE, 0),
    (TOUCH_ACCESS, 0), (TOUCH_UPDATE, 0), (INSERT, 12), (RETRIEVE, 8), (UPDATE_RECENT, 8),
    (0x15_3750, 0), (0x15_37f0, 0), (0x19_c1f0, 4), (DEFAULT_PROFILE, 4), (READ_PROFILE, 4),
    (0x21_5900, 20), (0x21_5b50, 0), (0x21_5c00, 8), (0x21_5e60, 4), (0x21_61d0, 4),
    (0x21_6240, 4), (0x21_73d0, 12), (STACK_PROBE, 0), (COPY_NAME, 0), (DIVIDE, 16),
    (0x32_0e4c, 0), (0x33_14b0, 0), (SYSTEM_TIME, 4),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(EXTRACT, 118, 0xc549_8768_d7ba_0ad5, &[], extract),
    method(0x07_f930, 258, 0xd63e_6cb3_9f6a_45da, &[], clear),
    method(FIND, 133, 0x1240_d2a9_7f7a_d769, &[], find),
    method(UNLINK_ACCESS, 103, 0xda1c_1cca_7ba5_f476, &[], unlink_access),
    method(UNLINK_UPDATE, 103, 0x7a34_900e_5349_53be, &[], unlink_update),
    method(TOUCH_ACCESS, 69, 0xf5d8_fd62_b798_bddb, &[0x07_fdff], touch_access),
    method(TOUCH_UPDATE, 69, 0x8bd9_9d21_e32f_b01f, &[0x07_fe4f], touch_update),
    method(INSERT, 1171, 0xdfff_8abb_45b9_b62e, &[0x07_febf, 0x07_fec6, 0x08_023c, 0x08_0251], insert),
    method(RETRIEVE, 95, 0xc03f_906e_73b3_79aa, &[0x08_033e, 0x08_0372], retrieve),
    method(0x08_0390, 167, 0x91aa_ce7c_4e22_093d, &[0x08_03ab, 0x08_03c1, 0x08_03ec, 0x08_0402], age),
    method(0x08_0440, 75, 0xbf7a_6b4e_f1e1_a09d, &[0x08_0458, 0x08_0468, 0x08_0485], get_player_data),
    method(UPDATE_RECENT, 306, 0x018b_1295_3bdb_c83c, &[0x08_04b2, 0x08_04c5, 0x08_04e9, 0x08_0526, 0x08_053b, 0x08_05a2], update_recent),
    method(0x08_05d0, 16, 0x2b96_ef99_bd66_35da, &[0x08_05df], update_recent_player),
    method(0x08_05e0, 127, 0xb9f7_ceca_2f77_bf2d, &[], next_recent),
    method(0x08_0940, 352, 0x7d62_ace7_f0cc_d4c9, &[], download_requests),
    method(0x08_0aa0, 327, 0xc124_9e12_a8c2_4420, &[0x08_0ae2, 0x08_0b78, 0x08_0bb1, 0x08_0bc6], downloaded),
    method(0x08_0bf0, 382, 0xa21c_aabe_2e62_8d38, &[], upload_requests),
    method(0x08_0d70, 108, 0x3e37_69ea_afbb_f50d, &[0x08_0d9d], uploaded),
    method(0x08_0de0, 47, 0xcf0e_fca6_81c8_c2e1, &[], appearance),
    method(0x1a_03a0, 413, 0xe5a8_924f_7f9d_bddf, &[0x1a_03b8, 0x1a_03d1, 0x1a_04df, 0x1a_0516, 0x1a_0521], new_profile),
    method(0x1a_0540, 27, 0xf9e0_fb89_e485_88df, &[0x1a_054f, 0x1a_0559], get_profile),
    method(0x1a_0560, 250, 0x30f3_871d_ba11_6c47, &[0x1a_056a, 0x1a_05b3, 0x1a_05d0, 0x1a_05de, 0x1a_0613, 0x1a_061d, 0x1a_064e], get_by_name),
    method(0x1a_0660, 28, 0x018f_8dc3_59be_021d, &[0x1a_0676], save_blocking),
    method(0x1a_0680, 29, 0x2314_76ee_7562_5501, &[0x1a_0697], save_nonblocking),
    method(0x1a_06a0, 79, 0xfe4b_629f_3e64_6156, &[], colour),
    method(0x1a_06f0, 82, 0x4205_5603_5ba8_7912, &[0x1a_0720], highest_level),
    method(0x1a_0750, 81, 0xfe5a_86d5_7337_4e7b, &[], initialize_default),
    method(DEFAULT_PROFILE, 151, 0xd34c_6e69_2a3d_4732, &[0x1a_07cc], build_default),
    method(READ_PROFILE, 114, 0x1151_1774_c717_ae4c, &[0x1a_086d, 0x1a_08a4], read_profile),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Fault<u32> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Fault<u16> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Fault<u8> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Fault {
    m.write(at(base, offset), value.to_le_bytes())
}

fn put8(m: &mut Guest, base: u32, offset: u32, value: u8) -> Fault {
    m.set_u8(at(base, offset), value)
}

fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

fn stride(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & 0x400 == 0 {
        width
    } else {
        width.wrapping_neg()
    }
}

/// `rep movsd`.
fn movs(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = stride(c, 4);
    while c.ecx != 0 {
        let word = m.u32(c.esi)?;
        m.set_u32(c.edi, word)?;
        c.esi = at(c.esi, step);
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

/// `rep stosd`.
fn stos(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = stride(c, 4);
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

/// Spends one of `links` at `at`. A walk retail never leaves faults instead of
/// hanging the host.
fn follow(links: &mut std::ops::Range<u32>, at: u32) -> Fault {
    links.next().map(drop).ok_or(GuestFault {
        addr: at,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

// Flags.

const CF: u32 = 1;
const ZF: u32 = 0x40;
const OF: u32 = 0x800;

fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(c, value);
    value.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    let carry = c.eflags & CF;
    let defined = c.eflags_defined & CF;
    let result = sub(c, value, 1);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
    result
}

/// `shr` or `sar` by more than one bit; `result` is the shifted value.
fn shifted_right(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic(c, result);
    c.eflags |= value >> (count - 1) & 1;
    c.eflags_defined &= !OF;
    result
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, value >> count, count)
}

/// `sar value, 1`.
fn halve(c: &mut CpuAbi, value: u32) -> u32 {
    let result = logic(c, ((value as i32) >> 1) as u32);
    c.eflags |= value & 1;
    result
}

/// `imul` then `add`: a record's address.
fn record(c: &mut CpuAbi, index: u32) -> u32 {
    let offset = imul(c, index, RECORD_SIZE);
    add(c, offset, RECORDS)
}

// The cache's records.

/// `0x7f8b0(previous)`: the record at EDX for the identifier at ECX and the
/// configuration at EAX.
fn extract(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    c.ebx = c.eax;
    push(c, m, c.ebp)?;
    c.eax = logic(c, 0);
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    push(c, m, c.edi)?;
    c.ecx = 0x16;
    c.edi = c.edx;
    stos(c, m)?;
    c.ecx = get(m, c.esi, 0)?;
    c.ebp = get(m, c.esp, 0x14)?;
    c.eax = c.edx;
    put(m, c.eax, 0, c.ecx)?;
    c.ecx = get(m, c.esi, 4)?;
    put(m, c.eax, 4, c.ecx)?;
    c.ecx = get(m, c.esi, 8)?;
    put(m, c.eax, 8, c.ecx)?;
    c.esi = c.ebx;
    c.edi = at(c.edx, 0xc);
    c.ecx = 0x10;
    movs(c, m)?;
    c.eax = get(m, c.ebx, 0x40)?;
    put(m, c.edx, 0x4c, c.eax)?;
    for offset in [0, 1, 2, 3] {
        let value = get8(m, c.ebx, 0x44 + offset)?;
        // Retail alternates CL and AL.
        low8(
            if offset & 1 == 0 {
                &mut c.ecx
            } else {
                &mut c.eax
            },
            value,
        );
        put8(m, c.edx, 0x50 + offset, value)?;
    }
    let mut model = get8(m, c.ebx, 0x7f)?;
    low8(&mut c.ebx, model);
    cmp8(c, model, 0xff);
    if model == 0xff {
        logic(c, c.ebp);
        if c.ebp != 0 {
            model = get8(m, c.ebp, 0x56)?;
            low8(&mut c.ecx, model);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    put8(m, c.edx, 0x56, model)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x7f930`: empties the cache.
fn clear(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    c.ebp = c.esp;
    c.esp = logic(c, c.esp & 0xffff_fff8);
    c.esp = sub(c, c.esp, 0xa0);
    push(c, m, c.ebx)?;
    c.eax = logic(c, 0);
    push(c, m, c.ebp)?;
    m.set_u32(0x4c_f974, c.eax)?;
    m.set_u32(COUNT, c.eax)?;
    c.eax = logic(c, NONE);
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    m.set_u32(0x4c_f970, 8)?;
    for head in [0x4c_f980, 0x4c_f97c, 0x4c_f984, 0x4c_f988] {
        m.set_u32(head, c.eax)?;
    }
    c.edx = RECORDS + 0x4c;
    loop {
        // A blank identifier and configuration, built on the stack.
        c.eax = logic(c, 0);
        for offset in [0x10, 0x14, 0x18] {
            put(m, c.esp, offset, c.eax)?;
        }
        c.ecx = 0x24;
        c.edi = at(c.esp, 0x1c);
        stos(c, m)?;
        c.ecx = logic(c, 0);
        c.ebp = c.ecx;
        c.ebx = c.ecx;
        put(m, c.esp, 0x64, c.ecx)?;
        put(m, c.esp, 0x68, c.ecx)?;
        put(m, c.esp, 0x8c, c.eax)?;
        put(m, c.esp, 0x90, c.eax)?;
        c.esi = at(c.edx, 0x4c_u32.wrapping_neg());
        c.edi = c.esi;
        put(m, c.esp, 0x94, c.eax)?;
        c.ecx = 0x16;
        stos(c, m)?;
        c.ecx = get(m, c.esp, 0x10)?;
        c.eax = get(m, c.esp, 0x14)?;
        put(m, c.esi, 0, c.ecx)?;
        c.ecx = get(m, c.esp, 0x18)?;
        put(m, c.esi, 4, c.eax)?;
        put(m, c.esi, 8, c.ecx)?;
        c.edi = at(c.edx, 0x40_u32.wrapping_neg());
        c.ecx = 0x10;
        c.esi = at(c.esp, 0x1c);
        put(m, c.esp, 0x5c, c.ebp)?;
        put(m, c.esp, 0x60, c.ebx)?;
        movs(c, m)?;
        put(m, c.edx, 0, c.ebp)?;
        put8(m, c.edx, 4, c.ebx as u8)?;
        put8(m, c.edx, 5, (c.ebx >> 8) as u8)?;
        c.eax = c.ebx;
        c.eax = shr(c, c.eax, 0x10);
        put8(m, c.edx, 6, c.eax as u8)?;
        put8(m, c.edx, 0xa, 0xff)?;
        c.eax = logic(c, NONE);
        c.ecx = c.ebx;
        c.ecx = shr(c, c.ecx, 0x18);
        put8(m, c.edx, 7, c.ecx as u8)?;
        for offset in [0x10, 0xc, 0x12, 0xe] {
            put16(m, c.edx, offset, c.eax as u16)?;
        }
        c.eax = logic(c, 0);
        put(m, c.edx, 0x14, c.eax)?;
        put(m, c.edx, 0x18, c.eax)?;
        c.edx = add(c, c.edx, RECORD_SIZE);
        cmp(c, c.edx, RECORDS + CAPACITY * RECORD_SIZE + 0x4c);
        if c.edx as i32 >= (RECORDS + CAPACITY * RECORD_SIZE + 0x4c) as i32 {
            break;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    // Retail uses MOV ESP, EBP followed by a separate, faultable POP.
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x7fc80(identifier, position)`: the record holding the identifier, or -1
/// and the position it belongs at. A binary search.
fn find(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 8);
    c.eax = m.u32(COUNT)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.edx = logic(c, 0);
    c.ebp = logic(c, 0);
    push(c, m, c.esi)?;
    c.eax = dec(c, c.eax);
    push(c, m, c.edi)?;
    put(m, c.esp, 0x14, NONE)?;
    let mut last = 0;
    low8(&mut c.ecx, last);
    test8(c, 0);
    let mut links = 0..0x1_0000;
    loop {
        follow(&mut links, 0x07_fca1)?;
        test8(c, last);
        if last != 0 {
            break;
        }
        cmp(c, c.ebp, c.eax);
        if c.ebp as i32 > c.eax as i32 {
            break;
        }
        c.esi = get(m, c.esp, 0x1c)?;
        put8(m, c.esp, 0x13, u8::from(c.ebp == c.eax))?;
        c.edx = at(c.eax, c.ebp);
        c.edx = halve(c, c.edx);
        c.edi = c.edx;
        c.edi = record(c, c.edi);
        c.ecx = 0xc;
        c.ebx = logic(c, 0);
        let mut order = None;
        let step = stride(c, 1);
        while c.ecx != 0 {
            let (a, b) = (get8(m, c.esi, 0)?, get8(m, c.edi, 0)?);
            cmp8(c, a, b);
            c.esi = at(c.esi, step);
            c.edi = at(c.edi, step);
            c.ecx -= 1;
            if a != b {
                order = Some(a < b);
                break;
            }
        }
        if let Some(less) = order {
            // `sbb ebx, ebx; sbb ebx, -1`.
            c.ebx = if less { NONE } else { 1 };
        }
        logic(c, c.ebx);
        if c.ebx == 0 {
            put(m, c.esp, 0x14, c.edx)?;
        } else if (c.ebx as i32) < 0 {
            c.eax = at(c.edx, NONE);
        } else {
            c.edx = inc(c, c.edx);
            c.ebp = c.edx;
        }
        let found = get(m, c.esp, 0x14)?;
        cmp(c, found, NONE);
        if found != NONE {
            break;
        }
        last = get8(m, c.esp, 0x13)?;
        low8(&mut c.ecx, last);
    }
    c.eax = get(m, c.esp, 0x20)?;
    logic(c, c.eax);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    if c.eax != 0 {
        put(m, c.eax, 0, c.edx)?;
    }
    c.eax = get(m, c.esp, 4)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

/// One of the two lists threaded through the records by word indices.
struct Chain {
    previous: u32,
    next: u32,
    head: u32,
    tail: u32,
}

const ACCESS: Chain = Chain {
    previous: 0x5c,
    next: 0x5e,
    head: 0x4c_f97c,
    tail: 0x4c_f980,
};
const UPDATE: Chain = Chain {
    previous: 0x58,
    next: 0x5a,
    head: 0x4c_f984,
    tail: 0x4c_f988,
};

/// Takes record EDX out of `chain`.
fn unlink(chain: &Chain, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.edx;
    c.eax = record(c, c.eax);
    let previous = get16(m, c.eax, chain.previous)?;
    low16(&mut c.ecx, previous);
    cmp16(c, previous, 0xffff);
    push(c, m, c.esi)?;
    if previous != 0xffff {
        let next = get16(m, c.eax, chain.next)?;
        low16(&mut c.esi, next);
        c.ecx = sx(previous);
        c.ecx = imul(c, c.ecx, RECORD_SIZE);
        put16(m, c.ecx, RECORDS + chain.next, next)?;
    }
    let next = get16(m, c.eax, chain.next)?;
    low16(&mut c.ecx, next);
    cmp16(c, next, 0xffff);
    if next != 0xffff {
        let previous = get16(m, c.eax, chain.previous)?;
        low16(&mut c.esi, previous);
        c.ecx = sx(next);
        c.ecx = imul(c, c.ecx, RECORD_SIZE);
        put16(m, c.ecx, RECORDS + chain.previous, previous)?;
    }
    let head = m.u32(chain.head)?;
    cmp(c, head, c.edx);
    c.esi = pop(c, m)?;
    if head == c.edx {
        c.ecx = sx(get16(m, c.eax, chain.next)?);
        m.set_u32(chain.head, c.ecx)?;
    }
    let tail = m.u32(chain.tail)?;
    cmp(c, tail, c.edx);
    if tail == c.edx {
        c.edx = sx(get16(m, c.eax, chain.previous)?);
        m.set_u32(chain.tail, c.edx)?;
    }
    m.ret(c, 0)
}

fn unlink_access(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    unlink(&ACCESS, c, m)
}

fn unlink_update(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    unlink(&UPDATE, c, m)
}

/// Puts record ESI, just unlinked, at the head of `chain`.
fn relink(chain: &Chain, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(chain.head)?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.eax = imul(c, c.eax, RECORD_SIZE);
        put16(m, c.eax, RECORDS + chain.previous, c.esi as u16)?;
    }
    c.eax = c.esi;
    c.eax = record(c, c.eax);
    put16(m, c.eax, chain.previous, 0xffff)?;
    let head = get16(m, chain.head, 0)?;
    low16(&mut c.ecx, head);
    put16(m, c.eax, chain.next, head)?;
    m.set_u32(chain.head, c.esi)?;
    m.ret(c, 0)
}

fn touch(
    chain: &Chain,
    unlinker: u32,
    resume: u32,
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Step {
    if pc == resume {
        return relink(chain, c, m);
    }
    let head = m.u32(chain.head)?;
    cmp(c, head, c.esi);
    if head == c.esi {
        return m.ret(c, 0);
    }
    c.edx = c.esi;
    m.call(c, unlinker, resume)
}

/// `0x7fdf0`: moves record ESI to the head of the access chain.
fn touch_access(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    touch(&ACCESS, UNLINK_ACCESS, 0x07_fdff, pc, c, m)
}

/// `0x7fe40`: moves record ESI to the head of the update chain.
fn touch_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    touch(&UPDATE, UNLINK_UPDATE, 0x07_fe4f, pc, c, m)
}

/// `0x7fe90(identifier, position, configuration)`: inserts a record at the
/// sorted position, evicting the least recently used one of a full cache.
fn insert(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x07_febf => {
            c.edx = c.esi;
            m.call(c, UNLINK_UPDATE, 0x07_fec6)
        }
        0x07_fec6 => {
            c.eax = m.u32(COUNT)?;
            insert_make_room(c, m)
        }
        0x08_023c => {
            c.eax = get(m, c.esp, 0x14)?;
            c.ecx = get(m, c.esp, 0x10)?;
            let words = [c.esi, SECOND, c.eax, c.ecx];
            call(c, m, &words, DIVIDE, 0x08_0251)
        }
        0x08_0251 => insert_fill(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0xc);
            c.eax = m.u32(COUNT)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = logic(c, NONE);
            cmp(c, c.eax, CAPACITY);
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 0x24)?;
            put(m, c.esp, 0x18, c.esi)?;
            if c.eax != CAPACITY {
                return insert_make_room(c, m);
            }
            c.edx = m.u32(ACCESS.tail)?;
            c.esi = c.edx;
            put(m, c.esp, 0x18, c.esi)?;
            m.call(c, UNLINK_ACCESS, 0x07_febf)
        }
    }
}

/// Shifts the records between the freed slot and the wanted one, and renumbers
/// the chains' indices to match.
fn insert_make_room(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.ebx, 0);
    test8(c, 0);
    cmp(c, c.esi, NONE);
    let mut down = false;
    let shift = if c.esi != NONE {
        cmp(c, c.esi, c.edi);
        c.edx = if c.esi as i32 <= c.edi as i32 {
            c.esi
        } else {
            c.edi
        };
        let above = c.esi as i32 > c.edi as i32;
        c.ecx = if above { c.esi } else { c.edi };
        cmp(c, c.esi, c.edi);
        put(m, c.esp, 0x10, c.ecx)?;
        if above {
            low8(&mut c.ebx, 0);
            test8(c, 0);
        } else if c.esi != c.edi {
            c.ecx = dec(c, c.ecx);
            c.edi = dec(c, c.edi);
            low8(&mut c.ebx, 1);
            down = true;
            put(m, c.esp, 0x10, c.ecx)?;
            put(m, c.esp, 0x24, c.edi)?;
        }
        true
    } else {
        cmp(c, c.edi, c.eax);
        let inside = (c.edi as i32) < c.eax as i32;
        if inside {
            c.ecx = c.eax;
            c.edx = c.edi;
            put(m, c.esp, 0x10, c.ecx)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
        }
        inside
    };
    if shift {
        cmp(c, c.ecx, c.edx);
    }
    if !shift || c.ecx as i32 <= c.edx as i32 {
        c.ecx = m.u32(ACCESS.head)?;
        return insert_stamp(c, m);
    }
    test8(c, c.ebx as u8);
    if down {
        c.eax = at(c.edx, 1);
        cmp(c, c.eax, c.ecx);
        if c.eax as i32 <= c.ecx as i32 {
            c.ecx = c.eax;
            c.ecx = imul(c, c.ecx, RECORD_SIZE);
            c.esi = at(c.ecx, RECORDS);
            c.ecx = get(m, c.esp, 0x10)?;
            c.ecx = sub(c, c.ecx, c.eax);
            c.ecx = inc(c, c.ecx);
            c.ecx = imul(c, c.ecx, RECORD_SIZE);
            c.edi = at(c.esi, RECORD_SIZE.wrapping_neg());
            c.ecx = shr(c, c.ecx, 2);
            movs(c, m)?;
        }
    } else {
        c.eax = at(c.ecx, NONE);
        cmp(c, c.eax, c.edx);
        if c.eax as i32 >= c.edx as i32 {
            c.edi = c.eax;
            c.edi = imul(c, c.edi, RECORD_SIZE);
            c.eax = sub(c, c.eax, c.edx);
            c.edi = add(c, c.edi, RECORDS + RECORD_SIZE);
            c.eax = inc(c, c.eax);
            let mut links = 0..0x1_0000;
            loop {
                follow(&mut links, 0x07_ff52)?;
                c.eax = dec(c, c.eax);
                c.ebp = at(c.edi, RECORD_SIZE.wrapping_neg());
                c.ecx = RECORD_SIZE / 4;
                c.esi = c.ebp;
                movs(c, m)?;
                c.edi = c.ebp;
                if c.eflags & ZF != 0 {
                    break;
                }
            }
        }
    }
    renumber(c, m, down)?;
    insert_stamp(c, m)
}

/// Adds EDI to every chain index from EDX to EBX.
fn renumber(c: &mut CpuAbi, m: &mut Guest, down: bool) -> Fault {
    c.eax = logic(c, 0);
    test8(c, u8::from(down));
    c.ebx = get(m, c.esp, 0x10)?;
    c.eax = if down { NONE } else { 1 };
    c.edi = c.eax;
    // EAX walks the first record's `next` word, five records a turn.
    c.eax = RECORDS + ACCESS.next;
    let end = RECORDS + ACCESS.next + CAPACITY * RECORD_SIZE;
    loop {
        for slot in 0..5 {
            let base = slot * RECORD_SIZE;
            for field in [ACCESS.previous, ACCESS.next, UPDATE.previous, UPDATE.next] {
                let offset = base.wrapping_add(field).wrapping_sub(ACCESS.next);
                c.ecx = logic(c, 0);
                let index = get16(m, c.eax, offset)?;
                low16(&mut c.ecx, index);
                c.esi = sx(index);
                cmp(c, c.esi, c.edx);
                if (c.esi as i32) < c.edx as i32 {
                    continue;
                }
                cmp(c, c.esi, c.ebx);
                if c.esi as i32 > c.ebx as i32 {
                    continue;
                }
                c.ecx = add(c, c.ecx, c.edi);
                put16(m, c.eax, offset, c.ecx as u16)?;
            }
        }
        c.eax = add(c, c.eax, 5 * RECORD_SIZE);
        cmp(c, c.eax, end);
        if c.eax as i32 >= end as i32 {
            break;
        }
    }
    c.ecx = m.u32(ACCESS.head)?;
    if let Some(value) = shifted_index(c, c.ecx) {
        c.ecx = value;
        m.set_u32(ACCESS.head, c.ecx)?;
    }
    for head in [ACCESS.tail, UPDATE.head, UPDATE.tail] {
        c.eax = m.u32(head)?;
        if let Some(value) = shifted_index(c, c.eax) {
            c.eax = value;
            m.set_u32(head, c.eax)?;
        }
    }
    Ok(())
}

/// The new value of a chain end inside the moved range.
fn shifted_index(c: &mut CpuAbi, index: u32) -> Option<u32> {
    cmp(c, index, c.edx);
    if (index as i32) < c.edx as i32 {
        return None;
    }
    cmp(c, index, c.ebx);
    if index as i32 > c.ebx as i32 {
        return None;
    }
    Some(add(c, index, c.edi))
}

/// Links the new record's fields, then asks for the time.
fn insert_stamp(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = get(m, c.esp, 0x24)?;
    c.ebp = c.ebx;
    c.ebp = record(c, c.ebp);
    c.eax = logic(c, NONE);
    put16(m, c.ebp, ACCESS.next, c.ecx as u16)?;
    put16(m, c.ebp, ACCESS.previous, c.eax as u16)?;
    put16(m, c.ebp, UPDATE.next, c.eax as u16)?;
    let tail = get16(m, UPDATE.tail, 0)?;
    low16(&mut c.ecx, tail);
    c.esi = logic(c, 0);
    c.edx = at(c.esp, 0x10);
    push(c, m, c.edx)?;
    put16(m, c.ebp, UPDATE.previous, tail)?;
    put(m, c.ebp, 0x60, c.esi)?;
    put(m, c.esp, 0x14, c.esi)?;
    put(m, c.esp, 0x18, c.esi)?;
    m.call(c, SYSTEM_TIME, 0x08_023c)
}

fn insert_fill(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put(m, c.ebp, 0x64, c.eax)?;
    c.eax = logic(c, 0);
    c.ecx = 0x16;
    c.edi = c.ebp;
    stos(c, m)?;
    c.eax = get(m, c.esp, 0x20)?;
    c.ecx = get(m, c.eax, 0)?;
    c.edx = c.ebp;
    put(m, c.edx, 0, c.ecx)?;
    c.ecx = get(m, c.eax, 4)?;
    put(m, c.edx, 4, c.ecx)?;
    c.eax = get(m, c.eax, 8)?;
    put(m, c.edx, 8, c.eax)?;
    c.eax = get(m, c.esp, 0x28)?;
    c.esi = c.eax;
    c.edi = at(c.ebp, 0xc);
    c.ecx = 0x10;
    movs(c, m)?;
    c.ecx = get(m, c.eax, 0x40)?;
    put(m, c.ebp, 0x4c, c.ecx)?;
    for (from, to) in [
        (0x44, 0x50),
        (0x45, 0x51),
        (0x46, 0x52),
        (0x47, 0x53),
        (0x7f, 0x56),
    ] {
        let value = get8(m, c.eax, from)?;
        // Retail alternates DL and CL.
        low8(
            if from == 0x45 || from == 0x47 {
                &mut c.ecx
            } else {
                &mut c.edx
            },
            value,
        );
        put8(m, c.ebp, to, value)?;
    }
    c.eax = m.u32(ACCESS.head)?;
    c.ecx = NONE;
    link_front(c, m, &ACCESS)?;
    let tail = m.u32(ACCESS.tail)?;
    cmp(c, tail, c.ecx);
    m.set_u32(ACCESS.head, c.ebx)?;
    if tail == c.ecx {
        m.set_u32(ACCESS.tail, c.ebx)?;
    }
    c.eax = m.u32(UPDATE.tail)?;
    link_front(c, m, &UPDATE)?;
    let first = m.u32(UPDATE.head)?;
    cmp(c, first, c.ecx);
    m.set_u32(UPDATE.tail, c.ebx)?;
    if first == c.ecx {
        m.set_u32(UPDATE.head, c.ebx)?;
    }
    let evicted = get(m, c.esp, 0x18)?;
    cmp(c, evicted, c.ecx);
    m.set_u8(DIRTY, 1)?;
    if evicted == c.ecx {
        let count = m.u32(COUNT)?;
        m.set_u32(COUNT, count.wrapping_add(1))?;
        inc(c, count);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 12)
}

/// Points the neighbour EAX at the new record EBX: its `previous` word in the
/// access chain, its `next` word in the update chain.
fn link_front(c: &mut CpuAbi, m: &mut Guest, chain: &Chain) -> Fault {
    cmp(c, c.eax, c.ecx);
    if c.eax == c.ecx {
        return Ok(());
    }
    cmp(c, c.eax, c.ebx);
    if c.eax == c.ebx {
        return Ok(());
    }
    c.eax = imul(c, c.eax, RECORD_SIZE);
    let field = if chain.head == ACCESS.head {
        ACCESS.previous
    } else {
        UPDATE.next
    };
    put16(m, c.eax, RECORDS + field, c.ebx as u16)
}

/// `0x80330(identifier, position)`: inserts a default configuration and marks
/// it wanted.
fn retrieve(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const FRAME: u32 = 0x90;
    match pc {
        0x08_033e => {
            c.ecx = get(m, c.esp, 0x98)?;
            low8(&mut c.eax, 0);
            test8(c, 0);
            for offset in [0x42, 0x43, 0x45, 0x46] {
                put8(m, c.esp, offset, 0)?;
            }
            c.eax = c.edx;
            c.edx = get(m, c.esp, 0x94)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            put8(m, c.esp, 0x4c, 0xa)?;
            put8(m, c.esp, 0x4d, 0xa)?;
            m.call(c, INSERT, 0x08_0372)
        }
        0x08_0372 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = c.eax;
                c.ecx = record(c, c.ecx);
                let flags = get(m, c.ecx, 0x60)? | 0xa;
                put(m, c.ecx, 0x60, flags)?;
                logic(c, flags);
            }
            c.esp = add(c, c.esp, FRAME);
            m.ret(c, 8)
        }
        _ => {
            c.esp = sub(c, c.esp, FRAME);
            c.edx = c.esp;
            m.call(c, 0x15_37f0, 0x08_033e)
        }
    }
}

/// `0x80390`: saves a dirty cache every ten seconds and marks records older
/// than three days.
fn age(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const SAVED_AT: u32 = 0x51_0558;
    match pc {
        0x08_03ab => {
            c.edx = m.u32(SAVED_AT)?;
            c.esi = c.eax;
            c.eax = sub(c, c.eax, c.edx);
            cmp(c, c.eax, 10_000);
            if c.eax > 10_000 {
                return m.call(c, SAVE_CACHE, 0x08_03c1);
            }
            age_stamp(c, m)
        }
        0x08_03c1 => {
            let saved = c.eax as u8;
            test8(c, saved);
            if saved != 0 {
                m.set_u8(DIRTY, 0)?;
            }
            m.set_u32(SAVED_AT, c.esi)?;
            age_stamp(c, m)
        }
        0x08_03ec => {
            c.edx = get(m, c.esp, 8)?;
            c.eax = get(m, c.esp, 4)?;
            let words = [0, SECOND, c.edx, c.eax];
            call(c, m, &words, DIVIDE, 0x08_0402)
        }
        0x08_0402 => {
            c.ecx = m.u32(COUNT)?;
            c.edx = logic(c, 0);
            logic(c, c.ecx);
            if c.ecx as i32 > 0 {
                c.ecx = RECORDS + 0x60;
                push(c, m, c.edi)?;
                loop {
                    c.edi = get(m, c.ecx, 4)?;
                    c.esi = c.eax;
                    c.esi = sub(c, c.esi, c.edi);
                    cmp(c, c.esi, 0x48);
                    if c.esi > 0x48 {
                        let flags = get(m, c.ecx, 0)? | 2;
                        put(m, c.ecx, 0, flags)?;
                        logic(c, flags);
                    }
                    c.esi = m.u32(COUNT)?;
                    c.edx = inc(c, c.edx);
                    c.ecx = add(c, c.ecx, RECORD_SIZE);
                    cmp(c, c.edx, c.esi);
                    if c.edx as i32 >= c.esi as i32 {
                        break;
                    }
                }
                c.edi = pop(c, m)?;
            }
            c.esi = pop(c, m)?;
            c.esp = add(c, c.esp, 8);
            m.ret(c, 0)
        }
        _ => {
            let dirty = m.u8(DIRTY)?;
            low8(&mut c.eax, dirty);
            c.esp = sub(c, c.esp, 8);
            test8(c, dirty);
            push(c, m, c.esi)?;
            if dirty != 0 {
                let enabled = m.u8(0x51_0554)?;
                low8(&mut c.eax, enabled);
                test8(c, enabled);
                if enabled != 0 {
                    return m.call(c, 0x33_14b0, 0x08_03ab);
                }
            }
            age_stamp(c, m)
        }
    }
}

fn age_stamp(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = at(c.esp, 4);
    push(c, m, c.ecx)?;
    put(m, c.esp, 8, 0)?;
    put(m, c.esp, 0xc, 0)?;
    m.call(c, SYSTEM_TIME, 0x08_03ec)
}

/// `0x80440(out)`: copies the record for the identifier at EAX, inserting one
/// if there is none.
fn get_player_data(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x08_0458 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                return copy_player_data(c, m);
            }
            c.ecx = get(m, c.esp, 8)?;
            let words = [c.ecx, c.esi];
            call(c, m, &words, RETRIEVE, 0x08_0468)
        }
        0x08_0468 => copy_player_data(c, m),
        0x08_0485 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ecx = pop(c, m)?;
            m.ret(c, 4)
        }
        _ => {
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            push(c, m, c.edi)?;
            c.eax = at(c.esp, 8);
            push(c, m, c.eax)?;
            push(c, m, c.esi)?;
            put(m, c.esp, 0x10, 0)?;
            m.call(c, FIND, 0x08_0458)
        }
    }
}

fn copy_player_data(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = get(m, c.esp, 0x10)?;
    c.esi = c.eax;
    c.esi = record(c, c.esi);
    c.ecx = 0x16;
    movs(c, m)?;
    c.esi = c.eax;
    m.call(c, TOUCH_ACCESS, 0x08_0485)
}

/// `0x80490(online, seen)`: records a player just met, from the identifier at
/// ECX and the configuration at EAX.
fn update_recent(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x08_04b2 => {
            c.ebx = c.eax;
            cmp(c, c.ebx, NONE);
            if c.ebx == NONE {
                c.ecx = get(m, c.esp, 0x10)?;
                let words = [c.edi, c.ecx, c.esi];
                return call(c, m, &words, INSERT, 0x08_04c5);
            }
            push(c, m, c.ebp)?;
            c.ebp = c.ebx;
            c.ebp = record(c, c.ebp);
            push(c, m, c.ebp)?;
            c.eax = c.edi;
            c.ecx = c.esi;
            c.edx = at(c.esp, 0x20);
            m.call(c, EXTRACT, 0x08_04e9)
        }
        0x08_04c5 => {
            low8(&mut c.ecx, 1);
            c.ebx = c.eax;
            put8(m, c.esp, 0xe, 1)?;
            recent_flags(c, m)
        }
        0x08_04e9 => {
            c.edi = c.edx;
            c.edx = logic(c, 0);
            c.ecx = 0x16;
            c.esi = c.ebp;
            let mut differs = false;
            let step = stride(c, 4);
            while c.ecx != 0 {
                let (a, b) = (get(m, c.esi, 0)?, get(m, c.edi, 0)?);
                cmp(c, a, b);
                c.esi = at(c.esi, step);
                c.edi = at(c.edi, step);
                c.ecx -= 1;
                if a != b {
                    differs = true;
                    break;
                }
            }
            low8(&mut c.eax, u8::from(differs));
            test8(c, u8::from(differs));
            put8(m, c.esp, 0x12, u8::from(differs))?;
            if differs {
                c.ecx = 0x16;
                c.esi = at(c.esp, 0x1c);
                c.edi = c.ebp;
                movs(c, m)?;
            }
            let flags = get(m, c.ebp, 0x60)? & 0xffff_fff5;
            put(m, c.ebp, 0x60, flags)?;
            logic(c, flags);
            c.eax = at(c.esp, 0x14);
            c.esi = logic(c, 0);
            push(c, m, c.eax)?;
            put(m, c.esp, 0x18, c.esi)?;
            put(m, c.esp, 0x1c, c.esi)?;
            m.call(c, SYSTEM_TIME, 0x08_0526)
        }
        0x08_0526 => {
            c.ecx = get(m, c.esp, 0x18)?;
            c.edx = get(m, c.esp, 0x14)?;
            let words = [c.esi, SECOND, c.ecx, c.edx];
            call(c, m, &words, DIVIDE, 0x08_053b)
        }
        0x08_053b => {
            let stamp = get(m, c.ebp, 0x64)?;
            cmp(c, c.eax, stamp);
            if c.eax != stamp {
                put8(m, c.esp, 0x13, 1)?;
            }
            let differs = get8(m, c.esp, 0x12)?;
            low8(&mut c.ecx, differs);
            put(m, c.ebp, 0x64, c.eax)?;
            c.ebp = pop(c, m)?;
            recent_flags(c, m)
        }
        0x08_05a2 => {
            let moved = get8(m, c.esp, 0xe)?;
            low8(&mut c.eax, moved);
            test8(c, moved);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            let mut dirty = moved;
            if dirty == 0 {
                dirty = get8(m, c.esp, 3)?;
                low8(&mut c.eax, dirty);
                test8(c, dirty);
            }
            if dirty != 0 {
                m.set_u8(DIRTY, 1)?;
            }
            c.esp = add(c, c.esp, 0x64);
            m.ret(c, 8)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x64);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = at(c.esp, 0x10);
            c.esi = c.ecx;
            push(c, m, c.eax)?;
            push(c, m, c.esi)?;
            put8(m, c.esp, 0x17, 0)?;
            put(m, c.esp, 0x18, 0)?;
            m.call(c, FIND, 0x08_04b2)
        }
    }
}

/// Sets the record's online and seen flags, then moves it up the update chain.
fn recent_flags(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let online = get8(m, c.esp, 0x74)?;
    low8(&mut c.edx, online);
    c.eax = c.ebx;
    c.eax = record(c, c.eax);
    test8(c, online);
    if online != 0 {
        let fresh = c.ecx as u8;
        test8(c, fresh);
        if fresh != 0 {
            let flags = get(m, c.eax, 0x60)? | 1;
            put(m, c.eax, 0x60, flags)?;
            logic(c, flags);
        }
        c.edx = get(m, c.eax, 0x60)?;
        c.edx = logic(c, c.edx | 4);
    } else {
        c.edx = get(m, c.eax, 0x60)?;
        c.edx = logic(c, c.edx & 0xffff_fffb);
    }
    put(m, c.eax, 0x60, c.edx)?;
    let seen = get8(m, c.esp, 0x78)?;
    low8(&mut c.edx, seen);
    test8(c, seen);
    if seen != 0 {
        let fresh = c.ecx as u8;
        test8(c, fresh);
        c.edx = 0x10;
        let mut moved = fresh != 0;
        if !moved {
            let flags = get8(m, c.eax, 0x60)? & c.edx as u8;
            test8(c, flags);
            put8(m, c.esp, 0xe, 0)?;
            moved = flags == 0;
        }
        if moved {
            put8(m, c.esp, 0xe, 1)?;
        }
        let flags = get(m, c.eax, 0x60)? | c.edx;
        put(m, c.eax, 0x60, flags)?;
        logic(c, flags);
    }
    c.esi = c.ebx;
    m.call(c, TOUCH_UPDATE, 0x08_05a2)
}

/// `0x805d0`: a player seen online.
fn update_recent_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x08_05df {
        return m.ret(c, 0);
    }
    push(c, m, 1)?;
    push(c, m, 0)?;
    c.eax = at(c.ecx, 0xa8);
    m.call(c, UPDATE_RECENT, 0x08_05df)
}

/// `0x805e0(cursor)`: copies the next recently met player to EAX.
fn next_recent(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.esp, 8)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.ebp, 0)?;
    push(c, m, c.edi)?;
    c.edi = c.eax;
    low8(&mut c.eax, 0);
    test8(c, 0);
    cmp(c, c.esi, NONE);
    if c.esi == NONE {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        return m.ret(c, 4);
    }
    push(c, m, c.ebx)?;
    low8(&mut c.eax, 3);
    let mut links = 0..0x1_0000;
    loop {
        follow(&mut links, 0x08_05f6)?;
        c.esi = record(c, c.esi);
        c.ebx = sx(get16(m, c.esi, UPDATE.next)?);
        put(m, c.ebp, 0, c.ebx)?;
        c.ecx = get(m, c.esi, 0x60)?;
        if recent_listed(c, m)? {
            logic(c, c.edi);
            if c.edi != 0 {
                c.ecx = 0x16;
                movs(c, m)?;
            }
            c.ebx = pop(c, m)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebp = pop(c, m)?;
            return m.ret(c, 4);
        }
        cmp(c, c.ebx, NONE);
        if c.ebx == NONE {
            break;
        }
        c.esi = c.ebx;
    }
    low8(&mut c.eax, 0);
    test8(c, 0);
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// Whether the record at ESI, its flags in ECX, shows in the recent list.
fn recent_listed(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    test8(c, c.ecx as u8 & 4);
    if c.ecx & 4 != 0 {
        return Ok(false);
    }
    test8(c, c.ecx as u8 & 0x10);
    if c.ecx & 0x10 == 0 {
        return Ok(false);
    }
    c.edx = get(m, c.esi, 0)?;
    c.ecx = get(m, c.esi, 4)?;
    c.edx = logic(c, c.edx | c.ecx);
    if c.edx == 0 {
        return Ok(false);
    }
    c.ecx = shr(c, c.ecx, 0x10);
    c.edx = logic(c, 0);
    cmp(c, c.ecx, 0xfefe);
    if c.ecx == 0xfefe {
        logic(c, c.edx);
        return Ok(false);
    }
    let kind = get8(m, c.esi, 8)? & c.eax as u8;
    test8(c, kind);
    if kind != 0 {
        return Ok(false);
    }
    let name = get16(m, c.esi, 0xc)?;
    cmp16(c, name, 0);
    Ok(name != 0)
}

// Stat transfers.

/// `0x80940`: fills download requests at EDX for up to the free number of
/// flagged records. Eight stack arguments.
fn download_requests(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    c.eax = m.u32(COUNT)?;
    push(c, m, c.ebp)?;
    c.ebp = logic(c, 0);
    cmp(c, c.eax, c.ebp);
    for offset in [4, 8, 0xc] {
        put(m, c.esp, offset, c.ebp)?;
    }
    if c.eax as i32 > c.ebp as i32 {
        c.eax = get(m, c.esp, 0x28)?;
        push(c, m, c.esi)?;
        put(m, c.esp, 0x2c, c.eax)?;
        c.eax = get(m, c.esp, 0x20)?;
        c.ecx = c.edx;
        c.esi = RECORDS;
        push(c, m, c.ebx)?;
        c.edx = add(c, c.edx, 8);
        put(m, c.esp, 0x18, c.esi)?;
        c.eax = add(c, c.eax, 0x10);
        push(c, m, c.edi)?;
        loop {
            let flags = get8(m, c.esi, 0x60)? & 2;
            test8(c, flags);
            if flags != 0 {
                c.edi = get(m, c.esp, 0x24)?;
                logic(c, c.edi);
                if c.edi as i32 <= 0 {
                    break;
                }
                let room = get(m, c.esp, 0x2c)?;
                cmp(c, room, 4);
                if (room as i32) < 4 {
                    break;
                }
                c.edi = get(m, c.esp, 0x30)?;
                logic(c, c.edi);
                if c.edi as i32 <= 0 {
                    break;
                }
                download_one(c, m)?;
            }
            c.edi = get(m, c.esp, 0x18)?;
            c.ebx = m.u32(COUNT)?;
            c.edi = inc(c, c.edi);
            c.esi = add(c, c.esi, RECORD_SIZE);
            cmp(c, c.edi, c.ebx);
            put(m, c.esp, 0x18, c.edi)?;
            put(m, c.esp, 0x1c, c.esi)?;
            if c.edi as i32 >= c.ebx as i32 {
                break;
            }
        }
        c.edi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.eax = get(m, c.esp, 0x2c)?;
    logic(c, c.eax);
    if c.eax != 0 {
        c.ecx = get(m, c.esp, 4)?;
        put(m, c.eax, 0, c.ecx)?;
    }
    c.eax = get(m, c.esp, 0x30)?;
    logic(c, c.eax);
    if c.eax != 0 {
        put(m, c.eax, 0, c.ebp)?;
    }
    c.eax = get(m, c.esp, 0x34)?;
    logic(c, c.eax);
    c.ebp = pop(c, m)?;
    if c.eax != 0 {
        c.edx = get(m, c.esp, 4)?;
        put(m, c.eax, 0, c.edx)?;
    }
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0x20)
}

/// One record's request and its four stat columns.
fn download_one(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.ebx = get(m, c.esi, 0)?;
    c.edi = at(c.eax, 0x10_u32.wrapping_neg());
    put(m, c.edi, 0, c.ebx)?;
    c.ebx = get(m, c.esi, 4)?;
    put(m, c.edi, 4, c.ebx)?;
    c.esi = get(m, c.esi, 8)?;
    c.ebx = get(m, c.esp, 0x10)?;
    put(m, c.edi, 8, c.esi)?;
    c.esi = get(m, c.esp, 0x24)?;
    c.edi = get(m, c.esp, 0x14)?;
    c.ebx = inc(c, c.ebx);
    put(m, c.eax, 4, c.ecx)?;
    c.eax = add(c, c.eax, 0x18);
    c.esi = dec(c, c.esi);
    put(m, c.eax, 0x1c_u32.wrapping_neg(), 0x61)?;
    put(m, c.eax, 0x18_u32.wrapping_neg(), 4)?;
    put(m, c.esp, 0x24, c.esi)?;
    c.esi = get(m, c.esp, 0x34)?;
    put16(m, c.ecx, 0, 0xfffd)?;
    put(m, c.edx, 0, c.esi)?;
    c.esi = add(c, c.esi, 0x40);
    c.ebp = inc(c, c.ebp);
    c.ecx = add(c, c.ecx, 0x10);
    c.edx = add(c, c.edx, 0x10);
    put(m, c.esp, 0x10, c.ebx)?;
    c.ebx = get(m, c.esp, 0x2c)?;
    c.edi = inc(c, c.edi);
    put(m, c.ecx, 0xc_u32.wrapping_neg(), 4)?;
    put(m, c.esp, 0x34, c.esi)?;
    c.esi = get(m, c.esp, 0x30)?;
    c.ebx = dec(c, c.ebx);
    c.esi = dec(c, c.esi);
    c.ebx = sub(c, c.ebx, 3);
    put(m, c.esp, 0x14, c.edi)?;
    put(m, c.esp, 0x30, c.esi)?;
    c.edi = logic(c, 0);
    c.esi = c.edx;
    c.ebp = add(c, c.ebp, 3);
    c.ecx = add(c, c.ecx, 0x30);
    put(m, c.esp, 0x2c, c.ebx)?;
    c.edx = add(c, c.edx, 0x30);
    loop {
        c.ebx = at(c.edi, 2);
        put16(m, c.esi, 8_u32.wrapping_neg(), c.ebx as u16)?;
        put(m, c.esi, 4_u32.wrapping_neg(), 1)?;
        put(m, c.esi, 0, 0)?;
        c.esi = add(c, c.esi, 0x10);
        c.edi = inc(c, c.edi);
        cmp(c, c.edi, 3);
        if c.edi as i32 >= 3 {
            break;
        }
    }
    c.esi = get(m, c.esp, 0x1c)?;
    Ok(())
}

/// `0x80bf0`: fills upload requests at EDX for up to the free number of
/// records with fresh stats. Seven stack arguments.
fn upload_requests(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x1c);
    c.eax = m.u32(COUNT)?;
    push(c, m, c.esi)?;
    c.esi = logic(c, 0);
    cmp(c, c.eax, c.esi);
    for offset in [8, 4, 0xc, 0x10] {
        put(m, c.esp, offset, c.esi)?;
    }
    if c.eax as i32 > c.esi as i32 {
        c.eax = get(m, c.esp, 0x30)?;
        push(c, m, c.ebx)?;
        put(m, c.esp, 0x34, c.eax)?;
        c.eax = get(m, c.esp, 0x2c)?;
        push(c, m, c.ebp)?;
        c.ebp = at(c.edx, 8);
        c.ebx = RECORDS + 0xc;
        c.eax = add(c, c.eax, 0x10);
        push(c, m, c.edi)?;
        loop {
            let flags = get8(m, c.ebx, 0x54)? & 1;
            test8(c, flags);
            if flags != 0 {
                let free = get(m, c.esp, 0x30)?;
                cmp(c, free, c.esi);
                if free as i32 <= c.esi as i32 {
                    break;
                }
                let room = get(m, c.esp, 0x38)?;
                cmp(c, room, 4);
                if (room as i32) < 4 {
                    break;
                }
                upload_one(c, m)?;
            }
            c.ecx = get(m, c.esp, 0x1c)?;
            c.edi = m.u32(COUNT)?;
            c.ecx = inc(c, c.ecx);
            c.ebx = add(c, c.ebx, RECORD_SIZE);
            cmp(c, c.ecx, c.edi);
            put(m, c.esp, 0x1c, c.ecx)?;
            if c.ecx as i32 >= c.edi as i32 {
                break;
            }
        }
        c.edi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    c.eax = get(m, c.esp, 0x34)?;
    cmp(c, c.eax, c.esi);
    if c.eax != c.esi {
        c.edx = get(m, c.esp, 8)?;
        put(m, c.eax, 0, c.edx)?;
    }
    c.eax = get(m, c.esp, 0x38)?;
    cmp(c, c.eax, c.esi);
    if c.eax != c.esi {
        c.ecx = get(m, c.esp, 4)?;
        put(m, c.eax, 0, c.ecx)?;
    }
    c.eax = get(m, c.esp, 0x3c)?;
    cmp(c, c.eax, c.esi);
    let wanted = c.eax != c.esi;
    c.esi = pop(c, m)?;
    if wanted {
        c.edx = get(m, c.esp, 8)?;
        put(m, c.eax, 0, c.edx)?;
    }
    c.esp = add(c, c.esp, 0x1c);
    m.ret(c, 0x1c)
}

/// One record's request: its identifier, stats and three columns.
fn upload_one(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.ecx = at(c.ebx, 0x40);
    c.esi = get(m, c.ecx, 0)?;
    put(m, c.esp, 0x20, c.esi)?;
    c.esi = get(m, c.ecx, 4)?;
    c.ecx = get(m, c.ecx, 8)?;
    put(m, c.esp, 0x28, c.ecx)?;
    put(m, c.esp, 0x24, c.esi)?;
    c.ecx = at(c.ebx, 0xc_u32.wrapping_neg());
    c.edi = get(m, c.ecx, 0)?;
    c.esi = at(c.eax, 0x10_u32.wrapping_neg());
    put(m, c.esi, 0, c.edi)?;
    c.edi = get(m, c.ecx, 4)?;
    put(m, c.esi, 4, c.edi)?;
    c.ecx = get(m, c.ecx, 8)?;
    c.edi = get(m, c.esp, 0x30)?;
    put(m, c.esi, 8, c.ecx)?;
    c.esi = get(m, c.esp, 0x14)?;
    c.esi = inc(c, c.esi);
    put(m, c.eax, 4, c.edx)?;
    put(m, c.eax, 4_u32.wrapping_neg(), 0x61)?;
    put(m, c.eax, 0, 4)?;
    c.eax = add(c, c.eax, 0x18);
    c.edi = dec(c, c.edi);
    put(m, c.esp, 0x30, c.edi)?;
    c.edi = get(m, c.esp, 0x3c)?;
    put(m, c.esp, 0x14, c.esi)?;
    c.ecx = 0x10;
    c.esi = c.ebx;
    movs(c, m)?;
    c.ecx = get(m, c.esp, 0x3c)?;
    c.esi = get(m, c.esp, 0x10)?;
    c.edi = get(m, c.esp, 0x18)?;
    put16(m, c.edx, 0, 0xfffd)?;
    put(m, c.ebp, 0, c.ecx)?;
    c.esi = inc(c, c.esi);
    c.edx = add(c, c.edx, 0x10);
    c.ebp = add(c, c.ebp, 0x10);
    c.edi = inc(c, c.edi);
    put(m, c.edx, 0xc_u32.wrapping_neg(), 4)?;
    put(m, c.esp, 0x18, c.edi)?;
    c.edi = get(m, c.esp, 0x38)?;
    c.ecx = add(c, c.ecx, 0x40);
    c.edi = dec(c, c.edi);
    c.edi = sub(c, c.edi, 3);
    put(m, c.esp, 0x10, c.esi)?;
    put(m, c.esp, 0x38, c.edi)?;
    c.edi = get(m, c.esp, 0x10)?;
    c.edi = add(c, c.edi, 3);
    put(m, c.esp, 0x3c, c.ecx)?;
    c.esi = logic(c, 0);
    c.ecx = c.ebp;
    c.edx = add(c, c.edx, 0x30);
    put(m, c.esp, 0x10, c.edi)?;
    c.ebp = add(c, c.ebp, 0x30);
    loop {
        c.edi = at(c.esi, 2);
        put16(m, c.ecx, 8_u32.wrapping_neg(), c.edi as u16)?;
        c.edi = get(m, at(c.esp, c.esi.wrapping_mul(4)), 0x20)?;
        put(m, c.ecx, 4_u32.wrapping_neg(), 1)?;
        put(m, c.ecx, 0, c.edi)?;
        c.ecx = add(c, c.ecx, 0x10);
        c.esi = inc(c, c.esi);
        cmp(c, c.esi, 3);
        if c.esi as i32 >= 3 {
            break;
        }
    }
    c.esi = logic(c, 0);
    Ok(())
}

/// `0x80aa0`: applies the EAX downloaded results at ECX.
fn downloaded(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x08_0ae2 => {
            if !downloaded_complete(c, m)? {
                return downloaded_next(c, m);
            }
            cmp(c, c.edi, 4);
            c.esi = c.eax;
            if c.edi != 4 {
                return downloaded_stamp(c, m);
            }
            c.eax = get(m, c.ecx, 8)?;
            push(c, m, 0x1f)?;
            push(c, m, c.eax)?;
            c.edi = at(c.esi, 0xc);
            let words = [c.edi];
            call(c, m, &words, COPY_NAME, 0x08_0b78)
        }
        0x08_0b78 => {
            c.edx = get(m, c.esp, 0x2c)?;
            c.eax = get(m, c.esp, 0x30)?;
            put16(m, c.edi, 0x3e, c.ebp as u16)?;
            c.ecx = at(c.esi, 0x4c);
            put(m, c.ecx, 0, c.edx)?;
            c.edx = get(m, c.esp, 0x34)?;
            put(m, c.ecx, 4, c.eax)?;
            c.eax = get(m, c.esi, 0x60)?;
            c.esp = add(c, c.esp, 0xc);
            c.eax = logic(c, c.eax & 0xffff_fff7);
            put(m, c.ecx, 8, c.edx)?;
            put(m, c.esi, 0x60, c.eax)?;
            downloaded_stamp(c, m)
        }
        0x08_0bb1 => {
            c.ecx = get(m, c.esp, 0x1c)?;
            c.edx = get(m, c.esp, 0x18)?;
            let words = [c.ebp, SECOND, c.ecx, c.edx];
            call(c, m, &words, DIVIDE, 0x08_0bc6)
        }
        0x08_0bc6 => {
            put(m, c.esi, 0x64, c.eax)?;
            let flags = get(m, c.esi, 0x60)? & 0xffff_fffd;
            put(m, c.esi, 0x60, flags)?;
            logic(c, flags);
            downloaded_next(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x1c);
            push(c, m, c.ebp)?;
            c.ebp = logic(c, 0);
            cmp(c, c.eax, c.ebp);
            if c.eax as i32 <= c.ebp as i32 {
                return downloaded_leave(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.ebx = c.ecx;
            push(c, m, c.edi)?;
            c.ebx = add(c, c.ebx, 0x14);
            put(m, c.esp, 0x10, c.eax)?;
            downloaded_find(c, m)
        }
    }
}

/// Looks up the next result that carries stats, from the one at EBX.
fn downloaded_find(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while !carries_stats(c, m, c.ebx.wrapping_sub(8))? {
        if !downloaded_advance(c, m)? {
            return downloaded_done(c, m);
        }
    }
    c.eax = at(c.esp, 0x14);
    push(c, m, c.eax)?;
    c.ecx = at(c.ebx, 0x14_u32.wrapping_neg());
    push(c, m, c.ecx)?;
    m.call(c, FIND, 0x08_0ae2)
}

/// Whether the result whose kind is at `header` is a stat result of four
/// columns.
fn carries_stats(c: &mut CpuAbi, m: &Guest, header: u32) -> Fault<bool> {
    let kind = get(m, header, 0)?;
    cmp(c, kind, 0x61);
    if kind != 0x61 {
        return Ok(false);
    }
    let columns = get(m, header, 4)?;
    cmp(c, columns, 4);
    Ok(columns == 4)
}

fn downloaded_advance(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    c.eax = get(m, c.esp, 0x10)?;
    c.ebx = add(c, c.ebx, 0x18);
    c.eax = dec(c, c.eax);
    put(m, c.esp, 0x10, c.eax)?;
    Ok(c.eax != 0)
}

fn downloaded_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if downloaded_advance(c, m)? {
        return downloaded_find(c, m);
    }
    downloaded_done(c, m)
}

fn downloaded_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    downloaded_leave(c, m)
}

fn downloaded_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    m.ret(c, 0)
}

/// Whether the result found its record and has all four columns. Its values go
/// to the frame, their number to EDI.
fn downloaded_complete(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.ecx = get(m, c.ebx, 0)?;
    c.edx = get(m, c.ecx, 4)?;
    c.edi = logic(c, 0);
    c.esi = logic(c, 0);
    cmp(c, c.edx, c.ebp);
    if c.edx == c.ebp {
        c.esi = 1;
    } else {
        cmp(c, c.edx, 4);
        if c.edx == 4 {
            let value = get(m, c.ecx, 8)?;
            cmp(c, value, c.ebp);
            if value != c.ebp {
                c.edi = 1;
            }
        }
    }
    for (column, slot) in [(0x14, 0x20), (0x24, 0x24), (0x34, 0x28)] {
        c.edx = get(m, c.ecx, column)?;
        cmp(c, c.edx, c.ebp);
        if c.edx == c.ebp {
            c.esi = inc(c, c.esi);
            continue;
        }
        cmp(c, c.edx, 1);
        if c.edx == 1 {
            c.edx = get(m, c.ecx, column + 4)?;
            put(m, c.esp, slot, c.edx)?;
            c.edi = inc(c, c.edi);
        }
    }
    c.esi = add(c, c.esi, c.edi);
    cmp(c, c.esi, 4);
    if c.esi != 4 {
        return Ok(false);
    }
    c.eax = record(c, c.eax);
    Ok(true)
}

fn downloaded_stamp(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = at(c.esp, 0x18);
    push(c, m, c.eax)?;
    put(m, c.esp, 0x1c, c.ebp)?;
    put(m, c.esp, 0x20, c.ebp)?;
    m.call(c, SYSTEM_TIME, 0x08_0bb1)
}

/// `0x80d70`: clears the fresh stats flag of the EAX results at ECX that
/// uploaded.
fn uploaded(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x08_0d9d {
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ecx = get(m, c.esi, 4)?;
            c.edx = logic(c, 0);
            let first = get(m, c.ecx, 4)?;
            cmp(c, first, 4);
            if first == 4 {
                c.edx = c.edi;
            }
            for column in [0x14, 0x24, 0x34] {
                let value = get(m, c.ecx, column)?;
                cmp(c, value, c.edi);
                if value == c.edi {
                    c.edx = inc(c, c.edx);
                }
            }
            cmp(c, c.edx, 4);
            if c.edx == 4 {
                c.eax = record(c, c.eax);
                let flags = get(m, c.eax, 0x60)? & !1;
                put(m, c.eax, 0x60, flags)?;
                logic(c, flags);
            }
        }
        if !uploaded_advance(c) {
            return uploaded_restore(c, m);
        }
    } else {
        push(c, m, c.ecx)?;
        logic(c, c.eax);
        if c.eax as i32 <= 0 {
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        push(c, m, c.edi)?;
        c.esi = add(c, c.esi, 0x10);
        c.ebp = c.eax;
        c.edi = 1;
    }
    loop {
        if carries_stats(c, m, c.esi.wrapping_sub(4))? {
            c.eax = at(c.esp, 0xc);
            push(c, m, c.eax)?;
            c.ecx = at(c.esi, 0x10_u32.wrapping_neg());
            push(c, m, c.ecx)?;
            return m.call(c, FIND, 0x08_0d9d);
        }
        if !uploaded_advance(c) {
            return uploaded_restore(c, m);
        }
    }
}

fn uploaded_advance(c: &mut CpuAbi) -> bool {
    c.esi = add(c, c.esi, 0x18);
    c.ebp = dec(c, c.ebp);
    c.ebp != 0
}

fn uploaded_restore(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x80de0`: the appearance at EAX from the record at ECX.
fn appearance(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = logic(c, 0);
    push(c, m, c.esi)?;
    c.esi = c.eax;
    for offset in [0, 4, 8, 0xc] {
        put(m, c.esi, offset, c.edx)?;
    }
    c.edx = get(m, c.ecx, 0x4c)?;
    put(m, c.eax, 0, c.edx)?;
    for offset in 0..3 {
        let value = get8(m, c.ecx, 0x50 + offset)?;
        low8(&mut c.edx, value);
        put8(m, c.eax, 4 + offset, value)?;
    }
    let value = get8(m, c.ecx, 0x53)?;
    low8(&mut c.ecx, value);
    put8(m, c.eax, 7, value)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

// Profiles.

/// `0x1a03a0(controller, name)`: creates a saved profile with a random
/// appearance; its handle, or -1.
fn new_profile(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_03b8 => {
            c.edi = c.eax;
            c.ebx = logic(c, NONE);
            cmp(c, c.edi, c.ebx);
            if c.edi == c.ebx {
                c.eax = c.edi;
                return new_leave(c, m);
            }
            push(c, m, c.esi)?;
            push(c, m, 0)?;
            c.esi = at(c.esp, 0x14);
            m.call(c, DEFAULT_PROFILE, 0x1a_03d1)
        }
        0x1a_03d1 => {
            c.eax = m.u32(0x4e_7408)?;
            c.esi = logic(c, 0);
            put(m, c.esp, 0x14, c.esi)?;
            for (offset, mask) in [
                (0x128, 0xf),
                (0x129, 0xf),
                (0x12a, 0xf),
                (0x12b, 0xf),
                (0x12d, 0x3f),
            ] {
                draw(c, m, mask)?;
                put8(m, c.esp, offset, c.ecx as u8)?;
            }
            draw(c, m, 0x1f)?;
            push(c, m, 0x1f)?;
            c.eax = at(c.esp, 0x1c);
            push(c, m, c.ebp)?;
            push(c, m, c.eax)?;
            put8(m, c.esp, 0x13a, c.ecx as u8)?;
            m.call(c, COPY_NAME, 0x1a_04df)
        }
        0x1a_04df => {
            c.esp = add(c, c.esp, 0xc);
            c.ecx = at(c.esp, 0x18);
            push(c, m, c.ecx)?;
            c.ecx = 0x1e0;
            c.edx = at(c.esp, 0x14);
            put16(m, c.esp, 0x5a, c.esi as u16)?;
            for offset in [0x100, 0x104, 0x108, 0x10c] {
                put(m, c.esp, offset, c.ebx)?;
            }
            m.call(c, 0x21_6240, 0x1a_0516)
        }
        0x1a_0516 => {
            let written = c.eax as u8;
            test8(c, written);
            c.esi = pop(c, m)?;
            if written != 0 {
                c.eax = c.edi;
                return new_leave(c, m);
            }
            call(c, m, &[c.edi], 0x21_5e60, 0x1a_0521)
        }
        0x1a_0521 => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.eax = c.ebx;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x1e0);
            m.ret(c, 8)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x1e0);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x1f0)?;
            push(c, m, c.edi)?;
            let words = [c.ebp, 0];
            call(c, m, &words, 0x21_5c00, 0x1a_03b8)
        }
    }
}

/// Draws from the generator at EAX: ECX in `0..=mask`. The shift clears the
/// sign, so retail's negative remainder path never runs.
fn draw(c: &mut CpuAbi, m: &mut Guest, mask: u32) -> Fault {
    c.ecx = get(m, c.eax, 4)?;
    c.ecx = imul(c, c.ecx, 0x19_660d);
    c.ecx = add(c, c.ecx, 0x3c6e_f35f);
    put(m, c.eax, 4, c.ecx)?;
    c.ecx = shr(c, c.ecx, 0x10);
    c.ecx = logic(c, c.ecx & (0x8000_0000 | mask));
    Ok(())
}

fn new_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1e0);
    m.ret(c, 8)
}

/// `0x1a0540`: the profile of handle EDX at EAX, or the default one.
fn get_profile(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_054f => {
            low8(&mut c.eax, 1);
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        0x1a_0559 => {
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => {
            cmp(c, c.edx, NONE);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            if c.edx != NONE {
                return call(c, m, &[c.esi], READ_PROFILE, 0x1a_0559);
            }
            call(c, m, &[0], DEFAULT_PROFILE, 0x1a_054f)
        }
    }
}

/// `0x1a0560(name, handle)`: finds a saved profile by name, reading it to EBX.
fn get_by_name(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const FRAME: u32 = 0x4104;
    match pc {
        0x1a_056a => {
            c.ecx = get(m, c.esp, 0x410c)?;
            low8(&mut c.eax, 0);
            test8(c, 0);
            logic(c, c.ecx);
            put(m, c.esp, 0, 0x1000)?;
            if c.ecx != 0 {
                put(m, c.ecx, 0, NONE)?;
            }
            c.ecx = get(m, c.esp, 0x4108)?;
            let first = get16(m, c.ecx, 0)?;
            cmp16(c, first, 0);
            push(c, m, c.esi)?;
            if first == 0 {
                logic(c, c.ebx);
                if c.ebx == 0 {
                    return by_name_leave(c, m);
                }
                push(c, m, 0)?;
                c.esi = c.ebx;
                return m.call(c, DEFAULT_PROFILE, 0x1a_064e);
            }
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            push(c, m, 1)?;
            c.edx = at(c.esp, 0x114);
            push(c, m, c.edx)?;
            c.eax = at(c.esp, 0x14);
            let words = [c.eax, 0, 0xff];
            call(c, m, &words, 0x21_5900, 0x1a_05b3)
        }
        0x1a_05b3 => {
            c.ebp = get16(m, c.esp, 0xc)?.into();
            c.edi = logic(c, 0);
            logic(c, c.ebp);
            if c.ebp as i32 <= 0 {
                return by_name_missing(c, m);
            }
            by_name_read(c, m)
        }
        0x1a_05d0 => {
            c.ecx = get(m, c.esp, 0x4114)?;
            let words = [c.ecx, c.eax];
            call(c, m, &words, 0x32_0e4c, 0x1a_05de)
        }
        0x1a_05de => {
            c.esp = add(c, c.esp, 8);
            logic(c, c.eax);
            if c.eax == 0 {
                return by_name_matched(c, m);
            }
            c.edi = inc(c, c.edi);
            cmp(c, c.edi, c.ebp);
            if (c.edi as i32) < c.ebp as i32 {
                return by_name_read(c, m);
            }
            by_name_missing(c, m)
        }
        0x1a_0613 => {
            low8(&mut c.eax, 1);
            by_name_loaded(c, m)
        }
        0x1a_061d => by_name_loaded(c, m),
        0x1a_064e => {
            low8(&mut c.eax, 1);
            by_name_leave(c, m)
        }
        _ => {
            c.eax = FRAME;
            m.call(c, STACK_PROBE, 0x1a_056a)
        }
    }
}

fn by_name_read(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, at(c.esp, c.edi.wrapping_mul(4)), 0x110)?;
    c.esi = at(c.esp, 0x10);
    m.call(c, 0x21_5b50, 0x1a_05d0)
}

fn by_name_matched(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.ebx);
    low8(&mut c.eax, 1);
    if c.ebx == 0 {
        return by_name_report(c, m);
    }
    c.edx = get(m, at(c.esp, c.edi.wrapping_mul(4)), 0x110)?;
    cmp(c, c.edx, NONE);
    if c.edx != NONE {
        return call(c, m, &[c.ebx], READ_PROFILE, 0x1a_061d);
    }
    push(c, m, 0)?;
    c.esi = c.ebx;
    m.call(c, DEFAULT_PROFILE, 0x1a_0613)
}

fn by_name_loaded(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let loaded = c.eax as u8;
    test8(c, loaded);
    if loaded == 0 {
        return by_name_restore(c, m);
    }
    by_name_report(c, m)
}

fn by_name_report(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 0x4118)?;
    logic(c, c.ecx);
    if c.ecx == 0 {
        return by_name_restore(c, m);
    }
    c.edx = get(m, at(c.esp, c.edi.wrapping_mul(4)), 0x110)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    put(m, c.ecx, 0, c.edx)?;
    by_name_leave(c, m)
}

fn by_name_missing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, 0);
    test8(c, 0);
    by_name_restore(c, m)
}

fn by_name_restore(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    by_name_leave(c, m)
}

fn by_name_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x4104);
    m.ret(c, 8)
}

/// `0x1a0660`: writes the profile at EDX to handle EAX.
fn save_blocking(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_0676 {
        c.edi = pop(c, m)?;
        return m.ret(c, 0);
    }
    push(c, m, c.edi)?;
    c.edi = c.eax;
    cmp(c, c.edi, NONE);
    if c.edi == NONE {
        low8(&mut c.eax, 0);
        test8(c, 0);
        c.edi = pop(c, m)?;
        return m.ret(c, 0);
    }
    c.eax = at(c.edx, 8);
    push(c, m, c.eax)?;
    c.ecx = 0x1e0;
    m.call(c, 0x21_6240, 0x1a_0676)
}

/// `0x1a0680`: queues a write of the profile at EAX to handle EDX.
fn save_nonblocking(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_0697 {
        c.edi = pop(c, m)?;
        return m.ret(c, 0);
    }
    push(c, m, c.edi)?;
    c.edi = c.edx;
    cmp(c, c.edi, NONE);
    if c.edi == NONE {
        low8(&mut c.eax, 0);
        test8(c, 0);
        c.edi = pop(c, m)?;
        return m.ret(c, 0);
    }
    push(c, m, c.ecx)?;
    push(c, m, 0x1e0)?;
    push(c, m, c.eax)?;
    c.eax = add(c, c.eax, 8);
    m.call(c, 0x21_73d0, 0x1a_0697)
}

/// `0x1a06a0`: the colour ECX of the scenario's palette at EAX.
fn colour(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    c.ebx = m.u32(0x4e_0350)?;
    logic(c, c.ebx);
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(0x46_8710)?;
    c.edx = get(m, c.edi, 0)?;
    c.esi = get(m, c.edi, 4)?;
    c.edi = get(m, c.edi, 8)?;
    if c.ebx != 0 {
        logic(c, c.ecx);
        c.ebx = m.u32(0x4e_034c)?;
        if c.ecx as i32 >= 0 {
            let count = get(m, c.ebx, 0x160)?;
            cmp(c, c.ecx, count);
            if (c.ecx as i32) < count as i32 {
                c.edx = get(m, c.ebx, 0x164)?;
                c.ecx = at(c.ecx, c.ecx.wrapping_mul(2));
                c.ecx = at(c.edx, c.ecx.wrapping_mul(4));
                c.edx = get(m, c.ecx, 0)?;
                c.esi = get(m, c.ecx, 4)?;
                c.edi = get(m, c.ecx, 8)?;
            }
        }
    }
    c.ecx = c.eax;
    put(m, c.ecx, 0, c.edx)?;
    put(m, c.ecx, 4, c.esi)?;
    put(m, c.ecx, 8, c.edi)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1a06f0(level, difficulty)`: the highest solo level of the profile at
/// ECX and the difficulty it was finished on.
fn highest_level(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_0720 {
        logic(c, c.eax);
        if c.eax != 0 {
            let best = get(m, c.ebp, 0)?;
            cmp(c, best, c.esi);
            if best as i32 <= c.esi as i32 {
                c.ecx = get(m, c.esp, 0x18)?;
                put(m, c.ebp, 0, c.esi)?;
                put(m, c.ecx, 0, c.edi)?;
            }
        }
        if !next_difficulty(c) {
            return highest_leave(c, m);
        }
    } else {
        c.eax = get(m, c.esp, 8)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0xc)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.ebx = c.ecx;
        put(m, c.ebp, 0, NONE)?;
        c.edi = logic(c, 0);
        put(m, c.eax, 0, 1)?;
        c.ebx = add(c, c.ebx, 0xec);
    }
    loop {
        c.esi = get(m, c.ebx, 0)?;
        cmp(c, c.esi, NONE);
        if c.esi != NONE {
            return call(c, m, &[c.esi], 0x19_c1f0, 0x1a_0720);
        }
        if !next_difficulty(c) {
            return highest_leave(c, m);
        }
    }
}

fn next_difficulty(c: &mut CpuAbi) -> bool {
    c.edi = inc(c, c.edi);
    c.ebx = add(c, c.ebx, 4);
    cmp(c, c.edi, 4);
    (c.edi as i32) < 4
}

fn highest_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// The appearance fields both default profiles share, from AL and CL.
fn default_fields(c: &CpuAbi, m: &mut Guest, profile: u32) -> Fault {
    let (zero, ten) = (c.eax as u8, c.ecx as u8);
    for (offset, value) in [
        (0x118, ten),
        (0x119, zero),
        (0x11a, zero),
        (0x11b, ten),
        (0x11d, zero),
        (0x11e, zero),
    ] {
        put8(m, profile, offset, value)?;
    }
    Ok(())
}

/// `0x1a0750`: the plain default profile at EDX.
fn initialize_default(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, 0);
    push(c, m, c.edi)?;
    c.ecx = 0x78;
    c.edi = c.edx;
    stos(c, m)?;
    low8(&mut c.ecx, 0xa);
    default_fields(c, m, c.edx)?;
    let flags = get(m, c.edx, 4)? | 1;
    put(m, c.edx, 4, flags)?;
    logic(c, flags);
    put8(m, c.edx, 0x102, 3)?;
    put(m, c.edx, 0xfc, c.eax)?;
    put8(m, c.edx, 0x100, 0)?;
    put8(m, c.edx, 0x101, 0)?;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1a07b0(mode)`: the named default profile at ESI.
fn build_default(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_07cc {
        c.eax = logic(c, 0);
        put16(m, c.edi, 0x3e, 0)?;
        low8(&mut c.ecx, 0xa);
        default_fields(c, m, c.esi)?;
        c.ecx = get(m, c.esi, 4)?;
        c.edx = 1;
        c.ecx = logic(c, c.ecx | c.edx);
        put(m, c.esi, 4, c.ecx)?;
        c.ecx = get(m, c.esp, 0x14)?;
        c.esp = add(c, c.esp, 0xc);
        c.ecx = sub(c, c.ecx, c.eax);
        put8(m, c.esi, 0x102, 3)?;
        put(m, c.esi, 0xfc, c.eax)?;
        c.edi = pop(c, m)?;
        let mut mode = c.ecx;
        if mode != 0 {
            c.ecx = dec(c, c.ecx);
            mode = c.ecx;
            if mode != 0 {
                return m.ret(c, 4);
            }
            put8(m, c.esi, 0x100, 0)?;
            put8(m, c.esi, 0x101, 0)?;
            c.eax = logic(c, c.eax | c.edx);
            put(m, c.esi, 0xfc, c.eax)?;
            return m.ret(c, 4);
        }
        put8(m, c.esi, 0x100, 0)?;
        put8(m, c.esi, 0x101, 0)?;
        return m.ret(c, 4);
    }
    push(c, m, c.edi)?;
    c.eax = logic(c, 0);
    c.ecx = 0x78;
    c.edi = c.esi;
    push(c, m, 0x1f)?;
    stos(c, m)?;
    c.edi = at(c.esi, 8);
    let words = [0x45_4964, c.edi];
    call(c, m, &words, COPY_NAME, 0x1a_07cc)
}

/// `0x1a0850(profile)`: reads and sanitizes a saved profile.
fn read_profile(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_086d => {
            let read = c.eax as u8;
            low8(&mut c.ebx, read);
            c.eax = logic(c, 0);
            cmp8(c, read, 0);
            if read != 0 {
                push(c, m, c.esi)?;
                push(c, m, c.edi)?;
                c.ecx = 0x78;
                c.esi = at(c.esp, 0x10);
                c.edi = c.ebp;
                movs(c, m)?;
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
            }
            put16(m, c.ebp, 0x46, 0)?;
            let kind = get8(m, c.ebp, 0x151)?;
            cmp8(c, kind, 3);
            if kind >= 3 {
                put8(m, c.ebp, 0x151, 0)?;
            }
            c.edx = at(c.ebp, 0x118);
            m.call(c, 0x15_3750, 0x1a_08a4)
        }
        0x1a_08a4 => {
            let valid = c.eax as u8;
            test8(c, valid);
            if valid == 0 {
                c.eax = logic(c, 0);
                for offset in [0, 4, 8, 0xc] {
                    put(m, c.edx, offset, c.eax)?;
                }
            }
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x1e0);
            m.ret(c, 4)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x1e0);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x1ec)?;
            push(c, m, 0x1e0)?;
            c.ebx = at(c.esp, 0xc);
            m.call(c, 0x21_61d0, 0x1a_086d)
        }
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown player configuration method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate player configuration method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected player configuration method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                (method.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
