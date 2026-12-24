//! The `matrix_math` and `real_math` callbacks that use the x87 unit, run
//! natively in place of their lifted bodies. Each keeps retail's registers,
//! flags, SSE and x87 state and stack bytes, in retail's access order; a call
//! retail makes stays a guest call, resumed where retail returns. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::guest::{Access, FaultReason};
use runtime::{Dispatch, GuestFault, TransferAbi};

/// The integer and SSE instructions, the math callbacks' own.
#[allow(clippy::duplicate_mod, dead_code)]
#[path = "math_callbacks/cpu.rs"]
mod sse;

mod angles;
mod axes;
mod fpu;
mod pills;
mod rotation;
mod scalar;
mod steer;
#[cfg(test)]
mod tests;

use sse::Op;

pub const FEATURE: &str = "host:math_x87";
pub const NAME: &str = "Math x87 callback";

fn unsupported() -> GuestFault {
    GuestFault {
        addr: 0,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

type Body = fn(&mut Op<'_>) -> Result<TransferAbi, GuestFault>;

struct Port {
    entry: u32,
    /// Retail's extent and the FNV-1a of those bytes.
    len: usize,
    hash: u32,
    body: Body,
    /// The return addresses of its calls and what runs from them.
    resume: Option<(&'static [u32], Body)>,
    /// The functions it calls.
    calls: &'static [u32],
}

const fn leaf(entry: u32, len: usize, hash: u32, body: Body) -> Port {
    Port {
        entry,
        len,
        hash,
        body,
        resume: None,
        calls: &[],
    }
}

const fn caller(
    entry: u32,
    len: usize,
    hash: u32,
    body: Body,
    resume: &'static [u32],
    after: Body,
    calls: &'static [u32],
) -> Port {
    Port {
        entry,
        len,
        hash,
        body,
        resume: Some((resume, after)),
        calls,
    }
}

// In address order.
#[rustfmt::skip]
const PORTS: &[Port] = &[
    caller(0x0011_cc90, 139, 0x8d6f_5a6d, angles::signed_angle2,
        &[0x0011_ccee], angles::signed_angle2_after, &[0x0032_2bd8]),
    caller(0x0011_cd20, 241, 0x3d3f_e6a3, angles::angle2,
        &[0x0011_cde4], angles::angle_after, &[0x0032_2bd8]),
    caller(0x0011_ce20, 292, 0x9fc3_6469, angles::angle3,
        &[0x0011_cf17], angles::angle_after, &[0x0032_2bd8]),
    caller(0x0011_cf50, 161, 0xcaa4_8148, angles::normal_angle,
        &[0x0011_cfc6, 0x0011_cfe7], angles::normal_angle_after, &[0x0032_2bd8]),
    leaf(0x0011_d090, 226, 0xcfef_8812, axes::generate_up),
    caller(0x0011_d180, 545, 0xae25_fc27, axes::build_axes,
        &[0x0011_d1a1, 0x0011_d21f, 0x0011_d340, 0x0011_d39a], axes::build_axes_after,
        &[0x0003_0bf0]),
    caller(0x0011_d790, 130, 0x3197_f3c6, rotation::to_angle_and_axis,
        &[0x0011_d7b6], rotation::to_angle_and_axis_after, &[0x0003_0bf0]),
    caller(0x0011_da10, 406, 0xb9e5_cb39, rotation::slerp,
        &[0x0011_da80], rotation::slerp_after, &[0x0032_2bd8]),
    leaf(0x0011_df30, 45, 0x5769_7f53, scalar::euler_angles),
    caller(0x0011_e130, 1197, 0xc880_2dfa, pills::segment_distance,
        &[0x0011_e341, 0x0011_e3a7], pills::segment_distance_after, &[0x0011_e000]),
    caller(0x0011_ea30, 1181, 0x8193_b70f, pills::pills_intersect,
        &[0x0011_ec75, 0x0011_ec8b], pills::pills_intersect_after, &[0x0011_e5e0]),
    caller(0x0011_f0d0, 913, 0xd184_05f9, steer::turn,
        &[0x0011_f17a, 0x0011_f205, 0x0011_f335, 0x0011_f45b], steer::turn_after,
        &[0x0032_2bd8, 0x0003_0bf0]),
    caller(0x0011_f470, 120, 0xadfc_3d67, scalar::quantize_lower_bound,
        &[0x0011_f4a1], scalar::quantize_lower_bound_after, &[0x0032_2b0c]),
    leaf(0x0011_f4f0, 130, 0x4a81_dfdf, scalar::quantize_point),
    leaf(0x0012_01a0, 125, 0x6c2e_830c, scalar::normalize_or),
    caller(0x0012_0220, 1385, 0x7471_4f31, steer::reach,
        &[0x0012_03e2, 0x0012_056c, 0x0012_05c9, 0x0012_06aa, 0x0012_0705],
        steer::reach_after, &[0x0003_0bf0]),
    leaf(0x0012_0850, 91, 0xb7c3_67d5, scalar::projection_axis),
    caller(0x0014_17b0, 1317, 0x3bd7_faa8, rotation::between_vectors,
        &[0x0014_18d0, 0x0014_1c11, 0x0014_1c20, 0x0014_1c79], rotation::between_vectors_after,
        &[0x0011_d000, 0x0014_3120, 0x0003_0bf0]),
    leaf(0x0014_1ce0, 292, 0xf291_0dbf, rotation::from_angles),
    leaf(0x0014_1f60, 398, 0xc70c_2c97, rotation::to_quaternion),
    leaf(0x0014_2da0, 259, 0xb61e_7bd3, rotation::from_angles3),
    caller(0x0014_3120, 289, 0xdf36_81a3, axes::valid_axes,
        &[0x0014_318e, 0x0014_319d, 0x0014_31d0, 0x0014_31ff, 0x0014_322e],
        axes::valid_axes_after, &[0x000a_0190, 0x000a_0200]),
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The functions the lift must keep for the retained calls.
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
            .ok_or_else(|| format!("unknown x87 math callback at {entry:#x}"))?;
        let claimed = port
            .resume
            .is_some_and(|(at, _)| at.iter().any(|&pc| dispatch.resume_claimed(pc)));
        if dispatch.override_name(entry).is_some() || claimed {
            return Err(format!(
                "duplicate x87 math callback or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected x87 math callback at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            body(&mut Op {
                c: cpu,
                m: &mut ctx.memory(),
                pc: entry,
            })
        });
        if let Some((resumes, after)) = port.resume {
            dispatch.implement_resumes(entry, resumes, move |cpu, ctx, pc| {
                after(&mut Op {
                    c: cpu,
                    m: &mut ctx.memory(),
                    pc,
                })
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
