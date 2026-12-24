//! Havok's box-box contact generator (`hkBoxBoxCollisionDetection`), run
//! natively in place of its lifted bodies: the separating-axis test, the
//! closest feature pair and the manifold upkeep. Registers, flags, SSE, x87
//! and stack bytes are retail's; each call retail makes stays a guest call,
//! resumed where retail returns. See docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, GuestFault, TransferAbi};

mod closest;
mod cpu;
mod features;
mod intersect;
mod leaf;
mod manifold;
#[cfg(test)]
mod tests;

use cpu::{M, Step};

pub const FEATURE: &str = "host:havok_box_contacts";
pub const NAME: &str = "Havok box contacts";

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

#[rustfmt::skip]
const PORTS: &[Port] = &[
    port(0x0030_56a0, 133, 0x2724_3502_8aff_d680, leaf::terminals_from_vertex, &[], &[]),
    port(0x0030_5730, 81, 0xb4d7_00e5_cbd0_afca, leaf::terminals_from_edge, &[], &[]),
    port(0x0030_5790, 280, 0xf21f_f903_c6ee_2297, leaf::check_completeness, leaf::COMPLETE_RESUMES,
        &[0x0030_56a0, 0x0030_5730]),
    port(0x0030_58b0, 69, 0xf0b4_5e4f_5ea6_b035, leaf::find_in_manifold, &[], &[]),
    port(0x0030_5900, 56, 0xbec2_890e_9a9e_321c, leaf::all_above, &[], &[]),
    port(0x0030_5940, 70, 0x9342_82c7_0a42_0eac, leaf::inverse_roots, &[], &[]),
    port(0x0030_5990, 70, 0xca63_90d5_19b0_4254, leaf::select_above, &[], &[]),
    port(0x0030_59e0, 124, 0x0437_3788_1294_7ece, leaf::manifold_normal, &[], &[]),
    port(0x0030_5a60, 208, 0x72b1_5964_2a15_4c9a, leaf::consult_normal, &[0x0030_5a9c], &[0x002d_a730]),
    port(0x0030_5b30, 189, 0x4fd9_1a89_a21a_9a8a, intersect::set_projection, &[], &[]),
    port(0x0030_5bf0, 170, 0xf696_c76d_ae78_8525, features::face_a_from_id, &[], &[]),
    port(0x0030_5ca0, 150, 0x56a6_fd75_3d70_1c61, features::face_a_point, &[], &[]),
    port(0x0030_5d40, 206, 0x5ab1_6221_5fa6_c031, features::face_b_from_id, &[], &[]),
    port(0x0030_5e10, 152, 0xcf42_c224_d134_0b05, features::face_b_point, &[], &[]),
    port(0x0030_5eb0, 161, 0x0d08_9aea_4625_fd5c, features::edge_point, &[], &[]),
    port(0x0030_5f60, 607, 0x7531_0865_304d_5509, manifold::add_point, manifold::ADD_RESUMES,
        &[0x0030_8200, 0x002d_91d0, 0x0030_5ca0, 0x0030_5e10, 0x0030_5eb0, 0x0030_8180]),
    port(0x0030_61c0, 274, 0x8377_24d9_d52f_a4c8, manifold::add_face_a, manifold::FACE_A_RESUMES,
        &[0x0030_5bf0, 0x0030_5f60]),
    port(0x0030_62e0, 283, 0x2ec6_41eb_1e13_ff1e, manifold::add_face_b, manifold::FACE_B_RESUMES,
        &[0x0030_5d40, 0x0030_5f60]),
    port(0x0030_6400, 383, 0x4758_62ee_84b9_f3bb, features::init_work, &[], &[]),
    port(0x0030_6580, 1551, 0x2f9d_0509_3eb1_2746, intersect::check_intersection, intersect::RESUMES,
        &[0x0030_5b30, 0x0030_5940, 0x0030_5990, 0x0030_5900]),
    port(0x0030_6b90, 353, 0x2b69_0e6f_f48b_8f2f, features::face_a_from_index, &[], &[]),
    port(0x0030_6d00, 363, 0xc78d_eae5_0d3a_561d, features::face_b_from_index, &[], &[]),
    port(0x0030_6e70, 268, 0x8d2e_52ad_b284_c420, features::edges_from_index, &[], &[]),
    port(0x0030_6f80, 873, 0x6f52_a7d3_ceef_9c3f, features::is_valid_edge_edge, &[], &[]),
    port(0x0030_72f0, 573, 0xbe43_9bd0_18b5_53b5, manifold::refresh, manifold::REFRESH_RESUMES,
        &[0x0030_5bf0, 0x002d_91d0, 0x0030_5ca0, 0x0030_5d40, 0x0030_5e10, 0x0030_6f80, 0x0030_5eb0,
          0x0030_8180]),
    port(0x0030_7530, 363, 0x690a_29ab_4c4e_0a7b, manifold::check_consistency, manifold::CONSISTENCY_RESUMES,
        &[0x002d_a6e0, 0x0030_8180, 0x002d_a730]),
    port(0x0030_76a0, 120, 0x7e3f_ec38_53b3_5458, manifold::add_edge_helper, manifold::HELPER_RESUMES,
        &[0x0030_58b0, 0x0030_6f80, 0x0030_5f60]),
    port(0x0030_7720, 275, 0x12c6_764e_763d_cb12, manifold::try_points_on_edge, manifold::ON_EDGE_RESUMES,
        &[0x0030_76a0]),
    port(0x0030_7840, 1022, 0xb2ea_a1f9_8212_f376, closest::additional_points, closest::ADDITIONAL_RESUMES,
        &[0x0030_61c0, 0x0030_62e0, 0x0030_7720, 0x0030_5790]),
    port(0x0030_7c40, 847, 0xc424_f235_b0a2_1e65, closest::find_closest, closest::CLOSEST_RESUMES,
        &[0x0030_6b90, 0x0030_6d00, 0x0030_6e70, 0x0030_6f80]),
    port(0x0030_7f90, 259, 0x0e83_b683_4738_8412, closest::closest_point, closest::POINT_RESUMES,
        &[0x0030_81b0, 0x0030_6400, 0x0030_6580, 0x0030_7c40, 0x0030_5ca0, 0x0030_5e10, 0x0030_5eb0]),
    port(0x0030_80a0, 224, 0xb3ff_401f_0b37_23ef, closest::update, closest::UPDATE_RESUMES,
        &[0x0030_6400, 0x0030_72f0, 0x0030_5a60, 0x0030_6580, 0x0030_7c40, 0x0030_59e0, 0x0030_7530,
          0x0030_5f60, 0x0030_7840]),
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The functions the lift must keep for the retained calls. The two contact
/// manager virtuals are indirect.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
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
            .ok_or_else(|| format!("unknown box contact method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate box contact method or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected box contact method at {entry:#x}"));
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
