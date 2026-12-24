//! Havok's rigid motions (`hkRigidMotion` and the sphere, box, stabilised,
//! fixed and keyframed kinds): construction, mass and inertia, impulses and
//! the integration step, run natively in place of their lifted bodies.
//! Registers, flags, SSE, x87 and stack bytes are retail's; each call retail
//! makes stays a guest call, resumed where retail returns. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, GuestFault, TransferAbi};

mod cpu;
mod impulse;
mod setup;
mod step;
#[cfg(test)]
mod tests;

use cpu::{M, Step};

pub const FEATURE: &str = "host:havok_motion";
pub const NAME: &str = "Havok motion method";

/// A body from its entry or one of its resume points, named by `pc`.
type Body = fn(&mut M, u32) -> Step;

struct Port {
    entry: u32,
    /// Retail's extent and the FNV-1a of those bytes.
    len: usize,
    hash: u64,
    body: Body,
    /// The return addresses of its calls, and the functions it calls.
    resumes: &'static [u32],
    calls: &'static [u32],
}

const fn port(
    entry: u32,
    len: usize,
    hash: u64,
    body: Body,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Port {
    Port {
        entry,
        len,
        hash,
        body,
        resumes,
        calls,
    }
}

/// What the plain and keyframed steps call, and what the other steps call.
const STEP_CALLS: &[u32] = &[0x0031_9300, 0x001d_8d60, 0x0037_2500, 0x002d_b7a0];
const INLINE_STEP_CALLS: &[u32] = &[0x0031_9300, 0x001d_8d60, 0x0037_2500];

#[rustfmt::skip]
const PORTS: &[Port] = &[
    port(0x0031_9300, 185, 0x2bae_4282_8ab7_3783, setup::quaternion_product, &[], &[]),
    port(0x0031_93c0, 102, 0x35ef_07ce_bcf5_4d01, setup::construct_rigid, &[0x0031_93ee, 0x0031_940b],
        &[0x0031_14d0, 0x0031_9740]),
    port(0x0031_9430, 84, 0x1bda_bf71_969f_e4f6, setup::solver_data, &[], &[]),
    port(0x0031_9490, 307, 0x3812_88e9_f0ef_f383, step::plain, &[0x0031_9553, 0x0031_957e, 0x0031_958a, 0x0031_9598],
        STEP_CALLS),
    port(0x0031_95d0, 299, 0xfa09_0a6b_d061_363b, step::plain_step, &[0x0031_9693, 0x0031_96be, 0x0031_96ca, 0x0031_96d8],
        STEP_CALLS),
    port(0x0031_9700, 56, 0xb20c_2815_f554_4616, setup::set_mass, &[], &[0x0031_9740]),
    port(0x0031_9740, 10, 0x3a24_55e8_4cfe_57de, setup::set_inverse_mass, &[], &[]),
    port(0x0031_9750, 68, 0xee64_7b7f_9eb2_04d9, setup::set_position, &[0x0031_9789], &[0x002d_a610]),
    port(0x0031_97a0, 70, 0xb46d_cec1_47eb_4bb0, setup::set_rotation, &[0x0031_97c7], &[0x002d_a610]),
    port(0x0031_97f0, 79, 0x7b18_40d1_e1a5_4d8f, setup::set_position_of_origin, &[0x0031_981b, 0x0031_9833],
        &[0x0037_2500, 0x002d_a610]),
    port(0x0031_9840, 79, 0xf392_a0ec_eee5_734a, setup::set_position_and_rotation, &[0x0031_986b, 0x0031_9883],
        &[0x0037_2500, 0x002d_a610]),
    port(0x0031_9890, 14, 0x25ac_ff11_e4c1_1bec, impulse::set_linear_velocity, &[], &[]),
    port(0x0031_98a0, 14, 0x27c9_be85_2567_525c, impulse::set_angular_velocity, &[], &[]),
    port(0x0031_98b0, 82, 0x9d50_d592_679f_5264, impulse::point_velocity, &[], &[]),
    port(0x0031_9910, 55, 0xac77_4b05_2134_6df7, impulse::linear_impulse, &[], &[]),
    port(0x0031_9950, 103, 0x1f89_1c0e_0d36_632a, setup::copy_state, &[], &[]),
    port(0x0031_99c0, 90, 0x7ac8_6db8_cef5_1b99, setup::set_transform, &[0x0031_9a01, 0x0031_9a0e],
        &[0x002d_a2d0, 0x002d_a610]),
    port(0x0031_9a20, 46, 0xa183_3e65_472b_4203, setup::sphere_inertia_inverse, &[], &[]),
    port(0x0031_9a50, 93, 0x8d18_bf4d_3a0a_dcfc, setup::set_sphere_inertia_max, &[], &[]),
    port(0x0031_9ab0, 64, 0x7893_befa_8b2a_a562, setup::set_sphere_inverse_inertia_min, &[], &[]),
    port(0x0031_9af0, 46, 0xdcbe_0b9c_7813_ed52, setup::sphere_inverse_inertia, &[], &[]),
    port(0x0031_9b20, 142, 0x9035_eb07_7a8b_2e34, impulse::sphere_point_impulse, &[], &[]),
    port(0x0031_9bb0, 55, 0x4a9f_d22a_b067_64d3, impulse::sphere_angular_impulse, &[], &[]),
    port(0x0031_9bf0, 35, 0xb663_2f55_58e6_ca2e, impulse::add_force, &[], &[]),
    port(0x0031_9c20, 115, 0x9d2d_bcfd_9fb2_ec1c, impulse::add_force_at, &[], &[]),
    port(0x0031_9ca0, 45, 0x8e4f_ad1d_b717_039b, impulse::add_torque, &[], &[]),
    port(0x0031_9cd0, 282, 0x1e16_9951_fadd_72ad, impulse::forces, &[], &[]),
    port(0x0031_9df0, 374, 0xaf8a_6c2a_452b_856f, impulse::forces_to_solver, &[], &[]),
    port(0x0031_9f70, 351, 0x27ed_c567_5bc6_e4a1, step::sphere, &[0x0031_a045, 0x0031_a070, 0x0031_a07e],
        INLINE_STEP_CALLS),
    port(0x0031_a0d0, 472, 0x7fe1_5e2d_ba80_4a64, step::sphere_solved, &[0x0031_a1d9, 0x0031_a207, 0x0031_a213],
        INLINE_STEP_CALLS),
    port(0x0031_a2b0, 587, 0x259d_ea78_acc8_6bc3, step::sphere_substeps,
        &[0x0031_a38b, 0x0031_a3af, 0x0031_a3bd, 0x0031_a3cb, 0x0031_a49f, 0x0031_a4c3,
          0x0031_a4cb, 0x0031_a4d9],
        STEP_CALLS),
    port(0x0031_a500, 414, 0x10ca_7980_1ce3_47e9, step::plain_solved,
        &[0x0031_a62d, 0x0031_a65b, 0x0031_a667, 0x0031_a675], STEP_CALLS),
    port(0x0031_a6a0, 12, 0xb475_a1c0_6614_e7d1, setup::past_solver_data, &[], &[]),
    port(0x0031_a6b0, 96, 0xc80c_604d_5ce3_e833, setup::construct_sphere, &[0x0031_a6de, 0x0031_a6f5],
        &[0x0031_93c0, 0x0031_9740]),
    port(0x0031_a750, 29, 0x2e03_5b54_fbe3_1817, setup::zero_inertia, &[], &[]),
    port(0x0031_a770, 54, 0x573c_e7da_d195_1434, setup::zero_solver_data, &[], &[]),
    port(0x0031_a7b0, 54, 0x59cb_5672_abd5_e837, setup::follow, &[], &[]),
    port(0x0031_a7f0, 106, 0x34e4_64d5_cd76_7bed, setup::fixed_state, &[], &[]),
    port(0x0031_a870, 32, 0x590d_61fb_f444_6b2c, setup::construct_stabilized, &[0x0031_a884], &[0x0031_ad80]),
    port(0x0031_a8c0, 473, 0x8e96_5dca_5b74_e92f, step::stabilized_solved,
        &[0x0031_aa2a, 0x0031_aa58, 0x0031_aa60, 0x0031_aa6e], STEP_CALLS),
    port(0x0031_aaa0, 22, 0xd3ae_d66e_73d3_f04c, setup::set_mass_by_inverse, &[0x0031_aab3], &[0x0031_ac80]),
    port(0x0031_aad0, 86, 0x0f5d_db05_7b9e_a3fc, setup::box_inertia_inverse, &[], &[]),
    port(0x0031_ab30, 68, 0x8f5f_5e3b_722b_803f, setup::box_inverse_inertia, &[], &[]),
    port(0x0031_ab80, 149, 0x0024_5017_018a_1159, setup::box_inertia_world, &[0x0031_ac0f], &[0x002d_a930]),
    port(0x0031_ac20, 94, 0xb876_4cd8_db7a_24dd, setup::box_inertia_inverse_world, &[0x0031_ac78], &[0x002d_a9a0]),
    port(0x0031_ac80, 18, 0x7f05_14c1_52b4_7787, setup::set_box_inverse_mass, &[], &[]),
    port(0x0031_aca0, 35, 0x0cc2_a43c_f66d_30ce, impulse::box_add_force, &[], &[]),
    port(0x0031_acd0, 115, 0xac8e_9ed2_957d_c57f, impulse::box_add_force_at, &[], &[]),
    port(0x0031_ad50, 45, 0xf519_9060_0d1c_4240, impulse::box_add_torque, &[], &[]),
    port(0x0031_ad80, 109, 0x71e7_9296_f0a1_e703, setup::construct_box, &[0x0031_ad9b], &[0x0031_14d0]),
    port(0x0031_adf0, 71, 0xdacf_f9ee_93a4_fb7a, setup::set_box_inertia, &[], &[]),
    port(0x0031_ae40, 45, 0x2bcf_1f3c_c64f_df61, setup::set_box_inverse_inertia, &[], &[]),
    port(0x0031_ae70, 286, 0xa1f7_c058_ace2_4f25, impulse::box_point_impulse, &[], &[]),
    port(0x0031_af90, 196, 0xf4ed_62d8_de90_8d1e, impulse::box_angular_impulse, &[], &[]),
    port(0x0031_b060, 351, 0x4105_ee2f_3e78_b58b, step::stabilized, &[0x0031_b135, 0x0031_b160, 0x0031_b16e],
        INLINE_STEP_CALLS),
    port(0x0031_b1c0, 314, 0x0863_1e12_87c8_cea4, impulse::box_forces, &[0x0031_b2ac], &[0x0031_af90]),
    port(0x0031_b300, 439, 0x93d4_c1a3_03dd_e79b, impulse::box_forces_to_solver, &[0x0031_b3f3, 0x0031_b44f],
        &[0x0031_af90, 0x002d_a7a0]),
    port(0x0031_b4c0, 568, 0xfa23_53ff_f896_afd8, step::box_solved, &[0x0031_b606, 0x0031_b634, 0x0031_b63c],
        INLINE_STEP_CALLS),
    port(0x0031_b700, 587, 0x0de1_8c0f_07bb_c9ad, step::stabilized_substeps,
        &[0x0031_b7db, 0x0031_b7ff, 0x0031_b80d, 0x0031_b81b, 0x0031_b8ef, 0x0031_b913,
          0x0031_b91b, 0x0031_b929],
        STEP_CALLS),
];

/// The vtables the constructors store, with every slot each holds.
const TABLES: &[(u32, &[u32])] = &[
    (
        0x0041_5130,
        &[
            0x0031_a890,
            0x0031_95d0,
            0x0024_dc50,
            0x0031_9430,
            0x0031_9490,
            0x0031_aac0,
            0x0009_ac70,
            0x0031_9700,
            0x0031_9740,
            0x0031_a750,
            0x0031_a750,
            0x0007_2c70,
            0x0007_2c70,
            0x0031_a750,
            0x0031_a750,
            0x0031_9750,
            0x0031_97a0,
            0x0031_97f0,
            0x0031_9840,
            0x0031_99c0,
            0x0031_9890,
            0x0031_98a0,
            0x0031_98b0,
            0x0007_2c70,
            0x0024_dc50,
            0x0007_2c70,
            0x0024_dc50,
            0x0007_2c70,
            0x0007_2c70,
            0x0024_dc50,
            0x0031_9950,
            0x0031_a7b0,
        ],
    ),
    (
        0x0041_51b0,
        &[
            0x0031_a710,
            0x0007_2c70,
            0x0024_dc50,
            0x0031_a770,
            0x0031_a6a0,
            0x0031_aac0,
            0x0009_b910,
            0x0031_9700,
            0x0031_9740,
            0x0031_a750,
            0x0031_a750,
            0x0007_2c70,
            0x0007_2c70,
            0x0031_a750,
            0x0031_a750,
            0x0031_9750,
            0x0031_97a0,
            0x0031_97f0,
            0x0031_9840,
            0x0031_99c0,
            0x0031_9890,
            0x0031_98a0,
            0x0031_98b0,
            0x0007_2c70,
            0x0024_dc50,
            0x0007_2c70,
            0x0024_dc50,
            0x0007_2c70,
            0x0007_2c70,
            0x0024_dc50,
            0x0031_a7f0,
            0x0031_a7b0,
        ],
    ),
    (
        0x0041_5230,
        &[
            0x0031_a890,
            0x0031_b060,
            0x0031_b1c0,
            0x0031_b300,
            0x0031_a8c0,
            0x0031_aac0,
            0x0031_a860,
            0x0031_aaa0,
            0x0031_ac80,
            0x0031_aad0,
            0x0031_ac20,
            0x0031_adf0,
            0x0031_ae40,
            0x0031_ab30,
            0x0031_ab80,
            0x0031_9750,
            0x0031_97a0,
            0x0031_97f0,
            0x0031_9840,
            0x0031_99c0,
            0x0031_9890,
            0x0031_98a0,
            0x0031_98b0,
            0x0031_9910,
            0x0031_ae70,
            0x0031_af90,
            0x0031_acd0,
            0x0031_aca0,
            0x0031_ad50,
            0x0031_b700,
            0x0031_9950,
        ],
    ),
    (
        0x0041_52b0,
        &[
            0x0031_a890,
            0x0031_b060,
            0x0031_b1c0,
            0x0031_b300,
            0x0031_b4c0,
            0x0031_aac0,
            0x0009_cd90,
            0x0031_aaa0,
            0x0031_ac80,
            0x0031_aad0,
            0x0031_ac20,
            0x0031_adf0,
            0x0031_ae40,
            0x0031_ab30,
            0x0031_ab80,
            0x0031_9750,
            0x0031_97a0,
            0x0031_97f0,
            0x0031_9840,
            0x0031_99c0,
            0x0031_9890,
            0x0031_98a0,
            0x0031_98b0,
            0x0031_9910,
            0x0031_ae70,
            0x0031_af90,
            0x0031_acd0,
            0x0031_aca0,
            0x0031_ad50,
            0x0031_b700,
            0x0031_9950,
        ],
    ),
];

/// The constructors' exception handlers, stored in their frames.
const HANDLERS: &[u32] = &[0x0037_5e28, 0x0037_5e48];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// Code the lift must keep: the retained calls and the addresses the
/// constructors store. The two mass setters dispatch through slot `0x20`
/// (`setMassInverse`); every vtable holding either names one of their listed
/// targets there.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS
        .iter()
        .flat_map(|port| port.calls.iter().copied())
        .chain(TABLES.iter().flat_map(|table| table.1.iter().copied()))
        .chain(HANDLERS.iter().copied())
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Arithmetic traps carry the instruction address until the guest memory
/// guard has been released and the dispatcher can record the event.
#[derive(Debug)]
enum Trap {
    Memory(GuestFault),
    Exception(u32, GuestException),
    Unmodelled(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

fn finish(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    result: Result<TransferAbi, Trap>,
) -> Result<TransferAbi, GuestFault> {
    let event = match result {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Exception(pc, exception)) => {
            cpu.eip = pc;
            Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            }
        }
        Err(Trap::Unmodelled(pc)) => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
    };
    Ok(TransferAbi::fault(ctx.emit(event)))
}

fn run(body: Body, pc: u32, c: &mut CpuAbi, ctx: &mut ExecCtx) -> Result<TransferAbi, GuestFault> {
    let result = body(&mut M::new(c, &mut ctx.memory()), pc);
    finish(c, ctx, result)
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
            .ok_or_else(|| format!("unknown motion method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!("duplicate motion method or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected motion method at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(body, entry, cpu, ctx));
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                run(body, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
