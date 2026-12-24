//! Havok's collision agents for bounding-volume, tree, multi-sphere and
//! shape-collection shapes: construction, destruction, filter updates, the
//! casts, closest points and penetrations, run natively in place of their
//! lifted bodies. Registers, flags, SSE and stack bytes are retail's; each
//! call retail makes stays a guest call, resumed where retail returns. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, GuestFault, TransferAbi};

mod children;
mod cpu;
mod families;
mod queries;
mod singles;
#[cfg(test)]
mod tests;
mod tree;

use cpu::{M, Step};

pub const FEATURE: &str = "host:havok_agent";
pub const NAME: &str = "Havok agent method";

/// A body from its entry or one of its resume points, named by `pc`.
type Body = fn(&mut M, u32) -> Step;

struct Port {
    entry: u32,
    /// Retail's extent and the FNV-1a of those bytes.
    len: usize,
    hash: u64,
    body: Body,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// The functions it calls by address.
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
    port(0x002e_6d40, 40, 0xae6c_04c9_5432_5ec1, singles::destroy_bv::<0x002e_6d40>,
        &[0x002e_6d4b, 0x002e_6d57, 0x002e_6d66], &[]),
    port(0x002e_6d70, 181, 0x6b7a_12f4_4a15_c8c4, singles::construct_bv::<0x002e_6d70>,
        &[0x002e_6dd6, 0x002e_6de3, 0x002e_6e01], &[]),
    port(0x002e_6e90, 406, 0x3028_8f8c_7c8f_5f38, families::bv_query::<0x002e_6e90, 0x1c, 0x10>,
        &[0x002e_6f2f, 0x002e_6f91, 0x002e_6f9a, 0x002e_6fb8, 0x002e_6fd2, 0x002e_6fe0], &[]),
    port(0x002e_7030, 440, 0x1c41_9b0b_1b7f_e65b, queries::bv_cast::<0x002e_7030>,
        &[0x002e_70e5, 0x002e_7146, 0x002e_7152, 0x002e_7173, 0x002e_7195, 0x002e_71a3], &[]),
    port(0x002e_7370, 406, 0xce92_1e10_ddf5_c5a8, families::bv_query::<0x002e_7370, 0x18, 8>,
        &[0x002e_740f, 0x002e_7471, 0x002e_747a, 0x002e_7498, 0x002e_74b2, 0x002e_74c0], &[]),
    port(0x002e_7670, 155, 0x077a_8f42_8baf_495c, singles::hull_penetrations::<0x002e_7670>,
        &[0x002e_76da], &[]),
    port(0x002e_77d0, 113, 0xa10e_2622_45a9_b2f2, singles::update_bv_filter::<0x002e_77d0>,
        &[0x002e_780f, 0x002e_7837], &[]),
    port(0x002e_7910, 90, 0xd0b7_1aa3_0f94_3d23,
        families::penetrations_wrapper::<0x002e_7910, 0x0037_43e8, 0x002e_7670>,
        &[0x002e_7959], &[0x002e_7670]),
    port(0x002e_7970, 96, 0x19b7_8839_e156_a59e,
        families::closest_wrapper::<0x002e_7970, 0x0037_4408, 0x002e_7370>,
        &[0x002e_79bf], &[0x002e_7370]),
    port(0x002e_79d0, 95, 0x7c21_a9c4_e549_da42,
        families::negate_contacts::<0x002e_79d0, 0x002e_6e90>, &[0x002e_79f5], &[0x002e_6e90]),
    port(0x002e_7a30, 23, 0x8632_efc0_0304_5ec3, families::forward::<0x002e_7a30, 0x002e_77d0>,
        &[0x002e_7a44], &[0x002e_77d0]),
    port(0x002e_7bb0, 237, 0x604c_a8cd_d558_1537,
        families::reversed_cast::<0x002e_7bb0, 0x0037_4430, 0x002e_7030>,
        &[0x002e_7c88], &[0x002e_7030]),
    port(0x002e_7d80, 55, 0x07e6_9a78_60bd_a594, singles::copy_input::<0x002e_7d80>, &[], &[]),
    port(0x002e_7dc0, 365, 0x9fb3_d577_cb38_94ea, families::sphere_queries::<0x002e_7dc0, 0x10>,
        &[0x002e_7e35, 0x002e_7ee1, 0x002e_7f16], &[0x002d_ef90, 0x002d_7240]),
    port(0x002e_7f30, 365, 0xfe2a_7048_656e_45ce, families::sphere_queries::<0x002e_7f30, 8>,
        &[0x002e_7fa5, 0x002e_8051, 0x002e_8086], &[0x002d_ef90, 0x002d_7240]),
    port(0x002e_8240, 380, 0x19c8_56a1_621e_985e, queries::sphere_casts::<0x002e_8240>,
        &[0x002e_82b8, 0x002e_836e, 0x002e_83a5], &[0x002d_ef90, 0x002d_7240]),
    port(0x002e_8560, 371, 0x6593_cc26_3266_a67f, queries::sphere_penetrations::<0x002e_8560>,
        &[0x002e_85d5, 0x002e_8680, 0x002e_86bc], &[0x002d_ef90, 0x002d_7240]),
    port(0x002e_8a40, 569, 0x7807_5b00_d155_409b, children::construct_list::<0x002e_8a40>,
        &[
          0x002e_8ac0, 0x002e_8ace, 0x002e_8bb6, 0x002e_8bc2, 0x002e_8be5, 0x002e_8c06,
          0x002e_8c5e,
        ],
        &[0x002d_9160, 0x002d_ef90, 0x002d_91d0, 0x002d_7240]),
    port(0x002e_8ce0, 90, 0x988d_ca46_35de_0fa1,
        families::penetrations_wrapper::<0x002e_8ce0, 0x0037_4488, 0x002e_8560>,
        &[0x002e_8d29], &[0x002e_8560]),
    port(0x002e_8d40, 96, 0x941f_143c_5d53_9446,
        families::closest_wrapper::<0x002e_8d40, 0x0037_44a8, 0x002e_7f30>,
        &[0x002e_8d8f], &[0x002e_7f30]),
    port(0x002e_8da0, 95, 0xd42e_7cec_9c27_bb77,
        families::negate_contacts::<0x002e_8da0, 0x002e_7dc0>, &[0x002e_8dc5], &[0x002e_7dc0]),
    port(0x002e_8e90, 237, 0x3635_9a46_9966_a786,
        families::reversed_cast::<0x002e_8e90, 0x0037_44d0, 0x002e_8240>,
        &[0x002e_8f68], &[0x002e_8240]),
    port(0x002e_90a0, 10, 0x07b9_d971_49a4_1155, singles::set_tree_flag, &[], &[]),
    port(0x002e_90b0, 56, 0xb636_0912_11b5_f567, singles::destroy_tree::<0x002e_90b0>,
        &[0x002e_90d5, 0x002e_90e4], &[]),
    port(0x002e_90f0, 69, 0xcf9b_b83e_080d_c0bd, singles::create_child::<0x002e_90f0>,
        &[0x002e_9106, 0x002e_9113, 0x002e_912d], &[]),
    port(0x002e_9140, 128, 0x7c99_2f4e_54c9_0b08, singles::cast_aabb::<0x002e_9140>,
        &[0x002e_9169, 0x002e_9180, 0x002e_9194], &[0x002d_a4d0, 0x002d_a730]),
    port(0x002e_91c0, 67, 0xadab_993f_76d3_761c, singles::static_aabb::<0x002e_91c0>,
        &[0x002e_91e7, 0x002e_91fe], &[0x002d_a4d0]),
    port(0x002e_9210, 324, 0x1902_d964_b19c_2e46, children::update_tree_filter::<0x002e_9210>,
        &[
          0x002e_9258, 0x002e_9292, 0x002e_92a7, 0x002e_92c6, 0x002e_92d1, 0x002e_92fa,
          0x002e_930e, 0x002e_931c, 0x002e_9327, 0x002e_9331,
        ], &[0x0030_1a40]),
    port(0x002e_9360, 121, 0x49e0_6795_b5c2_7931, singles::sort_keys::<0x002e_9360>,
        &[0x002e_93c4], &[0x002e_9360]),
    port(0x002e_93e0, 146, 0x27ee_4f33_6551_e9a3, singles::construct_pairs::<0x002e_93e0>,
        &[0x002e_9434], &[]),
    port(0x002e_95d0, 70, 0xa2ed_5557_6d98_b3f8, singles::construct_tree::<0x002e_95d0>, &[], &[]),
    port(0x002e_9d90, 1650, 0xcbb4_ceff_7cec_3bec, tree::prepare::<0x002e_9d90>, &[
          0x002e_9dd0, 0x002e_9e24, 0x002e_9e4e, 0x002e_9eeb, 0x002e_9ff1, 0x002e_a075,
          0x002e_a0a2, 0x002e_a0b9, 0x002e_a0c3, 0x002e_a123, 0x002e_a15c, 0x002e_a18f,
          0x002e_a1fa, 0x002e_a22a, 0x002e_a244, 0x002e_a25b, 0x002e_a278, 0x002e_a29e,
          0x002e_a2c4, 0x002e_a2ed, 0x002e_a304, 0x002e_a30e, 0x002e_a355, 0x002e_a36d,
          0x002e_a3b5, 0x002e_a3eb,
        ],
        &[0x002e_9140, 0x002e_9360, 0x002d_9160, 0x0030_1a40, 0x002e_93e0, 0x002e_9480]),
    port(0x002e_a530, 272, 0xc5d8_88da_e7ec_d71b,
        queries::tree_query::<0x002e_a530, 0x002e_9d90, true>,
        &[0x002e_a584, 0x002e_a5df, 0x002e_a606], &[0x002e_9d90]),
    port(0x002e_a830, 268, 0x8610_0414_aefa_46bd,
        queries::tree_query::<0x002e_a830, 0x002e_96a0, false>,
        &[0x002e_a884, 0x002e_a8df, 0x002e_a902], &[0x002e_96a0]),
    port(0x002e_ab70, 542, 0x851b_29cd_1e54_ba72, queries::tree_penetrations::<0x002e_ab70>,
        &[
          0x002e_ab9d, 0x002e_aba5, 0x002e_abf0, 0x002e_ac08, 0x002e_ac10, 0x002e_ac84,
          0x002e_acab, 0x002e_acef, 0x002e_acfe, 0x002e_ad05, 0x002e_ad36, 0x002e_ad41,
        ],
        &[0x0018_3e30, 0x0018_3e20, 0x002e_96a0, 0x0018_3d90, 0x001c_e2e0]),
    port(0x002e_b170, 90, 0x489b_f4a8_99a6_e2ce,
        families::penetrations_wrapper::<0x002e_b170, 0x0037_4628, 0x002e_ab70>,
        &[0x002e_b1b9], &[0x002e_ab70]),
    port(0x002e_b230, 96, 0xa500_6b57_8757_a228,
        families::closest_wrapper::<0x002e_b230, 0x0037_4648, 0x002e_a830>,
        &[0x002e_b27f], &[0x002e_a830]),
    port(0x002e_b3f0, 237, 0x4661_0ec8_458e_fbce,
        families::reversed_cast::<0x002e_b3f0, 0x0037_4670, 0x002e_a530>,
        &[0x002e_b4c8], &[0x002e_a530]),
    port(0x002e_bc50, 47, 0x4f9e_6904_6560_fcac, singles::destroy_children::<0x002e_bc50>,
        &[0x002e_bc6c, 0x002e_bc7c], &[]),
    port(0x002e_bc80, 211, 0xfc22_5ddd_82b0_2798, families::child_queries::<0x002e_bc80, 0x10>,
        &[0x002e_bcef, 0x002e_bd10], &[]),
    port(0x002e_bd60, 211, 0x939b_4917_09a9_9ed0, families::child_queries::<0x002e_bd60, 8>,
        &[0x002e_bdcf, 0x002e_bdf0], &[]),
    port(0x002e_bf50, 197, 0xffb7_810a_8c76_26b5, queries::child_casts::<0x002e_bf50>,
        &[0x002e_bfb7, 0x002e_bfdc], &[]),
    port(0x002e_c130, 207, 0x3401_e44a_d96c_d954, queries::child_penetrations::<0x002e_c130>,
        &[0x002e_c196, 0x002e_c1b7], &[]),
    port(0x002e_c3d0, 425, 0xdf68_d8b4_38c7_eb6d, children::update_filter::<0x002e_c3d0>,
        &[
          0x002e_c3fc, 0x002e_c407, 0x002e_c434, 0x002e_c479, 0x002e_c4a6, 0x002e_c4d0,
          0x002e_c4dc, 0x002e_c509, 0x002e_c527, 0x002e_c53a, 0x002e_c562,
        ],
        &[0x002d_91d0]),
    port(0x002e_c680, 412, 0x16ef_dbde_0da6_1584, children::construct_collection::<0x002e_c680>,
        &[
          0x002e_c6ee, 0x002e_c710, 0x002e_c71a, 0x002e_c743, 0x002e_c768, 0x002e_c77f,
          0x002e_c78b, 0x002e_c7ae, 0x002e_c7cf, 0x002e_c7f3,
        ],
        &[0x002d_9160, 0x002d_91d0]),
    port(0x002e_c880, 90, 0x10ce_9f52_310b_493a,
        families::penetrations_wrapper::<0x002e_c880, 0x0037_4708, 0x002e_c130>,
        &[0x002e_c8c9], &[0x002e_c130]),
    port(0x002e_c8e0, 96, 0x788d_5bec_e11b_67b4,
        families::closest_wrapper::<0x002e_c8e0, 0x0037_4728, 0x002e_bd60>,
        &[0x002e_c92f], &[0x002e_bd60]),
    port(0x002e_c940, 95, 0x0dc2_d0ce_2693_8443,
        families::negate_contacts::<0x002e_c940, 0x002e_bc80>, &[0x002e_c965], &[0x002e_bc80]),
    port(0x002e_c9a0, 23, 0x58a7_9105_650f_c084, families::forward::<0x002e_c9a0, 0x002e_c3d0>,
        &[0x002e_c9b4], &[0x002e_c3d0]),
    port(0x002e_ca50, 237, 0xf811_d0dc_710b_4901,
        families::reversed_cast::<0x002e_ca50, 0x0037_47a0, 0x002e_bf50>,
        &[0x002e_cb28], &[0x002e_bf50]),
];

/// The vtables the bodies store, with every slot each holds.
const TABLES: &[(u32, &[u32])] = &[
    (0x0041_2970, &[0x002e_7a80, 0x0030_18f0]),
    (0x0041_2978, &[0x002e_7a80, 0x0030_1970]),
    (0x0041_2980, &[0x002e_7a50, 0x0030_18d0]),
    (0x0041_29cc, &[0x002e_7a50, 0x0030_19f0]),
    (0x0041_29d4, &[0x002e_7a80, 0x0030_1a00]),
    (
        0x0041_29dc,
        &[
            0x002f_4380,
            0x002e_7670,
            0x002e_7370,
            0x002e_7030,
            0x002e_6e90,
            0x002e_6d40,
            0x002f_e820,
            0x002e_77d0,
        ],
    ),
    (
        0x0041_2a54,
        &[
            0x002e_8e60,
            0x002e_8560,
            0x002e_7f30,
            0x002e_8240,
            0x002e_7dc0,
            0x002e_bc50,
            0x002f_e820,
            0x002d_ae30,
            0x002e_8f80,
            0x002e_8ce0,
            0x002e_8d40,
            0x002e_8e90,
            0x002e_8da0,
            0x002e_bc50,
            0x0031_bc80,
            0x002d_ae30,
        ],
    ),
    (
        0x0041_2a98,
        &[
            0x002e_95a0,
            0x002e_ab70,
            0x002e_a830,
            0x002e_a530,
            0x002e_a410,
            0x002e_90b0,
            0x002f_e820,
            0x002e_9210,
        ],
    ),
    (
        0x0041_2b60,
        &[
            0x002e_ca20,
            0x002e_c130,
            0x002e_bd60,
            0x002e_bf50,
            0x002e_bc80,
            0x002e_bc50,
            0x002f_e820,
            0x002e_c3d0,
            0x002e_cb40,
            0x002e_c880,
            0x002e_c8e0,
            0x002e_ca50,
            0x002e_c940,
            0x002e_bc50,
            0x0031_bc80,
            0x002e_c9a0,
        ],
    ),
    (
        0x0045_2c1c,
        &[
            0x000a_9f20,
            0x002d_7210,
            0x002d_7240,
            0x002d_70e0,
            0x0007_2c70,
            0x000a_9ef0,
        ],
    ),
];

/// The other code addresses the bodies store: the child factory and the
/// exception handlers.
const STORED: &[u32] = &[
    0x002e_90f0,
    0x0037_4368,
    0x0037_43a8,
    0x0037_43c8,
    0x0037_43e8,
    0x0037_4408,
    0x0037_4430,
    0x0037_4456,
    0x0037_4476,
    0x0037_4488,
    0x0037_44a8,
    0x0037_44d0,
    0x0037_450f,
    0x0037_4568,
    0x0037_45d6,
    0x0037_4628,
    0x0037_4648,
    0x0037_4670,
    0x0037_4708,
    0x0037_4728,
    0x0037_4759,
    0x0037_47a0,
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// Code the ports call or leave a pointer to.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS
        .iter()
        .flat_map(|port| port.calls.iter().copied())
        .chain(TABLES.iter().flat_map(|table| table.1.iter().copied()))
        .chain(STORED.iter().copied())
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
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

fn run(body: Body, pc: u32, c: &mut CpuAbi, ctx: &mut ExecCtx) -> Result<TransferAbi, GuestFault> {
    let rt = ctx.runtime().clone();
    let result = body(&mut M::new(c, &mut ctx.memory(), &rt), pc);
    match result {
        Ok(transfer) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
        Err(Trap::Exception(pc, exception)) => {
            c.eip = pc;
            let event = Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            };
            Ok(TransferAbi::fault(ctx.emit(event)))
        }
    }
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
            .ok_or_else(|| format!("unknown agent method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!("duplicate agent method or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected agent method at {entry:#x}"));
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
