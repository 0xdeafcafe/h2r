//! The `user_interface_text` group: the UI text block's construction, layout
//! and draw, the placeholder expansion over its string and the parsers that
//! expansion calls. Every callee stays a guest call at its retail return
//! address. Integer, SSE, x87, flag, stack and memory effects happen in
//! retail's order, so a fault leaves the state retail would. See
//! docs/recompiler/emit/lift-pruning.md.
//!
//! A body runs from its entry (step 0) or from the continuation after one of
//! its calls, numbered in address order. Retail addresses name the labels.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, imul, leave, pop, push};

mod draw;
mod expand;
mod tokens;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:text_display_methods";
pub(crate) const NAME: &str = "Text display method";

#[derive(Debug)]
enum Trap {
    Memory(GuestFault),
    Event { pc: u32, code: u32, arg: u32 },
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Outcome = Result<TransferAbi, Trap>;
type Step<T = ()> = Result<T, Trap>;
type Run = fn(At, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

/// Where a body runs from.
#[derive(Clone, Copy)]
struct At {
    site: &'static Site,
    step: usize,
}

impl At {
    /// Calls `target`, continuing at `step`.
    fn call(self, cpu: &mut CpuAbi, mem: &mut Guest, target: u32, step: usize) -> Outcome {
        Ok(mem.call(cpu, target, self.site.resumes[step - 1])?)
    }
}

fn ret(cpu: &mut CpuAbi, mem: &mut Guest, arguments: u32) -> Outcome {
    Ok(mem.ret(cpu, arguments)?)
}

// In address order.
static SITES: [Site; 51] = [
    site(0x22_cc8e, 95, 0xcac76ff418808631, draw::construct, &[]),
    site(
        0x22_cd0a,
        62,
        0x6860dc72b307e8aa,
        draw::initialize,
        &[0x22_cd19],
    ),
    site(
        0x22_cd48,
        923,
        0xae561012990cd52d,
        draw::draw,
        &[
            0x22_cd5a, 0x22_cd95, 0x22_cdbf, 0x22_ce44, 0x22_ce8d, 0x22_ce95, 0x22_ceed, 0x22_cef5,
            0x22_cf47, 0x22_cf51, 0x22_cfc7, 0x22_cfd1, 0x22_d03f, 0x22_d071, 0x22_d095, 0x22_d0d3,
            0x22_d0dd,
        ],
    ),
    site(
        0x22_d0e3,
        37,
        0x218724e45356517d,
        draw::caret_bounds,
        &[0x22_d104],
    ),
    site(
        0x22_d108,
        53,
        0x86c00cf2afae1d72,
        draw::text_bounds,
        &[0x22_d117, 0x22_d11d, 0x22_d138],
    ),
    site(
        0x22_d13d,
        336,
        0xfda392440c0936ad,
        draw::bounds,
        &[
            0x22_d14f, 0x22_d16b, 0x22_d18f, 0x22_d197, 0x22_d205, 0x22_d210, 0x22_d269,
        ],
    ),
    site(
        0x22_d28d,
        42,
        0x3b36af549873cb9b,
        expand::strip_private_use,
        &[0x22_d29e],
    ),
    site(
        0x22_d2b7,
        55,
        0x8fae49ec5901f967,
        expand::parse_string,
        &[0x22_d2d5, 0x22_d2de, 0x22_d2e8],
    ),
    site(
        0x22_d2ee,
        360,
        0x82a1817c3f541f30,
        expand::expand,
        &[
            0x22_d302, 0x22_d35b, 0x22_d368, 0x22_d394, 0x22_d3bc, 0x22_d3ea, 0x22_d44e,
        ],
    ),
    site(
        0x22_d456,
        133,
        0xaee8c8db2504d857,
        tokens::gametype,
        &[0x22_d45c, 0x22_d467, 0x22_d4c8, 0x22_d4d7],
    ),
    site(
        0x22_d503,
        43,
        0xedc393b4af7891ca,
        tokens::variant_name,
        &[0x22_d508, 0x22_d51f, 0x22_d52a],
    ),
    site(
        0x22_d52e,
        56,
        0x0041ee7eb0b3a058,
        tokens::hopper_name,
        &[0x22_d539, 0x22_d551, 0x22_d561],
    ),
    site(
        0x22_d566,
        65,
        0x5f531af5d8c98cf4,
        tokens::hopper_description,
        &[0x22_d574, 0x22_d58f, 0x22_d5a2],
    ),
    site(
        0x22_d5a7,
        132,
        0x8c83d926fd3c4e0d,
        tokens::map_name,
        &[
            0x22_d5ba, 0x22_d5d1, 0x22_d5db, 0x22_d5e2, 0x22_d5ec, 0x22_d609, 0x22_d613, 0x22_d61c,
            0x22_d626,
        ],
    ),
    site(
        0x22_d62b,
        42,
        0x09d9827df7d16755,
        tokens::motion_sensor,
        &[0x22_d631, 0x22_d651],
    ),
    site(
        0x22_d655,
        39,
        0xceae58698dec8cc7,
        tokens::teams,
        &[0x22_d65b, 0x22_d678],
    ),
    site(
        0x22_d67c,
        19,
        0xec5626f7d0ea1d33,
        tokens::weapon_set,
        &[0x22_d68b],
    ),
    site(
        0x22_d68f,
        95,
        0x82293303469a6eb2,
        tokens::profile_name,
        &[0x22_d6c2, 0x22_d6d0, 0x22_d6ec],
    ),
    site(
        0x22_d6ee,
        66,
        0x11d87bed6bd8081c,
        tokens::gamertag,
        &[0x22_d71c, 0x22_d72c],
    ),
    site(
        0x22_d730,
        69,
        0x6b2532bda5f26680,
        tokens::countdown_clock,
        &[0x22_d736, 0x22_d73f, 0x22_d75e, 0x22_d771],
    ),
    site(
        0x22_d775,
        44,
        0xdf07391c3326eff9,
        tokens::matchmaking_countdown,
        &[0x22_d77b, 0x22_d78f, 0x22_d79d],
    ),
    site(
        0x22_d7a1,
        45,
        0x91d294ff3a78e4c5,
        tokens::new_content,
        &[0x22_d7be],
    ),
    site(
        0x22_d7ce,
        61,
        0x13a72aaeac5912b8,
        tokens::load_percent,
        &[0x22_d7d6, 0x22_d7e8, 0x22_d805],
    ),
    site(
        0x22_d80b,
        33,
        0x402ddcf14521c107,
        tokens::delayer,
        &[0x22_d810, 0x22_d81a, 0x22_d828],
    ),
    site(
        0x22_d82f,
        48,
        0xb7e3dc8781b8be1f,
        tokens::squad_leader,
        &[0x22_d835, 0x22_d847, 0x22_d850, 0x22_d85b],
    ),
    site(
        0x22_d85f,
        220,
        0x1372da414c3a94ee,
        tokens::service_quality,
        &[0x22_d87c, 0x22_d8b1, 0x22_d933],
    ),
    site(
        0x22_d93b,
        99,
        0x9d28af984496a03c,
        tokens::protocol,
        &[0x22_d940, 0x22_d99a],
    ),
    site(
        0x22_d99e,
        22,
        0x4e4788855403ca24,
        tokens::driver_gamertag,
        &[0x22_d9b1],
    ),
    site(
        0x22_d9b4,
        44,
        0x31097f4b5489a593,
        tokens::driver_clan,
        &[0x22_d9c8, 0x22_d9db],
    ),
    site(
        0x22_d9e0,
        45,
        0xd59f8949d1d6fece,
        tokens::quantity,
        &[0x22_da07],
    ),
    site(
        0x22_da0d,
        88,
        0xf614bc7802f39ac1,
        tokens::betrayer,
        &[0x22_da35, 0x22_da48, 0x22_da5e],
    ),
    site(
        0x22_da65,
        16,
        0xfeeecacbda6ba8d5,
        tokens::scoreboard,
        &[0x22_da72],
    ),
    site(
        0x22_da75,
        48,
        0x753b8828f6aed3ba,
        tokens::round_time,
        &[0x22_da95, 0x22_daa0],
    ),
    site(
        0x22_daa5,
        44,
        0xdc09ad109942201c,
        tokens::target_gamertag,
        &[0x22_dab3, 0x22_daba, 0x22_dacd],
    ),
    site(
        0x22_dad1,
        197,
        0xda5b9cbd106f8f49,
        tokens::player_count,
        &[0x22_db54, 0x22_db5b, 0x22_db64, 0x22_db6b, 0x22_db91],
    ),
    site(
        0x22_db96,
        74,
        0x4d6017207968afe3,
        tokens::coop_name,
        &[0x22_dbb8, 0x22_dbcc, 0x22_dbd6, 0x22_dbdb],
    ),
    site(
        0x22_dbe0,
        74,
        0x0cebab4e3b45cccd,
        tokens::coop_description,
        &[0x22_dc02, 0x22_dc16, 0x22_dc20, 0x22_dc25],
    ),
    site(
        0x22_dc2a,
        62,
        0x6a5bfdd7ba3426de,
        tokens::coop_difficulty,
        &[0x22_dc2f, 0x22_dc64],
    ),
    site(
        0x22_dc68,
        84,
        0xabaf8a404ad3b2cb,
        tokens::storage_blocks,
        &[0x22_dc8a, 0x22_dc91, 0x22_dca6, 0x22_dcb6],
    ),
    site(
        0x22_dcbc,
        420,
        0x44b5d30a3d7b2728,
        tokens::controller_button,
        &[0x22_dcd0, 0x22_de35, 0x22_de4b, 0x22_de5d],
    ),
    site(
        0x22_df04,
        165,
        0x55f276deba9e6146,
        tokens::controller_stick,
        &[0x22_df17, 0x22_df7e],
    ),
    site(
        0x22_dfa9,
        88,
        0x129e93ba8116eb22,
        tokens::target_clan,
        &[0x22_dfbc, 0x22_dfdc, 0x22_dff9],
    ),
    site(
        0x22_e001,
        107,
        0x83bd513bf9776915,
        tokens::target_title,
        &[0x22_e014, 0x22_e044, 0x22_e059, 0x22_e064],
    ),
    site(
        0x22_e06c,
        115,
        0xd0013ec66d90f635,
        tokens::target_clan_level,
        &[0x22_e089, 0x22_e0da],
    ),
    site(
        0x22_e0df,
        105,
        0x57dfeb306f9f4a85,
        tokens::driver_clan_level,
        &[0x22_e0fc, 0x22_e142],
    ),
    site(
        0x22_e148,
        49,
        0x00946d435508baf7,
        tokens::hour,
        &[0x22_e173],
    ),
    site(
        0x22_e179,
        29,
        0xd40106d24f473d30,
        tokens::minute,
        &[0x22_e190],
    ),
    site(0x22_e196, 29, 0x446087fe24cd768d, tokens::day, &[0x22_e1ad]),
    site(
        0x22_e1b3,
        29,
        0xd494e60763ada854,
        tokens::month,
        &[0x22_e1ca],
    ),
    site(
        0x22_e1d0,
        29,
        0x73ffc94ea9b848fe,
        tokens::year,
        &[0x22_e1e7],
    ),
    site(
        0x22_e1ed,
        142,
        0x13f6c1d28bb6f835,
        tokens::thumbstick,
        &[0x22_e276],
    ),
];

/// Fixed callees outside this module, with the bytes of arguments each pops.
const CALLEES: [(u32, u32); 61] = [
    (0x01_fa50, 28),
    (0x05_9590, 0),
    (0x06_41f0, 0),
    (0x06_48b0, 12),
    (0x06_49c0, 0),
    (0x06_4a10, 0),
    (0x06_4b00, 0),
    (0x08_cc20, 0),
    (0x12_2dd0, 8),
    (0x13_934d, 0),
    (0x13_e9c0, 16),
    (0x13_eb20, 0),
    (0x13_ec70, 0),
    (0x13_ed50, 0),
    (0x13_ed90, 0),
    (0x13_ee20, 4),
    (0x13_fac0, 0),
    (0x13_fae0, 0),
    (0x13_fc90, 0),
    (0x14_0420, 0),
    (0x14_8350, 0),
    (0x14_887e, 0),
    (0x14_8956, 0),
    (0x14_896e, 4),
    (0x14_8c9d, 0),
    (0x14_8d0d, 0),
    (0x14_8d61, 0),
    (0x14_de70, 0),
    (0x15_ea80, 0),
    (0x16_30e0, 0),
    (0x16_bae0, 0),
    (0x18_fc44, 0),
    (0x18_ff47, 0),
    (0x18_ffc3, 0),
    (0x19_44c0, 4),
    (0x19_4540, 4),
    (0x19_989d, 0),
    (0x19_9ebc, 0),
    (0x19_9ef8, 0),
    (0x19_a84e, 8),
    (0x19_a8d0, 0),
    (0x19_a902, 0),
    (0x19_aaa5, 0),
    (0x19_ac53, 0),
    (0x19_c1f0, 4),
    (0x19_c5f0, 4),
    (0x1a_0180, 4),
    (0x1a_3269, 0),
    (0x1a_33c4, 28),
    (0x1a_353a, 4),
    (0x21_6c40, 0),
    (0x23_5d69, 4),
    (0x23_60c3, 0),
    (0x23_620d, 0),
    (0x2a_fd10, 4),
    (0x2a_fd40, 4),
    (0x2a_fd70, 4),
    (0x32_07ed, 0),
    (0x32_0870, 0),
    (0x32_0890, 0),
    (0x32_1ce4, 0),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.into_iter().map(|(target, _)| target)
}

// Integer effects.

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const DF: u32 = 1 << 10;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32, sign: u32) -> u32 {
    u32::from(result == 0) * ZF
        + u32::from(result & sign != 0) * SF
        + u32::from((result as u8).count_ones() % 2 == 0) * PF
}

/// `inc`/`dec`: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, overflow: bool) {
    let flags = result_flags(result, 1 << 31) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, a == 0x8000_0000);
    result
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte logic result, sign from bit 7.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

/// A word logic result, sign from bit 15.
fn logic16(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u16 as i16 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn add_word(cpu: &mut CpuAbi, a: u16, b: u16) -> u16 {
    let (result, carry) = a.overflowing_add(b);
    let overflow = (!(a ^ b) & (a ^ result)) & 0x8000 != 0;
    let flags = result_flags(result.into(), 0x8000)
        | u32::from(carry) * CF
        | (u32::from(a ^ b ^ result) & AF)
        | u32::from(overflow) * OF;
    set_flags(cpu, STATUS, flags, STATUS);
    result
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `shl r, 1`.
fn double(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a << 1;
    let carry = a >> 31;
    let flags =
        result_flags(result, 1 << 31) | carry * CF | u32::from((result >> 31) != carry) * OF;
    set_flags(cpu, STATUS, flags, STATUS & !AF);
    result
}

/// `sar r, 1`: OF is clear.
fn halve(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = ((a as i32) >> 1) as u32;
    let flags = result_flags(result, 1 << 31) | (a & 1) * CF;
    set_flags(cpu, STATUS, flags, STATUS & !AF);
    result
}

/// `shr r, count` by 2 to 31.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

/// `shr r, 1`: OF is the old sign.
fn shr_one(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a >> 1;
    let flags = result_flags(result, 1 << 31) | (a & 1) * CF | (a >> 31) * OF;
    set_flags(cpu, STATUS, flags, STATUS & !AF);
    result
}

/// The flags a divide leaves: none defined.
fn undefined_flags(cpu: &mut CpuAbi) {
    set_flags(cpu, STATUS, 0, 0);
}

fn set_low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

fn set_word(value: u32, word: u16) -> u32 {
    (value & !0xffff) | u32::from(word)
}

// Stack and memory effects.

/// `[ebp + offset]`.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// `[esp + offset]`.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    cpu.esp = sub(cpu, cpu.esp, size);
}

fn push_memory(cpu: &mut CpuAbi, mem: &mut Guest, address: u32) -> Result<(), GuestFault> {
    let value = mem.u32(address)?;
    push(cpu, mem, value)
}

fn word(mem: &Guest, address: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read::<2>(address)?))
}

/// `movsx r32, word [address]`.
fn signed(mem: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(word(mem, address)? as i16 as u32)
}

fn put_word(mem: &mut Guest, address: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(address, value.to_le_bytes())
}

/// `and word [address], 0`.
fn clear_word(cpu: &mut CpuAbi, mem: &mut Guest, address: u32) -> Result<(), GuestFault> {
    mem.read::<2>(address)?;
    put_word(mem, address, 0)?;
    logic(cpu, 0);
    Ok(())
}

/// `or dword [address], -1`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, address: u32) -> Result<(), GuestFault> {
    mem.u32(address)?;
    mem.set_u32(address, u32::MAX)?;
    logic(cpu, u32::MAX);
    Ok(())
}

fn direction(cpu: &CpuAbi, width: u32) -> u32 {
    if cpu.eflags & DF == 0 {
        width
    } else {
        width.wrapping_neg()
    }
}

fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    let step = direction(cpu, 4);
    cpu.esi = cpu.esi.wrapping_add(step);
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(direction(cpu, 4));
    Ok(())
}

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        movsd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_movsb(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        let value = mem.u8(cpu.esi)?;
        mem.set_u8(cpu.edi, value)?;
        let step = direction(cpu, 1);
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

// SSE and x87 effects.

fn sse_value(cpu: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Step<u128> {
    ir::interp::sse_op(&mut cpu.mxcsr, op, args).map_err(|_| Trap::Event {
        pc,
        code: ShimEvent::SIMD_EXCEPTION,
        arg: 0,
    })
}

fn low(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

/// `op xmm, source` at `pc`.
fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Step {
    let value = u128::from_le_bytes(cpu.xmm[register]);
    let result = sse_value(cpu, pc, op, &[value, source.into()])?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// `cvttss2si r32, source` at `pc`.
fn truncate(cpu: &mut CpuAbi, pc: u32, source: u32) -> Step<u32> {
    Ok(sse_value(cpu, pc, SseOp::Cvttss2si, &[source.into()])? as u32)
}

/// `movss xmm, [address]`.
fn load(cpu: &mut CpuAbi, mem: &Guest, register: usize, address: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(address)?).to_le_bytes();
    Ok(())
}

/// `movss [address], xmm`.
fn save(cpu: &CpuAbi, mem: &mut Guest, register: usize, address: u32) -> Result<(), GuestFault> {
    mem.set_u32(address, low(cpu, register))
}

struct Operands<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(address, data, 1).map_err(|fault| {
            self.fault = Some(fault);
            address
        })
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), u32> {
        self.mem.write_bytes(address, data, 1).map_err(|fault| {
            self.fault = Some(fault);
            address
        })
    }
}

/// The x87 instruction `bytes` at `pc`; `operand` is its memory address.
fn x87(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, bytes: &[u8], operand: Option<u32>) -> Step {
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        if let Some(fault) = io.fault {
            return Err(Trap::Memory(fault));
        }
        // A refusal leaves the state: an exception was already pending, or
        // generated code stops on the instruction.
        let (code, arg) = if cpu.x87.status & 0x80 != 0 {
            (ShimEvent::FP_ERROR, cpu.x87.status.into())
        } else {
            (ShimEvent::UNMODELLED, 0)
        };
        return Err(Trap::Event { pc, code, arg });
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(operand) = operand {
        interp.x87.data_pointer = operand;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eflags = after.eflags;
    cpu.eflags_defined = after.eflags_defined;
    Ok(())
}

fn finish(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    outcome: Outcome,
) -> Result<TransferAbi, GuestFault> {
    let (pc, code, arg) = match outcome {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Event { pc, code, arg }) => (pc, code, arg),
    };
    cpu.eip = pc;
    let backtrace = ctx.backtrace(pc);
    Ok(match ShimEvent::decode(code, arg) {
        ShimEvent::Exception(exception) => TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        ShimEvent::Stop(reason) => TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason,
            backtrace,
        })),
        ShimEvent::Unknown { .. } => TransferAbi::fault(code),
    })
}

fn run(site: &'static Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let step = site
        .resumes
        .iter()
        .position(|&r| r == pc)
        .map_or(0, |i| i + 1);
    (site.run)(At { site, step }, cpu, mem)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown text display method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate text display method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected text display method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let outcome = run(site, entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, outcome)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let outcome = run(site, pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, outcome)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
