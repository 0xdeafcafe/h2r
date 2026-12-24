//! Player state: membership changes, unit assignment and searches, screen
//! effects and interaction choice. Each routine runs from its
//! entry, or a return to it, up to the next call, leaving retail's registers,
//! flags, stack and memory; every callee stays one guest call.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::fnv64;

mod effects;
mod interaction;
mod membership;
mod ops;
#[cfg(test)]
mod tests;
mod unit;

pub(crate) const FEATURE: &str = "host:player_state";
pub(crate) const NAME: &str = "Player state";

/// The players' data array, its globals and the object headers' array.
const PLAYERS: u32 = 0x4e_8c24;
const PLAYER_GLOBALS: u32 = 0x4e_8c20;
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const GAME: u32 = 0x4e_6948;
const ENGINE: u32 = 0x4e_9ae8;
/// Per-variant engine tables, indexed from the engine globals.
const ENGINE_TABLES: u32 = 0x55_e4d0;
const RECORD: u32 = 0x21c;

/// Every direct callee with the bytes of arguments it pops.
const CALLEES: &[(u32, u32)] = &[
    (0x06_b380, 0),
    (0x0b_58c0, 8),
    (0x0b_9dd0, 0),
    (0x0b_adc0, 4),
    (0x0b_af40, 0),
    (0x0c_92c0, 20),
    (0x0c_bf60, 8),
    (0x0c_c170, 4),
    (0x0e_4050, 0),
    (0x0e_6900, 0),
    (0x13_ac42, 0),
    (0x14_c880, 4),
    (0x14_e970, 4),
    (0x14_f190, 8),
    (0x14_f270, 8),
    (0x14_f2e0, 4),
    (0x15_2340, 0),
    (0x15_2df0, 4),
    (0x15_4d70, 4),
    (0x15_8000, 0),
    (0x15_84c0, 0),
    (0x15_88b0, 4),
    (0x16_82bf, 8),
    (0x16_b990, 0),
    (0x16_ba40, 0),
    (0x16_bc00, 0),
    (0x18_72d0, 0),
    (0x1c_80f0, 0),
    (0x1c_a670, 0),
    (0x1e_9e80, 4),
];

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body, with any jump table behind it.
    hash: u64,
    /// The addresses its calls return to.
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x14_c320, 544, 0xc188_5fcd_a381_153a, &[0x14_c3c7, 0x14_c407, 0x14_c418, 0x14_c453, 0x14_c4a9, 0x14_c4c0, 0x14_c4f2, 0x14_c504, 0x14_c537], membership::swap),
    method(0x14_c630, 591, 0x84ab_61ad_b6e0_d6bb, &[0x14_c7f9, 0x14_c85f], membership::set_machines),
    method(0x14_c880, 587, 0x8d16_78f8_8694_ebe7, &[0x14_c9d5, 0x14_c9e4, 0x14_cabc, 0x14_cac6], membership::set_local_machine),
    method(0x14_cad0, 449, 0xa102_392c_946b_acb2, &[0x14_cb2c, 0x14_cb39, 0x14_cb76, 0x14_cb82, 0x14_cb9a, 0x14_cbfd, 0x14_cc05, 0x14_cc1e, 0x14_cc53, 0x14_cc5c, 0x14_cc7e, 0x14_cc8b], unit::set_unit),
    method(0x14_cdd0, 611, 0xf8d0_1b4e_0be8_bc35, &[0x14_ce6b, 0x14_ce7f, 0x14_ceba, 0x14_cf34, 0x14_cf3f, 0x14_cf48, 0x14_cfc9, 0x14_cff0, 0x14_d002, 0x14_d014], unit::coop_respawn),
    method(0x14_df40, 431, 0x87c3_6184_52a6_f919, &[0x14_e02b, 0x14_e083, 0x14_e088], unit::any_in_air),
    method(0x14_ea20, 239, 0xd601_4a3a_cb61_1b7f, &[0x14_eb0b], effects::over_shield),
    method(0x14_eb10, 239, 0xe075_5085_e513_136e, &[0x14_ebfb], effects::active_camo),
    method(0x14_ec00, 213, 0x8bb3_243f_aa7b_cf44, &[0x14_ecd1], effects::health_pack),
    method(0x15_1320, 259, 0x7260_787e_5aaf_445a, &[0x15_1361, 0x15_136d, 0x15_1379], interaction::evaluate),
    method(0x15_2580, 209, 0x57b5_df1b_1dd4_49d1, &[], effects::store_weapon),
    method(0x18_7a60, 195, 0x318b_f89e_367e_81dc, &[], effects::deleted_object),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The direct callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown player state method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate player state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected player state method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = (method.run)(method.entry, cpu, &mut ctx.memory());
            ops::finish(cpu, ctx, step)
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            let step = (method.run)(pc, cpu, &mut ctx.memory());
            ops::finish(cpu, ctx, step)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
