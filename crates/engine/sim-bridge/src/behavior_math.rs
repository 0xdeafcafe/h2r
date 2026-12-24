//! Retail float behaviour functions, `0x1a96b0..0x376910`: actor behaviour
//! evaluators and updates, their float helpers, and the fixed bounds' copies
//! and ratios.
//!
//! Each port keeps the registers, flags, x87 and SSE state, stack bytes and
//! the order of memory effects of the instructions it stands for, so a fault
//! leaves what retail leaves. Guest callees stay guest calls, resumed where
//! retail returns.

pub(crate) mod cpu;
mod evaluators;
mod geometry;
mod origin;
mod random;
mod updates;

use runtime::{CpuAbi, Dispatch, Guest};

pub const FEATURE: &str = "host:behavior_math";
pub const NAME: &str = "native behaviour math";

type Body = fn(&mut CpuAbi, &mut Guest) -> cpu::Step;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> cpu::Step;

struct Port {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u32,
    body: Body,
    resumes: &'static [u32],
    resume: Resume,
    calls: &'static [u32],
}

fn no_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> cpu::Step {
    cpu::ret(c, g, 0)
}

macro_rules! ports {
    ($($entry:literal $len:literal $hash:literal $body:path, $resume:path,
       [$($pc:literal),*] [$($call:literal),*];)*) => {
        const PORTS: &[Port] = &[$(Port {
            entry: $entry,
            len: $len,
            hash: $hash,
            body: $body,
            resumes: &[$($pc),*],
            resume: $resume,
            calls: &[$($call),*],
        }),*];
    };
}

ports! {
    0x1a_96b0 171 0xb2a1_9a38 updates::wait_timer, updates::wait_timer_resume,
        [0x1a_96ff] [0x1a_8fa0];
    0x1a_9c50 154 0x0404_c123 random::maybe_mark, random::maybe_mark_resume,
        [0x1a_9c89] [0x1e_4650];
    0x1a_9e00 177 0xb963_9ab2 updates::report_close, updates::report_close_resume,
        [0x1a_9e08, 0x1a_9e4b, 0x1a_9e88, 0x1a_9eab]
        [0x1e_2030, 0x25_d700, 0x1f_8640, 0x26_5c30];
    0x1a_b880 197 0x74e5_7ec8 updates::obey_order, updates::obey_order_resume,
        [0x1a_b8f6, 0x1a_b912] [0x1e_4290, 0x1f_4280];
    0x1a_c090 107 0x1f8b_6483 random::random_delay, no_resume, [] [];
    0x1a_cd30 103 0x0eb7_a68a geometry::alarmed, no_resume, [] [];
    0x1a_d4c0 140 0x1488_37b0 evaluators::within_reach, evaluators::within_reach_resume,
        [0x1a_d500] [0x1e_5450];
    0x1a_dba0 123 0x4ed1_d75c evaluators::crouch_range, evaluators::crouch_range_resume,
        [0x1a_dbf0] [0x1e_4ef0];
    0x1a_dc20 161 0x0dae_8579 evaluators::flinch_range, evaluators::flinch_range_resume,
        [0x1a_dc56] [0x1e_4ef0];
    0x1a_e3b0 143 0x1553_9b06 updates::range_latch, updates::range_latch_resume,
        [0x1a_e3d3, 0x1a_e41d] [0x1e_4be0, 0x1e_4a50];
    0x1b_0710 106 0x7f1f_66bf geometry::radii, no_resume, [] [];
    0x1b_3540 68 0x8987_b703 geometry::raise_flags, no_resume, [] [];
    0x1b_3600 112 0x2e0a_a55e updates::throw_at_point, updates::throw_at_point_resume,
        [0x1b_364a] [0x1f_4460];
    0x1b_39e0 151 0xbe41_0d7b updates::near_prop, updates::near_prop_resume,
        [0x1b_3a14, 0x1b_3a41] [0x25_d690];
    0x1b_50e0 148 0xc239_8494 evaluators::berserk_range, evaluators::berserk_range_resume,
        [0x1b_510a] [0x1e_4ef0];
    0x1b_5180 103 0x4868_505b evaluators::grenade_range, evaluators::grenade_range_resume,
        [0x1b_51aa] [0x1e_4ef0];
    0x1b_51f0 166 0xaf25_b9ac evaluators::melee_range, evaluators::melee_range_resume,
        [0x1b_521a] [0x1e_4ef0];
    0x1b_53a0 201 0x7e5a_c80b random::fire_chance, random::fire_chance_resume,
        [0x1b_53e4] [0x1e_4ef0];
    0x1b_6ef0 138 0xde8f_75fe evaluators::leap_range, evaluators::leap_range_resume,
        [0x1b_6f30, 0x1b_6f49] [0x25_d700, 0x1e_4d10];
    0x1b_6f80 121 0x7475_b760 evaluators::uncover_range, evaluators::uncover_range_resume,
        [0x1b_6fb7, 0x1b_6fc8] [0x1e_4d10, 0x25_d9b0];
    0x1b_70f0 152 0x350d_f9c2 evaluators::close_range, evaluators::close_range_resume,
        [0x1b_713a] [0x1e_4d10];
    0x1b_7190 126 0x42fb_cc2a evaluators::weapon_range, evaluators::weapon_range_resume,
        [0x1b_71d6] [0x1e_5450];
    0x1b_7860 145 0x8f26_adb3 geometry::face_along, no_resume, [] [];
    0x1b_c810 62 0xdb8c_eccf updates::start_search, updates::start_search_resume,
        [0x1b_c835] [0x1b_c5d0];
    0x1b_ce80 74 0xa496_ef6e geometry::raise_flags_and_hold, no_resume, [] [];
    0x1b_d3b0 80 0xad11_6a23 geometry::moving, no_resume, [] [];
    0x1b_e410 156 0x4a13_62dd geometry::aim_point, geometry::aim_point_resume,
        [0x1b_e45b, 0x1b_e47c] [0x1e_4a50, 0x26_fc80];
    0x1b_ef40 140 0x7259_e08e evaluators::charge_range, evaluators::charge_range_resume,
        [0x1b_ef76] [0x1e_4d10];
    0x1c_1670 192 0x6fea_2d89 updates::target_watch, updates::target_watch_resume,
        [0x1c_16e3, 0x1c_16ff, 0x1c_1726] [0x1f_86a0];
    0x1c_18f0 160 0x0458_b9e4 geometry::prop_stance, no_resume, [] [];
    0x37_67d0 49 0x209a_8035 origin::copy_low, no_resume, [] [];
    0x37_6810 49 0x4fbd_6685 origin::copy_high, no_resume, [] [];
    0x37_6850 99 0x56f0_06a1 origin::inverse_spans, no_resume, [] [];
    0x37_68c0 94 0x0fb4_f3b7 origin::high_ratios, no_resume, [] [];
}

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The guest bodies the ports call.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Install the ports named by `roots`. `bytes` reads the image; a body that
/// is not retail's is refused.
pub fn install<'a>(
    dispatch: &mut Dispatch,
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    roots: impl IntoIterator<Item = u32>,
) -> Result<(), String> {
    for entry in roots {
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| format!("unknown behaviour math at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!("duplicate behaviour math or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected behaviour math at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = body(cpu, &mut ctx.memory());
            cpu::finish(cpu, ctx, step)
        });
        if !port.resumes.is_empty() {
            let resume = port.resume;
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let step = resume(cpu, &mut ctx.memory(), pc);
                cpu::finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
