//! Saved game slots and paths: the cache of enumerated files, their names and
//! directories, block counts and the queued reads and writes, as native Rust.
//! Guest memory is read and written in the retail order, callees stay guest
//! calls with their retail return addresses, and registers and flags are left
//! as the originals leave them. Signature checks stay in the lifted code.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:save-slot";
pub(crate) const NAME: &str = "Saved game slot routine";

/// The cache of enumerated files, or null.
const CACHE: u32 = 0x51_ea14;
/// The cache's counts and records start here, `0x40004` bytes a controller.
const LISTS: u32 = 0x00be_f8;
/// The bytes of the saved game globals the routines share.
const STARTED: u32 = 0x55_c14d;
const IDLE: u32 = 0x55_c14c;
const DISPOSED: u32 = 0x55_c14e;
const FLUSHED: u32 = 0x55_c14f;
const PENDING: u32 = 0x55_c150;
const LAST_ERROR: u32 = 0x55_c154;
const DEVICE: u32 = 0x55_c158;
const UNLOCKED: u32 = 0x55_c274;
const LOCK_INDEX: u32 = 0x55_c278;
const LOCK_OWNER: u32 = 0x55_c27c;
const LANGUAGE: u32 = 0x55_c280;
const DEBUG_UNIT: u32 = 0x4e_61c0;
/// `"%c:\"`.
const DRIVE_FORMAT: u32 = 0x45_7054;
/// The allocator the cache comes from: a vtable pointer and a size class.
const ALLOCATOR: u32 = 0x45_08fc;

const YIELD: u32 = 0x2d_2084;
const SOUND_IDLE: u32 = 0x12_5d60;
const THREAD_ID: u32 = 0x2d_2234;
const APPEND: u32 = 0x12_2810;
const HAS_UNIT: u32 = 0x12_49f0;
const FORMAT: u32 = 0x11_c9c0;
const STRNCPY: u32 = 0x32_03e0;
const WSTRNCPY: u32 = 0x32_07ed;
const CACHED_ENTRY: u32 = 0x21_6800;
const WRITE_CALLBACK: u32 = 0x2a_cde0;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and [`fnv32`], so only the retail bytes bind.
    len: usize,
    hash: u32,
    /// Runs from the entry or from one of `pcs`.
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    /// The return addresses of its calls.
    pcs: &'static [u32],
    /// The callees it names; vtable calls are not listed.
    targets: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u32,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    pcs: &'static [u32],
    targets: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        pcs,
        targets,
    }
}

#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x21_5690, 137, 0x9aab_226c, initialize, &[0x21_569b, 0x21_5709, 0x21_570e], &[0x21_6440, 0x33_039a, 0x11_ca80]),
    site(0x21_5720, 11, 0xeb1e_bf8c, forget_device, &[], &[]),
    site(0x21_5730, 83, 0xf6f4_fbdc, dispose, &[0x21_5755, 0x21_575a], &[YIELD, SOUND_IDLE, 0x21_5810]),
    site(0x21_5790, 48, 0x9d11_4d70, make_up_to_date, &[0x21_57b8], &[0x21_64c0]),
    site(0x21_57c0, 31, 0x88bf_1313, from_main_menu, &[], &[0x21_6760]),
    site(0x21_57e0, 46, 0x028e_c4f5, memory_event, &[0x21_5801], &[0x21_5880]),
    site(0x21_5810, 110, 0xc9be_f93b, memory_dispose, &[0x21_583a, 0x21_5868], &[CACHED_ENTRY]),
    site(0x21_5880, 115, 0x9ae8_d597, memory_initialize, &[0x21_588a, 0x21_58b8], &[0x02_0670]),
    site(0x21_5b40, 12, 0x19f2_b46f, clear_record, &[], &[]),
    site(0x21_6060, 69, 0xa164_ee64, name_differs, &[0x21_6078, 0x21_6095], &[CACHED_ENTRY, 0x32_1ce4]),
    site(0x21_60b0, 112, 0x9db9_a60a, enclosing_directory, &[0x21_60dd, 0x21_60e2, 0x21_60f5, 0x21_6109], &[YIELD, SOUND_IDLE, CACHED_ENTRY, STRNCPY]),
    site(0x21_6120, 162, 0x26a6_b6d1, name_unique, &[0x21_6150, 0x21_6186, 0x21_61ac, 0x21_61b2], &[HAS_UNIT, 0x21_6da0, 0x21_6400, 0x33_0df2]),
    site(0x21_61d0, 106, 0x7cb5_e322, read_blocking, &[0x21_61ec, 0x21_6205, 0x21_620a], &[0x21_62b0, YIELD, SOUND_IDLE]),
    site(0x21_6240, 106, 0x1b03_c390, write_blocking, &[0x21_625c, 0x21_6275, 0x21_627a], &[0x21_73d0, YIELD, SOUND_IDLE]),
    site(0x21_63d0, 41, 0xe138_e88e, index_compare, &[], &[]),
    site(0x21_6400, 60, 0x8040_b10e, unit_path, &[0x21_640d, 0x21_6427], &[HAS_UNIT, FORMAT]),
    site(0x21_6440, 121, 0xb642_e476, ensure_directory, &[0x21_647d, 0x21_6487, 0x21_6494], &[0x13_7320, 0x13_68f0, 0x13_67d0]),
    site(0x21_68b0, 224, 0xde37_4c1c, update_entry, &[0x21_68c0], &[THREAD_ID]),
    site(0x21_6990, 76, 0x33c4_7f96, append_entry, &[], &[]),
    site(0x21_69e0, 101, 0x20e6_e28e, remove_entry, &[0x21_6a3e], &[0x32_0890]),
    site(0x21_6a50, 53, 0xa291_3bcb, variant_file_type, &[], &[]),
    site(0x21_6c40, 46, 0x5ac7_b9d1, block_count, &[0x21_6c61, 0x21_6c6d], &[0x21_6c70]),
    site(0x21_6c70, 102, 0x5e17_ba9a, block_count_direct, &[0x21_6ca2, 0x21_6cb6], &[FORMAT, 0x2d_5f65]),
    site(0x21_6ce0, 135, 0xab00_ec6f, blocks_available, &[0x21_6d18, 0x21_6d3d], &[FORMAT, 0x2d_5838]),
    site(0x21_6d70, 46, 0xf3b7_917f, full_path, &[0x21_6d7f, 0x21_6d92, 0x21_6d98], &[STRNCPY, 0x21_6b60, APPEND]),
    site(0x21_6da0, 167, 0x6e52_6c19, full_display_name, &[0x21_6dd0, 0x21_6dd9, 0x21_6deb, 0x21_6df8, 0x21_6e16, 0x21_6e32], &[0x21_6bd0, 0x1a_0120, 0x21_7a80, WSTRNCPY, 0x13_fa70]),
    site(0x21_7080, 92, 0x0909_4de7, add_default_variant, &[0x21_70b4], &[0x21_6a50]),
    site(0x21_7300, 111, 0x5d2f_778f, fixup_index, &[], &[]),
    site(0x21_7370, 87, 0x50ce_7118, lock_for_update, &[0x21_7376, 0x21_7395, 0x21_739a], &[THREAD_ID, YIELD, SOUND_IDLE]),
    site(0x21_73d0, 169, 0x8565_36c7, write_nonblocking, &[0x21_73f2, 0x21_73fd, 0x21_7415, 0x21_743d, 0x21_7451, 0x21_7465], &[CACHED_ENTRY, 0x21_6060, 0x21_7370, 0x2a_cf80, 0x2a_cf40, 0x2a_cee0]),
    site(0x21_7480, 34, 0x91da_69e3, file_size, &[], &[]),
    site(0x21_74b0, 110, 0x1953_fd83, read_auxiliary, &[0x21_74c7, 0x21_74d5, 0x21_7506], &[0x21_60b0, APPEND, 0x2a_da70]),
    site(0x21_7520, 110, 0xb05d_b49e, write_auxiliary, &[0x21_7537, 0x21_7545, 0x21_7576], &[0x21_60b0, APPEND, 0x2a_dec0]),
    site(0x21_7590, 133, 0x8033_a54a, count_saved_games, &[0x21_75b6, 0x21_75d4, 0x21_75ed, 0x21_7600, 0x21_760a], &[HAS_UNIT, FORMAT, 0x33_1125, 0x33_122f, 0x33_1276]),
    site(0x2a_ccd0, 142, 0x1bcb_6824, read_callback, &[0x2a_cd26, 0x2a_cd31, 0x2a_cd50], &[0x13_73c0, 0x13_7320, 0x2a_df70]),
    site(0x2a_cd60, 115, 0x687a_1fc8, queue_read, &[0x2a_cda0, 0x2a_cdc1], &[STRNCPY, 0x1a_17d0]),
    site(0x2a_cee0, 87, 0xa176_bb20, queue_write, &[0x2a_cf26], &[0x1a_17d0]),
    site(0x2a_cf40, 63, 0x59d0_8851, new_save_request, &[], &[]),
    site(0x2a_d380, 123, 0xd47f_93fa, read_chunk, &[0x2a_d3b2, 0x2a_d3d5], &[0x2d_2488, 0x2d_2241]),
    site(0x2a_d400, 123, 0xc040_26f7, write_chunk, &[0x2a_d432, 0x2a_d455], &[0x2d_2488, 0x2d_232e]),
    site(0x2a_d5b0, 54, 0x9540_d17b, close_files, &[0x2a_d5c1, 0x2a_d5db], &[0x2d_1f3a]),
    site(0x2a_d760, 83, 0x0e29_43b8, request_path, &[0x2a_d77a, 0x2a_d799, 0x2a_d7aa, 0x2a_d7b0], &[STRNCPY, 0x21_6b60, APPEND]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The queue also holds the callback passed in EDX for a later invocation.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.targets.iter().copied())
        .chain([WRITE_CALLBACK])
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown saved game slot routine at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.pcs.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate saved game slot routine or resume at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected saved game slot routine at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (site.run)(site.entry, cpu, &mut ctx.memory())
        });
        if !site.pcs.is_empty() {
            dispatch.implement_resumes(entry, site.pcs, move |cpu, ctx, pc| {
                (site.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// ---- instructions ----

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const DF: u32 = 1 << 10;
const OF: u32 = 1 << 11;

fn flags(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = c.eflags & !(written | undefined) | value & written;
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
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

fn cmp8(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a & 0xff, b & 0xff, 8);
}

fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a | b);
    a | b
}

/// `xor r, r`.
fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

/// An 8-bit logic result: SF comes from bit 7.
fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

/// `inc`, which preserves the carry.
fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which preserves the carry.
fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
    a.wrapping_sub(1)
}

/// AF, and OF past a count of one, are undefined after a shift.
fn shifted(c: &mut CpuAbi, r: u32, carry: u32, overflow: u32, n: u32) {
    let one = if n == 1 { OF } else { 0 };
    let value = carry * CF
        | overflow * OF
        | u32::from(r >> 31 != 0) * SF
        | u32::from(r == 0) * ZF
        | u32::from((r as u8).count_ones() % 2 == 0) * PF;
    flags(c, value, CF | PF | ZF | SF | one, AF | (OF & !one));
}

/// `shl a, n` with `0 < n < 32`.
fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a << n;
    let carry = (a >> (32 - n)) & 1;
    shifted(c, r, carry, (r >> 31) ^ carry, n);
    r
}

/// `shr a, n` with `0 < n < 32`.
fn shr(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a >> n;
    shifted(c, r, (a >> (n - 1)) & 1, a >> 31, n);
    r
}

/// `sar a, n` with `0 < n < 32`.
fn sar(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = ((a as i32) >> n) as u32;
    shifted(c, r, (a >> (n - 1)) & 1, 0, n);
    r
}

fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    flags(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

fn equal(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

fn carry(c: &CpuAbi) -> bool {
    c.eflags & CF != 0
}

fn sign(c: &CpuAbi) -> bool {
    c.eflags & SF != 0
}

fn less(c: &CpuAbi) -> bool {
    sign(c) != (c.eflags & OF != 0)
}

fn greater(c: &CpuAbi) -> bool {
    !equal(c) && !less(c)
}

fn low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn byte(g: &Guest, addr: u32) -> Fault<u32> {
    g.u8(addr).map(u32::from)
}

fn half(g: &Guest, addr: u32) -> Fault<u32> {
    g.read::<2>(addr).map(|b| u32::from(u16::from_le_bytes(b)))
}

fn set_byte(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.set_u8(addr, value as u8)
}

fn set_half(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.write(addr, (value as u16).to_le_bytes())
}

fn stride(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & DF == 0 {
        width
    } else {
        width.wrapping_neg()
    }
}

/// One `stos` of `width` bytes.
fn stos(c: &mut CpuAbi, g: &mut Guest, width: u32) -> Fault {
    match width {
        1 => set_byte(g, c.edi, c.eax)?,
        2 => set_half(g, c.edi, c.eax)?,
        _ => g.set_u32(c.edi, c.eax)?,
    }
    c.edi = c.edi.wrapping_add(stride(c, width));
    Ok(())
}

/// `rep stosd`, leaving `ecx` and `edi` where a fault stopped it.
fn fill(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    while c.ecx != 0 {
        stos(c, g, 4)?;
        c.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd`; a fault leaves ESI, EDI and ECX at the dword it stopped on.
fn copy(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let step = stride(c, 4);
    while c.ecx != 0 {
        let value = g.u32(c.esi)?;
        g.set_u32(c.edi, value)?;
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
}

/// `ret` after dropping `locals` bytes.
fn leave(c: &mut CpuAbi, g: &mut Guest, locals: u32, cleanup: u32) -> Step {
    c.esp = add(c, c.esp, locals);
    g.ret(c, cleanup)
}

/// `mov esp, ebp; pop ebp; ret cleanup`.
fn unframe(c: &mut CpuAbi, g: &mut Guest, cleanup: u32) -> Step {
    c.esp = c.ebp;
    c.ebp = pop(c, g)?;
    g.ret(c, cleanup)
}

/// `push ebp; mov ebp, esp; and esp, -8; sub esp, locals`.
fn frame(c: &mut CpuAbi, g: &mut Guest, locals: u32) -> Fault {
    push(c, g, c.ebp)?;
    c.ebp = c.esp;
    c.esp = and(c, c.esp, !7);
    c.esp = sub(c, c.esp, locals);
    Ok(())
}

// ---- lifetime ----

/// `0x215690`
fn initialize(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_569b => {
            c.eax = zero(c);
            c.edx = zero(c);
            c.ecx = 0x95;
            c.edi = 0x55_c030;
            fill(c, g)?;
            low8(&mut c.eax, 1);
            g.set_u32(0x51_e9f8, c.edx)?;
            g.set_u32(0x51_e9fc, c.edx)?;
            low8(&mut c.ecx, 0);
            test8(c, 0);
            set_byte(g, IDLE, c.eax)?;
            set_byte(g, 0x51_e9fc, c.eax)?;
            set_byte(g, STARTED, c.eax)?;
            set_byte(g, UNLOCKED, c.eax)?;
            c.eax = g.u32(0x47_ff38)?;
            cmp(c, c.eax, u32::MAX);
            set_byte(g, FLUSHED, c.ecx)?;
            g.set_u32(PENDING, 3)?;
            g.set_u32(DEVICE, u32::MAX)?;
            g.set_u32(0x55_c15c, 0x7b)?;
            set_byte(g, DISPOSED, c.ecx)?;
            c.edi = pop(c, g)?;
            if equal(c) {
                return g.call(c, 0x33_039a, 0x21_5709);
            }
            g.set_u32(LANGUAGE, c.eax)?;
            g.ret(c, 0)
        }
        0x21_5709 => g.call(c, 0x11_ca80, 0x21_570e),
        0x21_570e => {
            g.set_u32(0x47_ff38, c.eax)?;
            g.set_u32(LANGUAGE, c.eax)?;
            g.ret(c, 0)
        }
        _ => {
            push(c, g, c.edi)?;
            push(c, g, 0x45_7080)?;
            g.call(c, 0x21_6440, 0x21_569b)
        }
    }
}

/// `0x215720`
fn forget_device(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    g.set_u32(DEVICE, u32::MAX)?;
    g.ret(c, 0)
}

/// `0x215730`: wait for the queued work, then free the cache.
fn dispose(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x21_5755 {
        return g.call(c, SOUND_IDLE, 0x21_575a);
    }
    if pc != 0x21_575a {
        low8(&mut c.eax, byte(g, STARTED)?);
        test8(c, c.eax);
        if equal(c) {
            return Ok(TransferAbi::jump(0x21_5810));
        }
        low8(&mut c.eax, byte(g, IDLE)?);
        test8(c, c.eax);
        if equal(c) {
            low8(&mut c.eax, byte(g, IDLE)?);
            test8(c, c.eax);
            if equal(c) {
                return g.call(c, YIELD, 0x21_5755);
            }
        }
    } else {
        low8(&mut c.eax, byte(g, IDLE)?);
        test8(c, c.eax);
        if equal(c) {
            return g.call(c, YIELD, 0x21_5755);
        }
    }
    c.eax = zero(c);
    g.set_u32(0x51_e9f8, c.eax)?;
    g.set_u32(0x51_e9fc, c.eax)?;
    set_byte(g, STARTED, c.eax)?;
    g.set_u32(DEVICE, u32::MAX)?;
    Ok(TransferAbi::jump(0x21_5810))
}

/// `0x215790`
fn make_up_to_date(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x21_57b8 {
        let pending = g.u32(PENDING)?;
        g.set_u32(PENDING, pending & !1)?;
        and(c, pending, !1);
        return g.ret(c, 0);
    }
    low8(&mut c.eax, byte(g, STARTED)?);
    test8(c, c.eax);
    if !equal(c) {
        c.eax = g.u32(CACHE)?;
        test(c, c.eax);
        if !equal(c) {
            let pending = byte(g, PENDING)?;
            test8(c, pending & 1);
            if !equal(c) {
                c.eax = add(c, c.eax, LISTS);
                push(c, g, c.eax)?;
                c.eax = zero(c);
                return g.call(c, 0x21_64c0, 0x21_57b8);
            }
        }
    }
    g.ret(c, 0)
}

/// `0x2157c0`
fn from_main_menu(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.eax, u32::MAX);
    if !equal(c) {
        g.set_u32(DEVICE, c.eax)?;
    }
    c.eax = g.u32(CACHE)?;
    test(c, c.eax);
    if equal(c) {
        return g.ret(c, 0);
    }
    g.set_u32(c.eax, 0)?;
    Ok(TransferAbi::jump(0x21_6760))
}

/// `0x2157e0`: the memory pool's event 1 builds the cache.
fn memory_event(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc != 0x21_5801 {
        c.eax = g.u32(at(c.esp, 4))?;
        c.esp = sub(c, c.esp, 8);
        c.eax = dec(c, c.eax);
        if equal(c) {
            c.ecx = c.esp;
            g.set_u32(c.esp, ALLOCATOR)?;
            g.set_u32(at(c.esp, 4), 2)?;
            return g.call(c, 0x21_5880, 0x21_5801);
        }
    }
    set_byte(g, DISPOSED, 1)?;
    leave(c, g, 8, 4)
}

/// `0x215810`: flush the tracked files and give the cache back.
fn memory_dispose(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_583a => {
            c.esi = add(c, c.esi, 0x44);
            c.edi = dec(c, c.edi);
            if !equal(c) {
                return flush_one(c, g);
            }
            c.esi = pop(c, g)?;
            flushed(c, g)
        }
        0x21_5868 => {
            g.set_u32(CACHE, 0)?;
            disposed(c, g)
        }
        _ => {
            c.esp = sub(c, c.esp, 8);
            push(c, g, c.ebp)?;
            c.ebp = g.u32(CACHE)?;
            test(c, c.ebp);
            if equal(c) {
                return release(c, g);
            }
            push(c, g, c.edi)?;
            c.edi = g.u32(0x55_c160)?;
            test(c, c.edi);
            if !greater(c) {
                return flushed(c, g);
            }
            push(c, g, c.esi)?;
            c.esi = 0x55_c164;
            flush_one(c, g)
        }
    }
}

fn flush_one(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(c.esi)?;
    c.eax = at(c.esi, 4);
    g.call(c, CACHED_ENTRY, 0x21_583a)
}

fn flushed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_byte(g, FLUSHED, 1)?;
    c.edi = pop(c, g)?;
    release(c, g)
}

fn release(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.ebp);
    g.set_u32(at(c.esp, 4), ALLOCATOR)?;
    g.set_u32(at(c.esp, 8), 2)?;
    if equal(c) {
        return disposed(c, g);
    }
    push(c, g, c.ebp)?;
    c.ecx = at(c.esp, 8);
    let target = g.u32(ALLOCATOR + 4)?;
    g.call(c, target, 0x21_5868)
}

fn disposed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_byte(g, DISPOSED, 0)?;
    c.ebp = pop(c, g)?;
    leave(c, g, 8, 0)
}

/// `0x215880`: allocate the cache through the allocator at ECX.
fn memory_initialize(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_588a => {
            c.esi = c.eax;
            test(c, c.esi);
            if equal(c) {
                c.esi = zero(c);
                return adopt_cache(c, g);
            }
            push(c, g, 0x21_5b40)?;
            push(c, g, 0x1000)?;
            push(c, g, 0x40)?;
            c.ecx = at(c.esi, 0xbefc);
            g.set_u32(c.esi, 0)?;
            push(c, g, c.ecx)?;
            g.set_u32(at(c.esi, LISTS), 0)?;
            g.call(c, 0x02_0670, 0x21_58b8)
        }
        0x21_58b8 => adopt_cache(c, g),
        _ => {
            c.eax = g.u32(c.ecx)?;
            push(c, g, c.esi)?;
            push(c, g, 0x6_bf00)?;
            let target = g.u32(c.eax)?;
            g.call(c, target, 0x21_588a)
        }
    }
}

fn adopt_cache(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(0x55_c15c)?;
    g.set_u32(at(c.esi, 0x4_befc), c.edx)?;
    c.eax = g.u32(0x55_c15c)?;
    c.eax = inc(c, c.eax);
    c.eax = and(c, c.eax, 0x8000_01ff);
    g.set_u32(CACHE, c.esi)?;
    if sign(c) {
        c.eax = dec(c, c.eax);
        c.eax = or(c, c.eax, 0xffff_fe00);
        c.eax = inc(c, c.eax);
    }
    g.set_u32(0x55_c15c, c.eax)?;
    g.set_u32(PENDING, 3)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x215b40`
fn clear_record(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = c.ecx;
    set_byte(g, c.eax, 0)?;
    set_half(g, at(c.eax, 0x14), 0)?;
    g.ret(c, 0)
}

// ---- names and paths ----

/// `0x216060`: whether the cached display name differs from the one at ESI.
fn name_differs(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut differs = false;
    match pc {
        0x21_6078 => {
            test8(c, c.eax);
            if !equal(c) {
                cmp(c, c.esi, c.ebx);
                if !equal(c) {
                    sub_flags(c, half(g, c.esi)?, c.ebx & 0xffff, 16);
                    if !equal(c) {
                        push(c, g, 0x80)?;
                        c.eax = at(c.esp, 0x1c);
                        push(c, g, c.esi)?;
                        push(c, g, c.eax)?;
                        return g.call(c, 0x32_1ce4, 0x21_6095);
                    }
                }
            }
        }
        0x21_6095 => {
            c.esp = add(c, c.esp, 0xc);
            test(c, c.eax);
            low8(&mut c.eax, 1);
            differs = !equal(c);
        }
        _ => {
            c.esp = sub(c, c.esp, 0x40);
            push(c, g, c.ebx)?;
            c.ebx = zero(c);
            c.eax = at(c.esp, 4);
            set_byte(g, at(c.esp, 4), c.ebx)?;
            set_half(g, at(c.esp, 0x18), c.ebx)?;
            return g.call(c, CACHED_ENTRY, 0x21_6078);
        }
    }
    if !differs {
        low8(&mut c.eax, c.ebx);
    }
    c.ebx = pop(c, g)?;
    leave(c, g, 0x40, 0)
}

/// `0x2160b0`: copy the directory of the file indexed by EDI to ESI.
fn enclosing_directory(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_60dd => return g.call(c, SOUND_IDLE, 0x21_60e2),
        0x21_60e2 => {
            let idle = byte(g, IDLE)?;
            cmp8(c, idle, c.ebx);
            if equal(c) {
                return g.call(c, YIELD, 0x21_60dd);
            }
            return look_up(c, g);
        }
        0x21_60f5 => {
            test8(c, c.eax);
            if !equal(c) {
                push(c, g, 0x100)?;
                c.ecx = at(c.esp, 8);
                push(c, g, c.ecx)?;
                push(c, g, c.esi)?;
                return g.call(c, STRNCPY, 0x21_6109);
            }
        }
        0x21_6109 => {
            c.esp = add(c, c.esp, 0xc);
            set_byte(g, at(c.esi, 0xff), c.ebx)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, g)?;
            return leave(c, g, 0x40, 0);
        }
        _ => {
            c.esp = sub(c, c.esp, 0x40);
            c.eax = c.edi;
            push(c, g, c.ebx)?;
            c.eax = shr(c, c.eax, 0x15);
            c.ebx = zero(c);
            test8(c, c.eax & 1);
            if equal(c) {
                let idle = byte(g, IDLE)?;
                cmp8(c, idle, c.ebx);
                set_byte(g, at(c.esp, 4), c.ebx)?;
                set_half(g, at(c.esp, 0x18), c.ebx)?;
                if equal(c) {
                    let idle = byte(g, IDLE)?;
                    cmp8(c, idle, c.ebx);
                    if equal(c) {
                        return g.call(c, YIELD, 0x21_60dd);
                    }
                }
                return look_up(c, g);
            }
        }
    }
    low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    leave(c, g, 0x40, 0)
}

fn look_up(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = at(c.esp, 4);
    c.edx = c.edi;
    g.call(c, CACHED_ENTRY, 0x21_60f5)
}

/// `0x216120`: whether a save named by ESI can be created anew.
fn name_unique(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut unique = false;
    match pc {
        0x21_6150 => {
            test8(c, c.eax);
            if !equal(c) {
                c.eax = zero(c);
                set_byte(g, at(c.esp, 0x18), c.ebx)?;
                c.ecx = 0x3f;
                c.edi = at(c.esp, 0x19);
                fill(c, g)?;
                c.ecx = g.u32(at(c.ebp, 8))?;
                stos(c, g, 2)?;
                stos(c, g, 1)?;
                c.eax = g.u32(LANGUAGE)?;
                push(c, g, c.eax)?;
                push(c, g, c.esi)?;
                c.edi = at(c.esp, 0x120);
                set_half(g, at(c.esp, 0x120), c.ebx)?;
                return g.call(c, 0x21_6da0, 0x21_6186);
            }
        }
        0x21_6186 => {
            test8(c, c.eax);
            if !equal(c) {
                push(c, g, 0x100)?;
                c.ecx = at(c.esp, 0x1c);
                push(c, g, c.ecx)?;
                push(c, g, c.ebx)?;
                push(c, g, 3)?;
                c.edx = at(c.esp, 0x128);
                push(c, g, c.edx)?;
                push(c, g, 8)?;
                c.eax = at(c.esp, 0x28);
                c.ecx = zero(c);
                return g.call(c, 0x21_6400, 0x21_61ac);
            }
        }
        0x21_61ac => {
            push(c, g, c.eax)?;
            return g.call(c, 0x33_0df2, 0x21_61b2);
        }
        0x21_61b2 => {
            test(c, c.eax);
            low8(&mut c.eax, 1);
            unique = !equal(c);
        }
        _ => {
            frame(c, g, 0x210)?;
            push(c, g, c.ebx)?;
            c.ebx = zero(c);
            cmp(c, c.esi, c.ebx);
            push(c, g, c.edi)?;
            if !equal(c) {
                sub_flags(c, half(g, c.esi)?, c.ebx & 0xffff, 16);
                if !equal(c) {
                    let cache = g.u32(CACHE)?;
                    cmp(c, cache, c.ebx);
                    if !equal(c) {
                        c.edx = at(c.esp, 0xf);
                        c.ecx = zero(c);
                        return g.call(c, HAS_UNIT, 0x21_6150);
                    }
                }
            }
        }
    }
    if !unique {
        low8(&mut c.eax, c.ebx);
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    unframe(c, g, 4)
}

/// `0x2161d0`: read the file in EAX and wait for it.
fn read_blocking(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_61ec => {
            test8(c, c.eax);
            if equal(c) {
                low8(&mut c.eax, byte(g, at(c.esp, 3))?);
                return leave(c, g, 0x110, 4);
            }
            low8(&mut c.eax, byte(g, at(c.esp, 4))?);
            test8(c, c.eax);
            if equal(c) {
                low8(&mut c.eax, byte(g, at(c.esp, 4))?);
                test8(c, c.eax);
                if equal(c) {
                    return g.call(c, YIELD, 0x21_6205);
                }
            }
        }
        0x21_6205 => return g.call(c, SOUND_IDLE, 0x21_620a),
        0x21_620a => {
            low8(&mut c.eax, byte(g, at(c.esp, 4))?);
            test8(c, c.eax);
            if equal(c) {
                return g.call(c, YIELD, 0x21_6205);
            }
        }
        _ => {
            c.esp = sub(c, c.esp, 0x110);
            c.eax = at(c.esp, 4);
            push(c, g, c.eax)?;
            c.eax = g.u32(at(c.esp, 0x118))?;
            set_byte(g, at(c.esp, 7), 0)?;
            return g.call(c, 0x21_62b0, 0x21_61ec);
        }
    }
    finished(c, g)?;
    leave(c, g, 0x110, 4)
}

/// The queued operation's status at `[esp+4]`: AL is its error flag, and a
/// clean one records its code.
fn finished(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    low8(&mut c.eax, byte(g, at(c.esp, 6))?);
    test8(c, c.eax);
    if equal(c) {
        c.ecx = g.u32(at(c.esp, 8))?;
        g.set_u32(LAST_ERROR, c.ecx)?;
    }
    Ok(())
}

/// `0x216240`: write the file and wait for it.
fn write_blocking(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_625c => {
            test8(c, c.eax);
            if equal(c) {
                low8(&mut c.eax, c.ebx);
                c.ebx = pop(c, g)?;
                return leave(c, g, 0x10c, 4);
            }
            low8(&mut c.eax, byte(g, at(c.esp, 4))?);
            test8(c, c.eax);
            if equal(c) {
                low8(&mut c.eax, byte(g, at(c.esp, 4))?);
                test8(c, c.eax);
                if equal(c) {
                    return g.call(c, YIELD, 0x21_6275);
                }
            }
        }
        0x21_6275 => return g.call(c, SOUND_IDLE, 0x21_627a),
        0x21_627a => {
            low8(&mut c.eax, byte(g, at(c.esp, 4))?);
            test8(c, c.eax);
            if equal(c) {
                return g.call(c, YIELD, 0x21_6275);
            }
        }
        _ => {
            c.esp = sub(c, c.esp, 0x10c);
            push(c, g, c.ebx)?;
            c.eax = at(c.esp, 4);
            push(c, g, c.eax)?;
            c.eax = g.u32(at(c.esp, 0x118))?;
            push(c, g, c.ecx)?;
            push(c, g, c.edx)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            return g.call(c, 0x21_73d0, 0x21_625c);
        }
    }
    finished(c, g)?;
    c.ebx = pop(c, g)?;
    leave(c, g, 0x10c, 4)
}

/// `0x2163d0`: the `qsort` order of two file indices.
fn index_compare(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 4))?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    c.eax = c.ecx;
    c.edx = c.esi;
    c.eax = shr(c, c.eax, 0x15);
    c.edx = shr(c, c.edx, 0x15);
    c.edx ^= c.eax;
    logic_flags(c, c.edx);
    test8(c, c.edx & 1);
    if equal(c) {
        cmp(c, c.ecx, c.esi);
        let above = u32::from(greater(c));
        low8(&mut c.eax, above);
    } else {
        let low = c.eax & 1;
        low8(&mut c.eax, low);
        test8(c, c.eax);
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0xc)
}

/// `0x216400`: the drive path of the memory unit, or an empty string.
fn unit_path(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_640d => {
            test8(c, c.eax);
            if equal(c) {
                set_byte(g, c.esi, 0)?;
                c.eax = c.esi;
                c.esi = pop(c, g)?;
                c.ecx = pop(c, g)?;
                return g.ret(c, 4);
            }
            c.eax = byte(g, at(c.esp, 7))? as u8 as i8 as u32;
            push(c, g, c.edi)?;
            c.edi = half(g, at(c.esp, 0x10))? as u16 as i16 as u32;
            push(c, g, c.eax)?;
            push(c, g, DRIVE_FORMAT)?;
            g.call(c, FORMAT, 0x21_6427)
        }
        0x21_6427 => {
            c.esp = add(c, c.esp, 8);
            c.edi = pop(c, g)?;
            c.eax = c.esi;
            c.esi = pop(c, g)?;
            c.ecx = pop(c, g)?;
            g.ret(c, 4)
        }
        _ => {
            push(c, g, c.ecx)?;
            push(c, g, c.esi)?;
            c.edx = at(c.esp, 7);
            c.esi = c.eax;
            g.call(c, HAS_UNIT, 0x21_640d)
        }
    }
}

/// `0x216440`: create the directory unless it is there.
fn ensure_directory(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_647d => {
            c.eax = at(c.esp, 0x10);
            push(c, g, c.eax)?;
            return g.call(c, 0x13_68f0, 0x21_6487);
        }
        0x21_6487 => {
            test8(c, c.eax);
            if equal(c) {
                c.ebx = at(c.esp, 0x10);
                return g.call(c, 0x13_67d0, 0x21_6494);
            }
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            low8(&mut c.eax, c.ebx);
        }
        0x21_6494 => {
            test8(c, c.eax);
            if !equal(c) {
                low8(&mut c.eax, byte(g, at(c.esp, 0xf))?);
            }
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
        }
        _ => {
            frame(c, g, 0x114)?;
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.eax = zero(c);
            c.ecx = 0x44;
            c.edi = at(c.esp, 0x10);
            fill(c, g)?;
            c.edi = g.u32(at(c.ebp, 8))?;
            low8(&mut c.ebx, 1);
            c.esi = at(c.esp, 0x18);
            set_byte(g, at(c.esp, 0xf), c.ebx)?;
            g.set_u32(at(c.esp, 0x10), 0x6669_6c6f)?;
            set_half(g, at(c.esp, 0x16), 0xffff)?;
            return g.call(c, 0x13_7320, 0x21_647d);
        }
    }
    c.ebx = pop(c, g)?;
    unframe(c, g, 4)
}

// ---- the cache ----

/// The list of the controller in the index's bits 4 to 7, as `imul` leaves it
/// in `register`.
fn list_offset(c: &mut CpuAbi, index: u32) -> u32 {
    let slot = sar(c, index, 4);
    let slot = and(c, slot, 0xf);
    imul(c, slot, 0x4_0004)
}

/// Whether record EAX is one of the `count` in EDX, as retail tests it.
fn in_list(c: &mut CpuAbi) -> bool {
    cmp(c, c.eax, c.edx);
    if less(c) || equal(c) {
        return true;
    }
    cmp(c, c.edx, c.eax);
    equal(c)
}

/// `0x2168b0`: overwrite the cached record of the index on the stack with the
/// one at EAX.
fn update_entry(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc != 0x21_68c0 {
        push(c, g, c.ebx)?;
        push(c, g, c.ebp)?;
        c.ebp = g.u32(at(c.esp, 0xc))?;
        push(c, g, c.esi)?;
        c.esi = c.eax;
        low8(&mut c.ebx, 0);
        test8(c, 0);
        return g.call(c, THREAD_ID, 0x21_68c0);
    }
    low8(&mut c.ecx, byte(g, UNLOCKED)?);
    test8(c, c.ecx);
    if equal(c) {
        let index = g.u32(LOCK_INDEX)?;
        cmp(c, index, c.ebp);
        let mut mine = equal(c);
        if mine {
            let owner = g.u32(LOCK_OWNER)?;
            cmp(c, owner, c.eax);
            mine = !equal(c);
        }
        if !mine {
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            low8(&mut c.eax, c.ebx);
            c.ebx = pop(c, g)?;
            return g.ret(c, 4);
        }
    }
    c.ecx = g.u32(CACHE)?;
    test(c, c.ecx);
    push(c, g, c.edi)?;
    let mut written = None;
    if !equal(c) {
        c.eax = c.ebp;
        c.ebp = list_offset(c, c.ebp);
        let list = at(at(c.ecx, c.ebp), LISTS);
        c.edx = g.u32(list)?;
        c.eax = sar(c, c.eax, 8);
        c.eax = and(c, c.eax, 0x1fff);
        test(c, c.eax);
        c.ecx = list;
        if sign(c) {
            c.edx = zero(c);
        } else {
            c.edx = dec(c, c.edx);
        }
        if in_list(c) {
            c.eax = shl(c, c.eax, 6);
            c.edi = at(at(c.eax, c.ecx), 4);
            written = Some(1);
        }
    } else {
        low8(&mut c.eax, byte(g, FLUSHED)?);
        test8(c, c.eax);
        if !equal(c) {
            c.edx = g.u32(0x55_c160)?;
            c.edi = zero(c);
            test(c, c.edx);
            if greater(c) {
                c.ecx = 0x55_c164;
                loop {
                    c.eax = g.u32(c.ecx)?;
                    cmp(c, c.eax, u32::MAX);
                    if !equal(c) {
                        cmp(c, c.eax, c.ebp);
                        if equal(c) {
                            c.edi = imul(c, c.edi, 0x44);
                            c.edi = add(c, c.edi, 0x55_c168);
                            written = Some(c.ebx);
                            break;
                        }
                    }
                    c.edi = inc(c, c.edi);
                    c.ecx = add(c, c.ecx, 0x44);
                    cmp(c, c.edi, c.edx);
                    if !less(c) {
                        break;
                    }
                }
            }
        }
    }
    let result = if let Some(result) = written {
        c.ecx = 0x10;
        copy(c, g)?;
        result
    } else {
        c.ebx
    };
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    low8(&mut c.eax, result);
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

/// `0x216990`: add a record to controller ECX's list, returning its index.
fn append_entry(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(CACHE)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    test(c, c.edx);
    if equal(c) {
        return g.ret(c, 8);
    }
    c.ecx = imul(c, c.ecx, 0x4_0004);
    c.edx = at(at(c.ecx, c.edx), LISTS);
    c.ecx = g.u32(c.edx)?;
    cmp(c, c.ecx, 0x1000);
    if equal(c) {
        return g.ret(c, 8);
    }
    c.eax = at(c.ecx, 1);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 8))?;
    c.ecx = shl(c, c.ecx, 6);
    push(c, g, c.edi)?;
    c.edi = at(at(c.ecx, c.edx), 4);
    g.set_u32(c.edx, c.eax)?;
    c.ecx = 0x10;
    copy(c, g)?;
    c.ecx = g.u32(c.edx)?;
    c.edx = g.u32(at(c.esp, 0x10))?;
    c.ecx = dec(c, c.ecx);
    c.edi = pop(c, g)?;
    g.set_u32(c.edx, c.ecx)?;
    low8(&mut c.eax, 1);
    c.esi = pop(c, g)?;
    g.ret(c, 8)
}

/// `0x2169e0`: close the gap over the record of index ECX.
fn remove_entry(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x21_6a3e {
        c.esp = add(c, c.esp, 0xc);
        return shrink(c, g);
    }
    c.edx = g.u32(CACHE)?;
    test(c, c.edx);
    if equal(c) {
        return g.ret(c, 0);
    }
    c.eax = c.ecx;
    c.ecx = list_offset(c, c.ecx);
    c.eax = sar(c, c.eax, 8);
    push(c, g, c.esi)?;
    c.eax = and(c, c.eax, 0x1fff);
    test(c, c.eax);
    c.esi = at(at(c.ecx, c.edx), LISTS);
    c.ecx = g.u32(c.esi)?;
    if less(c) {
        c.edx = zero(c);
    } else {
        c.edx = at(c.ecx, u32::MAX);
    }
    if in_list(c) {
        c.edx = at(c.ecx, u32::MAX);
        cmp(c, c.eax, c.edx);
        if !less(c) {
            return shrink(c, g);
        }
        c.edx = c.eax;
        c.ecx = sub(c, c.ecx, c.eax);
        c.edx = shl(c, c.edx, 6);
        c.ecx = dec(c, c.ecx);
        c.edx = at(at(c.edx, c.esi), 4);
        c.ecx = shl(c, c.ecx, 6);
        push(c, g, c.ecx)?;
        c.eax = at(c.edx, 0x40);
        push(c, g, c.eax)?;
        push(c, g, c.edx)?;
        return g.call(c, 0x32_0890, 0x21_6a3e);
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

fn shrink(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let count = g.u32(c.esi)?;
    g.set_u32(c.esi, count.wrapping_sub(1))?;
    dec(c, count);
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x217080`: append the variant on the stack to the default list.
fn add_default_variant(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x21_70b4 {
        g.set_u32(at(c.esp, 8), c.eax)?;
        c.eax = g.u32(c.edx)?;
        c.ecx = at(c.eax, 1);
        c.eax = imul(c, c.eax, 0x1e4);
        g.set_u32(c.edx, c.ecx)?;
        c.edi = at(at(c.eax, c.edx), 4);
        c.ecx = 0x79;
        c.esi = at(c.esp, 8);
        copy(c, g)?;
    } else {
        frame(c, g, 0x1e8)?;
        c.edx = g.u32(CACHE)?;
        test(c, c.edx);
        push(c, g, c.esi)?;
        push(c, g, c.edi)?;
        if !equal(c) {
            let count = g.u32(c.edx)?;
            cmp(c, count, 0x65);
            if !equal(c) {
                c.esi = g.u32(at(c.ebp, 8))?;
                c.ecx = 0x4c;
                c.edi = at(c.esp, 0xc);
                c.eax = at(c.esp, 0xc);
                copy(c, g)?;
                return g.call(c, 0x21_6a50, 0x21_70b4);
            }
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    unframe(c, g, 4)
}

/// `0x217300`: the index EAX becomes once index ECX is deleted.
fn fixup_index(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = c.eax;
    c.edx = shr(c, c.edx, 0x15);
    test8(c, c.edx & 1);
    if !equal(c) {
        return g.ret(c, 0);
    }
    push(c, g, c.edi)?;
    c.edi = g.u32(CACHE)?;
    test(c, c.edi);
    if !equal(c) {
        push(c, g, c.esi)?;
        c.esi = c.eax;
        c.edx = c.ecx;
        c.esi = sar(c, c.esi, 4);
        c.edx = sar(c, c.edx, 4);
        c.esi = and(c, c.esi, 0xf);
        c.edx = and(c, c.edx, 0xf);
        cmp(c, c.edx, c.esi);
        if equal(c) {
            c.edx = c.eax;
            c.edx = sar(c, c.edx, 8);
            c.ecx = sar(c, c.ecx, 8);
            c.edx = and(c, c.edx, 0x1fff);
            c.ecx = and(c, c.ecx, 0x1fff);
            cmp(c, c.edx, c.ecx);
            if greater(c) {
                c.ecx = g.u32(at(c.edi, 0x4_befc))?;
                c.ecx = and(c, c.ecx, 0x1ff);
                c.ecx = shl(c, c.ecx, 0x12);
                c.esi = and(c, c.esi, 0xf);
                c.ecx = or(c, c.ecx, c.esi);
                c.edx = shl(c, c.edx, 8);
                c.ecx = shl(c, c.ecx, 4);
                c.edx = dec(c, c.edx);
                c.edx = and(c, c.edx, 0x1f_ff00);
                c.eax = and(c, c.eax, 0xf);
                c.ecx = or(c, c.ecx, c.edx);
                c.ecx = or(c, c.ecx, c.eax);
                c.eax = c.ecx;
            }
        }
        c.esi = pop(c, g)?;
    }
    c.edi = pop(c, g)?;
    g.ret(c, 0)
}

// ---- locks, sizes and space ----

/// `0x217370`: take the metadata lock for an index.
fn lock_for_update(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_7376 => {
            c.esi = c.eax;
            low8(&mut c.eax, byte(g, UNLOCKED)?);
            test8(c, c.eax);
            if equal(c) {
                low8(&mut c.eax, byte(g, UNLOCKED)?);
                test8(c, c.eax);
                if equal(c) {
                    return g.call(c, YIELD, 0x21_7395);
                }
            }
        }
        0x21_7395 => return g.call(c, SOUND_IDLE, 0x21_739a),
        0x21_739a => {
            low8(&mut c.eax, byte(g, UNLOCKED)?);
            test8(c, c.eax);
            if equal(c) {
                return g.call(c, YIELD, 0x21_7395);
            }
        }
        _ => {
            push(c, g, c.esi)?;
            return g.call(c, THREAD_ID, 0x21_7376);
        }
    }
    c.eax = g.u32(at(c.esp, 8))?;
    c.ecx = g.u32(at(c.esp, 0xc))?;
    g.set_u32(LOCK_OWNER, c.esi)?;
    set_byte(g, UNLOCKED, 0)?;
    g.set_u32(LOCK_INDEX, c.eax)?;
    g.set_u32(c.ecx, UNLOCKED)?;
    c.esi = pop(c, g)?;
    g.ret(c, 8)
}

/// The bytes a saved file of the type in EAX takes, left in EAX.
fn size_of_type(c: &mut CpuAbi) {
    test(c, c.eax);
    if equal(c) {
        c.eax = 0x1e0;
        return;
    }
    c.ecx = zero(c);
    cmp(c, c.eax, 9);
    let small = u32::from(equal(c) || less(c));
    low8(&mut c.ecx, small);
    c.ecx = dec(c, c.ecx);
    c.ecx = and(c, c.ecx, 0x1_5b88);
    c.ecx = add(c, c.ecx, 0x130);
    c.eax = c.ecx;
}

/// `0x217480`
fn file_size(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    size_of_type(c);
    g.ret(c, 0)
}

/// `0x216c40`
fn block_count(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc != 0x21_6c40 {
        return g.ret(c, 0);
    }
    let resume = if c.eax == 0 { 0x21_6c6d } else { 0x21_6c61 };
    size_of_type(c);
    push(c, g, c.eax)?;
    g.call(c, 0x21_6c70, resume)
}

/// `mov al, cl; and al, 1; neg al; sbb al, al; and eax, 0x75; test cl, 1`: the
/// letter `u` on a debug machine with a memory unit drive, else zero.
fn unit_letter(c: &mut CpuAbi) {
    let low = c.eax & 1;
    low8(&mut c.eax, low);
    test8(c, c.eax);
    let set = c.eax & 0xff;
    cmp8(c, 0, set);
    sub_flags(c, 0, u32::from(carry(c)), 8);
    low8(&mut c.eax, if set != 0 { 0xff } else { 0 });
    c.eax = and(c, c.eax, 0x75);
    test8(c, c.ecx & 1);
}

/// Format `letter:\` with the letter in AL.
fn format_drive(c: &mut CpuAbi, g: &mut Guest, buffer: u32, resume: u32) -> Step {
    push(c, g, c.esi)?;
    c.eax = c.eax as u8 as i8 as u32;
    push(c, g, c.edi)?;
    push(c, g, c.eax)?;
    push(c, g, DRIVE_FORMAT)?;
    c.edi = 8;
    c.esi = at(c.esp, buffer);
    g.call(c, FORMAT, resume)
}

fn drive_formatted(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.esp = add(c, c.esp, 8);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    Ok(())
}

/// `0x216c70`: the 16 KiB blocks a file of the size on the stack takes.
fn block_count_direct(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_6ca2 => {
            drive_formatted(c, g)?;
            cluster_size(c, g)
        }
        0x21_6cb6 => {
            c.edx = c.eax.wrapping_mul(3);
            c.eax = g.u32(at(c.esp, 0xc))?;
            c.eax = at(at(c.eax, c.edx.wrapping_mul(2)), 0x3fff);
            c.edx = ((c.eax as i32) >> 31) as u32;
            c.edx = and(c, c.edx, 0x3fff);
            c.eax = add(c, c.eax, c.edx);
            c.eax = sar(c, c.eax, 0xe);
            leave(c, g, 8, 4)
        }
        _ => {
            low8(&mut c.ecx, byte(g, DEBUG_UNIT)?);
            low8(&mut c.eax, c.ecx);
            c.esp = sub(c, c.esp, 8);
            unit_letter(c);
            if equal(c) {
                set_byte(g, c.esp, 0)?;
                return cluster_size(c, g);
            }
            format_drive(c, g, 0x10, 0x21_6ca2)
        }
    }
}

fn cluster_size(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.esp;
    push(c, g, c.ecx)?;
    g.call(c, 0x2d_5f65, 0x21_6cb6)
}

/// `0x216ce0`: whether the drive has EAX 16 KiB blocks free.
fn blocks_available(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_6d18 => {
            drive_formatted(c, g)?;
            free_space(c, g)
        }
        0x21_6d3d => {
            test(c, c.eax);
            let mut enough = false;
            if !equal(c) {
                c.ecx = g.u32(at(c.esp, 0x10))?;
                c.eax = c.ebx;
                c.edx = ((c.eax as i32) >> 31) as u32;
                cmp(c, c.ecx, c.edx);
                if !carry(c) {
                    enough = !equal(c);
                    if !enough {
                        c.edx = g.u32(at(c.esp, 0xc))?;
                        cmp(c, c.edx, c.eax);
                        enough = !carry(c);
                    }
                }
            }
            c.eax = if enough { 1 } else { zero(c) };
            c.ebx = pop(c, g)?;
            leave(c, g, 0x20, 0)
        }
        _ => {
            low8(&mut c.ecx, byte(g, DEBUG_UNIT)?);
            c.eax = shl(c, c.eax, 0xe);
            c.esp = sub(c, c.esp, 0x20);
            push(c, g, c.ebx)?;
            c.ebx = c.eax;
            low8(&mut c.eax, c.ecx);
            unit_letter(c);
            if equal(c) {
                set_byte(g, at(c.esp, 4), 0)?;
                return free_space(c, g);
            }
            format_drive(c, g, 0x14, 0x21_6d18)
        }
    }
}

fn free_space(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = at(c.esp, 0x14);
    push(c, g, c.ecx)?;
    c.edx = at(c.esp, 0x20);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x14);
    push(c, g, c.eax)?;
    c.ecx = at(c.esp, 0x10);
    push(c, g, c.ecx)?;
    g.call(c, 0x2d_5838, 0x21_6d3d)
}

/// `0x216d70`: the root in EAX with the file name of the type in ECX.
fn full_path(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_6d7f => {
            c.ecx = g.u32(at(c.esp, 0x14))?;
            c.esp = add(c, c.esp, 0xc);
            set_byte(g, at(c.esi, 0xff), 0)?;
            g.call(c, 0x21_6b60, 0x21_6d92)
        }
        0x21_6d92 => {
            push(c, g, c.eax)?;
            g.call(c, APPEND, 0x21_6d98)
        }
        0x21_6d98 => {
            low8(&mut c.eax, 1);
            c.esi = pop(c, g)?;
            g.ret(c, 4)
        }
        _ => {
            push(c, g, c.esi)?;
            push(c, g, 0x100)?;
            c.esi = c.ecx;
            push(c, g, c.eax)?;
            push(c, g, c.esi)?;
            g.call(c, STRNCPY, 0x21_6d7f)
        }
    }
}

/// `0x216da0`: the display name at EDI, with the language's prefix for the
/// default files.
fn full_display_name(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_6dd0 => {
            c.ebx = c.eax;
            c.eax = c.edx;
            g.call(c, 0x1a_0120, 0x21_6dd9)
        }
        0x21_6dd9 => {
            test8(c, c.eax);
            if equal(c) {
                c.ebx = pop(c, g)?;
                return append_name(c, g);
            }
            push(c, g, c.esi)?;
            c.esi = at(c.esp, 0xc);
            c.edx = c.ebp;
            c.ecx = c.ebx;
            g.call(c, 0x21_7a80, 0x21_6deb)
        }
        0x21_6deb => {
            push(c, g, 0x7f)?;
            c.eax = at(c.esp, 0x10);
            push(c, g, c.eax)?;
            push(c, g, c.edi)?;
            g.call(c, WSTRNCPY, 0x21_6df8)
        }
        0x21_6df8 => {
            c.edx = g.u32(0x47_0054)?;
            c.esi = zero(c);
            c.esp = add(c, c.esp, 0xc);
            c.ecx = 0x80;
            c.eax = c.edi;
            set_half(g, at(c.edi, 0xfe), c.esi)?;
            g.call(c, 0x13_fa70, 0x21_6e16)
        }
        0x21_6e16 => {
            set_half(g, at(c.edi, 0xfe), c.esi)?;
            c.esi = pop(c, g)?;
            c.ebx = pop(c, g)?;
            append_name(c, g)
        }
        0x21_6e32 => {
            set_half(g, at(c.edi, 0xfe), 0)?;
            low8(&mut c.eax, 1);
            c.ebp = pop(c, g)?;
            leave(c, g, 0x200, 8)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x200);
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 0x20c))?;
            cmp(c, c.ebp, u32::MAX);
            set_half(g, c.edi, 0)?;
            set_half(g, at(c.esp, 4), 0)?;
            if !equal(c) {
                c.edx = g.u32(DEVICE)?;
                cmp(c, c.edx, u32::MAX);
                if !equal(c) {
                    push(c, g, c.ebx)?;
                    return g.call(c, 0x21_6bd0, 0x21_6dd0);
                }
            }
            append_name(c, g)
        }
    }
}

fn append_name(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x208))?;
    c.ecx = 0x80;
    c.eax = c.edi;
    g.call(c, 0x13_fa70, 0x21_6e32)
}

/// `0x216a50`: the file type of the game variant at EAX.
fn variant_file_type(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.eax, 0x44))?;
    c.ecx = dec(c, c.ecx);
    let target = g.u32(at(0x21_6a88, c.ecx.wrapping_mul(4)))?;
    c.eax = match target {
        0x21_6a5b => 7,
        0x21_6a61 => 8,
        0x21_6a67 => 1,
        0x21_6a6d => 4,
        0x21_6a73 => 2,
        0x21_6a79 => 9,
        0x21_6a7f => 5,
        other => return Ok(TransferAbi::jump(other)),
    };
    g.ret(c, 0)
}

// ---- queued operations ----

/// `0x2173d0`: queue a write of the file indexed by EDI.
fn write_nonblocking(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_73f2 => {
            test8(c, c.eax);
            if !equal(c) {
                c.edx = c.edi;
                return g.call(c, 0x21_6060, 0x21_73fd);
            }
        }
        0x21_73fd => {
            test8(c, c.eax);
            if !equal(c) {
                c.eax = g.u32(CACHE)?;
                test(c, c.eax);
                if !equal(c) {
                    c.eax = at(c.esp, 0x58);
                    push(c, g, c.eax)?;
                    push(c, g, c.edi)?;
                    return g.call(c, 0x21_7370, 0x21_7415);
                }
            } else {
                c.eax = at(c.ebp, 8);
                test(c, c.eax);
                if !equal(c) {
                    c.edx = at(c.esp, 0xc);
                    c.ecx = c.edi;
                    return g.call(c, 0x2a_cf40, 0x21_7451);
                }
            }
        }
        0x21_7415 => {
            c.eax = at(c.ebp, 8);
            test(c, c.eax);
            if !equal(c) {
                c.ecx = g.u32(at(c.esp, 0x58))?;
                c.edx = g.u32(CACHE)?;
                push(c, g, c.ecx)?;
                c.edx = add(c, c.edx, 0x4_bf00);
                push(c, g, c.edx)?;
                c.ecx = at(c.esp, 0x14);
                push(c, g, c.ecx)?;
                push(c, g, c.eax)?;
                c.ecx = c.esi;
                c.eax = c.edi;
                return g.call(c, 0x2a_cf80, 0x21_743d);
            }
        }
        0x21_743d | 0x21_7451 => {
            test(c, c.eax);
            if !equal(c) {
                c.ecx = g.u32(at(c.esp, 0x54))?;
                c.eax = g.u32(at(c.esp, 0x50))?;
                push(c, g, c.ebp)?;
                low8(&mut c.edx, 0);
                test8(c, 0);
                return g.call(c, 0x2a_cee0, 0x21_7465);
            }
        }
        0x21_7465 => {
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.ebx = pop(c, g)?;
            return leave(c, g, 0x40, 0xc);
        }
        _ => {
            c.esp = sub(c, c.esp, 0x40);
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 0x54))?;
            push(c, g, c.esi)?;
            c.esi = c.eax;
            c.ebx = zero(c);
            c.eax = at(c.esp, 0xc);
            c.edx = c.edi;
            set_byte(g, at(c.esp, 0xc), c.ebx)?;
            set_half(g, at(c.esp, 0x20), c.ebx)?;
            return g.call(c, CACHED_ENTRY, 0x21_73f2);
        }
    }
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    leave(c, g, 0x40, 0xc)
}

/// `0x2174b0` and `0x217520`: name the auxiliary file in the save's directory
/// and queue the transfer.
fn auxiliary(
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
    [named, appended, queued]: [u32; 3],
    queue: u32,
) -> Step {
    if pc == named {
        test8(c, c.eax);
        if equal(c) {
            c.esi = pop(c, g)?;
            low8(&mut c.eax, c.ebx);
            c.ebx = pop(c, g)?;
            return leave(c, g, 0x100, 0x14);
        }
        push(c, g, 0x45_705c)?;
        return g.call(c, APPEND, appended);
    }
    if pc == appended {
        c.eax = g.u32(at(c.esp, 0x118))?;
        c.ecx = g.u32(at(c.esp, 0x114))?;
        c.edx = g.u32(at(c.esp, 0x110))?;
        c.esi = g.u32(at(c.esp, 0x11c))?;
        push(c, g, c.ebx)?;
        push(c, g, c.eax)?;
        c.eax = g.u32(at(c.esp, 0x114))?;
        push(c, g, c.ecx)?;
        push(c, g, c.edx)?;
        push(c, g, c.eax)?;
        c.eax = at(c.esp, 0x1c);
        return g.call(c, queue, queued);
    }
    if pc == queued {
        c.esi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        return leave(c, g, 0x100, 0x14);
    }
    c.esp = sub(c, c.esp, 0x100);
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.ebx = zero(c);
    c.esi = at(c.esp, 8);
    set_byte(g, at(c.esp, 8), c.ebx)?;
    g.call(c, 0x21_60b0, named)
}

/// `0x2174b0`
fn read_auxiliary(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    auxiliary(pc, c, g, [0x21_74c7, 0x21_74d5, 0x21_7506], 0x2a_da70)
}

/// `0x217520`
fn write_auxiliary(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    auxiliary(pc, c, g, [0x21_7537, 0x21_7545, 0x21_7576], 0x2a_dec0)
}

/// `0x217590`: how many saves the memory unit at ECX holds.
fn count_saved_games(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x21_75b6 => {
            test8(c, c.eax);
            if equal(c) {
                set_byte(g, at(c.esp, 0xc), c.ebx)?;
                return find_first(c, g);
            }
            c.ecx = byte(g, at(c.esp, 0xb))? as u8 as i8 as u32;
            push(c, g, c.edi)?;
            push(c, g, c.ecx)?;
            push(c, g, DRIVE_FORMAT)?;
            c.edi = 8;
            c.esi = at(c.esp, 0x18);
            g.call(c, FORMAT, 0x21_75d4)
        }
        0x21_75d4 => {
            c.esp = add(c, c.esp, 8);
            c.edi = pop(c, g)?;
            find_first(c, g)
        }
        0x21_75ed => {
            c.esi = c.eax;
            cmp(c, c.esi, u32::MAX);
            if equal(c) {
                return counted(c, g);
            }
            find_next(c, g)
        }
        0x21_7600 => {
            test(c, c.eax);
            if !equal(c) {
                return find_next(c, g);
            }
            push(c, g, c.esi)?;
            g.call(c, 0x33_1276, 0x21_760a)
        }
        0x21_760a => counted(c, g),
        _ => {
            c.esp = sub(c, c.esp, 0x350);
            c.eax = zero(c);
            push(c, g, c.ebx)?;
            g.set_u32(at(c.esp, 9), c.eax)?;
            set_half(g, at(c.esp, 0xd), c.eax)?;
            c.ebx = zero(c);
            push(c, g, c.esi)?;
            c.edx = at(c.esp, 0xb);
            set_byte(g, at(c.esp, 0xc), c.ebx)?;
            set_byte(g, at(c.esp, 0x13), c.eax)?;
            g.call(c, HAS_UNIT, 0x21_75b6)
        }
    }
}

fn find_first(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = at(c.esp, 0x14);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x10);
    push(c, g, c.eax)?;
    g.call(c, 0x33_1125, 0x21_75ed)
}

fn find_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = at(c.esp, 0x14);
    push(c, g, c.ecx)?;
    push(c, g, c.esi)?;
    c.ebx = inc(c, c.ebx);
    g.call(c, 0x33_122f, 0x21_7600)
}

fn counted(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.eax = c.ebx;
    c.ebx = pop(c, g)?;
    leave(c, g, 0x350, 0)
}

/// `0x2accd0`: the queued read's work, on the request in its second argument.
fn read_callback(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x2a_cd26 => add_name(c, g),
        0x2a_cd31 => {
            c.edx = g.u32(at(c.ebx, 0xc))?;
            c.ecx = g.u32(c.ebx)?;
            let bits = byte(g, at(c.esp, 0x14))? | 1;
            set_byte(g, at(c.esp, 0x14), bits)?;
            test8(c, bits);
            c.eax = zero(c);
            low8(&mut c.eax, byte(g, at(c.ebx, 8))?);
            push(c, g, c.edx)?;
            c.edx = at(c.esp, 0x14);
            push(c, g, c.eax)?;
            c.eax = g.u32(at(c.ebx, 4))?;
            push(c, g, c.ecx)?;
            push(c, g, c.edx)?;
            g.call(c, 0x2a_df70, 0x2a_cd50)
        }
        0x2a_cd50 => {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.eax = 1;
            c.ebx = pop(c, g)?;
            unframe(c, g, 0xc)
        }
        _ => {
            frame(c, g, 0x114)?;
            push(c, g, c.ebx)?;
            c.ebx = g.u32(at(c.ebp, 0xc))?;
            c.eax = g.u32(at(c.ebx, 0xc))?;
            set_byte(g, at(c.eax, 2), 0)?;
            c.ecx = g.u32(at(c.ebx, 0xc))?;
            g.set_u32(at(c.ecx, 4), 4)?;
            push(c, g, c.esi)?;
            c.esi = g.u32(at(c.ebx, 0xc))?;
            push(c, g, c.edi)?;
            c.eax = zero(c);
            c.ecx = 0x44;
            c.edi = at(c.esp, 0x10);
            fill(c, g)?;
            low8(&mut c.eax, byte(g, at(c.esp, 0x14))?);
            c.esi = add(c, c.esi, 8);
            test8(c, c.eax & 1);
            g.set_u32(at(c.esp, 0x10), 0x6669_6c6f)?;
            set_half(g, at(c.esp, 0x16), 0xffff)?;
            if !equal(c) {
                c.ecx = at(c.esp, 0x18);
                return g.call(c, 0x13_73c0, 0x2a_cd26);
            }
            add_name(c, g)
        }
    }
}

fn add_name(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = c.esi;
    c.esi = at(c.esp, 0x18);
    g.call(c, 0x13_7320, 0x2a_cd31)
}

/// `movss xmm0, [0x45dbcc]`: the progress a queued operation starts at.
fn load_progress(c: &mut CpuAbi, g: &Guest) -> Fault {
    c.xmm[0] = u128::from(g.u32(0x45_dbcc)?).to_le_bytes();
    Ok(())
}

fn low_xmm0(c: &CpuAbi) -> u32 {
    u128::from_le_bytes(c.xmm[0]) as u32
}

/// `0x2acd60`: queue a read into the request at ESI.
fn queue_read(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x2a_cda0 => {
            c.esp = add(c, c.esp, 0xc);
            push(c, g, 2)?;
            c.ecx = at(c.esp, 0xc);
            set_byte(g, at(c.edi, 0xff), c.ebx)?;
            push(c, g, c.ecx)?;
            c.ebx = c.esi;
            c.eax = 0x10;
            c.edx = 0x2a_ccd0;
            g.call(c, 0x1a_17d0, 0x2a_cdc1)
        }
        0x2a_cdc1 => {
            c.edx = zero(c);
            cmp(c, c.eax, u32::MAX);
            let done = u32::from(!equal(c));
            low8(&mut c.edx, done);
            c.edi = pop(c, g)?;
            low8(&mut c.eax, c.edx);
            c.ebx = pop(c, g)?;
            leave(c, g, 0x10, 4)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x10);
            load_progress(c, g)?;
            push(c, g, c.ebx)?;
            push(c, g, c.edi)?;
            g.set_u32(at(c.esp, 8), c.eax)?;
            c.eax = g.u32(at(c.esp, 0x1c))?;
            push(c, g, 0x100)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            push(c, g, c.eax)?;
            c.edi = at(c.esi, 8);
            set_byte(g, at(c.esi, 1), c.ebx)?;
            push(c, g, c.edi)?;
            g.set_u32(at(c.esp, 0x18), c.ecx)?;
            set_byte(g, at(c.esp, 0x1c), c.edx)?;
            g.set_u32(at(c.esp, 0x20), c.esi)?;
            set_byte(g, at(c.esi, 2), c.ebx)?;
            g.set_u32(at(c.esi, 0x108), low_xmm0(c))?;
            g.call(c, STRNCPY, 0x2a_cda0)
        }
    }
}

/// `0x2acee0`: queue a write of the request on the stack.
fn queue_write(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x2a_cf26 {
        c.ecx = zero(c);
        cmp(c, c.eax, u32::MAX);
        let done = u32::from(!equal(c));
        low8(&mut c.ecx, done);
        low8(&mut c.eax, c.ecx);
        c.ebx = pop(c, g)?;
        return leave(c, g, 0x10, 4);
    }
    c.esp = sub(c, c.esp, 0x10);
    load_progress(c, g)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 0x18))?;
    g.set_u32(at(c.esp, 4), c.eax)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    set_byte(g, at(c.ebx, 1), c.eax)?;
    set_byte(g, at(c.ebx, 2), c.eax)?;
    push(c, g, 2)?;
    c.eax = at(c.esp, 8);
    set_byte(g, at(c.esp, 0x10), c.edx)?;
    push(c, g, c.eax)?;
    c.eax = 0x10;
    c.edx = WRITE_CALLBACK;
    g.set_u32(at(c.esp, 0x10), c.ecx)?;
    g.set_u32(at(c.esp, 0x18), c.ebx)?;
    g.set_u32(at(c.ebx, 0x108), low_xmm0(c))?;
    g.call(c, 0x1a_17d0, 0x2a_cf26)
}

/// `0x2acf40`: a new save's request at EAX for index ECX, named from EDX.
fn new_save_request(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    g.set_u32(c.eax, c.ecx)?;
    c.ecx = zero(c);
    set_byte(g, at(c.eax, 4), c.ecx)?;
    set_half(g, at(c.eax, 0x18), c.ecx)?;
    push(c, g, c.edi)?;
    set_half(g, at(c.eax, 0x44), c.ecx)?;
    c.edi = at(c.eax, 4);
    for offset in [0x66, 0x7a, 0x7c] {
        set_byte(g, at(c.eax, offset), c.ecx)?;
    }
    g.set_u32(at(c.eax, 0x80), c.ecx)?;
    g.set_u32(at(c.eax, 0x8c), c.ecx)?;
    c.ecx = 0x10;
    c.esi = c.edx;
    g.set_u32(at(c.eax, 0x9c), 6)?;
    copy(c, g)?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

/// The next chunk of the request at ESI: seek its handle to the offset, move
/// at most 128 KiB, and advance.
fn chunk(
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
    [sought, moved]: [u32; 2],
    transfer: u32,
    handle: u32,
    offset: u32,
) -> Step {
    let mut done = false;
    if pc == sought {
        let expected = g.u32(at(c.esi, offset))?;
        cmp(c, c.eax, expected);
        if equal(c) {
            c.edx = g.u32(at(c.esi, 0x8c))?;
            c.eax = g.u32(at(c.esi, handle))?;
            push(c, g, 0)?;
            c.ecx = at(c.esp, 0xc);
            push(c, g, c.ecx)?;
            push(c, g, c.edi)?;
            push(c, g, c.edx)?;
            push(c, g, c.eax)?;
            return g.call(c, transfer, moved);
        }
    } else if pc == moved {
        test(c, c.eax);
        if !equal(c) {
            c.ecx = g.u32(at(c.esp, 8))?;
            cmp(c, c.edi, c.ecx);
            done = equal(c);
            if done {
                c.edx = g.u32(at(c.esi, offset))?;
                c.edx = add(c, c.edx, c.ecx);
            }
        }
    } else {
        push(c, g, c.ecx)?;
        c.ecx = g.u32(at(c.esi, offset))?;
        c.eax = g.u32(at(c.esi, 0x90))?;
        push(c, g, c.ebx)?;
        c.eax = sub(c, c.eax, c.ecx);
        low8(&mut c.ebx, 0);
        test8(c, 0);
        cmp(c, c.eax, 0x2_0000);
        push(c, g, c.edi)?;
        c.edi = c.eax;
        if !carry(c) {
            c.edi = 0x2_0000;
        }
        c.eax = g.u32(at(c.esi, handle))?;
        push(c, g, 0)?;
        push(c, g, 0)?;
        push(c, g, c.ecx)?;
        push(c, g, c.eax)?;
        return g.call(c, 0x2d_2488, sought);
    }
    c.edi = pop(c, g)?;
    if done {
        low8(&mut c.eax, 1);
        g.set_u32(at(c.esi, offset), c.edx)?;
    } else {
        low8(&mut c.eax, c.ebx);
    }
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x2ad380`
fn read_chunk(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    chunk(pc, c, g, [0x2a_d3b2, 0x2a_d3d5], 0x2d_2241, 0x84, 0x94)
}

/// `0x2ad400`
fn write_chunk(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    chunk(pc, c, g, [0x2a_d432, 0x2a_d455], 0x2d_232e, 0x88, 0x98)
}

/// `0x2ad5b0`: close the request's handles. Retail clears the first slot for
/// the second handle too.
fn close_files(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x2a_d5db {
        g.set_u32(at(c.esi, 0x84), u32::MAX)?;
        return g.ret(c, 0);
    }
    if pc == 0x2a_d5c1 {
        g.set_u32(at(c.esi, 0x84), u32::MAX)?;
    } else {
        c.eax = g.u32(at(c.esi, 0x84))?;
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            push(c, g, c.eax)?;
            return g.call(c, 0x2d_1f3a, 0x2a_d5c1);
        }
    }
    c.eax = g.u32(at(c.esi, 0x88))?;
    test(c, c.eax);
    if equal(c) {
        return g.ret(c, 0);
    }
    push(c, g, c.eax)?;
    g.call(c, 0x2d_1f3a, 0x2a_d5db)
}

/// `0x2ad760`: the full path at ECX of the request at EAX.
fn request_path(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x2a_d77a => {
            c.esp = add(c, c.esp, 0xc);
            set_byte(g, at(c.esi, 0xff), 0)?;
            c.esi = pop(c, g)?;
            g.ret(c, 0)
        }
        0x2a_d799 => {
            c.esp = add(c, c.esp, 0xc);
            c.ecx = c.edi;
            set_byte(g, at(c.esi, 0xff), 0)?;
            g.call(c, 0x21_6b60, 0x2a_d7aa)
        }
        0x2a_d7aa => {
            push(c, g, c.eax)?;
            g.call(c, APPEND, 0x2a_d7b0)
        }
        0x2a_d7b0 => {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            g.ret(c, 0)
        }
        _ => {
            push(c, g, c.esi)?;
            c.esi = c.ecx;
            low8(&mut c.ecx, byte(g, at(c.eax, 0x7c))?);
            test8(c, c.ecx);
            if !equal(c) {
                push(c, g, 0x100)?;
                push(c, g, 0x45_acf0)?;
                push(c, g, c.esi)?;
                return g.call(c, STRNCPY, 0x2a_d77a);
            }
            push(c, g, c.edi)?;
            c.edi = g.u32(at(c.eax, 0x3c))?;
            push(c, g, 0x100)?;
            c.eax = add(c, c.eax, 4);
            push(c, g, c.eax)?;
            push(c, g, c.esi)?;
            g.call(c, STRNCPY, 0x2a_d799)
        }
    }
}

#[cfg(test)]
mod tests;
