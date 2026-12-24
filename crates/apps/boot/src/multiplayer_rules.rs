//! The multiplayer engines' rules: CTF and Assault, King, Juggernaut,
//! Oddball and Slayer set-up, events, flags, simulation words and nav
//! points, with the helpers they share. Each leaves the registers, flags and
//! stack bytes retail's body leaves, and calls what retail calls. See
//! docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:multiplayer_rules";
pub(crate) const NAME: &str = "Multiplayer rules";

/// The player data array, `0x21c` bytes a player.
const PLAYERS: u32 = 0x004e_8c24;
/// The local users: the player of each at `+0xc`.
const USERS: u32 = 0x004e_8c20;
/// The object data array.
const OBJECTS: u32 = 0x004e_0300;
/// The global tag index.
const GAME_GLOBALS: u32 = 0x004e_034c;
const SCENARIO: u32 = 0x004e_0350;
const TAGS: u32 = 0x004e_3b44;
const OPTIONS: u32 = 0x004e_6948;
const ENGINE: u32 = 0x004e_9ae8;
const ENGINES: u32 = 0x0055_e4d0;
const CLOCK: u32 = 0x0051_0c54;
const GLOBALS_TAG: u32 = 0x0051_0c94;
const JUGGERNAUTS: u32 = 0x0051_0c9c;
const SLAYER: u32 = 0x0051_ecc0;
const ODDBALL: u32 = 0x0051_ecc4;
const KING: u32 = 0x0051_ecc8;
const CTF: u32 = 0x0051_ec80;
const UNIT_SIZE: u32 = 0x21c;

/// The netgame flag types King's hills use, offset by `0xb`.
const HILL_COUNT: u32 = 0x0050_92e8;
const HILL_TYPES: u32 = 0x0050_92f0;

// Callees the lift keeps.
const WINNING_TEAM: u32 = 0x0016_1eb0;
const TEAM_IN_GAME: u32 = 0x0016_1e10;
const QUEUE_ENTITY: u32 = 0x000b_58c0;
const SEND_EVENT: u32 = 0x000a_7c50;
const SHOW_EVENT: u32 = 0x0019_eb30;
const POST_EVENT: u32 = 0x0019_eb90;
const CARRIED_WEAPON: u32 = 0x0019_f3c0;
const TEAM_PLAYERS: u32 = 0x0019_f300;
const NEXT_DATUM: u32 = 0x0016_bc00;
const UNIT_OF: u32 = 0x000b_af80;
const NETPOINT_OF_TEAM: u32 = 0x0015_8990;
const PLACE_OBJECT: u32 = 0x000b_7930;
const NEW_OBJECT: u32 = 0x000b_7b40;
const REPLICATE_OBJECT: u32 = 0x000a_7870;
const COLOR_OF_TEAM: u32 = 0x0007_f720;
const SET_OBJECT_COLOR: u32 = 0x000b_acc0;
const FIND_NETPOINTS: u32 = 0x0019_ec40;
const OBJECT_POSITION: u32 = 0x0010_da60;
const ADD_FLAG_POINT: u32 = 0x0024_40a0;
const CREATE_FLAG: u32 = 0x0024_22d0;
const QUEUE_CALLBACK: u32 = 0x0004_0f60;
const BUILD_WIDGETS: u32 = 0x000d_4bc0;
const DRAW_GEOMETRY: u32 = 0x0004_1490;
const FORMAT_WIDE: u32 = 0x0032_07ed;
const TAG_STRING: u32 = 0x001a_0180;
const SHOW_MESSAGE: u32 = 0x0024_cbee;
const CLEAN_VARIANT: u32 = 0x0019_d650;
const FILTER_TEXT: u32 = 0x0022_d2ee;
const TEAM_STRING: u32 = 0x0019_fd00;
const REMOVE_OBJECTIVES: u32 = 0x0015_e4d0;
const RESET_FLAGS: u32 = 0x0015_7670;
const MULTIPLAYER_WEAPON: u32 = 0x0015_e410;
const ADD_INFLUENCER: u32 = 0x0023_ba10;
const HILL_SHELL: u32 = 0x002b_e050;
const HILL_COLOR: u32 = 0x002b_e3b0;
const DRAW_RING: u32 = 0x0019_f680;

// Bodies of this group that others in it call.
const SWITCH_SIDES_EVENT: u32 = 0x0024_3250;
const COLOR_FLAG: u32 = 0x0024_3a20;
const FLAG_EXISTS: u32 = 0x0024_3a80;
const PLACE_HILL: u32 = 0x002b_dc70;
const NEW_TELEPORTER: u32 = 0x0019_cb20;
const RENDER_HILL: u32 = 0x002b_e670;
const QUAD_INITIALIZE: u32 = 0x002b_d960;
const ADD_BALL_POINT: u32 = 0x002b_cf10;
const TEAM_ROLES: u32 = 0x0019_2b20;

type Step = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

struct Body {
    entry: u32,
    /// The retail extent.
    len: u32,
    /// FNV-1a of those bytes.
    hash: u64,
    run: Step,
    /// The return sites of the body's calls and what follows them.
    resume: Option<(&'static [u32], Resume)>,
}

const fn leaf(entry: u32, len: u32, hash: u64, run: Step) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resume: None,
    }
}

const fn calling(
    entry: u32,
    len: u32,
    hash: u64,
    run: Step,
    sites: &'static [u32],
    resume: Resume,
) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resume: Some((sites, resume)),
    }
}

#[rustfmt::skip]
const BODIES: &[Body] = &[
    leaf(0x1921d0, 24, 0x0974_ad3e_c9af_2e0a, juggernaut_initialize),
    calling(0x192240, 92, 0xcdec_5c94_aea2_9ae6, juggernaut_activated, &[0x19228c, 0x192295], juggernaut_announced),
    leaf(0x192750, 42, 0xf847_0715_d937_b4d2, juggernaut_state_index),
    calling(0x192870, 52, 0x14e1_3394_0e54_c66f, juggernaut_baseline, &[0x1928a0], baseline_built),
    calling(0x1928b0, 79, 0x28a7_3143_3013_ecdb, juggernaut_update, &[0x1928d8], juggernaut_based),
    calling(0x192900, 69, 0xe4fa_2ea4_22ca_5941, juggernaut_apply, &[0x19291b, 0x19293e], juggernaut_applied),
    leaf(0x192950, 28, 0x16ef_a541_52c7_ced6, is_juggernaut),
    calling(0x19ca10, 184, 0xe540_7366_5167_644d, teleporter_blocked, &[0x19ca4a, 0x19cab1, 0x19cac0], teleporter_blocked_resume),
    calling(0x19cad0, 73, 0x4c8f_550e_07ea_9c83, initialize_teleporters, &[0x19cb05], teleporter_initialized),
    calling(0x19cb20, 106, 0x12f9_9d47_2f5f_6d88, initialize_teleporter, &[0x19cb40, 0x19cb61], teleporter_points),
    calling(0x19d620, 44, 0x8d48_5414_d5a1_8151, variant_is_valid, &[0x19d645], variant_cleaned),
    calling(0x19ea60, 127, 0xb16e_fabe_46b1_c484, player_name, &[0x19ea8a, 0x19eaa3, 0x19eabf, 0x19eacf], player_name_resume),
    calling(0x19eae0, 73, 0xbdf2_a6e5_d0d4_5629, team_name, &[0x19eb1e, 0x19eb27], team_name_resume),
    leaf(0x19ebe0, 35, 0x35e2_8700_d933_6b5e, set_cause),
    leaf(0x19ec10, 35, 0x2bdb_c3dc_ba86_2f1e, set_effect),
    calling(0x19f300, 192, 0x6c27_320c_935b_ddb9, next_teamed, &[0x19f310], next_teamed_found),
    leaf(0x19f3c0, 163, 0xaede_0e98_b80f_3bbf, carried_weapon),
    leaf(0x240140, 28, 0x0784_3fa1_15aa_fcab, ctf_type),
    calling(0x240290, 104, 0x1bc2_ce4e_8950_d490, game_starting, &[0x2402ac, 0x2402de, 0x2402e6, 0x2402f0], game_starting_resume),
    calling(0x240300, 167, 0x7f6e_d6f7_f425_f8fc, ctf_activated, &[0x240381, 0x24038a, 0x2403a0], ctf_activated_resume),
    leaf(0x240e80, 91, 0x2477_6957_7e87_c5b0, emblem_player),
    calling(0x240fe0, 12, 0xc4dc_4d8f_7d42_eb2f, register_flag, &[0x240fe9], flag_registered),
    leaf(0x2413c0, 34, 0x5ddf_8ee0_e37e_a64c, primary_team),
    calling(0x241900, 180, 0x9454_8a5d_14fb_fb2d, helping_carrier, &[0x241934, 0x241954, 0x241983, 0x241993, 0x2419a4], helping_resume),
    leaf(0x242000, 15, 0x1d16_b714_4d0e_d12c, test_flag),
    leaf(0x2420a0, 36, 0xb7f5_abac_cd3f_8066, validate_team),
    calling(0x2420d0, 100, 0x5c61_2aed_cc1d_d262, ctf_state_index, &[0x24210a], ctf_state_carried),
    calling(0x2421d0, 59, 0x9daf_7260_96e4_7672, flag_netpoint, &[0x2421f2], flag_netpoint_found),
    calling(0x242210, 192, 0x45bf_9ff0_e82c_66db, create_flag_at, &[0x24229d, 0x2422b9, 0x2422c6], flag_at_resume),
    calling(0x243250, 135, 0xd666_5335_e542_8e42, side_switch_event, &[0x2432c7, 0x2432d0], side_switch_announced),
    calling(0x2432e0, 151, 0x05d7_a36d_9f95_50d4, switch_sides, &[0x2432f0, 0x243327, 0x243337, 0x24333e, 0x243345, 0x24334f], switch_sides_resume),
    calling(0x243390, 110, 0x28e6_8dc9_6b0d_bd37, ctf_baseline, &[0x2433ae, 0x2433b6], ctf_based),
    calling(0x243a20, 92, 0xb3b5_dcae_3893_02dc, color_flag, &[0x243a56, 0x243a76], flag_colored),
    calling(0x243a80, 136, 0x2160_6866_b026_ca27, flag_exists, &[0x243aa6], flag_team),
    calling(0x243b10, 226, 0x3f9b_ab86_d249_68b0, find_netpoint, &[0x243b5e], netpoints_found),
    calling(0x244240, 179, 0x5bc4_48e4_8b37_8332, flag_nav_point, &[0x24425d, 0x2442ed], flag_nav_resume),
    calling(0x244610, 24, 0x1fe2_3779_7a58_06db, transparent_disc, &[0x244624], callback_queued),
    calling(0x244630, 77, 0x4556_edb8_46aa_6946, draw_disc, &[0x24467c], returned),
    leaf(0x2bbf50, 31, 0xb7bd_e856_b9f4_2a21, slayer_initialize),
    calling(0x2bc2e0, 82, 0x09f7_b7f3_eef3_4f29, oddball_initialize, &[0x2bc32f], answered_true),
    calling(0x2bc370, 92, 0x1e9a_f93a_4076_f71c, oddball_activated, &[0x2bc3bc, 0x2bc3c5], oddball_announced),
    calling(0x2bc420, 205, 0xf77e_0d03_cf4e_73e7, ball_picked_up, &[0x2bc4e7], ball_picked_posted),
    calling(0x2bc4f0, 194, 0x4326_f55d_88b8_b3bd, ball_dropped, &[0x2bc5a0], ball_dropped_posted),
    calling(0x2bcd20, 38, 0xe447_ab63_cc2c_0657, oddball_state_index, &[0x2bcd36], oddball_state_carried),
    calling(0x2bcd50, 114, 0x271e_75e5_5301_b3fd, ball_influencers, &[0x2bcd75, 0x2bcd9e, 0x2bcdaa], ball_influencers_resume),
    leaf(0x2bcf10, 119, 0x725c_4311_0743_954a, add_ball_point),
    calling(0x2bcf90, 140, 0x087a_a77c_9764_bccd, ball_nav_point, &[0x2bcfad, 0x2bd016], ball_nav_resume),
    calling(0x2bd140, 182, 0x447e_2b5a_9005_d928, king_initialize, &[0x2bd1f0], king_initialized),
    calling(0x2bd200, 58, 0x7fbc_0ed9_d299_f4bd, king_new_round, &[0x2bd237], answered_true),
    calling(0x2bd240, 26, 0x115b_abb7_7ba0_92c3, king_render, &[0x2bd257], king_rendered),
    calling(0x2bd260, 90, 0x4e53_ae1a_2a54_ff49, king_activated, &[0x2bd2aa, 0x2bd2b3], king_announced),
    leaf(0x2bd960, 110, 0x5ad0_9fa8_6341_404b, quad_initialize),
    calling(0x2bdb00, 59, 0xea33_cee2_bd59_5588, hill_influencers, &[0x2bdb2a, 0x2bdb36], hill_influencers_resume),
    calling(0x2bdb40, 51, 0xb7cb_4623_f18e_e933, king_baseline, &[0x2bdb6f], baseline_built),
    calling(0x2bdb80, 116, 0xc11b_4ab8_6ca4_84d5, king_update, &[0x2bdba8], king_based),
    calling(0x2bdc00, 106, 0xc8c0_93c6_b9c8_e534, king_apply, &[0x2bdc1c, 0x2bdc47], king_applied),
    calling(0x2bdc70, 164, 0x600c_81d6_f76c_0b84, place_hill, &[0x2bdc9b, 0x2bdcfe], place_hill_resume),
    leaf(0x2bdd20, 69, 0x98bc_2ea1_ec09_c1fc, netpoint_positions),
    calling(0x2be5d0, 126, 0xa007_6eb6_6878_0aea, hill_opaque, &[0x2be607, 0x2be647], hill_opaque_resume),
    calling(0x2be650, 24, 0x66bc_d74a_58f8_6b93, hill_transparent, &[0x2be664], callback_queued),
    calling(0x2be670, 83, 0x1433_7aff_e57d_fdbb, render_hill, &[0x2be6c2], returned),
];

// Registers and flags.

fn sext8(v: u8) -> u32 {
    v as i8 as u32
}

fn sext16(v: u16) -> u32 {
    v as i16 as u32
}

fn set_low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}

fn set_low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

/// The flags of a logical operation's result, and that result.
fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// `test r8, imm` or `test r8, r8`.
fn test8(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, sext8(value));
    value != 0
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

/// `cmp a, b`, answering the signed `a < b`.
fn below(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < b as i32
}

/// `imul`: CF and OF say whether the product was cut.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

/// `shl value, count`, for counts from 2 to 31.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | ((value >> (32 - count)) & 1);
    cpu.eflags_defined &= !0x800;
    result
}

// Memory.

fn read16(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn write16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

/// The dword `n` above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, n: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(n))
}

fn set_stack(cpu: &CpuAbi, mem: &mut Guest, n: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_add(n), value)
}

/// Stores the same word at each offset from `base`.
fn fill(
    mem: &mut Guest,
    base: u32,
    offsets: std::ops::Range<u32>,
    value: u32,
) -> Result<(), GuestFault> {
    for offset in offsets.step_by(4) {
        mem.set_u32(base.wrapping_add(offset), value)?;
    }
    Ok(())
}

/// Copy `[ESI]` to `[EDX]`. The last load replaces the source pointer.
fn copy3(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    for offset in [0, 4] {
        cpu.edi = mem.u32(cpu.esi.wrapping_add(offset))?;
        mem.set_u32(cpu.edx.wrapping_add(offset), cpu.edi)?;
    }
    cpu.esi = mem.u32(cpu.esi.wrapping_add(8))?;
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.esi)
}

/// `rep stosd` of EAX, ECX dwords from EDI.
fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn load_ss(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[0] = u128::from(mem.u32(at)?).to_le_bytes();
    Ok(())
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[0];
    mem.write(at, [a, b, c, d])
}

/// EAX a player: its datum's address in EAX.
fn player_datum(cpu: &mut CpuAbi, data: u32) {
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.eax = add(cpu, cpu.eax, data);
}

/// The object table entry's object.
fn object(mem: &Guest, entries: u32, index: u32) -> Result<u32, GuestFault> {
    mem.u32(entries.wrapping_add((index & 0xffff) * 12).wrapping_add(8))
}

// Shared tails.

fn returned(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    mem.ret(cpu, 0)
}

fn answered_true(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

fn baseline_built(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn callback_queued(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `add esp, 0x24; ret 4`.
fn event_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = add(cpu, cpu.esp, 0x24);
    mem.ret(cpu, 4)
}

/// After the send: shows the event, or restores EDI and leaves.
fn announced(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    sent: bool,
    shown: u32,
) -> Result<TransferAbi, GuestFault> {
    if sent {
        cpu.edi = cpu.esp.wrapping_add(4);
        return mem.call(cpu, SHOW_EVENT, shown);
    }
    cpu.edi = pop(cpu, mem)?;
    event_done(cpu, mem)
}

// Juggernaut.

fn juggernaut_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(ENGINE)?;
    cpu.eax = add(cpu, cpu.eax, 0xfc);
    mem.set_u32(JUGGERNAUTS, cpu.eax)?;
    mem.set_u32(cpu.eax, 0)?;
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

fn juggernaut_activated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xc))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    sub_flags(cpu, kind.into(), 4, 8);
    if kind == 4 {
        return event_done(cpu, mem);
    }
    cpu.ecx = logic(cpu, 0);
    cpu.eax = logic(cpu, u32::MAX);
    set_stack(cpu, mem, 4, cpu.ecx)?;
    set_stack(cpu, mem, 0x1c, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x28)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.esp.wrapping_add(4);
    set_stack(cpu, mem, 4, 8)?;
    fill(mem, cpu.esp, 0x10..0x20, cpu.eax)?;
    write16(mem, cpu.esp.wrapping_add(0x24), cpu.eax as u16)?;
    set_stack(cpu, mem, 0xc, cpu.ecx)?;
    mem.call(cpu, SEND_EVENT, 0x19228c)
}

fn juggernaut_announced(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    announced(cpu, mem, pc == 0x19228c, 0x192295)
}

fn juggernaut_state_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 8)?;
    mem.set_u8(cpu.ecx, 1)?;
    let player = mem.u8(cpu.esp.wrapping_add(4))?;
    cpu.edx = 1 << (player & 31);
    cpu.ecx = mem.u32(JUGGERNAUTS)?;
    cpu.ecx = read16(mem, cpu.ecx)?.into();
    cpu.eax = logic(cpu, u32::MAX);
    if logic(cpu, cpu.ecx & cpu.edx) != 0 {
        cpu.eax = 0xf;
    }
    mem.ret(cpu, 8)
}

fn is_juggernaut(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let player = mem.u8(cpu.esp.wrapping_add(4))?;
    cpu.eax = 1 << (player & 31);
    cpu.ecx = mem.u32(JUGGERNAUTS)?;
    cpu.edx = read16(mem, cpu.ecx)?.into();
    let role = logic(cpu, cpu.edx & cpu.eax) != 0;
    set_low8(&mut cpu.eax, role.into());
    mem.ret(cpu, 4)
}

/// ECX the engine, the second stack argument the baseline: the dwords to
/// clear first.
fn start_baseline(cpu: &mut CpuAbi, mem: &mut Guest, dwords: u32) -> Result<(), GuestFault> {
    cpu.eax = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = logic(cpu, 0);
    cpu.esi = cpu.eax;
    fill(mem, cpu.esi, 0..dwords * 4, 0)
}

/// The engine's slot `+0xa4` on the baseline.
fn call_baseline(cpu: &mut CpuAbi, mem: &mut Guest, site: u32) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    let target = mem.u32(cpu.edx.wrapping_add(0xa4))?;
    mem.call(cpu, target, site)
}

fn juggernaut_baseline(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    start_baseline(cpu, mem, 9)?;
    write16(mem, cpu.esi.wrapping_add(0x24), 0)?;
    call_baseline(cpu, mem, 0x1928a0)
}

fn juggernaut_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.edx = 0;
    cpu.eax = logic(cpu, cpu.eax & 0x1f);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x18)?;
    set_stack(cpu, mem, 8, cpu.edx)?;
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ebx = cpu.esp.wrapping_add(0x10);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xa8))?;
        return mem.call(cpu, target, 0x1928d8);
    }
    juggernaut_words(cpu, mem)
}

fn juggernaut_based(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = stack(cpu, mem, 0xc)?;
    cpu.ebx = pop(cpu, mem)?;
    juggernaut_words(cpu, mem)
}

fn juggernaut_words(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = mem.u8(cpu.esi)? & 0x20;
    if test8(cpu, mask) {
        cpu.eax = mem.u32(JUGGERNAUTS)?;
        let roles = read16(mem, cpu.eax)?;
        set_low16(&mut cpu.eax, roles);
        let sent = read16(mem, cpu.edi.wrapping_add(0x24))?;
        sub_flags(cpu, sent.into(), roles.into(), 16);
        if sent != roles {
            write16(mem, cpu.edi.wrapping_add(0x24), roles)?;
            cpu.edx = logic(cpu, cpu.edx | 0x20);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi, cpu.edx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn juggernaut_apply(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.eax = logic(cpu, cpu.eax & 0x1f);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x14)?;
    set_low8(&mut cpu.ebx, 1);
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xac))?;
        return mem.call(cpu, target, 0x19291b);
    }
    juggernaut_roles(cpu, mem)
}

fn juggernaut_applied(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x19291b {
        let ok = test8(cpu, cpu.eax as u8);
        set_low8(&mut cpu.ebx, ok.into());
        return juggernaut_roles(cpu, mem);
    }
    juggernaut_done(cpu, mem)
}

fn juggernaut_roles(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = mem.u8(cpu.esp.wrapping_add(0xc))? & 0x20;
    if test8(cpu, mask) {
        let roles = read16(mem, cpu.esi.wrapping_add(0x24))?;
        set_low16(&mut cpu.eax, roles);
        cpu.ecx = mem.u32(JUGGERNAUTS)?;
        let held = read16(mem, cpu.ecx)?;
        sub_flags(cpu, held.into(), roles.into(), 16);
        if held != roles {
            write16(mem, cpu.ecx, roles)?;
            return mem.call(cpu, TEAM_ROLES, 0x19293e);
        }
    }
    juggernaut_done(cpu, mem)
}

fn juggernaut_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    let ok = cpu.ebx as u8;
    set_low8(&mut cpu.eax, ok);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

// Teleporters, names and iterators.

/// EAX a player: tells its user the teleporter is blocked.
fn teleporter_blocked(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x200);
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    push(cpu, mem, 0xff)?;
    cpu.edx = cpu.esp.wrapping_add(8);
    cpu.eax = add(cpu, cpu.eax, cpu.ebx);
    push(cpu, mem, 0x45_0aac)?;
    push(cpu, mem, cpu.edx)?;
    write16(mem, cpu.esp.wrapping_add(0x10), 0)?;
    cpu.ebx = cpu.eax;
    mem.call(cpu, FORMAT_WIDE, 0x19ca4a)
}

fn teleporter_blocked_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x19ca4a => {
            cpu.eax = mem.u32(GAME_GLOBALS)?;
            cpu.edx = mem.u32(TAGS)?;
            write16(mem, cpu.esp.wrapping_add(0x20e), 0)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x16c))?;
            cpu.ecx = (cpu.ecx & 0xffff) << 4;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            if logic(cpu, cpu.ecx) != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x534))?;
                cpu.eax = mem.u32(GLOBALS_TAG)?;
                logic_flags(cpu, cpu.eax);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(cpu.ecx.wrapping_add(0xf8))?;
                write16(mem, cpu.esp.wrapping_add(8), 0)?;
                if cpu.eax != 0 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x3fc))?;
                    if !is(cpu, cpu.eax, u32::MAX) {
                        cpu.edx = cpu.esp.wrapping_add(8);
                        push(cpu, mem, cpu.edx)?;
                        return mem.call(cpu, TAG_STRING, 0x19cab1);
                    }
                }
                cpu.edi = pop(cpu, mem)?;
            }
        }
        0x19cab1 => cpu.edi = pop(cpu, mem)?,
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x200);
            return mem.ret(cpu, 0);
        }
    }
    cpu.eax = cpu.esp.wrapping_add(4);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = sext16(read16(mem, cpu.ebx.wrapping_add(0x28))?);
    mem.call(cpu, SHOW_MESSAGE, 0x19cac0)
}

fn initialize_teleporters(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(ENGINE)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, 0);
    mem.set_u32(cpu.ebx.wrapping_add(0xbfc), cpu.edi)?;
    next_teleporter(cpu, mem)
}

fn next_teleporter(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0xbfc))?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.esi = cpu.eax.wrapping_add(cpu.ebx).wrapping_add(0xafc);
    mem.call(cpu, NEW_TELEPORTER, 0x19cb05)
}

fn teleporter_initialized(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if test8(cpu, cpu.eax as u8) {
        let at = cpu.ebx.wrapping_add(0xbfc);
        let count = mem.u32(at)?;
        let count = inc(cpu, count);
        mem.set_u32(at, count)?;
    }
    cpu.edi = inc(cpu, cpu.edi);
    if below(cpu, cpu.edi, 0x10) {
        return next_teleporter(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The netpoint search for one teleporter end, its answer to the word at the
/// bottom of the frame.
fn find_teleporter(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    kind: u32,
    out: u32,
) -> Result<(), GuestFault> {
    push(cpu, mem, out)?;
    push(cpu, mem, 1)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, u32::MAX)?;
    push(cpu, mem, kind)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, 0)
}

/// ESI a teleporter, EDI its channel.
fn initialize_teleporter(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    cpu.xmm[4] = [0; 16];
    cpu.eax = cpu.esp;
    find_teleporter(cpu, mem, 7, cpu.eax)?;
    set_stack(cpu, mem, 0x1c, u32::MAX)?;
    mem.call(cpu, FIND_NETPOINTS, 0x19cb40)
}

fn teleporter_points(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x19cb40 {
        cpu.ecx = stack(cpu, mem, 0)?;
        cpu.edx = cpu.esp;
        find_teleporter(cpu, mem, 8, cpu.edx)?;
        mem.set_u32(cpu.esi, cpu.ecx)?;
        set_stack(cpu, mem, 0x1c, u32::MAX)?;
        return mem.call(cpu, FIND_NETPOINTS, 0x19cb61);
    }
    let from = mem.u32(cpu.esi)?;
    let missing = is(cpu, from, u32::MAX);
    cpu.eax = stack(cpu, mem, 0)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
    fill(mem, cpu.esi, 8..0x10, 0)?;
    if !missing && !is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = 1;
    } else {
        cpu.eax = logic(cpu, 0);
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX a variant record: whether a copy of it survives the clean-up.
fn variant_is_valid(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = logic(cpu, cpu.esp & !7);
    cpu.esp = sub(cpu, cpu.esp, 0x134);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.eax;
    cpu.ecx = 0x4c;
    cpu.edi = cpu.esp.wrapping_add(0x10);
    cpu.ebx = cpu.esp.wrapping_add(0x10);
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    mem.call(cpu, CLEAN_VARIANT, 0x19d645)
}

fn variant_cleaned(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `FORMAT_WIDE(out, from, 0xff)`.
fn copy_name(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    out: u32,
    from: u32,
    site: u32,
) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, from)?;
    push(cpu, mem, out)?;
    mem.call(cpu, FORMAT_WIDE, site)
}

/// EAX a player, ESI the buffer: its name, filtered.
fn player_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x200);
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    push(cpu, mem, 0xff)?;
    cpu.eax = cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x44);
    copy_name(cpu, mem, cpu.esi, cpu.eax, 0x19ea8a)
}

fn player_name_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x19ea8a => {
            push(cpu, mem, 0xff)?;
            cpu.ecx = cpu.esp.wrapping_add(0x10);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.ecx)?;
            write16(mem, cpu.esi.wrapping_add(0x1fe), 0)?;
            mem.call(cpu, FORMAT_WIDE, 0x19eaa3)
        }
        0x19eaa3 => {
            cpu.esp = add(cpu, cpu.esp, 0x18);
            push(cpu, mem, 0x100)?;
            cpu.edx = cpu.esp.wrapping_add(4);
            push(cpu, mem, cpu.edx)?;
            write16(mem, cpu.esp.wrapping_add(0x206), 0)?;
            mem.call(cpu, FILTER_TEXT, 0x19eabf)
        }
        0x19eabf => {
            push(cpu, mem, 0xff)?;
            cpu.eax = cpu.esp.wrapping_add(4);
            copy_name(cpu, mem, cpu.esi, cpu.eax, 0x19eacf)
        }
        _ => {
            write16(mem, cpu.esi.wrapping_add(0x1fe), 0)?;
            cpu.esp = add(cpu, cpu.esp, 0x20c);
            mem.ret(cpu, 0)
        }
    }
}

/// ECX a team or -1, ESI the buffer: its name.
fn team_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(GAME_GLOBALS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x16c))?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.edx = (cpu.edx & 0xffff) << 4;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
    write16(mem, cpu.esi, 0)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc))?;
    if is(cpu, cpu.edx, u32::MAX) {
        return mem.ret(cpu, 0);
    }
    if is(cpu, cpu.ecx, u32::MAX) {
        cpu.ecx = 8;
    }
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, TEAM_STRING, 0x19eb1e)
}

fn team_name_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x19eb1e {
        cpu.edi = cpu.eax;
        cpu.eax = cpu.edx;
        return mem.call(cpu, TAG_STRING, 0x19eb27);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX an event, EAX a player: the player and team at `+offset`.
fn set_subject(cpu: &mut CpuAbi, mem: &mut Guest, offset: u32) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(PLAYERS)?;
    mem.set_u32(cpu.ecx.wrapping_add(offset), cpu.eax)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.eax = sext8(mem.u8(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0xc0))?);
    mem.set_u32(cpu.ecx.wrapping_add(offset + 4), cpu.eax)?;
    mem.ret(cpu, 0)
}

fn set_cause(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_subject(cpu, mem, 0xc)
}

fn set_effect(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_subject(cpu, mem, 0x14)
}

/// ESI a player iterator: the next player on a team.
fn next_teamed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0xc))?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.edx = inc(cpu, cpu.edx);
    cpu.ecx = cpu.edi;
    mem.call(cpu, NEXT_DATUM, 0x19f310)
}

/// EDX the pool: the iterator takes datum EAX of it.
fn take_datum(cpu: &mut CpuAbi, mem: &mut Guest, pool: u32) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(pool.wrapping_add(0x24))?;
    cpu.ebp = mem.u32(pool.wrapping_add(0x44))?;
    cpu.ecx = imul(cpu, cpu.ecx, cpu.eax);
    cpu.ecx = add(cpu, cpu.ecx, cpu.ebp);
    mem.set_u32(cpu.esi.wrapping_add(0xc), cpu.eax)?;
    cpu.edx = sext16(read16(mem, cpu.ecx)?);
    cpu.edx = logic(cpu, cpu.edx << 16 | cpu.eax);
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.edx)
}

/// The iterator is spent.
fn spend(cpu: &mut CpuAbi, mem: &mut Guest, pool: u32) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(pool.wrapping_add(0x20))?;
    mem.set_u32(cpu.esi.wrapping_add(0xc), cpu.eax)?;
    mem.set_u32(cpu.esi.wrapping_add(8), u32::MAX)?;
    cpu.ecx = logic(cpu, 0);
    Ok(())
}

fn next_teamed_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !is(cpu, cpu.eax, u32::MAX) {
        take_datum(cpu, mem, cpu.edi)?;
    } else {
        spend(cpu, mem, cpu.edi)?;
    }
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.esi, cpu.ecx)?;
    if cpu.ecx != 0 {
        push(cpu, mem, cpu.ebx)?;
        skip_teamless(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.eax = logic(cpu, 0);
    logic_flags(cpu, cpu.ecx);
    cpu.edi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, (cpu.ecx != 0).into());
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Steps over used datums whose player has no unit team (`+0x2c` -1).
fn skip_teamless(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    loop {
        cpu.ecx = mem.u32(cpu.esi)?;
        let unit = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
        if !is(cpu, unit, u32::MAX) {
            return Ok(());
        }
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0xc))?;
        cpu.eax = inc(cpu, cpu.eax);
        cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
        let mut found = false;
        if cpu.eax as i32 >= 0 {
            cpu.ebx = mem.u32(cpu.edx.wrapping_add(0x38))?;
            if below(cpu, cpu.eax, cpu.ebx) {
                cpu.edi = mem.u32(cpu.edx.wrapping_add(0x48))?;
                loop {
                    cpu.ebp = 1 << (cpu.eax & 31);
                    cpu.ecx = (cpu.eax as i32 >> 5) as u32;
                    let used = mem.u32(cpu.edi.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
                    if logic(cpu, used & cpu.ebp) != 0 {
                        found = !is(cpu, cpu.eax, u32::MAX);
                        break;
                    }
                    cpu.eax = inc(cpu, cpu.eax);
                    if !below(cpu, cpu.eax, cpu.ebx) {
                        break;
                    }
                }
            }
        }
        if found {
            take_datum(cpu, mem, cpu.edx)?;
        } else {
            spend(cpu, mem, cpu.edx)?;
        }
        cpu.eax = cpu.ecx;
        logic_flags(cpu, cpu.eax);
        mem.set_u32(cpu.esi, cpu.ecx)?;
        if cpu.eax == 0 {
            return Ok(());
        }
    }
}

/// EAX a player, one stack argument a weapon type: EAX the unit's weapon of
/// that type, or -1.
fn carried_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    player_datum(cpu, cpu.edx);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = logic(cpu, u32::MAX);
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.edx = mem.u32(OBJECTS)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ecx &= 0xffff;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.eax = cpu.ecx * 3;
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
        cpu.eax = mem.u32(TAGS)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ebx = logic(cpu, 0);
        cpu.edi = cpu.ecx.wrapping_add(0x218);
        let found = loop {
            cpu.edx = mem.u32(cpu.edi)?;
            if !is(cpu, cpu.edx, u32::MAX) {
                let weapon = object(mem, cpu.esi, cpu.edx)?;
                cpu.ecx = (mem.u32(weapon)? & 0xffff) << 4;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
                cpu.ecx = sext16(read16(mem, cpu.ecx.wrapping_add(0x290))?);
                let wanted = stack(cpu, mem, 0x14)?;
                if is(cpu, cpu.ecx, wanted) {
                    break true;
                }
            }
            cpu.ebx = inc(cpu, cpu.ebx);
            cpu.edi = add(cpu, cpu.edi, 4);
            if !below(cpu, cpu.ebx, 4) {
                break false;
            }
        };
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.eax = if found { cpu.edx } else { cpu.ebp };
    } else {
        cpu.eax = cpu.ebp;
    }
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

// CTF and Assault.

fn ctf_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(OPTIONS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x180))?;
    cpu.eax = logic(cpu, 0);
    let assault = is(cpu, cpu.edx, 9);
    cpu.eax = u32::from(assault) * 8 + 1;
    mem.ret(cpu, 0)
}

/// After `FLAG_EXISTS`: creates the flag, or answers whether teams remain.
fn flag_checked(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    created: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    if test8(cpu, cpu.eax as u8) {
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, CREATE_FLAG, created).map(Some);
    }
    Ok(None)
}

fn next_team(cpu: &mut CpuAbi) -> bool {
    cpu.esi = inc(cpu, cpu.esi);
    below(cpu, cpu.esi, 9)
}

/// Queues the engine's entity update `0x20`, returning to `site`.
fn queue_engine(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entity: u32,
    site: u32,
) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, 0x20)?;
    push(cpu, mem, entity)?;
    mem.call(cpu, QUEUE_ENTITY, site)
}

fn game_starting(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    if kind == 4 {
        return mem.ret(cpu, 0);
    }
    let rounds = mem.u32(cpu.eax.wrapping_add(0x240))?;
    if is(cpu, rounds, 1) {
        cpu.ecx = logic(cpu, u32::MAX);
        return mem.call(cpu, WINNING_TEAM, 0x2402ac);
    }
    start_flags(cpu, mem)
}

fn start_flags(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, 0);
    mem.call(cpu, FLAG_EXISTS, 0x2402e6)
}

fn game_starting_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2402ac => {
            cpu.ecx = mem.u32(CTF)?;
            mem.set_u32(cpu.ecx.wrapping_add(0x1f4), cpu.eax)?;
            cpu.eax = mem.u32(ENGINE)?;
            cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
            cpu.ecx = mem.u32(ENGINES.wrapping_add(cpu.edx.wrapping_mul(4)))?;
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
                if !is(cpu, cpu.eax, u32::MAX) {
                    return queue_engine(cpu, mem, cpu.eax, 0x2402de);
                }
            }
            start_flags(cpu, mem)
        }
        0x2402de => start_flags(cpu, mem),
        _ => {
            if pc == 0x2402e6
                && let Some(call) = flag_checked(cpu, mem, 0x2402f0)?
            {
                return Ok(call);
            }
            if next_team(cpu) {
                return mem.call(cpu, FLAG_EXISTS, 0x2402e6);
            }
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// One stack argument, a player: announces it to its team.
fn ctf_activated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x2c)?;
    cpu.eax = cpu.esi;
    player_datum(cpu, cpu.edx);
    cpu.edx = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.edx.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    if kind == 4 {
        return ctf_announced(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    let team = mem.u8(cpu.eax.wrapping_add(0xc0))?;
    cpu.ecx = u32::MAX;
    sub_flags(cpu, team.into(), 0xff, 8);
    cpu.ebx = pop(cpu, mem)?;
    if team == 0xff {
        return ctf_announced(cpu, mem);
    }
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, cpu.edi)?;
    let kind = mem.u32(cpu.edx.wrapping_add(0x180))?;
    let capture = !is(cpu, kind, 9);
    set_low8(&mut cpu.eax, capture.into());
    cpu.edx = cpu.esp.wrapping_add(8);
    fill(mem, cpu.esp, 0x14..0x24, cpu.ecx)?;
    write16(mem, cpu.esp.wrapping_add(0x28), cpu.ecx as u16)?;
    cpu.eax = cpu.eax.wrapping_sub(1) & 7;
    cpu.eax = add(cpu, cpu.eax, 3);
    set_stack(cpu, mem, 8, cpu.eax)?;
    cpu.eax = logic(cpu, 0);
    set_stack(cpu, mem, 0xc, cpu.eax)?;
    set_stack(cpu, mem, 0x24, cpu.eax)?;
    set_stack(cpu, mem, 0x10, cpu.esi)?;
    mem.call(cpu, SEND_EVENT, 0x240381)
}

fn ctf_announced(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    event_done(cpu, mem)
}

fn ctf_activated_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x240381 => {
            cpu.edi = cpu.esp.wrapping_add(8);
            mem.call(cpu, SHOW_EVENT, 0x24038a)
        }
        0x24038a => {
            cpu.ecx = mem.u32(OPTIONS)?;
            let rounds = mem.u32(cpu.ecx.wrapping_add(0x240))?;
            let single = is(cpu, rounds, 1);
            cpu.edi = pop(cpu, mem)?;
            if single {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, SWITCH_SIDES_EVENT, 0x2403a0);
            }
            ctf_announced(cpu, mem)
        }
        _ => ctf_announced(cpu, mem),
    }
}

/// One stack argument, an object: EAX the player its flag or bomb emblem
/// names, or -1.
fn emblem_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 4)?;
    cpu.ecx &= 0xffff;
    cpu.eax = cpu.ecx * 3;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    let kind = mem.u8(cpu.edx.wrapping_add(0xaa))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.eax = 1 << (kind & 31);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX);
    let bomb = cpu.eax as u8 & 4;
    let mut player = None;
    if test8(cpu, bomb) {
        let team = read16(mem, cpu.edx.wrapping_add(0x17e))?;
        set_low16(&mut cpu.edx, team);
        logic_flags(cpu, sext16(team));
        if team as i16 >= 0 {
            sub_flags(cpu, team.into(), 9, 16);
            if (team as i16) < 9 {
                cpu.ecx = sext16(team);
                cpu.edx = mem.u32(CTF)?;
                player = Some(
                    mem.u32(
                        cpu.edx
                            .wrapping_add(cpu.ecx.wrapping_mul(4))
                            .wrapping_add(0x14c),
                    )?,
                );
            }
        }
    }
    cpu.eax = player.unwrap_or(cpu.esi);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn register_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 4)?;
    mem.call(cpu, COLOR_FLAG, 0x240fe9)
}

fn flag_registered(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    mem.ret(cpu, 4)
}

fn primary_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(SCENARIO)?;
    let flags = mem.u8(cpu.eax.wrapping_add(0x12))? & 8;
    if test8(cpu, flags) {
        cpu.ecx = u32::MAX;
        return Ok(TransferAbi::jump(WINNING_TEAM));
    }
    cpu.ecx = mem.u32(CTF)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x1f4))?;
    mem.ret(cpu, 0)
}

/// One stack argument, a player: AL whether a team-mate carries a flag in
/// the same vehicle.
fn helping_carrier(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x14);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(PLAYERS)?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x28)?;
    cpu.edi &= 0xffff;
    cpu.edi = imul(cpu, cpu.edi, UNIT_SIZE);
    cpu.esi = mem.u32(cpu.edi.wrapping_add(cpu.ecx).wrapping_add(0x2c))?;
    cpu.edi = add(cpu, cpu.edi, cpu.ecx);
    set_low8(&mut cpu.ebx, 0);
    logic_flags(cpu, 0);
    if is(cpu, cpu.esi, u32::MAX) {
        return helped(cpu, mem);
    }
    cpu.ecx = cpu.esi;
    mem.call(cpu, UNIT_OF, 0x241934)
}

fn helped(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    let helping = cpu.ebx as u8;
    set_low8(&mut cpu.eax, helping);
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x14);
    mem.ret(cpu, 4)
}

fn next_mate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = cpu.esp.wrapping_add(0x14);
    mem.call(cpu, TEAM_PLAYERS, 0x2419a4)
}

/// The team-mate the iterator is on.
fn check_mate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x1c)?;
    let me = stack(cpu, mem, 0x28)?;
    if !is(cpu, cpu.eax, me) {
        cpu.esi = stack(cpu, mem, 0x14)?;
        let team = mem.u8(cpu.esi.wrapping_add(0xc0))?;
        set_low8(&mut cpu.ecx, team);
        let mine = mem.u8(cpu.edi.wrapping_add(0xc0))?;
        sub_flags(cpu, team.into(), mine.into(), 8);
        if team == mine {
            push(cpu, mem, 1)?;
            return mem.call(cpu, CARRIED_WEAPON, 0x241983);
        }
    }
    next_mate(cpu, mem)
}

fn helping_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x241934 => {
            let alone = is(cpu, cpu.eax, cpu.esi);
            set_stack(cpu, mem, 0x10, cpu.eax)?;
            if alone {
                return helped(cpu, mem);
            }
            set_stack(cpu, mem, 0x18, cpu.ebp)?;
            cpu.ebp = logic(cpu, u32::MAX);
            cpu.esi = cpu.esp.wrapping_add(0x14);
            set_stack(cpu, mem, 0x20, cpu.ebp)?;
            set_stack(cpu, mem, 0x1c, cpu.ebp)?;
            mem.call(cpu, TEAM_PLAYERS, 0x241954)
        }
        0x241983 => {
            if !is(cpu, cpu.eax, cpu.ebp) {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x2c))?;
                if !is(cpu, cpu.ecx, cpu.ebp) {
                    return mem.call(cpu, UNIT_OF, 0x241993);
                }
            }
            next_mate(cpu, mem)
        }
        0x241993 => {
            let vehicle = stack(cpu, mem, 0x10)?;
            if is(cpu, cpu.eax, vehicle) {
                set_low8(&mut cpu.ebx, 1);
            }
            next_mate(cpu, mem)
        }
        _ => {
            if test8(cpu, cpu.eax as u8) {
                check_mate(cpu, mem)
            } else {
                helped(cpu, mem)
            }
        }
    }
}

fn test_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 4)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        set_low8(&mut cpu.eax, 1);
    }
    mem.ret(cpu, 4)
}

fn validate_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(CTF)?;
    cpu.ecx = stack(cpu, mem, 4)?;
    cpu.edx = logic(cpu, u32::MAX);
    let at = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(2));
    let mut valid = false;
    for offset in [2, 0x14] {
        let flag = read16(mem, at.wrapping_add(offset))?;
        sub_flags(cpu, flag.into(), 0xffff, 16);
        if flag != 0xffff {
            valid = true;
            break;
        }
    }
    if !valid {
        logic_flags(cpu, 0);
    }
    set_low8(&mut cpu.eax, valid.into());
    mem.ret(cpu, 4)
}

/// Stack: a player and a flag out: EAX the player's state.
fn ctf_state_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.edx = mem.u32(PLAYERS)?;
    cpu.ecx = cpu.eax & 0xffff;
    cpu.ecx = imul(cpu, cpu.ecx, UNIT_SIZE);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edx = stack(cpu, mem, 0xc)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    mem.set_u8(cpu.edx, 1)?;
    let team = mem.u8(cpu.ecx.wrapping_add(0xc0))?;
    set_low8(&mut cpu.edx, team);
    cpu.esi = logic(cpu, u32::MAX);
    sub_flags(cpu, team.into(), 0xff, 8);
    if team == 0xff {
        return state_none(cpu, mem);
    }
    push(cpu, mem, 1)?;
    mem.call(cpu, CARRIED_WEAPON, 0x24210a)
}

fn state_none(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn ctf_state_carried(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if is(cpu, cpu.eax, u32::MAX) {
        return state_none(cpu, mem);
    }
    cpu.ecx = mem.u32(OPTIONS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x180))?;
    cpu.eax = logic(cpu, 0);
    let assault = is(cpu, cpu.edx, 9);
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = u32::from(assault) * 8 + 0xb;
    mem.ret(cpu, 8)
}

/// EAX a team: EAX its flag's spawn netpoint.
fn flag_netpoint(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX);
    if is(cpu, cpu.eax, 8) {
        cpu.eax = mem.u32(CTF)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x38))?;
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 && below(cpu, cpu.eax, 8) {
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, NETPOINT_OF_TEAM, 0x2421f2);
    }
    state_netpoint_none(cpu, mem)
}

fn state_netpoint_none(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn flag_netpoint_found(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.eax = sext16(cpu.eax as u16);
    if is(cpu, cpu.eax, u32::MAX) {
        return state_netpoint_none(cpu, mem);
    }
    cpu.ecx = mem.u32(CTF)?;
    cpu.eax = sext16(read16(
        mem,
        cpu.ecx
            .wrapping_add(cpu.eax.wrapping_mul(2))
            .wrapping_add(2),
    )?);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EDI a position: places the flag or bomb object there.
fn create_flag_at(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x180))?;
    cpu.esp = sub(cpu, cpu.esp, 0xc4);
    cpu.eax = logic(cpu, u32::MAX);
    let assault = is(cpu, cpu.ecx, 9);
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
    cpu.ecx = mem.u32(ENGINES.wrapping_add(cpu.edx.wrapping_mul(4)))?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(GAME_GLOBALS)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x16c))?;
        cpu.edx = mem.u32(TAGS)?;
        cpu.ecx &= 0xffff;
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(if assault { 0x3c } else { 4 }))?;
    }
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, u32::MAX)?;
    push(cpu, mem, cpu.eax)?;
    cpu.esi = cpu.esp.wrapping_add(0x10);
    mem.call(cpu, PLACE_OBJECT, 0x24229d)
}

fn flag_at_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x24229d => {
            cpu.ecx = mem.u32(cpu.edi)?;
            cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
            set_stack(cpu, mem, 0x20, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.ecx)?;
            set_stack(cpu, mem, 0x28, cpu.edx)?;
            set_stack(cpu, mem, 0x2c, cpu.eax)?;
            return mem.call(cpu, NEW_OBJECT, 0x2422b9);
        }
        0x2422b9 => {
            cpu.esi = cpu.eax;
            if !is(cpu, cpu.esi, u32::MAX) {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, REPLICATE_OBJECT, 0x2422c6);
            }
        }
        _ => {}
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc4);
    mem.ret(cpu, 0)
}

/// One stack argument, the new attacking team.
fn side_switch_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xc))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    sub_flags(cpu, kind.into(), 4, 8);
    if kind == 4 {
        return event_done(cpu, mem);
    }
    let rounds = mem.u32(cpu.eax.wrapping_add(0x240))?;
    if !is(cpu, rounds, 1) {
        return event_done(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x180))?;
    cpu.ecx = logic(cpu, 0);
    let assault = is(cpu, cpu.edx, 9);
    cpu.edx = mem.u32(CTF)?;
    set_low8(&mut cpu.ecx, (!assault).into());
    cpu.eax = logic(cpu, u32::MAX);
    set_stack(cpu, mem, 0xc, cpu.eax)?;
    set_stack(cpu, mem, 0x14, cpu.eax)?;
    set_stack(cpu, mem, 0x18, cpu.eax)?;
    write16(mem, cpu.esp.wrapping_add(0x20), cpu.eax as u16)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x1f4))?;
    cpu.ecx = cpu.ecx.wrapping_sub(1) & 7;
    cpu.ecx = add(cpu, cpu.ecx, 3);
    set_stack(cpu, mem, 0, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x28)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.esp.wrapping_add(4);
    set_stack(cpu, mem, 8, 6)?;
    set_stack(cpu, mem, 0x20, 0)?;
    set_stack(cpu, mem, 0x14, cpu.eax)?;
    set_stack(cpu, mem, 0xc, cpu.ecx)?;
    mem.call(cpu, SEND_EVENT, 0x2432c7)
}

fn side_switch_announced(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    announced(cpu, mem, pc == 0x2432c7, 0x2432d0)
}

/// One stack argument, the new attacking team: hands the flags over.
fn switch_sides(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    if kind != 4 {
        return mem.call(cpu, REMOVE_OBJECTIVES, 0x2432f0);
    }
    switch_team(cpu, mem)
}

fn switch_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 4)?;
    cpu.eax = mem.u32(ENGINE)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(CTF)?;
    mem.set_u32(cpu.esi.wrapping_add(0x1f4), cpu.ecx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
    cpu.ecx = mem.u32(ENGINES.wrapping_add(cpu.edx.wrapping_mul(4)))?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
        if !is(cpu, cpu.eax, u32::MAX) {
            return queue_engine(cpu, mem, cpu.eax, 0x243327);
        }
    }
    reset_sides(cpu, mem)
}

fn reset_sides(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    if kind != 4 {
        return mem.call(cpu, RESET_FLAGS, 0x243337);
    }
    mem.set_u32(cpu.esi.wrapping_add(0x200), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn switch_sides_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2432f0 => switch_team(cpu, mem),
        0x243327 => reset_sides(cpu, mem),
        0x243337 => {
            push(cpu, mem, u32::MAX)?;
            mem.call(cpu, SWITCH_SIDES_EVENT, 0x24333e)
        }
        0x24333e => {
            cpu.esi = logic(cpu, 0);
            mem.call(cpu, FLAG_EXISTS, 0x243345)
        }
        _ => {
            if pc == 0x243345
                && let Some(call) = flag_checked(cpu, mem, 0x24334f)?
            {
                return Ok(call);
            }
            if next_team(cpu) {
                return mem.call(cpu, FLAG_EXISTS, 0x243345);
            }
            cpu.ecx = mem.u32(CTF)?;
            mem.set_u32(cpu.ecx.wrapping_add(0x200), 0)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// ECX the engine; two stack arguments, the second the baseline.
fn ctf_baseline(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    cpu.edx = cpu.ecx;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = 0x21;
    cpu.edi = cpu.esi;
    stosd(cpu, mem)?;
    cpu.eax = mem.u32(cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edx;
    let target = mem.u32(cpu.eax.wrapping_add(0xa4))?;
    mem.call(cpu, target, 0x2433ae)
}

fn ctf_based(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2433ae {
        cpu.ecx = logic(cpu, u32::MAX);
        return mem.call(cpu, WINNING_TEAM, 0x2433b6);
    }
    mem.set_u32(cpu.esi.wrapping_add(0x24), cpu.eax)?;
    cpu.ecx = logic(cpu, u32::MAX);
    cpu.eax = logic(cpu, 0);
    mem.set_u32(cpu.esi.wrapping_add(0x28), cpu.eax)?;
    cpu.edx = cpu.esi.wrapping_add(0x2c);
    fill(mem, cpu.edx, 0..0x10, cpu.ecx)?;
    write16(mem, cpu.edx.wrapping_add(0x10), cpu.ecx as u16)?;
    cpu.ecx = logic(cpu, u32::MAX);
    cpu.edx = cpu.esi.wrapping_add(0x5c);
    fill(mem, cpu.edx, 0..0x24, cpu.ecx)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u8(cpu.esi.wrapping_add(0x80), cpu.eax as u8)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX a flag object: colours it for its team.
fn color_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.esp = sub(cpu, cpu.esp, 0x18);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.eax &= 0xffff;
    cpu.eax *= 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    let team = read16(mem, cpu.eax.wrapping_add(0x17e))?;
    set_low16(&mut cpu.eax, team);
    sub_flags(cpu, team.into(), 0xffff, 16);
    if team == 0xffff {
        return flag_color_done(cpu, mem);
    }
    cpu.eax = sext16(team);
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.esp.wrapping_add(0x18);
    mem.call(cpu, COLOR_OF_TEAM, 0x243a56)
}

fn flag_color_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x18);
    mem.ret(cpu, 0)
}

fn flag_colored(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x243a56 {
        cpu.ecx = mem.u32(cpu.eax)?;
        cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        cpu.edi = cpu.esp.wrapping_add(0xc);
        cpu.esi = logic(cpu, 0);
        set_stack(cpu, mem, 0xc, cpu.ecx)?;
        set_stack(cpu, mem, 0x10, cpu.edx)?;
        set_stack(cpu, mem, 0x14, cpu.eax)?;
        return mem.call(cpu, SET_OBJECT_COLOR, 0x243a76);
    }
    cpu.edi = pop(cpu, mem)?;
    flag_color_done(cpu, mem)
}

/// ESI a team, or 8 for the neutral flag: AL whether its flag should exist.
fn flag_exists(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    set_low8(&mut cpu.ebx, 0);
    logic_flags(cpu, cpu.esi);
    let team = cpu.esi as i32 >= 0 && below(cpu, cpu.esi, 8);
    if !team {
        // Both ways here (JL, and JGE onto the second compare's JNE) leave
        // `cmp esi, 8`.
        sub_flags(cpu, cpu.esi, 8, 32);
        if cpu.esi == 8 {
            cpu.edx = mem.u32(OPTIONS)?;
            let rounds = mem.u32(cpu.edx.wrapping_add(0x240))?;
            let neutral = is(cpu, rounds, 2);
            set_low8(&mut cpu.eax, neutral.into());
        } else {
            let exists = cpu.ebx as u8;
            set_low8(&mut cpu.eax, exists);
        }
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OPTIONS)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x240))?;
    if is(cpu, cpu.edi, 2) {
        return flag_missing(cpu, mem);
    }
    cpu.ecx = cpu.esi;
    mem.call(cpu, TEAM_IN_GAME, 0x243aa6)
}

fn flag_missing(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    let exists = cpu.ebx as u8;
    set_low8(&mut cpu.eax, exists);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn flag_team(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !test8(cpu, cpu.eax as u8) {
        return flag_missing(cpu, mem);
    }
    let exists = if is(cpu, cpu.edi, 1) {
        let kind = mem.u32(cpu.ebp.wrapping_add(0x180))?;
        let exists = if is(cpu, kind, 9) {
            cpu.eax = mem.u32(CTF)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x1f4))?;
            cpu.edi = pop(cpu, mem)?;
            !is(cpu, cpu.esi, cpu.ecx)
        } else {
            cpu.ecx = mem.u32(CTF)?;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x1f4))?;
            cpu.edi = pop(cpu, mem)?;
            is(cpu, cpu.esi, cpu.eax)
        };
        cpu.ebp = pop(cpu, mem)?;
        exists
    } else {
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        true
    };
    set_low8(&mut cpu.eax, exists.into());
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// AL the returning side, EDX a team, one stack argument an out netpoint.
fn find_netpoint(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    let returning = test8(cpu, cpu.eax as u8);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OPTIONS)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    if returning {
        cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x180))?;
        cpu.eax = logic(cpu, 0);
        let assault = is(cpu, cpu.esi, 9);
        set_low8(&mut cpu.eax, (!assault).into());
        cpu.eax = cpu.eax.wrapping_sub(1);
        cpu.eax = logic(cpu, cpu.eax & 2);
    } else {
        cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x180))?;
        cpu.eax = logic(cpu, 0);
        let assault = is(cpu, cpu.ecx, 9);
        cpu.eax = u32::from(assault) * 2 + 1;
    }
    cpu.xmm[4] = [0; 16];
    cpu.ecx = cpu.esp.wrapping_add(0x14);
    for word in [cpu.ecx, 8, 0, cpu.edx, cpu.eax, 0, 0] {
        push(cpu, mem, word)?;
    }
    mem.call(cpu, FIND_NETPOINTS, 0x243b5e)
}

fn netpoints_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebx = cpu.eax;
    cpu.eax = logic(cpu, u32::MAX);
    cpu.edi = logic(cpu, 0);
    logic_flags(cpu, cpu.ebx);
    if cpu.ebx as i32 > 0 {
        cpu.ecx = mem.u32(SCENARIO)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x11c))?;
        set_stack(cpu, mem, 0x10, cpu.edx)?;
        loop {
            cpu.esi = mem.u32(
                cpu.esp
                    .wrapping_add(0x14)
                    .wrapping_add(cpu.edi.wrapping_mul(4)),
            )?;
            cpu.edx = stack(cpu, mem, 0x10)?;
            cpu.ecx = cpu.esi;
            cpu.ecx = shl(cpu, cpu.ecx, 5);
            cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
            let flags = read16(mem, cpu.ecx.wrapping_add(0x16))?;
            set_low16(&mut cpu.ecx, flags);
            if allowed(cpu, mem)? {
                if !is(cpu, cpu.eax, u32::MAX) {
                    // A second one: answers it too.
                    cpu.ecx = stack(cpu, mem, 0x38)?;
                    logic_flags(cpu, cpu.ecx);
                    if cpu.ecx != 0 {
                        cpu.edx = mem.u32(
                            cpu.esp
                                .wrapping_add(0x14)
                                .wrapping_add(cpu.edi.wrapping_mul(4)),
                        )?;
                        mem.set_u32(cpu.ecx, cpu.edx)?;
                    }
                    break;
                }
                cpu.eax = cpu.esi;
            }
            cpu.edi = inc(cpu, cpu.edi);
            if !below(cpu, cpu.edi, cpu.ebx) {
                break;
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x24);
    mem.ret(cpu, 4)
}

/// CL a netpoint's flags, EBP the options: whether this round's rules take it.
fn allowed(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let flags = cpu.ecx as u8;
    let rounds = cpu.ebp.wrapping_add(0x240);
    if test8(cpu, flags & 1) {
        cpu.edx = mem.u32(rounds)?;
        if !is(cpu, cpu.edx, 1) && !is(cpu, cpu.edx, 2) {
            return Ok(true);
        }
    }
    if test8(cpu, flags & 2) {
        let value = mem.u32(rounds)?;
        if is(cpu, value, 1) {
            return Ok(true);
        }
    }
    if test8(cpu, flags & 4) {
        let value = mem.u32(rounds)?;
        return Ok(is(cpu, value, 2));
    }
    Ok(false)
}

/// The shared head of a nav point at ESI for the object on the stack.
fn nav_point_head(cpu: &mut CpuAbi, mem: &mut Guest, site: u32) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 8)?;
    cpu.ecx = cpu.esi.wrapping_add(8);
    cpu.eax = cpu.ebp;
    mem.set_u8(cpu.esi, 1)?;
    mem.set_u8(cpu.esi.wrapping_add(1), 0)?;
    mem.set_u32(cpu.esi.wrapping_add(4), 1)?;
    mem.call(cpu, OBJECT_POSITION, site)
}

/// `+0x18` to `+0x20`, leaving `[0x45dbc0]` in XMM0.
fn nav_point_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    store_ss(cpu, mem, cpu.esi.wrapping_add(0x18))?;
    cpu.xmm[0] = [0; 16];
    store_ss(cpu, mem, cpu.esi.wrapping_add(0x1c))?;
    load_ss(cpu, mem, 0x45_dbc0)?;
    mem.set_u32(cpu.esi.wrapping_add(0x20), cpu.ebp)
}

fn nav_point_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    store_ss(cpu, mem, cpu.esi.wrapping_add(0x3c))?;
    store_ss(cpu, mem, cpu.esi.wrapping_add(0x40))?;
    mem.set_u32(cpu.esi.wrapping_add(0x44), 0)
}

/// ESI the nav point, EDI a position, one stack argument the object.
fn flag_nav_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    nav_point_head(cpu, mem, 0x24425d)
}

fn flag_nav_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2442ed {
        return nav_point_done(cpu, mem);
    }
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u32(cpu.eax.wrapping_add(0x180))?;
    if is(cpu, kind, 9) {
        load_ss(cpu, mem, 0x45_dc68)?;
        store_ss(cpu, mem, cpu.esi.wrapping_add(0x14))?;
    } else {
        load_ss(cpu, mem, 0x44_ae88)?;
        store_ss(cpu, mem, cpu.esi.wrapping_add(0x14))?;
        load_ss(cpu, mem, 0x45_dc68)?;
    }
    nav_point_object(cpu, mem)?;
    cpu.edx = cpu.edi;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.ecx = cpu.esi.wrapping_add(0x24);
    mem.set_u32(cpu.ecx, cpu.eax)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    cpu.ecx = cpu.edi;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = cpu.esi.wrapping_add(0x30);
    mem.set_u32(cpu.eax, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.eax.wrapping_add(8), cpu.ecx)?;
    cpu.ecx = cpu.edi;
    cpu.edx = cpu.ebp;
    cpu.eax = cpu.esi;
    nav_point_tail(cpu, mem)?;
    mem.call(cpu, ADD_FLAG_POINT, 0x2442ed)
}

fn nav_point_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_low8(&mut cpu.eax, 1);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// One stack argument, queued with the draw procedure `proc`.
fn queue_draw(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    proc: u32,
    site: u32,
) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 8)?;
    push(cpu, mem, proc)?;
    push(cpu, mem, BUILD_WIDGETS)?;
    mem.call(cpu, QUEUE_CALLBACK, site)
}

fn transparent_disc(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    queue_draw(cpu, mem, 0x0024_4470, 0x244624)
}

fn hill_transparent(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    queue_draw(cpu, mem, 0x002b_e5d0, 0x2be664)
}

/// The draw call's last four arguments.
fn draw(cpu: &mut CpuAbi, mem: &mut Guest, site: u32) -> Result<TransferAbi, GuestFault> {
    for word in [BUILD_WIDGETS, 0x4420_0000, u32::MAX, 0] {
        push(cpu, mem, word)?;
    }
    mem.call(cpu, DRAW_GEOMETRY, site)
}

fn draw_disc(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(GAME_GLOBALS)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x16c))?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    push(cpu, mem, 0x0024_4610)?;
    cpu.eax &= 0xffff;
    push(cpu, mem, 0x0024_4470)?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0xc))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x534))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0xc4))?;
    draw(cpu, mem, 0x24467c)
}

// Slayer and Oddball.

fn slayer_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(ENGINE)?;
    cpu.eax = add(cpu, cpu.eax, 0xfc);
    cpu.ecx = logic(cpu, 0);
    fill(mem, cpu.eax, 0..0xc, cpu.ecx)?;
    mem.set_u32(SLAYER, cpu.eax)?;
    mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.ecx)?;
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

fn oddball_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(ENGINE)?;
    cpu.ecx = logic(cpu, 0);
    cpu.eax = add(cpu, cpu.eax, 0xfc);
    cpu.edx = cpu.eax;
    cpu.xmm[4] = [0; 16];
    fill(mem, cpu.edx, 0..0x20, cpu.ecx)?;
    mem.set_u32(ODDBALL, cpu.eax)?;
    cpu.eax = add(cpu, cpu.eax, 0xc);
    push(cpu, mem, cpu.eax)?;
    mem.set_u32(cpu.edx.wrapping_add(0x20), cpu.ecx)?;
    push(cpu, mem, 3)?;
    cpu.ecx = logic(cpu, u32::MAX);
    for word in [cpu.ecx, 8, 4, 0, 0] {
        push(cpu, mem, word)?;
    }
    fill(mem, cpu.eax, 0..0xc, cpu.ecx)?;
    mem.call(cpu, FIND_NETPOINTS, 0x2bc32f)
}

fn oddball_activated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.ecx.wrapping_add(0xc))?;
    set_low8(&mut cpu.edx, kind);
    cpu.eax = 4;
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    sub_flags(cpu, kind.into(), 4, 8);
    if kind == 4 {
        return event_done(cpu, mem);
    }
    cpu.edx = stack(cpu, mem, 0x28)?;
    set_stack(cpu, mem, 0, cpu.eax)?;
    cpu.eax = logic(cpu, u32::MAX);
    cpu.ecx = logic(cpu, 0);
    set_stack(cpu, mem, 8, cpu.edx)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.esp.wrapping_add(4);
    set_stack(cpu, mem, 8, cpu.ecx)?;
    fill(mem, cpu.esp, 0x10..0x20, cpu.eax)?;
    set_stack(cpu, mem, 0x20, cpu.ecx)?;
    write16(mem, cpu.esp.wrapping_add(0x24), cpu.eax as u16)?;
    mem.call(cpu, SEND_EVENT, 0x2bc3bc)
}

fn oddball_announced(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    announced(cpu, mem, pc == 0x2bc3bc, 0x2bc3c5)
}

/// Stack: the ball and the unit that took it.
fn ball_picked_up(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax *= 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    cpu.eax = sext16(read16(mem, cpu.eax.wrapping_add(0x17e))?);
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 && below(cpu, cpu.eax, 3) {
        cpu.edx = mem.u32(CLOCK)?;
        let rate = mem.u8(cpu.edx.wrapping_add(2))?;
        set_low8(&mut cpu.edx, rate);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(ODDBALL)?;
        mem.set_u8(cpu.esi.wrapping_add(cpu.eax).wrapping_add(0x18), rate)?;
        cpu.eax = stack(cpu, mem, 0x30)?;
        cpu.edx = u32::MAX;
        let none = is(cpu, cpu.eax, cpu.edx);
        cpu.esi = pop(cpu, mem)?;
        if !none {
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax &= 0xffff;
            cpu.eax *= 3;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x13c))?;
            if !is(cpu, cpu.eax, cpu.edx) {
                return post_pickup(cpu, mem);
            }
        }
    }
    ball_picked_done(cpu, mem)
}

/// EAX the player, EDX -1: posts the pickup event.
fn post_pickup(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_stack(cpu, mem, 0xc, cpu.eax)?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    for offset in [0x10, 8, 0x14, 0x18] {
        set_stack(cpu, mem, offset, cpu.edx)?;
    }
    write16(mem, cpu.esp.wrapping_add(0x20), cpu.edx as u16)?;
    cpu.edx = mem.u32(PLAYERS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    set_stack(cpu, mem, 0, 4)?;
    set_stack(cpu, mem, 4, 2)?;
    set_stack(cpu, mem, 0x1c, 0)?;
    cpu.edx = sext8(mem.u8(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0xc0))?);
    cpu.eax = cpu.esp;
    set_stack(cpu, mem, 0x10, cpu.edx)?;
    mem.call(cpu, POST_EVENT, 0x2bc4e7)
}

fn ball_picked_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = add(cpu, cpu.esp, 0x24);
    mem.ret(cpu, 8)
}

fn ball_picked_posted(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    ball_picked_done(cpu, mem)
}

/// Stack: the ball and the unit that dropped it.
fn ball_dropped(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.eax &= 0xffff;
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    cpu.edx = cpu.eax * 3;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = sext16(read16(mem, cpu.eax.wrapping_add(0x17e))?);
    logic_flags(cpu, cpu.esi);
    if cpu.esi as i32 >= 0 && below(cpu, cpu.esi, 3) {
        cpu.eax = stack(cpu, mem, 0x30)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = logic(cpu, u32::MAX);
        if !is(cpu, cpu.eax, cpu.ebx) {
            cpu.eax &= 0xffff;
            cpu.edx = cpu.eax * 3;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x13c))?;
            if !is(cpu, cpu.eax, cpu.ebx) {
                return post_drop(cpu, mem);
            }
        }
        return ball_idle(cpu, mem);
    }
    ball_dropped_done(cpu, mem)
}

fn post_drop(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    set_stack(cpu, mem, 0x14, cpu.eax)?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    set_stack(cpu, mem, 0x18, cpu.ebx)?;
    set_stack(cpu, mem, 8, 4)?;
    set_stack(cpu, mem, 0xc, 3)?;
    set_stack(cpu, mem, 0x10, cpu.ebx)?;
    set_stack(cpu, mem, 0x1c, cpu.ebx)?;
    set_stack(cpu, mem, 0x20, cpu.ebx)?;
    set_stack(cpu, mem, 0x24, 0)?;
    write16(mem, cpu.esp.wrapping_add(0x28), cpu.ebx as u16)?;
    cpu.eax = sext8(mem.u8(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0xc0))?);
    set_stack(cpu, mem, 0x18, cpu.eax)?;
    cpu.eax = cpu.esp.wrapping_add(8);
    mem.call(cpu, POST_EVENT, 0x2bc5a0)
}

/// Starts the ball's idle timer over.
fn ball_idle(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(ODDBALL)?;
    mem.set_u8(
        cpu.ecx.wrapping_add(cpu.esi).wrapping_add(0x18),
        cpu.ebx as u8,
    )?;
    cpu.ebx = pop(cpu, mem)?;
    ball_dropped_done(cpu, mem)
}

fn ball_dropped_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x24);
    mem.ret(cpu, 8)
}

fn ball_dropped_posted(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    ball_idle(cpu, mem)
}

fn oddball_state_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.esi)?;
    mem.set_u8(cpu.eax, 1)?;
    cpu.eax = stack(cpu, mem, 8)?;
    push(cpu, mem, 2)?;
    cpu.esi = logic(cpu, u32::MAX);
    mem.call(cpu, CARRIED_WEAPON, 0x2bcd36)
}

fn oddball_state_carried(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let none = is(cpu, cpu.eax, u32::MAX);
    cpu.eax = if none { cpu.esi } else { 0xe };
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// Stack: a player and an influencer list: two influencers for each ball.
fn ball_influencers(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = logic(cpu, 0);
    let count = read16(mem, cpu.eax.wrapping_add(0x230))?;
    sub_flags(cpu, count.into(), 0, 16);
    if count as i16 <= 0 {
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 8);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x18)?;
    mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bcd75)
}

fn ball_influencers_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bcd75 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = mem.u32(cpu.eax)?;
                if !is(cpu, cpu.eax, u32::MAX) {
                    cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
                    cpu.eax = logic(cpu, cpu.eax & 0xffff);
                    cpu.ecx = cpu.eax * 3;
                    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
                    cpu.esi = cpu.eax.wrapping_add(0x30);
                    cpu.edx = cpu.edi;
                    cpu.eax = 6;
                    return mem.call(cpu, ADD_INFLUENCER, 0x2bcd9e);
                }
            }
        }
        0x2bcd9e => {
            cpu.edx = cpu.edi;
            cpu.eax = 5;
            return mem.call(cpu, ADD_INFLUENCER, 0x2bcdaa);
        }
        _ => {}
    }
    cpu.eax = mem.u32(OPTIONS)?;
    cpu.ecx = sext16(read16(mem, cpu.eax.wrapping_add(0x230))?);
    cpu.ebx = inc(cpu, cpu.ebx);
    if below(cpu, cpu.ebx, cpu.ecx) {
        return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bcd75);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX the nav point list, ECX a position: appends a ball's point.
fn add_ball_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let list = cpu.eax;
    let count_at = list.wrapping_add(0x44);
    cpu.edx = mem.u32(count_at)?;
    if below(cpu, cpu.edx, 2) {
        let entry = |count: u32, offset: u32| {
            list.wrapping_add(count.wrapping_mul(36))
                .wrapping_add(offset)
        };
        mem.set_u8(list, 1)?;
        cpu.edx = cpu.edx.wrapping_mul(9).wrapping_add(0x12);
        mem.set_u32(list.wrapping_add(cpu.edx.wrapping_mul(4)), 5)?;
        cpu.edx = mem.u32(count_at)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.edx = entry(cpu.edx, 0x4c);
        cpu.xmm[0] = [0; 16];
        push(cpu, mem, cpu.edi)?;
        copy3(cpu, mem)?;
        cpu.esi = mem.u32(cpu.ecx)?;
        cpu.edx = mem.u32(count_at)?;
        cpu.edx = entry(cpu.edx, 0x58);
        mem.set_u32(cpu.edx, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
        mem.set_u32(cpu.edx.wrapping_add(4), cpu.esi)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
        mem.set_u32(cpu.edx.wrapping_add(8), cpu.ecx)?;
        cpu.ecx = mem.u32(count_at)?;
        cpu.edx = cpu.ecx.wrapping_mul(9);
        store_ss(
            cpu,
            mem,
            list.wrapping_add(cpu.edx.wrapping_mul(4))
                .wrapping_add(0x64),
        )?;
        cpu.ecx = mem.u32(count_at)?;
        cpu.ecx = cpu.ecx.wrapping_mul(9);
        mem.set_u32(
            list.wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(0x68),
            u32::MAX,
        )?;
        cpu.ecx = mem.u32(count_at)?;
        cpu.ecx = inc(cpu, cpu.ecx);
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(count_at, cpu.ecx)?;
        cpu.esi = pop(cpu, mem)?;
    }
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

/// ESI the nav point, EDI a position, one stack argument the ball.
fn ball_nav_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    nav_point_head(cpu, mem, 0x2bcfad)
}

fn ball_nav_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2bd016 {
        return nav_point_done(cpu, mem);
    }
    load_ss(cpu, mem, 0x45_dc68)?;
    store_ss(cpu, mem, cpu.esi.wrapping_add(0x14))?;
    nav_point_object(cpu, mem)?;
    cpu.ecx = cpu.edi;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = cpu.esi.wrapping_add(0x24);
    mem.set_u32(cpu.eax, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.eax.wrapping_add(8), cpu.ecx)?;
    cpu.eax = cpu.edi;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = cpu.esi.wrapping_add(0x30);
    mem.set_u32(cpu.edx, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.ecx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
    cpu.ecx = cpu.edi;
    cpu.eax = cpu.esi;
    nav_point_tail(cpu, mem)?;
    mem.call(cpu, ADD_BALL_POINT, 0x2bd016)
}

// King.

/// Clears the hills and collects the distinct hill types the map has.
fn king_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(SCENARIO)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(ENGINE)?;
    cpu.edi = add(cpu, cpu.edi, 0xfc);
    cpu.eax = logic(cpu, 0);
    mem.set_u32(KING, cpu.edi)?;
    cpu.ecx = 0x77;
    stosd(cpu, mem)?;
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x118))?;
    set_low16(&mut cpu.esi, 0);
    cpu.edi = logic(cpu, 0);
    logic_flags(cpu, cpu.eax);
    write16(mem, HILL_COUNT, cpu.esi as u16)?;
    if cpu.eax as i32 > 0 {
        cpu.eax = logic(cpu, 0);
        push(cpu, mem, cpu.ebp)?;
        loop {
            collect_hill_type(cpu, mem)?;
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x118))?;
            cpu.edi = inc(cpu, cpu.edi);
            cpu.eax = sext16(cpu.edi as u16);
            if !below(cpu, cpu.eax, cpu.ecx) {
                break;
            }
        }
        write16(mem, HILL_COUNT, cpu.esi as u16)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    mem.call(cpu, QUAD_INITIALIZE, 0x2bd1f0)
}

/// EAX a netpoint: a hill type not yet listed is appended, SI counting.
fn collect_hill_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x11c))?;
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    let kind = read16(mem, cpu.eax.wrapping_add(0x10))?;
    set_low16(&mut cpu.ecx, kind);
    sub_flags(cpu, kind.into(), 0xb, 16);
    if (kind as i16) < 0xb {
        return Ok(());
    }
    sub_flags(cpu, kind.into(), 0x12, 16);
    if kind as i16 > 0x12 {
        return Ok(());
    }
    cpu.eax = logic(cpu, 0);
    let count = cpu.esi as u16;
    logic_flags(cpu, sext16(count));
    if count as i16 > 0 {
        cpu.edx = add(cpu, sext16(kind), 0xffff_fff5);
        loop {
            cpu.ebp = sext16(cpu.eax as u16);
            cpu.ebp = sext16(read16(
                mem,
                HILL_TYPES.wrapping_add(cpu.ebp.wrapping_mul(2)),
            )?);
            if is(cpu, cpu.ebp, cpu.edx) {
                return Ok(());
            }
            cpu.eax = inc(cpu, cpu.eax);
            sub_flags(cpu, cpu.eax, cpu.esi, 16);
            if (cpu.eax as i16) >= cpu.esi as i16 {
                break;
            }
        }
    }
    cpu.eax = sext16(count);
    cpu.ecx = add(cpu, cpu.ecx, 0xffff_fff5);
    write16(
        mem,
        HILL_TYPES.wrapping_add(cpu.eax.wrapping_mul(2)),
        cpu.ecx as u16,
    )?;
    set_low16(&mut cpu.esi, count.wrapping_add(1));
    Ok(())
}

fn king_initialized(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn king_new_round(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(KING)?;
    cpu.ecx = mem.u32(OPTIONS)?;
    mem.set_u32(cpu.eax.wrapping_add(0x1a0), 0)?;
    cpu.edx = sext16(read16(mem, cpu.ecx.wrapping_add(0x230))?);
    cpu.ecx = mem.u32(CLOCK)?;
    cpu.ecx = sext16(read16(mem, cpu.ecx.wrapping_add(2))?);
    cpu.edx = imul(cpu, cpu.edx, cpu.ecx);
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    mem.set_u32(cpu.eax.wrapping_add(0x1a4), cpu.edx)?;
    mem.call(cpu, PLACE_HILL, 0x2bd237)
}

/// EAX the hills: whether the current one has a shell to draw.
fn hill_drawable(cpu: &mut CpuAbi) -> bool {
    !below(cpu, cpu.eax, 4) && !test8(cpu, cpu.eax as u8 & 1)
}

fn king_render(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(KING)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x60))?;
    if !below(cpu, cpu.ecx, 4) && !test8(cpu, cpu.ecx as u8 & 1) {
        return mem.call(cpu, RENDER_HILL, 0x2bd257);
    }
    mem.ret(cpu, 4)
}

fn king_rendered(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    mem.ret(cpu, 4)
}

fn king_activated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    cpu.eax = logic(cpu, u32::MAX);
    cpu.ecx = logic(cpu, 0);
    fill(mem, cpu.esp, 0xc..0x1c, cpu.eax)?;
    write16(mem, cpu.esp.wrapping_add(0x20), cpu.eax as u16)?;
    cpu.eax = stack(cpu, mem, 0x28)?;
    set_stack(cpu, mem, 4, cpu.ecx)?;
    set_stack(cpu, mem, 0x1c, cpu.ecx)?;
    cpu.ecx = mem.u32(OPTIONS)?;
    set_stack(cpu, mem, 8, cpu.eax)?;
    let kind = mem.u8(cpu.ecx.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    set_stack(cpu, mem, 0, 6)?;
    if kind == 4 {
        return event_done(cpu, mem);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.esp.wrapping_add(4);
    mem.call(cpu, SEND_EVENT, 0x2bd2aa)
}

fn king_announced(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    announced(cpu, mem, pc == 0x2bd2aa, 0x2bd2b3)
}

/// Copies the default quad corner into the hills' four.
fn quad_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(0x46_8710)?;
    cpu.ecx = mem.u32(KING)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    for offset in [0x1ac, 0x1b8, 0x1c4] {
        cpu.edx = cpu.ecx.wrapping_add(offset);
        cpu.esi = cpu.eax;
        copy3(cpu, mem)?;
    }
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = add(cpu, cpu.ecx, 0x1d0);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Stack: a player and an influencer list.
fn hill_influencers(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(KING)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x60))?;
    if !hill_drawable(cpu) {
        return mem.ret(cpu, 8);
    }
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x10)?;
    cpu.esi = cpu.ecx.wrapping_add(0x164);
    cpu.edx = cpu.edi;
    cpu.eax = 8;
    mem.call(cpu, ADD_INFLUENCER, 0x2bdb2a)
}

fn hill_influencers_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2bdb2a {
        cpu.edx = cpu.edi;
        cpu.eax = 7;
        return mem.call(cpu, ADD_INFLUENCER, 0x2bdb36);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn king_baseline(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    start_baseline(cpu, mem, 10)?;
    call_baseline(cpu, mem, 0x2bdb6f)
}

fn king_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x18)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x14)?;
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.edx = logic(cpu, 0);
    cpu.eax = logic(cpu, cpu.eax & 0x1f);
    set_stack(cpu, mem, 0xc, cpu.edx)?;
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.ebx = cpu.esp.wrapping_add(0x10);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xa8))?;
        return mem.call(cpu, target, 0x2bdba8);
    }
    king_words(cpu, mem)
}

fn king_based(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = stack(cpu, mem, 0xc)?;
    king_words(cpu, mem)
}

fn king_words(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = mem.u8(cpu.edi)? & 0x20;
    let hill = test8(cpu, mask);
    cpu.eax = mem.u32(KING)?;
    if hill {
        cpu.ecx = sext16(read16(mem, cpu.esi.wrapping_add(0x24))?);
        cpu.ebx = mem.u32(cpu.eax.wrapping_add(0x1a0))?;
        if !is(cpu, cpu.ecx, cpu.ebx) {
            let current = cpu.ebx as u16;
            set_low16(&mut cpu.ecx, current);
            cpu.edx = logic(cpu, cpu.edx | 0x20);
            write16(mem, cpu.esi.wrapping_add(0x24), current)?;
            set_stack(cpu, mem, 0xc, cpu.edx)?;
        }
    }
    let mask = mem.u8(cpu.edi)? & 0x40;
    if test8(cpu, mask) {
        let moving = read16(mem, cpu.eax.wrapping_add(0x1a8))?;
        set_low16(&mut cpu.eax, moving);
        let sent = read16(mem, cpu.esi.wrapping_add(0x26))?;
        sub_flags(cpu, sent.into(), moving.into(), 16);
        if sent != moving {
            write16(mem, cpu.esi.wrapping_add(0x26), moving)?;
            cpu.edx = logic(cpu, cpu.edx | 0x40);
        }
    }
    mem.set_u32(cpu.edi, cpu.edx)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn king_apply(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.eax = logic(cpu, cpu.eax & 0x1f);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x18)?;
    set_low8(&mut cpu.ebx, 1);
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xac))?;
        return mem.call(cpu, target, 0x2bdc1c);
    }
    king_hill(cpu, mem)
}

fn king_applied(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2bdc1c {
        let ok = test8(cpu, cpu.eax as u8);
        set_low8(&mut cpu.ebx, ok.into());
        return king_hill(cpu, mem);
    }
    king_moving(cpu, mem)
}

fn king_hill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = mem.u8(cpu.esp.wrapping_add(0x10))? & 0x20;
    let hill = test8(cpu, mask);
    cpu.esi = mem.u32(KING)?;
    if hill {
        cpu.eax = sext16(read16(mem, cpu.edi.wrapping_add(0x24))?);
        let current = mem.u32(cpu.esi.wrapping_add(0x1a0))?;
        if !is(cpu, current, cpu.eax) {
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(cpu.esi.wrapping_add(0x1a0), cpu.eax)?;
            return mem.call(cpu, PLACE_HILL, 0x2bdc47);
        }
    }
    king_moving(cpu, mem)
}

fn king_moving(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = mem.u8(cpu.esp.wrapping_add(0x10))? & 0x40;
    if test8(cpu, mask) {
        let moving = read16(mem, cpu.edi.wrapping_add(0x26))?;
        set_low16(&mut cpu.eax, moving);
        let held = read16(mem, cpu.esi.wrapping_add(0x1a8))?;
        sub_flags(cpu, held.into(), moving.into(), 16);
        if held != moving {
            write16(mem, cpu.esi.wrapping_add(0x1a8), moving)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    let ok = cpu.ebx as u8;
    set_low8(&mut cpu.eax, ok);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// Stack: the hills and the new hill's type index, or -1 for none.
fn place_hill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x10)?;
    if is(cpu, cpu.esi, u32::MAX) {
        cpu.edx = stack(cpu, mem, 0xc)?;
        mem.set_u32(cpu.edx.wrapping_add(0x60), 0)?;
        return hill_left(cpu, mem);
    }
    cpu.xmm[4] = [0; 16];
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0x10)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, u32::MAX)?;
    cpu.eax = cpu.esi.wrapping_add(0xb);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, 0)?;
    mem.call(cpu, FIND_NETPOINTS, 0x2bdc9b)
}

fn hill_left(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn place_hill_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2bdc9b {
        if !below(cpu, cpu.eax, 4) {
            order_hill(cpu, mem)?;
        }
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0x60))?;
        if hill_drawable(cpu) {
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, HILL_SHELL, 0x2bdcfe);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    hill_left(cpu, mem)
}

/// EAX the points found: pairs them across, at `+0x40`.
fn order_hill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = cpu.eax & 1;
    cpu.eax = cpu.eax.wrapping_sub(cpu.ecx);
    mem.set_u32(cpu.edi.wrapping_add(0x60), cpu.eax)?;
    // CDQ, SUB, SAR: half, rounding toward zero.
    cpu.edx = (cpu.eax as i32 >> 31) as u32;
    cpu.eax = cpu.eax.wrapping_sub(cpu.edx);
    cpu.ecx = (cpu.eax as i32 >> 1) as u32;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx as i32 <= 0 {
        return Ok(());
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.edi.wrapping_add(0x40);
    cpu.esi = 0;
    cpu.edi = cpu.ecx;
    let half = cpu.ecx as i32;
    while cpu.edi != 0 {
        cpu.ebx = cpu.esi.wrapping_add(0x20);
        cpu.ebp = cpu.ebp.wrapping_add(4);
        set_stack(cpu, mem, 0x10, (cpu.ebx as i32 / half) as u32)?;
        cpu.eax = (cpu.esi as i32 / half) as u32;
        cpu.edx = stack(cpu, mem, 0x10)?;
        cpu.esi = cpu.ebx;
        cpu.edx = cpu.edx.wrapping_sub(cpu.eax);
        cpu.edi -= 1;
        mem.set_u32(cpu.ebp.wrapping_sub(4), cpu.edx)?;
    }
    cpu.edi = stack(cpu, mem, 0x18)?;
    cpu.esi = stack(cpu, mem, 0x1c)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    Ok(())
}

/// ESI the hills, EDX an array or zero: each netpoint's position.
fn netpoint_positions(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x60))?;
    cpu.ecx = logic(cpu, 0);
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(SCENARIO)?;
        loop {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
            cpu.ebp = mem.u32(cpu.edi.wrapping_add(0x11c))?;
            cpu.eax = shl(cpu, cpu.eax, 5);
            cpu.eax = add(cpu, cpu.eax, cpu.ebp);
            logic_flags(cpu, cpu.edx);
            if cpu.edx != 0 {
                cpu.ebp = mem.u32(cpu.eax)?;
                cpu.ebx = cpu.edx;
                mem.set_u32(cpu.ebx, cpu.ebp)?;
                cpu.ebp = mem.u32(cpu.eax.wrapping_add(4))?;
                mem.set_u32(cpu.ebx.wrapping_add(4), cpu.ebp)?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
                mem.set_u32(cpu.ebx.wrapping_add(8), cpu.eax)?;
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x60))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.edx = add(cpu, cpu.edx, 0xc);
            if !below(cpu, cpu.ecx, cpu.eax) {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    mem.ret(cpu, 0)
}

/// Seven stack arguments, the draw procedure's.
fn hill_opaque(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0xc);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(KING)?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x60))?;
    if !hill_drawable(cpu) {
        return hill_drawn(cpu, mem);
    }
    cpu.ecx = mem.u32(0x4b_9ed8)?;
    cpu.eax = logic(cpu, u32::MAX);
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = mem.u32(USERS)?;
        cpu.eax = mem.u32(
            cpu.eax
                .wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(0xc),
        )?;
    }
    cpu.ecx = cpu.esp.wrapping_add(4);
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, HILL_COLOR, 0x2be607)
}

fn hill_drawn(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0x1c)
}

fn hill_opaque_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2be647 {
        return hill_drawn(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x17c))?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x170))?;
    push(cpu, mem, 0x3f4c_cccd)?;
    cpu.edx = cpu.esp.wrapping_add(8);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = stack(cpu, mem, 0x38)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x30)?;
    cpu.edx = cpu.esi.wrapping_add(0x164);
    push(cpu, mem, cpu.edx)?;
    cpu.edx = stack(cpu, mem, 0x28)?;
    push(cpu, mem, 0x20)?;
    cpu.esi = add(cpu, cpu.esi, 0x64);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = stack(cpu, mem, 0x44)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x40)?;
    mem.call(cpu, DRAW_RING, 0x2be647)
}

/// EAX the hills.
fn render_hill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(GAME_GLOBALS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x16c))?;
    cpu.eax = add(cpu, cpu.eax, 0x164);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(TAGS)?;
    push(cpu, mem, u32::MAX)?;
    push(cpu, mem, 0x002b_e650)?;
    push(cpu, mem, 0x002b_e5d0)?;
    cpu.edx &= 0xffff;
    cpu.edx = shl(cpu, cpu.edx, 4);
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x534))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc4))?;
    draw(cpu, mem, 0x2be6c2)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees outside this group that the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        WINNING_TEAM,
        TEAM_IN_GAME,
        QUEUE_ENTITY,
        SEND_EVENT,
        SHOW_EVENT,
        POST_EVENT,
        NEXT_DATUM,
        UNIT_OF,
        NETPOINT_OF_TEAM,
        PLACE_OBJECT,
        NEW_OBJECT,
        REPLICATE_OBJECT,
        COLOR_OF_TEAM,
        SET_OBJECT_COLOR,
        FIND_NETPOINTS,
        OBJECT_POSITION,
        ADD_FLAG_POINT,
        QUEUE_CALLBACK,
        DRAW_GEOMETRY,
        FORMAT_WIDE,
        TAG_STRING,
        SHOW_MESSAGE,
        CLEAN_VARIANT,
        FILTER_TEXT,
        TEAM_STRING,
        CREATE_FLAG,
        REMOVE_OBJECTIVES,
        RESET_FLAGS,
        MULTIPLAYER_WEAPON,
        ADD_INFLUENCER,
        HILL_SHELL,
        HILL_COLOR,
        DRAW_RING,
        TEAM_ROLES,
        // Code retail names by address as draw procedures.
        BUILD_WIDGETS,
        0x0024_4470,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown multiplayer rules body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body
                    .resume
                    .is_none_or(|(sites, _)| sites.iter().all(|&pc| !dispatch.resume_claimed(pc))),
            "duplicate multiplayer rules body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected multiplayer rules body at {entry:#x}"
        );
        let run = body.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((sites, resume)) = body.resume {
            dispatch.implement_resumes(entry, sites, move |cpu, ctx, pc| {
                resume(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
