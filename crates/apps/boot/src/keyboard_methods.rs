//! The virtual keyboard screen (loading, layout, drawing, input, text editing
//! and the finished-name dispatch) as native Rust. Guest memory is read and
//! written in the retail order, registers and flags are left as the original
//! leaves them. The switches read the guest's jump tables, so an unknown arm
//! jumps where retail jumps. The four contexts that create a player profile
//! stay guest code.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use sim_bridge::net_world::{MenuClan, online_menu_get_clan};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:virtual-keyboard";
pub(crate) const NAME: &str = "Virtual keyboard";

/// The 5 by 11 grid of key codes the cursor moves over.
const KEY_GRID: u32 = 0x44_a9bc;
/// Per context 8 bytes: the accept rules, then a further check or zero.
const CONTEXT_RULES: u32 = 0x44_a9f8;
/// The key labels, one table of 47 string ids per shift state.
const SYMBOL_LABELS: u32 = 0x44_a540;
const ACCENT_LABELS: u32 = 0x44_a600;
const ACCENT_SHIFT_LABELS: u32 = 0x44_a6c0;
const EXTRA_LABELS: u32 = 0x44_a780;
const PLAIN_LABELS: u32 = 0x44_a840;
const SHIFT_LABELS: u32 = 0x44_a900;
const CONTEXT_JUMPS: u32 = 0x23_7baf;
const DONE_JUMPS: u32 = 0x23_84e3;
/// The frame clock.
const CLOCK: u32 = 0x54_d5b8;
const CONTROLLER_PROFILE: u32 = 0x54_e49c;

const GET_NEXT_KEY: u32 = 0x237e06;
const RESET: u32 = 0x237a74;
const SET_TEXT: u32 = 0x2381de;
const VALIDATE: u32 = 0x238114;
const BUTTON: u32 = 0x2382d6;
const INSERT: u32 = 0x238932;
const CLEAR_SELECTED: u32 = 0x2389c7;
const BACKSPACE: u32 = 0x238a05;
const MOVE_CURSOR: u32 = 0x238a63;
const SHIFT: u32 = 0x238aa6;
const VALID_GAMERTAG: u32 = 0x238ce9;
const PRECACHE: u32 = 0x238de7;
const LOAD_VARIANT_OPTIONS: u32 = 0x23764f;
const LOAD_PROFILE_EDIT: u32 = 0x237713;
const LOAD: u32 = 0x23784f;
const CONSTRUCT: u32 = 0x23788f;

const ALLOCATE: u32 = 0x1a47fd;
const SHOW_SCREEN: u32 = 0x147f6d;
const SCREEN: u32 = 0x22eeee;
const FIND_WIDGET: u32 = 0x22edb8;
const SET_STRING: u32 = 0x253b1a;
const DRAW_BITMAP: u32 = 0x235e5e;
const COPY_WIDE: u32 = 0x13fac0;
const WIDE_LENGTH: u32 = 0x320870;
const MOVE_MEMORY: u32 = 0x320890;
const EDIT_SOUND: u32 = 0x236299;
const NAME_TAKEN: u32 = 0x216120;
const IS_IN_SET: u32 = 0x321cc2;
const IS_SPACE: u32 = 0x321e15;
const PROFILE_INDEX: u32 = 0x1a2c81;
const PREPARE_LOAD: u32 = 0x149f49;
const NARROW: u32 = 0x13fb90;
const COPY_BYTES: u32 = 0x3203e0;
const SEND_INVITE: u32 = 0x148893;

type Step = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    /// The direct callees.
    calls: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        calls,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x23760b, 24, 0x82bfccb5cf5f1c05, construct_item, &[0x237619], &[0x253c8b]),
    site(0x23763f, 10, 0xf84d31bfae1ae2cf, destroy_item, &[0x237647], &[0x19b8b1]),
    site(LOAD_VARIANT_OPTIONS, 62, 0x10c888f5e27d8c6f, load_variant_options, &[0x23765b, 0x237677, 0x237686], &[ALLOCATE, 0x23768d, SHOW_SCREEN]),
    site(LOAD_PROFILE_EDIT, 69, 0x311353452b75bced, load_profile_edit, &[0x23771f, 0x23773b, 0x237751], &[ALLOCATE, 0x237758, SHOW_SCREEN]),
    site(0x237797, 95, 0x174d5fefbc8a6f3d, handle_item_event, &[0x2377ab, 0x2377c0, 0x2377e9, 0x2377f1], &[SCREEN, BUTTON, 0x215e60, 0x22ec73]),
    site(0x2377f6, 89, 0x140b35bfc8933f01, bitmap_index, &[0x2377fd], &[SCREEN, 0x254173]),
    site(LOAD, 64, 0x84f0b6ee940f3b1a, load_keyboard, &[0x23785b, 0x237878, 0x237888], &[ALLOCATE, CONSTRUCT, SHOW_SCREEN]),
    site(CONSTRUCT, 201, 0xe9af9683963e32fb, construct, &[0x2378a9, 0x23790a], &[0x22f5ca, 0x20670]),
    site(0x237976, 34, 0xd98cbb2626d4c6bb, destroy, &[0x237991, 0x237996], &[0x318d0, 0x1473d0]),
    site(0x237998, 220, 0x6617a4b16aba771b, initialize, &[0x2379ad, 0x237a02, 0x237a09, 0x237a15, 0x237a21, 0x237a2d, 0x237a39, 0x237a40], &[0x1480ff, 0x22f8df, 0x22e315, PRECACHE, RESET]),
    site(RESET, 315, 0x6a2835d4535b2a14, reset, &[0x237a8b, 0x237b83, 0x237b8f, 0x237b9c, 0x237baa], &[FIND_WIDGET, SET_TEXT, SET_STRING]),
    site(0x237c04, 514, 0x57f3222dff545fb4, render, &[0x237c1b, 0x237c24, 0x237cad, 0x237d1c, 0x237d26, 0x237dad, 0x237dff], &[FIND_WIDGET, 0x238cba, 0x253ab4, DRAW_BITMAP, 0x236235, 0x253a73]),
    site(GET_NEXT_KEY, 292, 0x5cdf62cb95e10014, next_key, &[0x237e37, 0x237e6f, 0x237ea4, 0x237eda], &[]),
    site(0x237f2a, 380, 0x1401fd6725fbea17, handle_event, &[0x237f7c, 0x237f93, 0x237fad, 0x237fbf, 0x237fc8, 0x237fe9, 0x237ff6, 0x238004, 0x238063, 0x238086, 0x23809e], &[MOVE_CURSOR, BACKSPACE, INSERT, BUTTON, SHIFT, COPY_WIDE, 0x2300ea, GET_NEXT_KEY, PRECACHE]),
    site(0x2380a6, 26, 0x1422b0d90406b7aa, variant_name_taken, &[0x2380bc], &[NAME_TAKEN]),
    site(0x2380c0, 22, 0xdb6c5171e6ad3171, profile_name_taken, &[0x2380d2], &[NAME_TAKEN]),
    site(0x2380d6, 62, 0x0cf319e3ac656ceb, variant_name_is_unique, &[0x2380f1, 0x238104], &[0x320e1a, NAME_TAKEN]),
    site(VALIDATE, 202, 0xca8711bf7c8bed4a, validate, &[0x238154, 0x23816f, 0x2381b5, 0x2381c3], &[0x321e23, IS_SPACE, VALID_GAMERTAG]),
    site(SET_TEXT, 248, 0x5c745468d8797183, set_text, &[0x238213, 0x238222, 0x2382bb], &[COPY_WIDE, WIDE_LENGTH]),
    site(BUTTON, 609, 0xecd96c269aed9c3a, button, &[0x23831d, 0x23832d, 0x238347, 0x23834e, 0x238360, 0x238371, 0x238391, 0x238422, 0x238476, 0x23847d, 0x238484, 0x23848d, 0x238496, 0x23849f, 0x2384a7, 0x2384ae, 0x2384b5, 0x2384be, 0x2384c7, 0x2384e0], &[MOVE_CURSOR, INSERT, BACKSPACE, SHIFT, 0x140420, VALIDATE, 0x19b527, 0x238537, 0x2385d6, 0x238642, 0x2386c5, 0x238742, 0x2387a5, 0x2387fe, 0x23882f, 0x2388a1, 0x238922, 0x238bf1, 0x22e957]),
    site(0x238742, 99, 0x6ca35485e58e0f9a, edit_profile_name, &[0x23875a, 0x238779, 0x238789, 0x23879a, 0x23879f], &[PROFILE_INDEX, COPY_WIDE, 0x120e20, 0x120df0, 0x148bff]),
    site(0x2387a5, 89, 0xf97be2c51d2fbcf6, new_variant_name, &[0x2387d0, 0x2387ef, 0x2387fa], &[COPY_WIDE, PREPARE_LOAD]),
    site(0x2387fe, 49, 0x6450f4818417cb88, edit_variant_name, &[0x238823, 0x238828], &[COPY_WIDE, 0x148a58]),
    site(0x23882f, 114, 0x40c6af96a73ec4b0, invite_friend, &[0x23884b, 0x238861, 0x238873, 0x238894, 0x23889a], &[NARROW, COPY_BYTES, SEND_INVITE, PREPARE_LOAD]),
    site(0x2388a1, 129, 0x87261a9790045a4c, invite_clanmate, &[0x2388cc, 0x2388e2, 0x2388f4, 0x238915, 0x23891b], &[NARROW, COPY_BYTES, SEND_INVITE, PREPARE_LOAD]),
    site(0x238922, 16, 0xe35a16af56839ab9, name_squad, &[0x23892f], &[0x199bef]),
    site(INSERT, 149, 0xe7e285e516dfa34f, insert, &[0x238942, 0x238952, 0x238982, 0x2389a9, 0x2389b1, 0x2389bf], &[CLEAR_SELECTED, WIDE_LENGTH, MOVE_MEMORY, SHIFT, EDIT_SOUND]),
    site(CLEAR_SELECTED, 62, 0x6df1af6fe650847e, clear_selected, &[0x2389f1], &[COPY_WIDE]),
    site(BACKSPACE, 94, 0x818dd786484f5431, backspace, &[0x238a0d, 0x238a3d], &[CLEAR_SELECTED, MOVE_MEMORY, EDIT_SOUND]),
    site(MOVE_CURSOR, 67, 0xd32f20a8ffa51a04, move_cursor, &[0x238aa3], &[EDIT_SOUND]),
    site(SHIFT, 331, 0xff83813822dea412, shift, &[0x238bdb], &[0x2541b2]),
    site(0x238bf1, 48, 0x923a7827e9c400f3, create_clan, &[0x238bfa, 0x238c08, 0x238c1e], &[PROFILE_INDEX, 0xabe60, 0x1487c3]),
    site(0x238c21, 72, 0x7801bf86eab26ef0, invoke, &[0x238c48, 0x238c4e, 0x238c64], &[PREPARE_LOAD, SET_TEXT]),
    site(0x238c69, 81, 0xd93c215bb05b5076, invoke_for_variant, &[0x238c90, 0x238c96, 0x238cac], &[PREPARE_LOAD, SET_TEXT]),
    site(0x238cba, 47, 0xa1602c3486f8f0c9, update_text, &[0x238cca, 0x238cdf, 0x238ce7], &[FIND_WIDGET]),
    site(VALID_GAMERTAG, 254, 0x20956070009e8d80, valid_gamertag, &[0x238d17, 0x238d51, 0x238d65, 0x238d76, 0x238d91, 0x238da8], &[IS_IN_SET, IS_SPACE]),
    site(PRECACHE, 91, 0xd3d22454074898ef, precache, &[0x238e0f, 0x238e1d, 0x238e29, 0x238e36], &[0x22f871, 0x1a0180, 0x22d2b7, 0x13ee20]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // Constructors, load continuations and validators are also passed by address.
    SITES.iter().flat_map(|s| s.calls.iter().copied()).chain([
        0x23760b,
        0x23763f,
        LOAD_VARIANT_OPTIONS,
        LOAD,
        0x2b80b9,
        0x2b80c9,
        0x1a2cb7,
        0x2380a6,
        0x2380c0,
        0x2380d6,
    ])
}

/// Installs every keyboard root or, when one is refused, none of them.
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    require_shift(dispatch, roots)?;
    let mut sites = Vec::new();
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown keyboard function at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
                && !sites.iter().any(|s: &&Site| s.entry == entry),
            "duplicate keyboard function or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected keyboard function at {entry:#x}"
        );
        sites.push(site);
    }
    for site in sites {
        register(dispatch, site);
    }
    Ok(())
}

/// `BUTTON` runs the `0x238acf`, `0x238af8` and `0x238b21` shift states in
/// place, and their calls return to `0x238bdb`, which only `SHIFT` implements.
fn require_shift(dispatch: &Dispatch, roots: &[Root]) -> Result<()> {
    let wanted = |entry| {
        roots
            .iter()
            .any(|r| r.feature == FEATURE && r.entry == entry)
    };
    ensure!(
        !wanted(BUTTON) || wanted(SHIFT) || dispatch.override_name(SHIFT) == Some(NAME),
        "keyboard function {BUTTON:#x} needs {SHIFT:#x} installed for its resume"
    );
    Ok(())
}

fn register(dispatch: &mut Dispatch, site: &'static Site) {
    let (entry, run) = (site.entry, site.run);
    dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
        run(entry, cpu, &mut ctx.memory())
    });
    if !site.resumes.is_empty() {
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            let transfer = run(pc, cpu, &mut ctx.memory())?;
            Ok(finish_pulse(cpu, ctx, transfer))
        });
    }
    dispatch.mark_context_only(entry);
}

fn invalid(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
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

fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 16);
}

fn cmp8(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 8);
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

fn test16(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u16 as i16 as u32);
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, a: u32, width: u32) -> u32 {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    sub_flags(c, a, 1, width);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

/// `inc r16` or `inc m16`: ZF, SF, PF, AF and OF of the word; CF is kept.
fn inc16(c: &mut CpuAbi, a: u32) {
    let result = a.wrapping_add(1) & 0xffff;
    let flags = u32::from((result as u8).count_ones() % 2 == 0) << 2
        | (a ^ 1 ^ result) & 0x10
        | u32::from(result == 0) << 6
        | u32::from(result & 0x8000 != 0) << 7
        | u32::from(result == 0x8000) << 11;
    c.eflags = c.eflags & !0x8d4 | flags;
    c.eflags_defined |= 0x8d4;
}

/// `shl a, n` with `1 < n < 32`: OF and AF are undefined, and zero.
fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a << n;
    logic_flags(c, r);
    c.eflags = c.eflags & !0x811 | (a >> (32 - n)) & 1;
    c.eflags_defined = c.eflags_defined & !0x810 | 1;
    r
}

/// `imul r, imm`: CF and OF say whether the product was cut; the other status
/// flags are undefined, and zero.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let cut = u32::from(wide != i64::from(wide as i32));
    c.eflags = c.eflags & !0x8d5 | cut * 0x801;
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
    wide as u32
}

fn set_low(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

fn set_word(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn byte(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(addr)?.into())
}

fn signed_byte(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(addr)? as i8 as u32)
}

fn word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u16::from_le_bytes(m.read(addr)?).into())
}

fn signed_word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(m.read(addr)?) as u32)
}

fn set_byte(m: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u8(addr, value as u8)
}

fn store_word(m: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
    m.write(addr, (value as u16).to_le_bytes())
}

/// `base+offset`, with a negative `offset`.
fn below(base: u32, offset: u32) -> u32 {
    base.wrapping_sub(offset)
}

fn plus(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// Push `args` in order.
fn pushes(c: &mut CpuAbi, m: &mut Guest, args: &[u32]) -> Result<(), GuestFault> {
    for &value in args {
        push(c, m, value)?;
    }
    Ok(())
}

/// `push ebp; mov ebp, esp; sub esp, locals`.
fn enter(c: &mut CpuAbi, m: &mut Guest, locals: u32) -> Result<(), GuestFault> {
    push(c, m, c.ebp)?;
    c.ebp = c.esp;
    if locals != 0 {
        c.esp = sub(c, c.esp, locals);
    }
    Ok(())
}

fn leave(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    Ok(())
}

fn construct_item(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x23760b => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            pushes(c, m, &[0, u32::MAX])?;
            c.eax = c.esi;
            m.call(c, 0x253c8b, 0x237619)
        }
        0x237619 => {
            m.set_u32(c.esi, 0x45_9b58)?;
            c.eax = c.esi;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

fn destroy_item(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x23763f => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            m.call(c, 0x19b8b1, 0x237647)
        }
        0x237647 => {
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

/// `push size; call allocate` after saving EBX and EDI.
fn allocate_screen(c: &mut CpuAbi, m: &mut Guest, size: u32, resume: u32) -> Step {
    pushes(c, m, &[c.ebx, c.edi, size])?;
    m.call(c, ALLOCATE, resume)
}

/// `test eax, eax; mov ebx, [esp+0Ch]`, then the window index in ECX. False
/// when the allocation failed.
fn screen_arguments(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    test(c, c.eax);
    c.ebx = m.u32(plus(c.esp, 0xc))?;
    if c.eax == 0 {
        c.edi = zero(c);
        return Ok(false);
    }
    c.ecx = zero(c);
    set_word(&mut c.ecx, word(m, plus(c.ebx, 2))?);
    Ok(true)
}

/// Mark the new screen (or fault on a null one) and show it.
fn show_screen(c: &mut CpuAbi, m: &mut Guest, extra: bool, resume: u32) -> Step {
    set_byte(m, plus(c.edi, 0x6c), 1)?;
    if extra {
        set_byte(m, plus(c.edi, 0x9b4), 1)?;
    }
    m.call(c, SHOW_SCREEN, resume)
}

fn shown(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// The two settings screens a finished name leads to.
fn load_options(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
    size: u32,
    construct: u32,
    [allocated, constructed, done]: [u32; 3],
    extra: bool,
) -> Step {
    if pc == allocated {
        if !screen_arguments(c, m)? {
            return show_screen(c, m, extra, done);
        }
        c.edi = c.eax;
        let (first, second) = (plus(c.ebx, 8), plus(c.ebx, 4));
        push(c, m, c.ecx)?;
        let value = m.u32(first)?;
        push(c, m, value)?;
        let value = m.u32(second)?;
        push(c, m, value)?;
        m.call(c, construct, constructed)
    } else if pc == constructed {
        c.edi = c.eax;
        show_screen(c, m, extra, done)
    } else if pc == done {
        shown(c, m)
    } else {
        allocate_screen(c, m, size, allocated)
    }
}

fn load_variant_options(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let resumes = [0x23765b, 0x237677, 0x237686];
    load_options(pc, c, m, 0x9b4, 0x23768d, resumes, false)
}

fn load_profile_edit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let resumes = [0x23771f, 0x23773b, 0x237751];
    load_options(pc, c, m, 0x9b8, 0x237758, resumes, true)
}

fn load_keyboard(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        LOAD => allocate_screen(c, m, 0x3db8, 0x23785b),
        0x23785b => {
            if !screen_arguments(c, m)? {
                return show_screen(c, m, false, 0x237888);
            }
            push(c, m, c.esi)?;
            c.esi = c.eax;
            push(c, m, c.ecx)?;
            let value = m.u32(plus(c.ebx, 8))?;
            push(c, m, value)?;
            let value = m.u32(plus(c.ebx, 4))?;
            push(c, m, value)?;
            m.call(c, CONSTRUCT, 0x237878)
        }
        0x237878 => {
            c.edi = c.eax;
            c.esi = pop(c, m)?;
            show_screen(c, m, false, 0x237888)
        }
        0x237888 => shown(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `rep stosd` of ECX zero-extended EAX values, then `stosw`.
fn clear_block(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let down = c.eflags & 0x400 != 0;
    let step = |size: u32| if down { size.wrapping_neg() } else { size };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(step(4));
        c.ecx -= 1;
    }
    store_word(m, c.edi, c.eax)?;
    c.edi = c.edi.wrapping_add(step(2));
    Ok(())
}

/// `0x23788f(esi = screen, channel, window, controller)`.
fn construct(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        CONSTRUCT => {
            pushes(c, m, &[c.ebx, c.edi])?;
            for n in 0..3 {
                let value = m.u32(plus(c.esp, 0x14))?;
                push(c, m, value)?;
                if n == 0 {
                    c.edi = c.esi;
                }
            }
            push(c, m, 0xa7)?;
            m.call(c, 0x22f5ca, 0x2378a9)
        }
        0x2378a9 => {
            for offset in [0x610, 0x614] {
                m.set_u32(plus(c.esi, offset), u32::MAX)?;
                logic_flags(c, u32::MAX);
            }
            c.eax = zero(c);
            pushes(c, m, &[0x23760b, 0x2f])?;
            m.set_u32(plus(c.esi, 0x818), c.eax)?;
            m.set_u32(plus(c.esi, 0x81c), c.eax)?;
            store_word(m, plus(c.esi, 0x820), c.eax)?;
            store_word(m, plus(c.esi, 0x826), c.eax)?;
            set_byte(m, plus(c.esi, 0x828), c.eax)?;
            c.ebx = 0x100;
            push(c, m, c.ebx)?;
            c.eax = plus(c.esi, 0x82c);
            push(c, m, c.eax)?;
            m.set_u32(c.esi, 0x45_9ba0)?;
            store_word(m, plus(c.esi, 0x822), 4)?;
            store_word(m, plus(c.esi, 0x824), 10)?;
            m.call(c, 0x20670, 0x23790a)
        }
        0x23790a => {
            m.set_u32(plus(c.esi, 0x372c), u32::MAX)?;
            logic_flags(c, u32::MAX);
            c.edx = plus(c.esi, 0x3730);
            c.eax = zero(c);
            c.ecx = 0x1a1;
            c.edi = c.edx;
            clear_block(c, m)?;
            c.ecx = zero(c);
            c.eax = plus(c.esi, 0x834);
            let controller = word(m, plus(c.esp, 0x14))?;
            set_word(&mut c.edi, controller);
            loop {
                store_word(m, plus(c.eax, 0xf0), c.ecx)?;
                store_word(m, c.eax, c.edi)?;
                c.ecx = inc(c, c.ecx);
                c.eax = add(c, c.eax, c.ebx);
                cmp16(c, c.ecx, 0x2f);
                if c.ecx as u16 >= 0x2f {
                    break;
                }
            }
            c.eax = zero(c);
            c.ecx = 0x1a1;
            c.edi = c.edx;
            clear_block(c, m)?;
            c.edi = pop(c, m)?;
            c.eax = c.esi;
            c.ebx = pop(c, m)?;
            m.ret(c, 0xc)
        }
        _ => Err(invalid(pc)),
    }
}

fn destroy(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x237976 => {
            pushes(c, m, &[c.esi, 0x23763f, 0x2f])?;
            c.esi = c.eax;
            push(c, m, 0x100)?;
            c.eax = plus(c.esi, 0x82c);
            push(c, m, c.eax)?;
            m.call(c, 0x318d0, 0x237991)
        }
        0x237991 => m.call(c, 0x1473d0, 0x237996),
        0x237996 => {
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

/// Fill the next of the four label sets, resuming at `resume`.
fn precache_labels(c: &mut CpuAbi, m: &mut Guest, table: u32, resume: u32) -> Step {
    pushes(c, m, &[c.esi, table, c.ebx])?;
    m.call(c, PRECACHE, resume)
}

/// `0x237998(ecx = screen)`, one stack argument.
fn initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x237998 => {
            enter(c, m, 0x124)?;
            push(c, m, c.ebx)?;
            c.ebx = c.ecx;
            push(c, m, c.esi)?;
            c.esi = m.u32(plus(c.ebx, 0x70))?;
            m.call(c, 0x1480ff, 0x2379ad)
        }
        0x2379ad => {
            cmp(c, c.eax, u32::MAX);
            let listed = c.eax != u32::MAX;
            push(c, m, 0x2f)?;
            c.esi = pop(c, m)?;
            if !listed {
                return lay_out(c, m);
            }
            push(c, m, c.edi)?;
            c.edx = zero(c);
            c.eax = below(c.ebp, 0x124);
            m.set_u32(below(c.ebp, 0x5c), c.eax)?;
            push(c, m, 0x14)?;
            c.eax = zero(c);
            c.ecx = pop(c, m)?;
            c.edi = below(c.ebp, 0x50);
            for (offset, value) in [
                (0x68, c.edx),
                (0x64, 1),
                (0x60, c.esi),
                (0x58, c.edx),
                (0x54, c.edx),
            ] {
                m.set_u32(below(c.ebp, offset), value)?;
            }
            let step = if c.eflags & 0x400 != 0 {
                u32::MAX - 3
            } else {
                4
            };
            while c.ecx != 0 {
                m.set_u32(c.edi, c.eax)?;
                c.edi = c.edi.wrapping_add(step);
                c.ecx -= 1;
            }
            c.ecx = zero(c);
            c.eax = plus(c.ebx, 0x82c);
            c.edi = pop(c, m)?;
            loop {
                let slot = below(c.ebp, 0x124).wrapping_add(c.ecx.wrapping_mul(4));
                m.set_u32(slot, c.eax)?;
                c.ecx = inc(c, c.ecx);
                c.eax = add(c, c.eax, 0x100);
                cmp(c, c.ecx, c.esi);
                if c.ecx >= c.esi {
                    break;
                }
            }
            c.eax = below(c.ebp, 0x68);
            c.ecx = c.ebx;
            m.call(c, 0x22f8df, 0x237a02)
        }
        0x237a02 => lay_out(c, m),
        0x237a09 => precache_labels(c, m, SHIFT_LABELS, 0x237a15),
        0x237a15 => precache_labels(c, m, SYMBOL_LABELS, 0x237a21),
        0x237a21 => precache_labels(c, m, EXTRA_LABELS, 0x237a2d),
        0x237a2d => precache_labels(c, m, ACCENT_LABELS, 0x237a39),
        0x237a39 => {
            c.eax = c.ebx;
            m.call(c, RESET, 0x237a40)
        }
        0x237a40 => {
            c.eax = m.u32(plus(c.ebx, 0x610))?;
            let rules = byte(m, CONTEXT_RULES.wrapping_add(c.eax.wrapping_mul(8)))?;
            test8(c, rules & 0xa);
            let offsets = if rules & 0xa == 0 {
                [0x369a, 0x359a]
            } else {
                [0x349a, 0x339a]
            };
            for offset in offsets {
                set_byte(m, plus(c.ebx, offset), 0)?;
            }
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 4)
        }
        _ => Err(invalid(pc)),
    }
}

fn lay_out(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = c.ebx;
    m.call(c, 0x22e315, 0x237a09)
}

/// `0x237a74(eax = screen)`: the title, help and default text of the context.
fn reset(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        RESET => {
            enter(c, m, 0)?;
            pushes(c, m, &[c.ecx, c.ebx, c.esi, c.edi])?;
            c.esi = zero(c);
            push(c, m, c.esi)?;
            c.ebx = c.eax;
            pushes(c, m, &[3, 6])?;
            c.ecx = c.ebx;
            m.call(c, FIND_WIDGET, 0x237a8b)
        }
        0x237a8b => {
            m.set_u32(below(c.ebp, 4), c.eax)?;
            c.eax = m.u32(plus(c.ebx, 0x610))?;
            c.edi = zero(c);
            cmp(c, c.eax, 0x13);
            if c.eax > 0x13 {
                return set_title(c, m);
            }
            let arm = m.u32(CONTEXT_JUMPS.wrapping_add(c.eax * 4))?;
            let (title, help) = match arm {
                0x237aa6 => (0x2000_0449, 0x1d00_044a),
                0x237ab5 => (0x2000_0449, 0x2500_044b),
                0x237ac4 => (0x1200_044c, 0x1600_044d),
                0x237ad3 => (0x1200_044c, 0x2500_044e),
                0x237ae2 => (0x0d00_044f, 0x1200_0450),
                0x237af1 => (0x0f00_0451, 0x1400_0452),
                0x237b00 => (0x0e00_0453, 0x1200_0454),
                0x237b0c => (0x1700_0455, 0x1b00_0456),
                0x237b18 => (0x0d00_0457, 0x1100_0458),
                0x237b24 => (0x1000_0459, 0x1400_045a),
                0x237b30 => (0x1100_045b, 0x1500_045c),
                0x237b44 => (0x1600_045d, 0x1a00_045e),
                0x237b56 => (0x1000_045f, 0x1400_0460),
                0x237b68 => (0x0e00_0461, 0x1200_0462),
                _ => return Ok(TransferAbi::jump(arm)),
            };
            (c.edi, c.esi) = (title, help);
            let (size, offset) = match arm {
                0x237b30 => (0x10, 0x3730),
                0x237b44 => (0x100, 0x3750),
                0x237b56 => (0x100, 0x3950),
                0x237b68 => (0x100, 0x3b50),
                _ => return set_title(c, m),
            };
            c.eax = plus(c.ebx, offset);
            pushes(c, m, &[size, c.eax])?;
            m.call(c, SET_TEXT, 0x237b83)
        }
        0x237b83 => set_title(c, m),
        0x237b8f => {
            c.edi = m.u32(below(c.ebp, 4))?;
            test(c, c.edi);
            if c.edi == 0 {
                return redraw(c, m);
            }
            push(c, m, c.esi)?;
            m.call(c, SET_STRING, 0x237b9c)
        }
        0x237b9c => redraw(c, m),
        0x237baa => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

fn set_title(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.edi)?;
    c.edi = plus(c.ebx, 0x80);
    m.call(c, SET_STRING, 0x237b8f)
}

fn redraw(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebx)?;
    c.ecx = plus(c.ebx, 0x302c);
    push(c, m, c.ecx)?;
    c.ecx = c.ebx;
    let method = m.u32(plus(c.eax, 0x1c))?;
    m.call(c, method, 0x237baa)
}

struct Operands<'a> {
    m: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.m.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // Every store here is a dword.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

enum PulseFault {
    Memory(GuestFault),
    Pending(u32),
    Unmodelled(u32),
}

impl From<GuestFault> for PulseFault {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

// As in finish_simd, publish the event after releasing the memory guard.
fn finish_pulse(c: &CpuAbi, ctx: &mut runtime::ExecCtx, transfer: TransferAbi) -> TransferAbi {
    let pc = c.eip;
    if transfer == TransferAbi::fault(0) {
        TransferAbi::fault(ctx.emit(runtime::Event::GuestException {
            pc,
            saved_eip: pc,
            backtrace: ctx.backtrace(pc),
            exception: runtime::events::GuestException::FpError {
                status: c.x87.status,
            },
        }))
    } else if transfer == TransferAbi::stop(0) {
        TransferAbi::stop(ctx.emit(runtime::Event::GeneratedStop {
            pc,
            saved_eip: pc,
            backtrace: ctx.backtrace(pc),
            reason: runtime::events::StopReason::Unmodelled,
        }))
    } else {
        transfer
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
fn x87(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: Option<u32>,
) -> Result<(), PulseFault> {
    if c.x87.status & 0x80 != 0 {
        return Err(PulseFault::Pending(pc));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io
            .fault
            .map_or(PulseFault::Unmodelled(pc), PulseFault::Memory));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// Every cvtsi2ss here follows movsx from a word. Conversion is exact in
/// every rounding mode and leaves MXCSR and the upper lanes intact.
fn to_float(c: &mut CpuAbi) {
    c.xmm[0][..4].copy_from_slice(&(c.eax as i32 as f32).to_le_bytes());
}

/// `movss [ebp-offset], xmm0`.
fn keep(c: &CpuAbi, m: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    let [a, b, d, e, ..] = c.xmm[0];
    m.write(below(c.ebp, offset), [a, b, d, e])
}

/// `movsx eax, word [from]; movss [ebp-to], xmm0; cvtsi2ss xmm0, eax`: retail
/// stores each converted value after loading the next.
fn next_float(c: &mut CpuAbi, m: &mut Guest, from: u32, to: u32) -> Result<(), GuestFault> {
    c.eax = signed_word(m, from)?;
    keep(c, m, to)?;
    to_float(c);
    Ok(())
}

fn rendered(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

fn draw_caret(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 0)?;
    set_word(&mut c.edi, 0);
    logic_flags(c, 0);
    m.call(c, 0x236235, 0x237d26)
}

/// The highlight's pulsing alpha, left as an integer at `ebp-14h`.
fn pulse(c: &mut CpuAbi, m: &mut Guest) -> Result<(), PulseFault> {
    c.eax = m.u32(CLOCK)?;
    x87(
        c,
        m,
        0x237d35,
        &[0xdb, 0x05, 0xb8, 0xd5, 0x54, 0],
        Some(CLOCK),
    )?;
    test(c, c.eax);
    if (c.eax as i32) < 0 {
        x87(
            c,
            m,
            0x237d3f,
            &[0xd8, 0x05, 0xb8, 0xdb, 0x45, 0],
            Some(0x45_dbb8),
        )?;
    }
    x87(
        c,
        m,
        0x237d45,
        &[0xd8, 0x0d, 0x08, 0xe5, 0x45, 0],
        Some(0x45_e508),
    )?;
    x87(c, m, 0x237d4b, &[0xd9, 0xff], None)?;
    x87(
        c,
        m,
        0x237d4d,
        &[0xd8, 0x05, 0xc0, 0xdb, 0x45, 0],
        Some(0x45_dbc0),
    )?;
    x87(
        c,
        m,
        0x237d53,
        &[0xd8, 0x0d, 0xbc, 0xdb, 0x45, 0],
        Some(0x45_dbbc),
    )?;
    let at = plus(c.ebx, 0x64);
    x87(c, m, 0x237d59, &[0xd8, 0x4b, 0x64], Some(at))?;
    x87(
        c,
        m,
        0x237d5c,
        &[0xd8, 0x0d, 0x38, 0xdc, 0x45, 0],
        Some(0x45_dc38),
    )?;
    let float = below(c.ebp, 4);
    x87(c, m, 0x237d62, &[0xd9, 0x5d, 0xfc], Some(float))?;
    x87(c, m, 0x237d65, &[0xd9, 0x45, 0xfc], Some(float))?;
    let alpha = below(c.ebp, 0x14);
    x87(c, m, 0x237d68, &[0xdb, 0x5d, 0xec], Some(alpha))
}

/// `0x237c04(ecx = screen, render context)`.
fn render(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x237c04 => {
            enter(c, m, 0x38)?;
            pushes(c, m, &[c.ebx, c.esi, c.edi])?;
            c.edi = zero(c);
            pushes(c, m, &[c.edi, 2, 6])?;
            c.ebx = c.ecx;
            m.call(c, FIND_WIDGET, 0x237c1b)
        }
        0x237c1b => {
            c.esi = c.eax;
            c.eax = c.ebx;
            m.call(c, 0x238cba, 0x237c24)
        }
        0x237c24 => {
            cmp(c, c.esi, c.edi);
            if c.esi == c.edi {
                return rendered(c, m);
            }
            c.eax = m.u32(plus(c.ebx, 0x818))?;
            cmp(c, c.eax, c.edi);
            if c.eax == c.edi {
                return rendered(c, m);
            }
            c.ecx = m.u32(plus(c.esi, 0x50))?;
            let now = m.u32(CLOCK)?;
            cmp(c, c.ecx, now);
            if c.ecx > now {
                return rendered(c, m);
            }
            c.ecx = zero(c);
            set_low(&mut c.ecx, byte(m, plus(c.esi, 0x42))?);
            c.ecx >>= 1;
            test8(c, c.ecx & 1);
            if c.ecx & 1 != 0 {
                return rendered(c, m);
            }
            let selecting = byte(m, plus(c.ebx, 0x828))?;
            cmp8(c, selecting, 0);
            if selecting == 0 {
                return draw_caret(c, m);
            }
            let first = word(m, c.eax)?;
            cmp16(c, first, c.edi);
            if first == c.edi & 0xffff {
                return draw_caret(c, m);
            }
            c.eax = m.u32(0x4e_034c)?;
            let count = m.u32(plus(c.eax, 0x108))?;
            cmp(c, count, c.edi);
            c.eax = if count == c.edi {
                zero(c)
            } else {
                m.u32(plus(c.eax, 0x10c))?
            };
            c.eax = m.u32(plus(c.eax, 0x64))?;
            c.ecx = m.u32(0x4e_3b44)?;
            c.eax &= 0xffff;
            c.eax = shl(c, c.eax, 4);
            c.eax = m.u32(plus(plus(c.eax, c.ecx), 8))?;
            c.edi = m.u32(plus(c.eax, 0x48))?;
            c.eax = below(c.ebp, 0x18);
            push(c, m, c.eax)?;
            let context = m.u32(plus(c.ebp, 8))?;
            push(c, m, context)?;
            c.edi = add(c, c.edi, 0x74);
            m.call(c, 0x253ab4, 0x237cad)
        }
        0x237cad => {
            c.eax = signed_word(m, plus(c.edi, 4))?;
            c.xmm[0] = [0; 16];
            keep(c, m, 0x20)?;
            keep(c, m, 0x28)?;
            to_float(c);
            let ebp = c.ebp;
            next_float(c, m, plus(c.edi, 6), 0x24)?;
            next_float(c, m, below(ebp, 0x16), 0x1c)?;
            next_float(c, m, below(ebp, 0x12), 0x10)?;
            next_float(c, m, below(ebp, 0x18), 0x0c)?;
            c.eax = signed_word(m, below(ebp, 0x14))?;
            pushes(c, m, &[0, 1])?;
            keep(c, m, 0x08)?;
            to_float(c);
            push(c, m, u32::MAX)?;
            c.eax = below(ebp, 0x10);
            push(c, m, c.eax)?;
            c.eax = below(ebp, 0x28);
            c.ecx = c.edi;
            keep(c, m, 0x04)?;
            m.call(c, DRAW_BITMAP, 0x237d1c)
        }
        0x237d1c => draw_caret(c, m),
        0x237d26 => {
            c.edi = c.eax;
            test(c, c.edi);
            if c.edi == 0 {
                return rendered(c, m);
            }
            match pulse(c, m) {
                Ok(()) => {}
                Err(PulseFault::Memory(f)) => return Err(f),
                Err(PulseFault::Pending(pc)) => {
                    c.eip = pc;
                    return Ok(TransferAbi::fault(0));
                }
                Err(PulseFault::Unmodelled(pc)) => {
                    c.eip = pc;
                    return Ok(TransferAbi::stop(0));
                }
            }
            c.eax = signed_word(m, plus(c.edi, 4))?;
            c.xmm[0] = [0; 16];
            keep(c, m, 0x30)?;
            keep(c, m, 0x38)?;
            to_float(c);
            next_float(c, m, plus(c.edi, 6), 0x34)?;
            c.eax = below(c.ebp, 8);
            push(c, m, c.eax)?;
            c.eax = m.u32(plus(c.ebx, 0x81c))?;
            let text = m.u32(plus(c.ebx, 0x818))?;
            c.eax = sub(c, c.eax, text);
            keep(c, m, 0x2c)?;
            c.eax = ((c.eax as i32) >> 1) as u32;
            push(c, m, c.eax)?;
            let context = m.u32(plus(c.ebp, 8))?;
            push(c, m, context)?;
            m.call(c, 0x253a73, 0x237dad)
        }
        0x237dad => {
            let ebp = c.ebp;
            c.eax = signed_word(m, below(ebp, 6))?;
            to_float(c);
            next_float(c, m, below(ebp, 2), 0x28)?;
            next_float(c, m, below(ebp, 8), 0x24)?;
            next_float(c, m, below(ebp, 4), 0x20)?;
            c.eax = m.u32(below(ebp, 0x14))?;
            push(c, m, 0)?;
            c.eax = shl(c, c.eax, 0x18);
            c.eax |= 0x00ff_ffff;
            logic_flags(c, c.eax);
            pushes(c, m, &[0, c.eax])?;
            c.eax = below(ebp, 0x28);
            push(c, m, c.eax)?;
            c.eax = below(ebp, 0x38);
            c.ecx = c.edi;
            keep(c, m, 0x1c)?;
            m.call(c, DRAW_BITMAP, 0x237dff)
        }
        0x237dff => rendered(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `movsx ecx, row; movsx esi, column; imul ecx, 11; cmp grid[..], dl`: whether
/// the cursor still rests on the key it left.
fn same_key(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.ecx = signed_word(m, plus(c.eax, 0x822))?;
    c.esi = signed_word(m, plus(c.eax, 0x824))?;
    c.ecx = imul(c, c.ecx, 11);
    let key = byte(m, KEY_GRID.wrapping_add(c.ecx).wrapping_add(c.esi))?;
    cmp8(c, key, c.edx);
    Ok(key == c.edx & 0xff)
}

/// One cursor step, wrapping at the grid's edges. `direction` is 1 up, 2 left,
/// 3 down and 4 right.
fn move_key(c: &mut CpuAbi, m: &mut Guest, direction: u32) -> Result<(), GuestFault> {
    let (offset, last) = match direction {
        1 | 3 => (0x822, 4),
        _ => (0x824, 10),
    };
    let at = plus(c.eax, offset);
    let value = word(m, at)?;
    if direction >= 3 {
        store_word(m, at, value.wrapping_add(1))?;
        inc16(c, value);
        let next = word(m, at)?;
        cmp16(c, next, last + 1);
        if next == last + 1 {
            store_word(m, at, 0)?;
            logic_flags(c, 0);
        }
    } else {
        store_word(m, at, value.wrapping_sub(1))?;
        dec(c, value, 16);
        let next = word(m, at)?;
        cmp16(c, next, 0);
        if (next as i16) < 0 {
            store_word(m, at, last)?;
        }
    }
    Ok(())
}

/// `0x237e06(eax = screen, direction) -> al`: the key code the cursor reaches.
/// Keys that span several cells are skipped over as one.
fn next_key(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x237eda => return walk_keys(c, m, 1, pc),
        0x237ea4 => return walk_keys(c, m, 2, pc),
        0x237e6f => return walk_keys(c, m, 3, pc),
        0x237e37 => return walk_keys(c, m, 4, pc),
        GET_NEXT_KEY => {}
        _ => return Err(invalid(pc)),
    }
    c.ecx = signed_word(m, plus(c.eax, 0x822))?;
    c.edx = signed_word(m, plus(c.eax, 0x824))?;
    c.ecx = imul(c, c.ecx, 11);
    let key = byte(m, KEY_GRID.wrapping_add(c.ecx).wrapping_add(c.edx))?;
    set_low(&mut c.edx, key);
    let direction = m.u32(plus(c.esp, 4))?;
    c.ecx = dec(c, direction, 32);
    push(c, m, c.esi)?;
    let mut known = c.ecx == 0;
    for _ in 0..3 {
        if known {
            break;
        }
        c.ecx = dec(c, c.ecx, 32);
        known = c.ecx == 0;
    }
    if known {
        let header = [0x237eda, 0x237ea4, 0x237e6f, 0x237e37][direction as usize - 1];
        return walk_keys(c, m, direction, header);
    }
    selected_key(c, m)
}

fn walk_keys(c: &mut CpuAbi, m: &mut Guest, direction: u32, header: u32) -> Step {
    for _ in 0..256 {
        move_key(c, m, direction)?;
        if !same_key(c, m)? {
            return selected_key(c, m);
        }
    }
    Ok(TransferAbi::resume(header))
}

fn selected_key(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = signed_word(m, plus(c.eax, 0x822))?;
    c.eax = signed_word(m, plus(c.eax, 0x824))?;
    c.ecx = imul(c, c.ecx, 11);
    let key = byte(m, KEY_GRID.wrapping_add(c.ecx).wrapping_add(c.eax))?;
    set_low(&mut c.eax, key);
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn handled(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

fn accepted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, 1);
    handled(c, m)
}

fn pass_event(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    c.ecx = c.ebp;
    m.call(c, 0x2300ea, 0x237ff6)
}

fn with_keyboard(c: &mut CpuAbi, m: &mut Guest, target: u32, resume: u32) -> Step {
    c.eax = c.ebp;
    m.call(c, target, resume)
}

fn event(c: &mut CpuAbi, m: &mut Guest) -> Step {
    pushes(c, m, &[c.ebp, c.esi])?;
    c.esi = m.u32(plus(c.esp, 0xc))?;
    c.eax = m.u32(c.esi)?;
    cmp(c, c.eax, 1);
    c.ebp = c.ecx;
    let mut direction = c.eax == 1;
    for kind in 2..=4 {
        if direction {
            break;
        }
        cmp(c, c.eax, kind);
        direction = c.eax == kind;
    }
    if direction {
        pushes(c, m, &[c.ebx, c.eax])?;
        return with_keyboard(c, m, GET_NEXT_KEY, 0x238004);
    }
    cmp(c, c.eax, 5);
    if c.eax != 5 {
        return pass_event(c, m);
    }
    c.eax = m.u32(plus(c.esi, 8))?;
    let button = c.eax;
    cmp(c, button, 1);
    if button != 1 {
        cmp(c, button, 13);
    }
    if button == 1 || button == 13 {
        push(c, m, c.edi)?;
        c.edi = m.u32(plus(c.ebp, 0x818))?;
        test(c, c.edi);
        if c.edi != 0 {
            c.esi = signed_word(m, plus(c.ebp, 0x820))?;
            c.ecx = plus(c.ebp, 0x618);
            return m.call(c, COPY_WIDE, 0x237fe9);
        }
        c.edi = pop(c, m)?;
        return pass_event(c, m);
    }
    cmp(c, button, 6);
    if button == 6 {
        push(c, m, u32::MAX)?;
        return with_keyboard(c, m, MOVE_CURSOR, 0x237f7c);
    }
    cmp(c, button, 7);
    if button == 7 {
        push(c, m, 1)?;
        return with_keyboard(c, m, MOVE_CURSOR, 0x237f7c);
    }
    cmp(c, button, 2);
    if button == 2 {
        return with_keyboard(c, m, BACKSPACE, 0x237f93);
    }
    cmp(c, button, 14);
    if button != 14 {
        cmp(c, button, 15);
    }
    if button == 14 || button == 15 {
        return with_keyboard(c, m, SHIFT, 0x237fc8);
    }
    cmp(c, button, 5);
    if button == 5 {
        push(c, m, 0x20)?;
        return with_keyboard(c, m, INSERT, 0x237fad);
    }
    cmp(c, button, 12);
    if button != 12 {
        return pass_event(c, m);
    }
    set_word(&mut c.eax, 0x28);
    c.ecx = c.ebp;
    m.call(c, BUTTON, 0x237fbf)
}

/// `mov bl, al` onwards: relabel the keys for a shift key, then keep the
/// cursor off a key the context disables.
fn moved(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.ebx, c.eax);
    c.eax = c.ebx as u8 as i8 as u32;
    c.eax = sub(c, c.eax, 0x29);
    let mut shift = c.eax;
    let mut bit = 1;
    while shift != 0 && bit != 8 {
        shift = dec(c, shift, 32);
        c.eax = shift;
        bit <<= 1;
    }
    if shift != 0 {
        return keep_off_disabled(c, m);
    }
    let flags = byte(m, plus(c.ebp, 0x826))?;
    test8(c, flags & bit);
    let set = flags & bit != 0;
    c.eax = match bit {
        1 if !set => PLAIN_LABELS,
        _ if set => SHIFT_LABELS,
        2 => SYMBOL_LABELS,
        4 => ACCENT_LABELS,
        _ => EXTRA_LABELS,
    };
    pushes(c, m, &[0x2f, c.eax, c.ebp])?;
    m.call(c, PRECACHE, 0x238063)
}

fn keep_off_disabled(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(plus(c.ebp, 0x610))?;
    let rules = byte(m, CONTEXT_RULES.wrapping_add(c.eax.wrapping_mul(8)))?;
    test8(c, rules & 0xa);
    if rules & 0xa != 0 {
        let key = c.ebx & 0xff;
        cmp8(c, key, 0x2b);
        let mut disabled = key == 0x2b;
        if !disabled {
            cmp8(c, key, 0x2c);
            disabled = key == 0x2c;
        }
        if disabled {
            let direction = m.u32(c.esi)?;
            push(c, m, direction)?;
            return with_keyboard(c, m, GET_NEXT_KEY, 0x238086);
        }
    }
    focus_key(c, m)
}

fn focus_key(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebp)?;
    c.ecx = c.ebx as u8 as i8 as u32;
    c.ecx = shl(c, c.ecx, 8);
    c.ecx = plus(plus(c.ecx, c.ebp), 0x82c);
    push(c, m, c.ecx)?;
    c.ecx = c.ebp;
    let method = m.u32(plus(c.eax, 0x1c))?;
    m.call(c, method, 0x23809e)
}

/// `0x237f2a(ecx = screen, event) -> al`.
fn handle_event(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x237f2a => event(c, m),
        0x237f7c | 0x237f93 | 0x237fad | 0x237fbf | 0x237fc8 => accepted(c, m),
        0x237fe9 => {
            c.esi = m.u32(plus(c.esp, 0x10))?;
            c.edi = pop(c, m)?;
            pass_event(c, m)
        }
        0x237ff6 => handled(c, m),
        0x238004 => moved(c, m),
        0x238063 => keep_off_disabled(c, m),
        0x238086 => {
            set_low(&mut c.ebx, c.eax);
            focus_key(c, m)
        }
        0x23809e => {
            set_low(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            handled(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

/// The variant and profile name callbacks: ask whether the typed name is
/// already taken.
fn variant_name_taken(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2380a6 => {
            c.eax = m.u32(plus(c.esp, 4))?;
            push(c, m, c.esi)?;
            let kind = m.u32(plus(c.eax, 0x614))?;
            push(c, m, kind)?;
            c.esi = m.u32(plus(c.eax, 0x818))?;
            m.call(c, NAME_TAKEN, 0x2380bc)
        }
        0x2380bc => {
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
        _ => Err(invalid(pc)),
    }
}

fn profile_name_taken(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2380c0 => {
            c.eax = m.u32(plus(c.esp, 4))?;
            push(c, m, c.esi)?;
            c.esi = m.u32(plus(c.eax, 0x818))?;
            push(c, m, 0)?;
            m.call(c, NAME_TAKEN, 0x2380d2)
        }
        0x2380d2 => {
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
        _ => Err(invalid(pc)),
    }
}

fn unique(c: &mut CpuAbi, m: &mut Guest, result: u32) -> Step {
    c.eax = zero(c);
    if result != 0 {
        c.eax = inc(c, c.eax);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn variant_name_is_unique(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2380d6 => {
            push(c, m, c.esi)?;
            c.esi = m.u32(plus(c.esp, 8))?;
            push(c, m, c.edi)?;
            c.ecx = plus(c.esi, 0x618);
            c.edi = plus(c.esi, 0x818);
            c.eax = m.u32(c.edi)?;
            pushes(c, m, &[c.ecx, c.eax])?;
            m.call(c, 0x320e1a, 0x2380f1)
        }
        0x2380f1 => {
            test(c, c.eax);
            let unchanged = c.eax == 0;
            c.ecx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            if unchanged {
                return unique(c, m, 1);
            }
            let kind = m.u32(plus(c.esi, 0x614))?;
            push(c, m, kind)?;
            c.esi = m.u32(c.edi)?;
            m.call(c, NAME_TAKEN, 0x238104)
        }
        0x238104 => {
            test8(c, c.eax);
            let taken = c.eax & 0xff == 0;
            unique(c, m, u32::from(!taken))
        }
        _ => Err(invalid(pc)),
    }
}

/// `test/classify` of the character at `edi` bytes into the text.
fn classify(c: &mut CpuAbi, m: &mut Guest, text: u32, target: u32, resume: u32) -> Step {
    c.eax = word(m, plus(c.edi, text))?;
    push(c, m, c.eax)?;
    m.call(c, target, resume)
}

fn next_character(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(plus(c.esi, 0x818))?;
    c.edi = inc(c, c.edi);
    c.edi = inc(c, c.edi);
    let next = word(m, plus(c.edi, c.eax))?;
    cmp16(c, next, 0);
    if next != 0 {
        classify(c, m, c.eax, 0x321e23, 0x238154)
    } else {
        judge(c, m)
    }
}

fn verdict(c: &mut CpuAbi, m: &mut Guest, failure: Option<u32>) -> Step {
    if let Some(failure) = failure {
        m.set_u32(below(c.ebp, 8), failure)?;
    }
    c.eax = m.u32(below(c.ebp, 8))?;
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0)
}

/// The context's rules, in bit order: needs a letter or digit, only spaces
/// are allowed besides, must not be empty, must be a valid gamertag.
fn judge(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebx)?;
    for (bit, local, fails_when_set) in [(1, 1, false), (2, 2, false), (4, 3, true)] {
        test8(c, c.eax & bit);
        let applies = (c.eax & bit == 0) == (bit == 4);
        if applies {
            let flag = byte(m, below(c.ebp, local))?;
            cmp8(c, flag, 0);
            if (flag != 0) == fails_when_set {
                return verdict(c, m, Some(1));
            }
        }
    }
    test8(c, c.eax & 8);
    if c.eax & 8 != 0 {
        c.edi = m.u32(plus(c.esi, 0x818))?;
        return m.call(c, VALID_GAMERTAG, 0x2381b5);
    }
    further_check(c, m)
}

fn further_check(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = m.u32(plus(c.ebx, 4))?;
    test(c, c.ebx);
    if c.ebx == 0 {
        return verdict(c, m, None);
    }
    push(c, m, c.esi)?;
    m.call(c, c.ebx, 0x2381c3)
}

/// `0x238114(esi = screen) -> eax`: 0 accepted, 1 refused by the context's
/// rules, 2 refused by its further check.
fn validate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        VALIDATE => {
            enter(c, m, 0)?;
            pushes(c, m, &[c.ecx, c.ecx])?;
            c.eax = m.u32(plus(c.esi, 0x818))?;
            set_word(&mut c.ecx, word(m, c.eax)?);
            push(c, m, c.ebx)?;
            c.ebx = m.u32(plus(c.esi, 0x610))?;
            test16(c, c.ecx);
            set_byte(m, below(c.ebp, 3), u32::from(c.ecx & 0xffff == 0))?;
            push(c, m, c.edi)?;
            c.edi = zero(c);
            cmp16(c, c.ecx, c.edi);
            let empty = c.ecx & 0xffff == 0;
            c.ebx = c.ebx.wrapping_mul(8).wrapping_add(CONTEXT_RULES);
            set_byte(m, below(c.ebp, 1), 0)?;
            set_byte(m, below(c.ebp, 2), 1)?;
            m.set_u32(below(c.ebp, 8), c.edi)?;
            if empty {
                return judge(c, m);
            }
            classify(c, m, c.eax, 0x321e23, 0x238154)
        }
        0x238154 => {
            test(c, c.eax);
            let alphanumeric = c.eax != 0;
            c.ecx = pop(c, m)?;
            if alphanumeric {
                set_byte(m, below(c.ebp, 1), 1)?;
                return next_character(c, m);
            }
            c.eax = m.u32(plus(c.esi, 0x818))?;
            classify(c, m, c.eax, IS_SPACE, 0x23816f)
        }
        0x23816f => {
            test(c, c.eax);
            let space = c.eax != 0;
            c.ecx = pop(c, m)?;
            if !space {
                set_byte(m, below(c.ebp, 2), c.eax)?;
            }
            next_character(c, m)
        }
        0x2381b5 => {
            test8(c, c.eax);
            if c.eax & 0xff == 0 {
                return verdict(c, m, Some(1));
            }
            further_check(c, m)
        }
        0x2381c3 => {
            test8(c, c.eax);
            let failure = (c.eax & 0xff == 0).then_some(2);
            verdict(c, m, failure)
        }
        _ => Err(invalid(pc)),
    }
}

/// `0x2381de(ebx = screen, text, limit)`.
fn set_text(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        SET_TEXT => {
            enter(c, m, 0)?;
            push(c, m, 0x10)?;
            c.eax = pop(c, m)?;
            let context = m.u32(plus(c.ebx, 0x610))?;
            cmp(c, context, c.eax);
            if context == c.eax {
                let text = m.u32(plus(c.ebp, 8))?;
                cmp(c, text, 0);
                if text == 0 {
                    c.ecx = plus(c.ebx, 0x3730);
                    m.set_u32(plus(c.ebp, 8), c.ecx)?;
                    m.set_u32(plus(c.ebp, 0xc), c.eax)?;
                }
            }
            c.ecx = m.u32(plus(c.ebp, 8))?;
            pushes(c, m, &[c.esi, c.edi])?;
            c.edi = plus(c.ebx, 0x618);
            c.esi = 0x100;
            m.call(c, COPY_WIDE, 0x238213)
        }
        0x238213 => {
            c.eax = m.u32(plus(c.ebp, 8))?;
            push(c, m, c.eax)?;
            m.set_u32(plus(c.ebx, 0x818), c.eax)?;
            m.call(c, WIDE_LENGTH, 0x238222)
        }
        0x238222 => {
            let context = m.u32(plus(c.ebx, 0x610))?;
            cmp(c, context, 7);
            c.ecx = pop(c, m)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            if context == 7 {
                cmp(c, c.eax, 2);
                if c.eax as i32 > 2 {
                    c.ecx = m.u32(plus(c.ebx, 0x818))?;
                    let at = below(c.ecx.wrapping_add(c.eax.wrapping_mul(2)), 4);
                    store_word(m, at, 0)?;
                    logic_flags(c, 0);
                }
            }
            limit_length(c, m)?;
            let text = m.u32(plus(c.ebx, 0x818))?;
            push(c, m, text)?;
            store_word(m, plus(c.ebx, 0x820), c.eax)?;
            m.call(c, WIDE_LENGTH, 0x2382bb)
        }
        0x2382bb => {
            c.ecx = pop(c, m)?;
            c.ecx = m.u32(plus(c.ebx, 0x818))?;
            c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(2));
            m.set_u32(plus(c.ebx, 0x81c), c.eax)?;
            set_byte(m, plus(c.ebx, 0x828), 1)?;
            c.ebp = pop(c, m)?;
            m.ret(c, 8)
        }
        _ => Err(invalid(pc)),
    }
}

/// Keep the requested limit, at most 0x11 for player and variant names and
/// 0x96 for anything. Leaves it in EAX.
fn limit_length(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = m.u32(plus(c.ebx, 0x610))?;
    test(c, c.eax);
    let context = c.eax as i32;
    let mut short = false;
    if context >= 0 {
        cmp(c, c.eax, 0xb);
        short = context <= 0xb;
        if !short {
            cmp(c, c.eax, 0xe);
            if context > 0xe {
                cmp(c, c.eax, 0x10);
                short = context <= 0x10;
            }
        }
    }
    let requested = plus(c.ebp, 0xc);
    if short {
        let limit = word(m, requested)?;
        cmp16(c, limit, 0x11);
        c.eax = if limit as i16 > 0x11 {
            push(c, m, 0x11)?;
            pop(c, m)?
        } else {
            signed_word(m, requested)?
        };
        let limit = word(m, requested)?;
        cmp16(c, limit, 0x11);
        store_word(m, plus(c.ebx, 0x820), c.eax)?;
        if limit as i16 > 0x11 {
            c.ecx = m.u32(plus(c.ebx, 0x818))?;
            c.eax = c.eax as u16 as i16 as u32;
            let at = below(c.ecx.wrapping_add(c.eax.wrapping_mul(2)), 2);
            store_word(m, at, 0)?;
            logic_flags(c, 0);
        }
    } else {
        set_word(&mut c.eax, word(m, requested)?);
        store_word(m, plus(c.ebx, 0x820), c.eax)?;
    }
    set_word(&mut c.eax, word(m, plus(c.ebx, 0x820))?);
    cmp16(c, c.eax, 0x96);
    c.eax = if c.eax as i16 > 0x96 {
        0x96
    } else {
        c.eax as u16 as i16 as u32
    };
    Ok(())
}

fn button_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Type the character at `eax` through the keyboard's character filter.
fn type_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = zero(c);
    set_word(&mut c.ecx, word(m, c.eax)?);
    m.call(c, 0x140420, 0x238360)
}

fn press(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    c.ecx = m.u32(plus(c.esi, 0x610))?;
    cmp(c, c.ecx, 0xe);
    push(c, m, c.edi)?;
    if c.ecx == 0xe {
        let busy = m.u32(plus(c.esi, 0x372c))?;
        cmp(c, busy, u32::MAX);
        if busy != u32::MAX {
            return button_done(c, m);
        }
    }
    c.eax = c.eax as u16 as i16 as u32;
    let key = c.eax as i32;
    cmp(c, c.eax, 0x28);
    if key > 0x28 {
        return shift_key(c, m);
    }
    if key == 0x28 {
        return finish(c, m);
    }
    cmp(c, c.eax, 0x23);
    if key <= 0x23 {
        c.eax = shl(c, c.eax, 8);
        c.ecx = plus(plus(c.eax, c.esi), 0x82c);
        c.eax = m.u32(c.ecx)?;
        let method = m.u32(plus(c.eax, 0x3c))?;
        return m.call(c, method, 0x238347);
    }
    cmp(c, c.eax, 0x24);
    if key == 0x24 {
        c.edi = pop(c, m)?;
        c.eax = c.esi;
        c.esi = pop(c, m)?;
        return Ok(TransferAbi::jump(BACKSPACE));
    }
    cmp(c, c.eax, 0x25);
    if key == 0x25 {
        push(c, m, 0x20)?;
        c.eax = c.esi;
        return m.call(c, INSERT, 0x23832d);
    }
    cmp(c, c.eax, 0x26);
    c.eax = c.esi;
    push(c, m, if key == 0x26 { u32::MAX } else { 1 })?;
    m.call(c, MOVE_CURSOR, 0x23831d)
}

/// Keys `0x29` and up toggle one of the four shift states.
fn shift_key(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = sub(c, c.eax, 0x29);
    c.edi = pop(c, m)?;
    let mut which = 0;
    if c.eax != 0 {
        c.eax = dec(c, c.eax, 32);
        which = 1;
        if c.eax != 0 {
            c.eax = dec(c, c.eax, 32);
            which = if c.eax == 0 { 2 } else { 3 };
        }
    }
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    if which == 0 {
        return Ok(TransferAbi::jump(SHIFT));
    }
    toggle_shift(c, m, which)
}

/// The done key: check the text, then run the context's finish.
fn finish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.ecx, u32::MAX);
    if c.ecx != u32::MAX {
        c.edi = zero(c);
        return m.call(c, VALIDATE, 0x238391);
    }
    dispatch_done(c, m)
}

fn dispatch_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    pushes(c, m, &[c.ebx, c.esi])?;
    c.esi = c.eax;
    c.eax = m.u32(plus(c.esi, 0x610))?;
    cmp(c, c.eax, 0x14);
    if c.eax > 0x14 {
        return close(c, m);
    }
    let arm = m.u32(DONE_JUMPS.wrapping_add(c.eax * 4))?;
    let (target, resume) = match arm {
        0x23846f => {
            c.ebx = c.esi;
            (0x238537, 0x238476)
        }
        0x238478 => (0x2385d6, 0x23847d),
        0x23847f => (0x238642, 0x238484),
        0x238486 => {
            c.eax = c.esi;
            (0x2386c5, 0x23848d)
        }
        0x23848f => {
            c.ebx = c.esi;
            (0x238742, 0x238496)
        }
        0x238498 => {
            c.ebx = c.esi;
            (0x2387a5, 0x23849f)
        }
        0x2384a1 => {
            push(c, m, c.esi)?;
            (0x2387fe, 0x2384a7)
        }
        0x2384a9 => (0x23882f, 0x2384ae),
        0x2384b0 => (0x2388a1, 0x2384b5),
        0x2384b7 => {
            c.eax = c.esi;
            (0x238922, 0x2384be)
        }
        0x2384c0 => {
            c.eax = c.esi;
            (0x238bf1, 0x2384c7)
        }
        0x2384c9 => {
            let busy = m.u32(plus(c.esi, 0x372c))?;
            cmp(c, busy, u32::MAX);
            set_low(&mut c.eax, u32::from(busy == u32::MAX));
            return close_if(c, m);
        }
        0x2384d7 => return close(c, m),
        _ => return Ok(TransferAbi::jump(arm)),
    };
    m.call(c, target, resume)
}

fn close_if(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test8(c, c.eax);
    if c.eax & 0xff == 0 {
        return dispatched(c, m);
    }
    close(c, m)
}

fn close(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 3)?;
    c.ecx = c.esi;
    m.call(c, 0x22e957, 0x2384e0)
}

fn dispatched(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// Report a refused name with the context's error dialog.
fn refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(plus(c.esi, 0x610))?;
    c.edx = zero(c);
    c.edx = inc(c, c.edx);
    let reason = c.eax;
    let mut pair = None;
    for (limit, empty, taken) in [
        (4, 0x58, 0x46),
        (7, 0x59, 0x47),
        (9, 0x5a, 0x48),
        (11, 0x5b, 0x49),
    ] {
        cmp(c, c.ecx, limit);
        if c.ecx as i32 <= limit as i32 {
            pair = Some((empty, taken));
            break;
        }
    }
    if let Some((empty, taken)) = pair {
        cmp(c, reason, c.edx);
        let mut string = (reason == c.edx).then_some(empty);
        if string.is_none() {
            cmp(c, reason, 2);
            string = (reason == 2).then_some(taken);
        }
        if let Some(string) = string {
            push(c, m, string)?;
            c.edi = pop(c, m)?;
        }
    } else {
        c.eax = zero(c);
        cmp(c, c.ecx, 13);
        set_low(&mut c.eax, u32::from(c.ecx as i32 <= 13));
        c.eax = dec(c, c.eax, 32);
        c.eax &= 0xffff_ffe7;
        logic_flags(c, c.eax);
        c.eax = add(c, c.eax, 0xa7);
        c.edi = c.eax;
    }
    c.eax = zero(c);
    set_word(&mut c.eax, word(m, plus(c.esi, 8))?);
    pushes(c, m, &[0, 0, c.eax, 4, c.edi, c.edx])?;
    m.call(c, 0x19b527, 0x238422)
}

/// `0x2382d6(ecx = screen, ax = key)`: what pressing a key does.
fn button(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        BUTTON => press(c, m),
        0x23831d | 0x23832d | 0x238422 => button_done(c, m),
        0x238347 => {
            c.edx = m.u32(c.eax)?;
            c.ecx = c.eax;
            let method = m.u32(plus(c.edx, 8))?;
            m.call(c, method, 0x23834e)
        }
        0x23834e => {
            let first = word(m, c.eax)?;
            cmp16(c, first, 0);
            if first == 0 {
                return button_done(c, m);
            }
            c.edi = c.eax;
            type_next(c, m)
        }
        0x238360 => {
            test8(c, c.eax);
            if c.eax & 0xff != 0 {
                c.ecx = 0x25a1;
            }
            push(c, m, c.ecx)?;
            c.eax = c.esi;
            m.call(c, INSERT, 0x238371)
        }
        0x238371 => {
            test8(c, c.eax);
            if c.eax & 0xff == 0 {
                return button_done(c, m);
            }
            c.edi = inc(c, c.edi);
            c.edi = inc(c, c.edi);
            let next = word(m, c.edi)?;
            cmp16(c, next, 0);
            c.eax = c.edi;
            if next == 0 {
                return button_done(c, m);
            }
            type_next(c, m)
        }
        0x238391 => {
            test(c, c.eax);
            if c.eax == 0 {
                return dispatch_done(c, m);
            }
            refused(c, m)
        }
        0x2384c7 => close(c, m),
        0x238476 | 0x23847d | 0x238484 | 0x23848d | 0x238496 | 0x23849f | 0x2384a7 | 0x2384ae
        | 0x2384b5 | 0x2384be => close_if(c, m),
        0x2384e0 => dispatched(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `0x238742(ebx = screen) -> al`: keep the profile's new name.
fn edit_profile_name(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x238742 => {
            enter(c, m, 0xc)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(0x54_e5d4)?;
            push(c, m, c.edi)?;
            c.eax = c.ebx;
            m.set_u32(below(c.ebp, 8), c.esi)?;
            m.call(c, PROFILE_INDEX, 0x23875a)
        }
        0x23875a => {
            m.set_u32(below(c.ebp, 4), c.eax)?;
            c.eax = c.esi >> 21;
            test8(c, c.eax & 1);
            c.edi = 0x54_e5e0;
            if c.eax & 1 == 0 {
                c.ecx = m.u32(plus(c.ebx, 0x818))?;
                push(c, m, 0x20)?;
                c.esi = pop(c, m)?;
                return m.call(c, COPY_WIDE, 0x238779);
            }
            edit_profile_name(0x238779, c, m)
        }
        0x238779 => {
            c.eax = m.u32(below(c.ebp, 4))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return m.call(c, 0x148bff, 0x23879f);
            }
            c.ecx = below(c.ebp, 0xc);
            m.call(c, 0x120e20, 0x238789)
        }
        0x238789 => {
            c.eax = m.u32(below(c.ebp, 8))?;
            let owner = m.u32(below(c.ebp, 0xc))?;
            cmp(c, owner, c.eax);
            if owner != c.eax {
                return m.call(c, 0x148bff, 0x23879f);
            }
            c.eax = m.u32(below(c.ebp, 4))?;
            push(c, m, c.edi)?;
            m.call(c, 0x120df0, 0x23879a)
        }
        0x23879a => m.call(c, 0x148bff, 0x23879f),
        0x23879f => {
            c.edi = pop(c, m)?;
            set_low(&mut c.eax, 1);
            c.esi = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

/// Push a load request's arguments and prepare it in the frame at `request`.
fn prepare_load(
    c: &mut CpuAbi,
    m: &mut Guest,
    screen: u32,
    args: [u32; 3],
    request: u32,
    resume: u32,
) -> Step {
    c.eax = zero(c);
    set_word(&mut c.eax, word(m, plus(screen, 8))?);
    pushes(c, m, &args)?;
    c.edx = zero(c);
    c.ecx = request;
    push(c, m, c.eax)?;
    set_word(&mut c.eax, 0);
    logic_flags(c, 0);
    m.call(c, PREPARE_LOAD, resume)
}

/// `mov eax, ecx; push eax; call [slot]`: run the prepared request.
fn run_load(c: &mut CpuAbi, m: &mut Guest, slot: u32, resume: u32) -> Step {
    c.eax = c.ecx;
    push(c, m, c.eax)?;
    let load = m.u32(slot)?;
    m.call(c, load, resume)
}

fn copy_name(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    pushes(c, m, &[c.esi, c.edi, 0x20])?;
    c.esi = pop(c, m)?;
    c.edi = 0x54_e4a4;
    m.call(c, COPY_WIDE, resume)
}

fn new_variant_name(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let request = |c: &mut CpuAbi, m: &mut Guest| {
        let at = below(c.ebp, 0x20);
        prepare_load(c, m, c.ebx, [LOAD_VARIANT_OPTIONS, 4, 5], at, 0x2387ef)
    };
    match pc {
        0x2387a5 => {
            enter(c, m, 0x20)?;
            c.eax = m.u32(CONTROLLER_PROFILE)?;
            m.set_u32(below(c.ebp, 0x14), 0)?;
            logic_flags(c, 0);
            c.eax >>= 21;
            test8(c, c.eax & 1);
            if c.eax & 1 == 0 {
                c.ecx = m.u32(plus(c.ebx, 0x818))?;
                return copy_name(c, m, 0x2387d0);
            }
            request(c, m)
        }
        0x2387d0 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            request(c, m)
        }
        0x2387ef => {
            let slot = below(c.ebp, 4);
            let load = m.u32(slot)?;
            cmp(c, load, c.edx);
            if load == c.edx {
                return new_variant_name(0x2387fa, c, m);
            }
            run_load(c, m, slot, 0x2387fa)
        }
        0x2387fa => {
            set_low(&mut c.eax, 1);
            leave(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

fn edit_variant_name(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2387fe => {
            c.eax = m.u32(CONTROLLER_PROFILE)? >> 21;
            test8(c, c.eax & 1);
            if c.eax & 1 == 0 {
                c.eax = m.u32(plus(c.esp, 4))?;
                c.ecx = m.u32(plus(c.eax, 0x818))?;
                return copy_name(c, m, 0x238823);
            }
            set_low(&mut c.eax, 1);
            m.ret(c, 4)
        }
        0x238823 => m.call(c, 0x148a58, 0x238828),
        0x238828 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            set_low(&mut c.eax, 1);
            m.ret(c, 4)
        }
        _ => Err(invalid(pc)),
    }
}

/// `push ebp; lea ebp, [esp-78h]; sub esp, locals`.
fn enter_invite(c: &mut CpuAbi, m: &mut Guest, locals: u32) -> Result<(), GuestFault> {
    push(c, m, c.ebp)?;
    c.ebp = below(c.esp, 0x78);
    c.esp = sub(c, c.esp, locals);
    Ok(())
}

/// Narrow the typed gamertag into the frame.
fn narrow(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    c.eax = m.u32(plus(c.esi, 0x818))?;
    push(c, m, 0x10)?;
    c.edx = pop(c, m)?;
    c.ecx = plus(c.ebp, 0x48);
    m.call(c, NARROW, resume)
}

fn copy_gamertag(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    push(c, m, 0x10)?;
    c.eax = plus(c.ebp, 0x48);
    push(c, m, c.eax)?;
    c.eax = below(c.ebp, 0x2c);
    push(c, m, c.eax)?;
    m.set_u32(below(c.ebp, 0x30), 3)?;
    m.call(c, COPY_BYTES, resume)
}

fn send_invite(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    c.esp = add(c, c.esp, 0xc);
    push(c, m, 1)?;
    c.eax = below(c.ebp, 0x30);
    push(c, m, c.eax)?;
    set_byte(m, below(c.ebp, 0x1d), 0)?;
    m.call(c, SEND_INVITE, resume)
}

fn invited_load(c: &mut CpuAbi, m: &mut Guest, then: u32, resume: u32) -> Step {
    m.set_u32(plus(c.ebp, 0x64), 0)?;
    logic_flags(c, 0);
    let request = plus(c.ebp, 0x58);
    prepare_load(c, m, c.esi, [then, 4, 3], request, resume)
}

fn invited(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, 1);
    c.ebp = add(c, c.ebp, 0x78);
    leave(c, m)?;
    m.ret(c, 0)
}

/// `0x23882f(esi = screen) -> al`.
fn invite_friend(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x23882f => {
            enter_invite(c, m, 0xa8)?;
            narrow(c, m, 0x23884b)
        }
        0x23884b => copy_gamertag(c, m, 0x238861),
        0x238861 => send_invite(c, m, 0x238873),
        0x238873 => invited_load(c, m, 0x2b80b9, 0x238894),
        0x238894 => {
            let slot = plus(c.ebp, 0x74);
            run_load(c, m, slot, 0x23889a)
        }
        0x23889a => invited(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `0x2388a1(esi = screen) -> al`.
fn invite_clanmate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2388a1 => {
            enter_invite(c, m, 0x74c)?;
            c.eax = below(c.ebp, 0x6d4);
            // Preserve the call-site word under the local record.
            push(c, m, 0x2388b7)?;
            let status = online_menu_get_clan(&mut MenuClan { cpu: c, mem: m })?;
            set_low(&mut c.eax, status.into());
            pop(c, m)?;
            test8(c, c.eax);
            if c.eax & 0xff == 0 {
                return invited(c, m);
            }
            narrow(c, m, 0x2388cc)
        }
        0x2388cc => copy_gamertag(c, m, 0x2388e2),
        0x2388e2 => send_invite(c, m, 0x2388f4),
        0x2388f4 => invited_load(c, m, 0x2b80c9, 0x238915),
        0x238915 => {
            let slot = plus(c.ebp, 0x74);
            run_load(c, m, slot, 0x23891b)
        }
        0x23891b => invited(c, m),
        _ => Err(invalid(pc)),
    }
}

fn name_squad(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x238922 => {
            let name = m.u32(plus(c.eax, 0x818))?;
            push(c, m, name)?;
            c.ecx = zero(c);
            m.call(c, 0x199bef, 0x23892f)
        }
        0x23892f => {
            set_low(&mut c.eax, 1);
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

fn edit_sound(c: &mut CpuAbi, m: &mut Guest, sound: u32, resume: u32) -> Step {
    push(c, m, sound)?;
    c.eax = pop(c, m)?;
    m.call(c, EDIT_SOUND, resume)
}

fn inserted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, byte(m, below(c.ebp, 1))?);
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

/// Store the character at the cursor, which the text has room for.
fn put_character(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(plus(c.ebx, 0x81c))?;
    set_word(&mut c.ecx, word(m, plus(c.ebp, 8))?);
    store_word(m, c.eax, c.ecx)?;
    let cursor = plus(c.ebx, 0x81c);
    let value = m.u32(cursor)?;
    let next = value.wrapping_add(2);
    m.set_u32(cursor, next)?;
    add_flags(c, value, 2);
    let shifted = byte(m, plus(c.ebx, 0x826))?;
    test8(c, shifted & 1);
    if shifted & 1 != 0 {
        c.eax = c.ebx;
        return m.call(c, SHIFT, 0x2389a9);
    }
    edit_sound(c, m, 7, 0x2389b1)
}

/// `0x238932(eax = screen, character) -> al`.
fn insert(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        INSERT => {
            enter(c, m, 0)?;
            pushes(c, m, &[c.ecx, c.ebx])?;
            c.ebx = c.eax;
            set_byte(m, below(c.ebp, 1), 0)?;
            m.call(c, CLEAR_SELECTED, 0x238942)
        }
        0x238942 => {
            c.eax = m.u32(plus(c.ebx, 0x818))?;
            test(c, c.eax);
            if c.eax == 0 {
                return inserted(c, m);
            }
            push(c, m, c.eax)?;
            m.call(c, WIDE_LENGTH, 0x238952)
        }
        0x238952 => {
            c.ecx = pop(c, m)?;
            c.ecx = signed_word(m, plus(c.ebx, 0x820))?;
            c.eax = inc(c, c.eax);
            cmp(c, c.eax, c.ecx);
            if c.eax as i32 >= c.ecx as i32 {
                return edit_sound(c, m, 2, 0x2389bf);
            }
            c.ecx = m.u32(plus(c.ebx, 0x81c))?;
            c.edx = c.ecx;
            let text = m.u32(plus(c.ebx, 0x818))?;
            c.edx = sub(c, c.edx, text);
            c.edx = ((c.edx as i32) >> 1) as u32;
            c.eax = sub(c, c.eax, c.edx);
            c.eax <<= 1;
            test(c, c.eax);
            if c.eax as i32 <= 0 {
                return put_character(c, m);
            }
            pushes(c, m, &[c.eax, c.ecx])?;
            c.ecx = add(c, c.ecx, 2);
            push(c, m, c.ecx)?;
            m.call(c, MOVE_MEMORY, 0x238982)
        }
        0x238982 => {
            c.esp = add(c, c.esp, 0xc);
            put_character(c, m)
        }
        0x2389a9 => edit_sound(c, m, 7, 0x2389b1),
        0x2389b1 => {
            set_byte(m, below(c.ebp, 1), 1)?;
            inserted(c, m)
        }
        0x2389bf => inserted(c, m),
        _ => Err(invalid(pc)),
    }
}

fn selection_cleared(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebp)?;
    c.edi = pop(c, m)?;
    m.set_u32(plus(c.ebx, 0x81c), c.eax)?;
    set_byte(m, plus(c.ebx, 0x828), 0)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x2389c7(ebx = screen)`: empty the text if all of it is selected.
fn clear_selected(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        CLEAR_SELECTED => {
            let selected = byte(m, plus(c.ebx, 0x828))?;
            cmp8(c, selected, 0);
            if selected == 0 {
                return m.ret(c, 0);
            }
            push(c, m, c.ebp)?;
            c.ebp = plus(c.ebx, 0x818);
            push(c, m, c.edi)?;
            c.edi = m.u32(c.ebp)?;
            test(c, c.edi);
            if c.edi == 0 {
                return selection_cleared(c, m);
            }
            push(c, m, c.esi)?;
            c.esi = signed_word(m, plus(c.ebx, 0x820))?;
            c.ecx = 0x45_0aac;
            m.call(c, COPY_WIDE, 0x2389f1)
        }
        0x2389f1 => {
            c.esi = pop(c, m)?;
            selection_cleared(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn backspaced(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 6)?;
    c.eax = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(TransferAbi::jump(EDIT_SOUND))
}

fn remove_character(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = signed_word(m, plus(c.ebx, 0x820))?;
    c.ecx = m.u32(plus(c.ebx, 0x818))?;
    let at = below(c.ecx.wrapping_add(c.eax.wrapping_mul(2)), 2);
    store_word(m, at, 0)?;
    logic_flags(c, 0);
    let cursor = plus(c.ebx, 0x81c);
    let value = m.u32(cursor)?;
    m.set_u32(cursor, value.wrapping_sub(2))?;
    add_flags(c, value, -2_i32 as u32);
    backspaced(c, m)
}

/// `0x238a05(eax = screen)`.
fn backspace(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        BACKSPACE => {
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            m.call(c, CLEAR_SELECTED, 0x238a0d)
        }
        0x238a0d => {
            c.ecx = m.u32(plus(c.ebx, 0x81c))?;
            c.eax = m.u32(plus(c.ebx, 0x818))?;
            cmp(c, c.ecx, c.eax);
            if c.ecx <= c.eax {
                return backspaced(c, m);
            }
            c.edx = c.ecx;
            c.edx = sub(c, c.edx, c.eax);
            c.eax = signed_word(m, plus(c.ebx, 0x820))?;
            c.edx = ((c.edx as i32) >> 1) as u32;
            c.eax = sub(c, c.eax, c.edx);
            c.eax <<= 1;
            test(c, c.eax);
            if c.eax as i32 <= 0 {
                return remove_character(c, m);
            }
            pushes(c, m, &[c.eax, c.ecx])?;
            c.ecx = add(c, c.ecx, -2_i32 as u32);
            push(c, m, c.ecx)?;
            m.call(c, MOVE_MEMORY, 0x238a3d)
        }
        0x238a3d => {
            c.esp = add(c, c.esp, 0xc);
            remove_character(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

/// `0x238a63(eax = screen, direction)`.
fn move_cursor(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        MOVE_CURSOR => {
            c.edx = zero(c);
            let direction = m.u32(plus(c.esp, 4))?;
            cmp(c, direction, c.edx);
            set_byte(m, plus(c.eax, 0x828), c.edx)?;
            if direction as i32 > 0 {
                c.eax = add(c, c.eax, 0x81c);
                c.ecx = m.u32(c.eax)?;
                let here = word(m, c.ecx)?;
                cmp16(c, here, c.edx);
                if here != 0 {
                    c.ecx = add(c, c.ecx, 2);
                    m.set_u32(c.eax, c.ecx)?;
                }
            } else if (direction as i32) < 0 {
                c.ecx = plus(c.eax, 0x81c);
                c.edx = m.u32(c.ecx)?;
                let text = m.u32(plus(c.eax, 0x818))?;
                cmp(c, c.edx, text);
                if c.edx > text {
                    c.edx = add(c, c.edx, -2_i32 as u32);
                    m.set_u32(c.ecx, c.edx)?;
                }
            }
            edit_sound(c, m, 6, 0x238aa3)
        }
        0x238aa3 => m.ret(c, 4),
        _ => Err(invalid(pc)),
    }
}

/// `0x238aa6`, `0x238acf`, `0x238af8` and `0x238b21`: flip shift state
/// `which`, drop the states it excludes and relabel the 47 keys.
fn toggle_shift(c: &mut CpuAbi, m: &mut Guest, which: u32) -> Step {
    let (bit, kept) = [(1, 0xf5), (2, 0xf2), (4, 0xf5), (8, 0xf8)][which as usize];
    let at = plus(c.eax, 0x826);
    set_word(&mut c.ecx, word(m, at)?);
    test8(c, c.ecx & bit);
    let toggled = if c.ecx & bit != 0 {
        c.ecx & !bit
    } else {
        c.ecx | bit
    };
    set_word(&mut c.ecx, toggled);
    test16(c, c.ecx);
    store_word(m, at, c.ecx)?;
    let flags = byte(m, at)? & kept;
    set_byte(m, at, flags)?;
    test8(c, flags);

    enter(c, m, 0)?;
    pushes(c, m, &[c.ecx, c.ebx, c.esi])?;
    c.esi = signed_word(m, at)?;
    c.ebx = c.esi >> 3;
    c.ebx &= 0xffff_ff01;
    c.ecx = c.esi >> 1;
    c.edx = c.esi >> 2;
    set_byte(m, below(c.ebp, 3), c.ebx)?;
    set_low(&mut c.ebx, byte(m, at)?);
    c.ecx &= 0xffff_ff01;
    c.edx &= 0xffff_ff01;
    push(c, m, c.edi)?;
    c.ebx &= 0xffff_ff01;
    set_byte(m, below(c.ebp, 1), c.ecx)?;
    set_byte(m, below(c.ebp, 2), c.edx)?;
    c.edi = plus(c.eax, 0x82c);
    c.esi = zero(c);
    label_key(c, m)
}

fn label_key(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test8(c, c.ecx);
    let table = if c.ecx & 0xff != 0 {
        SYMBOL_LABELS
    } else {
        test8(c, c.edx);
        if c.edx & 0xff != 0 {
            test8(c, c.ebx);
            if c.ebx & 0xff != 0 {
                ACCENT_SHIFT_LABELS
            } else {
                ACCENT_LABELS
            }
        } else {
            let extra = byte(m, below(c.ebp, 3))?;
            cmp8(c, extra, 0);
            if extra != 0 {
                EXTRA_LABELS
            } else {
                test8(c, c.ebx);
                if c.ebx & 0xff != 0 {
                    PLAIN_LABELS
                } else {
                    SHIFT_LABELS
                }
            }
        }
    };
    c.eax = m.u32(plus(c.esi, table))?;
    push(c, m, c.eax)?;
    m.call(c, 0x2541b2, 0x238bdb)
}

fn shift(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        SHIFT => toggle_shift(c, m, 0),
        0x238bdb => {
            c.esi = add(c, c.esi, 4);
            c.edi = add(c, c.edi, 0x100);
            cmp(c, c.esi, 0xbc);
            if (c.esi as i32) < 0xbc {
                set_low(&mut c.ecx, byte(m, below(c.ebp, 1))?);
                set_low(&mut c.edx, byte(m, below(c.ebp, 2))?);
                return label_key(c, m);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

/// `0x238bf1(eax = screen)`: start creating a clan with the typed name.
fn create_clan(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let done = |c: &mut CpuAbi, m: &mut Guest| {
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        m.ret(c, 0)
    };
    match pc {
        0x238bf1 => {
            pushes(c, m, &[c.ebx, c.esi])?;
            c.esi = c.eax;
            m.call(c, PROFILE_INDEX, 0x238bfa)
        }
        0x238bfa => {
            c.esi = add(c, c.esi, 0x3730);
            c.ebx = c.eax;
            push(c, m, c.esi)?;
            m.call(c, 0xabe60, 0x238c08)
        }
        0x238c08 => {
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return done(c, m);
            }
            pushes(c, m, &[0, 0, 0x1a2cb7, c.eax])?;
            c.ecx = c.ebx;
            m.call(c, 0x1487c3, 0x238c1e)
        }
        0x238c1e => done(c, m),
        _ => Err(invalid(pc)),
    }
}

/// The request that loads the keyboard itself in window `1 << cl`.
fn request_keyboard(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    enter(c, m, 0x20)?;
    m.set_u32(below(c.ebp, 0x14), 0)?;
    logic_flags(c, 0);
    push(c, m, c.ebx)?;
    c.eax = zero(c);
    push(c, m, LOAD)?;
    c.eax = inc(c, c.eax);
    c.eax <<= c.ecx & 31;
    pushes(c, m, &[4, 2])?;
    c.edx = zero(c);
    push(c, m, c.eax)?;
    set_word(&mut c.eax, 0);
    logic_flags(c, 0);
    c.ecx = below(c.ebp, 0x20);
    m.call(c, PREPARE_LOAD, resume)
}

/// `0x238c21(cl = controller, context, text, limit)`.
fn invoke(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x238c21 => request_keyboard(c, m, 0x238c48),
        0x238c48 => {
            let slot = below(c.ebp, 4);
            run_load(c, m, slot, 0x238c4e)
        }
        0x238c4e => {
            let limit = m.u32(plus(c.ebp, 0x10))?;
            push(c, m, limit)?;
            c.ecx = m.u32(plus(c.ebp, 8))?;
            let text = m.u32(plus(c.ebp, 0xc))?;
            push(c, m, text)?;
            c.ebx = c.eax;
            m.set_u32(plus(c.eax, 0x610), c.ecx)?;
            m.call(c, SET_TEXT, 0x238c64)
        }
        0x238c64 => {
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0xc)
        }
        _ => Err(invalid(pc)),
    }
}

/// `0x238c69(cl = controller, context, variant kind, text, limit)`.
fn invoke_for_variant(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x238c69 => request_keyboard(c, m, 0x238c90),
        0x238c90 => {
            let slot = below(c.ebp, 4);
            run_load(c, m, slot, 0x238c96)
        }
        0x238c96 => {
            let limit = m.u32(plus(c.ebp, 0x14))?;
            push(c, m, limit)?;
            c.ebx = c.eax;
            c.eax = m.u32(plus(c.ebp, 8))?;
            let text = m.u32(plus(c.ebp, 0x10))?;
            push(c, m, text)?;
            m.set_u32(plus(c.ebx, 0x610), c.eax)?;
            m.call(c, SET_TEXT, 0x238cac)
        }
        0x238cac => {
            c.eax = m.u32(plus(c.ebp, 0xc))?;
            m.set_u32(plus(c.ebx, 0x614), c.eax)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0x10)
        }
        _ => Err(invalid(pc)),
    }
}

fn updated(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x238cba(eax = screen)`: hand the text to its widget.
fn update_text(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x238cba => {
            pushes(c, m, &[c.esi, 0])?;
            c.esi = c.eax;
            pushes(c, m, &[2, 6])?;
            c.ecx = c.esi;
            m.call(c, FIND_WIDGET, 0x238cca)
        }
        0x238cca => {
            test(c, c.eax);
            if c.eax == 0 {
                return updated(c, m);
            }
            c.esi = m.u32(plus(c.esi, 0x818))?;
            test(c, c.esi);
            if c.esi == 0 {
                return updated(c, m);
            }
            c.edx = m.u32(c.eax)?;
            c.ecx = c.eax;
            let method = m.u32(plus(c.edx, 0x3c))?;
            m.call(c, method, 0x238cdf)
        }
        0x238cdf => {
            c.edx = m.u32(c.eax)?;
            push(c, m, c.esi)?;
            c.ecx = c.eax;
            let method = m.u32(plus(c.edx, 4))?;
            m.call(c, method, 0x238ce7)
        }
        0x238ce7 => updated(c, m),
        _ => Err(invalid(pc)),
    }
}

/// The verdict byte of `valid_gamertag`, above its saved registers.
fn valid(c: &CpuAbi) -> u32 {
    plus(c.esp, 0xf)
}

fn gamertag_verdict(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let byte_value = byte(m, valid(c))?;
    set_low(&mut c.eax, byte_value);
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

fn bad_gamertag(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_byte(m, valid(c), 0)?;
    gamertag_verdict(c, m)
}

fn gamertag_end(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let ok = byte(m, valid(c))?;
    cmp8(c, ok, 0);
    if ok != 0 {
        cmp16(c, c.ebp, 0x10);
        set_byte(m, valid(c), u32::from((c.ebp as i16) < 0x10))?;
    }
    gamertag_verdict(c, m)
}

/// Look at character `bp`.
fn gamertag_character(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.ebp as u16 as i16 as u32;
    c.esi = c.edi.wrapping_add(c.eax.wrapping_mul(2));
    c.eax = zero(c);
    set_word(&mut c.eax, word(m, c.esi)?);
    test16(c, c.eax);
    if c.eax & 0xffff == 0 {
        return gamertag_end(c, m);
    }
    let ok = byte(m, valid(c))?;
    cmp8(c, ok, 0);
    if ok == 0 {
        return gamertag_verdict(c, m);
    }
    cmp16(c, c.eax, 0x20);
    if c.eax & 0xffff == 0x20 {
        return is_space(c, m);
    }
    pushes(c, m, &[c.eax, 0x45_9c80])?;
    m.call(c, IS_IN_SET, 0x238d51)
}

fn is_space(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = zero(c);
    set_word(&mut c.eax, word(m, c.esi)?);
    push(c, m, c.eax)?;
    m.call(c, IS_SPACE, 0x238d76)
}

fn gamertag_advance(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = inc(c, c.ebp);
    cmp16(c, c.ebp, 0x10);
    if (c.ebp as i16) < 0x10 {
        gamertag_character(c, m)
    } else {
        gamertag_end(c, m)
    }
}

fn gamertag_reject(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_byte(m, valid(c), 0)?;
    gamertag_advance(c, m)
}

/// A space may not end the name.
fn trailing_space(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = plus(c.ebp, 1);
    cmp16(c, c.ebx, 0x10);
    if c.ebx as i16 >= 0x10 {
        return gamertag_advance(c, m);
    }
    c.esi = word(m, c.esi)?;
    push(c, m, c.esi)?;
    m.call(c, IS_SPACE, 0x238da8)
}

/// `0x238ce9(edi = gamertag) -> al`.
fn valid_gamertag(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        VALID_GAMERTAG => {
            pushes(c, m, &[c.ecx, c.ebx])?;
            c.eax = zero(c);
            set_word(&mut c.eax, word(m, c.edi)?);
            push(c, m, c.ebp)?;
            c.ebp = zero(c);
            test16(c, c.eax);
            let empty = c.eax & 0xffff == 0;
            push(c, m, c.esi)?;
            set_byte(m, valid(c), 1)?;
            if empty {
                return bad_gamertag(c, m);
            }
            cmp16(c, c.eax, 0x20);
            if c.eax & 0xffff == 0x20 {
                return bad_gamertag(c, m);
            }
            pushes(c, m, &[c.eax, 0x45_9c80])?;
            m.call(c, IS_IN_SET, 0x238d17)
        }
        0x238d17 => {
            test(c, c.eax);
            let letter = c.eax != 0;
            c.ecx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            if !letter {
                return bad_gamertag(c, m);
            }
            gamertag_character(c, m)
        }
        0x238d51 => {
            test(c, c.eax);
            let known = c.eax != 0;
            c.ecx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            if known {
                return is_space(c, m);
            }
            set_word(&mut c.eax, word(m, c.esi)?);
            pushes(c, m, &[c.eax, 0x45_9ad0])?;
            m.call(c, IS_IN_SET, 0x238d65)
        }
        0x238d65 => {
            test(c, c.eax);
            let known = c.eax != 0;
            c.ecx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            if !known {
                return gamertag_reject(c, m);
            }
            is_space(c, m)
        }
        0x238d76 => {
            test(c, c.eax);
            let space = c.eax != 0;
            c.ecx = pop(c, m)?;
            if !space {
                return trailing_space(c, m);
            }
            c.eax = plus(c.ebp, 1);
            cmp16(c, c.eax, 0x10);
            if c.eax as i16 >= 0x10 {
                return gamertag_advance(c, m);
            }
            c.eax = c.eax as u16 as i16 as u32;
            c.eax = word(m, c.edi.wrapping_add(c.eax.wrapping_mul(2)))?;
            push(c, m, c.eax)?;
            m.call(c, IS_SPACE, 0x238d91)
        }
        0x238d91 => {
            test(c, c.eax);
            let doubled = c.eax != 0;
            c.ecx = pop(c, m)?;
            if doubled {
                return gamertag_reject(c, m);
            }
            trailing_space(c, m)
        }
        0x238da8 => {
            test(c, c.eax);
            let space = c.eax != 0;
            c.ecx = pop(c, m)?;
            if space {
                c.eax = c.ebx as u16 as i16 as u32;
                let next = word(m, c.edi.wrapping_add(c.eax.wrapping_mul(2)))?;
                cmp16(c, next, 0);
                if next == 0 {
                    return gamertag_reject(c, m);
                }
            }
            gamertag_advance(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn precache_label(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = below(c.ebp, 0x200);
    push(c, m, c.eax)?;
    c.eax = m.u32(plus(c.ebp, 8))?;
    m.call(c, 0x22f871, 0x238e0f)
}

fn precached(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0xc)
}

/// `0x238de7(screen, labels, count)`: warm the glyphs of each label.
fn precache(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        PRECACHE => {
            enter(c, m, 0x200)?;
            push(c, m, c.esi)?;
            c.esi = zero(c);
            let count = m.u32(plus(c.ebp, 0x10))?;
            cmp(c, count, c.esi);
            store_word(m, below(c.ebp, 0x200), c.esi)?;
            if count as i32 <= 0 {
                return precached(c, m);
            }
            push(c, m, c.edi)?;
            precache_label(c, m)
        }
        0x238e0f => {
            c.ecx = m.u32(plus(c.ebp, 0xc))?;
            c.edi = m.u32(plus(c.ecx, c.esi.wrapping_mul(4)))?;
            c.eax = m.u32(plus(c.eax, 0x1c))?;
            m.call(c, 0x1a0180, 0x238e1d)
        }
        0x238e1d => {
            c.eax = below(c.ebp, 0x200);
            push(c, m, c.eax)?;
            m.call(c, 0x22d2b7, 0x238e29)
        }
        0x238e29 => {
            push(c, m, 1)?;
            c.ecx = below(c.ebp, 0x200);
            m.call(c, 0x13ee20, 0x238e36)
        }
        0x238e36 => {
            c.esi = inc(c, c.esi);
            let count = m.u32(plus(c.ebp, 0x10))?;
            cmp(c, c.esi, count);
            if (c.esi as i32) < count as i32 {
                return precache_label(c, m);
            }
            c.edi = pop(c, m)?;
            precached(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn handle_item_event(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let pass = |c: &mut CpuAbi, m: &mut Guest| {
        push(c, m, c.esi)?;
        c.ecx = c.edi;
        m.call(c, 0x22ec73, 0x2377f1)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        m.ret(c, 4)
    };
    match pc {
        0x237797 => {
            push(c, m, c.esi)?;
            c.esi = m.u32(plus(c.esp, 8))?;
            let kind = m.u32(c.esi)?;
            cmp(c, kind, 5);
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            if kind != 5 {
                return pass(c, m);
            }
            c.edx = c.edi;
            m.call(c, SCREEN, 0x2377ab)
        }
        0x2377ab => {
            c.ecx = c.eax;
            c.eax = m.u32(plus(c.esi, 8))?;
            test(c, c.eax);
            if c.eax == 0 {
                set_word(&mut c.eax, word(m, plus(c.edi, 0xf8))?);
                return m.call(c, BUTTON, 0x2377c0);
            }
            cmp(c, c.eax, 1);
            if c.eax != 1 {
                return pass(c, m);
            }
            c.ecx = m.u32(plus(c.ecx, 0x610))?;
            cmp(c, c.ecx, 7);
            if c.ecx != 7 {
                cmp(c, c.ecx, 5);
                if c.ecx != 5 {
                    return pass(c, m);
                }
            }
            c.eax = m.u32(CONTROLLER_PROFILE)?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return pass(c, m);
            }
            push(c, m, c.eax)?;
            m.call(c, 0x215e60, 0x2377e9)
        }
        0x2377c0 => {
            set_low(&mut c.eax, 1);
            done(c, m)
        }
        0x2377e9 => pass(c, m),
        0x2377f1 => done(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `0x2377f6(ecx = key item) -> eax`: image 1 for a shift key that is on.
fn bitmap_index(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2377f6 => {
            c.edx = c.ecx;
            m.call(c, SCREEN, 0x2377fd)
        }
        0x2377fd => {
            c.ecx = signed_word(m, plus(c.edx, 0xf8))?;
            c.ecx = sub(c, c.ecx, 0x29);
            let mut state = 0;
            while c.ecx != 0 && state < 3 {
                c.ecx = dec(c, c.ecx, 32);
                state += 1;
            }
            let on = if c.ecx != 0 {
                false
            } else if state == 0 {
                let flags = byte(m, plus(c.eax, 0x826))?;
                test8(c, flags & 1);
                flags & 1 != 0
            } else {
                c.eax = signed_byte(m, plus(c.eax, 0x826))? >> state;
                test8(c, c.eax & 1);
                c.eax & 1 != 0
            };
            if on {
                c.eax = zero(c);
                c.eax = inc(c, c.eax);
                return m.ret(c, 0);
            }
            c.ecx = c.edx;
            Ok(TransferAbi::jump(0x254173))
        }
        _ => Err(invalid(pc)),
    }
}

#[cfg(test)]
mod tests;
