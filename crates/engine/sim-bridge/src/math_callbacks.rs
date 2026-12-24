//! The `matrix_math` and `real_math` callbacks, run natively in place of
//! their lifted bodies. Each keeps retail's registers, flags, SSE state and
//! stack bytes, in retail's access order; a call retail makes stays a guest
//! call, resumed where retail returns. See docs/recompiler/emit/lift-pruning.md.

use runtime::{Dispatch, GuestFault, TransferAbi};

mod clip;
mod cpu;
mod matrix;
mod real;
#[cfg(test)]
mod tests;

use cpu::Op;

pub const FEATURE: &str = "host:math_callback";
pub const NAME: &str = "Math callback";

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
    caller(0x0011_d3b0, 458, 0xb411_dc80, real::pin_to_cone,
        &[0x0011_d453, 0x0011_d46a, 0x0011_d46f], real::pin_to_cone_after,
        &[0x0003_0bf0, 0x0011_d000]),
    leaf(0x0011_d580, 135, 0x27a6_3388, real::component_vectors),
    leaf(0x0011_d820, 298, 0x2b65_eae0, real::quaternions_multiply),
    caller(0x0011_dbb0, 452, 0x3f45_f1f6, real::orientations_multiply,
        &[0x0011_dbf2], real::orientations_multiply_after, &[0x0011_d820]),
    caller(0x0011_df60, 69, 0x07b1_0562, real::vectors_from_angles3,
        &[0x0011_df78], real::vectors_from_angles_after, &[0x0014_1ce0]),
    caller(0x0011_dfb0, 67, 0x4844_ad25, real::vectors_from_angles2,
        &[0x0011_dfc6], real::vectors_from_angles_after, &[0x0014_1ce0]),
    leaf(0x0011_e000, 290, 0xd126_55ac, real::point_to_line_distance_squared),
    leaf(0x0011_f580, 104, 0x58b3_fdeb, real::dequantize_point),
    leaf(0x0011_f5f0, 384, 0x1773_a9b3, real::enclose_points2),
    leaf(0x0011_f770, 557, 0xec54_9f6a, real::enclose_points3),
    leaf(0x0011_fc80, 1298, 0x14a7_f680, clip::clip_polygon),
    leaf(0x0014_1590, 299, 0x9686_2cb0, matrix::inverse),
    leaf(0x0014_16c0, 80, 0x2390_2071, matrix::translation),
    leaf(0x0014_1710, 160, 0x2276_a7b3, matrix::rotation_from_vectors),
    leaf(0x0014_1e10, 333, 0x4b91_3a1a, matrix::rotation_from_quaternion),
    leaf(0x0014_20f0, 178, 0x4595_5fa6, matrix::from_point_and_vectors),
    caller(0x0014_21b0, 57, 0x02a8_bfc7, matrix::from_point_and_quaternion,
        &[0x0014_21b8], matrix::from_point_and_quaternion_after, &[0x0014_1e10]),
    caller(0x0014_2360, 40, 0xb737_cac1, matrix::to_orientation,
        &[0x0014_236b], matrix::to_orientation_after, &[0x0014_1f60]),
    caller(0x0014_24f0, 119, 0x6154_bfdd, matrix::vector_between_matrices,
        &[0x0014_2501, 0x0014_2516, 0x0014_2523, 0x0014_252e], matrix::vector_between_matrices_after,
        &[0x0014_1590, 0x0014_2a60, 0x0014_1f60, 0x0011_d790]),
    leaf(0x0014_2570, 203, 0xf6f4_ff73, matrix::transform_point),
    leaf(0x0014_2640, 182, 0xf962_86d0, matrix::transform_vector),
    leaf(0x0014_2700, 240, 0xb1e3_1315, matrix::inverse_transform_point),
    leaf(0x0014_27f0, 188, 0x5840_1f73, matrix::inverse_transform_vector),
    leaf(0x0014_28b0, 277, 0x7450_22c0, matrix::inverse_transform_plane),
    leaf(0x0014_29d0, 139, 0x90c3_5dcf, matrix::transform_points),
    leaf(0x0014_2b80, 106, 0x3acf_d62a, matrix::transpose),
    leaf(0x0014_2d10, 129, 0xb45f_2e8e, matrix::from_forward_and_up),
    leaf(0x0014_2eb0, 437, 0x415a_28d0, matrix::multiply),
    leaf(0x0014_3070, 161, 0x1160_c0db, matrix::transform_vector3),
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
            .ok_or_else(|| format!("unknown math callback at {entry:#x}"))?;
        let claimed = port
            .resume
            .is_some_and(|(at, _)| at.iter().any(|&pc| dispatch.resume_claimed(pc)));
        if dispatch.override_name(entry).is_some() || claimed {
            return Err(format!("duplicate math callback or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected math callback at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            body(&mut Op {
                c: cpu,
                pc: entry,
                m: &mut ctx.memory(),
            })
        });
        if let Some((resumes, after)) = port.resume {
            dispatch.implement_resumes(entry, resumes, move |cpu, ctx, pc| {
                after(&mut Op {
                    c: cpu,
                    pc,
                    m: &mut ctx.memory(),
                })
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
