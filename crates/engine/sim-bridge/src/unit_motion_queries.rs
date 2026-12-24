//! The float and SSE unit and biped methods (`unit_motion_queries`), run
//! natively in place of their lifted bodies. Registers, flags, MXCSR, XMM,
//! stack slots and guest memory are left as retail leaves them, at every
//! access and SIMD exception that can fault too, and every callee stays one
//! guest call. A port binds only the whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod biped;
mod cpu;
#[cfg(test)]
mod tests;
mod unit;

// The Firefight Ghost hook intercepts the campaign check inside ping_type.
const GHOST_GATE: u32 = 0x000c_9869;

pub const FEATURE: &str = "host:unit_motion_query";
pub const NAME: &str = "Unit motion query";

type Exit = Result<TransferAbi, GuestFault>;
type Body = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Port {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u32,
    body: Body,
    /// The return addresses of its calls, and their continuation.
    resumes: &'static [u32],
    resume: Resume,
    calls: &'static [u32],
}

const fn leaf(entry: u32, len: usize, hash: u32, body: Body) -> Port {
    Port {
        entry,
        len,
        hash,
        body,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    }
}

fn no_resume(_: &mut CpuAbi, _: &mut Guest, pc: u32) -> Exit {
    unreachable!("a leaf has no resume at {pc:#x}")
}

// In address order.
#[rustfmt::skip]
static PORTS: &[Port] = &[
    Port { entry: 0x000c_42e0, len: 291, hash: 0xa143_42c7, body: unit::place,
        resumes: &[0x000c_434d, 0x000c_438c, 0x000c_43af, 0x000c_43b4, 0x000c_43ba, 0x000c_43d8,
            0x000c_43f9, 0x000c_43ff],
        resume: unit::place_resume,
        calls: &[0x000c_98a0, 0x0010_f930, 0x000d_6800, 0x000d_6a70, 0x000c_cff0, 0x000b_8540,
            0x000c_aa60, 0x000b_d020] },
    Port { entry: 0x000c_96b0, len: 187, hash: 0xae6b_b43f, body: unit::ping_thresholds,
        resumes: &[0x000c_96f4], resume: unit::ping_thresholds_resume, calls: &[0x001e_4a10] },
    Port { entry: 0x000c_9770, len: 292, hash: 0x48ef_07d4, body: unit::ping_type,
        resumes: &[0x000c_982b], resume: unit::ping_type_resume, calls: &[0x000c_96b0] },
    leaf(0x000d_c4c0, 116, 0x7630_4a56, biped::adjust_placement),
    Port { entry: 0x000d_ffa0, len: 200, hash: 0xa4d5_228e, body: biped::fix_transform,
        resumes: &[0x000e_0042], resume: biped::fix_transform_resume, calls: &[0x0003_0bf0] },
    Port { entry: 0x000e_0070, len: 348, hash: 0xfdb9_bddb, body: biped::exit_seat_end,
        resumes: &[0x000e_0097, 0x000e_00d3, 0x000e_0115, 0x000e_0149, 0x000e_016c, 0x000e_01ba],
        resume: biped::exit_seat_end_resume,
        calls: &[0x000b_af40, 0x0003_0bf0, 0x000e_57e0, 0x000d_f5f0, 0x000c_5460] },
    leaf(0x000e_0d70, 75, 0xba4b_3952, biped::melee_z_offset),
    Port { entry: 0x000e_5300, len: 353, hash: 0x99f5_8fbf, body: biped::impulse_vehicle_seat,
        resumes: &[0x000e_5388, 0x000e_53df, 0x000e_53ed, 0x000e_5458],
        resume: biped::impulse_vehicle_seat_resume,
        calls: &[0x000b_9dd0, 0x001c_fe70, 0x001d_0bb0, 0x001d_1160] },
    Port { entry: 0x0010_f930, len: 122, hash: 0xac2d_86e2, body: unit::set_animation_time,
        resumes: &[0x0010_f975, 0x0010_f9a4], resume: unit::set_animation_time_resume,
        calls: &[0x001c_cb40, 0x001c_6560] },
    leaf(0x0011_37b0, 178, 0x08e4_98a6, unit::interpolation_time),
    Port { entry: 0x0011_aac0, len: 75, hash: 0x4dce_0868, body: unit::raise_weapon,
        resumes: &[0x0011_ab07], resume: unit::weapon_blend_resume, calls: &[0x001d_9240] },
    Port { entry: 0x0011_ab10, len: 75, hash: 0xcee7_9c70, body: unit::lower_weapon,
        resumes: &[0x0011_ab57], resume: unit::weapon_blend_resume, calls: &[0x001d_9240] },
    Port { entry: 0x0024_f7b0, len: 147, hash: 0x0aef_d410, body: unit::compare_unit_vectors,
        resumes: &[0x0024_f7ba, 0x0024_f7c5, 0x0024_f7e0, 0x0024_f7eb],
        resume: unit::compare_unit_vectors_resume, calls: &[0x0024_f590, 0x0024_f6b0] },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS
        .iter()
        .flat_map(|port| port.calls.iter().copied())
        .filter(|&t| entries().all(|entry| entry != t))
        .chain([GHOST_GATE])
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
            .ok_or_else(|| format!("unknown unit motion query at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate unit motion query or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected unit motion query at {entry:#x}"));
        }
        let (body, resume) = (port.body, port.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| body(cpu, &mut ctx.memory()));
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                resume(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
