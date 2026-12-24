//! AI behaviour callbacks that call on: the decide, activate, control and
//! next slots that keep their retail callees. Each runs from its entry, or a
//! return to it, up to the next call, leaving retail's registers, flags and
//! stack. A few integer leaves of the same descriptors sit beside them.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

mod combat;
mod movement;
mod search;
mod vehicle;

pub(crate) const FEATURE: &str = "host:behavior_action";
pub(crate) const NAME: &str = "Behaviour action";

// Globals, each a pointer to a pool whose records are at `+0x44`.
const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const SQUADS: u32 = 0x50_2414;
const REFS: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const CLUMPS: u32 = 0x50_2420;
const JOINTS: u32 = 0x50_2424;
// Other globals.
/// The two answer words of the "next behaviour" slots.
const NEXT_DONE: u32 = 0x46_fbe4;
const NEXT_STAY: u32 = 0x46_fbe8;
/// The behaviour descriptors, a pointer each.
const DESCRIPTORS: u32 = 0x46_eeb8;
/// The word an unused descriptor slot holds.
const UNUSED: u32 = 0x46_f348;

const ACTOR_STRIDE: u32 = 0x888;
const REF_STRIDE: u32 = 0x3c;
const NONE: u32 = u32::MAX;
/// The actor iterator query, on an eight-byte iterator the caller holds.
const ACTOR_QUERY: u32 = 0x26_f0c0;

type Step = Result<TransferAbi, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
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

/// Every callee with the bytes of arguments it pops.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (0x0c_8200, 0), (0x0c_8f60, 4), (0x0e_68c0, 4), (0x0f_5dc0, 0),
    (0x1a_6fe0, 0), (0x1a_71f0, 8), (0x1a_77a0, 8), (0x1a_79e0, 12),
    (0x1a_a6e0, 8), (0x1a_a750, 12), (0x1a_eb60, 4), (0x1a_fde0, 4),
    (0x1b_1080, 0), (0x1b_2ff0, 4), (0x1b_3590, 12), (0x1b_5a20, 4),
    (0x1b_6070, 8), (0x1b_7920, 4), (0x1b_8c80, 0), (0x1b_8cc0, 4),
    (0x1b_8d80, 8), (0x1b_9420, 0), (0x1b_cc90, 4), (0x1b_e040, 4),
    (0x1b_e2b0, 4), (0x1b_f3f0, 4), (0x1e_1f20, 0), (0x1e_2030, 0),
    (0x1e_4650, 0), (0x1e_4f90, 0), (0x1e_5280, 4), (0x1f_4280, 4),
    (0x1f_4810, 16), (0x1f_86a0, 0), (0x1f_b7e0, 8), (0x20_4ec0, 8),
    (0x20_5010, 0), (0x20_ba60, 24), (0x25_8b20, 4), (0x25_ab50, 0),
    (0x25_d700, 0), (0x25_da40, 0), (0x26_2800, 4), (0x26_28f0, 8),
    (0x26_5cb0, 0), (0x26_7770, 4), (0x26_bfa0, 8), (0x26_e940, 0),
    (0x26_ecc0, 4), (0x26_f0c0, 0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x1a_73c0, 101, 0x12cb_c187_1957_9946, &[0x1a_7411], combat::construct_child_list),
    method(0x1a_83b0, 37, 0xb5b8_9d3b_c37c_bebe, &[0x1a_83c4], combat::ambush_decide),
    method(0x1a_9660, 65, 0x57e1_f7b0_d301_76d4, &[0x1a_969c], combat::vehicle_avoid_activate),
    method(0x1a_9cf0, 140, 0x3fb5_a9b3_6802_14f5, &[], combat::charge_children_next),
    method(0x1a_9d80, 126, 0xb91e_e07b_d159_0569, &[0x1a_9dc2, 0x1a_9dd6, 0x1a_9dea], combat::charge_movement_helper),
    method(0x1a_a990, 91, 0x6529_f821_a718_bcc5, &[0x1a_a9c4, 0x1a_a9d1, 0x1a_a9e3], combat::melee_charge_activate),
    method(0x1a_b300, 120, 0x28f4_f013_c205_6d17, &[0x1a_b328], combat::leaping_charge_control),
    method(0x1a_b380, 20, 0x37d8_43ea_a4f6_7aa1, &[0x1a_b391], combat::leaping_charge_activate),
    method(0x1a_bcf0, 128, 0x3ac9_a17f_a860_ba69, &[0x1a_bd18, 0x1a_bd3c], combat::vehicle_charge_activate),
    method(0x1a_bfa0, 103, 0x8b00_7f9b_a4a3_eb5b, &[0x1a_bfdf, 0x1a_bfe9], combat::vehicle_charge_perform),
    method(0x1a_c010, 126, 0x807b_1377_f9d4_eece, &[0x1a_c055, 0x1a_c079], combat::vehicle_charge_engage),
    method(0x1a_c300, 95, 0x9ac4_0609_372f_e516, &[0x1a_c35c], combat::cover_grenade_check),
    method(0x1a_dd50, 117, 0x08de_503c_9f99_5d4d, &[0x1a_dd75, 0x1a_dd8e, 0x1a_dd9b, 0x1a_ddb0], combat::coordinated_ambush_scan),
    method(0x1a_e360, 75, 0x7b58_6a71_9c7d_8387, &[0x1a_e394], combat::berserk_wander_impulse),
    method(0x1a_ebb0, 30, 0x7329_a8f3_f35e_8a63, &[0x1a_ebba], combat::engage_next),
    method(0x1a_ef40, 113, 0x7f3e_4b3f_abce_8f05, &[0x1a_ef66], combat::engage_reference_desire),
    method(0x1a_fde0, 101, 0xafdf_3c0f_7e52_cf3b, &[0x1a_fe21], combat::reference_desire),
    method(0x1b_0cd0, 63, 0x4977_dc21_602b_b834, &[0x1b_0cf5], movement::actor_query::<0x7e, 0x1b_0cf5>),
    method(0x1b_10e0, 24, 0xe10c_6635_831b_7930, &[0x1b_10e9], movement::formation_position_index),
    method(0x1b_21f0, 229, 0x4033_5bbe_39cd_778e, &[], movement::guard_control),
    method(0x1b_2e00, 63, 0xf251_018a_7649_a9ed, &[0x1b_2e3c], movement::obey_deactivate),
    method(0x1b_3820, 89, 0xa10b_fb7f_d86e_b98a, &[0x1b_3837, 0x1b_3870], movement::post_combat_next_notify),
    method(0x1b_3e20, 123, 0x4737_6ecf_bebc_1cc7, &[0x1b_3e4f], movement::postcombat_decide),
    method(0x1b_3f60, 111, 0x880c_3bd1_4600_83c6, &[0x1b_3fc5], movement::postcombat_wait_next),
    method(0x1b_4d10, 118, 0x679c_b026_d844_caf8, &[0x1b_4d57, 0x1b_4d81], movement::presearch_decide),
    method(0x1b_5470, 87, 0x803a_2a71_5a47_e3ca, &[0x1b_5482], search::search_retreat_impulse),
    method(0x1b_5ee0, 78, 0x118c_1c7a_7200_53b5, &[0x1b_5ef2], search::postsearch_next),
    method(0x1b_60d0, 70, 0xf953_0c35_568f_b033, &[0x1b_60e4], search::pursuit_set_area),
    method(0x1b_75b0, 160, 0x5b74_3a6f_1173_0a42, &[], search::self_preservation_next),
    method(0x1b_76d0, 101, 0xb4b5_8896_e724_ba02, &[0x1b_7714], search::self_preservation_decide),
    method(0x1b_7c70, 77, 0x62d2_2040_852c_aa6b, &[0x1b_7cba], search::suppress_update),
    method(0x1b_8d40, 55, 0xe922_372c_4ceb_c9d7, &[0x1b_8d4e, 0x1b_8d5a, 0x1b_8d6f], vehicle::driver),
    method(0x1b_8eb0, 118, 0xdfe4_c037_cfdb_b7b0, &[0x1b_8ec7, 0x1b_8edb, 0x1b_8f08], vehicle::board),
    method(0x1b_94c0, 52, 0x434c_239a_2bc6_9d15, &[0x1b_94d3, 0x1b_94dd], vehicle::patrol_impulse),
    method(0x1b_9500, 52, 0xe3f3_65ab_1545_2561, &[0x1b_9513, 0x1b_951d], vehicle::wander_impulse),
    method(0x1b_ba20, 65, 0x74e1_5044_3eed_c341, &[0x1b_ba60], vehicle::exit_start),
    method(0x1b_cc10, 58, 0x1b86_289a_d52e_68e6, &[0x1b_cc46], vehicle::fight_update),
    method(0x1b_cc90, 101, 0x08a4_4246_f6be_fc6c, &[0x1b_ccd0, 0x1b_ccd7], vehicle::wander_target),
    method(0x1b_cf90, 60, 0x4edd_7648_472d_2bdd, &[0x1b_cfbb], vehicle::flight_wander_next),
    method(0x1b_d350, 91, 0xd302_057c_eaf7_65df, &[0x1b_d37f, 0x1b_d387], vehicle::ready_decide),
    method(0x1b_d850, 63, 0x9494_bf11_92c8_f92a, &[0x1b_d875], movement::actor_query::<0x5d, 0x1b_d875>),
    method(0x1b_da60, 102, 0xf76e_b327_1527_958f, &[0x1b_daa9], vehicle::flip_next),
    method(0x1b_e0b0, 56, 0x33ea_6667_2710_ffb0, &[0x1b_e0e3], vehicle::destroy_obstacle_activate),
    method(0x1b_e0f0, 35, 0x8bce_3c40_82e4_09bb, &[0x1b_e101], vehicle::destroy_obstacle_next),
    method(0x1b_e1e0, 207, 0x0c0d_da0a_4f30_7658, &[], vehicle::destroy_obstacle_control),
    method(0x1b_e340, 35, 0x278b_84da_92ab_e029, &[0x1b_e351], vehicle::destroy_cover_next),
    method(0x1b_e630, 115, 0xab0e_a529_0bb6_043c, &[0x1b_e67b, 0x1b_e691], vehicle::leap_on_cover_activate),
    method(0x1b_f480, 91, 0x9788_3c1f_63c6_6c04, &[0x1b_f4a7, 0x1b_f4c3], search::coverfriend_desire),
    method(0x1b_f590, 47, 0x1e30_c04e_8827_1bbe, &[0x1b_f5ae], search::coverfriend_next),
    method(0x1c_1080, 19, 0x1bda_cafb_26d0_4343, &[0x1c_1087], search::deploy_turret_setup),
    method(0x1c_1540, 70, 0xa08a_2fbd_03d9_a66f, &[0x1c_1564], search::handle_deployed_turret),
    method(0x1c_15c0, 115, 0xd5e3_1aef_984c_699b, &[0x1c_162d], search::stalk_activate),
];

// The stack and operands.

/// The word at `ESP + offset`.
fn local(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(offset))
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

/// The records of the pool `global` points at.
fn records(m: &Guest, global: u32) -> Result<u32, GuestFault> {
    let pool = m.u32(global)?;
    m.u32(pool.wrapping_add(0x44))
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn word(m: &Guest, address: u32) -> Result<u16, GuestFault> {
    m.read(address).map(u16::from_le_bytes)
}

fn set_word(m: &mut Guest, address: u32, value: u16) -> Result<(), GuestFault> {
    m.write(address, value.to_le_bytes())
}

/// Sign-extends a word, as `movsx`.
fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

// Flags.

/// `and`, `or`, `xor` or `test` on 32 bits.
fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn test16(c: &mut CpuAbi, value: u16) {
    logic_flags(c, sx(value));
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

/// `dec`: SUB 1 that keeps CF.
fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    sub_flags(c, value, 1, 32);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `shl value, count` for counts from 2 to 31.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = logic(c, value << count);
    c.eflags |= value >> (32 - count) & 1;
    c.eflags_defined &= !0x800;
    result
}

/// `and reg, 0xffff; imul reg, stride`, which cannot overflow: `imul` leaves
/// CF and OF clear and the other status flags undefined.
fn offset(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    c.eflags &= !0x8d5;
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
    index.wrapping_mul(stride)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown behaviour action at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate behaviour action or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected behaviour action at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                (method.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
