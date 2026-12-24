//! The interface's networking methods: the active game mode, the squad
//! browser, squad and group membership, the countdown and the recent-players
//! notes. They only forward to and read what the network layer holds.
//! Retained calls stay guest calls, so every callee runs as the lift left it.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:interface_network_views";
pub(crate) const NAME: &str = "UI networking method";

type Outcome = Result<TransferAbi, GuestFault>;
/// One method: `pc` is its entry, or the call of its own it resumes after.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// Bytes of the body that lie before the entry.
    lead: u32,
    /// The retail body's length and fingerprint, jump tables included.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(
    entry: u32,
    lead: u32,
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
) -> Site {
    Site {
        entry,
        lead,
        len,
        hash,
        run,
        resumes,
    }
}

// In address order.
static SITES: &[Site] = &[
    site(
        0x19987f,
        0,
        20,
        0x568636c7ea775471,
        networking_dispose,
        &[0x199885],
    ),
    site(
        0x19989d,
        0,
        180,
        0x800e49c5418464f3,
        active_mode,
        &[0x1998ae, 0x1998b5, 0x1998c4, 0x1998df],
    ),
    site(
        0x199967,
        22,
        32,
        0xfa23c163ded57b13,
        mode_is_custom,
        &[0x19996c],
    ),
    site(
        0x199971,
        0,
        14,
        0x73143f61f75fb22b,
        mode_is_matchmaking,
        &[0x199976],
    ),
    site(0x19997f, 0, 21, 0x0d81bf1270e14320, this_mode_is_coop, &[]),
    site(
        0x199994,
        0,
        10,
        0x1f3fa40119d0adb9,
        mode_is_coop,
        &[0x199999],
    ),
    site(
        0x19999e,
        0,
        21,
        0x81a6a937811233eb,
        this_mode_is_splitscreen,
        &[],
    ),
    site(
        0x1999b3,
        0,
        12,
        0x40d1fd4108ec16c2,
        mode_is_splitscreen,
        &[0x1999b8, 0x1999be],
    ),
    site(
        0x1999bf,
        0,
        24,
        0xc65b828dc67f9ad3,
        this_mode_is_system_link,
        &[],
    ),
    site(
        0x1999d7,
        0,
        12,
        0xeafbb3cb6ca0c43d,
        mode_is_system_link,
        &[0x1999dc, 0x1999e2],
    ),
    site(
        0x1999f9,
        22,
        32,
        0xd3441f91d85a152c,
        mode_is_xbox_live,
        &[0x1999fe],
    ),
    site(
        0x199a57,
        0,
        59,
        0x616f320a01a9431a,
        reset_game_settings,
        &[0x199a7f, 0x199a8a],
    ),
    site(
        0x199a92,
        0,
        118,
        0x0962caf4f2864d24,
        initialize_coop_settings,
        &[
            0x199aa1, 0x199aab, 0x199abc, 0x199aca, 0x199ae2, 0x199aee, 0x199afb,
        ],
    ),
    site(
        0x199b33,
        0,
        18,
        0x3e9fa365aa756aa7,
        squads_initialize,
        &[0x199b3f],
    ),
    site(
        0x199b45,
        0,
        22,
        0x221c42cbc04648c5,
        squads_dispose,
        &[0x199b53],
    ),
    site(0x199b5b, 0, 15, 0xf7e27ba5405d6ed8, squads_set_active, &[]),
    site(
        0x199b6a,
        0,
        59,
        0x1fc4e1d3a9cd1f69,
        squads_iterate,
        &[0x199b92],
    ),
    site(
        0x199ba5,
        0,
        26,
        0x4a3c5659f13c783b,
        squad_exists,
        &[0x199bb5],
    ),
    site(
        0x199bbf,
        0,
        48,
        0x183172b9a7423d96,
        squad_status,
        &[0x199bd0],
    ),
    site(
        0x199bef,
        0,
        88,
        0x1e5c46caf49a4129,
        set_squad_name,
        &[0x199c10, 0x199c24, 0x199c34, 0x199c3f],
    ),
    site(
        0x199c47,
        0,
        77,
        0xae8f4deffee5b125,
        join_available_squad,
        &[0x199c55, 0x199c5d, 0x199c6d, 0x199c88, 0x199c8d],
    ),
    site(
        0x199c94,
        0,
        104,
        0x5fd75c8ac59045a2,
        join_friend_squad,
        &[0x199c9f, 0x199cac, 0x199cb8, 0x199cd7, 0x199cdc, 0x199cf8],
    ),
    site(0x199cfc, 0, 128, 0x4c4ca94feb7750c6, join_squad_result, &[]),
    site(
        0x199d7c,
        0,
        77,
        0xfb39d9d04262f633,
        matchmaking_progress,
        &[0x199d81, 0x199d96],
    ),
    site(
        0x199dc9,
        0,
        48,
        0x32495649bd56e52b,
        matchmaking_player,
        &[0x199dd1, 0x199ddb, 0x199df1],
    ),
    site(
        0x199e6d,
        0,
        17,
        0x10271672582c637b,
        can_play_in_hopper,
        &[0x199e76],
    ),
    site(
        0x199e7e,
        0,
        44,
        0xe2fd31ba9eb7109d,
        set_setup_changing,
        &[0x199e89, 0x199e9c],
    ),
    site(
        0x199eaa,
        0,
        18,
        0x3719141ea7ce98f4,
        setup_changing,
        &[0x199eb2],
    ),
    site(
        0x199ebc,
        0,
        60,
        0x7b9a9a659bb646d4,
        squad_player_count,
        &[0x199ecf, 0x199edb, 0x199eed],
    ),
    site(
        0x199ef8,
        0,
        60,
        0x63a8a72eeba79508,
        group_player_count,
        &[0x199f0b, 0x199f17, 0x199f29],
    ),
    site(
        0x199f6d,
        0,
        105,
        0xd4bfa22c21cb4bc9,
        local_player_count,
        &[0x199f84, 0x199fa3],
    ),
    site(
        0x199fd6,
        0,
        63,
        0xbe4c00995bef933f,
        open_player_slots,
        &[0x199fe9, 0x199ff5, 0x19a007],
    ),
    site(
        0x19a015,
        0,
        24,
        0x62e0e390ed99a0c4,
        squad_is_joinable,
        &[0x19a01a, 0x19a023],
    ),
    site(
        0x19a02d,
        0,
        130,
        0xb8f76dfc5d797047,
        simulation_status,
        &[0x19a032],
    ),
    site(0x19a0af, 0, 22, 0x6562197277efa0bc, set_hopper, &[0x19a0b7]),
    site(
        0x19a0c5,
        0,
        33,
        0xf0f7f62ae4518e8a,
        hopper_is_ranked,
        &[0x19a0cd, 0x19a0d7, 0x19a0e0],
    ),
    site(
        0x19a0e6,
        0,
        33,
        0x24886d9942694989,
        hopper_is_unranked,
        &[0x19a0ee, 0x19a0f8, 0x19a101],
    ),
    site(
        0x19a107,
        0,
        32,
        0xdbd0715331ad1972,
        hopper_is_clan_based,
        &[0x19a10f, 0x19a119],
    ),
    site(
        0x19a127,
        0,
        33,
        0x6f129ee12480e98d,
        hopper_is_team_based,
        &[0x19a12f, 0x19a139, 0x19a142],
    ),
    site(
        0x19a161,
        0,
        24,
        0xe6a0c644638fc4c9,
        join_permission,
        &[0x19a166],
    ),
    site(
        0x19a1bd,
        0,
        23,
        0xa0dc218b3e6958fb,
        end_game,
        &[0x19a1c5, 0x19a1ce],
    ),
    site(
        0x19a1d4,
        0,
        47,
        0x6c7a0c02cfc72bd7,
        boot_player,
        &[0x19a1dc, 0x19a1e7, 0x19a1f2, 0x19a1fd],
    ),
    site(
        0x19a203,
        0,
        77,
        0xb2b3a14b7862039c,
        booting_allowed,
        &[0x19a213, 0x19a21c, 0x19a240],
    ),
    site(
        0x19a250,
        0,
        41,
        0x1532e41d72780f85,
        joining_allowed,
        &[0x19a25f],
    ),
    site(
        0x19a279,
        0,
        85,
        0x17c3a50ea68948c0,
        session_game_mode,
        &[0x19a288],
    ),
    site(
        0x19a50f,
        0,
        238,
        0xfed619499339b206,
        start_status_string,
        &[],
    ),
    site(
        0x19a5fd,
        0,
        245,
        0x62c87ac095e56d94,
        start_status_from_hopper,
        &[],
    ),
    site(
        0x19a78e,
        0,
        91,
        0xe0738e6522aa1cb4,
        start_countdown,
        &[0x19a79a, 0x19a7b5, 0x19a7ca, 0x19a7dc],
    ),
    site(
        0x19a7e9,
        0,
        101,
        0x68bab44ddb9149f9,
        stop_countdown,
        &[0x19a807, 0x19a814, 0x19a825, 0x19a83f],
    ),
    site(
        0x19a84e,
        0,
        22,
        0x4c874b9eb6d42ec6,
        settings_map,
        &[0x19a860],
    ),
    site(
        0x19a864,
        0,
        108,
        0x15d1a9b15363a60f,
        restore_preferred_map,
        &[
            0x19a880, 0x19a889, 0x19a892, 0x19a89e, 0x19a8b0, 0x19a8c2, 0x19a8ce,
        ],
    ),
    site(
        0x19a8d0,
        0,
        31,
        0x276dd21ddc2d28f4,
        countdown_timer,
        &[0x19a8d9, 0x19a8e3],
    ),
    site(
        0x19a8ef,
        0,
        19,
        0x2140eb26ef8a475a,
        countdown_is_delayed,
        &[0x19a8f7],
    ),
    site(
        0x19a902,
        0,
        51,
        0xafd3deb255177830,
        in_or_after_countdown,
        &[0x19a90c, 0x19a91d],
    ),
    site(
        0x19a935,
        0,
        13,
        0x59a952c5943889a4,
        class_is_xbox_live,
        &[0x19a93a],
    ),
    site(
        0x19a942,
        0,
        15,
        0xa4e3de1bd1fd8aea,
        reset_to_pregame,
        &[0x19a947],
    ),
    site(
        0x19a9b4,
        0,
        99,
        0x1e0ba44ab3b63a93,
        group_player_is_valid,
        &[0x19a9d5, 0x19a9e1, 0x19a9f3],
    ),
    site(
        0x19aa17,
        0,
        142,
        0x7c0c8cfe4f01d61b,
        player_at_controller,
        &[0x19aa2d, 0x19aa59],
    ),
    site(
        0x19aaa5,
        0,
        105,
        0x56f60e047aeede69,
        squad_player_data,
        &[0x19aac4, 0x19aae2],
    ),
    site(
        0x19ab0e,
        0,
        105,
        0xbeab5ac8f035ab31,
        group_player_data,
        &[0x19ab2d, 0x19ab4b],
    ),
    site(
        0x19ab77,
        0,
        109,
        0x34065b419c08d6eb,
        player_is_local,
        &[0x19ab96, 0x19abb5],
    ),
    site(
        0x19abe4,
        0,
        111,
        0x145eae906926646f,
        player_is_leader,
        &[0x19ac03, 0x19ac24],
    ),
    site(
        0x19ac53,
        0,
        115,
        0x6b474ad1ed6f3275,
        leader_index,
        &[0x19ac6b, 0x19ac8c],
    ),
    site(
        0x19acc6,
        0,
        115,
        0x22af299a218b142e,
        player_is_in_squad,
        &[0x19acdd, 0x19acfb, 0x19ad20],
    ),
    site(
        0x19ad39,
        0,
        99,
        0xa2063ec0eaa67ebb,
        session_player_index,
        &[0x19ad55, 0x19ad7d],
    ),
    site(
        0x19ad9c,
        0,
        46,
        0x451789bfdfc81cc5,
        network_player_index,
        &[0x19adb1, 0x19adc0],
    ),
    site(
        0x19adca,
        0,
        44,
        0xac4b9e001707d949,
        squad_player_index,
        &[0x19adde, 0x19aded],
    ),
    site(
        0x19adf6,
        0,
        25,
        0x6cfa572cc7da135d,
        update_service_quality,
        &[0x19adff, 0x19ae0c],
    ),
    site(
        0x19b0e1,
        0,
        232,
        0x11936de189d72ea8,
        current_game_mode,
        &[0x19b0ed, 0x19b10b],
    ),
    site(
        0x19b304,
        0,
        223,
        0x4c3ee5c7755da39d,
        recent_players_update,
        &[0x19b315, 0x19b33b, 0x19b34e, 0x19b3ac],
    ),
    site(
        0x19b3e3,
        0,
        40,
        0xbac38282b5862c9c,
        local_players,
        &[0x19b403],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees outside this module that the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

/// Each with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 67] = [
    (0x58d70, 0),
    (0x59200, 8),
    (0x59230, 4),
    (0x59280, 0),
    (0x592d0, 0),
    (0x592f0, 0),
    (0x594a0, 0xc),
    (0x594f0, 0),
    (0x59570, 0),
    (0x59610, 0),
    (0x59670, 0),
    (0x596a0, 0),
    (0x596d0, 0),
    (0x597d0, 0),
    (0x5a680, 0),
    (0x63d00, 4),
    (0x63e00, 0),
    (0x63e90, 4),
    (0x64160, 0),
    (0x641a0, 0),
    (0x641f0, 0),
    (0x64260, 0),
    (0x642a0, 0),
    (0x642d0, 0),
    (0x643a0, 0),
    (0x643f0, 0),
    (0x645d0, 4),
    (0x647a0, 0),
    (0x64870, 0),
    (0x64900, 0xc),
    (0x64970, 0xc),
    (0x649c0, 0),
    (0x64a60, 0),
    (0x64ab0, 0),
    (0x64bc0, 4),
    (0x64c40, 0),
    (0x656e0, 0x18),
    (0x687e0, 0),
    (0x7f0d0, 4),
    (0x805d0, 0),
    (0xb3570, 4),
    (0xb35a0, 0),
    (0xb35d0, 0),
    (0xb35e0, 0),
    (0x120e70, 4),
    (0x121040, 0),
    (0x138800, 0),
    (0x13fac0, 0),
    (0x13fb70, 0),
    (0x148d42, 0),
    (0x190262, 0),
    (0x1910d9, 0),
    (0x192e60, 0),
    (0x193470, 0),
    (0x193490, 0),
    (0x1934b0, 0),
    (0x19a2ce, 4),
    (0x19a6f2, 4),
    (0x19a728, 4),
    (0x19a76d, 0),
    (0x19a951, 0),
    (0x19b527, 0x18),
    (0x19c270, 8),
    (0x19c580, 0),
    (0x19c670, 0),
    (0x19d220, 8),
    (0x24f9d4, 0),
];

/// Whether the available-squads list is open.
const SQUADS: u32 = 0x4e_e4c4;
/// The byte the squad bodies gate on before asking for the session.
const SIGNED_IN_STATE: u32 = 0x4d_8ba0;
/// The sessions' rows, and one row's size.
const SESSIONS: u32 = 0x54_e8e0;
const SESSION: u32 = 0xc70;
/// One player record's size.
const PLAYER: u32 = 0x13c;
/// Whether a session is noted: then its id at `+1` and `+5`, its number at
/// `+0xb`.
const NOTED: u32 = 0x4e_e4c5;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

// Startup, the squad browser and the game mode the interface is showing.

fn networking_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_987f {
        push(cpu, mem, cpu.edi)?;
        return mem.call(cpu, 0x5_9280, 0x19_9885);
    }
    push(cpu, mem, 8)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.edi = SQUADS;
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(direction(cpu));
        cpu.ecx -= 1;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn active_mode(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_989d => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            or_minus_one(cpu, mem, local(cpu, -8))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x6_4c40, 0x19_98ae)
        }
        0x19_98ae => {
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x6_49c0, 0x19_98b5)
        }
        0x19_98b5 => {
            cpu.edi = cpu.eax;
            for offset in [-0xc, -4] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            mem.call(cpu, 0x19_a84e, 0x19_98c4)
        }
        0x19_98c4 => {
            if zero8(cpu, cpu.eax) {
                or_minus_one(cpu, mem, local(cpu, -4))?;
            }
            if (logic(cpu, cpu.esi) as i32) < 0 {
                return unknown_mode(cpu, mem);
            }
            cmp(cpu, cpu.esi, 1);
            if cpu.esi as i32 <= 1 {
                return offline_mode(cpu, mem);
            }
            cmp(cpu, cpu.esi, 2);
            if cpu.esi != 2 {
                return unknown_mode(cpu, mem);
            }
            mem.call(cpu, 0x6_4160, 0x19_98df)
        }
        _ => {
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = dec(cpu, cpu.eax);
                return if cpu.eax == 0 {
                    mode(cpu, mem, 6)
                } else {
                    unknown_mode(cpu, mem)
                };
            }
            if has_map(cpu, mem)? {
                return mode(cpu, mem, 4);
            }
            if !large_map(cpu, mem)? {
                return unknown_mode(cpu, mem);
            }
            mode(cpu, mem, 5)
        }
    }
}

fn offline_mode(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if has_map(cpu, mem)? {
        cpu.esi = neg(cpu, cpu.esi);
        cpu.esi = borrow(cpu);
        cpu.esi = logic(cpu, cpu.esi & 2);
        cpu.eax = cpu.esi;
        return mode_end(cpu, mem);
    }
    if !large_map(cpu, mem)? {
        return unknown_mode(cpu, mem);
    }
    cpu.eax = logic(cpu, 0);
    logic(cpu, cpu.esi);
    cpu.eax = set_low(cpu.eax, u8::from(cpu.esi != 0));
    cpu.eax = cpu.eax.wrapping_mul(2).wrapping_add(1);
    mode_end(cpu, mem)
}

/// `cmp dword [ebp-4], -1`.
fn has_map(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let map = mem.u32(local(cpu, -4))?;
    cmp(cpu, map, u32::MAX);
    Ok(map != u32::MAX)
}

/// The map record EDI names counts players in one of the two large ranges.
fn large_map(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    if logic(cpu, cpu.edi) == 0 {
        return Ok(false);
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x44))?;
    let count = logic(cpu, cpu.eax) as i32;
    if count <= 0 {
        return Ok(false);
    }
    cmp(cpu, cpu.eax, 4);
    if count <= 4 {
        return Ok(true);
    }
    cmp(cpu, cpu.eax, 6);
    if count <= 6 {
        return Ok(false);
    }
    cmp(cpu, cpu.eax, 9);
    Ok(count <= 9)
}

fn mode(cpu: &mut CpuAbi, mem: &mut Guest, value: u32) -> Outcome {
    constant(cpu, mem, value)?;
    mode_end(cpu, mem)
}

fn unknown_mode(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, -8))?;
    mode_end(cpu, mem)
}

fn mode_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn mode_is_custom(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9967 {
        return mem.call(cpu, 0x19_989d, 0x19_996c);
    }
    let found = matches!(cpu.eax, 1 | 3 | 5);
    answer_flag(cpu, found);
    mem.ret(cpu, 0)
}

fn mode_is_matchmaking(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9971 {
        return mem.call(cpu, 0x19_989d, 0x19_9976);
    }
    cmp(cpu, cpu.eax, 6);
    cpu.eax = cpu.eax.wrapping_sub(6);
    is_zero(cpu);
    mem.ret(cpu, 0)
}

/// EAX a game mode.
fn this_mode_is_coop(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let found = matches!(cpu.eax, 0 | 2 | 4);
    answer_flag(cpu, found);
    mem.ret(cpu, 0)
}

fn mode_is_coop(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9994 {
        return mem.call(cpu, 0x19_989d, 0x19_9999);
    }
    Ok(TransferAbi::jump(0x19_997f))
}

fn this_mode_is_splitscreen(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    cpu.eax = inc(cpu, cpu.eax);
    let mode = stack(cpu, mem, 4)?;
    cmp(cpu, mode, 0);
    if mode != 0 {
        cmp(cpu, mode, cpu.eax);
        if mode != cpu.eax {
            cpu.eax = logic(cpu, 0);
        }
    }
    mem.ret(cpu, 4)
}

fn this_mode_is_system_link(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let found = matches!(stack(cpu, mem, 4)?, 2 | 3);
    answer_flag(cpu, found);
    mem.ret(cpu, 4)
}

/// Asks for the active mode, then hands it to `test`.
fn ask_mode_about(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, asked, tested, test]: [u32; 4],
) -> Outcome {
    if pc == entry {
        return mem.call(cpu, 0x19_989d, asked);
    }
    if pc == asked {
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, test, tested);
    }
    mem.ret(cpu, 0)
}

fn mode_is_splitscreen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    ask_mode_about(pc, cpu, mem, [0x19_99b3, 0x19_99b8, 0x19_99be, 0x19_999e])
}

fn mode_is_system_link(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    ask_mode_about(pc, cpu, mem, [0x19_99d7, 0x19_99dc, 0x19_99e2, 0x19_99bf])
}

fn mode_is_xbox_live(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_99f9 {
        return mem.call(cpu, 0x19_989d, 0x19_99fe);
    }
    let found = matches!(cpu.eax, 4..=6);
    answer_flag(cpu, found);
    mem.ret(cpu, 0)
}

fn reset_game_settings(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9a57 => {
            for at in [0x54_e7bc, 0x54_e7c0, 0x54_e7c4] {
                or_minus_one(cpu, mem, at)?;
            }
            clear(cpu, mem, 0x54_e7c8)?;
            mem.set_u8(0x54_e7b8, 0)?;
            return mem.call(cpu, 0x5_92f0, 0x19_9a7f);
        }
        0x19_9a7f => {
            if !zero8(cpu, cpu.eax) {
                push(cpu, mem, 0)?;
                return mem.call(cpu, 0x19_a728, 0x19_9a8a);
            }
        }
        _ => {}
    }
    cpu.eax = logic(cpu, u32::MAX);
    Ok(TransferAbi::jump(0x19_a0af))
}

fn initialize_coop_settings(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9a92 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            cpu.edi = inc(cpu, cpu.edi);
            mem.set_u32(0x54_e7c0, cpu.edi)?;
            mem.call(cpu, 0x19_c670, 0x19_9aa1)
        }
        0x19_9aa1 => {
            if logic(cpu, cpu.eax) == 0 {
                return coop_end(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x19_10d9, 0x19_9aab)
        }
        0x19_9aab => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, 0x69);
            if (cpu.esi as i32) < 0x69 {
                push(cpu, mem, 0x69)?;
                cpu.esi = pop(cpu, mem)?;
            }
            coop_level(cpu, mem, 0x19_9abc)
        }
        0x19_9abc => {
            if logic(cpu, cpu.eax) == 0 {
                push(cpu, mem, 0x69)?;
                cpu.esi = pop(cpu, mem)?;
            }
            coop_level(cpu, mem, 0x19_9aca)
        }
        0x19_9aca => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                cpu.esi = pop(cpu, mem)?;
                return coop_end(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            mem.set_u32(0x54_e7c4, cpu.eax)?;
            cpu.eax = mem.u32(0x54_e7c8)?;
            mem.call(cpu, 0x14_8d42, 0x19_9ae2)
        }
        0x19_9ae2 => {
            mem.set_u8(0x54_e7cc, 0)?;
            mem.call(cpu, 0x5_92f0, 0x19_9aee)
        }
        0x19_9aee => {
            if zero8(cpu, cpu.eax) {
                cpu.esi = pop(cpu, mem)?;
                return coop_end(cpu, mem);
            }
            cpu.esi = mem.u32(cpu.esi.wrapping_add(4))?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x19_a6f2, 0x19_9afb)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = set_word(cpu.eax, cpu.edi as u16);
            cpu.edi = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x19_a76d))
        }
    }
}

fn coop_level(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, 0x19_c270, resume)
}

fn coop_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn squads_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9b33 {
        push(cpu, mem, 0x20)?;
        cpu.edx = 0x47_d92c;
        return mem.call(cpu, 0xb_3570, 0x19_9b3f);
    }
    mem.set_u8(SQUADS, cpu.eax as u8)?;
    mem.ret(cpu, 0)
}

/// `cmp byte [squads open], 0`.
fn squads_open(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let open = mem.u8(SQUADS)?;
    cmp8(cpu, open.into(), 0);
    Ok(open != 0)
}

fn squads_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9b45 {
        if squads_open(cpu, mem)? {
            return mem.call(cpu, 0xb_35a0, 0x19_9b53);
        }
    } else {
        mem.set_u8(SQUADS, 0)?;
    }
    mem.ret(cpu, 0)
}

fn squads_set_active(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if squads_open(cpu, mem)? {
        return Ok(TransferAbi::jump(0xb_35d0));
    }
    mem.ret(cpu, 0)
}

/// EAX the squad before the first to look at.
fn squads_iterate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9b6a {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = logic(cpu, u32::MAX);
        if squads_open(cpu, mem)? {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = inc(cpu, cpu.eax);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.esi = neg(cpu, cpu.esi);
            cpu.esi = borrow(cpu);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(0x4d_8f14)?;
            cpu.esi = logic(cpu, cpu.esi & cpu.eax);
            return next_squad(cpu, mem);
        }
    } else {
        if logic(cpu, cpu.eax) == 0 {
            cpu.esi = inc(cpu, cpu.esi);
            return next_squad(cpu, mem);
        }
        cpu.ebx = cpu.esi;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn next_squad(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.esi, cpu.edi);
    if (cpu.esi as i32) < cpu.edi as i32 {
        cpu.ecx = cpu.esi;
        return mem.call(cpu, 0xb_35e0, 0x19_9b92);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn squad_exists(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9ba5 {
        answer_false(cpu, mem)?;
        let open = mem.u8(SQUADS)?;
        cmp8(cpu, open.into(), cpu.ebx);
        if open != cpu.ebx as u8 {
            return mem.call(cpu, 0xb_35e0, 0x19_9bb5);
        }
    } else if logic(cpu, cpu.eax) != 0 {
        count_bl(cpu);
    }
    answer_bl(cpu, mem, 0)
}

fn squad_status(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9bbf {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        if squads_open(cpu, mem)? {
            return mem.call(cpu, 0xb_35e0, 0x19_9bd0);
        }
    } else if logic(cpu, cpu.eax) != 0 {
        let players = read_word(mem, cpu.eax.wrapping_add(0x12c))?;
        cpu.ecx = set_word(cpu.ecx, players);
        cpu.eax = add(cpu, cpu.eax, 0x70);
        zero16(cpu, players);
        if players as i16 >= 0 {
            sub_flags(cpu, players.into(), 0x10, 16);
            if players as i16 <= 0x10 {
                cpu.esi = cpu.eax;
            }
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX a name or null, `[esp+4]` what the second name is built from.
fn set_squad_name(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9bef => {
            frame(cpu, mem)?;
            reserve(cpu, 0x60);
            cpu.eax = logic(cpu, 0);
            let ready = mem.u8(SIGNED_IN_STATE)?;
            cmp8(cpu, ready.into(), 0);
            if ready == 0 {
                leave(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cmp(cpu, cpu.ecx, cpu.eax);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = local(cpu, -0x20);
            if cpu.ecx != cpu.eax {
                push(cpu, mem, 0x10)?;
                cpu.esi = pop(cpu, mem)?;
                return mem.call(cpu, 0x13_fac0, 0x19_9c10);
            }
            push(cpu, mem, 0x43_e5e1)?;
            push(cpu, mem, 0x45_44fc)?;
            push(cpu, mem, 0x10)?;
            cpu.esi = pop(cpu, mem)?;
            mem.call(cpu, 0x13_fb70, 0x19_9c24)
        }
        0x19_9c10 => second_name(cpu, mem),
        0x19_9c24 => {
            cpu.ecx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            second_name(cpu, mem)
        }
        0x19_9c34 => {
            cpu.eax = cpu.edi;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x20);
            mem.call(cpu, 0x6_45d0, 0x19_9c3f)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.eax = set_low(cpu.eax, 1);
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn second_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(local(cpu, 8))?;
    push(cpu, mem, 0x20)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = local(cpu, -0x60);
    mem.call(cpu, 0x13_fac0, 0x19_9c34)
}

/// Lists the signed-in controllers at `[ebp-0x30]` from the slot ESI names,
/// then runs `done`.
fn next_controller(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x6_47a0, resume)
}

/// Whether there is another slot to ask about.
fn counted_controller(cpu: &mut CpuAbi) -> bool {
    if !zero8(cpu, cpu.eax) {
        cpu.edi = inc(cpu, cpu.edi);
        cpu.edx = add(cpu, cpu.edx, 0xc);
    }
    cpu.esi = inc(cpu, cpu.esi);
    cmp(cpu, cpu.esi, 4);
    (cpu.esi as i32) < 4
}

fn join_available_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9c47 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x30);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x5_9280, 0x19_9c55)
        }
        0x19_9c55 => {
            cpu.ecx = mem.u32(local(cpu, 8))?;
            mem.call(cpu, 0x19_9bbf, 0x19_9c5d)
        }
        0x19_9c5d => {
            cpu.edi = logic(cpu, 0);
            cpu.ebx = cpu.eax;
            cpu.esi = logic(cpu, 0);
            cpu.edx = local(cpu, -0x30);
            next_controller(cpu, mem, 0x19_9c6d)
        }
        0x19_9c6d => {
            if counted_controller(cpu) {
                return next_controller(cpu, mem, 0x19_9c6d);
            }
            cpu.eax = local(cpu, -0x30);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.edi;
            cpu.edx = cpu.ebx;
            mem.call(cpu, 0x5_9230, 0x19_9c88)
        }
        0x19_9c88 => mem.call(cpu, 0x24_f9d4, 0x19_9c8d),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn join_friend_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9c94 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x30);
            mem.call(cpu, 0x19_b3e3, 0x19_9c9f)
        }
        0x19_9c9f => {
            if logic(cpu, cpu.eax) as i32 > 0 {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                cpu.edi = logic(cpu, 0);
                return mem.call(cpu, 0x5_9280, 0x19_9cac);
            }
            cpu.ecx = mem.u32(local(cpu, 0xc))?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, 0)?;
            cpu.eax = inc(cpu, cpu.eax);
            push(cpu, mem, 0)?;
            cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
            for value in [cpu.eax, 4, 0x44, 1] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x19_b527, 0x19_9cf8)
        }
        0x19_9cac => {
            cpu.esi = logic(cpu, 0);
            cpu.edx = local(cpu, -0x30);
            next_controller(cpu, mem, 0x19_9cb8)
        }
        0x19_9cb8 => {
            if counted_controller(cpu) {
                return next_controller(cpu, mem, 0x19_9cb8);
            }
            let argument = mem.u32(local(cpu, 0x10))?;
            push(cpu, mem, argument)?;
            cpu.edx = mem.u32(local(cpu, 8))?;
            cpu.eax = local(cpu, -0x30);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.edi;
            mem.call(cpu, 0x5_9200, 0x19_9cd7)
        }
        0x19_9cd7 => mem.call(cpu, 0x24_f9d4, 0x19_9cdc),
        0x19_9cdc => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

// Results and progress, mapped to the screens' numbering.

fn join_squad_result(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const RESULTS: [u32; 17] = [
        0, 2, 3, 4, 5, 5, 6, 7, 8, 9, 0xb, 9, 0xa, 0xa, 0xb, 0xb, 0xb,
    ];
    cpu.eax = mem.u32(0x52_74fc)?;
    cmp(cpu, cpu.eax, 0x10);
    let result = RESULTS.get(cpu.eax as usize).copied().unwrap_or(0xb);
    number(cpu, mem, result)?;
    mem.ret(cpu, 0)
}

fn matchmaking_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9d7c => mem.call(cpu, 0x5_94f0, 0x19_9d81),
        0x19_9d81 => {
            for step in 1..=4 {
                cpu.eax = dec(cpu, cpu.eax);
                match (step, cpu.eax == 0) {
                    (1, true) => {
                        cpu.eax = logic(cpu, 0);
                        cpu.eax = inc(cpu, cpu.eax);
                        return mem.ret(cpu, 0);
                    }
                    (2, true) => {
                        constant(cpu, mem, 8)?;
                        return mem.ret(cpu, 0);
                    }
                    (3, true) => return mem.call(cpu, 0x5_9570, 0x19_9d96),
                    (4, true) => {
                        constant(cpu, mem, 2)?;
                        return mem.ret(cpu, 0);
                    }
                    _ => {}
                }
            }
            cpu.eax = logic(cpu, 0);
            mem.ret(cpu, 0)
        }
        _ => {
            cmp(cpu, cpu.eax, 0);
            if cpu.eax != 0 {
                for value in 3..=7 {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        constant(cpu, mem, value)?;
                        return mem.ret(cpu, 0);
                    }
                }
            }
            cpu.eax = logic(cpu, 0);
            mem.ret(cpu, 0)
        }
    }
}

fn matchmaking_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9dc9 => {
            answer_false(cpu, mem)?;
            return mem.call(cpu, 0x19_9d7c, 0x19_9dd1);
        }
        0x19_9dd1 => {
            cmp(cpu, cpu.eax, 4);
            if cpu.eax != 4 {
                return mem.call(cpu, 0x19_9d7c, 0x19_9ddb);
            }
            return player_info(cpu, mem);
        }
        0x19_9ddb => {
            cmp(cpu, cpu.eax, 6);
            if cpu.eax == 6 {
                return player_info(cpu, mem);
            }
        }
        _ => cpu.ebx = set_low(cpu.ebx, cpu.eax as u8),
    }
    answer_bl(cpu, mem, 0xc)
}

fn player_info(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    for _ in 0..3 {
        let argument = stack(cpu, mem, 0x10)?;
        push(cpu, mem, argument)?;
    }
    mem.call(cpu, 0x5_94a0, 0x19_9df1)
}

fn can_play_in_hopper(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9e6d {
        let hopper = stack(cpu, mem, 4)?;
        push(cpu, mem, hopper)?;
        return mem.call(cpu, 0x6_3e90, 0x19_9e76);
    }
    is_zero(cpu);
    mem.ret(cpu, 4)
}

fn set_setup_changing(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9e7e => {
            frame(cpu, mem)?;
            answer_false(cpu, mem)?;
            return mem.call(cpu, 0x6_42d0, 0x19_9e89);
        }
        0x19_9e89 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, 8))?);
                push(cpu, mem, cpu.esi)?;
                cpu.esi = local(cpu, 0xb);
                mem.set_u8(local(cpu, 0xb), cpu.eax as u8)?;
                return mem.call(cpu, 0x6_42a0, 0x19_9e9c);
            }
        }
        _ => {
            let changed = !zero8(cpu, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            if changed {
                count_bl(cpu);
            }
        }
    }
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn setup_changing(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_9eaa {
        answer_false(cpu, mem)?;
        return mem.call(cpu, 0x6_42d0, 0x19_9eb2);
    }
    if logic(cpu, cpu.eax) != 0 {
        cpu.ebx = set_low(cpu.ebx, mem.u8(cpu.eax)?);
    }
    answer_bl(cpu, mem, 0)
}

// Squad and group membership.

/// Asks for a session's membership: ESI becomes its player count, or stays 0.
struct Membership {
    entry: u32,
    session: u32,
    asked: u32,
    checked: u32,
    found: u32,
}

impl Membership {
    fn begin(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.edx = local(cpu, -4);
        mem.set_u32(local(cpu, -4), cpu.esi)?;
        mem.call(cpu, self.session, self.asked)
    }

    /// Runs the step at `pc`; `None` once ESI is settled.
    fn step(
        &self,
        pc: u32,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<Option<TransferAbi>, GuestFault> {
        if pc == self.asked {
            if zero8(cpu, cpu.eax) {
                return Ok(None);
            }
            cpu.eax = mem.u32(local(cpu, -4))?;
            return mem.call(cpu, 0x5_8d70, self.checked).map(Some);
        }
        if pc == self.checked {
            if zero8(cpu, cpu.eax) {
                return Ok(None);
            }
            cpu.ecx = mem.u32(local(cpu, -4))?;
            cpu.edx = local(cpu, -4);
            cpu.eax = local(cpu, -8);
            return mem.call(cpu, 0x5_a680, self.found).map(Some);
        }
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x10cc))?;
        Ok(None)
    }

    fn run(
        &self,
        pc: u32,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<Option<TransferAbi>, GuestFault> {
        if pc != self.entry {
            return self.step(pc, cpu, mem);
        }
        frame(cpu, mem)?;
        for value in [cpu.ecx, cpu.ecx, cpu.esi] {
            push(cpu, mem, value)?;
        }
        cpu.esi = logic(cpu, 0);
        self.begin(cpu, mem).map(Some)
    }

    fn count(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        if let Some(transfer) = self.run(pc, cpu, mem)? {
            return Ok(transfer);
        }
        cpu.eax = cpu.esi;
        cpu.esi = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 0)
    }
}

fn squad_player_count(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    Membership {
        entry: 0x19_9ebc,
        session: 0x5_9670,
        asked: 0x19_9ecf,
        checked: 0x19_9edb,
        found: 0x19_9eed,
    }
    .count(pc, cpu, mem)
}

fn group_player_count(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    Membership {
        entry: 0x19_9ef8,
        session: 0x5_96a0,
        asked: 0x19_9f0b,
        checked: 0x19_9f17,
        found: 0x19_9f29,
    }
    .count(pc, cpu, mem)
}

fn open_player_slots(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let members = Membership {
        entry: 0x19_9fd6,
        session: 0x5_9670,
        asked: 0x19_9fe9,
        checked: 0x19_9ff5,
        found: 0x19_a007,
    };
    if let Some(transfer) = members.run(pc, cpu, mem)? {
        return Ok(transfer);
    }
    constant(cpu, mem, 0x10)?;
    cmp(cpu, cpu.eax, cpu.esi);
    cpu.eax = cpu.eax.wrapping_sub(cpu.esi);
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `mov eax, 1; shl eax, cl; test [at], eax`.
fn member_present(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<bool, GuestFault> {
    cpu.eax = logic(cpu, 0);
    cpu.eax = inc(cpu, cpu.eax);
    cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
    let present = mem.u32(at)?;
    Ok(logic(cpu, present & cpu.eax) != 0)
}

fn local_player_count(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_9f6d => {
            frame(cpu, mem)?;
            reserve(cpu, 0x10);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = logic(cpu, 0);
            cpu.edx = local(cpu, -8);
            mem.set_u32(local(cpu, -4), cpu.esi)?;
            mem.set_u32(local(cpu, -8), cpu.esi)?;
            return mem.call(cpu, 0x5_9670, 0x19_9f84);
        }
        0x19_9f84 => {
            if !zero8(cpu, cpu.eax) {
                cpu.edx = mem.u32(local(cpu, -8))?;
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.edi)?;
                for offset in [-8, -0xc] {
                    cpu.eax = local(cpu, offset);
                    push(cpu, mem, cpu.eax)?;
                }
                for _ in 0..4 {
                    push(cpu, mem, cpu.esi)?;
                }
                cpu.ebx = logic(cpu, 0);
                cpu.edi = local(cpu, -0x10);
                return mem.call(cpu, 0x6_56e0, 0x19_9fa3);
            }
        }
        _ => {
            let listed = !zero8(cpu, cpu.eax);
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            if listed {
                count_local_players(cpu, mem)?;
            }
        }
    }
    cpu.eax = mem.u32(local(cpu, -4))?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn count_local_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(local(cpu, -8))?;
    cpu.ecx = logic(cpu, 0);
    cpu.eax = add(cpu, cpu.eax, 0xc);
    loop {
        cpu.edx = logic(cpu, 0);
        cpu.edx = inc(cpu, cpu.edx);
        cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
        let present = mem.u32(local(cpu, -0xc))?;
        if logic(cpu, present & cpu.edx) != 0 {
            cpu.edx = mem.u32(cpu.eax)?;
            let machine = mem.u32(local(cpu, -0x10))?;
            cmp(cpu, cpu.edx, machine);
            if cpu.edx == machine {
                let at = local(cpu, -4);
                let count = mem.u32(at)?;
                mem.set_u32(at, count.wrapping_add(1))?;
                inc(cpu, count);
            }
        }
        cpu.ecx = inc(cpu, cpu.ecx);
        cpu.eax = add(cpu, cpu.eax, PLAYER);
        cmp(cpu, cpu.ecx, 0x10);
        if cpu.ecx as i32 >= 0x10 {
            return Ok(());
        }
    }
}

fn squad_is_joinable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let open = match pc {
        0x19_a015 => return mem.call(cpu, 0x6_3e00, 0x19_a01a),
        0x19_a01a => {
            if !zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x19_9fd6, 0x19_a023);
            }
            false
        }
        _ => logic(cpu, cpu.eax) as i32 > 0,
    };
    if open {
        cpu.eax = set_low(cpu.eax, 1);
    } else {
        cpu.eax = set_low(cpu.eax, 0);
        logic8(cpu, 0);
    }
    mem.ret(cpu, 0)
}

/// ESI the status string id's place, `[esp+4]` the progress' place.
fn simulation_status(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const KIND: [u8; 13] = [0, 1, 0, 2, 3, 4, 3, 3, 5, 2, 5, 4, 4];
    const STRINGS: [u32; 6] = [
        0x0f00_079f,
        0x1300_079e,
        0x0f00_07a1,
        0x1600_07a2,
        0x0f00_07a3,
        0x1200_07a0,
    ];
    if pc == 0x19_a02d {
        return mem.call(cpu, 0x6_87e0, 0x19_a032);
    }
    cpu.eax = dec(cpu, cpu.eax);
    cmp(cpu, cpu.eax, 0xc);
    let string = match KIND.get(cpu.eax as usize) {
        Some(&kind) => {
            cpu.eax = kind.into();
            STRINGS[usize::from(kind)]
        }
        None => 0x0f00_079d,
    };
    mem.set_u32(cpu.esi, string)?;
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.xmm[0] = [0; 16];
    mem.set_u32(cpu.eax, 0)?;
    mem.ret(cpu, 4)
}

/// EAX the hopper.
fn set_hopper(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a0af {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        return mem.call(cpu, 0x6_41a0, 0x19_a0b7);
    }
    if zero8(cpu, cpu.eax) {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(0x12_1040))
}

/// The current hopper, then its record. `[entry, asked, found, last]`.
fn current_hopper(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, asked, found]: [u32; 3],
) -> Result<Option<TransferAbi>, GuestFault> {
    if pc == entry {
        answer_false(cpu, mem)?;
        return mem.call(cpu, 0x6_41f0, asked).map(Some);
    }
    if pc == asked {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            return answer_bl(cpu, mem, 0).map(Some);
        }
        return mem.call(cpu, 0x19_2e60, found).map(Some);
    }
    Ok(None)
}

/// A current hopper whose property `test` answers.
fn hopper_property(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, asked, found, tested, test]: [u32; 5],
) -> Outcome {
    if let Some(transfer) = current_hopper(pc, cpu, mem, [entry, asked, found])? {
        return Ok(transfer);
    }
    if pc == found {
        if logic(cpu, cpu.eax) != 0 {
            return mem.call(cpu, test, tested);
        }
    } else {
        cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
    }
    answer_bl(cpu, mem, 0)
}

fn hopper_is_ranked(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x19_a0c5, 0x19_a0cd, 0x19_a0d7, 0x19_a0e0, 0x19_3470];
    hopper_property(pc, cpu, mem, steps)
}

fn hopper_is_unranked(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x19_a0e6, 0x19_a0ee, 0x19_a0f8, 0x19_a101, 0x19_3490];
    hopper_property(pc, cpu, mem, steps)
}

fn hopper_is_clan_based(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x19_a107, 0x19_a10f, 0x19_a119];
    if let Some(transfer) = current_hopper(pc, cpu, mem, steps)? {
        return Ok(transfer);
    }
    if logic(cpu, cpu.eax) != 0 {
        let kind = mem.u32(cpu.eax)?;
        cmp(cpu, kind, 5);
        cpu.ebx = set_low(cpu.ebx, u8::from(kind == 5));
    }
    answer_bl(cpu, mem, 0)
}

fn hopper_is_team_based(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x19_a127, 0x19_a12f, 0x19_a139, 0x19_a142, 0x19_34b0];
    hopper_property(pc, cpu, mem, steps)
}

fn join_permission(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a161 {
        return mem.call(cpu, 0x6_4260, 0x19_a166);
    }
    cmp(cpu, cpu.eax, 0);
    if cpu.eax == 0 {
        cpu.eax = logic(cpu, 0);
        return mem.ret(cpu, 0);
    }
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax == 0 {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
    } else {
        constant(cpu, mem, 2)?;
    }
    mem.ret(cpu, 0)
}

fn end_game(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a1bd => {
            answer_false(cpu, mem)?;
            return mem.call(cpu, 0x5_92f0, 0x19_a1c5);
        }
        0x19_a1c5 => {
            if !zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x6_43a0, 0x19_a1ce);
            }
        }
        _ => cpu.ebx = set_low(cpu.ebx, cpu.eax as u8),
    }
    answer_bl(cpu, mem, 0)
}

/// ESI the player.
fn boot_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a1d4 => {
            answer_false(cpu, mem)?;
            return mem.call(cpu, 0x19_a203, 0x19_a1dc);
        }
        0x19_a1dc => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = cpu.esi;
                return mem.call(cpu, 0x19_a951, 0x19_a1e7);
            }
        }
        0x19_a1e7 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = cpu.esi;
                return mem.call(cpu, 0x19_ab77, 0x19_a1f2);
            }
        }
        0x19_a1f2 => {
            if zero8(cpu, cpu.eax) {
                cpu.ecx = cpu.esi;
                return mem.call(cpu, 0x6_43f0, 0x19_a1fd);
            }
        }
        _ => cpu.ebx = set_low(cpu.ebx, cpu.eax as u8),
    }
    answer_bl(cpu, mem, 0)
}

fn booting_allowed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a203 => {
            answer_false(cpu, mem)?;
            let ready = mem.u8(SIGNED_IN_STATE)?;
            cmp8(cpu, ready.into(), cpu.ebx);
            if ready != cpu.ebx as u8 {
                return mem.call(cpu, 0x5_92f0, 0x19_a213);
            }
        }
        0x19_a213 => {
            if !zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x5_92d0, 0x19_a21c);
            }
        }
        0x19_a21c => {
            if logic(cpu, cpu.eax) == 0 {
                refuse_boot(cpu);
                return answer_bl(cpu, mem, 0);
            }
            cpu.ebx = logic(cpu, 0);
            cpu.ebx = inc(cpu, cpu.ebx);
            let state = cpu.eax as i32;
            cmp(cpu, cpu.eax, cpu.ebx);
            if state != 1 {
                cmp(cpu, cpu.eax, 2);
                if state == 2 {
                    refuse_boot(cpu);
                } else {
                    cmp(cpu, cpu.eax, 4);
                    if state > 4 {
                        cmp(cpu, cpu.eax, 7);
                        if state <= 7 {
                            refuse_boot(cpu);
                        } else {
                            cmp(cpu, cpu.eax, 8);
                            if state == 8 {
                                return mem.call(cpu, 0x19_a0c5, 0x19_a240);
                            }
                        }
                    }
                }
            }
        }
        _ => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            // `neg bl; sbb bl, bl; inc bl`: the flags of `neg` are overwritten.
            let carry = u32::from(cpu.ebx as u8 != 0);
            let borrowed = 0u8.wrapping_sub(carry as u8);
            sub_flags(cpu, 0, carry, 8);
            cpu.ebx = set_low(cpu.ebx, borrowed);
            let result = borrowed.wrapping_add(1);
            inc8_flags(cpu, borrowed);
            cpu.ebx = set_low(cpu.ebx, result);
        }
    }
    answer_bl(cpu, mem, 0)
}

fn refuse_boot(cpu: &mut CpuAbi) {
    cpu.ebx = set_low(cpu.ebx, 0);
    logic8(cpu, 0);
}

fn joining_allowed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a250 {
        cpu.eax = set_low(cpu.eax, 0);
        logic8(cpu, 0);
        let ready = mem.u8(SIGNED_IN_STATE)?;
        cmp8(cpu, ready.into(), 0);
        if ready != 0 {
            return mem.call(cpu, 0x5_92d0, 0x19_a25f);
        }
        return mem.ret(cpu, 0);
    }
    let state = cpu.eax as i32;
    let closed = {
        cmp(cpu, cpu.eax, 1);
        state > 1 && {
            cmp(cpu, cpu.eax, 2);
            state == 2 || {
                cmp(cpu, cpu.eax, 4);
                state > 4 && {
                    cmp(cpu, cpu.eax, 8);
                    state <= 8
                }
            }
        }
    };
    if closed {
        cpu.eax = set_low(cpu.eax, 0);
        logic8(cpu, 0);
    } else {
        cpu.eax = set_low(cpu.eax, 1);
    }
    mem.ret(cpu, 0)
}

fn session_game_mode(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// The jump table's blocks and the mode each returns.
    const MODES: [(u32, u32); 6] = [
        (0x19_a28f, 0),
        (0x19_a292, 7),
        (0x19_a296, 2),
        (0x19_a29a, 3),
        (0x19_a29e, 4),
        (0x19_a2a2, 6),
    ];
    if pc == 0x19_a279 {
        cpu.eax = logic(cpu, 0);
        let ready = mem.u8(SIGNED_IN_STATE)?;
        cmp8(cpu, ready.into(), 0);
        if ready != 0 {
            return mem.call(cpu, 0x5_92d0, 0x19_a288);
        }
        return mem.ret(cpu, 0);
    }
    // Unchecked, as retail is: the state indexes the table.
    let block = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(0x19_a2a6))?;
    match MODES.iter().find(|&&(at, _)| at == block) {
        Some(&(_, mode)) => {
            number(cpu, mem, mode)?;
            mem.ret(cpu, 0)
        }
        None => Ok(TransferAbi::jump(block)),
    }
}

/// ECX the status.
fn start_status_string(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    #[rustfmt::skip]
    const STRINGS: [u32; 26] = [
        0x0a00_01e3, 0x0b00_01e4, 0x0f00_0205, 0x0f00_0206, 0x0a00_0208,
        0x1100_0209, 0x1900_07bb, 0, 0, 0x2400_01ef,
        0, 0x0c00_01f2, 0x0e00_01f3, 0x2100_01f4, 0x2100_01f4,
        0x2300_01f5, 0x0f00_01f7, 0x0f00_01f8, 0x1400_01f9, 0x1900_01fa,
        0x1600_01fb, 0x0f00_01fc, 0x1c00_01f6, 0, 0x0f00_0206,
        0x1a00_0207,
    ];
    cpu.eax = logic(cpu, 0);
    cmp(cpu, cpu.ecx, 0x19);
    if let Some(&string) = STRINGS.get(cpu.ecx as usize)
        && string != 0
    {
        cpu.eax = string;
    }
    mem.ret(cpu, 0)
}

/// `[esp+4]` a matchmaking result: its start status, through a table built
/// on the stack.
fn start_status_from_hopper(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp.wrapping_sub(0x74);
    reserve(cpu, 0x84);
    for value in [cpu.ebx, cpu.esi, cpu.edi] {
        push(cpu, mem, value)?;
    }
    constant(cpu, mem, 9)?;
    push(cpu, mem, 0xb)?;
    cpu.ebx = pop(cpu, mem)?;
    clear(cpu, mem, local(cpu, 0x70))?;
    clear(cpu, mem, local(cpu, -0x10))?;
    for (value, register) in [(0xc, 0), (0xd, 1), (0xe, 2), (0xf, 3)] {
        push(cpu, mem, value)?;
        let popped = pop(cpu, mem)?;
        match register {
            0 => cpu.edi = popped,
            1 => cpu.esi = popped,
            2 => cpu.edx = popped,
            _ => cpu.ecx = popped,
        }
    }
    for offset in [4, 0x50] {
        mem.set_u32(local(cpu, offset), cpu.edi)?;
    }
    cpu.edi = pop(cpu, mem)?;
    for offset in [0xc, 0x58] {
        mem.set_u32(local(cpu, offset), cpu.esi)?;
    }
    cpu.esi = pop(cpu, mem)?;
    let table = [
        (-0xc, cpu.eax),
        (-4, cpu.ebx),
        (0x38, cpu.eax),
        (0x48, cpu.ebx),
        (-8, 1),
        (0, 2),
        (8, 3),
        (0x10, 4),
        (0x14, cpu.edx),
        (0x18, 5),
        (0x1c, cpu.ecx),
        (0x20, 6),
        (0x24, 0x10),
        (0x28, 7),
        (0x2c, 0x11),
        (0x30, 8),
        (0x34, 0x12),
        (0x3c, 0x13),
        (0x40, 0xa),
        (0x44, 0x14),
        (0x4c, 0x15),
        (0x54, 0x16),
        (0x5c, 0x17),
        (0x60, cpu.edx),
        (0x64, 0x18),
        (0x68, cpu.ecx),
        (0x6c, 0x19),
    ];
    for (offset, value) in table {
        mem.set_u32(local(cpu, offset), value)?;
    }
    cpu.eax = logic(cpu, 0);
    cpu.ebx = pop(cpu, mem)?;
    let found = loop {
        let at = local(cpu, -0x10).wrapping_add(cpu.eax.wrapping_mul(8));
        cpu.ecx = mem.u32(at)?;
        let wanted = mem.u32(local(cpu, 0x7c))?;
        cmp(cpu, cpu.ecx, wanted);
        if cpu.ecx == wanted {
            break true;
        }
        cpu.eax = inc(cpu, cpu.eax);
        cmp(cpu, cpu.eax, 0x10);
        if cpu.eax >= 0x10 {
            break false;
        }
    };
    let at = if found {
        local(cpu, -0xc).wrapping_add(cpu.eax.wrapping_mul(8))
    } else {
        local(cpu, 0x70)
    };
    cpu.eax = mem.u32(at)?;
    cpu.ebp = add(cpu, cpu.ebp, 0x74);
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX the squad's session, `[esp+4]` seconds.
fn start_countdown(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a78e => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            cpu.esi = cpu.eax;
            return mem.call(cpu, 0x19_a2ce, 0x19_a79a);
        }
        0x19_a79a => {
            cpu.esi = imul(cpu, cpu.esi, SESSION);
            cpu.esi = mem.u32(cpu.esi.wrapping_add(SESSIONS + 4))?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                cmp(cpu, cpu.eax, 9);
                if cpu.eax == 9 {
                    return mem.call(cpu, 0x5_92f0, 0x19_a7b5);
                }
                cmp(cpu, cpu.eax, 0xa);
                if cpu.eax == 0xa {
                    return mem.call(cpu, 0x19_a8d0, 0x19_a7ca);
                }
            }
        }
        0x19_a7b5 => {
            if !zero8(cpu, cpu.eax) {
                push(cpu, mem, cpu.ebx)?;
                let seconds = stack(cpu, mem, 0x10)?;
                push(cpu, mem, seconds)?;
                return set_countdown(cpu, mem);
            }
        }
        0x19_a7ca => {
            let seconds = stack(cpu, mem, 0x10)?;
            cmp(cpu, cpu.eax, seconds);
            if cpu.eax as i32 > seconds as i32 {
                push(cpu, mem, cpu.ebx)?;
                cpu.eax = dec(cpu, cpu.eax);
                push(cpu, mem, cpu.eax)?;
                return set_countdown(cpu, mem);
            }
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                cpu.ebx = set_low(cpu.ebx, 1);
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    answer_bl(cpu, mem, 8)
}

fn set_countdown(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = cpu.esi;
    push(cpu, mem, 1)?;
    mem.call(cpu, 0x6_4900, 0x19_a7dc)
}

/// EAX the squad's session, `[esp+4]` passed on.
fn stop_countdown(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a7e9 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = imul(cpu, cpu.eax, SESSION);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.eax.wrapping_add(SESSIONS + 4))?;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic8(cpu, 0);
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                return mem.call(cpu, 0x6_4a60, 0x19_a807);
            }
        }
        0x19_a807 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                push(cpu, mem, cpu.edi)?;
                cpu.edi = logic(cpu, 0);
                return mem.call(cpu, 0x5_92f0, 0x19_a814);
            }
        }
        0x19_a814 => {
            if zero8(cpu, cpu.eax) {
                push(cpu, mem, 0)?;
                return mem.call(cpu, 0x19_a2ce, 0x19_a825);
            }
            mem.set_u8(local(cpu, -4), 0)?;
            return cancel_countdown(cpu, mem);
        }
        0x19_a825 => {
            cmp(cpu, cpu.eax, 0xa);
            if cpu.eax == 0xa {
                cpu.edi = logic(cpu, 0);
                mem.set_u8(local(cpu, -4), 1)?;
                cpu.edi = inc(cpu, cpu.edi);
                return cancel_countdown(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                cpu.ebx = set_low(cpu.ebx, 1);
            }
            cpu.edi = pop(cpu, mem)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn cancel_countdown(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    let argument = mem.u32(local(cpu, 8))?;
    push(cpu, mem, argument)?;
    cpu.edx = cpu.esi;
    let flag = mem.u32(local(cpu, -4))?;
    push(cpu, mem, flag)?;
    mem.call(cpu, 0x6_4900, 0x19_a83f)
}

fn settings_map(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a84e {
        frame(cpu, mem)?;
        cpu.eax = local(cpu, 0xc);
        push(cpu, mem, cpu.eax)?;
        for offset in [0xc, 8] {
            let argument = mem.u32(local(cpu, offset))?;
            push(cpu, mem, argument)?;
        }
        return mem.call(cpu, 0x6_4970, 0x19_a860);
    }
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn restore_preferred_map(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a864 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x130);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(0x51_098c)?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                push(cpu, mem, u32::MAX)?;
                return mem.call(cpu, 0x19_a6f2, 0x19_a880);
            }
            mem.call(cpu, 0x19_c580, 0x19_a889)
        }
        0x19_a880 => {
            if zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x19_c580, 0x19_a889);
            }
            settings_read(cpu, mem)
        }
        0x19_a889 => {
            push(cpu, mem, u32::MAX)?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x19_a6f2, 0x19_a892)
        }
        0x19_a892 => settings_read(cpu, mem),
        0x19_a89e => {
            cmp(cpu, cpu.eax, u32::MAX);
            let read = cpu.eax != u32::MAX;
            cpu.esi = pop(cpu, mem)?;
            if read {
                return with_settings(cpu, mem, 0x19_a728, 0x19_a8b0);
            }
            default_settings(cpu, mem)
        }
        0x19_a8b0 => {
            if zero8(cpu, cpu.eax) {
                return default_settings(cpu, mem);
            }
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
        0x19_a8c2 => with_settings(cpu, mem, 0x19_a728, 0x19_a8ce),
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Calls `target` with the settings buffer on the stack.
fn with_settings(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Outcome {
    cpu.eax = local(cpu, -0x130);
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, target, resume)
}

fn settings_read(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    with_settings(cpu, mem, 0x12_0e70, 0x19_a89e)
}

fn default_settings(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 0)?;
    with_settings(cpu, mem, 0x19_d220, 0x19_a8c2)
}

fn countdown_timer(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a8d0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = logic(cpu, 0);
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, 0x19_a2ce, 0x19_a8d9);
        }
        0x19_a8d9 => {
            cmp(cpu, cpu.eax, 0xa);
            if cpu.eax == 0xa {
                return mem.call(cpu, 0x6_4a60, 0x19_a8e3);
            }
        }
        _ => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) as i32 <= 0 {
                cpu.esi = logic(cpu, 0);
            }
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn countdown_is_delayed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a8ef {
        answer_false(cpu, mem)?;
        return mem.call(cpu, 0x6_4ab0, 0x19_a8f7);
    }
    cmp(cpu, cpu.eax, 2);
    if cpu.eax == 2 {
        count_bl(cpu);
    }
    answer_bl(cpu, mem, 0)
}

fn in_or_after_countdown(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a902 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = logic(cpu, 0);
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, 0x19_a2ce, 0x19_a90c);
        }
        0x19_a90c => {
            cpu.edx = set_low(cpu.edx, 0);
            logic8(cpu, 0);
            let ready = mem.u8(SIGNED_IN_STATE)?;
            cmp8(cpu, ready.into(), 0);
            cpu.edi = cpu.eax;
            if ready != 0 {
                return mem.call(cpu, 0x5_92d0, 0x19_a91d);
            }
        }
        _ => cpu.esi = cpu.eax,
    }
    cmp(cpu, cpu.edi, 0xa);
    let started = cpu.edi == 0xa || {
        cmp(cpu, cpu.esi, 3);
        cpu.esi == 3 || {
            cmp(cpu, cpu.esi, 2);
            cpu.esi == 2
        }
    };
    if started {
        cpu.edx = set_low(cpu.edx, 1);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = set_low(cpu.eax, cpu.edx as u8);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn class_is_xbox_live(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a935 {
        return mem.call(cpu, 0x6_4c40, 0x19_a93a);
    }
    cpu.eax = dec(cpu, cpu.eax);
    cpu.eax = dec(cpu, cpu.eax);
    is_zero(cpu);
    mem.ret(cpu, 0)
}

fn reset_to_pregame(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_a942 {
        return mem.call(cpu, 0x5_92f0, 0x19_a947);
    }
    if zero8(cpu, cpu.eax) {
        return mem.ret(cpu, 0);
    }
    Ok(TransferAbi::jump(0x5_9610))
}

/// EAX a player datum.
fn group_player_is_valid(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_a9b4 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ecx)?;
            answer_false(cpu, mem)?;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return validity(cpu, mem);
            }
            clear(cpu, mem, local(cpu, -4))?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            push(cpu, mem, cpu.esi)?;
            cpu.edx = local(cpu, -4);
            cpu.esi = cpu.eax;
            return mem.call(cpu, 0x5_96a0, 0x19_a9d5);
        }
        0x19_a9d5 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x5_8d70, 0x19_a9e1);
            }
        }
        0x19_a9e1 => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                cpu.edx = local(cpu, -4);
                cpu.eax = local(cpu, -8);
                return mem.call(cpu, 0x5_a680, 0x19_a9f3);
            }
        }
        _ => {
            let index = logic(cpu, cpu.esi) as i32;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10d0))?;
            let mut valid = false;
            if index >= 0 {
                cmp(cpu, cpu.esi, 0x10);
                if index < 0x10 {
                    cpu.ebx = logic(cpu, 0);
                    cpu.ebx = inc(cpu, cpu.ebx);
                    cpu.edx = cpu.ebx;
                    cpu.ecx = cpu.esi;
                    cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
                    valid = logic(cpu, cpu.eax & cpu.edx) != 0;
                }
            }
            if !valid {
                cpu.ebx = set_low(cpu.ebx, 0);
                logic8(cpu, 0);
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    validity(cpu, mem)
}

fn validity(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `[esp+4]` a controller.
fn player_at_controller(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_aa17 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x1c);
            or_minus_one(cpu, mem, local(cpu, -8))?;
            clear(cpu, mem, local(cpu, -4))?;
            cpu.edx = local(cpu, -4);
            return mem.call(cpu, 0x5_9670, 0x19_aa2d);
        }
        0x19_aa2d => {
            if !zero8(cpu, cpu.eax) {
                cpu.edx = mem.u32(local(cpu, -4))?;
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                for offset in [-0x10, -0x14, -0x18, -0xc, -0x1c] {
                    cpu.eax = local(cpu, offset);
                    push(cpu, mem, cpu.eax)?;
                }
                push(cpu, mem, 0)?;
                cpu.ebx = logic(cpu, 0);
                cpu.edi = local(cpu, -4);
                cpu.esi = logic(cpu, 0);
                return mem.call(cpu, 0x6_56e0, 0x19_aa59);
            }
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                find_controller(cpu, mem)?;
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
        }
    }
    cpu.eax = mem.u32(local(cpu, -8))?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn find_controller(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(local(cpu, -4))?;
    cpu.ecx = mem.u32(local(cpu, -0xc))?;
    cpu.edx = logic(cpu, 0);
    cpu.eax = imul(cpu, cpu.eax, 0x10c);
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0xfc);
    loop {
        cpu.ecx = mem.u32(cpu.eax)?;
        cmp(cpu, cpu.ecx, u32::MAX);
        if cpu.ecx != u32::MAX {
            cpu.edi = mem.u32(local(cpu, -0x10))?;
            cpu.esi = cpu.ecx;
            cpu.esi = imul(cpu, cpu.esi, PLAYER);
            cpu.esi = mem.u32(cpu.esi.wrapping_add(cpu.edi).wrapping_add(0x14))?;
            let wanted = mem.u32(local(cpu, 8))?;
            cmp(cpu, cpu.esi, wanted);
            if cpu.esi == wanted {
                return mem.set_u32(local(cpu, -8), cpu.ecx);
            }
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.eax = add(cpu, cpu.eax, 4);
        cmp(cpu, cpu.edx, 4);
        if cpu.edx as i32 >= 4 {
            return Ok(());
        }
    }
}

/// EAX a player index: its record in the session's members, or null.
fn player_data(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, session, asked, listed]: [u32; 4],
) -> Outcome {
    if pc == entry {
        frame(cpu, mem)?;
        reserve(cpu, 0x10);
        push(cpu, mem, cpu.esi)?;
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        cpu.esi = logic(cpu, 0);
        cpu.edx = local(cpu, -4);
        mem.set_u32(local(cpu, -0xc), cpu.eax)?;
        mem.set_u32(local(cpu, -8), cpu.esi)?;
        mem.set_u32(local(cpu, -4), cpu.esi)?;
        return mem.call(cpu, session, asked);
    }
    if pc == asked {
        if !zero8(cpu, cpu.eax) {
            cpu.edx = mem.u32(local(cpu, -4))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            for offset in [-0x10, -4] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            for _ in 0..4 {
                push(cpu, mem, cpu.esi)?;
            }
            cpu.ebx = logic(cpu, 0);
            cpu.edi = logic(cpu, 0);
            return mem.call(cpu, 0x6_56e0, listed);
        }
    } else {
        let known = !zero8(cpu, cpu.eax);
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        if known {
            cpu.ecx = mem.u32(local(cpu, -0xc))?;
            if member_present(cpu, mem, local(cpu, -4))? {
                cpu.eax = mem.u32(local(cpu, -0x10))?;
                cpu.ecx = imul(cpu, cpu.ecx, PLAYER);
                cpu.eax = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0xa8);
                mem.set_u32(local(cpu, -8), cpu.eax)?;
            }
        }
    }
    cpu.eax = mem.u32(local(cpu, -8))?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn squad_player_data(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    player_data(pc, cpu, mem, [0x19_aaa5, 0x5_9670, 0x19_aac4, 0x19_aae2])
}

fn group_player_data(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    player_data(pc, cpu, mem, [0x19_ab0e, 0x5_96a0, 0x19_ab2d, 0x19_ab4b])
}

/// EAX a player index: whether its record's machine is the queried one.
/// `words` picks which query slot receives that machine.
fn player_machine_matches(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, asked, listed]: [u32; 3],
    leader: bool,
) -> Outcome {
    if pc == entry {
        frame(cpu, mem)?;
        reserve(cpu, 0x14);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = logic(cpu, 0);
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        cpu.edx = local(cpu, -8);
        mem.set_u8(local(cpu, -1), cpu.ebx as u8)?;
        mem.set_u32(local(cpu, -0xc), cpu.eax)?;
        mem.set_u32(local(cpu, -8), cpu.ebx)?;
        return mem.call(cpu, 0x5_9670, asked);
    }
    if pc == asked {
        if !zero8(cpu, cpu.eax) {
            cpu.edx = mem.u32(local(cpu, -8))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            for offset in [-0x10, -8] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            if leader {
                for _ in 0..3 {
                    push(cpu, mem, cpu.ebx)?;
                }
                cpu.eax = local(cpu, -0x14);
                push(cpu, mem, cpu.eax)?;
                cpu.edi = logic(cpu, 0);
            } else {
                for _ in 0..4 {
                    push(cpu, mem, cpu.ebx)?;
                }
                cpu.edi = local(cpu, -0x14);
            }
            cpu.esi = logic(cpu, 0);
            return mem.call(cpu, 0x6_56e0, listed);
        }
    } else {
        let known = !zero8(cpu, cpu.eax);
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        if known {
            cpu.ecx = mem.u32(local(cpu, -0xc))?;
            if member_present(cpu, mem, local(cpu, -8))? {
                cpu.eax = mem.u32(local(cpu, -0x10))?;
                cpu.ecx = imul(cpu, cpu.ecx, PLAYER);
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0xc))?;
                let machine = mem.u32(local(cpu, -0x14))?;
                cmp(cpu, cpu.eax, machine);
                if cpu.eax == machine {
                    mem.set_u8(local(cpu, -1), 1)?;
                }
            }
        }
    }
    cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -1))?);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn player_is_local(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x19_ab77, 0x19_ab96, 0x19_abb5];
    player_machine_matches(pc, cpu, mem, steps, false)
}

fn player_is_leader(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x19_abe4, 0x19_ac03, 0x19_ac24];
    player_machine_matches(pc, cpu, mem, steps, true)
}

fn leader_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_ac53 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x10);
            or_minus_one(cpu, mem, local(cpu, -8))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = logic(cpu, 0);
            cpu.edx = local(cpu, -4);
            mem.set_u32(local(cpu, -4), cpu.esi)?;
            return mem.call(cpu, 0x5_9670, 0x19_ac6b);
        }
        0x19_ac6b => {
            if !zero8(cpu, cpu.eax) {
                cpu.edx = mem.u32(local(cpu, -4))?;
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.edi)?;
                for offset in [-0xc, -4] {
                    cpu.eax = local(cpu, offset);
                    push(cpu, mem, cpu.eax)?;
                }
                for _ in 0..3 {
                    push(cpu, mem, cpu.esi)?;
                }
                cpu.eax = local(cpu, -0x10);
                push(cpu, mem, cpu.eax)?;
                cpu.ebx = logic(cpu, 0);
                cpu.edi = logic(cpu, 0);
                return mem.call(cpu, 0x6_56e0, 0x19_ac8c);
            }
        }
        _ => {
            let known = !zero8(cpu, cpu.eax);
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            if known {
                find_leader(cpu, mem)?;
            }
        }
    }
    cpu.eax = set_word(cpu.eax, read_word(mem, local(cpu, -8))?);
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn find_leader(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = logic(cpu, 0);
    loop {
        cpu.edx = logic(cpu, 0);
        cpu.ecx = cpu.eax as i16 as u32;
        cpu.edx = inc(cpu, cpu.edx);
        cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
        let present = mem.u32(local(cpu, -4))?;
        if logic(cpu, present & cpu.edx) != 0 {
            cpu.edx = mem.u32(local(cpu, -0xc))?;
            cpu.ecx = imul(cpu, cpu.ecx, PLAYER);
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0xc))?;
            let leader = mem.u32(local(cpu, -0x10))?;
            cmp(cpu, cpu.ecx, leader);
            if cpu.ecx == leader {
                return mem.set_u32(local(cpu, -8), cpu.eax);
            }
        }
        cpu.eax = inc(cpu, cpu.eax);
        sub_flags(cpu, cpu.eax & 0xffff, 0x10, 16);
        if cpu.eax as i16 >= 0x10 {
            return Ok(());
        }
    }
}

/// `mov edx, [ebp+8]; push 1; mov ecx, esi; call`: whether the player ESI
/// is `[ebp+8]`'s.
fn ask_player(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.edx = mem.u32(local(cpu, 8))?;
    push(cpu, mem, 1)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x6_3d00, resume)
}

fn player_is_in_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_acc6 => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = logic(cpu, 0);
            cpu.edx = local(cpu, -8);
            mem.set_u8(local(cpu, -1), cpu.ebx as u8)?;
            mem.set_u32(local(cpu, -8), cpu.ebx)?;
            return mem.call(cpu, 0x5_9670, 0x19_acdd);
        }
        0x19_acdd => {
            if !zero8(cpu, cpu.eax) {
                cpu.edx = mem.u32(local(cpu, -8))?;
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                for offset in [-8, -0xc] {
                    cpu.eax = local(cpu, offset);
                    push(cpu, mem, cpu.eax)?;
                }
                for _ in 0..4 {
                    push(cpu, mem, cpu.ebx)?;
                }
                cpu.edi = logic(cpu, 0);
                cpu.esi = logic(cpu, 0);
                return mem.call(cpu, 0x6_56e0, 0x19_acfb);
            }
        }
        0x19_acfb => {
            if !zero8(cpu, cpu.eax) {
                cpu.esi = mem.u32(local(cpu, -8))?;
                return squad_search(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
        }
        _ => {
            mem.set_u8(local(cpu, -1), cpu.eax as u8)?;
            if squad_search_advance(cpu) {
                return squad_search(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
        }
    }
    cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -1))?);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn squad_search_advance(cpu: &mut CpuAbi) -> bool {
    cpu.edi = inc(cpu, cpu.edi);
    cpu.esi = add(cpu, cpu.esi, PLAYER);
    cmp(cpu, cpu.edi, 0x10);
    (cpu.edi as i32) < 0x10
}

fn squad_search(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        let found = mem.u8(local(cpu, -1))?;
        cmp8(cpu, found.into(), 0);
        if found != 0 {
            break;
        }
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ecx = cpu.edi;
        cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
        let present = mem.u32(local(cpu, -0xc))?;
        if logic(cpu, present & cpu.eax) != 0 {
            return ask_player(cpu, mem, 0x19_ad20);
        }
        if !squad_search_advance(cpu) {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -1))?);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX the session's membership, `[esp+4]` a player.
fn session_player_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_ad39 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            or_minus_one(cpu, mem, local(cpu, -4))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.ebx = logic(cpu, 0);
            cmp(cpu, cpu.esi, cpu.ebx);
            if cpu.esi != cpu.ebx {
                let player = mem.u32(local(cpu, 8))?;
                cmp(cpu, player, cpu.ebx);
                if player != cpu.ebx {
                    return mem.call(cpu, 0x5_8d70, 0x19_ad55);
                }
            }
        }
        0x19_ad55 => {
            if !zero8(cpu, cpu.eax) {
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(cpu.esi.wrapping_add(0x111c))?;
                cpu.esi = add(cpu, cpu.esi, 0x1120);
                return index_search(cpu, mem);
            }
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                mem.set_u32(local(cpu, -4), cpu.ebx)?;
            } else if index_advance(cpu) {
                return index_search(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
        }
    }
    index_end(cpu, mem)
}

fn index_advance(cpu: &mut CpuAbi) -> bool {
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.esi = add(cpu, cpu.esi, PLAYER);
    cmp(cpu, cpu.ebx, 0x10);
    (cpu.ebx as i32) < 0x10
}

fn index_search(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ecx = cpu.ebx;
        cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
        if logic(cpu, cpu.edi & cpu.eax) != 0 {
            return ask_player(cpu, mem, 0x19_ad7d);
        }
        if !index_advance(cpu) {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    index_end(cpu, mem)
}

fn index_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, -4))?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn network_player_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_ad9c => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            clear(cpu, mem, local(cpu, -4))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = local(cpu, -4);
            cpu.edi = logic(cpu, u32::MAX);
            return mem.call(cpu, 0x5_97d0, 0x19_adb1);
        }
        0x19_adb1 => {
            if !zero8(cpu, cpu.eax) {
                let player = mem.u32(local(cpu, 8))?;
                push(cpu, mem, player)?;
                cpu.eax = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x19_ad39, 0x19_adc0);
            }
        }
        _ => cpu.edi = cpu.eax,
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn squad_player_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_adca => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            clear(cpu, mem, local(cpu, -4))?;
            push(cpu, mem, cpu.esi)?;
            cpu.edx = local(cpu, -4);
            cpu.esi = logic(cpu, u32::MAX);
            return mem.call(cpu, 0x5_9670, 0x19_adde);
        }
        0x19_adde => {
            if !zero8(cpu, cpu.eax) {
                let player = mem.u32(local(cpu, 8))?;
                push(cpu, mem, player)?;
                cpu.eax = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x19_ad39, 0x19_aded);
            }
        }
        _ => cpu.esi = cpu.eax,
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn update_service_quality(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_adf6 => {
            let argument = stack(cpu, mem, 4)?;
            push(cpu, mem, argument)?;
            mem.call(cpu, 0x7_f0d0, 0x19_adff)
        }
        0x19_adff => {
            cpu.eax = stack(cpu, mem, 8)?;
            cpu.edx = stack(cpu, mem, 4)?;
            mem.call(cpu, 0x6_4870, 0x19_ae0c)
        }
        _ => mem.ret(cpu, 8),
    }
}

/// EAX a game mode's screen number, returned as the interface's kind of game.
fn current_game_mode(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_b0e1 => {
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.eax;
            cpu.edi = logic(cpu, 0);
            mem.call(cpu, 0x13_8800, 0x19_b0ed)
        }
        0x19_b0ed => {
            let loaded = !zero8(cpu, cpu.eax);
            push(cpu, mem, 3)?;
            cpu.ebx = pop(cpu, mem)?;
            if loaded {
                cpu.eax = mem.u32(0x4e_6948)?;
                let kind = mem.u32(cpu.eax.wrapping_add(8))?;
                cmp(cpu, kind, cpu.ebx);
                if kind != cpu.ebx {
                    push(cpu, mem, 4)?;
                    cpu.edi = pop(cpu, mem)?;
                    return game_mode_end(cpu, mem);
                }
            }
            mem.call(cpu, 0x19_989d, 0x19_b10b)
        }
        _ => {
            game_mode_of(cpu, mem)?;
            game_mode_end(cpu, mem)
        }
    }
}

fn game_mode_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The compare tree over the screen number in ESI, setting EDI.
fn game_mode_of(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let screen = cpu.esi as i32;
    cmp(cpu, cpu.esi, 0xb0);
    if screen > 0xb0 {
        return high_game_mode(cpu, mem);
    }
    cmp(cpu, cpu.esi, 0xaf);
    if screen >= 0xaf {
        cpu.edi = cpu.ebx;
        return Ok(());
    }
    cmp(cpu, cpu.esi, 0x11);
    if screen == 0x11 {
        online_game_mode(cpu);
        return Ok(());
    }
    if screen < 0x11 {
        sub_flags(cpu, cpu.esi, 0xd, 32);
        cpu.esi = cpu.esi.wrapping_sub(0xd);
        if cpu.esi == 0 {
            cpu.edi = logic(cpu, 0);
            cpu.edi = inc(cpu, cpu.edi);
            return Ok(());
        }
        cpu.esi = dec(cpu, cpu.esi);
        if cpu.esi == 0 {
            cpu.edi = cpu.ebx;
            return Ok(());
        }
        cpu.esi = dec(cpu, cpu.esi);
        if cpu.esi == 0 {
            online_game_mode(cpu);
            return Ok(());
        }
        cpu.esi = dec(cpu, cpu.esi);
        if cpu.esi == 0 {
            push(cpu, mem, 6)?;
            cpu.edi = pop(cpu, mem)?;
        }
        return Ok(());
    }
    // Past 0x11: the ranges naming kind 3, and 0x3c.
    cmp(cpu, cpu.esi, 0x17);
    if screen < 0x17 {
        return Ok(());
    }
    cmp(cpu, cpu.esi, 0x19);
    if screen <= 0x19 {
        cpu.edi = cpu.ebx;
        return Ok(());
    }
    cmp(cpu, cpu.esi, 0x3c);
    if screen == 0x3c {
        online_game_mode(cpu);
        return Ok(());
    }
    for (bound, named) in [(0xa7, false), (0xaa, true), (0xab, false)] {
        cmp(cpu, cpu.esi, bound);
        if screen <= bound as i32 {
            if named {
                cpu.edi = cpu.ebx;
            }
            return Ok(());
        }
    }
    cmp(cpu, cpu.esi, 0xad);
    if screen <= 0xad {
        cpu.edi = cpu.ebx;
    }
    Ok(())
}

fn high_game_mode(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let screen = cpu.esi as i32;
    cpu.ecx = 0xd2;
    cmp(cpu, cpu.esi, cpu.ecx);
    if screen == 0xd2 {
        push(cpu, mem, 2)?;
        cpu.edi = pop(cpu, mem)?;
    } else if screen > 0xd2 {
        sub_flags(cpu, cpu.esi, 0xdb, 32);
        cpu.esi = cpu.esi.wrapping_sub(0xdb);
        if cpu.esi != 0 {
            cpu.esi = dec(cpu, cpu.esi);
            if cpu.esi == 0 {
                cpu.edi = cpu.ebx;
                return Ok(());
            }
            sub_flags(cpu, cpu.esi, 0x11, 32);
            cpu.esi = cpu.esi.wrapping_sub(0x11);
            if cpu.esi != 0 {
                return Ok(());
            }
        }
        cpu.edi = logic(cpu, 0);
    } else {
        cmp(cpu, cpu.esi, 0xb3);
        if screen == 0xb3 {
            cpu.edi = logic(cpu, 0);
            return Ok(());
        }
        cmp(cpu, cpu.esi, 0xbf);
        if screen == 0xbf {
            cpu.edi = cpu.ebx;
            return Ok(());
        }
        cpu.ecx = add(cpu, cpu.ecx, 0xffff_fffc);
        cmp(cpu, cpu.esi, cpu.ecx);
        if screen != 0xce {
            if screen < 0xce {
                return Ok(());
            }
            cmp(cpu, cpu.esi, 0xd0);
            if screen > 0xd0 {
                return Ok(());
            }
        }
        online_game_mode(cpu);
    }
    Ok(())
}

/// The mode in EAX is -1 offline: `inc eax; neg eax; sbb eax, eax` keeps 3
/// for every other one.
fn online_game_mode(cpu: &mut CpuAbi) {
    cpu.eax = inc(cpu, cpu.eax);
    cpu.eax = neg(cpu, cpu.eax);
    cpu.eax = borrow(cpu);
    cpu.eax = logic(cpu, cpu.eax & cpu.ebx);
    cpu.edi = cpu.eax;
}

/// Notes the players of the session just played, once per session.
fn recent_players_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x19_b304 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x18);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = local(cpu, -4);
            return mem.call(cpu, 0x5_96d0, 0x19_b315);
        }
        0x19_b315 => {
            if !zero8(cpu, cpu.eax) {
                cpu.edx = mem.u32(local(cpu, -4))?;
                for offset in [-8, -0xc] {
                    cpu.eax = local(cpu, offset);
                    push(cpu, mem, cpu.eax)?;
                }
                cpu.eax = logic(cpu, 0);
                for _ in 0..4 {
                    push(cpu, mem, cpu.eax)?;
                }
                cpu.ebx = logic(cpu, 0);
                cpu.edi = local(cpu, -0x10);
                cpu.esi = local(cpu, -4);
                return mem.call(cpu, 0x6_56e0, 0x19_b33b);
            }
        }
        0x19_b33b => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = local(cpu, -0x18);
                push(cpu, mem, cpu.eax)?;
                cpu.edi = logic(cpu, 0);
                return mem.call(cpu, 0x6_4bc0, 0x19_b34e);
            }
        }
        0x19_b34e => {
            if !zero8(cpu, cpu.eax) {
                if !already_noted(cpu, mem)? {
                    cpu.esi = mem.u32(local(cpu, -8))?;
                    cpu.edi = logic(cpu, 0);
                    cpu.esi = add(cpu, cpu.esi, 8);
                    return note_players(cpu, mem);
                }
                return remember_session(cpu, mem);
            }
        }
        _ => {
            if next_player(cpu) {
                return note_players(cpu, mem);
            }
            return remember_session(cpu, mem);
        }
    }
    mem.set_u8(NOTED, 0)?;
    notes_end(cpu, mem)
}

/// Whether the noted session's id and number are the current ones.
fn already_noted(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let noted = mem.u8(NOTED)?;
    cmp8(cpu, noted.into(), 0);
    cpu.ebx = mem.u32(local(cpu, -4))?;
    if noted == 0 {
        return Ok(false);
    }
    push(cpu, mem, 2)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = NOTED + 1;
    cpu.esi = local(cpu, -0x18);
    cpu.eax = logic(cpu, 0);
    while cpu.ecx != 0 {
        let (mine, theirs) = (mem.u32(cpu.esi)?, mem.u32(cpu.edi)?);
        cpu.esi = cpu.esi.wrapping_add(direction(cpu));
        cpu.edi = cpu.edi.wrapping_add(direction(cpu));
        cpu.ecx -= 1;
        cmp(cpu, mine, theirs);
        if mine != theirs {
            return Ok(false);
        }
    }
    let number = mem.u32(NOTED + 0xb)?;
    cmp(cpu, cpu.ebx, number);
    Ok(cpu.ebx == number)
}

fn note_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ecx = cpu.edi;
        cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
        let present = mem.u32(local(cpu, -0xc))?;
        if logic(cpu, present & cpu.eax) != 0 {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            let machine = mem.u32(local(cpu, -0x10))?;
            cmp(cpu, cpu.eax, machine);
            if cpu.eax != machine {
                cpu.eax = mem.u32(cpu.esi)?;
                if zero8(cpu, cpu.eax & 3) {
                    cmp(cpu, cpu.eax, 0xbad0_0000);
                    if cpu.eax != 0xbad0_0000 {
                        cpu.ecx = cpu.esi.wrapping_sub(8);
                        return mem.call(cpu, 0x8_05d0, 0x19_b3ac);
                    }
                }
            }
        }
        if !next_player(cpu) {
            return remember_session(cpu, mem);
        }
    }
}

fn next_player(cpu: &mut CpuAbi) -> bool {
    cpu.edi = inc(cpu, cpu.edi);
    cpu.esi = add(cpu, cpu.esi, PLAYER);
    cmp(cpu, cpu.edi, 0x10);
    (cpu.edi as i32) < 0x10
}

fn remember_session(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, -0x18))?;
    mem.set_u32(NOTED + 1, cpu.eax)?;
    cpu.eax = mem.u32(local(cpu, -0x14))?;
    mem.set_u8(NOTED, 1)?;
    mem.set_u32(NOTED + 0xb, cpu.ebx)?;
    mem.set_u32(NOTED + 5, cpu.eax)?;
    notes_end(cpu, mem)
}

fn notes_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn local_players(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x19_b3e3 {
        cpu.edx = logic(cpu, 0);
        cpu.eax = logic(cpu, 0);
    } else {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            cpu.eax = cpu.edx;
            return mem.ret(cpu, 0);
        }
    }
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, SESSION);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(SESSIONS))? >> 4;
    if !zero8(cpu, cpu.ecx & 1) {
        cpu.edx = inc(cpu, cpu.edx);
    }
    mem.call(cpu, 0x19_0262, 0x19_b403)
}

// Instructions several bodies share.

/// `push value; pop eax`.
fn constant(cpu: &mut CpuAbi, mem: &mut Guest, value: u32) -> Result<(), GuestFault> {
    push(cpu, mem, value)?;
    cpu.eax = pop(cpu, mem)?;
    Ok(())
}

/// A table's small result: zero by `xor eax, eax`, the rest by push and pop.
fn number(cpu: &mut CpuAbi, mem: &mut Guest, value: u32) -> Result<(), GuestFault> {
    if value == 0 {
        cpu.eax = logic(cpu, 0);
        return Ok(());
    }
    constant(cpu, mem, value)
}

/// `xor eax, eax`, then `inc eax` when the answer is yes.
fn answer_flag(cpu: &mut CpuAbi, yes: bool) {
    cpu.eax = logic(cpu, 0);
    if yes {
        cpu.eax = inc(cpu, cpu.eax);
    }
}

/// `neg eax; sbb eax, eax; inc eax`.
fn is_zero(cpu: &mut CpuAbi) {
    cpu.eax = neg(cpu, cpu.eax);
    cpu.eax = borrow(cpu);
    cpu.eax = inc(cpu, cpu.eax);
}

/// `push ebx; xor bl, bl`.
fn answer_false(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = set_low(cpu.ebx, 0);
    logic8(cpu, 0);
    Ok(())
}

/// `inc bl`.
fn count_bl(cpu: &mut CpuAbi) {
    let value = cpu.ebx as u8;
    inc8_flags(cpu, value);
    cpu.ebx = set_low(cpu.ebx, value.wrapping_add(1));
}

/// `mov al, bl; pop ebx; ret pops`.
fn answer_bl(cpu: &mut CpuAbi, mem: &mut Guest, pops: u32) -> Outcome {
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, pops)
}

fn neg(cpu: &mut CpuAbi, value: u32) -> u32 {
    sub_flags(cpu, 0, value, 32);
    value.wrapping_neg()
}

/// `sbb r, r`.
fn borrow(cpu: &mut CpuAbi) -> u32 {
    let carry = cpu.eflags & CF;
    sub_flags(cpu, 0, carry, 32);
    0u32.wrapping_sub(carry)
}

/// `or dword [at], -1`.
fn or_minus_one(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(())
}

/// `and dword [at], 0`.
fn clear(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, 0)?;
    logic_flags(cpu, 0);
    Ok(())
}

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32, sign: u32) -> u32 {
    u32::from(result == 0) * ZF
        + u32::from(result & sign != 0) * SF
        + u32::from((result as u8).count_ones() % 2 == 0) * PF
}

/// `inc`/`dec` of any width: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, sign: u32, overflow: bool) {
    let flags = result_flags(result, sign) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x8000_0000);
    result
}

fn inc8_flags(cpu: &mut CpuAbi, a: u8) {
    let result = a.wrapping_add(1);
    step_flags(cpu, a.into(), result.into(), 0x80, a == 0x7f);
}

/// `imul r, b`: only CF and OF are defined.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    set_flags(cpu, STATUS, u32::from(cut) * (CF | OF), CF | OF);
    product as u32
}

/// `shl r, cl`: a zero count keeps every flag; OF is defined only for one.
fn shl_cl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let overflow = count == 1 && (result >> 31) != carry;
    let flags = result_flags(result, 1 << 31) | carry * CF | u32::from(overflow) * OF;
    let defined = CF | PF | ZF | SF | u32::from(count == 1) * OF;
    set_flags(cpu, STATUS, flags, defined);
    result
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte logic result, sign from bit 7.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
}

/// `test r8, r8` of the low byte: whether it is zero.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic8(cpu, value);
    value as u8 == 0
}

/// `test r16, r16`.
fn zero16(cpu: &mut CpuAbi, value: u16) {
    logic_flags(cpu, value as i16 as u32);
}

fn set_low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

fn set_word(value: u32, word: u16) -> u32 {
    (value & !0xffff) | u32::from(word)
}

fn read_word(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
}

fn leave(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// The argument or other dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// The step the direction flag gives a dword string instruction.
fn direction(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI networking method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI networking method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry - site.lead, site.len)?) == site.hash,
            "unexpected UI networking method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
