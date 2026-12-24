//! `user_interface_controller`'s slot queries over the four controller
//! records at `0x54e8e0`, `0xc70` apart. Leaves run straight through; the
//! methods that call keep their loops across guest calls, with the same
//! stack, registers and flags at each call and return as retail.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:ui_controller";
pub(crate) const NAME: &str = "UI controller query";

const BASE: u32 = 0x54_e8e0;
const STRIDE: u32 = 0xc70;
/// Guest functions this module calls.
const IS_GUEST: u32 = 0x1900a5;
const NEXT: u32 = 0x190262;
const TRY_GET: u32 = 0x18f576;
const GET_PROFILE: u32 = 0x18fc44;
const VOICE_OVERRIDE: u32 = 0x1999d7;
const FILL_PROFILES: u32 = 0x6ced0;
const LAST_LEVEL: u32 = 0x1910d9;
const LEVEL_PATH: u32 = 0x19c970;
/// The load functions `0x18f503` answers with.
const LOAD_SIGNED_IN: u32 = 0x18f474;
const LOAD_DEFAULT: u32 = 0x18f42d;

type Outcome = Result<TransferAbi, GuestFault>;
type Enter = fn(&mut CpuAbi, &mut Guest) -> Outcome;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The complete retail body, in hex.
    bytes: &'static str,
    enter: Enter,
    resume: Resume,
    resumes: &'static [u32],
}

const fn leaf(entry: u32, bytes: &'static str, enter: Enter) -> Site {
    Site {
        entry,
        bytes,
        enter,
        resume: no_resume,
        resumes: &[],
    }
}

const fn caller(
    entry: u32,
    bytes: &'static str,
    enter: Enter,
    resume: Resume,
    resumes: &'static [u32],
) -> Site {
    Site {
        entry,
        bytes,
        enter,
        resume,
        resumes,
    }
}

fn no_resume(_: u32, _: &mut CpuAbi, _: &mut Guest) -> Outcome {
    unreachable!("leaf methods register no resume")
}

// In address order.
static SITES: &[Site] = &[
    leaf(
        0x18f3c1,
        "8b442404c700040000008d81a8020000c20400",
        cached_profiles,
    ),
    leaf(0x18f4f6, "8a81dc11000088819c060000c3", pre_initialize),
    leaf(
        0x18f503,
        "80b9dc11000000b874f418007505b82df41800c3",
        load_function,
    ),
    leaf(
        0x18f576,
        "33c083f9ff740e69c9700c000081c1e0e854008bc1c3",
        try_and_get,
    ),
    leaf(
        0x18f8b8,
        "0fbf44240433c9390c85cc614e000f95c18ac1c20400",
        connected,
    ),
    leaf(
        0x18f8ce,
        "5683ceff3bfe743733d28bca69c9700c00008b81e0e85400c1e804a801740839b9e4e85400741685d28bce7c0883fa037d038d4a013bce8bd175cfeb028bf28bc65ec3",
        controller_for_user,
    ),
    caller(
        0x18f911,
        "33d233c08bc869c9700c00008b89e0e85400c1e904f6c101740142e83109000083f8ff75df668bc2c3",
        count_signed_in,
        count_signed_in_resume,
        &[0x18f931],
    ),
    caller(
        0x18f93a,
        "5633f633d28bc269c0700c00008b80e0e85400c1e804a801740c8bc2e84a07000084c07501468bc2e8fb0800008bd083faff75d1668bc65ec3",
        count_non_guests,
        count_non_guests_resume,
        &[0x18f95b, 0x18f967],
    ),
    caller(
        0x18fa4d,
        "5683ceff33d232c0837c24080175078bc2e8420600008bca69c9700c00008b89e0e85400c1e904f6c101740484c0740f8bc2e8de0700008bd03bd675c9eb028bf28bc65ec20400",
        first_signed_in,
        first_signed_in_resume,
        &[0x18fa63, 0x18fa84],
    ),
    caller(
        0x18fa94,
        "5683ceff33d28b4c24088bc26bc07003c18b080b4804741780780c00741183786c007c0b8bc2e8e605000084c0740f8bc2e8980700008bd03bd675caeb028bf28bc65ec20400",
        primary_live,
        primary_live_resume,
        &[0x18fabf, 0x18faca],
    ),
    caller(
        0x18fada,
        "5683caff33f633c08bc869c9700c0000f681e0e85400107403468bd0e86707000083f8ff75e283fe015e75038bc2c383c8ffc3",
        solo_player,
        solo_player_resume,
        &[0x18fafb],
    ),
    caller(
        0x18fc44,
        "578bf8e82af9ffff85c07419f600107414566a78598d7018f3a58b80f80100005e89035fc36a785933c0f3ab830bff5fc3",
        player_profile,
        player_profile_resume,
        &[0x18fc4c],
    ),
    leaf(
        0x18fc75,
        "32c033d283faff74438bca69c9700c000081c1e0e85400f60110741b8b89f80100008bc1c1e815a801750a3b4c24047504b001eb0232c083c9ff85d27c0883fa037d038d4a0184c08bd174b8c20400",
        profile_in_use,
    ),
    leaf(
        0x18fd7c,
        "69c9700c000083c8ff81c1e0e8540074068b81fc010000c3",
        desired_team,
    ),
    leaf(
        0x18ff47,
        "69c0700c000056576a1c05e0e85400598db0700400008bfaf3a55f5ec3",
        live_account,
    ),
    leaf(
        0x18ff64,
        "69c0700c000005e0e8540083b8140c0000ff750c83b8180c0000ff750333c0c333c040c3",
        clan_search,
    ),
    leaf(
        0x18ff88,
        "69c0700c000005e0e85400568db0e00400008b060b4604578bf9740db9a8010000f3a5b20166a5eb0d32d2b9a801000033c0f3ab66ab5f8ac25ec3",
        live_clan,
    ),
    leaf(
        0x18ffc3,
        "69c0700c000005e0e85400578bf98b88e00400000b88e40400007413566a24598db0820b0000f3a566a5b2015eeb0b6a2432d25933c0f3ab66ab8ac25fc3",
        clan_member,
    ),
    leaf(
        0x1900a5,
        "69c0700c00000550ed54006a00590f45c8f64108030f95c0c3",
        is_guest,
    ),
    caller(
        0x1900ff,
        "8b4424045733ffe89affffff84c075705633f63b74240c74508bc669c0700c00008d88e0e854008b01c1e805a80174398b44240c69c0700c00000550ed54006a005a0f45d081c17004000033c085c90f45c185d2741385c0740f8b0a3b0875098b4a043b480475014783c8ff85f67c0883fe037d038d460183f8ff8bf075945e668bc75fc20400",
        count_guests,
        count_guests_resume,
        &[0x19010b],
    ),
    caller(
        0x19022f,
        "33d233c0568bc869c9700c00008b89e0e85400c1e905f6c101740933f6468bc8d3e60bd6e80a00000083f8ff75d7668bc25ec3",
        live_mask,
        live_mask_resume,
        &[0x190258],
    ),
    leaf(
        0x190262,
        "83f8ff742385c0741b83f801741233c983f8020f94c18d0c8dffffffff8bc1c36a0258c333c040c333c0c3",
        next_controller,
    ),
    leaf(
        0x19028d,
        "32c033c98bd169d2700c00008b92e0e85400c1ea05f6c201751783caff85c97c0883f9037d038d510183faff8bca75d4c3b001c3",
        anyone_live,
    ),
    leaf(
        0x1902c1,
        "69c9700c00008b91e0e85400c1ea0433c0f6c20174068d81fcf45400c3",
        profile_name,
    ),
    caller(
        0x1904ff,
        "558bec81ece4010000535633f68d5dfc8d851cfeffff46e829f7ffff837dfcff0f45b578feffff8bc65e5bc9c3",
        last_campaign_level,
        last_campaign_level_resume,
        &[0x19051b],
    ),
    caller(
        0x1906da,
        "558bec81ecc0010000568bf0e8ec92000084c07404b001eb32538d9d40feffffe8d1c7edff6bf6708d843540feffff85c05b74158b080b4804740e8b4008a8037507c1e810a80174cc32c05ec9c3",
        voice_allowed,
        voice_allowed_resume,
        &[0x1906eb, 0x1906ff],
    ),
    leaf(
        0x1910b8,
        "83e800741948741248740b4874046a0458c36a0358c36a0258c333c040c333c0c3",
        render_window,
    ),
    caller(
        0x191117,
        "e8bdffffff83f8ff740e8bc833c040e845b8000085c07505b8e1e54300c3",
        level_path,
        level_path_resume,
        &[0x19111c, 0x19112b],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// What the lift must keep: the callees and the returned function pointers.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        VOICE_OVERRIDE,
        FILL_PROFILES,
        LAST_LEVEL,
        LEVEL_PATH,
        LOAD_SIGNED_IN,
        LOAD_DEFAULT,
    ]
    .into_iter()
}

// Instruction helpers. Each leaves the flags its x86 form leaves.

fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = (cpu.eax & !0xff) | u32::from(value);
}

fn set_ax(cpu: &mut CpuAbi, value: u32) {
    cpu.eax = (cpu.eax & !0xffff) | (value & 0xffff);
}

/// `test al, al`: the sign is bit 7.
fn test_al(cpu: &mut CpuAbi) -> bool {
    logic_flags(cpu, cpu.eax as u8 as i8 as u32);
    cpu.eax as u8 == 0
}

/// `xor r, r`, `or r, -1` and `and`/`test`: the result and its flags.
fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

/// `imul r, r, imm`: CF and OF say whether the signed product was cut; the
/// other status flags are undefined, and zero.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !STATUS) | if cut { CF | OF } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !STATUS) | CF | OF;
    product as u32
}

/// `inc`/`dec`: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, overflow: bool) -> u32 {
    let mut flags = 0;
    if result == 0 {
        flags |= ZF;
    }
    if result >> 31 != 0 {
        flags |= SF;
    }
    if (result as u8).count_ones() % 2 == 0 {
        flags |= PF;
    }
    flags |= (a ^ 1 ^ result) & AF;
    if overflow {
        flags |= OF;
    }
    cpu.eflags = (cpu.eflags & !(STATUS & !CF)) | flags;
    cpu.eflags_defined |= STATUS & !CF;
    result
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    step_flags(cpu, a, a.wrapping_add(1), a == 0x7fff_ffff)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    step_flags(cpu, a, a.wrapping_sub(1), a == 0x8000_0000)
}

/// `imul r, index, 0xc70; add r, 0x54e8e0`.
fn record(cpu: &mut CpuAbi, index: u32) -> u32 {
    let offset = imul(cpu, index, STRIDE);
    add(cpu, offset, BASE)
}

/// `test r, r; jl; cmp r, 3; jge; lea next, [r+1]` with `next` already -1.
fn following(cpu: &mut CpuAbi, index: u32) -> u32 {
    logic_flags(cpu, index);
    if (index as i32) < 0 {
        return u32::MAX;
    }
    cmp(cpu, index, 3);
    if (index as i32) >= 3 {
        u32::MAX
    } else {
        index.wrapping_add(1)
    }
}

/// `rep movsd`/`movsw`/`stos`: element-wise, so a fault leaves progress.
fn string_step(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 4);
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn movsw(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 2);
    let value: [u8; 2] = mem.read(cpu.esi)?;
    mem.write(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(step);
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 4);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn stosw(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 2);
    mem.write(cpu.edi, (cpu.eax as u16).to_le_bytes())?;
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

// Leaves.

fn cached_profiles(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    mem.set_u32(cpu.eax, 4)?;
    cpu.eax = cpu.ecx.wrapping_add(0x2a8);
    mem.ret(cpu, 4)
}

fn pre_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    set_al(cpu, mem.u8(cpu.ecx.wrapping_add(0x11dc))?);
    mem.set_u8(cpu.ecx.wrapping_add(0x69c), cpu.eax as u8)?;
    mem.ret(cpu, 0)
}

fn load_function(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let signed_in = mem.u8(cpu.ecx.wrapping_add(0x11dc))?;
    sub_flags(cpu, u32::from(signed_in), 0, 8);
    cpu.eax = if signed_in != 0 {
        LOAD_SIGNED_IN
    } else {
        LOAD_DEFAULT
    };
    mem.ret(cpu, 0)
}

fn try_and_get(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx != u32::MAX {
        cpu.ecx = record(cpu, cpu.ecx);
        cpu.eax = cpu.ecx;
    }
    mem.ret(cpu, 0)
}

fn connected(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let bytes: [u8; 2] = mem.read(cpu.esp.wrapping_add(4))?;
    cpu.eax = i16::from_le_bytes(bytes) as u32;
    cpu.ecx = logic(cpu, 0);
    let handle = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(0x4e_61cc))?;
    cmp(cpu, handle, cpu.ecx);
    cpu.ecx = u32::from(handle != 0);
    set_al(cpu, cpu.ecx as u8);
    mem.ret(cpu, 4)
}

fn controller_for_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX);
    cmp(cpu, cpu.edi, cpu.esi);
    if cpu.edi != cpu.esi {
        cpu.edx = logic(cpu, 0);
        loop {
            cpu.ecx = imul(cpu, cpu.edx, STRIDE);
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(BASE))? >> 4;
            if logic(cpu, cpu.eax & 1) != 0 {
                let user = mem.u32(cpu.ecx.wrapping_add(BASE + 4))?;
                cmp(cpu, user, cpu.edi);
                if user == cpu.edi {
                    cpu.esi = cpu.edx;
                    break;
                }
            }
            cpu.ecx = cpu.esi;
            let next = following(cpu, cpu.edx);
            if next != u32::MAX {
                cpu.ecx = next;
            }
            cmp(cpu, cpu.ecx, cpu.esi);
            cpu.edx = cpu.ecx;
            if cpu.ecx == cpu.esi {
                break;
            }
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn profile_in_use(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic_flags(cpu, 0);
    set_al(cpu, 0);
    cpu.edx = logic(cpu, 0);
    loop {
        cmp(cpu, cpu.edx, u32::MAX);
        if cpu.edx == u32::MAX {
            break;
        }
        cpu.ecx = cpu.edx;
        cpu.ecx = record(cpu, cpu.ecx);
        let flags = mem.u8(cpu.ecx)?;
        if logic(cpu, u32::from(flags & 0x10)) != 0 {
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x1f8))?;
            cpu.eax = cpu.ecx >> 0x15;
            let mut found = false;
            if logic(cpu, cpu.eax & 1) == 0 {
                let id = mem.u32(cpu.esp.wrapping_add(4))?;
                cmp(cpu, cpu.ecx, id);
                found = cpu.ecx == id;
            }
            if found {
                set_al(cpu, 1);
            } else {
                logic_flags(cpu, 0);
                set_al(cpu, 0);
            }
        }
        cpu.ecx = logic(cpu, u32::MAX);
        let next = following(cpu, cpu.edx);
        if next != u32::MAX {
            cpu.ecx = next;
        }
        let found = !test_al(cpu);
        cpu.edx = cpu.ecx;
        if found {
            break;
        }
    }
    mem.ret(cpu, 4)
}

fn desired_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = imul(cpu, cpu.ecx, STRIDE);
    cpu.eax = logic(cpu, u32::MAX);
    cpu.ecx = add(cpu, offset, BASE);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x1fc))?;
    }
    mem.ret(cpu, 0)
}

fn live_account(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = imul(cpu, cpu.eax, STRIDE);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0x1c)?;
    cpu.eax = add(cpu, cpu.eax, BASE);
    cpu.ecx = pop(cpu, mem)?;
    cpu.esi = cpu.eax.wrapping_add(0x470);
    cpu.edi = cpu.edx;
    rep_movsd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn clan_search(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = imul(cpu, cpu.eax, STRIDE);
    cpu.eax = add(cpu, offset, BASE);
    let low = mem.u32(cpu.eax.wrapping_add(0xc14))?;
    cmp(cpu, low, u32::MAX);
    let mut idle = false;
    if low == u32::MAX {
        let high = mem.u32(cpu.eax.wrapping_add(0xc18))?;
        cmp(cpu, high, u32::MAX);
        idle = high == u32::MAX;
    }
    cpu.eax = logic(cpu, 0);
    if !idle {
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 0)
}

fn live_clan(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = imul(cpu, cpu.eax, STRIDE);
    cpu.eax = add(cpu, offset, BASE);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax.wrapping_add(0x4e0);
    cpu.eax = mem.u32(cpu.esi)?;
    let high = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.eax = logic(cpu, cpu.eax | high);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    let present = cpu.eax != 0;
    if present {
        cpu.ecx = 0x1a8;
        rep_movsd(cpu, mem)?;
        cpu.edx = (cpu.edx & !0xff) | 1;
        movsw(cpu, mem)?;
    } else {
        logic_flags(cpu, 0);
        cpu.edx &= !0xff;
        cpu.ecx = 0x1a8;
        cpu.eax = logic(cpu, 0);
        rep_stosd(cpu, mem)?;
        stosw(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    set_al(cpu, cpu.edx as u8);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn clan_member(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = imul(cpu, cpu.eax, STRIDE);
    cpu.eax = add(cpu, offset, BASE);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x4e0))?;
    let high = mem.u32(cpu.eax.wrapping_add(0x4e4))?;
    cpu.ecx = logic(cpu, cpu.ecx | high);
    if cpu.ecx != 0 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, 0x24)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.esi = cpu.eax.wrapping_add(0xb82);
        rep_movsd(cpu, mem)?;
        movsw(cpu, mem)?;
        cpu.edx = (cpu.edx & !0xff) | 1;
        cpu.esi = pop(cpu, mem)?;
    } else {
        push(cpu, mem, 0x24)?;
        logic_flags(cpu, 0);
        cpu.edx &= !0xff;
        cpu.ecx = pop(cpu, mem)?;
        cpu.eax = logic(cpu, 0);
        rep_stosd(cpu, mem)?;
        stosw(cpu, mem)?;
    }
    set_al(cpu, cpu.edx as u8);
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn is_guest(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = imul(cpu, cpu.eax, STRIDE);
    cpu.eax = add(cpu, offset, 0x54_ed50);
    push(cpu, mem, 0)?;
    cpu.ecx = pop(cpu, mem)?;
    if cpu.eax != 0 {
        cpu.ecx = cpu.eax;
    }
    let flags = mem.u8(cpu.ecx.wrapping_add(8))?;
    let guest = logic(cpu, u32::from(flags & 3)) != 0;
    set_al(cpu, u8::from(guest));
    mem.ret(cpu, 0)
}

fn next_controller(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        cpu.eax = logic(cpu, 0);
    } else if logic(cpu, cpu.eax) == 0 {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
    } else {
        cmp(cpu, cpu.eax, 1);
        if cpu.eax == 1 {
            push(cpu, mem, 2)?;
            cpu.eax = pop(cpu, mem)?;
        } else {
            cpu.ecx = logic(cpu, 0);
            cmp(cpu, cpu.eax, 2);
            cpu.ecx = u32::from(cpu.eax == 2);
            cpu.ecx = cpu.ecx.wrapping_mul(4).wrapping_sub(1);
            cpu.eax = cpu.ecx;
        }
    }
    mem.ret(cpu, 0)
}

fn anyone_live(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic_flags(cpu, 0);
    set_al(cpu, 0);
    cpu.ecx = logic(cpu, 0);
    loop {
        cpu.edx = cpu.ecx;
        cpu.edx = imul(cpu, cpu.edx, STRIDE);
        cpu.edx = mem.u32(cpu.edx.wrapping_add(BASE))? >> 5;
        if logic(cpu, cpu.edx & 1) != 0 {
            set_al(cpu, 1);
            break;
        }
        cpu.edx = logic(cpu, u32::MAX);
        let next = following(cpu, cpu.ecx);
        if next != u32::MAX {
            cpu.edx = next;
        }
        cmp(cpu, cpu.edx, u32::MAX);
        cpu.ecx = cpu.edx;
        if cpu.edx == u32::MAX {
            break;
        }
    }
    mem.ret(cpu, 0)
}

fn profile_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = imul(cpu, cpu.ecx, STRIDE);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(BASE))? >> 4;
    cpu.eax = logic(cpu, 0);
    if logic(cpu, cpu.edx & 1) != 0 {
        cpu.eax = cpu.ecx.wrapping_add(0x54_f4fc);
    }
    mem.ret(cpu, 0)
}

fn render_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    sub_flags(cpu, cpu.eax, 0, 32);
    if cpu.eax == 0 {
        cpu.eax = logic(cpu, 0);
        return mem.ret(cpu, 0);
    }
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax == 0 {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
        return mem.ret(cpu, 0);
    }
    let mut window = 4;
    for value in [2, 3] {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            window = value;
            break;
        }
    }
    push(cpu, mem, window)?;
    cpu.eax = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// Methods that call.

fn count_signed_in(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = logic(cpu, 0);
    cpu.eax = logic(cpu, 0);
    count_signed_in_body(cpu, mem)
}

fn count_signed_in_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, STRIDE);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(BASE))? >> 4;
    if logic(cpu, cpu.ecx & 1) != 0 {
        cpu.edx = inc(cpu, cpu.edx);
    }
    mem.call(cpu, NEXT, 0x18f931)
}

fn count_signed_in_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        return count_signed_in_body(cpu, mem);
    }
    set_ax(cpu, cpu.edx);
    mem.ret(cpu, 0)
}

fn count_non_guests(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, 0);
    cpu.edx = logic(cpu, 0);
    count_non_guests_body(cpu, mem)
}

fn count_non_guests_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edx;
    cpu.eax = imul(cpu, cpu.eax, STRIDE);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(BASE))? >> 4;
    if logic(cpu, cpu.eax & 1) != 0 {
        cpu.eax = cpu.edx;
        return mem.call(cpu, IS_GUEST, 0x18f95b);
    }
    cpu.eax = cpu.edx;
    mem.call(cpu, NEXT, 0x18f967)
}

fn count_non_guests_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x18f95b {
        if test_al(cpu) {
            cpu.esi = inc(cpu, cpu.esi);
        }
        cpu.eax = cpu.edx;
        return mem.call(cpu, NEXT, 0x18f967);
    }
    cpu.edx = cpu.eax;
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx != u32::MAX {
        return count_non_guests_body(cpu, mem);
    }
    set_ax(cpu, cpu.esi);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn first_signed_in(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX);
    cpu.edx = logic(cpu, 0);
    first_signed_in_body(cpu, mem)
}

fn first_signed_in_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic_flags(cpu, 0);
    set_al(cpu, 0);
    let skip_guests = mem.u32(cpu.esp.wrapping_add(8))?;
    cmp(cpu, skip_guests, 1);
    if skip_guests == 1 {
        cpu.eax = cpu.edx;
        return mem.call(cpu, IS_GUEST, 0x18fa63);
    }
    first_signed_in_test(cpu, mem)
}

fn first_signed_in_test(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.edx;
    cpu.ecx = imul(cpu, cpu.ecx, STRIDE);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(BASE))? >> 4;
    if logic(cpu, cpu.ecx & 1) != 0 && test_al(cpu) {
        cpu.esi = cpu.edx;
        return finish_found(cpu, mem, 4);
    }
    cpu.eax = cpu.edx;
    mem.call(cpu, NEXT, 0x18fa84)
}

/// `mov eax, esi; pop esi; ret n`.
fn finish_found(cpu: &mut CpuAbi, mem: &mut Guest, pops: u32) -> Outcome {
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, pops)
}

fn first_signed_in_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x18fa63 {
        return first_signed_in_test(cpu, mem);
    }
    cpu.edx = cpu.eax;
    cmp(cpu, cpu.edx, cpu.esi);
    if cpu.edx != cpu.esi {
        return first_signed_in_body(cpu, mem);
    }
    finish_found(cpu, mem, 4)
}

fn primary_live(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX);
    cpu.edx = logic(cpu, 0);
    primary_live_body(cpu, mem)
}

fn primary_live_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(8))?;
    cpu.eax = cpu.edx;
    cpu.eax = imul(cpu, cpu.eax, 0x70);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = mem.u32(cpu.eax)?;
    let high = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.ecx = logic(cpu, cpu.ecx | high);
    if cpu.ecx != 0 {
        let online = mem.u8(cpu.eax.wrapping_add(0xc))?;
        sub_flags(cpu, u32::from(online), 0, 8);
        if online != 0 {
            let state = mem.u32(cpu.eax.wrapping_add(0x6c))?;
            cmp(cpu, state, 0);
            if (state as i32) >= 0 {
                cpu.eax = cpu.edx;
                return mem.call(cpu, IS_GUEST, 0x18fabf);
            }
        }
    }
    cpu.eax = cpu.edx;
    mem.call(cpu, NEXT, 0x18faca)
}

fn primary_live_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x18fabf {
        if test_al(cpu) {
            cpu.esi = cpu.edx;
            return finish_found(cpu, mem, 4);
        }
        cpu.eax = cpu.edx;
        return mem.call(cpu, NEXT, 0x18faca);
    }
    cpu.edx = cpu.eax;
    cmp(cpu, cpu.edx, cpu.esi);
    if cpu.edx != cpu.esi {
        return primary_live_body(cpu, mem);
    }
    finish_found(cpu, mem, 4)
}

fn solo_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.edx = logic(cpu, u32::MAX);
    cpu.esi = logic(cpu, 0);
    cpu.eax = logic(cpu, 0);
    solo_player_body(cpu, mem)
}

fn solo_player_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, STRIDE);
    let flags = mem.u8(cpu.ecx.wrapping_add(BASE))?;
    if logic(cpu, u32::from(flags & 0x10)) != 0 {
        cpu.esi = inc(cpu, cpu.esi);
        cpu.edx = cpu.eax;
    }
    mem.call(cpu, NEXT, 0x18fafb)
}

fn solo_player_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        return solo_player_body(cpu, mem);
    }
    cmp(cpu, cpu.esi, 1);
    let one = cpu.esi == 1;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = if one { cpu.edx } else { logic(cpu, u32::MAX) };
    mem.ret(cpu, 0)
}

fn player_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    mem.call(cpu, TRY_GET, 0x18fc4c)
}

fn player_profile_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut used = false;
    if logic(cpu, cpu.eax) != 0 {
        let flags = mem.u8(cpu.eax)?;
        used = logic(cpu, u32::from(flags & 0x10)) != 0;
    }
    if used {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, 0x78)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.esi = cpu.eax.wrapping_add(0x18);
        rep_movsd(cpu, mem)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1f8))?;
        cpu.esi = pop(cpu, mem)?;
        mem.set_u32(cpu.ebx, cpu.eax)?;
    } else {
        push(cpu, mem, 0x78)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.eax = logic(cpu, 0);
        rep_stosd(cpu, mem)?;
        mem.u32(cpu.ebx)?;
        mem.set_u32(cpu.ebx, u32::MAX)?;
        logic_flags(cpu, u32::MAX);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn count_guests(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, 0);
    mem.call(cpu, IS_GUEST, 0x19010b)
}

fn count_guests_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if test_al(cpu) {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        loop {
            count_guest(cpu, mem)?;
            cpu.eax = logic(cpu, u32::MAX);
            let next = following(cpu, cpu.esi);
            if next != u32::MAX {
                cpu.eax = next;
            }
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.esi = cpu.eax;
            if cpu.eax == u32::MAX {
                break;
            }
        }
        cpu.esi = pop(cpu, mem)?;
    }
    set_ax(cpu, cpu.edi);
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// One record of `0x1900ff`'s loop: count it if it is the host's guest.
fn count_guest(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let host = mem.u32(cpu.esp.wrapping_add(0xc))?;
    cmp(cpu, cpu.esi, host);
    if cpu.esi == host {
        return Ok(());
    }
    cpu.eax = cpu.esi;
    cpu.eax = imul(cpu, cpu.eax, STRIDE);
    cpu.ecx = cpu.eax.wrapping_add(BASE);
    cpu.eax = mem.u32(cpu.ecx)? >> 5;
    if logic(cpu, cpu.eax & 1) == 0 {
        return Ok(());
    }
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0xc))?;
    cpu.eax = imul(cpu, cpu.eax, STRIDE);
    cpu.eax = add(cpu, cpu.eax, 0x54_ed50);
    push(cpu, mem, 0)?;
    cpu.edx = pop(cpu, mem)?;
    if cpu.eax != 0 {
        cpu.edx = cpu.eax;
    }
    cpu.ecx = add(cpu, cpu.ecx, 0x470);
    cpu.eax = logic(cpu, 0);
    if logic(cpu, cpu.ecx) != 0 {
        cpu.eax = cpu.ecx;
    }
    if logic(cpu, cpu.edx) == 0 || logic(cpu, cpu.eax) == 0 {
        return Ok(());
    }
    for offset in [0, 4] {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(offset))?;
        let other = mem.u32(cpu.eax.wrapping_add(offset))?;
        cmp(cpu, cpu.ecx, other);
        if cpu.ecx != other {
            return Ok(());
        }
    }
    cpu.edi = inc(cpu, cpu.edi);
    Ok(())
}

fn live_mask(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = logic(cpu, 0);
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, cpu.esi)?;
    live_mask_body(cpu, mem)
}

fn live_mask_body(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, STRIDE);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(BASE))? >> 5;
    if logic(cpu, cpu.ecx & 1) != 0 {
        cpu.ecx = cpu.eax;
        cpu.esi = 1u32.wrapping_shl(cpu.ecx & 31);
        cpu.edx = logic(cpu, cpu.edx | cpu.esi);
    }
    mem.call(cpu, NEXT, 0x190258)
}

fn live_mask_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        return live_mask_body(cpu, mem);
    }
    set_ax(cpu, cpu.edx);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn last_campaign_level(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    sub_flags(cpu, cpu.esp, 0x1e4, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x1e4);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, 0);
    cpu.ebx = cpu.ebp.wrapping_sub(4);
    cpu.eax = cpu.ebp.wrapping_sub(0x1e4);
    cpu.esi = inc(cpu, cpu.esi);
    mem.call(cpu, GET_PROFILE, 0x19051b)
}

fn last_campaign_level_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let id = mem.u32(cpu.ebp.wrapping_sub(4))?;
    cmp(cpu, id, u32::MAX);
    let level = mem.u32(cpu.ebp.wrapping_sub(0x188))?;
    if id != u32::MAX {
        cpu.esi = level;
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn voice_allowed(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    sub_flags(cpu, cpu.esp, 0x1c0, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x1c0);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    mem.call(cpu, VOICE_OVERRIDE, 0x1906eb)
}

fn voice_allowed_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x1906eb {
        if !test_al(cpu) {
            set_al(cpu, 1);
            return voice_leave(cpu, mem);
        }
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.ebp.wrapping_sub(0x1c0);
        return mem.call(cpu, FILL_PROFILES, 0x1906ff);
    }
    cpu.esi = imul(cpu, cpu.esi, 0x70);
    cpu.eax = cpu.ebp.wrapping_add(cpu.esi).wrapping_sub(0x1c0);
    logic_flags(cpu, cpu.eax);
    cpu.ebx = pop(cpu, mem)?;
    let mut muted = true;
    if cpu.eax != 0 {
        cpu.ecx = mem.u32(cpu.eax)?;
        let high = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.ecx = logic(cpu, cpu.ecx | high);
        if cpu.ecx != 0 {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
            if logic(cpu, cpu.eax & 3) == 0 {
                cpu.eax >>= 0x10;
                muted = logic(cpu, cpu.eax & 1) != 0;
            }
        }
    }
    if muted {
        logic_flags(cpu, 0);
        set_al(cpu, 0);
    } else {
        set_al(cpu, 1);
    }
    voice_leave(cpu, mem)
}

fn voice_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn level_path(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.call(cpu, LAST_LEVEL, 0x19111c)
}

fn level_path_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19111c {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = cpu.eax;
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            return mem.call(cpu, LEVEL_PATH, 0x19112b);
        }
    } else if logic(cpu, cpu.eax) != 0 {
        return mem.ret(cpu, 0);
    }
    cpu.eax = 0x43_e5e1;
    mem.ret(cpu, 0)
}

fn unhex(hex: &str) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
    hex.as_bytes()
        .chunks_exact(2)
        .map(|p| digit(p[0]) << 4 | digit(p[1]))
        .collect()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI controller query at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI controller query or resume at {entry:#x}"
        );
        let body = unhex(site.bytes);
        ensure!(
            x.bytes_at(entry, body.len())? == body.as_slice(),
            "unexpected UI controller query at {entry:#x}"
        );
        let (enter, resume) = (site.enter, site.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            enter(cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                resume(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
