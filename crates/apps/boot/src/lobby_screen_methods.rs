//! The pregame lobby's and the postgame report's methods: their setup,
//! updates, button handlers, rosters and scoreboard lists. Retained calls
//! stay guest calls, so every callee and virtual method runs as the lift left
//! it. See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:lobby_screen_methods";
pub(crate) const NAME: &str = "UI lobby screen method";

type Outcome = Result<TransferAbi, GuestFault>;
/// One method: `pc` is its entry, or the call of its own it resumes after.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

static SITES: [Site; 78] = [
    site(
        0x23_0c7d,
        10,
        0xeed7_7816_aca2_1b18,
        lobby_accept,
        &[0x23_0c84],
    ),
    site(
        0x23_2d54,
        19,
        0xc454_0470_5475_c1e5,
        clear_player_strings,
        &[],
    ),
    site(
        0x23_2d67,
        16,
        0xec4c_af76_47dd_7e99,
        clear_team_strings,
        &[],
    ),
    site(
        0x23_31a2,
        231,
        0x0408_2c7e_6331_fc81,
        report_construct,
        &[
            0x23_31b5, 0x23_31c7, 0x23_31da, 0x23_31ed, 0x23_3200, 0x23_3213, 0x23_3226, 0x23_3239,
        ],
    ),
    site(
        0x23_32bc,
        93,
        0xcf80_d078_b269_6834,
        report_dispose,
        &[
            0x23_32ca, 0x23_32d5, 0x23_32e0, 0x23_32eb, 0x23_32f6, 0x23_3301, 0x23_3312, 0x23_3317,
        ],
    ),
    site(
        0x23_3319,
        54,
        0x2318_75da_11b9_30be,
        list_dispose,
        &[0x23_3330, 0x23_3348, 0x23_334d],
    ),
    site(
        0x23_334f,
        70,
        0xd2bb_fe42_1fcf_eb8a,
        load_postgame_report,
        &[0x23_335c, 0x23_3377, 0x23_338d],
    ),
    site(
        0x23_3395,
        72,
        0xda33_0c16_f071_a86e,
        load_pregame_report,
        &[0x23_33a2, 0x23_33bf, 0x23_33d5],
    ),
    site(
        0x23_33dd,
        70,
        0x81e4_0000_ca3b_3f3e,
        report_lists_tick,
        &[0x23_33eb, 0x23_33f6, 0x23_3401, 0x23_340c, 0x23_3417],
    ),
    site(
        0x23_3423,
        404,
        0x7638_08d5_a50d_1994,
        report_initialize,
        &[
            0x23_3436, 0x23_34c2, 0x23_34cd, 0x23_34d8, 0x23_34e3, 0x23_34ee, 0x23_34f9, 0x23_3503,
            0x23_350a, 0x23_3516, 0x23_3524, 0x23_3530, 0x23_353c, 0x23_3548, 0x23_3554, 0x23_3559,
            0x23_3583, 0x23_3599, 0x23_35b0,
        ],
    ),
    site(
        0x23_35b7,
        312,
        0x2e1a_e874_6da0_1c0e,
        report_update,
        &[
            0x23_35d6, 0x23_369c, 0x23_36a4, 0x23_36ad, 0x23_36b6, 0x23_36d0, 0x23_36eb,
        ],
    ),
    site(
        0x23_36ef,
        31,
        0x1c0c_a011_5ac1_c937,
        report_event,
        &[0x23_3701, 0x23_3709],
    ),
    site(
        0x23_3786,
        12,
        0xee12_a6c0_f6df_aa14,
        party_member_left,
        &[0x23_378d],
    ),
    site(
        0x23_3792,
        87,
        0xcaf6_a58e_42fb_44cf,
        report_button,
        &[0x23_379a, 0x23_37bb, 0x23_37c6, 0x23_37e5],
    ),
    site(
        0x23_37e9,
        50,
        0x1a6d_52e5_d278_5d26,
        summary_construct,
        &[0x23_3800, 0x23_3814],
    ),
    site(
        0x23_381b,
        119,
        0xf849_0b0d_d085_9523,
        summary_columns,
        &[
            0x23_3825, 0x23_3832, 0x23_3841, 0x23_3850, 0x23_3860, 0x23_3874, 0x23_3888,
        ],
    ),
    site(
        0x23_3892,
        61,
        0x48a1_dc84_a8cb_24df,
        kills_construct,
        &[0x23_38a9, 0x23_38c8],
    ),
    site(
        0x23_38cf,
        370,
        0x0736_db75_5bde_a9ea,
        kill_columns,
        &[
            0x23_38dd, 0x23_38ec, 0x23_38f9, 0x23_3908, 0x23_3917, 0x23_3926, 0x23_3936, 0x23_394c,
            0x23_3962, 0x23_3990, 0x23_39ab, 0x23_39c3, 0x23_39db, 0x23_39f3, 0x23_3a0b, 0x23_3a23,
            0x23_3a2f,
        ],
    ),
    site(
        0x23_3a41,
        61,
        0x9934_0177_8078_9fa9,
        versus_construct,
        &[0x23_3a58, 0x23_3a77],
    ),
    site(
        0x23_3a7e,
        198,
        0x9af8_4c68_8a28_6da7,
        versus_columns,
        &[
            0x23_3a8e, 0x23_3a9b, 0x23_3aa9, 0x23_3ab8, 0x23_3ac7, 0x23_3ad6, 0x23_3ae6, 0x23_3afb,
            0x23_3b10, 0x23_3b25, 0x23_3b39,
        ],
    ),
    site(
        0x23_3b44,
        61,
        0xb13f_7aa9_ff8c_1ce3,
        medals_construct,
        &[0x23_3b5b, 0x23_3b7a],
    ),
    site(
        0x23_3b81,
        119,
        0x2670_f432_49ed_e2b6,
        medal_columns,
        &[
            0x23_3b8b, 0x23_3b98, 0x23_3ba7, 0x23_3bb6, 0x23_3bc6, 0x23_3bda, 0x23_3bee,
        ],
    ),
    site(
        0x23_3bf8,
        61,
        0x68eb_ad99_b0d5_7c69,
        hits_construct,
        &[0x23_3c0f, 0x23_3c2e],
    ),
    site(
        0x23_3c35,
        119,
        0x6e0e_fdda_6b53_b9a4,
        hit_columns,
        &[
            0x23_3c3f, 0x23_3c4c, 0x23_3c5b, 0x23_3c6a, 0x23_3c7a, 0x23_3c8e, 0x23_3ca2,
        ],
    ),
    site(
        0x23_3cac,
        61,
        0x13b0_9a70_bea6_7a15,
        objective_construct,
        &[0x23_3cc3, 0x23_3ce2],
    ),
    site(
        0x23_3d07,
        198,
        0x044e_0403_b344_71f0,
        objective_columns,
        &[
            0x23_3d17, 0x23_3d24, 0x23_3d32, 0x23_3d41, 0x23_3d50, 0x23_3d5f, 0x23_3d6f, 0x23_3d84,
            0x23_3d99, 0x23_3dae, 0x23_3dc2,
        ],
    ),
    site(
        0x23_3dcd,
        202,
        0x12bb_52e4_5ad5_8644,
        list_setup,
        &[
            0x23_3ddc, 0x23_3dfa, 0x23_3e47, 0x23_3e55, 0x23_3e65, 0x23_3e90,
        ],
    ),
    site(0x23_3e97, 18, 0xe372_9d3a_9271_be91, list_key_allowed, &[]),
    site(
        0x23_3ea9,
        102,
        0x247c_73a4_6324_2ed3,
        list_selected,
        &[0x23_3ee4, 0x23_3efd, 0x23_3f08],
    ),
    site(
        0x23_3f0f,
        198,
        0x78dd_2db2_1db0_30ff,
        player_plate,
        &[0x23_3f34, 0x23_3f41, 0x23_3f4b, 0x23_3f5a, 0x23_3fcb],
    ),
    site(
        0x23_3fd5,
        103,
        0xb70a_ca77_f1b7_7c1f,
        player_options,
        &[
            0x23_3fe8, 0x23_4000, 0x23_400c, 0x23_4015, 0x23_4028, 0x23_4037,
        ],
    ),
    site(
        0x23_403c,
        301,
        0xd489_6189_f2aa_d359,
        join_player,
        &[
            0x23_4069, 0x23_4084, 0x23_4091, 0x23_409e, 0x23_40b3, 0x23_40d5, 0x23_411e, 0x23_412d,
            0x23_4159, 0x23_415f,
        ],
    ),
    site(
        0x23_4169,
        33,
        0xf6d1_c235_f837_115e,
        summary_setup,
        &[0x23_417e],
    ),
    site(
        0x23_42ac,
        61,
        0x5875_2576_08af_333b,
        kills_list_setup,
        &[0x23_42bb, 0x23_42c4, 0x23_42dd],
    ),
    site(
        0x23_44cc,
        61,
        0x1e99_d9a8_1621_5cd9,
        versus_list_setup,
        &[0x23_44db, 0x23_44e4, 0x23_44fd],
    ),
    site(
        0x23_469d,
        43,
        0x0bb4_f139_ccf0_ca35,
        medals_list_setup,
        &[0x23_46b2],
    ),
    site(0x23_46c8, 17, 0x3215_1462_8df2_d9ce, join_if_listed, &[]),
    site(
        0x23_47ef,
        61,
        0x2db2_63b7_1375_eba2,
        hits_list_setup,
        &[0x23_47fe, 0x23_4807, 0x23_4820],
    ),
    site(
        0x23_4a5a,
        61,
        0x535e_d6bb_1606_ee9a,
        objective_list_setup,
        &[0x23_4a69, 0x23_4a72, 0x23_4a8b],
    ),
    site(0x23_4c5f, 5, 0x1ddc_209d_de13_f7c6, forward_to_screen, &[]),
    site(0x24_fa12, 11, 0x6ff1_2dbc_8046_d2da, clear_entry, &[]),
    site(0x24_fa23, 41, 0xdeed_32f1_b4c7_8d49, any_entry, &[]),
    site(
        0x24_fa4c,
        60,
        0xfb90_6ede_79f9_9470,
        load_lobby,
        &[0x24_fa58, 0x24_fa72, 0x24_fa81],
    ),
    site(
        0x24_fa88,
        254,
        0xb6c8_57fa_35f7_bf97,
        lobby_construct,
        &[0x24_fa9f, 0x24_fab6, 0x24_fac6, 0x24_faf5, 0x24_fb0d],
    ),
    site(
        0x24_fba2,
        72,
        0x79f1_de17_6df6_b8cb,
        lobby_dispose,
        &[0x24_fbb7, 0x24_fbcb, 0x24_fbd6, 0x24_fbe1, 0x24_fbe8],
    ),
    site(
        0x24_fbea,
        105,
        0xcb45_e2c2_14ab_50e7,
        lobby_advance,
        &[
            0x24_fbef, 0x24_fbf8, 0x24_fc0a, 0x24_fc10, 0x24_fc19, 0x24_fc1e, 0x24_fc29, 0x24_fc2e,
            0x24_fc3a, 0x24_fc41,
        ],
    ),
    site(
        0x24_fc53,
        206,
        0x5bbd_26e2_0a92_34d1,
        lobby_initialize,
        &[
            0x24_fc66, 0x24_fcac, 0x24_fcbd, 0x24_fcce, 0x24_fcf1, 0x24_fcf9, 0x24_fd07, 0x24_fd13,
        ],
    ),
    site(
        0x24_fd21,
        32,
        0x629f_08cc_d4bc_1422,
        lobby_close,
        &[0x24_fd35],
    ),
    site(
        0x24_fd41,
        51,
        0x5122_bb4a_e996_584e,
        compare_teams,
        &[0x24_fd4d, 0x24_fd5a],
    ),
    site(
        0x24_fd74,
        406,
        0xc18e_a2d5_a66b_3437,
        lobby_update,
        &[
            0x24_fd84, 0x24_fd8c, 0x24_fd96, 0x24_fd9e, 0x24_fdbf, 0x24_fdcb, 0x24_fdd3, 0x24_fde2,
            0x24_fdfd, 0x24_fe09, 0x24_fe14, 0x24_fe31, 0x24_fe6b, 0x24_fe75, 0x24_fe7d, 0x24_fe88,
            0x24_fe8f, 0x24_fe9c, 0x24_fea5, 0x24_feac, 0x24_feb8, 0x24_fec4, 0x24_feca, 0x24_fed1,
            0x24_fee8, 0x24_feed, 0x24_fef4, 0x24_fefe, 0x24_ff05,
        ],
    ),
    site(
        0x24_ff0a,
        87,
        0x95d8_f51a_0235_763b,
        lobby_title,
        &[0x24_ff15, 0x24_ff5a],
    ),
    site(
        0x24_ff61,
        104,
        0x3c73_3f62_f2b2_6d08,
        lobby_action,
        &[0x24_ff70, 0x24_ff7b, 0x24_ff9a, 0x24_ffc4],
    ),
    site(
        0x25_0155,
        107,
        0xe18d_628e_c006_3180,
        lobby_subtitle,
        &[0x25_017d, 0x25_0188, 0x25_019b, 0x25_01be],
    ),
    site(
        0x25_0332,
        142,
        0xcd0c_0aa3_e74d_a21f,
        lobby_session_name,
        &[
            0x25_033d, 0x25_034f, 0x25_035c, 0x25_036b, 0x25_0375, 0x25_0381, 0x25_038f, 0x25_03a4,
            0x25_03b4, 0x25_03ba,
        ],
    ),
    site(
        0x25_03c0,
        109,
        0xe027_222d_0cba_a560,
        lobby_client_status,
        &[0x25_03d1, 0x25_03e2, 0x25_03fe, 0x25_0428],
    ),
    site(
        0x25_07c3,
        25,
        0x1e49_7904_7ac6_25d2,
        construct_roster,
        &[0x25_07d5],
    ),
    site(
        0x25_07dc,
        40,
        0x2305_2479_bb67_500c,
        lobby_drop_prompt,
        &[0x25_07e1, 0x25_07ea, 0x25_07f8, 0x25_0803],
    ),
    site(
        0x25_0804,
        164,
        0xf402_7974_4c17_d59f,
        lobby_countdown_error,
        &[0x25_080b, 0x25_0854, 0x25_088b],
    ),
    site(
        0x25_08a8,
        132,
        0x5e8c_0bab_2798_10e3,
        lobby_switch,
        &[
            0x25_08cf, 0x25_08db, 0x25_08e7, 0x25_08fd, 0x25_0915, 0x25_0929,
        ],
    ),
    site(
        0x25_0a8b,
        147,
        0xf5f7_a0b9_549c_9fb1,
        lobby_watch_countdown,
        &[
            0x25_0a91, 0x25_0aa0, 0x25_0abb, 0x25_0ae7, 0x25_0b0e, 0x25_0b1b,
        ],
    ),
    site(
        0x25_0cda,
        130,
        0x133b_4c7b_1e84_c5dd,
        lobby_user_team,
        &[
            0x25_0ce2, 0x25_0cee, 0x25_0cf8, 0x25_0d02, 0x25_0d39, 0x25_0d58,
        ],
    ),
    site(
        0x25_0d5c,
        82,
        0xda4c_d651_c525_61e3,
        lobby_cycle_team,
        &[0x25_0d7c, 0x25_0d83],
    ),
    site(
        0x25_0dae,
        265,
        0x1345_8e52_dde2_51e3,
        lobby_start_state,
        &[
            0x25_0dc7, 0x25_0dcf, 0x25_0ddc, 0x25_0de5, 0x25_0dee, 0x25_0e18, 0x25_0e5d, 0x25_0e82,
            0x25_0e90, 0x25_0e9f, 0x25_0eab,
        ],
    ),
    site(
        0x25_0eb7,
        131,
        0x9224_66fb_4758_7515,
        lobby_mute_inputs,
        &[
            0x25_0ebe, 0x25_0ed3, 0x25_0ee2, 0x25_0ef1, 0x25_0f09, 0x25_0f14, 0x25_0f1f, 0x25_0f27,
        ],
    ),
    site(
        0x25_0f3a,
        121,
        0x8050_be17_649d_c278,
        lobby_teams,
        &[0x25_0f48, 0x25_0f7f, 0x25_0f94, 0x25_0f9b, 0x25_0faa],
    ),
    site(
        0x25_106c,
        62,
        0xcba0_be1d_9541_285c,
        lobby_leave,
        &[
            0x25_1071, 0x25_107a, 0x25_1087, 0x25_108e, 0x25_109b, 0x25_10a7,
        ],
    ),
    site(
        0x25_10aa,
        55,
        0x4597_9ff3_0051_b251,
        lobby_queue_report,
        &[0x25_10d9, 0x25_10df],
    ),
    site(
        0x25_10e1,
        64,
        0xb591_2735_b05b_e9f8,
        lobby_has_teams,
        &[0x25_10ef, 0x25_10fe],
    ),
    site(
        0x25_1121,
        24,
        0x9340_eedb_78ba_2238,
        lobby_cancel_start,
        &[0x25_1126, 0x25_1136],
    ),
    site(
        0x25_1139,
        79,
        0xd358_0d00_0e8a_95ee,
        lobby_team_count,
        &[0x25_1144, 0x25_114d, 0x25_115c, 0x25_1164],
    ),
    site(0x25_1188, 46, 0x5a57_a4e1_2247_afb0, lobby_can_leave, &[]),
    site(
        0x25_122f,
        19,
        0xb5c0_bd77_7305_edf8,
        lobby_remove_user,
        &[0x25_1234, 0x25_123f],
    ),
    site(
        0x25_1284,
        79,
        0xcb4e_09bb_9df3_100f,
        lobby_ask_leave,
        &[0x25_1289, 0x25_12b0, 0x25_12d0],
    ),
    site(
        0x25_12ec,
        12,
        0xcf4f_838d_cdd9_3113,
        remove_confirmed,
        &[0x25_12f5],
    ),
    site(
        0x25_12f8,
        54,
        0x60f7_31c5_0d74_8ca6,
        lobby_ask_sign_out,
        &[0x25_1319, 0x25_132b],
    ),
    site(
        0x25_132e,
        23,
        0x3016_1357_64e1_f797,
        leave_confirmed,
        &[0x25_1337, 0x25_1340],
    ),
    site(
        0x25_1345,
        31,
        0x6058_f112_e03c_f4f1,
        sign_out_confirmed,
        &[0x25_134e, 0x25_1356, 0x25_135f],
    ),
    site(
        0x25_1364,
        26,
        0xf361_7a51_92fd_e65f,
        lobby_team_game,
        &[0x25_1373],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|site| site.entry)
}

/// Constructors, destructors and event handlers passed or stored as pointers.
const CALLBACKS: [u32; 7] = [
    0x14_750b, 0x24_abae, 0x2b_7223, 0x07_f8a0, 0x25_0fb3, 0x2b_0149, 0x2b_8536,
];

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target).chain(CALLBACKS)
}

const CALLEES: [(u32, u32); 112] = [
    (0x2_0670, 0x10),
    (0x3_18d0, 0x10),
    (0x5_3750, 0),
    (0x5_3b40, 0),
    (0x5_92f0, 0),
    (0x5_9500, 0),
    (0x5_9530, 0),
    (0x6_3d00, 0x4),
    (0x6_3f00, 0),
    (0x6_49c0, 0),
    (0x6_4a10, 0),
    (0x6_4c70, 0),
    (0x6_c7e0, 0),
    (0x7_5870, 0),
    (0x13_7550, 0),
    (0x13_ee20, 0x4),
    (0x13_fb90, 0),
    (0x14_73b6, 0),
    (0x14_73d0, 0),
    (0x14_74e8, 0),
    (0x14_7f6d, 0),
    (0x14_80ff, 0),
    (0x14_8222, 0x4),
    (0x14_8241, 0x4),
    (0x14_83c3, 0x4),
    (0x14_8893, 0x8),
    (0x14_8d30, 0),
    (0x14_9ef3, 0x8),
    (0x14_9f49, 0x10),
    (0x16_b790, 0),
    (0x16_b840, 0),
    (0x18_f911, 0),
    (0x18_fa4d, 0x4),
    (0x18_fd7c, 0),
    (0x18_fe9e, 0),
    (0x18_ff47, 0),
    (0x19_00a5, 0),
    (0x19_01fc, 0),
    (0x19_0262, 0),
    (0x19_989d, 0),
    (0x19_9967, 0),
    (0x19_9971, 0),
    (0x19_9994, 0),
    (0x19_99b3, 0),
    (0x19_9b45, 0),
    (0x19_9e2e, 0x4),
    (0x19_9e3c, 0x4),
    (0x19_9e6d, 0x4),
    (0x19_9e7e, 0x4),
    (0x19_9eaa, 0),
    (0x19_9f34, 0),
    (0x19_a0af, 0),
    (0x19_a161, 0),
    (0x19_a179, 0),
    (0x19_a2ce, 0x4),
    (0x19_a78e, 0x8),
    (0x19_a7e9, 0x4),
    (0x19_a84e, 0x8),
    (0x19_a864, 0),
    (0x19_a8d0, 0),
    (0x19_a902, 0),
    (0x19_a935, 0),
    (0x19_a942, 0),
    (0x19_a951, 0),
    (0x19_aa17, 0x4),
    (0x19_aaa5, 0),
    (0x19_ab77, 0),
    (0x19_ad9c, 0x4),
    (0x19_adca, 0x4),
    (0x19_b527, 0x18),
    (0x19_b5af, 0x1c),
    (0x19_b8b1, 0),
    (0x19_c1f0, 0x4),
    (0x19_c5f0, 0x4),
    (0x1a_47fd, 0x4),
    (0x1a_480d, 0x8),
    (0x22_e315, 0),
    (0x22_e335, 0),
    (0x22_e34b, 0),
    (0x22_e391, 0),
    (0x22_e957, 0x4),
    (0x22_eb18, 0),
    (0x22_ecb4, 0x4),
    (0x22_ed7a, 0),
    (0x22_edb8, 0xc),
    (0x22_ee17, 0x4),
    (0x22_ee92, 0x4),
    (0x22_f042, 0x8),
    (0x22_f092, 0),
    (0x22_f4cd, 0),
    (0x22_f5ca, 0x10),
    (0x22_f8df, 0),
    (0x23_00ea, 0x4),
    (0x23_0427, 0x4),
    (0x23_32a7, 0),
    (0x23_6299, 0),
    (0x24_b6ea, 0x4),
    (0x24_bb00, 0x4),
    (0x24_c3f8, 0x4),
    (0x24_ffc9, 0x4),
    (0x25_01c0, 0x4),
    (0x25_042d, 0x18),
    (0x25_1963, 0),
    (0x25_3b1a, 0x4),
    (0x25_3c3a, 0x4),
    (0x25_3c8b, 0x8),
    (0x2b_01a2, 0x4),
    (0x2b_0a14, 0),
    (0x2b_0a7b, 0x4),
    (0x2b_0ad3, 0x8),
    (0x2b_41bc, 0x4),
    (0x32_1460, 0),
];

// The postgame report: its records, its screen and the scoreboard lists.

/// ECX a record: empties its three strings. The last one's offset differs.
fn clear_strings(cpu: &mut CpuAbi, mem: &mut Guest, last: u32) -> Outcome {
    cpu.eax = cpu.ecx;
    cpu.ecx = logic(cpu, 0);
    for offset in [0, 0x40, last] {
        put_word(mem, cpu.eax.wrapping_add(offset), 0)?;
    }
    mem.ret(cpu, 0)
}

fn clear_player_strings(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clear_strings(cpu, mem, 0xe0)
}

fn clear_team_strings(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clear_strings(cpu, mem, 0x64)
}

/// The report's lists, in the screen's order: the offset, the constructor
/// and the calls that resume after it.
const REPORT_LISTS: [(u32, u32, u32); 6] = [
    (0x0684, 0x23_37e9, 0x23_31da),
    (0x1540, 0x23_3892, 0x23_31ed),
    (0x23fc, 0x23_3a41, 0x23_3200),
    (0x32b8, 0x23_3b44, 0x23_3213),
    (0x4178, 0x23_3bf8, 0x23_3226),
    (0x5034, 0x23_3cac, 0x23_3239),
];

fn report_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_31a2 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.esi)?;
            push_local(cpu, mem, 0xc)?;
            cpu.edi = cpu.eax;
            push_local(cpu, mem, 8)?;
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, 0x22_f5ca, 0x23_31b5)
        }
        0x23_31b5 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.edi.wrapping_add(0x610);
            mem.set_u32(cpu.edi, 0x45_96e0)?;
            mem.call(cpu, 0x2b_41bc, 0x23_31c7)
        }
        0x23_31c7 => report_list(cpu, mem, 0),
        _ => match REPORT_LISTS.iter().position(|&(_, _, done)| done == pc) {
            Some(5) => report_fields(cpu, mem),
            Some(made) => report_list(cpu, mem, made + 1),
            None => report_fields(cpu, mem),
        },
    }
}

fn report_list(cpu: &mut CpuAbi, mem: &mut Guest, index: usize) -> Outcome {
    let (offset, construct, done) = REPORT_LISTS[index];
    push(cpu, mem, cpu.esi)?;
    push_local(cpu, mem, 0xc)?;
    cpu.eax = cpu.edi.wrapping_add(offset);
    push_local(cpu, mem, 8)?;
    push(cpu, mem, cpu.ebx)?;
    mem.call(cpu, construct, done)
}

/// Clears the screen's fade and draws its start time from the global seed.
fn report_fields(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let at = |offset: u32| cpu.edi.wrapping_add(offset);
    let (start, fading) = (at(0x5ef4), at(0x5ef0));
    let picked = at(0x5ef8);
    mem.u32(start)?;
    mem.set_u32(start, 0)?;
    logic_flags(cpu, 0);
    cpu.ecx = mem.u32(0x4e_7408)?;
    mem.set_u8(fading, 0)?;
    let seed = cpu.ecx.wrapping_add(4);
    cpu.eax = imul(cpu, mem.u32(seed)?, 0x19_660d);
    cpu.eax = add(cpu, cpu.eax, 0x3c6e_f35f);
    mem.set_u32(seed, cpu.eax)?;
    let product = imul(cpu, cpu.eax >> 16, 0x3a98);
    let high = product >> 16;
    set_flags(
        cpu,
        STATUS,
        result_flags(high, 1 << 31) | ((product >> 15) & CF),
        CF | PF | ZF | SF,
    );
    cpu.eax = high as u16 as i16 as u32;
    mem.set_u32(picked, cpu.eax)?;
    cmp(cpu, cpu.ebx, 0xb9);
    cpu.eax = set_low(cpu.eax, u8::from(cpu.ebx == 0xb9));
    mem.set_u8(fading, cpu.eax as u8)?;
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn report_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const LISTS: [(u32, u32); 6] = [
        (0x5034, 0x23_32ca),
        (0x4178, 0x23_32d5),
        (0x32b8, 0x23_32e0),
        (0x23fc, 0x23_32eb),
        (0x1540, 0x23_32f6),
        (0x0684, 0x23_3301),
    ];
    let next = match pc {
        0x23_32bc => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            0
        }
        0x23_3312 => return mem.call(cpu, 0x14_73d0, 0x23_3317),
        0x23_3317 => {
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        _ => 1 + LISTS.iter().take_while(|&&(_, done)| done != pc).count(),
    };
    match LISTS.get(next) {
        Some(&(offset, done)) => {
            cpu.eax = cpu.esi.wrapping_add(offset);
            mem.call(cpu, 0x23_32a7, done)
        }
        None => {
            cpu.ecx = cpu.esi.wrapping_add(0x610);
            mem.set_u32(cpu.ecx, 0x45_8788)?;
            mem.call(cpu, 0x22_e34b, 0x23_3312)
        }
    }
}

/// EAX a list: destroys its handler, then its items.
fn list_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_3319 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = cpu.esi.wrapping_add(0x888);
            adjusted_base(cpu);
            mem.call(cpu, 0x22_f092, 0x23_3330)
        }
        0x23_3330 => {
            for value in [0x14_750b, 0x10, 0x80] {
                push(cpu, mem, value)?;
            }
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x3_18d0, 0x23_3348)
        }
        0x23_3348 => mem.call(cpu, 0x14_74e8, 0x23_334d),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// `lea ecx, [eax+4]; neg eax; sbb eax, eax; and eax, ecx`: EAX's base
/// subobject, or null for null.
fn adjusted_base(cpu: &mut CpuAbi) {
    cpu.ecx = cpu.eax.wrapping_add(4);
    cpu.eax = neg(cpu, cpu.eax);
    cpu.eax = borrow(cpu);
    cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
}

/// The screen loaders: allocate, construct, then queue the screen. `[esp+4]`
/// the request.
fn load_report(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, allocated, built, queued]: [u32; 4],
) -> Outcome {
    if pc == entry {
        for value in [cpu.ebx, cpu.ebp, cpu.edi] {
            push(cpu, mem, value)?;
        }
        push(cpu, mem, 0x5efc)?;
        return mem.call(cpu, 0x1a_47fd, allocated);
    }
    if pc == allocated {
        logic(cpu, cpu.eax);
        cpu.ebp = stack(cpu, mem, 0x10)?;
        if cpu.eax == 0 {
            cpu.edi = logic(cpu, 0);
            return queue_screen(cpu, mem, queued);
        }
        push(cpu, mem, cpu.esi)?;
        push_at(cpu, mem, cpu.ebp.wrapping_add(8))?;
        cpu.esi = set_word(cpu.esi, read_word(mem, cpu.ebp.wrapping_add(2))?);
        push_at(cpu, mem, cpu.ebp.wrapping_add(4))?;
        if entry == 0x23_334f {
            push(cpu, mem, 0x10)?;
            cpu.ebx = pop(cpu, mem)?;
        } else {
            cpu.ebx = 0xb9;
        }
        return mem.call(cpu, 0x23_31a2, built);
    }
    if pc == built {
        cpu.edi = cpu.eax;
        cpu.esi = pop(cpu, mem)?;
        return queue_screen(cpu, mem, queued);
    }
    loaded(cpu, mem)
}

fn queue_screen(cpu: &mut CpuAbi, mem: &mut Guest, queued: u32) -> Outcome {
    if logic(cpu, cpu.edi) == 0 {
        return loaded(cpu, mem);
    }
    cpu.ebx = cpu.ebp;
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    mem.call(cpu, 0x14_7f6d, queued)
}

fn loaded(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn load_postgame_report(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_334f, 0x23_335c, 0x23_3377, 0x23_338d];
    load_report(pc, cpu, mem, steps)
}

fn load_pregame_report(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_3395, 0x23_33a2, 0x23_33bf, 0x23_33d5];
    load_report(pc, cpu, mem, steps)
}

/// ECX the screen: tells each list but the last, which it tail calls.
fn report_lists_tick(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const LISTS: [(u32, u32); 5] = [
        (0x0684, 0x23_33eb),
        (0x1540, 0x23_33f6),
        (0x23fc, 0x23_3401),
        (0x32b8, 0x23_340c),
        (0x4178, 0x23_3417),
    ];
    let next = if pc == 0x23_33dd {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        0
    } else {
        1 + LISTS.iter().take_while(|&&(_, done)| done != pc).count()
    };
    if let Some(&(offset, done)) = LISTS.get(next) {
        cpu.ecx = cpu.esi.wrapping_add(offset);
        cpu.eax = mem.u32(cpu.ecx)?;
        return virtual_call(cpu, mem, cpu.eax, 0x44, done);
    }
    cpu.ecx = cpu.esi.wrapping_add(0x5034);
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(mem.u32(cpu.eax.wrapping_add(0x44))?))
}

fn report_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const RESET: [(u32, u32); 6] = [
        (0x0684, 0x23_34c2),
        (0x1540, 0x23_34cd),
        (0x23fc, 0x23_34d8),
        (0x32b8, 0x23_34e3),
        (0x4178, 0x23_34ee),
        (0x5034, 0x23_34f9),
    ];
    /// The call after each list's `[vtable+0x48](0)`.
    const HIDDEN: [(u32, u32); 6] = [
        (0x0684, 0x23_3516),
        (0x1540, 0x23_3524),
        (0x23fc, 0x23_3530),
        (0x32b8, 0x23_353c),
        (0x4178, 0x23_3548),
        (0x5034, 0x23_3554),
    ];
    let screen = cpu.edi;
    match pc {
        0x23_3423 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x6c);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = cpu.ecx;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
            mem.call(cpu, 0x14_80ff, 0x23_3436)
        }
        0x23_3436 => {
            report_bindings(cpu, mem)?;
            mem.call(cpu, 0x22_eb18, 0x23_34c2)
        }
        0x23_34f9 => {
            cpu.eax = local(cpu, -0x6c);
            cpu.ecx = screen;
            mem.call(cpu, 0x22_f8df, 0x23_3503)
        }
        0x23_3503 => {
            cpu.ecx = screen;
            mem.call(cpu, 0x22_e315, 0x23_350a)
        }
        0x23_350a => hide_list(cpu, mem, 0, HIDDEN[0]),
        0x23_3554 => mem.call(cpu, 0x7_5870, 0x23_3559),
        0x23_3559 => report_first_list(cpu, mem),
        0x23_3583 | 0x23_3599 => {
            mem.set_u32(screen.wrapping_add(0x680), cpu.esi)?;
            if pc == 0x23_3599 {
                mem.set_u8(screen.wrapping_add(0x6f2), cpu.ebx as u8)?;
            }
            report_initialized(cpu, mem)
        }
        0x23_35b0 => report_initialized(cpu, mem),
        _ => {
            if let Some(at) = RESET.iter().position(|&(_, done)| done == pc) {
                let (offset, done) = RESET[at + 1];
                cpu.eax = screen.wrapping_add(offset);
                return mem.call(cpu, 0x22_eb18, done);
            }
            let next = 1 + HIDDEN.iter().take_while(|&&(_, done)| done != pc).count();
            hide_list(cpu, mem, next, HIDDEN[next])
        }
    }
}

fn hide_list(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    index: usize,
    (offset, done): (u32, u32),
) -> Outcome {
    let list = cpu.edi.wrapping_add(offset);
    // The second list is addressed through ESI, which stays on it.
    if index == 1 {
        cpu.esi = list;
        cpu.eax = mem.u32(cpu.esi)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ecx = cpu.esi;
    } else {
        cpu.ecx = list;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
    }
    virtual_call(cpu, mem, cpu.eax, 0x48, done)
}

/// The stack block naming the six lists for the screen's setup.
fn report_bindings(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(local(cpu, -4), cpu.eax)?;
    for (offset, slot) in [
        (0xc94, -0x5c),
        (0x1b50, -0x4c),
        (0x2a0c, -0x3c),
        (0x38c8, -0x2c),
        (0x4788, -0x1c),
    ] {
        cpu.eax = cpu.edi.wrapping_add(offset);
        mem.set_u32(local(cpu, slot), cpu.eax)?;
        if slot == -0x5c {
            cpu.ebx = logic(cpu, 0);
        }
    }
    cpu.eax = cpu.edi.wrapping_add(0x5644);
    cpu.esi = cpu.edi.wrapping_add(0x610);
    mem.set_u32(local(cpu, -0xc), cpu.eax)?;
    cpu.eax = cpu.edi.wrapping_add(0x684);
    mem.set_u32(local(cpu, -0x6c), cpu.esi)?;
    mem.set_u32(local(cpu, -0x68), 6)?;
    for slot in [
        -0x64, -0x60, -0x58, -0x54, -0x50, -0x48, -0x44, -0x40, -0x38, -0x34, -0x30, -0x28, -0x24,
        -0x20, -0x18, -0x14, -0x10, -8,
    ] {
        mem.set_u32(local(cpu, slot), cpu.ebx)?;
    }
    Ok(())
}

fn report_first_list(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let screen = cpu.edi;
    let shown = mem.u32(screen.wrapping_add(0x694))?;
    cmp(cpu, shown, cpu.ebx);
    mem.set_u32(screen.wrapping_add(0x5ef4), cpu.eax)?;
    if shown == cpu.ebx {
        push(cpu, mem, 3)?;
        cpu.ecx = screen;
        return mem.call(cpu, 0x22_e957, 0x23_35b0);
    }
    let count = mem.u32(0x51_ec0c)?;
    cmp(cpu, count, cpu.ebx);
    let (header, done) = if count as i32 > cpu.ebx as i32 {
        cpu.esi = screen.wrapping_add(0x684);
        (0xc94, 0x23_3583)
    } else {
        (0x1b50, 0x23_3599)
    };
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.eax = screen.wrapping_add(header);
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.esi;
    virtual_call(cpu, mem, cpu.edx, 0x1c, done)
}

fn report_initialized(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the screen: picks the focused list's header and help text.
fn report_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_35b7 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x14);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x680))?;
            cpu.ebx = logic(cpu, 0);
            cmp(cpu, cpu.eax, cpu.ebx);
            if cpu.eax == cpu.ebx {
                return report_refresh(cpu, mem);
            }
            mem.call(cpu, 0x5_92f0, 0x23_35d6)
        }
        0x23_35d6 => report_focus(cpu, mem),
        0x23_369c => {
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            mem.call(cpu, 0x6_c7e0, 0x23_36a4)
        }
        0x23_36a4 => {
            if zero8(cpu, cpu.eax) {
                return report_help(cpu, mem, true);
            }
            mem.call(cpu, 0x19_9994, 0x23_36ad)
        }
        0x23_36ad => {
            if !zero8(cpu, cpu.eax) {
                return report_help(cpu, mem, true);
            }
            mem.call(cpu, 0x19_99b3, 0x23_36b6)
        }
        0x23_36b6 => {
            let split = !zero8(cpu, cpu.eax);
            report_help(cpu, mem, split)
        }
        0x23_36d0 => {
            cpu.eax = mem.u32(local(cpu, -4))?;
            cmp(cpu, cpu.eax, cpu.ebx);
            cpu.edi = pop(cpu, mem)?;
            if cpu.eax != cpu.ebx {
                let count = mem.u32(0x51_ec08)?;
                cmp(cpu, count, cpu.ebx);
                cpu.ecx = set_low(cpu.ecx, u8::from(count as i32 <= cpu.ebx as i32));
                mem.set_u8(cpu.eax.wrapping_add(0x6e), cpu.ecx as u8)?;
            }
            report_refresh(cpu, mem)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn report_refresh(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x22_e391, 0x23_36eb)
}

/// AL whether the report can be left; EDI ends as the focused help's row.
fn report_focus(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut leaving = false;
    if zero8(cpu, cpu.eax) {
        let fading = mem.u8(cpu.esi.wrapping_add(0x5ef0))?;
        cmp8(cpu, fading.into(), cpu.ebx);
        leaving = fading == cpu.ebx as u8;
    }
    if leaving {
        let value = cpu.eax as u8;
        inc8_flags(cpu, value);
        cpu.eax = set_low(cpu.eax, value.wrapping_add(1));
    } else {
        cpu.eax = set_low(cpu.eax, 0);
        logic8(cpu, 0);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = cpu.esi.wrapping_add(0x684);
    cpu.edi = logic(cpu, 0);
    cmp(cpu, cpu.ecx, cpu.ebx);
    mem.set_u32(local(cpu, -4), cpu.ebx)?;
    for (slot, help) in [
        (-0x14, 0x1d00_0764),
        (-0x10, 0x1600_0763),
        (-0xc, 0x0d00_0766),
        (-8, 0x0600_0765),
    ] {
        mem.set_u32(local(cpu, slot), help)?;
    }
    if focused(cpu, mem)? {
        let al = cpu.eax as u8;
        sub_flags(cpu, 0, al.into(), 8);
        cpu.eax = set_low(cpu.eax, al.wrapping_neg());
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, 4)?;
        cpu.eax = borrow(cpu);
        cpu.eax = add(cpu, cpu.eax, 3);
        cpu.edi = cpu.eax;
        return report_header(cpu, mem);
    }
    // The two team lists share one header, the two after them another.
    for (offset, header) in [
        (0x1540, 6),
        (0x23fc, 6),
        (0x32b8, 4),
        (0x4178, 4),
        (0x5034, 6),
    ] {
        cpu.ecx = cpu.esi.wrapping_add(offset);
        cmp(cpu, cpu.ecx, cpu.ebx);
        if focused(cpu, mem)? {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, header)?;
            cpu.edx = logic(cpu, 0);
            cmp8(cpu, cpu.eax, cpu.ebx);
            cpu.edx = set_low(cpu.edx, u8::from(cpu.eax as u8 == cpu.ebx as u8));
            cpu.edi = cpu.edx;
            return report_header(cpu, mem);
        }
    }
    mem.call(cpu, 0x6_c7e0, 0x23_36a4)
}

/// `cmp ecx, ebx; je; cmp ecx, [esi+0x680]`, the first compare already done.
fn focused(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    if cpu.ecx == cpu.ebx {
        return Ok(false);
    }
    let focus = mem.u32(cpu.esi.wrapping_add(0x680))?;
    cmp(cpu, cpu.ecx, focus);
    Ok(cpu.ecx == focus)
}

fn report_header(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 6)?;
    mem.call(cpu, 0x22_edb8, 0x23_369c)
}

fn report_help(cpu: &mut CpuAbi, mem: &mut Guest, offline: bool) -> Outcome {
    if offline {
        cmp(cpu, cpu.edi, 2);
        if (cpu.edi as i32) < 2 {
            cpu.edi = inc(cpu, cpu.edi);
            cpu.edi = inc(cpu, cpu.edi);
        }
    }
    let slot = local(cpu, -0x14).wrapping_add(cpu.edi.wrapping_mul(4));
    push_at(cpu, mem, slot)?;
    cpu.edi = cpu.esi.wrapping_add(0x338);
    mem.call(cpu, 0x25_3b1a, 0x23_36d0)
}

/// ECX the screen, `[esp+4]` the event.
fn report_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_36ef => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            let kind = mem.u32(cpu.esi)?;
            cmp(cpu, kind, 5);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if kind == 5 {
                return mem.call(cpu, 0x23_3792, 0x23_3701);
            }
            pass_event(cpu, mem)
        }
        0x23_3701 => pass_event(cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn pass_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edi;
    mem.call(cpu, 0x23_00ea, 0x23_3709)
}

fn party_member_left(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_3786 {
        push(cpu, mem, 0)?;
        return mem.call(cpu, 0x19_9e2e, 0x23_378d);
    }
    cpu.eax = set_low(cpu.eax, 1);
    mem.ret(cpu, 4)
}

/// EDI the screen, ESI the button event.
fn report_button(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_3792 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic8(cpu, 0);
            return mem.call(cpu, 0x5_92f0, 0x23_379a);
        }
        0x23_379a => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(8))?;
            cpu.ecx = dec(cpu, cpu.ecx);
            let mut handled = cpu.ecx == 0;
            if !handled {
                sub_flags(cpu, cpu.ecx, 0xc, 32);
                cpu.ecx = cpu.ecx.wrapping_sub(0xc);
                handled = cpu.ecx == 0;
            }
            if handled {
                cpu.ebx = logic(cpu, 0);
                cpu.ecx = logic(cpu, 0);
                cpu.ebx = inc(cpu, cpu.ebx);
                let fading = mem.u8(cpu.edi.wrapping_add(0x5ef0))?;
                cmp8(cpu, fading.into(), cpu.ecx);
                if fading == cpu.ecx as u8 {
                    cmp8(cpu, cpu.eax, cpu.ecx);
                    if cpu.eax as u8 == cpu.ecx as u8 {
                        push(cpu, mem, cpu.ecx)?;
                        push(cpu, mem, cpu.ecx)?;
                        cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
                        cpu.eax = cpu.ebx;
                        push(cpu, mem, 0x23_3786)?;
                        cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
                        for value in [cpu.eax, 4, 0x98, 3] {
                            push(cpu, mem, value)?;
                        }
                        return mem.call(cpu, 0x19_b5af, 0x23_37e5);
                    }
                    return mem.call(cpu, 0x19_a942, 0x23_37c6);
                }
                push(cpu, mem, 3)?;
                cpu.ecx = cpu.edi;
                return mem.call(cpu, 0x22_e957, 0x23_37bb);
            }
        }
        _ => {}
    }
    answer_bl(cpu, mem, 0)
}

// The scoreboard lists.

/// The list constructors that wrap a shared one: EAX the object, `[esp+4]`
/// up. `[entry, list, built]`.
fn wrapping_construct(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, header, list]: [u32; 3],
    vtable: u32,
) -> Outcome {
    if pc == entry {
        frame(cpu, mem)?;
        push(cpu, mem, cpu.edi)?;
        push_local(cpu, mem, 0x14)?;
        cpu.edi = cpu.eax;
        for offset in [0x10, 0xc, 8] {
            push_local(cpu, mem, offset)?;
        }
        return mem.call(cpu, 0x22_f5ca, header);
    }
    if pc == header {
        let screen = mem.u32(local(cpu, 8))?;
        // The summary list takes no flag.
        let flagged = list != 0x23_4169;
        if flagged {
            cmp(cpu, screen, 0xb9);
        }
        push_local(cpu, mem, 0x14)?;
        if flagged {
            cpu.eax = set_low(cpu.eax, u8::from(screen == 0xb9));
            mem.set_u32(cpu.edi, vtable)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.edi.wrapping_add(0x610);
        } else {
            cpu.eax = cpu.edi.wrapping_add(0x610);
            mem.set_u32(cpu.edi, vtable)?;
        }
        let done = match list {
            0x23_4169 => 0x23_3814,
            0x23_42ac => 0x23_38c8,
            0x23_44cc => 0x23_3a77,
            0x23_469d => 0x23_3b7a,
            0x23_47ef => 0x23_3c2e,
            _ => 0x23_3ce2,
        };
        return mem.call(cpu, list, done);
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn summary_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_37e9, 0x23_3800, 0x23_4169];
    wrapping_construct(pc, cpu, mem, steps, 0x45_93c0)
}

fn kills_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_3892, 0x23_38a9, 0x23_42ac];
    wrapping_construct(pc, cpu, mem, steps, 0x45_9890)
}

fn versus_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_3a41, 0x23_3a58, 0x23_44cc];
    wrapping_construct(pc, cpu, mem, steps, 0x45_97b0)
}

fn medals_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_3b44, 0x23_3b5b, 0x23_469d];
    wrapping_construct(pc, cpu, mem, steps, 0x45_9430)
}

fn hits_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_3bf8, 0x23_3c0f, 0x23_47ef];
    wrapping_construct(pc, cpu, mem, steps, 0x45_9900)
}

fn objective_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_3cac, 0x23_3cc3, 0x23_4a5a];
    wrapping_construct(pc, cpu, mem, steps, 0x45_9820)
}

// The column headers: each list asks for its header's text widgets and labels
// the ones it finds.

/// `call 0x22edb8` for child `index` of kind 6, with `zero` the register or
/// immediate pushed as the last argument.
fn header_widget(cpu: &mut CpuAbi, mem: &mut Guest, index: u32, resume: u32) -> Outcome {
    push(cpu, mem, 0)?;
    push(cpu, mem, index)?;
    push(cpu, mem, 6)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x22_edb8, resume)
}

/// `push text; call 0x253b1a`, EDI the widget.
fn label(cpu: &mut CpuAbi, mem: &mut Guest, text: u32, resume: u32) -> Outcome {
    push(cpu, mem, text)?;
    mem.call(cpu, 0x25_3b1a, resume)
}

fn show(mem: &mut Guest, widget: u32) -> Result<(), GuestFault> {
    mem.set_u8(widget.wrapping_add(0x6e), 1)
}

/// ECX the list: three columns, held in EDI, EBX and ESI.
/// `[entry, reset, three widgets, three labels]`.
fn three_columns(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    steps: [u32; 8],
    texts: [u32; 3],
) -> Outcome {
    let [entry, reset, first, second, third, labeled, middle, last] = steps;
    if pc == entry {
        for value in [cpu.ebx, cpu.esi, cpu.edi] {
            push(cpu, mem, value)?;
        }
        cpu.esi = cpu.ecx;
        return mem.call(cpu, 0x22_e315, reset);
    }
    if pc == reset {
        return header_widget(cpu, mem, 0, first);
    }
    if pc == first {
        push(cpu, mem, 0)?;
        push(cpu, mem, 1)?;
        push(cpu, mem, 6)?;
        cpu.ecx = cpu.esi;
        cpu.edi = cpu.eax;
        return mem.call(cpu, 0x22_edb8, second);
    }
    if pc == second {
        push(cpu, mem, 0)?;
        push(cpu, mem, 2)?;
        push(cpu, mem, 6)?;
        cpu.ecx = cpu.esi;
        cpu.ebx = cpu.eax;
        return mem.call(cpu, 0x22_edb8, third);
    }
    if pc == third {
        let found = logic(cpu, cpu.edi) != 0;
        cpu.esi = cpu.eax;
        if found {
            return label(cpu, mem, texts[0], labeled);
        }
    } else if pc == labeled {
        show(mem, cpu.edi)?;
    } else if pc == middle {
        show(mem, cpu.ebx)?;
    } else {
        debug_assert_eq!(pc, last);
        show(mem, cpu.esi)?;
        return columns_end(cpu, mem);
    }
    if pc == third || pc == labeled {
        if logic(cpu, cpu.ebx) != 0 {
            push(cpu, mem, texts[1])?;
            cpu.edi = cpu.ebx;
            return mem.call(cpu, 0x25_3b1a, middle);
        }
    }
    if logic(cpu, cpu.esi) != 0 {
        push(cpu, mem, texts[2])?;
        cpu.edi = cpu.esi;
        return mem.call(cpu, 0x25_3b1a, last);
    }
    columns_end(cpu, mem)
}

fn columns_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn summary_columns(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [
        0x23_381b, 0x23_3825, 0x23_3832, 0x23_3841, 0x23_3850, 0x23_3860, 0x23_3874, 0x23_3888,
    ];
    three_columns(pc, cpu, mem, steps, [0x0400_0278, 0x0500_0733, 0x0500_0735])
}

fn medal_columns(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [
        0x23_3b81, 0x23_3b8b, 0x23_3b98, 0x23_3ba7, 0x23_3bb6, 0x23_3bc6, 0x23_3bda, 0x23_3bee,
    ];
    three_columns(pc, cpu, mem, steps, [0x0600_0734, 0x0a00_073a, 0x0d00_073b])
}

fn hit_columns(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [
        0x23_3c35, 0x23_3c3f, 0x23_3c4c, 0x23_3c5b, 0x23_3c6a, 0x23_3c7a, 0x23_3c8e, 0x23_3ca2,
    ];
    three_columns(pc, cpu, mem, steps, [0x0600_0734, 0x0c00_073f, 0x0a00_0740])
}

/// ECX the list: five columns, the middle three held on the stack.
/// `resumes` are the reset, the five widgets and the five labels.
fn five_columns(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    resumes: [u32; 11],
    texts: [u32; 5],
) -> Outcome {
    if pc == entry {
        frame(cpu, mem)?;
        reserve(cpu, 0xc);
        for value in [cpu.ebx, cpu.esi, cpu.edi] {
            push(cpu, mem, value)?;
        }
        cpu.esi = cpu.ecx;
        return mem.call(cpu, 0x22_e315, resumes[0]);
    }
    let step = resumes.iter().position(|&at| at == pc).unwrap_or(10);
    match step {
        0 => {
            cpu.ebx = logic(cpu, 0);
            header_widget(cpu, mem, 0, resumes[1])
        }
        1..=4 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, step as u32)?;
            push(cpu, mem, 6)?;
            cpu.ecx = cpu.esi;
            if step == 1 {
                cpu.edi = cpu.eax;
            } else {
                mem.set_u32(local(cpu, -4 * (step as i32 - 1)), cpu.eax)?;
            }
            mem.call(cpu, 0x22_edb8, resumes[step + 1])
        }
        5 => {
            cmp(cpu, cpu.edi, cpu.ebx);
            cpu.esi = cpu.eax;
            if cpu.edi != cpu.ebx {
                return label(cpu, mem, texts[0], resumes[6]);
            }
            five_column(cpu, mem, 1, resumes, texts)
        }
        6..=9 => {
            show(mem, cpu.edi)?;
            five_column(cpu, mem, step - 5, resumes, texts)
        }
        _ => {
            show(mem, cpu.esi)?;
            five_end(cpu, mem)
        }
    }
}

/// Labels the first column found from `column` on.
fn five_column(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    column: usize,
    resumes: [u32; 11],
    texts: [u32; 5],
) -> Outcome {
    for column in column..4 {
        cpu.edi = mem.u32(local(cpu, -4 * column as i32))?;
        cmp(cpu, cpu.edi, cpu.ebx);
        if cpu.edi != cpu.ebx {
            return label(cpu, mem, texts[column], resumes[6 + column]);
        }
    }
    cmp(cpu, cpu.esi, cpu.ebx);
    if cpu.esi != cpu.ebx {
        push(cpu, mem, texts[4])?;
        cpu.edi = cpu.esi;
        return mem.call(cpu, 0x25_3b1a, resumes[10]);
    }
    five_end(cpu, mem)
}

fn five_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn versus_columns(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let resumes = [
        0x23_3a8e, 0x23_3a9b, 0x23_3aa9, 0x23_3ab8, 0x23_3ac7, 0x23_3ad6, 0x23_3ae6, 0x23_3afb,
        0x23_3b10, 0x23_3b25, 0x23_3b39,
    ];
    let texts = [
        0x0600_0734,
        0x0500_0739,
        0x0700_0737,
        0x0600_0738,
        0x0800_073c,
    ];
    five_columns(pc, cpu, mem, 0x23_3a7e, resumes, texts)
}

fn objective_columns(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let resumes = [
        0x23_3d17, 0x23_3d24, 0x23_3d32, 0x23_3d41, 0x23_3d50, 0x23_3d5f, 0x23_3d6f, 0x23_3d84,
        0x23_3d99, 0x23_3dae, 0x23_3dc2,
    ];
    let texts = [
        0x0600_0734,
        0x0900_075a,
        0x0b00_075b,
        0x0e00_075c,
        0x0a00_075d,
    ];
    five_columns(pc, cpu, mem, 0x23_3d07, resumes, texts)
}

/// The game type, its two texts and the call after the first label.
const KILL_TEXTS: [(u32, u32, u32, u32); 7] = [
    (2, 0x0800_0723, 0x0a00_0724, 0x23_3990),
    (1, 0x0a00_0725, 0x0c00_0726, 0x23_39ab),
    (3, 0x0d00_072a, 0x0f00_072b, 0x23_39c3),
    (4, 0x0d00_0728, 0x0f00_0729, 0x23_39db),
    (7, 0x0c00_072d, 0x0d00_072e, 0x23_39f3),
    (8, 0x0b00_072f, 0x0a00_0730, 0x23_3a0b),
    (9, 0x0a00_0731, 0x0a00_0732, 0x23_3a23),
];

/// The kills list: five columns, the middle three held on the stack. Its
/// last two headers depend on the game type at `0x50224c`.
fn kill_columns(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_38cf => {
            reserve(cpu, 0xc);
            for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.ecx;
            mem.call(cpu, 0x22_e315, 0x23_38dd)
        }
        0x23_38dd => {
            cpu.ebx = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 6)?;
            cpu.ebp = pop(cpu, mem)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x22_edb8, 0x23_38ec)
        }
        0x23_38ec => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ecx = cpu.esi;
            cpu.edi = cpu.eax;
            mem.call(cpu, 0x22_edb8, 0x23_38f9)
        }
        0x23_38f9 => kill_widget(cpu, mem, 4, 0x1c, 0x23_3908),
        0x23_3908 => kill_widget(cpu, mem, 2, 0x20, 0x23_3917),
        0x23_3917 => kill_widget(cpu, mem, 3, 0x24, 0x23_3926),
        0x23_3926 => {
            cmp(cpu, cpu.edi, cpu.ebx);
            cpu.esi = cpu.eax;
            if cpu.edi != cpu.ebx {
                return label(cpu, mem, 0x0600_0734, 0x23_3936);
            }
            kill_column(cpu, mem, 1)
        }
        0x23_3936 => {
            show(mem, cpu.edi)?;
            kill_column(cpu, mem, 1)
        }
        0x23_394c => {
            show(mem, cpu.edi)?;
            kill_column(cpu, mem, 2)
        }
        0x23_3962 => {
            show(mem, cpu.edi)?;
            kill_game_columns(cpu, mem)
        }
        0x23_3a2f => {
            show(mem, cpu.ebp)?;
            show(mem, cpu.esi)?;
            kills_end(cpu, mem)
        }
        _ => {
            let second = KILL_TEXTS
                .iter()
                .find(|row| row.3 == pc)
                .map_or(0, |row| row.2);
            push(cpu, mem, second)?;
            cpu.edi = cpu.esi;
            mem.call(cpu, 0x25_3b1a, 0x23_3a2f)
        }
    }
}

fn kill_widget(cpu: &mut CpuAbi, mem: &mut Guest, index: u32, slot: u32, resume: u32) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, index)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ecx = cpu.esi;
    mem.set_u32(cpu.esp.wrapping_add(slot), cpu.eax)?;
    mem.call(cpu, 0x22_edb8, resume)
}

/// Labels the second or third column, then the game type's two.
fn kill_column(cpu: &mut CpuAbi, mem: &mut Guest, column: u32) -> Outcome {
    if column == 1 {
        cpu.edi = stack(cpu, mem, 0x10)?;
        cmp(cpu, cpu.edi, cpu.ebx);
        if cpu.edi != cpu.ebx {
            return label(cpu, mem, 0x0500_0733, 0x23_394c);
        }
    }
    cpu.edi = stack(cpu, mem, 0x14)?;
    cmp(cpu, cpu.edi, cpu.ebx);
    if cpu.edi != cpu.ebx {
        return label(cpu, mem, 0x0500_0735, 0x23_3962);
    }
    kill_game_columns(cpu, mem)
}

fn kill_game_columns(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebp = stack(cpu, mem, 0x18)?;
    cmp(cpu, cpu.ebp, cpu.ebx);
    if cpu.ebp == cpu.ebx {
        return kills_end(cpu, mem);
    }
    cmp(cpu, cpu.esi, cpu.ebx);
    if cpu.esi == cpu.ebx {
        return kills_end(cpu, mem);
    }
    cpu.eax = mem.u32(0x50_224c)?;
    for (game, first, _, done) in KILL_TEXTS {
        cmp(cpu, cpu.eax, game);
        if cpu.eax == game {
            push(cpu, mem, first)?;
            cpu.edi = cpu.ebp;
            return mem.call(cpu, 0x25_3b1a, done);
        }
    }
    show(mem, cpu.ebp)?;
    show(mem, cpu.esi)?;
    kills_end(cpu, mem)
}

fn kills_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_flags(cpu, cpu.esp, 0xc);
    cpu.esp = cpu.esp.wrapping_add(0xc);
    mem.ret(cpu, 4)
}

// List setup, keys and the postgame's members.

/// EAX the count, ESI the list, `[esp+4..]` what it draws with.
fn list_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let count = |mem: &Guest, list: u32| mem.u32(list.wrapping_add(0x8a4));
    match pc {
        0x23_3dcd => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            push_at(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            cpu.ebx = cpu.eax;
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x24_bb00, 0x23_3ddc)
        }
        0x23_3ddc => {
            for value in [0x24_abae, 0x10, 0x80] {
                push(cpu, mem, value)?;
            }
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(cpu.esi, 0x45_9560)?;
            mem.call(cpu, 0x2_0670, 0x23_3dfa)
        }
        0x23_3dfa => {
            cpu.ecx = set_low(cpu.ecx, stack(cpu, mem, 0xc)? as u8);
            cpu.edi = cpu.esi.wrapping_add(0x888);
            cpu.eax = logic(cpu, 0);
            cmp(cpu, cpu.ebx, cpu.eax);
            for (offset, value) in [
                (8, 0),
                (4, 0),
                (0xc, 0),
                (0, 0x45_bdb0),
                (0x10, cpu.esi),
                (0x14, 0x23_4c5f),
            ] {
                mem.set_u32(cpu.edi.wrapping_add(offset), value)?;
            }
            mem.set_u8(cpu.esi.wrapping_add(0x8a0), cpu.ecx as u8)?;
            cpu.ecx = stack(cpu, mem, 0x10)?;
            mem.set_u32(cpu.esi.wrapping_add(0x8a4), cpu.ebx)?;
            mem.set_u32(cpu.esi.wrapping_add(0x8a8), cpu.ecx)?;
            if cpu.ebx as i32 <= 0 {
                return list_listen(cpu, mem);
            }
            push(cpu, mem, 4)?;
            push(cpu, mem, 0x45_9970)?;
            cpu.eax = cpu.ebx;
            mem.call(cpu, 0x1a_480d, 0x23_3e47)
        }
        0x23_3e47 => {
            cpu.ebx = logic(cpu, 0);
            cmp(cpu, cpu.eax, cpu.ebx);
            mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
            if cpu.eax == cpu.ebx {
                return list_listen(cpu, mem);
            }
            mem.call(cpu, 0x16_b790, 0x23_3e55)
        }
        0x23_3e55 => {
            let items = count(mem, cpu.esi)?;
            cmp(cpu, items, cpu.ebx);
            if items as i32 <= cpu.ebx as i32 {
                return list_listen(cpu, mem);
            }
            list_item(cpu, mem)
        }
        0x23_3e65 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.eax = logic(cpu, cpu.eax & 0xffff);
                let slot = cpu
                    .ecx
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(2);
                put_word(mem, slot, cpu.ebx as u16)?;
            }
            cpu.ebx = inc(cpu, cpu.ebx);
            let items = count(mem, cpu.esi)?;
            cmp(cpu, cpu.ebx, items);
            if (cpu.ebx as i32) < items as i32 {
                return list_item(cpu, mem);
            }
            list_listen(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

fn list_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x70))?;
    mem.call(cpu, 0x16_b840, 0x23_3e65)
}

fn list_listen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.esi.wrapping_add(0x84);
    cpu.edx = cpu.edi;
    mem.call(cpu, 0x22_f4cd, 0x23_3e90)
}

fn list_key_allowed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 0);
    logic8(cpu, 0);
    let blocked = mem.u8(cpu.ecx.wrapping_add(0x8a0))?;
    cmp8(cpu, blocked.into(), cpu.eax);
    if blocked != cpu.eax as u8 {
        return mem.ret(cpu, 4);
    }
    Ok(TransferAbi::jump(0x24_c3f8))
}

/// ECX a list's key handler, `[esp+4]` the item.
fn list_selected(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_3ea9 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x10))?;
            logic(cpu, cpu.eax);
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x10))?;
            cpu.ebx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
            if cpu.eax == 0 {
                return selected_end(cpu, mem);
            }
            let focus = mem.u32(cpu.ebx.wrapping_add(0x680))?;
            cmp(cpu, cpu.eax, focus);
            if cpu.eax != focus {
                return selected_end(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0x10)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x70))?;
            cpu.edi = logic(cpu, cpu.edi & 0xffff);
            let items = mem.u32(cpu.esi.wrapping_add(0x8a4))?;
            cmp(cpu, cpu.edi, items);
            if cpu.edi as i32 >= items as i32 {
                return selected_restore(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x58, 0x23_3ee4)
        }
        0x23_3ee4 => {
            let handled = mem.u32(cpu.esi.wrapping_add(0x8a8))?;
            cmp(cpu, handled, 0);
            if handled != 0 {
                return selected_restore(cpu, mem);
            }
            let fading = mem.u8(cpu.ebx.wrapping_add(0x5ef0))?;
            cmp8(cpu, fading.into(), 0);
            if fading != 0 {
                cpu.ecx = cpu.ebp;
                return mem.call(cpu, 0x25_1963, 0x23_3efd);
            }
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x23_3fd5, 0x23_3f08)
        }
        _ => selected_restore(cpu, mem),
    }
}

fn selected_restore(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    selected_end(cpu, mem)
}

fn selected_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX the player, `[esp+4]` the list row's data: draws its name plate.
fn player_plate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let player = |cpu: &CpuAbi, offset: u32| cpu.ebx.wrapping_add(offset);
    match pc {
        0x23_3f0f => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x74);
            reserve(cpu, 0x84);
            let flags = local(cpu, -0x10);
            mem.u32(flags)?;
            mem.set_u32(flags, 0)?;
            logic_flags(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            cpu.ebx = imul(cpu, cpu.ebx, 0x114);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = player(cpu, 0x55_cbf0);
            mem.call(cpu, 0x6_4c70, 0x23_3f34)
        }
        0x23_3f34 => {
            logic8(cpu, cpu.eax);
            mem.set_u8(local(cpu, 0x73), cpu.eax as u8)?;
            if cpu.eax as u8 == 0 {
                return plate_name(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x19_adca, 0x23_3f41)
        }
        0x23_3f41 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return plate_name(cpu, mem);
            }
            mem.call(cpu, 0x19_ab77, 0x23_3f4b)
        }
        0x23_3f4b => plate_name(cpu, mem),
        0x23_3f5a => {
            cpu.esi = player(cpu, 0x55_cbc0);
            cpu.edi = local(cpu, 0x38);
            for _ in 0..4 {
                move_word(cpu, mem)?;
            }
            let flags = local(cpu, -0x10);
            for bits in [2, 1, 4] {
                let value = mem.u32(flags)? | bits;
                mem.set_u32(flags, value)?;
                logic_flags(cpu, value);
            }
            let value = mem.u8(flags)? | 0x80;
            mem.set_u8(flags, value)?;
            logic8(cpu, value.into());
            let known = mem.u8(local(cpu, 0x73))?;
            cmp8(cpu, known.into(), 0);
            cpu.eax = player(cpu, 0x55_caf0);
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            cpu.eax = set_word(cpu.eax, read_word(mem, player(cpu, 0x55_cb62))?);
            put_word(mem, local(cpu, 0x4c), cpu.eax as u16)?;
            cpu.eax = set_low(cpu.eax, mem.u8(player(cpu, 0x55_cb64))?);
            mem.set_u8(local(cpu, 0x4f), cpu.eax as u8)?;
            if known == 0 {
                // Unknown to the session: white in place of the emblem colour.
                let white = mem.u32(0x44_ae90)?;
                cpu.xmm[0] = u128::from(white).to_le_bytes();
                for offset in [0x64, 0x68, 0x6c] {
                    mem.set_u32(local(cpu, offset), white)?;
                }
                cpu.esi = local(cpu, 0x64);
                cpu.edi = local(cpu, 0x58);
                for _ in 0..3 {
                    move_word(cpu, mem)?;
                }
                let slot = local(cpu, -0xf);
                let value = mem.u8(slot)? | 2;
                mem.set_u8(slot, value)?;
                logic8(cpu, value.into());
            }
            push(cpu, mem, 1)?;
            push_local(cpu, mem, 0x7c)?;
            cpu.eax = local(cpu, -0x10);
            mem.call(cpu, 0x22_f042, 0x23_3fcb)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            add_flags(cpu, cpu.ebp, 0x74);
            cpu.ebp = cpu.ebp.wrapping_add(0x74);
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn plate_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x55_cb68))?;
    cpu.eax = local(cpu, -0x10);
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x2b_01a2, 0x23_3f5a)
}

/// EAX the player, `[esp+4]` the list, `[esp+8]` the input: opens the
/// player's options.
fn player_options(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_3fd5 => {
            cpu.ecx = stack(cpu, mem, 8)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            for value in [0, 0, 8] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x22_edb8, 0x23_3fe8)
        }
        0x23_3fe8 => {
            cpu.edi = cpu.eax;
            if logic(cpu, cpu.edi) == 0 {
                return options_end(cpu, mem);
            }
            cpu.esi = imul(cpu, cpu.esi, 0x114);
            cpu.esi = add(cpu, cpu.esi, 0x55_cbf0);
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x19_ad9c, 0x23_4000)
        }
        0x23_4000 => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                cpu.ecx = stack(cpu, mem, 0x10)?;
                return mem.call(cpu, 0x25_1963, 0x23_4037);
            }
            mem.call(cpu, 0x5_3b40, 0x23_400c)
        }
        0x23_400c => {
            if !zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x5_3750, 0x23_4015);
            }
            push(cpu, mem, 2)?;
            cpu.edx = pop(cpu, mem)?;
            options_show(cpu, mem)
        }
        0x23_4015 => {
            let answer = cpu.eax as u8;
            sub_flags(cpu, 0, answer.into(), 8);
            cpu.eax = set_low(cpu.eax, answer.wrapping_neg());
            cpu.eax = borrow(cpu);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.edx = cpu.eax;
            options_show(cpu, mem)
        }
        0x23_4028 => {
            mem.set_u8(cpu.edi.wrapping_add(0x6e), 1)?;
            options_end(cpu, mem)
        }
        _ => options_end(cpu, mem),
    }
}

fn options_show(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.edi;
    mem.call(cpu, 0x2b_0a14, 0x23_4028)
}

fn options_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// ECX the list, `[esp+4]` the input, `[esp+8]` the row: joins the
/// selected player's session.
fn join_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_403c => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x70);
            reserve(cpu, 0x98);
            cpu.eax = mem.u32(local(cpu, 0x7c))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.eax)?;
            cpu.eax = mem.u32(local(cpu, 0x78))?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.esi;
            cpu.edx = local(cpu, -0x20);
            cpu.ebx = cpu.ecx;
            cpu.edi = logic(cpu, cpu.edi & 0xffff);
            mem.call(cpu, 0x18_ff47, 0x23_4069)
        }
        0x23_4069 => {
            let blocked = mem.u8(cpu.ebx.wrapping_add(0x8a0))?;
            cmp8(cpu, blocked.into(), 0);
            if blocked != 0 {
                return join_end(cpu, mem);
            }
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                return join_end(cpu, mem);
            }
            mem.call(cpu, 0x6_c7e0, 0x23_4084)
        }
        0x23_4084 => {
            if zero8(cpu, cpu.eax) {
                return join_end(cpu, mem);
            }
            mem.call(cpu, 0x19_9994, 0x23_4091)
        }
        0x23_4091 => {
            if !zero8(cpu, cpu.eax) {
                return join_end(cpu, mem);
            }
            mem.call(cpu, 0x19_99b3, 0x23_409e)
        }
        0x23_409e => {
            if !zero8(cpu, cpu.eax) {
                return join_end(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 0x78))?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            mem.call(cpu, 0x19_00a5, 0x23_40b3)
        }
        0x23_40b3 => {
            if !zero8(cpu, cpu.eax) {
                return join_end(cpu, mem);
            }
            cpu.ebx = cpu.edi;
            cpu.ebx = imul(cpu, cpu.ebx, 0x114);
            cpu.esi = cpu.ebx.wrapping_add(0x55_cbf0);
            push(cpu, mem, 0)?;
            cpu.edx = local(cpu, -0x20);
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x6_3d00, 0x23_40d5)
        }
        0x23_40d5 => join_request(cpu, mem),
        0x23_411e => {
            push(cpu, mem, 1)?;
            cpu.eax = local(cpu, -0x28);
            push(cpu, mem, cpu.eax)?;
            mem.set_u8(local(cpu, -9), 0)?;
            mem.call(cpu, 0x14_8893, 0x23_412d)
        }
        0x23_412d => {
            cpu.eax = mem.u32(local(cpu, -0x24))?;
            cpu.eax |= mem.u32(local(cpu, -0x20))?;
            if logic(cpu, cpu.eax) == 0 {
                return join_end(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 0x78))?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, 0x2b_7223)?;
            cpu.edx = inc(cpu, cpu.edx);
            cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
            push(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            push(cpu, mem, cpu.edx)?;
            cpu.edx = logic(cpu, 0);
            cpu.ecx = local(cpu, 0x50);
            mem.call(cpu, 0x14_9f49, 0x23_4159)
        }
        0x23_4159 => {
            cpu.eax = cpu.ecx;
            push(cpu, mem, cpu.eax)?;
            let target = mem.u32(local(cpu, 0x6c))?;
            mem.call(cpu, target, 0x23_415f)
        }
        _ => join_end(cpu, mem),
    }
}

/// Builds the session request from the player's address once the player is
/// still joinable.
fn join_request(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if !zero8(cpu, cpu.eax) {
        return join_end(cpu, mem);
    }
    logic(cpu, cpu.edi);
    if (cpu.edi as i32) < 0 {
        return join_end(cpu, mem);
    }
    let count = mem.u32(0x51_ec08)?;
    cmp(cpu, cpu.edi, count);
    if cpu.edi as i32 >= count as i32 {
        return join_end(cpu, mem);
    }
    let state = mem.u8(cpu.ebx.wrapping_add(0x55_cbf8))? & 3;
    logic8(cpu, state.into());
    if state != 0 {
        return join_end(cpu, mem);
    }
    let flags = local(cpu, 0x5c);
    mem.u32(flags)?;
    mem.set_u32(flags, 0)?;
    logic_flags(cpu, 0);
    push(cpu, mem, 0x1e)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.edi = local(cpu, -0x28);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(direction(cpu));
        cpu.ecx -= 1;
    }
    mem.set_u32(local(cpu, -0x28), 1)?;
    cpu.edi = local(cpu, -0x24);
    move_word(cpu, mem)?;
    move_word(cpu, mem)?;
    push(cpu, mem, 0x10)?;
    cpu.eax = cpu.ebx.wrapping_add(0x55_caf0);
    cpu.edx = pop(cpu, mem)?;
    cpu.ecx = local(cpu, -0x18);
    move_word(cpu, mem)?;
    mem.call(cpu, 0x13_fb90, 0x23_411e)
}

fn join_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_flags(cpu, cpu.ebp, 0x70);
    cpu.ebp = cpu.ebp.wrapping_add(0x70);
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn summary_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_4169 {
        push(cpu, mem, cpu.esi)?;
        push_at(cpu, mem, cpu.esp.wrapping_add(8))?;
        cpu.esi = cpu.eax;
        cpu.eax = mem.u32(0x51_ec0c)?;
        push(cpu, mem, 1)?;
        push(cpu, mem, 1)?;
        return mem.call(cpu, 0x23_3dcd, 0x23_417e);
    }
    mem.set_u32(cpu.esi, 0x45_9750)?;
    setup_done(cpu, mem, 4)
}

fn setup_done(cpu: &mut CpuAbi, mem: &mut Guest, pops: u32) -> Outcome {
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, pops)
}

/// EAX the list, `[esp+4]` whether it shows the host's rows.
fn player_list_setup(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, first, second, done]: [u32; 4],
    vtable: u32,
) -> Outcome {
    let shown = if pc == entry {
        let host = mem.u8(cpu.esp.wrapping_add(4))?;
        cmp8(cpu, host.into(), 0);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        if host == 0 {
            return mem.call(cpu, 0x19_9994, first);
        }
        true
    } else if pc == first {
        if zero8(cpu, cpu.eax) {
            return mem.call(cpu, 0x19_99b3, second);
        }
        true
    } else if pc == second {
        !zero8(cpu, cpu.eax)
    } else {
        mem.set_u32(cpu.esi, vtable)?;
        return setup_done(cpu, mem, 8);
    };
    if shown {
        cpu.eax = logic(cpu, 0);
        cpu.eax = set_low(cpu.eax, 1);
    }
    push_at(cpu, mem, cpu.esp.wrapping_add(0xc))?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(0x51_ec08)?;
    mem.call(cpu, 0x23_3dcd, done)
}

fn kills_list_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_42ac, 0x23_42bb, 0x23_42c4, 0x23_42dd];
    player_list_setup(pc, cpu, mem, steps, 0x45_9680)
}

fn versus_list_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_44cc, 0x23_44db, 0x23_44e4, 0x23_44fd];
    player_list_setup(pc, cpu, mem, steps, 0x45_9620)
}

fn hits_list_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_47ef, 0x23_47fe, 0x23_4807, 0x23_4820];
    player_list_setup(pc, cpu, mem, steps, 0x45_9500)
}

fn objective_list_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let steps = [0x23_4a5a, 0x23_4a69, 0x23_4a72, 0x23_4a8b];
    player_list_setup(pc, cpu, mem, steps, 0x45_94a0)
}

fn medals_list_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_469d {
        push(cpu, mem, cpu.esi)?;
        push_at(cpu, mem, cpu.esp.wrapping_add(0xc))?;
        cpu.esi = cpu.eax;
        cpu.eax = mem.u32(0x51_ec08)?;
        push(cpu, mem, 0)?;
        push(cpu, mem, 0)?;
        return mem.call(cpu, 0x23_3dcd, 0x23_46b2);
    }
    cpu.eax = set_low(cpu.eax, mem.u8(cpu.esp.wrapping_add(8))?);
    mem.set_u8(cpu.esi.wrapping_add(0x8ac), cpu.eax as u8)?;
    mem.set_u32(cpu.esi, 0x45_95c0)?;
    setup_done(cpu, mem, 8)
}

fn join_if_listed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let medals = mem.u8(cpu.ecx.wrapping_add(0x8ac))?;
    cmp8(cpu, medals.into(), 0);
    if medals != 0 {
        return mem.ret(cpu, 8);
    }
    Ok(TransferAbi::jump(0x23_403c))
}

fn forward_to_screen(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ecx)?;
    Ok(TransferAbi::jump(mem.u32(cpu.eax.wrapping_add(0x5c))?))
}

// The pregame lobby.

fn lobby_accept(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_0c7d {
        push(cpu, mem, 1)?;
        return mem.call(cpu, 0x14_83c3, 0x23_0c84);
    }
    mem.ret(cpu, 8)
}

/// ECX a team entry: empties it.
fn clear_entry(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ecx;
    let at = cpu.eax.wrapping_add(2);
    mem.read::<2>(at)?;
    put_word(mem, at, u16::MAX)?;
    logic(cpu, u32::MAX);
    mem.set_u8(cpu.eax, 0)?;
    mem.ret(cpu, 0)
}

/// EAX the screen: whether any of its four entries is set.
fn any_entry(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = logic(cpu, 0);
    for offset in [0x814, 0x818, 0x81c, 0x820] {
        let entry = mem.u8(cpu.eax.wrapping_add(offset))?;
        cmp8(cpu, entry.into(), cpu.ecx);
        if entry != cpu.ecx as u8 {
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            return mem.ret(cpu, 0);
        }
    }
    cpu.eax = logic(cpu, 0);
    mem.ret(cpu, 0)
}

fn load_lobby(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_fa4c => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 0x1474)?;
            mem.call(cpu, 0x1a_47fd, 0x24_fa58)
        }
        0x24_fa58 => {
            logic(cpu, cpu.eax);
            cpu.ebx = stack(cpu, mem, 0xc)?;
            if cpu.eax == 0 {
                cpu.edi = logic(cpu, 0);
                return show_lobby(cpu, mem);
            }
            cpu.ecx = logic(cpu, 0);
            cpu.ecx = set_word(cpu.ecx, read_word(mem, cpu.ebx.wrapping_add(2))?);
            push(cpu, mem, cpu.ecx)?;
            push_at(cpu, mem, cpu.ebx.wrapping_add(8))?;
            push_at(cpu, mem, cpu.ebx.wrapping_add(4))?;
            mem.call(cpu, 0x24_fa88, 0x24_fa72)
        }
        0x24_fa72 => {
            cpu.edi = cpu.eax;
            show_lobby(cpu, mem)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn show_lobby(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    mem.call(cpu, 0x14_7f6d, 0x24_fa81)
}

/// EAX the screen.
fn lobby_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let at = |cpu: &CpuAbi, offset: u32| cpu.edi.wrapping_add(offset);
    match pc {
        0x24_fa88 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            push_local(cpu, mem, 0x10)?;
            cpu.edi = cpu.eax;
            push_local(cpu, mem, 0xc)?;
            push_local(cpu, mem, 8)?;
            push(cpu, mem, 0xe)?;
            mem.call(cpu, 0x22_f5ca, 0x24_fa9f)
        }
        0x24_fa9f => {
            push_local(cpu, mem, 0x10)?;
            cpu.ebx = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = at(cpu, 0x610);
            mem.set_u32(cpu.edi, 0x45_a2c0)?;
            mem.call(cpu, 0x25_3c8b, 0x24_fab6)
        }
        0x24_fab6 => {
            push_local(cpu, mem, 0x10)?;
            cpu.eax = at(cpu, 0x710);
            push(cpu, mem, 1)?;
            mem.call(cpu, 0x25_3c8b, 0x24_fac6)
        }
        0x24_fac6 => {
            for value in [0x24_fa12, 4, 4] {
                push(cpu, mem, value)?;
            }
            cpu.eax = at(cpu, 0x814);
            push(cpu, mem, cpu.eax)?;
            mem.set_u8(at(cpu, 0x810), 1)?;
            mem.set_u8(at(cpu, 0x811), 1)?;
            mem.set_u8(at(cpu, 0x812), cpu.ebx as u8)?;
            mem.set_u8(at(cpu, 0x813), cpu.ebx as u8)?;
            mem.call(cpu, 0x2_0670, 0x24_faf5)
        }
        0x24_faf5 => {
            for value in [0x7_f8a0, 6, 0x200] {
                push(cpu, mem, value)?;
            }
            cpu.eax = at(cpu, 0x824);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x2_0670, 0x24_fb0d)
        }
        _ => lobby_fields(cpu, mem),
    }
}

fn lobby_fields(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let screen = cpu.edi;
    let at = |offset: u32| screen.wrapping_add(offset);
    or_minus_one(cpu, mem, at(0x1424))?;
    mem.set_u32(at(0x1428), cpu.ebx)?;
    put_word(mem, at(0x142c), cpu.ebx as u16)?;
    mem.set_u8(at(0x142e), cpu.ebx as u8)?;
    cpu.edx = 0x45_bdb0;
    cpu.ecx = 0x25_0fb3;
    for handler in [0x1430, 0x1448] {
        cpu.eax = at(handler);
        let field = |offset: u32| screen.wrapping_add(handler + offset);
        mem.set_u32(field(8), cpu.ebx)?;
        mem.set_u32(field(4), cpu.ebx)?;
        mem.set_u32(field(0xc), cpu.ebx)?;
        mem.set_u32(field(0x10), screen)?;
        mem.set_u32(field(0), cpu.edx)?;
        mem.set_u32(field(0x14), cpu.ecx)?;
    }
    or_minus_one(cpu, mem, at(0x146c))?;
    mem.set_u8(at(0x1460), cpu.ebx as u8)?;
    mem.set_u32(at(0x1464), cpu.ebx)?;
    mem.set_u8(at(0x1468), cpu.ebx as u8)?;
    mem.set_u32(at(0x1470), cpu.ebx)?;
    cpu.eax = screen;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// EDI the screen.
fn lobby_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_fba2 => {
            cpu.eax = cpu.edi.wrapping_add(0x1448);
            cpu.ecx = cpu.eax.wrapping_add(4);
            cpu.eax = neg(cpu, cpu.eax);
            cpu.eax = borrow(cpu);
            push(cpu, mem, cpu.esi)?;
            cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
            mem.call(cpu, 0x22_f092, 0x24_fbb7)
        }
        0x24_fbb7 => {
            cpu.eax = cpu.edi.wrapping_add(0x1430);
            adjusted_base(cpu);
            mem.call(cpu, 0x22_f092, 0x24_fbcb)
        }
        0x24_fbcb => {
            cpu.esi = cpu.edi.wrapping_add(0x710);
            mem.call(cpu, 0x19_b8b1, 0x24_fbd6)
        }
        0x24_fbd6 => {
            cpu.esi = cpu.edi.wrapping_add(0x610);
            mem.call(cpu, 0x19_b8b1, 0x24_fbe1)
        }
        0x24_fbe1 => {
            cpu.esi = cpu.edi;
            mem.call(cpu, 0x14_73d0, 0x24_fbe8)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// `[esp+4]` the screen: starts or asks to leave.
fn lobby_advance(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_fbea => mem.call(cpu, 0x19_9971, 0x24_fbef),
        0x24_fbef => {
            if zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x25_10e1, 0x24_fc41);
            }
            mem.call(cpu, 0x5_92f0, 0x24_fbf8)
        }
        0x24_fbf8 => {
            if zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 4);
            }
            let ready = mem.u8(0x51_ec98)?;
            cmp8(cpu, ready.into(), 0);
            if ready == 0 {
                return mem.ret(cpu, 4);
            }
            mem.call(cpu, 0x14_8d30, 0x24_fc0a)
        }
        0x24_fc0a => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x19_9e6d, 0x24_fc10)
        }
        0x24_fc10 => {
            if zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 4);
            }
            mem.call(cpu, 0x14_8d30, 0x24_fc19)
        }
        0x24_fc19 => mem.call(cpu, 0x19_a0af, 0x24_fc1e),
        0x24_fc1e => {
            for value in [3, 3, 0] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x18_fa4d, 0x24_fc29)
        }
        0x24_fc29 => mem.call(cpu, 0x19_a78e, 0x24_fc2e),
        0x24_fc2e => {
            if !zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 4);
            }
            push(cpu, mem, 2)?;
            cpu.eax = pop(cpu, mem)?;
            mem.call(cpu, 0x23_6299, 0x24_fc3a)
        }
        0x24_fc41 => {
            if !zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 4);
            }
            cpu.eax = stack(cpu, mem, 4)?;
            mem.set_u8(cpu.eax.wrapping_add(0x142e), 1)?;
            mem.ret(cpu, 4)
        }
        _ => mem.ret(cpu, 4),
    }
}

/// ECX the screen, `[esp+4]` the flags.
fn lobby_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let screen = |cpu: &CpuAbi, offset: u32| cpu.ebx.wrapping_add(offset);
    match pc {
        0x24_fc53 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x74);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = mem.u32(screen(cpu, 0x70))?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x14_80ff, 0x24_fc66)
        }
        0x24_fc66 => {
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            cpu.eax = screen(cpu, 0x710);
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            cpu.eax = logic(cpu, 0);
            cpu.ecx = local(cpu, -0xc);
            mem.set_u32(local(cpu, -0x68), cpu.ecx)?;
            push(cpu, mem, 0x14)?;
            for slot in [-0x74, -0x64, -0x60] {
                mem.set_u32(local(cpu, slot), cpu.eax)?;
            }
            cpu.ecx = pop(cpu, mem)?;
            mem.set_u32(local(cpu, -0x70), 1)?;
            mem.set_u32(local(cpu, -0x6c), 2)?;
            cpu.edi = local(cpu, -0x5c);
            while cpu.ecx != 0 {
                mem.set_u32(cpu.edi, cpu.eax)?;
                cpu.edi = cpu.edi.wrapping_add(direction(cpu));
                cpu.ecx -= 1;
            }
            cpu.esi = screen(cpu, 0x610);
            cpu.eax = local(cpu, -0x74);
            cpu.ecx = cpu.ebx;
            mem.set_u32(local(cpu, -0xc), cpu.esi)?;
            mem.call(cpu, 0x22_f8df, 0x24_fcac)
        }
        0x24_fcac => {
            cpu.edx = screen(cpu, 0x1430);
            cpu.ecx = screen(cpu, 0x70c);
            mem.call(cpu, 0x22_f4cd, 0x24_fcbd)
        }
        0x24_fcbd => {
            cpu.edx = screen(cpu, 0x1448);
            cpu.ecx = screen(cpu, 0x80c);
            mem.call(cpu, 0x22_f4cd, 0x24_fcce)
        }
        0x24_fcce => {
            let count = screen(cpu, 0x1464);
            mem.u32(count)?;
            mem.set_u32(count, 0)?;
            logic_flags(cpu, 0);
            let timer = screen(cpu, 0x146c);
            or_minus_one(cpu, mem, timer)?;
            cpu.ecx = cpu.ebx;
            mem.set_u8(screen(cpu, 0x1468), 0)?;
            mem.set_u8(screen(cpu, 0x1460), 0)?;
            mem.call(cpu, 0x22_e315, 0x24_fcf1)
        }
        0x24_fcf1 => {
            cpu.eax = mem.u32(cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            virtual_call(cpu, mem, cpu.eax, 0x1c, 0x24_fcf9)
        }
        0x24_fcf9 => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            let flags = mem.u8(cpu.eax)?;
            logic8(cpu, u32::from(flags) & 1);
            if flags & 1 == 0 {
                push(cpu, mem, cpu.ebx)?;
                return mem.call(cpu, 0x24_fbea, 0x24_fd07);
            }
            lobby_announce(cpu, mem)
        }
        0x24_fd07 => lobby_announce(cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u8(0x51_ec98, 0)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn lobby_announce(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 4)?;
    cpu.ecx = 0x45_9ad0;
    mem.call(cpu, 0x13_ee20, 0x24_fd13)
}

/// ECX the screen.
fn lobby_close(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x24_fd21 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.esi = cpu.edi.wrapping_add(0x1468);
        let held = mem.u8(cpu.esi)?;
        cmp8(cpu, held.into(), 0);
        if held != 0 {
            return mem.call(cpu, 0x19_9b45, 0x24_fd35);
        }
    } else {
        mem.set_u8(cpu.esi, 0)?;
    }
    cpu.ecx = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(0x22_e335))
}

/// cdecl, `qsort`'s order for two player indices: by team.
fn compare_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_fd41 => {
            cpu.eax = stack(cpu, mem, 4)?;
            cpu.eax = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x19_aaa5, 0x24_fd4d)
        }
        0x24_fd4d => {
            cpu.esi = cpu.eax;
            cpu.eax = stack(cpu, mem, 0xc)?;
            cpu.eax = mem.u32(cpu.eax)?;
            mem.call(cpu, 0x19_aaa5, 0x24_fd5a)
        }
        _ => {
            cpu.ecx = set_low(cpu.ecx, mem.u8(cpu.esi.wrapping_add(0x7c))?);
            cpu.eax = set_low(cpu.eax, mem.u8(cpu.eax.wrapping_add(0x7c))?);
            let (mine, other) = (cpu.ecx as u8 as i8, cpu.eax as u8 as i8);
            cmp8(cpu, cpu.ecx, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            if mine > other {
                cpu.eax = logic(cpu, 0);
                cpu.eax = inc(cpu, cpu.eax);
            } else {
                cpu.edx = logic(cpu, 0);
                cmp8(cpu, cpu.ecx, cpu.eax);
                cpu.edx = set_low(cpu.edx, u8::from(mine >= other));
                cpu.edx = dec(cpu, cpu.edx);
                cpu.eax = cpu.edx;
            }
            mem.ret(cpu, 0)
        }
    }
}

/// ECX the screen: refreshes its rosters, teams, buttons and help.
fn lobby_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_fd74 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x64);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.ecx;
            mem.call(cpu, 0x19_989d, 0x24_fd84)
        }
        0x24_fd84 => {
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            mem.call(cpu, 0x6_49c0, 0x24_fd8c)
        }
        0x24_fd8c => {
            cpu.edi = cpu.eax;
            mem.set_u32(local(cpu, -8), cpu.edi)?;
            mem.call(cpu, 0x5_92f0, 0x24_fd96)
        }
        0x24_fd96 => {
            mem.set_u8(local(cpu, -0x10), cpu.eax as u8)?;
            mem.call(cpu, 0x19_9994, 0x24_fd9e)
        }
        0x24_fd9e => {
            logic(cpu, cpu.edi);
            mem.set_u8(local(cpu, -1), cpu.eax as u8)?;
            if cpu.edi != 0 {
                let kind = mem.u32(cpu.edi.wrapping_add(0x44))?;
                cmp(cpu, kind, 0);
                if kind == 0 {
                    mem.u32(local(cpu, -8))?;
                    mem.set_u32(local(cpu, -8), 0)?;
                    logic(cpu, 0);
                }
            }
            cpu.edi = cpu.esi.wrapping_add(0x142e);
            let leaving = mem.u8(cpu.edi)?;
            cmp8(cpu, leaving.into(), 0);
            if leaving != 0 {
                return mem.call(cpu, 0x25_1121, 0x24_fdbf);
            }
            mem.call(cpu, 0x19_01fc, 0x24_fdcb)
        }
        0x24_fdbf => {
            if !zero8(cpu, cpu.eax) {
                mem.set_u8(cpu.edi, 0)?;
            }
            mem.call(cpu, 0x19_01fc, 0x24_fdcb)
        }
        0x24_fdcb => {
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x22_ee92, 0x24_fdd3)
        }
        0x24_fdd3 => {
            cpu.eax = mem.u32(local(cpu, -8))?;
            cpu.ebx = logic(cpu, u32::MAX);
            put_word(mem, cpu.esi.wrapping_add(8), cpu.ebx as u16)?;
            mem.call(cpu, 0x25_1364, 0x24_fde2)
        }
        0x24_fde2 => {
            if !zero8(cpu, cpu.eax) {
                cpu.edi = logic(cpu, 0);
                return lobby_players(cpu, mem);
            }
            cpu.eax = logic(cpu, 0);
            lobby_reset_team(cpu, mem)
        }
        0x24_fdfd => {
            cmp(cpu, cpu.eax, cpu.ebx);
            if cpu.eax != cpu.ebx {
                return lobby_reset_team(cpu, mem);
            }
            cpu.edi = logic(cpu, 0);
            lobby_players(cpu, mem)
        }
        0x24_fe09 => {
            let slot = local(cpu, -0x24).wrapping_add(cpu.edi.wrapping_mul(4));
            mem.set_u32(slot, cpu.eax)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x19_0262, 0x24_fe14)
        }
        0x24_fe14 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, cpu.ebx);
            if cpu.edi != cpu.ebx {
                return lobby_players(cpu, mem);
            }
            let count = local(cpu, -0xc);
            mem.u32(count)?;
            mem.set_u32(count, 0)?;
            logic_flags(cpu, 0);
            push(cpu, mem, 0x10)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.eax = cpu.ebx;
            cpu.edi = local(cpu, -0x64);
            while cpu.ecx != 0 {
                mem.set_u32(cpu.edi, cpu.eax)?;
                cpu.edi = cpu.edi.wrapping_add(direction(cpu));
                cpu.ecx -= 1;
            }
            cpu.edi = logic(cpu, 0);
            lobby_member(cpu, mem)
        }
        0x24_fe31 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = mem.u32(local(cpu, -0xc))?;
                let count = local(cpu, -0xc);
                let held = mem.u32(count)?;
                mem.set_u32(count, held.wrapping_add(1))?;
                inc(cpu, held);
                let slot = local(cpu, -0x64).wrapping_add(cpu.eax.wrapping_mul(4));
                mem.set_u32(slot, cpu.edi)?;
            }
            cpu.edi = inc(cpu, cpu.edi);
            cmp(cpu, cpu.edi, 0x10);
            if (cpu.edi as i32) < 0x10 {
                return lobby_member(cpu, mem);
            }
            lobby_sort(cpu, mem)
        }
        0x24_fe6b => {
            add_flags(cpu, cpu.esp, 0x10);
            cpu.esp = cpu.esp.wrapping_add(0x10);
            lobby_refresh(cpu, mem)
        }
        0x24_fe75 => {
            push_local(cpu, mem, -0x10)?;
            mem.call(cpu, 0x25_0a8b, 0x24_fe7d)
        }
        0x24_fe7d => {
            let mode = mem.u32(local(cpu, -0x14))?;
            cmp(cpu, mode, u32::MAX);
            if mode == u32::MAX {
                return lobby_finish(cpu, mem);
            }
            mem.call(cpu, 0x24_ff0a, 0x24_fe88)
        }
        0x24_fe88 => {
            cpu.edi = cpu.esi;
            mem.call(cpu, 0x25_0dae, 0x24_fe8f)
        }
        0x24_fe8f => {
            push_local(cpu, mem, -8)?;
            cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -0x10))?);
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x24_ff61, 0x24_fe9c)
        }
        0x24_fe9c => {
            cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -0x10))?);
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x24_ffc9, 0x24_fea5)
        }
        0x24_fea5 => {
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x25_0155, 0x24_feac)
        }
        0x24_feac => {
            let host = mem.u8(local(cpu, -1))?;
            cmp8(cpu, host.into(), 0);
            if host != 0 {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x25_03c0, 0x24_feb8);
            }
            push_local(cpu, mem, -8)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x25_01c0, 0x24_fec4)
        }
        0x24_feb8 | 0x24_fec4 => {
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x25_0332, 0x24_feca)
        }
        0x24_feca => {
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x25_08a8, 0x24_fed1)
        }
        0x24_fed1 => {
            push_local(cpu, mem, -0xc)?;
            for slot in [-0x24, -0x64] {
                cpu.eax = local(cpu, slot);
                push(cpu, mem, cpu.eax)?;
            }
            push_local(cpu, mem, -8)?;
            push_local(cpu, mem, -0x14)?;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x25_042d, 0x24_fee8)
        }
        0x24_fee8 => mem.call(cpu, 0x25_07dc, 0x24_feed),
        0x24_feed => {
            cpu.ebx = cpu.esi;
            mem.call(cpu, 0x25_0804, 0x24_fef4)
        }
        0x24_fef4 => lobby_finish(cpu, mem),
        0x24_fefe => {
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x22_e391, 0x24_ff05)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Clears entry EAX and moves to the next local user.
fn lobby_reset_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let entry = cpu.esi.wrapping_add(cpu.eax.wrapping_mul(4));
    mem.set_u8(entry.wrapping_add(0x814), 0)?;
    put_word(mem, entry.wrapping_add(0x816), cpu.ebx as u16)?;
    mem.call(cpu, 0x19_0262, 0x24_fdfd)
}

fn lobby_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, 0x19_aa17, 0x24_fe09)
}

fn lobby_member(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    mem.call(cpu, 0x19_a951, 0x24_fe31)
}

/// Sorts the members by team when a client's session has teams.
fn lobby_sort(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let host = mem.u8(local(cpu, -1))?;
    cmp8(cpu, host.into(), 0);
    if host == 0 {
        cpu.eax = mem.u32(local(cpu, -8))?;
        logic(cpu, cpu.eax);
        if cpu.eax != 0 {
            let flags = mem.u8(cpu.eax.wrapping_add(0x48))?;
            logic8(cpu, u32::from(flags) & 1);
            if flags & 1 != 0 {
                push(cpu, mem, 0x24_fd41)?;
                push(cpu, mem, 4)?;
                push_local(cpu, mem, -0xc)?;
                cpu.eax = local(cpu, -0x64);
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, 0x32_1460, 0x24_fe6b);
            }
        }
    }
    lobby_refresh(cpu, mem)
}

fn lobby_refresh(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = cpu.esi;
    mem.call(cpu, 0x25_0eb7, 0x24_fe75)
}

fn lobby_finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = mem.u32(local(cpu, -8))?;
    cpu.eax = cpu.esi;
    mem.call(cpu, 0x25_0f3a, 0x24_fefe)
}

/// EBX the screen: keeps its title in step with the session's state.
fn lobby_title(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_ff0a => {
            frame(cpu, mem)?;
            for value in [cpu.ecx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x19_989d, 0x24_ff15)
        }
        0x24_ff15 => {
            cpu.esi = logic(cpu, 0);
            cmp(cpu, cpu.eax, cpu.esi);
            let state = cpu.eax;
            cpu.eax = state.wrapping_sub(cpu.esi);
            // The odd states share one title; each `dec` steps down one.
            let mut case = 0;
            while cpu.eax != 0 && case < 6 {
                cpu.eax = dec(cpu, cpu.eax);
                case += 1;
            }
            match (cpu.eax == 0, case) {
                (true, 0 | 2 | 4) => {
                    cpu.esi = logic(cpu, 0);
                    cpu.esi = inc(cpu, cpu.esi);
                }
                (true, 1 | 3 | 5) => {}
                (true, 6) => {
                    push(cpu, mem, 2)?;
                    cpu.esi = pop(cpu, mem)?;
                }
                _ => {
                    let title = read_word(mem, cpu.ebx.wrapping_add(0x142c))?;
                    cpu.esi = set_word(cpu.esi, title);
                }
            }
            cpu.edi = cpu.ebx.wrapping_add(0x142c);
            let shown = read_word(mem, cpu.edi)?;
            sub_flags(cpu, cpu.esi & 0xffff, shown.into(), 16);
            if cpu.esi as u16 == shown {
                return title_end(cpu, mem);
            }
            cpu.eax = cpu.esi as u16 as i16 as u32;
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            cpu.eax = local(cpu, -4);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.ebx;
            mem.call(cpu, 0x23_0427, 0x24_ff5a)
        }
        _ => {
            put_word(mem, cpu.edi, cpu.esi as u16)?;
            title_end(cpu, mem)
        }
    }
}

fn title_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX the screen, AL whether it hosts, `[esp+4]` the game variant.
fn lobby_action(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_ff61 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            for value in [0, 1, 6] {
                push(cpu, mem, value)?;
            }
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            mem.call(cpu, 0x22_edb8, 0x24_ff70)
        }
        0x24_ff70 => {
            cpu.edi = cpu.eax;
            if logic(cpu, cpu.edi) == 0 {
                return action_end(cpu, mem);
            }
            mem.call(cpu, 0x19_a902, 0x24_ff7b)
        }
        0x24_ff7b => {
            if !zero8(cpu, cpu.eax) {
                let host = cpu.ebx as u8;
                sub_flags(cpu, 0, host.into(), 8);
                cpu.ebx = set_low(cpu.ebx, host.wrapping_neg());
                cpu.ebx = borrow(cpu);
                cpu.ebx = logic(cpu, cpu.ebx & 0x700_0001);
                cpu.ebx = add(cpu, cpu.ebx, 0x2000_021a);
                return action_label(cpu, mem);
            }
            cpu.eax = stack(cpu, mem, 0xc)?;
            mem.call(cpu, 0x25_1364, 0x24_ff9a)
        }
        0x24_ff9a => {
            let hosting = !zero8(cpu, cpu.ebx);
            let playable = cpu.eax as u8;
            sub_flags(cpu, 0, playable.into(), 8);
            cpu.eax = set_low(cpu.eax, playable.wrapping_neg());
            cpu.eax = borrow(cpu);
            cpu.eax = logic(cpu, cpu.eax & 0xff00_0001);
            let base = if hosting { 0x2600_0216 } else { 0x1e00_0218 };
            cpu.eax = add(cpu, cpu.eax, base);
            cpu.ebx = cpu.eax;
            action_label(cpu, mem)
        }
        _ => action_end(cpu, mem),
    }
}

fn action_label(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    mem.call(cpu, 0x25_3b1a, 0x24_ffc4)
}

fn action_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Sign extends the screen's title and dispatches on it with `sub`/`dec`.
fn title_case(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    let title = read_word(mem, cpu.ecx.wrapping_add(0x142c))?;
    cpu.eax = title as i16 as u32;
    cmp(cpu, cpu.eax, 0);
    let mut case = 0;
    while cpu.eax != 0 && case < 2 {
        cpu.eax = dec(cpu, cpu.eax);
        case += 1;
    }
    Ok(if cpu.eax == 0 { case } else { 3 })
}

/// ECX the screen: labels and enables its second button.
fn lobby_subtitle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_0155 => {
            let case = title_case(cpu, mem)?;
            let child = match case {
                1 => 7,
                0 | 2 => 0xc,
                _ => u32::MAX,
            };
            if case == 3 {
                cpu.eax = logic(cpu, u32::MAX);
            } else {
                push(cpu, mem, child)?;
                cpu.eax = pop(cpu, mem)?;
            }
            cpu.eax = cpu.eax as u16 as i16 as u32;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x22_ee17, 0x25_017d)
        }
        0x25_017d => {
            cpu.edi = cpu.eax;
            if logic(cpu, cpu.edi) == 0 {
                return subtitle_end(cpu, mem);
            }
            mem.call(cpu, 0x19_99b3, 0x25_0188)
        }
        0x25_0188 => {
            let busy = !zero8(cpu, cpu.eax);
            mem.set_u8(cpu.edi.wrapping_add(0x6e), u8::from(!busy))?;
            if busy {
                return subtitle_end(cpu, mem);
            }
            mem.call(cpu, 0x19_a161, 0x25_019b)
        }
        0x25_019b => {
            cmp(cpu, cpu.eax, 0);
            let text = if cpu.eax == 0 {
                0x0400_0201
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    0x0f00_0202
                } else {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax != 0 {
                        return subtitle_end(cpu, mem);
                    }
                    0x0600_0203
                }
            };
            push(cpu, mem, text)?;
            mem.call(cpu, 0x25_3b1a, 0x25_01be)
        }
        _ => subtitle_end(cpu, mem),
    }
}

fn subtitle_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `call 0x22edb8` for child 2 of kind 8, `[ebp+8]` the screen.
fn roster_widget(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.ecx = mem.u32(local(cpu, 8))?;
    for value in [0, 2, 8] {
        push(cpu, mem, value)?;
    }
    mem.call(cpu, 0x22_edb8, resume)
}

/// `[esp+4]` the screen: fills its session name.
fn lobby_session_name(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_0332 => {
            frame(cpu, mem)?;
            for value in [cpu.ecx, cpu.ecx, cpu.esi] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x19_9971, 0x25_033d)
        }
        0x25_033d => {
            if !zero8(cpu, cpu.eax) {
                return roster_widget(cpu, mem, 0x25_034f);
            }
            for slot in [-4, -8] {
                cpu.eax = local(cpu, slot);
                push(cpu, mem, cpu.eax)?;
            }
            mem.call(cpu, 0x19_a84e, 0x25_036b)
        }
        0x25_034f => {
            if logic(cpu, cpu.eax) == 0 {
                return name_end(cpu, mem);
            }
            push(cpu, mem, 0)?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x2b_0a7b, 0x25_035c)
        }
        0x25_036b => {
            if zero8(cpu, cpu.eax) {
                return name_end(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x19_9994, 0x25_0375)
        }
        0x25_0375 => {
            let party = !zero8(cpu, cpu.eax);
            push_local(cpu, mem, -4)?;
            if party {
                mem.call(cpu, 0x19_c1f0, 0x25_0381)
            } else {
                mem.call(cpu, 0x19_c5f0, 0x25_038f)
            }
        }
        0x25_0381 | 0x25_038f => {
            if logic(cpu, cpu.eax) == 0 {
                return name_restore(cpu, mem);
            }
            let offset = if pc == 0x25_0381 { 0xc } else { 8 };
            cpu.edi = mem.u32(cpu.eax.wrapping_add(offset))?;
            roster_widget(cpu, mem, 0x25_03a4)
        }
        0x25_03a4 => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return name_restore(cpu, mem);
            }
            cpu.ecx = set_word(cpu.ecx, 0);
            logic(cpu, 0);
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x13_7550, 0x25_03b4)
        }
        0x25_03b4 => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x2b_0a7b, 0x25_03ba)
        }
        0x25_03ba => name_restore(cpu, mem),
        _ => name_end(cpu, mem),
    }
}

fn name_restore(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    name_end(cpu, mem)
}

fn name_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `[esp+4]` the screen: a client's status widgets.
fn lobby_client_status(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_03c0 => {
            cpu.ecx = stack(cpu, mem, 4)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            for value in [0, 0x2a, 6] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x22_edb8, 0x25_03d1)
        }
        0x25_03d1 => {
            cpu.ecx = stack(cpu, mem, 0xc)?;
            for value in [0, 4, 8] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x22_edb8, 0x25_03e2)
        }
        0x25_03e2 => {
            logic(cpu, cpu.esi);
            cpu.ebx = cpu.eax;
            if cpu.esi != 0 {
                let count = mem.u32(0x51_ec08)?;
                cmp(cpu, count, 0);
                cpu.eax = set_low(cpu.eax, u8::from(count as i32 > 0));
                mem.set_u8(cpu.esi.wrapping_add(0x6e), cpu.eax as u8)?;
            }
            if logic(cpu, cpu.ebx) == 0 {
                return status_end(cpu, mem);
            }
            mem.call(cpu, 0x6_4a10, 0x25_03fe)
        }
        0x25_03fe => {
            cpu.eax = cpu.eax as u16 as i16 as u32;
            cmp(cpu, cpu.eax, 0);
            if cpu.eax == 0 {
                cpu.eax = logic(cpu, 0);
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    cpu.eax = logic(cpu, 0);
                    cpu.eax = inc(cpu, cpu.eax);
                } else {
                    cpu.eax = dec(cpu, cpu.eax);
                    let value = if cpu.eax == 0 {
                        2
                    } else {
                        cpu.eax = dec(cpu, cpu.eax);
                        if cpu.eax != 0 {
                            return status_end(cpu, mem);
                        }
                        3
                    };
                    push(cpu, mem, value)?;
                    cpu.eax = pop(cpu, mem)?;
                }
            }
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = logic(cpu, 0);
            mem.call(cpu, 0x2b_0ad3, 0x25_0428)
        }
        _ => status_end(cpu, mem),
    }
}

fn status_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn construct_roster(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x25_07c3 {
        for value in [0x2b_0149, 0x10, 0x74] {
            push(cpu, mem, value)?;
        }
        push_at(cpu, mem, cpu.esp.wrapping_add(0x10))?;
        return mem.call(cpu, 0x2_0670, 0x25_07d5);
    }
    cpu.eax = stack(cpu, mem, 4)?;
    mem.ret(cpu, 4)
}

fn lobby_drop_prompt(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_07dc => mem.call(cpu, 0x5_92f0, 0x25_07e1),
        0x25_07e1 => {
            if zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 0);
            }
            mem.call(cpu, 0x19_9eaa, 0x25_07ea)
        }
        0x25_07ea => {
            if zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 0);
            }
            cpu.eax = 0x54_d84c;
            mem.call(cpu, 0x14_73b6, 0x25_07f8)
        }
        0x25_07f8 => {
            if !zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, 0)?;
            mem.call(cpu, 0x19_9e7e, 0x25_0803)
        }
        _ => mem.ret(cpu, 0),
    }
}

/// EBX the screen: raises the countdown's error dialog and its timeout.
fn lobby_countdown_error(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let shown = |cpu: &CpuAbi| cpu.ebx.wrapping_add(0x1470);
    match pc {
        0x25_0804 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x5_9500, 0x25_080b)
        }
        0x25_080b => {
            cpu.edi = mem.u32(shown(cpu))?;
            logic(cpu, cpu.edi);
            cpu.esi = cpu.eax;
            if cpu.edi != 0 {
                return mem.call(cpu, 0x5_92f0, 0x25_088b);
            }
            cmp(cpu, cpu.esi, 5);
            let code = match cpu.esi as i32 {
                6.. => {
                    let mut found = false;
                    for value in [6, 0xe, 0x13] {
                        cmp(cpu, cpu.esi, value);
                        if cpu.esi == value {
                            found = true;
                            break;
                        }
                    }
                    if found { 0xae } else { 0xab }
                }
                5 => 0xac,
                _ => {
                    logic(cpu, cpu.esi);
                    if cpu.esi == 0 {
                        return countdown_end(cpu, mem);
                    }
                    cmp(cpu, cpu.esi, 1);
                    if cpu.esi as i32 <= 1 {
                        0xab
                    } else {
                        cmp(cpu, cpu.esi, 3);
                        if cpu.esi as i32 <= 3 {
                            return countdown_end(cpu, mem);
                        }
                        cmp(cpu, cpu.esi, 4);
                        if cpu.esi != 4 {
                            0xab
                        } else {
                            let raised = mem.u8(0x51_ec99)?;
                            cmp8(cpu, raised.into(), 0);
                            cpu.eax = 0xad;
                            if raised != 0 {
                                return countdown_stamp(cpu, mem);
                            }
                            return countdown_dialog(cpu, mem);
                        }
                    }
                }
            };
            cpu.eax = code;
            countdown_dialog(cpu, mem)
        }
        0x25_0854 => countdown_stamp(cpu, mem),
        0x25_088b => {
            if zero8(cpu, cpu.eax) {
                return countdown_end(cpu, mem);
            }
            logic(cpu, cpu.esi);
            if cpu.esi == 0 {
                return countdown_end(cpu, mem);
            }
            cpu.eax = mem.u32(0x54_d5b8)?;
            sub_flags(cpu, cpu.eax, cpu.edi, 32);
            cpu.eax = cpu.eax.wrapping_sub(cpu.edi);
            cmp(cpu, cpu.eax, 0xbb8);
            if cpu.eax < 0xbb8 {
                return countdown_end(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x5_9530))
        }
        _ => countdown_end(cpu, mem),
    }
}

fn countdown_dialog(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = logic(cpu, 0);
    cpu.ecx = set_word(cpu.ecx, read_word(mem, cpu.ebx.wrapping_add(8))?);
    for value in [0, 0, cpu.ecx, 4, cpu.eax, 3] {
        push(cpu, mem, value)?;
    }
    mem.call(cpu, 0x19_b527, 0x25_0854)
}

fn countdown_stamp(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(0x54_d5b8)?;
    mem.set_u32(cpu.ebx.wrapping_add(0x1470), cpu.eax)?;
    countdown_end(cpu, mem)
}

fn countdown_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX the screen: the third button's label and availability.
fn lobby_switch(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_08a8 => {
            let case = title_case(cpu, mem)?;
            let child = match case {
                0 => 0x30,
                1 => 0x2b,
                2 => 0x31,
                _ => return mem.ret(cpu, 0),
            };
            push(cpu, mem, child)?;
            cpu.eax = pop(cpu, mem)?;
            cpu.eax = cpu.eax as u16 as i16 as u32;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x22_ee17, 0x25_08cf)
        }
        0x25_08cf => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return switch_end(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, 0x19_a935, 0x25_08db)
        }
        0x25_08db => {
            cpu.ebx = logic(cpu, 0);
            cpu.ebx = inc(cpu, cpu.ebx);
            if !zero8(cpu, cpu.eax) {
                return mem.call(cpu, 0x19_9f34, 0x25_08e7);
            }
            switch_enable(cpu, mem, false)
        }
        0x25_08e7 => {
            cmp(cpu, cpu.eax, cpu.ebx);
            let alone = cpu.eax as i32 <= cpu.ebx as i32;
            switch_enable(cpu, mem, alone)
        }
        0x25_08fd => {
            cmp(cpu, cpu.eax, 2);
            if cpu.eax == 2 {
                push(cpu, mem, cpu.esi)?;
                cpu.eax = logic(cpu, 0);
                return switch_label(cpu, mem);
            }
            cmp(cpu, cpu.eax, cpu.ebx);
            if cpu.eax == cpu.ebx {
                push(cpu, mem, cpu.esi)?;
                cpu.eax = cpu.ebx;
                return switch_label(cpu, mem);
            }
            mem.call(cpu, 0x19_989d, 0x25_0915)
        }
        0x25_0915 => {
            cmp(cpu, cpu.eax, 6);
            let value = if cpu.eax == 6 { 3 } else { 2 };
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, value)?;
            cpu.eax = pop(cpu, mem)?;
            switch_label(cpu, mem)
        }
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            switch_end(cpu, mem)
        }
    }
}

fn switch_enable(cpu: &mut CpuAbi, mem: &mut Guest, enabled: bool) -> Outcome {
    if enabled {
        cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    } else {
        cpu.eax = set_low(cpu.eax, 0);
        logic8(cpu, 0);
    }
    logic8(cpu, cpu.eax);
    mem.set_u8(cpu.esi.wrapping_add(0x6e), cpu.eax as u8)?;
    if cpu.eax as u8 == 0 {
        cpu.ebx = pop(cpu, mem)?;
        return switch_end(cpu, mem);
    }
    mem.call(cpu, 0x19_a161, 0x25_08fd)
}

fn switch_label(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.ebx;
    mem.call(cpu, 0x25_3c3a, 0x25_0929)
}

fn switch_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ESI the screen, `[esp+4]` whether to announce a countdown.
fn lobby_watch_countdown(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let phase = |cpu: &CpuAbi| cpu.esi.wrapping_add(0x1424);
    match pc {
        0x25_0a8b => {
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x19_a902, 0x25_0a91)
        }
        0x25_0a91 => {
            if zero8(cpu, cpu.eax) {
                let at = phase(cpu);
                or_minus_one(cpu, mem, at)?;
                return countdown_others(cpu, mem);
            }
            cpu.edi = mem.u32(phase(cpu))?;
            mem.call(cpu, 0x19_a8d0, 0x25_0aa0)
        }
        0x25_0aa0 => {
            logic(cpu, cpu.eax);
            mem.set_u32(phase(cpu), cpu.eax)?;
            if (cpu.eax as i32) < 0 {
                return countdown_others(cpu, mem);
            }
            cmp(cpu, cpu.eax, 3);
            if cpu.eax as i32 > 3 {
                return countdown_others(cpu, mem);
            }
            cmp(cpu, cpu.eax, cpu.edi);
            if cpu.eax == cpu.edi {
                return countdown_others(cpu, mem);
            }
            push(cpu, mem, 0xa)?;
            cpu.eax = pop(cpu, mem)?;
            mem.call(cpu, 0x23_6299, 0x25_0abb)
        }
        0x25_0abb => {
            let now = mem.u32(phase(cpu))?;
            cmp(cpu, now, 3);
            if now == 3 {
                cpu.eax = mem.u32(0x54_d5b8)?;
                mem.set_u32(cpu.esi.wrapping_add(0x1428), cpu.eax)?;
            }
            countdown_others(cpu, mem)
        }
        0x25_0ae7 => {
            cmp(cpu, cpu.eax, 4);
            if cpu.eax == 4 {
                return mem.ret(cpu, 4);
            }
            cmp(cpu, cpu.eax, 8);
            if cpu.eax as i32 > 8 {
                cmp(cpu, cpu.eax, 0xa);
                if cpu.eax as i32 <= 0xa {
                    return mem.ret(cpu, 4);
                }
            }
            cpu.eax = logic(cpu, 0);
            countdown_user(cpu, mem)
        }
        0x25_0b0e => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return countdown_user(cpu, mem);
            }
            mem.ret(cpu, 4)
        }
        _ => mem.ret(cpu, 4),
    }
}

fn countdown_others(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let announce = mem.u8(cpu.esp.wrapping_add(8))?;
    cmp8(cpu, announce.into(), 0);
    cpu.edi = pop(cpu, mem)?;
    if announce == 0 {
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, 0)?;
    mem.call(cpu, 0x19_a2ce, 0x25_0ae7)
}

/// Finds the first local user from EAX with a profile.
fn countdown_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, 0xc70);
    let profile = mem.u32(cpu.ecx.wrapping_add(0x54_e8e4))?;
    cmp(cpu, profile, u32::MAX);
    if profile == u32::MAX {
        return mem.call(cpu, 0x19_0262, 0x25_0b0e);
    }
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x25_122f, 0x25_0b1b)
}

/// EAX the local user, ESI the screen: keeps its team entry current.
fn lobby_user_team(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let entry = |cpu: &CpuAbi| cpu.esi.wrapping_add(cpu.edi.wrapping_mul(4));
    let (flag, team) = (0x814, 0x816);
    match pc {
        0x25_0cda => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            mem.call(cpu, 0x6_49c0, 0x25_0ce2)
        }
        0x25_0ce2 => {
            let teams = mem.u8(cpu.esp.wrapping_add(8))?;
            cmp8(cpu, teams.into(), 0);
            if teams != 0 {
                return mem.call(cpu, 0x25_1364, 0x25_0cee);
            }
            mem.set_u8(entry(cpu).wrapping_add(flag), 0)?;
            mem.call(cpu, 0x25_1364, 0x25_0d39)
        }
        0x25_0cee => {
            if zero8(cpu, cpu.eax) {
                return user_team_end(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x19_aa17, 0x25_0cf8)
        }
        0x25_0cf8 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return mem.call(cpu, 0x19_aaa5, 0x25_0d02);
            }
            let at = entry(cpu).wrapping_add(team);
            mem.read::<2>(at)?;
            put_word(mem, at, u16::MAX)?;
            logic(cpu, u32::MAX);
            mem.set_u8(entry(cpu).wrapping_add(flag), 0)?;
            user_team_end(cpu, mem)
        }
        0x25_0d02 => {
            let value = mem.u8(cpu.eax.wrapping_add(0x7c))? as i8;
            cpu.eax = set_word(cpu.eax, value as u16);
            put_word(mem, entry(cpu).wrapping_add(team), value as u16)?;
            mem.set_u8(entry(cpu).wrapping_add(flag), 1)?;
            user_team_end(cpu, mem)
        }
        0x25_0d39 => {
            if zero8(cpu, cpu.eax) {
                return user_team_end(cpu, mem);
            }
            let value = read_word(mem, entry(cpu).wrapping_add(team))?;
            cpu.eax = value as i16 as u32;
            cpu.ecx = cpu.edi;
            cpu.ecx = imul(cpu, cpu.ecx, 0xc70);
            mem.set_u32(cpu.ecx.wrapping_add(0x54_eadc), cpu.eax)?;
            mem.call(cpu, 0x18_fe9e, 0x25_0d58)
        }
        _ => user_team_end(cpu, mem),
    }
}

fn user_team_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the screen, EAX the local user, `[esp+4]` the step: cycles the team.
fn lobby_cycle_team(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_0d5c => {
            let entry = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            let joined = mem.u8(entry.wrapping_add(0x814))?;
            cmp8(cpu, joined.into(), 0);
            if joined == 0 {
                return mem.ret(cpu, 4);
            }
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = entry.wrapping_add(0x816);
            cpu.esi = read_word(mem, cpu.edi)? as i16 as u32;
            let step = stack(cpu, mem, 0x10)?;
            cpu.esi = add(cpu, cpu.esi, step);
            mem.call(cpu, 0x25_1139, 0x25_0d7c)
        }
        0x25_0d7c => {
            cpu.ebx = cpu.eax;
            mem.call(cpu, 0x6_49c0, 0x25_0d83)
        }
        _ => {
            cpu.ecx = logic(cpu, 0);
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x48))?;
                cpu.eax >>= 5;
                let set = cpu.eax & 1 != 0;
                logic8(cpu, cpu.eax & 1);
                if set {
                    cpu.ecx = logic(cpu, u32::MAX);
                }
            }
            cmp(cpu, cpu.esi, cpu.ecx);
            if (cpu.esi as i32) < cpu.ecx as i32 {
                cpu.esi = cpu.ebx.wrapping_sub(1);
            } else {
                cmp(cpu, cpu.esi, cpu.ebx);
                if cpu.esi as i32 >= cpu.ebx as i32 {
                    cpu.esi = cpu.ecx;
                }
            }
            put_word(mem, cpu.edi, cpu.esi as u16)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// EDI the screen: the start button, its lists and whether it can be left.
fn lobby_start_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let at = |cpu: &CpuAbi, offset: u32| cpu.edi.wrapping_add(offset);
    match pc {
        0x25_0dae => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = logic(cpu, 0);
            cpu.eax = set_low(cpu.eax, mem.u8(at(cpu, 0x42))?);
            let bit = cpu.eax >> 1;
            cpu.eax = bit;
            logic8(cpu, bit & 1);
            if bit & 1 != 0 {
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, 0x5_92f0, 0x25_0dc7)
        }
        0x25_0dc7 => {
            mem.set_u8(local(cpu, -2), cpu.eax as u8)?;
            mem.call(cpu, 0x5_92f0, 0x25_0dcf)
        }
        0x25_0dcf => {
            cpu.ebx = logic(cpu, 0);
            if zero8(cpu, cpu.eax) {
                return start_blocked(cpu, mem);
            }
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x24_fa23, 0x25_0ddc)
        }
        0x25_0ddc => {
            if !zero8(cpu, cpu.eax) {
                return start_blocked(cpu, mem);
            }
            mem.call(cpu, 0x19_a902, 0x25_0de5)
        }
        0x25_0de5 => {
            if !zero8(cpu, cpu.eax) {
                return start_blocked(cpu, mem);
            }
            mem.call(cpu, 0x6_3f00, 0x25_0dee)
        }
        0x25_0dee => {
            logic8(cpu, cpu.eax);
            mem.set_u8(local(cpu, -1), 1)?;
            if cpu.eax as u8 != 0 {
                return start_widget(cpu, mem);
            }
            start_blocked(cpu, mem)
        }
        0x25_0e18 => start_dim(cpu, mem),
        0x25_0e5d => {
            if zero8(cpu, cpu.eax) {
                return start_focus(cpu, mem);
            }
            let allowed = mem.u8(local(cpu, -1))?;
            cmp8(cpu, allowed.into(), cpu.ebx);
            if allowed == cpu.ebx as u8 {
                push(cpu, mem, cpu.esi)?;
                cpu.esi = at(cpu, 0x610);
                return mem.call(cpu, 0x22_ed7a, 0x25_0e90);
            }
            let remembered = mem.u8(at(cpu, 0x811))?;
            cmp8(cpu, remembered.into(), cpu.ebx);
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = at(cpu, 0x610);
            if remembered == cpu.ebx as u8 {
                cpu.ecx = at(cpu, 0x710);
            }
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, cpu.eax, 0x1c, 0x25_0e82)
        }
        0x25_0e90 => {
            mem.set_u8(at(cpu, 0x811), cpu.eax as u8)?;
            push(cpu, mem, 1)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x22_ecb4, 0x25_0e9f)
        }
        0x25_0e9f => {
            cpu.esi = pop(cpu, mem)?;
            start_remember(cpu, mem)
        }
        0x25_0e82 | 0x25_0eab => start_remember(cpu, mem),
        _ => start_end(cpu, mem),
    }
}

/// `[ebp-1]`: the host cannot start.
fn start_blocked(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.set_u8(local(cpu, -1), cpu.ebx as u8)?;
    start_widget(cpu, mem)
}

fn start_widget(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let title = read_word(mem, cpu.edi.wrapping_add(0x142c))?;
    cpu.ecx = title as i16 as u32;
    cpu.eax = logic(cpu, 0);
    sub_flags(cpu, cpu.ecx, cpu.ebx, 32);
    cpu.ecx = cpu.ecx.wrapping_sub(cpu.ebx);
    let mut child = 0x2d;
    if cpu.ecx != 0 {
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            child = 0x28;
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                return start_dim(cpu, mem);
            }
        }
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, child)?;
    cpu.ecx = cpu.edi;
    push(cpu, mem, 6)?;
    mem.call(cpu, 0x22_edb8, 0x25_0e18)
}

fn start_dim(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let at = |offset: u32| cpu.edi.wrapping_add(offset);
    let (first, second, shown) = (at(0x67e), at(0x77e), at(0x810));
    let hosting = mem.u8(local(cpu, -2))?;
    cmp8(cpu, hosting.into(), cpu.ebx);
    let dim = hosting != cpu.ebx as u8;
    cmp(cpu, cpu.eax, cpu.ebx);
    mem.set_u8(first, if dim { 1 } else { cpu.ebx as u8 })?;
    mem.set_u8(second, if dim { 1 } else { cpu.ebx as u8 })?;
    if cpu.eax != cpu.ebx {
        let value = if dim { cpu.ebx as u8 } else { 1 };
        mem.set_u8(cpu.eax.wrapping_add(0x6e), value)?;
    }
    cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -1))?);
    let remembered = mem.u8(shown)?;
    cmp8(cpu, cpu.eax, remembered.into());
    if cpu.eax as u8 == remembered {
        return start_end(cpu, mem);
    }
    mem.call(cpu, 0x5_92f0, 0x25_0e5d)
}

fn start_focus(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 1)?;
    cpu.eax = cpu.edi;
    mem.call(cpu, 0x22_ecb4, 0x25_0eab)
}

fn start_remember(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -1))?);
    mem.set_u8(cpu.edi.wrapping_add(0x810), cpu.eax as u8)?;
    start_end(cpu, mem)
}

fn start_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EBX the screen: mutes and unmutes while a countdown runs.
fn lobby_mute_inputs(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let muted = |cpu: &CpuAbi| cpu.ebx.wrapping_add(0x813);
    // Each call takes the user (EAX), the group (ECX) and a button.
    let button = |cpu: &mut CpuAbi, mem: &mut Guest, button: u32, target, resume| -> Outcome {
        push(cpu, mem, button)?;
        cpu.eax = cpu.edi;
        cpu.ecx = cpu.esi;
        mem.call(cpu, target, resume)
    };
    match pc {
        0x25_0eb7 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x19_a902, 0x25_0ebe)
        }
        0x25_0ebe => {
            if zero8(cpu, cpu.eax) {
                return mute_clear(cpu, mem);
            }
            push(cpu, mem, 0xa)?;
            push(cpu, mem, 4)?;
            cpu.edi = pop(cpu, mem)?;
            push(cpu, mem, 3)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = cpu.edi;
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x14_8222, 0x25_0ed3)
        }
        0x25_0ed3 | 0x25_0ee2 => {
            if !zero8(cpu, cpu.eax) {
                return mute_all(cpu, mem);
            }
            let (which, next) = if pc == 0x25_0ed3 {
                (0x14, 0x25_0ee2)
            } else {
                (0x15, 0x25_0ef1)
            };
            button(cpu, mem, which, 0x14_8222, next)
        }
        0x25_0ef1 => {
            if zero8(cpu, cpu.eax) {
                return mute_clear(cpu, mem);
            }
            mute_all(cpu, mem)
        }
        0x25_0f09 => button(cpu, mem, 0x14, 0x14_8241, 0x25_0f14),
        0x25_0f14 => button(cpu, mem, 0x15, 0x14_8241, 0x25_0f1f),
        0x25_0f1f => {
            push(cpu, mem, 2)?;
            cpu.eax = pop(cpu, mem)?;
            mem.call(cpu, 0x23_6299, 0x25_0f27)
        }
        0x25_0f27 => {
            mem.set_u8(muted(cpu), 1)?;
            mute_end(cpu, mem)
        }
        _ => mute_end(cpu, mem),
    }
}

fn mute_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let already = mem.u8(cpu.ebx.wrapping_add(0x813))?;
    cmp8(cpu, already.into(), 0);
    if already != 0 {
        return mute_end(cpu, mem);
    }
    push(cpu, mem, 0xa)?;
    cpu.eax = cpu.edi;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x14_8241, 0x25_0f09)
}

fn mute_clear(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.set_u8(cpu.ebx.wrapping_add(0x813), 0)?;
    mute_end(cpu, mem)
}

fn mute_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX the screen, EBX the game variant: rebalances teams when they change.
fn lobby_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_0f3a => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = cpu.ebx;
            mem.call(cpu, 0x25_1364, 0x25_0f48)
        }
        0x25_0f48 => {
            let had = mem.u8(cpu.esi.wrapping_add(0x812))?;
            cmp8(cpu, had.into(), cpu.eax);
            if had == cpu.eax as u8 {
                return teams_remember(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            teams_user(cpu, mem)
        }
        0x25_0f7f => {
            let divisor = mem.u32(local(cpu, -4))? as i32;
            cpu.edx = ((cpu.eax as i32) >> 31) as u32;
            let dividend = (u64::from(cpu.edx) << 32 | u64::from(cpu.eax)) as i64;
            let quotient = dividend
                .checked_div(divisor.into())
                .and_then(|q| i32::try_from(q).ok());
            // The divisor is 1, 8 or the variant's nonzero team count.
            let Some(quotient) = quotient else {
                cpu.eip = 0x25_0f80;
                return Ok(TransferAbi::fault(ShimEvent::DIVIDE_ERROR));
            };
            cpu.eax = quotient as u32;
            cpu.edx = (dividend % i64::from(divisor)) as u32;
            push(cpu, mem, 0)?;
            cpu.eax = cpu.edi;
            let entry = cpu.esi.wrapping_add(cpu.edi.wrapping_mul(4));
            put_word(mem, entry.wrapping_add(0x816), cpu.edx as u16)?;
            mem.call(cpu, 0x25_0cda, 0x25_0f94)
        }
        0x25_0f94 => {
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x19_0262, 0x25_0f9b)
        }
        0x25_0f9b => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                return teams_user(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            teams_remember(cpu, mem)
        }
        _ => {
            mem.set_u8(cpu.esi.wrapping_add(0x812), cpu.eax as u8)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// The team count in `[ebp-4]`, then the user's index.
fn teams_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic(cpu, cpu.ebx);
    let count = local(cpu, -4);
    mem.set_u32(count, 1)?;
    if cpu.ebx != 0 {
        let flags = mem.u8(cpu.ebx.wrapping_add(0x48))?;
        logic8(cpu, u32::from(flags) & 1);
        if flags & 1 != 0 {
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(0xb4))?;
            logic(cpu, cpu.eax);
            mem.set_u32(count, 8)?;
            if cpu.eax != 0 {
                mem.set_u32(count, cpu.eax)?;
            }
        }
    }
    cpu.ecx = cpu.edi;
    mem.call(cpu, 0x18_fd7c, 0x25_0f7f)
}

fn teams_remember(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ebx;
    mem.call(cpu, 0x25_1364, 0x25_0faa)
}

/// `[esp+4]` the local user: leaves, warning when it ends the session.
fn lobby_leave(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let confirm = |cpu: &mut CpuAbi, mem: &mut Guest, resume: u32| -> Outcome {
        cpu.eax = stack(cpu, mem, 4)?;
        push(cpu, mem, 3)?;
        push(cpu, mem, 0xa)?;
        mem.call(cpu, 0x19_a78e, resume)
    };
    match pc {
        0x25_106c => mem.call(cpu, 0x19_a902, 0x25_1071),
        0x25_1071 => {
            let counting = !zero8(cpu, cpu.eax);
            let next = if counting { 0x25_107a } else { 0x25_108e };
            mem.call(cpu, 0x19_9f34, next)
        }
        0x25_107a => confirm(cpu, mem, 0x25_1087),
        0x25_108e => confirm(cpu, mem, 0x25_109b),
        0x25_109b => {
            if !zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 4);
            }
            push(cpu, mem, 2)?;
            cpu.eax = pop(cpu, mem)?;
            mem.call(cpu, 0x23_6299, 0x25_10a7)
        }
        _ => mem.ret(cpu, 4),
    }
}

fn lobby_queue_report(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_10aa => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            let players = mem.u32(0x51_ec08)?;
            cmp(cpu, players, 0);
            if players as i32 <= 0 {
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            let slot = local(cpu, -0x14);
            mem.u32(slot)?;
            mem.set_u32(slot, 0)?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, 0x23_3395)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
            push(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            mem.call(cpu, 0x14_9f49, 0x25_10d9)
        }
        0x25_10d9 => {
            cpu.eax = cpu.ecx;
            push(cpu, mem, cpu.eax)?;
            let target = mem.u32(local(cpu, -4))?;
            mem.call(cpu, target, 0x25_10df)
        }
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// AL whether the session has a team game chosen.
fn lobby_has_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_10e1 => {
            frame(cpu, mem)?;
            for value in [cpu.ecx, cpu.ecx, cpu.ebx, cpu.esi] {
                push(cpu, mem, value)?;
            }
            cpu.ebx = set_low(cpu.ebx, 0);
            logic8(cpu, 0);
            mem.call(cpu, 0x6_49c0, 0x25_10ef)
        }
        0x25_10ef => {
            cpu.esi = cpu.eax;
            for slot in [-8, -4] {
                cpu.eax = local(cpu, slot);
                push(cpu, mem, cpu.eax)?;
            }
            mem.call(cpu, 0x19_a84e, 0x25_10fe)
        }
        _ => {
            let mut chosen = false;
            if !zero8(cpu, cpu.eax) && logic(cpu, cpu.esi) != 0 {
                let map = mem.u32(local(cpu, -4))?;
                cmp(cpu, map, u32::MAX);
                chosen = map != u32::MAX;
                if !chosen {
                    cpu.esi = mem.u32(cpu.esi.wrapping_add(0x44))?;
                    cmp(cpu, cpu.esi, 1);
                    if cpu.esi as i32 >= 1 {
                        cmp(cpu, cpu.esi, 9);
                        chosen = cpu.esi as i32 <= 9;
                    }
                }
            }
            if chosen {
                cpu.ebx = set_low(cpu.ebx, 1);
            }
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// AL one: clears the pending start in the states that allow it.
fn lobby_cancel_start(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_1121 => mem.call(cpu, 0x19_989d, 0x25_1126),
        0x25_1126 => {
            cpu.eax = dec(cpu, cpu.eax);
            let mut cancel = cpu.eax == 0;
            for _ in 0..2 {
                if cancel {
                    break;
                }
                cpu.eax = dec(cpu, cpu.eax);
                cpu.eax = dec(cpu, cpu.eax);
                cancel = cpu.eax == 0;
            }
            if cancel {
                return mem.call(cpu, 0x19_a864, 0x25_1136);
            }
            cancel_end(cpu, mem)
        }
        _ => cancel_end(cpu, mem),
    }
}

fn cancel_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 1);
    mem.ret(cpu, 0)
}

/// EAX the number of teams the selected game allows.
fn lobby_team_count(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_1139 => {
            frame(cpu, mem)?;
            for value in [cpu.ecx, cpu.ecx, cpu.esi] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x25_10e1, 0x25_1144)
        }
        0x25_1144 => {
            if zero8(cpu, cpu.eax) {
                return team_count_end(cpu, mem, false);
            }
            mem.call(cpu, 0x6_49c0, 0x25_114d)
        }
        0x25_114d => {
            cpu.esi = cpu.eax;
            for slot in [-4, -8] {
                cpu.eax = local(cpu, slot);
                push(cpu, mem, cpu.eax)?;
            }
            mem.call(cpu, 0x19_a84e, 0x25_115c)
        }
        0x25_115c => {
            push_local(cpu, mem, -4)?;
            mem.call(cpu, 0x19_c5f0, 0x25_1164)
        }
        _ => {
            let mut allowed = false;
            if logic(cpu, cpu.eax) != 0 {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x44))?;
                cmp(cpu, cpu.ecx, 1);
                if cpu.ecx as i32 >= 1 {
                    cmp(cpu, cpu.ecx, 9);
                    if cpu.ecx as i32 <= 9 {
                        let at = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0xc54);
                        cpu.eax = mem.u8(at)?.into();
                        cmp(cpu, cpu.eax, 1);
                        allowed = cpu.eax as i32 > 1;
                    }
                }
            }
            team_count_end(cpu, mem, allowed)
        }
    }
}

fn team_count_end(cpu: &mut CpuAbi, mem: &mut Guest, allowed: bool) -> Outcome {
    if !allowed {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX a session state: whether the lobby can be left in it.
fn lobby_can_leave(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 0);
    logic8(cpu, 0);
    if leavable(cpu) {
        cpu.eax = set_low(cpu.eax, 1);
    }
    mem.ret(cpu, 0)
}

/// Retail's compare tree over the state, leaving its last flags.
fn leavable(cpu: &mut CpuAbi) -> bool {
    let state = cpu.ecx as i32;
    let mut against = |bound: i32| {
        cmp(cpu, state as u32, bound as u32);
        state.cmp(&bound)
    };
    if against(0xd).is_gt() {
        against(0xf).is_ge() && (against(0x16).is_le() || against(0x19).is_eq())
    } else {
        against(0xb).is_ge() || against(2).is_eq() || (against(4).is_gt() && against(7).is_le())
    }
}

fn lobby_remove_user(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_122f => mem.call(cpu, 0x19_9f34, 0x25_1234),
        0x25_1234 => {
            cpu.eax = stack(cpu, mem, 4)?;
            push(cpu, mem, 0xa)?;
            mem.call(cpu, 0x19_a7e9, 0x25_123f)
        }
        _ => mem.ret(cpu, 4),
    }
}

/// `[esp+4]` the local user asking to leave.
fn lobby_ask_leave(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_1284 => mem.call(cpu, 0x18_f911, 0x25_1289),
        0x25_1289 => {
            sub_flags(cpu, cpu.eax & 0xffff, 1, 16);
            if cpu.eax as u16 == 1 {
                cpu.ecx = stack(cpu, mem, 4)?;
                push(cpu, mem, 0)?;
                cpu.eax = logic(cpu, 0);
                push(cpu, mem, 0)?;
                cpu.eax = inc(cpu, cpu.eax);
                push(cpu, mem, 0x25_132e)?;
                cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
                for value in [cpu.eax, 4, 0x8b, 3] {
                    push(cpu, mem, value)?;
                }
                return mem.call(cpu, 0x19_b5af, 0x25_12b0);
            }
            cpu.eax = stack(cpu, mem, 4)?;
            cpu.eax = imul(cpu, cpu.eax, 0xc70);
            push(cpu, mem, 0x8b)?;
            cpu.eax = add(cpu, cpu.eax, 0x54_eae8);
            cpu.ecx = 0x25_12ec;
            mem.call(cpu, 0x24_b6ea, 0x25_12d0)
        }
        _ => mem.ret(cpu, 4),
    }
}

fn remove_confirmed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x25_12ec {
        push_at(cpu, mem, cpu.esp.wrapping_add(4))?;
        return mem.call(cpu, 0x25_122f, 0x25_12f5);
    }
    mem.ret(cpu, 8)
}

/// `[esp+4]` the local user, ECX its index: signs out or asks first.
fn lobby_ask_sign_out(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc != 0x25_12f8 {
        return mem.ret(cpu, 4);
    }
    cpu.eax = logic(cpu, 0);
    let user = mem.u8(cpu.esp.wrapping_add(4))?;
    cmp8(cpu, user.into(), cpu.eax);
    if user != cpu.eax as u8 {
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = inc(cpu, cpu.eax);
        push(cpu, mem, 0x25_1345)?;
        cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
        for value in [cpu.eax, 4, 0x8b, 3] {
            push(cpu, mem, value)?;
        }
        return mem.call(cpu, 0x19_b5af, 0x25_1319);
    }
    cpu.eax = logic(cpu, 0);
    cpu.eax = inc(cpu, cpu.eax);
    cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
    push(cpu, mem, 0x2b_8536)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x14_9ef3, 0x25_132b)
}

fn leave_confirmed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_132e => {
            push_at(cpu, mem, cpu.esp.wrapping_add(4))?;
            mem.call(cpu, 0x25_122f, 0x25_1337)
        }
        0x25_1337 => {
            push_at(cpu, mem, cpu.esp.wrapping_add(4))?;
            mem.call(cpu, 0x19_9e3c, 0x25_1340)
        }
        _ => cancel_answer(cpu, mem),
    }
}

fn sign_out_confirmed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_1345 => {
            push_at(cpu, mem, cpu.esp.wrapping_add(4))?;
            mem.call(cpu, 0x25_122f, 0x25_134e)
        }
        0x25_134e => {
            cpu.eax = logic(cpu, u32::MAX);
            mem.call(cpu, 0x19_a179, 0x25_1356)
        }
        0x25_1356 => {
            push_at(cpu, mem, cpu.esp.wrapping_add(4))?;
            mem.call(cpu, 0x19_9e3c, 0x25_135f)
        }
        _ => cancel_answer(cpu, mem),
    }
}

/// `mov al, 1; ret 4`.
fn cancel_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 1);
    mem.ret(cpu, 4)
}

/// EAX a game variant: whether it is a team game in a playable session.
fn lobby_team_game(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut team = false;
    if pc == 0x25_1364 {
        logic(cpu, cpu.eax);
        if cpu.eax != 0 {
            let flags = mem.u8(cpu.eax.wrapping_add(0x48))?;
            logic8(cpu, u32::from(flags) & 1);
            if flags & 1 != 0 {
                return mem.call(cpu, 0x19_9967, 0x25_1373);
            }
        }
    } else {
        team = !zero8(cpu, cpu.eax);
    }
    cpu.eax = logic(cpu, 0);
    if team {
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 0)
}

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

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

/// `push dword [at]`.
fn push_at(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let value = mem.u32(at)?;
    push(cpu, mem, value)
}

/// `push dword [ebp + offset]`.
fn push_local(cpu: &mut CpuAbi, mem: &mut Guest, offset: i32) -> Result<(), GuestFault> {
    push_at(cpu, mem, local(cpu, offset))
}

fn put_word(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

/// `movsd`.
fn move_word(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(direction(cpu));
    cpu.edi = cpu.edi.wrapping_add(direction(cpu));
    Ok(())
}

/// `or dword [at], -1`.
fn or_minus_one(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(())
}

fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Outcome {
    let target = mem.u32(table.wrapping_add(slot))?;
    mem.call(cpu, target, resume)
}

/// `mov al, bl; pop ebx; ret pops`.
fn answer_bl(cpu: &mut CpuAbi, mem: &mut Guest, pops: u32) -> Outcome {
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, pops)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI lobby screen method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI lobby screen method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected UI lobby screen method at {entry:#x}"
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
