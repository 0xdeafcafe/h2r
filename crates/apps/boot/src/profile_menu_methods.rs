//! The pause menu's option lists, the player settings and profile menus, the
//! single player profile select screen, the multiplayer settings menu and
//! what remains of the pregame lobby's input: loaders, constructors, handlers
//! and label population. Retained calls stay guest calls, so every callee and
//! virtual method runs as the lift left it. See
//! docs/recompiler/emit/lift-pruning.md.
//!
//! A body runs from its entry (step 0) or from the continuation after one of
//! its calls, numbered in address order. Retail addresses name the labels.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, leave, pop, push};

pub(crate) const FEATURE: &str = "host:profile_menu_methods";
pub(crate) const NAME: &str = "Profile menu method";

type Outcome = Result<TransferAbi, GuestFault>;
type Run = fn(At, &mut CpuAbi, &mut Guest) -> Outcome;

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

/// Where a body runs from.
#[derive(Clone, Copy)]
struct At {
    site: &'static Site,
    step: usize,
}

impl At {
    fn entry(self) -> u32 {
        self.site.entry
    }

    /// Calls `target`, continuing at `step`.
    fn call(self, cpu: &mut CpuAbi, mem: &mut Guest, target: u32, step: usize) -> Outcome {
        mem.call(cpu, target, self.site.resumes[step - 1])
    }

    /// Calls the virtual method at `offset` of the table in EAX.
    fn virtual_call(self, cpu: &mut CpuAbi, mem: &mut Guest, offset: u32, step: usize) -> Outcome {
        let target = mem.u32(cpu.eax.wrapping_add(offset))?;
        self.call(cpu, mem, target, step)
    }
}

// In address order.
static SITES: [Site; 75] = [
    site(
        0x23_23c3,
        62,
        0xd9b62b273e6629ff,
        load_screen,
        &[0x23_23cf, 0x23_23eb, 0x23_23fa],
    ),
    site(
        0x23_2439,
        49,
        0xd0129bd6dd14fa47,
        profile_label,
        &[0x23_2443, 0x23_2462],
    ),
    site(
        0x23_246a,
        62,
        0xf950332a1645636a,
        load_screen,
        &[0x23_2476, 0x23_2492, 0x23_24a1],
    ),
    site(
        0x23_252e,
        62,
        0x8fe8c315a43c27c8,
        load_screen,
        &[0x23_253a, 0x23_2556, 0x23_2565],
    ),
    site(
        0x23_26bc,
        18,
        0xd50953f0b03774fc,
        construct_pause_list,
        &[0x23_26c4],
    ),
    site(
        0x23_26ce,
        58,
        0x0637fc571ed6e8b3,
        pause_list_event,
        &[0x23_26f3, 0x23_26fa, 0x23_2704],
    ),
    site(
        0x23_284e,
        103,
        0x52c366d6b221e78a,
        pause_items,
        &[0x23_28b1],
    ),
    site(
        0x23_28b5,
        115,
        0xbb4ff8a465327e8b,
        pause_select,
        &[
            0x23_28cb, 0x23_28f9, 0x23_2900, 0x23_2907, 0x23_290e, 0x23_2918, 0x23_2922,
        ],
    ),
    site(
        0x23_296e,
        57,
        0xe6cc39913a82b5ae,
        pause_post_initialize,
        &[0x23_297d, 0x23_298a],
    ),
    site(
        0x23_29a7,
        344,
        0x5fc26575927bd893,
        confirm_leave,
        &[
            0x23_29b2, 0x23_29c0, 0x23_29c8, 0x23_29d7, 0x23_29ee, 0x23_2a01, 0x23_2a0d, 0x23_2a25,
            0x23_2a32, 0x23_2a38, 0x23_2a4a, 0x23_2a53, 0x23_2ae2, 0x23_2aea, 0x23_2af0, 0x23_2af9,
        ],
    ),
    site(
        0x23_2aff,
        100,
        0x1e8b28cdca22bd08,
        pick_profile,
        &[
            0x23_2b14, 0x23_2b1f, 0x23_2b28, 0x23_2b32, 0x23_2b3b, 0x23_2b5a, 0x23_2b60,
        ],
    ),
    site(
        0x23_2b63,
        81,
        0x9dab044b2a110d8a,
        pick_and_close,
        &[0x23_2b73, 0x23_2b7e, 0x23_2b87, 0x23_2ba9, 0x23_2baf],
    ),
    site(
        0x23_2bb4,
        81,
        0x77c6b60c15b79e7c,
        pick_if_allowed,
        &[0x23_2bbf, 0x23_2bcf, 0x23_2bd8, 0x23_2bfa, 0x23_2c00],
    ),
    site(
        0x23_2c05,
        72,
        0x50389ac487b5ecf4,
        pick_settings,
        &[0x23_2c17, 0x23_2c20, 0x23_2c42, 0x23_2c48],
    ),
    site(
        0x23_2c4d,
        81,
        0xf89bfcaf8ac19403,
        confirm_end_game,
        &[
            0x23_2c53, 0x23_2c5a, 0x23_2c83, 0x23_2c8b, 0x23_2c91, 0x23_2c9a,
        ],
    ),
    site(
        0x23_2c9e,
        94,
        0xb9c10c2aec669dbc,
        leave_confirmed,
        &[0x23_2ca4, 0x23_2cb8, 0x23_2cc5, 0x23_2cd1, 0x23_2cf5],
    ),
    site(
        0x23_2cfc,
        10,
        0xe8cf25d23802137b,
        end_confirmed,
        &[0x23_2d01],
    ),
    site(
        0x23_2d06,
        57,
        0x234dbdb7b877f3b1,
        may_change_team,
        &[0x23_2d0f, 0x23_2d1a],
    ),
    site(
        0x23_6a7f,
        42,
        0xafafdf84bc6e44ad,
        variant_interface,
        &[0x23_6a87],
    ),
    site(0x23_6ccf, 28, 0x14b6b90286bb3587, motion_sensor_shape, &[]),
    site(0x23_7379, 30, 0xd0020e2518e605b6, teams_shape, &[]),
    site(
        0x24_9fa3,
        29,
        0x12a1ab9c86c3e18c,
        refresh_profiles,
        &[0x24_9fb2, 0x24_9fb9, 0x24_9fbe],
    ),
    site(0x24_9fc0, 12, 0x0d40773b2150540c, dispose_profiles, &[]),
    site(
        0x24_9fcc,
        83,
        0x8715c504521441b6,
        reselect_profile,
        &[0x24_9fda, 0x24_9fe2, 0x24_a00b, 0x24_a01b],
    ),
    site(
        0x24_a01f,
        124,
        0xbf6d2a6578ad76b7,
        update_profiles,
        &[0x24_a02e, 0x24_a03a, 0x24_a046, 0x24_a07a, 0x24_a093],
    ),
    site(
        0x24_a09b,
        181,
        0x3b376643df71eb7a,
        profile_row,
        &[
            0x24_a0c0, 0x24_a0fb, 0x24_a109, 0x24_a113, 0x24_a11c, 0x24_a149,
        ],
    ),
    site(
        0x24_a150,
        64,
        0x3c9d6e8e0457bdc4,
        rebuild_profiles,
        &[0x24_a159, 0x24_a168, 0x24_a187, 0x24_a18d],
    ),
    site(
        0x24_a190,
        343,
        0xaffdc14aa3187918,
        list_profiles,
        &[
            0x24_a19d, 0x24_a1aa, 0x24_a1b1, 0x24_a1d4, 0x24_a1de, 0x24_a1f7, 0x24_a1fd, 0x24_a202,
            0x24_a213, 0x24_a22f, 0x24_a262, 0x24_a26e, 0x24_a295, 0x24_a2bb, 0x24_a2e2,
        ],
    ),
    site(
        0x24_a2e7,
        39,
        0x6106b1b55d5483b7,
        saved_profile_error,
        &[0x24_a2f6, 0x24_a30b],
    ),
    site(
        0x24_a30e,
        541,
        0xee98d60eee2c84bb,
        choose_profile,
        &[
            0x24_a32e, 0x24_a351, 0x24_a36d, 0x24_a376, 0x24_a37f, 0x24_a38f, 0x24_a3b9, 0x24_a3da,
            0x24_a3e0, 0x24_a419, 0x24_a421, 0x24_a435, 0x24_a447, 0x24_a479, 0x24_a493, 0x24_a4bd,
            0x24_a4c3, 0x24_a4d6, 0x24_a4e0, 0x24_a4e9, 0x24_a521,
        ],
    ),
    site(
        0x24_a52b,
        290,
        0xb7d75cf196a11658,
        refresh_details,
        &[0x24_a541, 0x24_a555, 0x24_a574, 0x24_a62a, 0x24_a63f],
    ),
    site(
        0x24_a64d,
        68,
        0xf46df83b69002680,
        find_appearance,
        &[0x24_a65b],
    ),
    site(
        0x24_a691,
        210,
        0xaab628259f7b6e3a,
        profile_path,
        &[
            0x24_a6a2, 0x24_a705, 0x24_a716, 0x24_a722, 0x24_a72d, 0x24_a739,
        ],
    ),
    site(
        0x24_a763,
        92,
        0x29de27b64d4bcf88,
        focused_details,
        &[0x24_a772, 0x24_a77a, 0x24_a791],
    ),
    site(
        0x24_a7bf,
        45,
        0xf9dd24a822112e5f,
        profiles_post_initialize,
        &[0x24_a7ce, 0x24_a7d5, 0x24_a7e3],
    ),
    site(0x24_a7ec, 33, 0x4bbcb78d629697f1, show_emblem, &[0x24_a809]),
    site(
        0x24_a80d,
        27,
        0x658c253e95cf265e,
        initialize_profiles,
        &[0x24_a819, 0x24_a824],
    ),
    site(
        0x24_a828,
        45,
        0xae04a2d2c19f1234,
        cache_details,
        &[0x24_a837],
    ),
    site(
        0x24_a855,
        49,
        0x75db252d70b6df3d,
        creating_profile,
        &[0x24_a861, 0x24_a86c],
    ),
    site(
        0x24_a886,
        587,
        0xd997e75ed88b5adb,
        describe_profile,
        &[
            0x24_a89e, 0x24_a8a3, 0x24_a8ad, 0x24_a8f5, 0x24_a902, 0x24_a90f, 0x24_a959, 0x24_a96a,
            0x24_a9a9, 0x24_a9ba, 0x24_a9d8, 0x24_a9df, 0x24_a9ee, 0x24_a9fb, 0x24_aa05, 0x24_aa0e,
            0x24_aa16, 0x24_aa1d, 0x24_aa27, 0x24_aa34, 0x24_aa58, 0x24_aa84, 0x24_aa93, 0x24_aaa3,
            0x24_aaad, 0x24_aabf, 0x24_aac9,
        ],
    ),
    site(
        0x24_aad1,
        23,
        0x65b73abe57988fac,
        delete_confirmed,
        &[0x24_aadc],
    ),
    site(
        0x24_aae8,
        36,
        0xb9fc12647edabf48,
        may_import,
        &[0x24_aaf8, 0x24_ab01],
    ),
    site(
        0x24_ab0c,
        162,
        0x99616aee4b2470ee,
        find_import,
        &[0x24_ab1e, 0x24_ab41],
    ),
    site(
        0x25_0a43,
        72,
        0x8e3a5706eb98d319,
        game_type_bitmap,
        &[0x25_0a86],
    ),
    site(
        0x25_0b1e,
        444,
        0x65e101ca70a03a78,
        lobby_event,
        &[
            0x25_0b2b, 0x25_0b38, 0x25_0b9c, 0x25_0bae, 0x25_0bbf, 0x25_0bc6, 0x25_0bcf, 0x25_0bd9,
            0x25_0c09, 0x25_0c12, 0x25_0c1e, 0x25_0c2b, 0x25_0c3e, 0x25_0c4e, 0x25_0c69, 0x25_0c9e,
            0x25_0ca7, 0x25_0cb0, 0x25_0cba, 0x25_0cc8, 0x25_0cd5,
        ],
    ),
    site(
        0x2b_4ed2,
        69,
        0x86ad93fecb8fedac,
        load_screen,
        &[0x2b_4ede, 0x2b_4efa, 0x2b_4f10],
    ),
    site(
        0x2b_4f17,
        69,
        0xbe09166499b0f1b2,
        load_screen,
        &[0x2b_4f23, 0x2b_4f3f, 0x2b_4f55],
    ),
    site(
        0x2b_505c,
        48,
        0x9951f8329c7d6782,
        may_change_settings,
        &[0x2b_5068, 0x2b_5075, 0x2b_5080],
    ),
    site(
        0x2b_508c,
        77,
        0x98f1a16652ed5691,
        player_settings_items,
        &[0x2b_50d5],
    ),
    site(
        0x2b_50d9,
        222,
        0x0947f09f9ae6ac0d,
        player_settings_select,
        &[
            0x2b_510e, 0x2b_5117, 0x2b_5136, 0x2b_517d, 0x2b_5184, 0x2b_5194, 0x2b_519e, 0x2b_51a9,
            0x2b_51b0,
        ],
    ),
    site(
        0x2b_7714,
        62,
        0xd4177bba339748e4,
        load_screen,
        &[0x2b_7720, 0x2b_773c, 0x2b_774b],
    ),
    site(
        0x2b_77a8,
        62,
        0x5f5209b10c91951c,
        load_screen,
        &[0x2b_77b4, 0x2b_77d0, 0x2b_77df],
    ),
    site(
        0x2b_7887,
        62,
        0x91f355ae6c144272,
        load_screen,
        &[0x2b_7893, 0x2b_78af, 0x2b_78be],
    ),
    site(
        0x2b_7990,
        105,
        0x76bc8a13c21b728d,
        edit_menu_label,
        &[0x2b_79a2, 0x2b_79f4],
    ),
    site(
        0x2b_7abe,
        138,
        0xe317a2f7915df971,
        edit_menu_event,
        &[
            0x2b_7b0a, 0x2b_7b19, 0x2b_7b1e, 0x2b_7b25, 0x2b_7b2e, 0x2b_7b37, 0x2b_7b44,
        ],
    ),
    site(
        0x2c_87be,
        64,
        0x6ced4a9876822a40,
        construct_variant_screen,
        &[0x2c_87d9],
    ),
    site(
        0x2c_87fe,
        62,
        0x468dea596e65e7ed,
        variant_screen_event,
        &[0x2c_8839],
    ),
    site(
        0x2c_8858,
        62,
        0x70781c6f33143c23,
        load_screen,
        &[0x2c_8864, 0x2c_8880, 0x2c_888f],
    ),
    site(
        0x2c_8896,
        63,
        0xaa7ad5cc1c4aa64f,
        load_screen,
        &[0x2c_88a2, 0x2c_88bf, 0x2c_88ce],
    ),
    site(
        0x2c_88d5,
        75,
        0xbb9f947ab8f28441,
        construct_category,
        &[0x2c_8903, 0x2c_8913],
    ),
    site(0x2c_8920, 22, 0x107f7f3eb0c650b9, category_loader, &[]),
    site(
        0x2c_8954,
        68,
        0x44ca0082e9c0122b,
        load_mode,
        &[0x2c_8962, 0x2c_8978, 0x2c_8993],
    ),
    site(
        0x2c_8998,
        16,
        0xed260679ebb746f4,
        activate_mode,
        &[0x2c_89a4],
    ),
    site(
        0x2c_89a8,
        17,
        0x92af79c500e2863b,
        activate_mode,
        &[0x2c_89b5],
    ),
    site(
        0x2c_89b9,
        17,
        0x98cb826e62a34e1b,
        activate_mode,
        &[0x2c_89c6],
    ),
    site(
        0x2c_89ca,
        17,
        0x2ab493d23e63c8b3,
        activate_mode,
        &[0x2c_89d7],
    ),
    site(0x2c_89db, 39, 0x3766ad9aa81fd2ab, mode_handler, &[]),
    site(
        0x2c_8a02,
        59,
        0xd734a0f880b3ee08,
        construct_mode,
        &[0x2c_8a20, 0x2c_8a2f],
    ),
    site(
        0x2c_8a3d,
        50,
        0xf75a45e09e4b66d5,
        time_limit_label,
        &[0x2c_8a67],
    ),
    site(0x2c_8a6f, 11, 0x91ada528f6be1390, mode_load_function, &[]),
    site(
        0x2c_8a8f,
        60,
        0x1ca7992acce987dd,
        load_screen,
        &[0x2c_8a9b, 0x2c_8ab5, 0x2c_8ac4],
    ),
    site(
        0x2c_8acb,
        52,
        0x6a02456bbd598791,
        construct_options,
        &[0x2c_8ae9, 0x2c_8af8],
    ),
    site(
        0x2c_8b05,
        45,
        0xc26701ac5d8f42e7,
        option_label,
        &[0x2c_8b12, 0x2c_8b2a],
    ),
    site(
        0x2c_8bf5,
        263,
        0x47aa66cb5f7adea6,
        describe_option,
        &[
            0x2c_8c09, 0x2c_8c18, 0x2c_8c5b, 0x2c_8c68, 0x2c_8c77, 0x2c_8c84, 0x2c_8c90, 0x2c_8ca3,
            0x2c_8cb6, 0x2c_8cc9, 0x2c_8cd6, 0x2c_8ce2, 0x2c_8cee, 0x2c_8cf6,
        ],
    ),
    site(
        0x2c_8d7c,
        113,
        0x401401f4a9419a84,
        preview_emblems,
        &[
            0x2c_8d8f, 0x2c_8db4, 0x2c_8dc1, 0x2c_8dd0, 0x2c_8ddd, 0x2c_8de8,
        ],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // Retained callees, then the handlers passed on as data.
    CALLEES.into_iter().map(|(target, _)| target).chain([
        0x23_1db5, 0x23_25fb, 0x24_b4a9, 0x2b_2801, 0x2b_a45b, 0x2b_aa9b,
    ])
}

/// Every fixed callee outside this module and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 121] = [
    (0x5_92f0, 0),
    (0x5_9330, 0),
    (0x6_49c0, 0),
    (0x6_c7e0, 0),
    (0x6_c800, 4),
    (0x6_c830, 0),
    (0x8_d7c0, 0),
    (0x12_0df0, 4),
    (0x12_0e20, 0),
    (0x13_ee20, 4),
    (0x13_fac0, 0),
    (0x13_fc90, 0),
    (0x14_7f6d, 0),
    (0x14_800c, 0),
    (0x14_82e8, 0),
    (0x14_8ada, 4),
    (0x14_8b27, 4),
    (0x14_8bff, 0),
    (0x14_8c3e, 8),
    (0x14_917c, 4),
    (0x14_986f, 4),
    (0x14_9b5a, 4),
    (0x14_9da5, 4),
    (0x14_9f49, 16),
    (0x15_3850, 0),
    (0x16_30b0, 0),
    (0x16_b7a0, 0),
    (0x16_b840, 0),
    (0x16_bae0, 0),
    (0x16_bb50, 0),
    (0x18_f911, 0),
    (0x18_fc44, 0),
    (0x18_fc75, 4),
    (0x19_00a5, 0),
    (0x19_00be, 0),
    (0x19_00ff, 4),
    (0x19_05bf, 8),
    (0x19_060a, 0),
    (0x19_06da, 0),
    (0x19_989d, 0),
    (0x19_9967, 0),
    (0x19_9971, 0),
    (0x19_99f9, 0),
    (0x19_9e3c, 4),
    (0x19_9ebc, 0),
    (0x19_9f34, 0),
    (0x19_9f6d, 0),
    (0x19_9fd6, 0),
    (0x19_a0c5, 0),
    (0x19_a1bd, 0),
    (0x19_a279, 0),
    (0x19_a7e9, 4),
    (0x19_a902, 0),
    (0x19_b527, 24),
    (0x19_b590, 20),
    (0x19_b5af, 28),
    (0x19_c1f0, 4),
    (0x19_c440, 8),
    (0x19_c4e0, 4),
    (0x1a_0540, 0),
    (0x1a_06f0, 8),
    (0x1a_2c81, 0),
    (0x1a_47fd, 4),
    (0x21_5900, 20),
    (0x21_5b50, 0),
    (0x22_e391, 0),
    (0x22_e957, 4),
    (0x22_eb18, 0),
    (0x22_edb8, 12),
    (0x22_ee47, 12),
    (0x22_eeee, 0),
    (0x22_f042, 8),
    (0x22_f672, 0),
    (0x23_00ea, 4),
    (0x23_021e, 4),
    (0x23_0451, 20),
    (0x23_2401, 12),
    (0x23_24a8, 12),
    (0x23_256c, 12),
    (0x23_6299, 0),
    (0x23_65e0, 0),
    (0x24_abae, 0),
    (0x24_ac05, 4),
    (0x24_b621, 0),
    (0x24_b652, 0),
    (0x24_b664, 0),
    (0x24_b70d, 0),
    (0x24_b779, 0),
    (0x24_bb9c, 0),
    (0x24_bbd0, 0),
    (0x24_bd61, 0),
    (0x24_c0c4, 0),
    (0x24_c166, 0),
    (0x24_c447, 0),
    (0x24_c515, 4),
    (0x24_c591, 4),
    (0x24_c75c, 12),
    (0x25_0cda, 4),
    (0x25_0d5c, 4),
    (0x25_106c, 4),
    (0x25_10aa, 0),
    (0x25_11b6, 0),
    (0x25_122f, 4),
    (0x25_3b1a, 4),
    (0x25_3c06, 0),
    (0x25_3c3a, 4),
    (0x2a_fd10, 4),
    (0x2b_0a14, 0),
    (0x2b_10a3, 4),
    (0x2b_2327, 0),
    (0x2b_28ca, 12),
    (0x2b_2955, 12),
    (0x2b_7752, 12),
    (0x2b_77e6, 12),
    (0x2b_78c5, 12),
    (0x2c_b018, 8),
    (0x2c_b23f, 4),
    (0x2c_b3e0, 4),
    (0x32_0560, 0),
    (0x32_1fcd, 0),
    (0x33_03c7, 0),
];

const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const GET_CHILD: u32 = 0x22_edb8;
const BIND_HANDLER: u32 = 0x14_9f49;
const SET_LABEL: u32 = 0x25_3b1a;
/// The settings variant the multiplayer screens edit, `VARIANT_DWORDS` long.
const EDITED_VARIANT: u32 = 0x54_e5d8;
const VARIANT_DWORDS: u32 = 0x78;
const CURRENT_PROFILE: u32 = 0x54_e5d4;
const PENDING_DELETE: u32 = 0x47_0a60;
const IMPORTED: u32 = 0x51_ec90;
/// The emblem and game options the variant editor previews.
const OPTIONS: u32 = 0x54_e6f0;

/// How a loader hands the allocation to its constructor, which takes it in EAX.
#[derive(Clone, Copy)]
enum Passes {
    /// EDI holds it too.
    Edi,
    /// Only EAX.
    Eax,
    /// EDI holds a mode instead.
    Mode(u32),
}

/// A screen's load request handler: size, constructor and the flag bytes it
/// sets after `+0x6c`.
fn load_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (size, constructor, passes, flag): (u32, u32, Passes, u32) = match at.entry() {
        0x23_23c3 => (0x8b4, 0x23_2401, Passes::Edi, 0),
        0x23_246a => (0x934, 0x23_24a8, Passes::Edi, 0),
        0x23_252e => (0x8b4, 0x23_256c, Passes::Edi, 0),
        0x2b_4ed2 => (0x7b8, 0x2b_28ca, Passes::Edi, 0x79c),
        0x2b_4f17 => (0x8b8, 0x2b_2955, Passes::Edi, 0x89c),
        0x2b_7714 => (0x9b4, 0x2b_7752, Passes::Edi, 0),
        0x2b_77a8 => (0xa34, 0x2b_77e6, Passes::Edi, 0),
        0x2b_7887 => (0x834, 0x2b_78c5, Passes::Edi, 0),
        0x2c_8858 => (0xaa0, 0x2c_88d5, Passes::Mode(0), 0),
        0x2c_8896 => (0xaa0, 0x2c_88d5, Passes::Mode(1), 0),
        _ => (0x998, 0x2c_8acb, Passes::Eax, 0),
    };
    let show = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
        if flag != 0 {
            mem.set_u8(cpu.edi.wrapping_add(flag), 1)?;
        }
        at.call(cpu, mem, SHOW_SCREEN, 3)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, size)?;
            at.call(cpu, mem, ALLOCATE, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            cpu.ebx = stack(cpu, mem, 0xc)?;
            if cpu.eax == 0 {
                cpu.edi = logic(cpu, 0);
                return show(cpu, mem);
            }
            cpu.ecx = logic(cpu, 0);
            cpu.ecx = read_word(mem, cpu.ebx.wrapping_add(2))?.into();
            match passes {
                Passes::Edi => cpu.edi = cpu.eax,
                Passes::Eax => {}
                Passes::Mode(mode) => {
                    cpu.edi = logic(cpu, 0);
                    if mode == 1 {
                        cpu.edi = inc(cpu, cpu.edi);
                    }
                }
            }
            push(cpu, mem, cpu.ecx)?;
            push_memory(cpu, mem, cpu.ebx.wrapping_add(8))?;
            push_memory(cpu, mem, cpu.ebx.wrapping_add(4))?;
            at.call(cpu, mem, constructor, 2)
        }
        2 => {
            cpu.edi = cpu.eax;
            show(cpu, mem)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// ECX the menu: labels it with the focused player's name.
fn profile_label(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x1a_2c81, 1)
        }
        1 => {
            cpu.ecx = logic(cpu, 0);
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.eax = imul(cpu, cpu.eax, 0xc70);
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x54_eae0))?;
            }
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.esi.wrapping_add(0x614);
            at.call(cpu, mem, 0x24_c591, 2)
        }
        _ => {
            cpu.ecx = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x22_f672))
        }
    }
}

/// ECX the pause menu's list.
fn construct_pause_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        return at.call(cpu, mem, 0x24_abae, 1);
    }
    mem.set_u32(cpu.esi, 0x45_92f0)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The list's key handler: back, start and B close the menu.
fn pause_list_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            let kind = mem.u32(cpu.esi)?;
            cmp(cpu, kind, 5);
            if kind == 5 {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
                let mut closes = false;
                for button in [0xc, 0xd, 1] {
                    cmp(cpu, cpu.eax, button);
                    if cpu.eax == button {
                        closes = true;
                        break;
                    }
                }
                if closes {
                    push(cpu, mem, 3)?;
                    cpu.edx = cpu.ecx;
                    return at.call(cpu, mem, 0x22_eeee, 1);
                }
            }
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x24_ac05, 3)
        }
        1 => {
            cpu.ecx = cpu.eax;
            at.call(cpu, mem, 0x22_e957, 2)
        }
        step => {
            if step == 2 {
                cpu.eax = set_low(cpu.eax, 1);
            }
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// Builds a list's `{index, label}` rows on the stack and hands them to the
/// list; `[ebp+8]` is the screen.
fn menu_items(at: At, cpu: &mut CpuAbi, mem: &mut Guest, labels: &[u32]) -> Outcome {
    if at.step != 0 {
        leave(cpu, mem)?;
        return mem.ret(cpu, 8);
    }
    let size = 8 * labels.len() as u32;
    frame(cpu, mem)?;
    reserve(cpu, size);
    let rows = cpu.ebp.wrapping_sub(size);
    mem.read::<2>(rows)?;
    mem.write(rows, 0u16.to_le_bytes())?;
    logic(cpu, 0);
    push(cpu, mem, labels.len() as u32)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(local(cpu, 8))?;
    cpu.eax = rows;
    for (index, &label) in (0u16..).zip(labels) {
        let row = rows.wrapping_add(8 * u32::from(index));
        if index != 0 {
            mem.write(row, index.to_le_bytes())?;
        }
        mem.set_u32(row.wrapping_add(4), label)?;
    }
    at.call(cpu, mem, 0x24_c75c, 1)
}

fn pause_items(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    menu_items(
        at,
        cpu,
        mem,
        &[
            0x0a00_01b7,
            0x0800_0286,
            0x0c00_01b9,
            0x0c00_01ba,
            0x1c00_01bb,
            0x0800_01bd,
        ],
    )
}

fn player_settings_items(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    menu_items(
        at,
        cpu,
        mem,
        &[0x1300_02ef, 0x0c00_0302, 0x0d00_0301, 0x1200_02f2],
    )
}

/// The pause list's selection: dispatches on the row's index.
fn pause_select(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            cpu.eax = mem.u32(local(cpu, 0xc))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.eax)?;
            cmp(cpu, cpu.edi, u32::MAX);
            cpu.edx = cpu.ecx;
            if cpu.edi == u32::MAX {
                cpu.edi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x22_eeee, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x70))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.edi = logic(cpu, cpu.edi & 0xffff);
            cpu.ecx = cpu.eax.wrapping_add(cpu.edi.wrapping_mul(4));
            cpu.ecx = read_word(mem, cpu.ecx.wrapping_add(2))? as i16 as u32;
            cmp(cpu, cpu.ecx, 0);
            if cpu.ecx == 0 {
                push_memory(cpu, mem, local(cpu, 8))?;
                return at.call(cpu, mem, 0x23_29a7, 7);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                cpu.edi = mem.u32(local(cpu, 8))?;
                return at.call(cpu, mem, 0x23_2aff, 6);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            push_memory(cpu, mem, local(cpu, 8))?;
            if cpu.ecx == 0 {
                return at.call(cpu, mem, 0x23_2b63, 5);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                return at.call(cpu, mem, 0x23_2bb4, 4);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                return at.call(cpu, mem, 0x23_2c05, 3);
            }
            at.call(cpu, mem, 0x23_2c4d, 2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            mem.ret(cpu, 8)
        }
    }
}

/// ECX the pause menu: enables its row for the focused player.
fn pause_post_initialize(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.ecx = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        Ok(TransferAbi::jump(0x22_e391))
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, 4)?;
            push(cpu, mem, 8)?;
            cpu.edi = cpu.ecx;
            at.call(cpu, mem, GET_CHILD, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            logic(cpu, cpu.esi);
            if cpu.esi == 0 {
                return finish(cpu, mem);
            }
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x1a_2c81, 2)
        }
        _ => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.eax = imul(cpu, cpu.eax, 0xc70);
                let allowed = mem.u8(cpu.eax.wrapping_add(0x54_ed4d))?;
                cpu.eax = set_low(cpu.eax, allowed);
                mem.set_u8(cpu.esi.wrapping_add(0x6e), allowed)?;
            }
            finish(cpu, mem)
        }
    }
}

/// `sbb r8, r8; inc r8`: one without a borrow, zero with one.
fn not_borrow8(cpu: &mut CpuAbi) -> u8 {
    let carry = cpu.eflags & CF;
    sub_flags(cpu, 0, carry, 8);
    let value = 0u8.wrapping_sub(carry as u8);
    inc8_flags(cpu, value);
    value.wrapping_add(1)
}

/// `dec eax; neg eax; sbb al, al; inc al` on a register: whether it was one.
fn is_one(cpu: &mut CpuAbi, value: &mut u32) {
    *value = dec(cpu, *value);
    *value = neg(cpu, *value);
    let one = not_borrow8(cpu);
    *value = set_low(*value, one);
}

/// `edx = 1 << [[pointer] + 4]`, the input source's mask.
fn source_mask(cpu: &mut CpuAbi, mem: &Guest, pointer: u32) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(pointer)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.edx = logic(cpu, 0);
    cpu.edx = inc(cpu, cpu.edx);
    cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
    Ok(())
}

/// The leave game row: picks the warning the player is shown.
fn confirm_leave(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let flag = |cpu: &CpuAbi, offset: i32| local(cpu, offset);
    // `mov al, [ebp-1]; neg al; sbb eax, eax`.
    let spread = |cpu: &mut CpuAbi, mem: &Guest| -> Result<(), GuestFault> {
        let value = mem.u8(local(cpu, -1))?;
        sub_flags(cpu, 0, value.into(), 8);
        cpu.eax = borrow(cpu);
        Ok(())
    };
    // `0x232ac7`: asks with the message in EAX.
    let ask = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, cpu.eax)?;
        let pointer = mem.u32(local(cpu, 8))?;
        cpu.eax = mem.u32(pointer)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.eax = mem.u32(cpu.esi)?;
        cpu.edx = logic(cpu, 0);
        cpu.edx = inc(cpu, cpu.edx);
        cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
        push(cpu, mem, 0x23_2c9e)?;
        cpu.ecx = cpu.esi;
        push(cpu, mem, cpu.edx)?;
        at.virtual_call(cpu, mem, 0x54, 13)
    };
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 4)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            for value in [cpu.ecx, cpu.ebx, cpu.edi] {
                push(cpu, mem, value)?;
            }
            at.call(cpu, mem, 0x19_9ebc, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            cpu.ebx = dec(cpu, cpu.ebx);
            cpu.ebx = neg(cpu, cpu.ebx);
            let one = not_borrow8(cpu);
            cpu.ebx = set_low(cpu.ebx, one);
            at.call(cpu, mem, 0x5_92f0, 2)
        }
        2 => {
            mem.set_u8(flag(cpu, -1), cpu.eax as u8)?;
            at.call(cpu, mem, 0x19_9f34, 3)
        }
        3 => {
            let mut eax = cpu.eax;
            is_one(cpu, &mut eax);
            cpu.eax = eax;
            mem.set_u8(flag(cpu, -2), cpu.eax as u8)?;
            at.call(cpu, mem, 0x19_99f9, 4)
        }
        4 => {
            if !zero8(cpu, cpu.eax) {
                let pointer = mem.u32(local(cpu, 8))?;
                cpu.eax = mem.u32(pointer)?;
                cpu.edi = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.eax = cpu.edi;
                return at.call(cpu, mem, 0x19_00a5, 5);
            }
            // Offline.
            if !zero8(cpu, cpu.ebx) {
                cpu.eax = 0xb0;
            } else {
                spread(cpu, mem)?;
                cpu.eax = logic(cpu, cpu.eax & 0x6a);
                cpu.eax = add(cpu, cpu.eax, 0x37);
            }
            ask(cpu, mem)
        }
        5 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = 0xba;
                return ask(cpu, mem);
            }
            at.call(cpu, mem, 0x19_00be, 6)
        }
        6 => {
            sub_flags(cpu, cpu.eax & 0xffff, 1, 16);
            if cpu.eax as u16 == 1 {
                return at.call(cpu, mem, 0x19_9971, 11);
            }
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x19_00ff, 7)
        }
        7 => {
            logic_flags(cpu, cpu.eax as u16 as i16 as u32);
            if cpu.eax as i16 <= 0 {
                push(cpu, mem, 7)?;
                cpu.eax = pop(cpu, mem)?;
                return ask(cpu, mem);
            }
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = cpu.edi;
            cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
            push(cpu, mem, 0)?;
            push(cpu, mem, 0)?;
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.esi)?;
            at.virtual_call(cpu, mem, 0x54, 8)
        }
        8 => {
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, 0x88)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x50, 9)
        }
        9 => {
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x19_b527, 10)
        }
        10 => finish(cpu, mem),
        11 => {
            if !zero8(cpu, cpu.eax) {
                return at.call(cpu, mem, 0x19_a0c5, 12);
            }
            if zero8(cpu, cpu.ebx) {
                let host = mem.u8(flag(cpu, -2))?;
                cmp8(cpu, host.into(), cpu.ebx);
                if host == cpu.ebx as u8 {
                    cpu.eax = logic(cpu, 0);
                    let local = mem.u8(flag(cpu, -1))?;
                    cmp8(cpu, local.into(), cpu.eax);
                    cpu.eax = u32::from(local == 0);
                    cpu.eax = cpu.eax.wrapping_mul(2).wrapping_add(0xb3);
                    return ask(cpu, mem);
                }
            }
            cpu.eax = 0xb4;
            ask(cpu, mem)
        }
        12 => {
            if !zero8(cpu, cpu.eax) {
                if !zero8(cpu, cpu.ebx) {
                    cpu.eax = 0xbb;
                } else {
                    spread(cpu, mem)?;
                    cpu.eax = add(cpu, cpu.eax, 0xb2);
                }
                return ask(cpu, mem);
            }
            if zero8(cpu, cpu.ebx) {
                let host = mem.u8(flag(cpu, -2))?;
                cmp8(cpu, host.into(), cpu.ebx);
                if host == cpu.ebx as u8 {
                    spread(cpu, mem)?;
                    cpu.eax = add(cpu, cpu.eax, 0xbe);
                    return ask(cpu, mem);
                }
            }
            cpu.eax = 0xbc;
            ask(cpu, mem)
        }
        13 => {
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x50, 14)
        }
        14 => {
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x19_b590, 15)
        }
        15 => {
            push(cpu, mem, 3)?;
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, 0x22_e957, 16)
        }
        _ => finish(cpu, mem),
    }
}

/// Binds `handler` to the input source `[pointer]` and runs the binder. The
/// block is the frame's first 0x20 bytes; the table pointer's results are
/// EAX and `context`.
fn bind(
    at: At,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    handler: u32,
    context: u32,
    pointer: u32,
    step: usize,
) -> Outcome {
    push(cpu, mem, handler)?;
    push(cpu, mem, context)?;
    push(cpu, mem, cpu.eax)?;
    source_mask(cpu, mem, pointer)?;
    cpu.eax = set_word(cpu.eax, 0);
    logic(cpu, 0);
    cpu.ecx = local(cpu, -0x20);
    push(cpu, mem, cpu.edx)?;
    cpu.edx = logic(cpu, 0);
    at.call(cpu, mem, BIND_HANDLER, step)
}

/// Calls the callback the binder left in the frame.
fn run_binder(at: At, cpu: &mut CpuAbi, mem: &mut Guest, step: usize) -> Outcome {
    cpu.eax = cpu.ecx;
    push(cpu, mem, cpu.eax)?;
    let callback = mem.u32(local(cpu, -4))?;
    at.call(cpu, mem, callback, step)
}

/// `and dword [ebp-0x14], 0`: the binder block's flags.
fn clear_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.u32(local(cpu, -0x14))?;
    mem.set_u32(local(cpu, -0x14), 0)?;
    logic(cpu, 0);
    Ok(())
}

/// ESI the list, `[edi]` the input source.
fn pick_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            cpu.eax = mem.u32(cpu.edi)?;
            clear_block(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            push_memory(cpu, mem, cpu.eax.wrapping_add(4))?;
            at.call(cpu, mem, 0x2b_505c, 1)
        }
        1 => {
            let other = zero8(cpu, cpu.eax);
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x54, if other { 4 } else { 2 })
        }
        step @ (2 | 4) => {
            cpu.ebx = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x50, step + 1)
        }
        step @ (3 | 5) => {
            let handler = if step == 3 { 0x23_1db5 } else { 0x23_252e };
            bind(at, cpu, mem, handler, cpu.ebx, cpu.edi, 6)
        }
        6 => run_binder(at, cpu, mem, 7),
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// The shared tail of the three list pickers: table results into the binder.
fn pick(at: At, cpu: &mut CpuAbi, mem: &mut Guest, step: usize, handler: u32) -> Outcome {
    match step {
        0 => {
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            let next = at.site.resumes.len() - 2;
            at.virtual_call(cpu, mem, 0x50, next)
        }
        1 => {
            let pointer = mem.u32(local(cpu, 8))?;
            bind(
                at,
                cpu,
                mem,
                handler,
                cpu.edi,
                pointer,
                at.site.resumes.len() - 1,
            )
        }
        2 => run_binder(at, cpu, mem, at.site.resumes.len()),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn pick_and_close(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 3)?;
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, 0x22_e957, 1)
        }
        1 => {
            cpu.eax = mem.u32(cpu.esi)?;
            clear_block(cpu, mem)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x54, 2)
        }
        step => pick(at, cpu, mem, step - 2, 0x23_23c3),
    }
}

/// Continues only when `0x232d06` allows a team change.
fn pick_if_allowed(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            at.call(cpu, mem, 0x23_2d06, 1)
        }
        1 => {
            if zero8(cpu, cpu.eax) {
                leave(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cpu.eax = mem.u32(cpu.esi)?;
            clear_block(cpu, mem)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x54, 2)
        }
        step => pick(at, cpu, mem, step - 2, 0x23_246a),
    }
}

fn pick_settings(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            cpu.eax = mem.u32(cpu.esi)?;
            clear_block(cpu, mem)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x54, 1)
        }
        step => pick(at, cpu, mem, step - 1, 0x23_25fb),
    }
}

fn confirm_end_game(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        mem.ret(cpu, 4)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x19_989d, 1)
        }
        1 => {
            cpu.edi = cpu.eax;
            at.call(cpu, mem, 0x5_92f0, 2)
        }
        2 => {
            if zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            cmp(cpu, cpu.edi, 6);
            if cpu.edi == 6 {
                return finish(cpu, mem);
            }
            let pointer = stack(cpu, mem, 8)?;
            cpu.eax = mem.u32(pointer)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.edx = logic(cpu, 0);
            cpu.edx = inc(cpu, cpu.edx);
            cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
            push(cpu, mem, 0xaf)?;
            push(cpu, mem, 0x23_2cfc)?;
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.edx)?;
            at.virtual_call(cpu, mem, 0x54, 3)
        }
        3 => {
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x50, 4)
        }
        4 => {
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x19_b590, 5)
        }
        5 => {
            push(cpu, mem, 3)?;
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, 0x22_e957, 6)
        }
        _ => finish(cpu, mem),
    }
}

fn leave_confirmed(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        mem.ret(cpu, 4)
    };
    let quit = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, cpu.esi)?;
        at.call(cpu, mem, 0x19_9e3c, 4)
    };
    let sign_out = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = imul(cpu, cpu.esi, 0xc70);
        cpu.esi = add(cpu, cpu.esi, 0x54_eae8);
        let pending = cpu.esi.wrapping_add(0x25c);
        mem.u32(pending)?;
        mem.set_u32(pending, 0)?;
        logic(cpu, 0);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.esi;
        at.call(cpu, mem, 0x24_b779, 5)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x19_9f6d, 1)
        }
        1 => {
            cpu.esi = stack(cpu, mem, 8)?;
            cpu.edx = cpu.eax;
            cpu.edx = dec(cpu, cpu.edx);
            cpu.edx = neg(cpu, cpu.edx);
            let carry = cpu.eflags & CF;
            sub_flags(cpu, 0, carry, 8);
            cpu.edx = set_low(cpu.edx, 0u8.wrapping_sub(carry as u8));
            cpu.eax = cpu.esi;
            let low = cpu.edx as u8;
            inc8_flags(cpu, low);
            cpu.edx = set_low(cpu.edx, low.wrapping_add(1));
            at.call(cpu, mem, 0x19_00a5, 2)
        }
        2 => {
            if !zero8(cpu, cpu.eax) {
                return sign_out(cpu, mem);
            }
            if !zero8(cpu, cpu.edx) {
                return quit(cpu, mem);
            }
            at.call(cpu, mem, 0x19_00be, 3)
        }
        3 => {
            sub_flags(cpu, cpu.eax & 0xffff, 1, 16);
            if cpu.eax as u16 != 1 {
                return sign_out(cpu, mem);
            }
            quit(cpu, mem)
        }
        4 => {
            mem.set_u8(0x4e_e4e0, 1)?;
            cpu.eax = set_low(cpu.eax, 1);
            finish(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.eax = set_low(cpu.eax, 1);
            finish(cpu, mem)
        }
    }
}

fn end_confirmed(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        return at.call(cpu, mem, 0x19_a1bd, 1);
    }
    cpu.eax = set_low(cpu.eax, 1);
    mem.ret(cpu, 4)
}

fn may_change_team(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
        cpu.ebx = pop(cpu, mem)?;
        mem.ret(cpu, 0)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            at.call(cpu, mem, 0x6_49c0, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            logic(cpu, cpu.esi);
            if cpu.esi == 0 {
                return finish(cpu, mem);
            }
            at.call(cpu, mem, 0x19_9967, 2)
        }
        _ => {
            if zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            let flags = cpu.esi.wrapping_add(0x48);
            let team = mem.u8(flags)?;
            logic8(cpu, u32::from(team) & 1);
            if team & 1 == 0 {
                cpu.eax = mem.u32(flags)?;
                cpu.eax = shr(cpu, cpu.eax, 5);
                logic8(cpu, cpu.eax & 1);
                if cpu.eax & 1 == 0 {
                    return finish(cpu, mem);
                }
            }
            cpu.eax = mem.u32(flags)?;
            cpu.eax = shr(cpu, cpu.eax, 6);
            logic8(cpu, cpu.eax & 1);
            if cpu.eax & 1 != 0 {
                cpu.ebx = set_low(cpu.ebx, 1);
            }
            finish(cpu, mem)
        }
    }
}

/// The current variant type's settings interface tag.
fn variant_interface(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        return at.call(cpu, mem, 0x14_82e8, 1);
    }
    logic(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x14))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = mem.u32(0x4e_3b44)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = shl_cl(cpu, cpu.eax, 4);
            cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn motion_sensor_shape(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = stack(cpu, mem, 4)?;
    cpu.eax = logic(cpu, 0);
    cpu.eax = inc(cpu, cpu.eax);
    mem.set_u32(cpu.ecx, cpu.eax)?;
    cpu.ecx = stack(cpu, mem, 8)?;
    mem.set_u32(cpu.ecx, 0x48)?;
    cpu.ecx = stack(cpu, mem, 0xc)?;
    mem.set_u32(cpu.ecx, cpu.eax)?;
    mem.ret(cpu, 0xc)
}

fn teams_shape(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = stack(cpu, mem, 4)?;
    mem.set_u32(cpu.eax, 1)?;
    cpu.eax = stack(cpu, mem, 8)?;
    mem.set_u32(cpu.eax, 0x48)?;
    cpu.eax = stack(cpu, mem, 0xc)?;
    mem.u32(cpu.eax)?;
    mem.set_u32(cpu.eax, 0)?;
    logic(cpu, 0);
    mem.ret(cpu, 0xc)
}

/// `or dword [PENDING_DELETE], -1`.
fn forget_delete(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.u32(PENDING_DELETE)?;
    mem.set_u32(PENDING_DELETE, u32::MAX)?;
    logic(cpu, u32::MAX);
    Ok(())
}

fn refresh_profiles(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            forget_delete(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x24_a190, 1)
        }
        1 => {
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, 0x24_bb9c, 2)
        }
        2 => at.call(cpu, mem, 0x24_9fcc, 3),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn dispose_profiles(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    forget_delete(cpu, mem)?;
    Ok(TransferAbi::jump(0x24_bbd0))
}

/// ESI the profile list: focuses the row of the player's current profile.
fn reselect_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.ebx = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 0)
    };
    let next = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = local(cpu, -0x14);
        at.call(cpu, mem, 0x2b_2327, 3)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x14);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x1a_2c81, 1)
        }
        1 => {
            cpu.ecx = local(cpu, -4);
            at.call(cpu, mem, 0x12_0e20, 2)
        }
        2 => {
            cpu.ebx = mem.u32(local(cpu, -4))?;
            cmp(cpu, cpu.ebx, u32::MAX);
            if cpu.ebx == u32::MAX {
                return finish(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
            for offset in [-8, -0xc] {
                mem.u32(local(cpu, offset))?;
                mem.set_u32(local(cpu, offset), u32::MAX)?;
                logic(cpu, u32::MAX);
            }
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(local(cpu, -0x10), cpu.eax)?;
            next(cpu, mem)
        }
        3 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = mem.u32(local(cpu, -0x14))?;
                let profile = mem.u32(cpu.eax.wrapping_add(4))?;
                cmp(cpu, profile, cpu.ebx);
                if profile != cpu.ebx {
                    return next(cpu, mem);
                }
                push_memory(cpu, mem, local(cpu, -0xc))?;
                cpu.edi = cpu.esi;
                return at.call(cpu, mem, 0x24_c515, 4);
            }
            cpu.edi = pop(cpu, mem)?;
            finish(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            finish(cpu, mem)
        }
    }
}

/// ECX the profile select screen, per frame.
fn update_profiles(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.ecx = cpu.esi;
        cpu.esi = pop(cpu, mem)?;
        Ok(TransferAbi::jump(0x24_bd61))
    };
    // `0x24a081`: notes the profile and lets the screen react.
    let note = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = mem.u32(CURRENT_PROFILE)?;
        mem.set_u32(cpu.esi.wrapping_add(0x8c), cpu.eax)?;
        cpu.eax = mem.u32(cpu.esi)?;
        cpu.ecx = cpu.esi;
        at.virtual_call(cpu, mem, 0x60, 5)
    };
    let release = |cpu: &mut CpuAbi, mem: &mut Guest, list: u32, step: usize| -> Outcome {
        push(cpu, mem, 1)?;
        cpu.ecx = list;
        at.call(cpu, mem, 0x13_ee20, step)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            release(cpu, mem, 0x45_9a98, 1)
        }
        1 => release(cpu, mem, 0x45_9ad0, 2),
        2 => release(cpu, mem, 0x45_9a60, 3),
        3 => {
            let busy = mem.u32(0x51_ea10)?;
            cmp(cpu, busy, 0);
            if busy as i32 > 0 {
                return finish(cpu, mem);
            }
            let shown = mem.u32(cpu.esi.wrapping_add(0x8c))?;
            cmp(cpu, shown, u32::MAX);
            let mut stale = false;
            if shown != u32::MAX {
                let current = mem.u32(CURRENT_PROFILE)?;
                cmp(cpu, current, u32::MAX);
                stale = current == u32::MAX;
            }
            if !stale {
                let dirty = mem.u8(cpu.esi.wrapping_add(0x8a))?;
                cmp8(cpu, dirty.into(), 0);
                if dirty == 0 {
                    return note(cpu, mem);
                }
                let pending = mem.u32(PENDING_DELETE)?;
                cmp(cpu, pending, u32::MAX);
                if pending != u32::MAX {
                    return note(cpu, mem);
                }
            }
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x24_a150, 4)
        }
        4 => {
            mem.set_u8(cpu.esi.wrapping_add(0x8a), 0)?;
            note(cpu, mem)
        }
        _ => finish(cpu, mem),
    }
}

/// `movsd`: one dword from `[esi]` to `[edi]`, stepping by the direction flag.
fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(direction(cpu));
    cpu.edi = cpu.edi.wrapping_add(direction(cpu));
    Ok(())
}

/// ECX the list, `[ebp+8]` the row widget: fills in one profile's row.
fn profile_row(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest, saved: bool| -> Outcome {
        if saved {
            cpu.ebx = pop(cpu, mem)?;
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 8)
    };
    // `0x24a13c`: commits the row description.
    let commit = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, 1)?;
        push_memory(cpu, mem, local(cpu, 8))?;
        cpu.eax = local(cpu, -0x7c);
        at.call(cpu, mem, 0x22_f042, 6)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x7c);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                return finish(cpu, mem, false);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, 6)?;
            at.call(cpu, mem, GET_CHILD, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0x70))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.esi = logic(cpu, cpu.esi & 0xffff);
            logic(cpu, cpu.ebx);
            mem.set_u32(local(cpu, -8), cpu.ebx)?;
            cpu.esi = cpu.eax.wrapping_add(cpu.esi.wrapping_mul(8));
            if cpu.ebx == 0 {
                return finish(cpu, mem, true);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            mem.u32(local(cpu, -0x7c))?;
            mem.set_u32(local(cpu, -0x7c), 0)?;
            logic(cpu, 0);
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                push(cpu, mem, 0x1200_0195)?;
                cpu.edi = cpu.ebx;
                mem.set_u8(local(cpu, -0x1e), 1)?;
                mem.set_u32(local(cpu, -0x7c), 0x20)?;
                return at.call(cpu, mem, SET_LABEL, 2);
            }
            cpu.edx = mem.u32(cpu.edi)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.edi;
            let target = mem.u32(cpu.edx.wrapping_add(0x5c))?;
            at.call(cpu, mem, target, 3)
        }
        2 => {
            mem.set_u8(cpu.ebx.wrapping_add(0x6e), 1)?;
            commit(cpu, mem)
        }
        3 => {
            cpu.ebx = mem.u32(cpu.edi)?;
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            at.call(cpu, mem, 0x24_aae8, 4)
        }
        4 => {
            cpu.ecx = cpu.edi;
            push(cpu, mem, cpu.eax)?;
            push_memory(cpu, mem, cpu.esi.wrapping_add(4))?;
            let target = mem.u32(cpu.ebx.wrapping_add(0x64))?;
            at.call(cpu, mem, target, 5)
        }
        5 => {
            cpu.esi = mem.u32(local(cpu, -4))?;
            let flags = mem.u32(local(cpu, -0x7c))? | 1;
            mem.set_u32(local(cpu, -0x7c), flags)?;
            logic(cpu, flags);
            logic(cpu, cpu.esi);
            mem.set_u32(local(cpu, -0x78), cpu.eax)?;
            if cpu.esi != 0 {
                cpu.edi = local(cpu, -0x34);
                for _ in 0..4 {
                    movsd(cpu, mem)?;
                }
                let flags = mem.u32(local(cpu, -0x7c))? | 2;
                mem.set_u32(local(cpu, -0x7c), flags)?;
                logic(cpu, flags);
            }
            cpu.eax = mem.u32(local(cpu, -8))?;
            mem.set_u8(cpu.eax.wrapping_add(0x6e), 0)?;
            commit(cpu, mem)
        }
        _ => finish(cpu, mem, true),
    }
}

/// EAX the screen: relists the profiles and restores the focused row.
fn rebuild_profiles(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            at.call(cpu, mem, 0x24_c447, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            cpu.ecx = cpu.edi;
            cpu.esi = logic(cpu, cpu.esi & 0xffff);
            at.call(cpu, mem, 0x24_a190, 2)
        }
        2 => {
            logic(cpu, cpu.esi);
            if (cpu.esi as i32) < 0 {
                cpu.esi = logic(cpu, 0);
            } else {
                cpu.eax = mem.u32(cpu.edi.wrapping_add(0x70))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x3c))?;
                cpu.eax = dec(cpu, cpu.eax);
                cmp(cpu, cpu.esi, cpu.eax);
                if cpu.esi as i32 > cpu.eax as i32 {
                    cpu.esi = cpu.eax;
                }
            }
            cpu.edx = mem.u32(cpu.edi.wrapping_add(0x70))?;
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, 0x16_bb50, 3)
        }
        3 => {
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x24_c515, 4)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// ECX the profile list: enumerates saved profiles into its rows and clears
/// their cached details.
fn list_profiles(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    // The handles found, `[ebp-0x4018]`.
    let handles = |cpu: &CpuAbi, index: u32| local(cpu, -0x4018).wrapping_add(index * 4);
    // `0x24a2b0`: asks for the detail cache.
    let details = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = mem.u32(cpu.ebx)?;
        cpu.ecx = local(cpu, -0xc);
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = cpu.ebx;
        at.virtual_call(cpu, mem, 0x58, 14)
    };
    // `0x24a236`: whether any handle was found.
    let count = |cpu: &mut CpuAbi, mem: &mut Guest| -> Result<bool, GuestFault> {
        cpu.eax = read_word(mem, local(cpu, -0x14))?.into();
        logic(cpu, cpu.eax);
        if cpu.eax as i32 <= 0 {
            return Ok(false);
        }
        cpu.esi = mem.u32(local(cpu, -8))?;
        cpu.esi = shl_cl(cpu, cpu.esi, 7);
        cpu.esi = add(cpu, cpu.esi, mem.u32(local(cpu, -4))?);
        mem.set_u32(local(cpu, -4), cpu.esi)?;
        Ok(true)
    };
    let row_of = |at: At, cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
        at.call(cpu, mem, 0x16_b840, 12)
    };
    // `0x24a24a`: skips unusable handles until one needs a call.
    let handle = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        let listed = mem.u8(cpu.ebx.wrapping_add(0x89))?;
        cmp8(cpu, listed.into(), 0);
        if listed != 0 {
            return row_of(at, cpu, mem);
        }
        cpu.eax = mem.u32(local(cpu, -0x10))?;
        push_memory(cpu, mem, handles(cpu, cpu.eax))?;
        at.call(cpu, mem, 0x18_fc75, 11)
    };
    // `0x24a2a4`: the next handle.
    let advance = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = read_word(mem, local(cpu, -0x14))?.into();
        let index = increment_local(cpu, mem, -0x10)?;
        cmp(cpu, index, cpu.eax);
        if (index as i32) < cpu.eax as i32 {
            handle(cpu, mem)
        } else {
            details(cpu, mem)
        }
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            cpu.eax = 0x4018;
            at.call(cpu, mem, 0x32_0560, 1)
        }
        1 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x16_b7a0, 2)
        }
        2 => {
            cpu.esi = cpu.ebx;
            at.call(cpu, mem, 0x24_c166, 3)
        }
        3 => {
            let listed = mem.u8(cpu.ebx.wrapping_add(0x89))?;
            cmp8(cpu, listed.into(), 0);
            cpu.ecx = cpu.ebx;
            cpu.eax = set_low(cpu.eax, u8::from(listed == 0));
            mem.set_u8(local(cpu, -0x18), cpu.eax as u8)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.esi = logic(cpu, 0);
            mem.set_u32(local(cpu, -0x14), 0x1000)?;
            mem.set_u32(local(cpu, -8), 0)?;
            mem.set_u32(local(cpu, -0x10), 0)?;
            at.virtual_call(cpu, mem, 0x48, 4)
        }
        4 => {
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_call(cpu, mem, 0x4c, 5)
        }
        5 => {
            push_memory(cpu, mem, local(cpu, -0x18))?;
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            cpu.eax = handles(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x14);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.ebx;
            at.call(cpu, mem, 0x1a_2c81, 6)
        }
        6 => {
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x21_5900, 7)
        }
        7 => at.call(cpu, mem, 0x5_9330, 8),
        8 => {
            let skip = !zero8(cpu, cpu.eax);
            cpu.edi = 0xffff;
            if skip {
                if count(cpu, mem)? {
                    return handle(cpu, mem);
                }
                return details(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_b840, 9)
        }
        9 => {
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = logic(cpu, cpu.eax & cpu.edi);
            let name = cpu
                .ecx
                .wrapping_add(cpu.eax.wrapping_mul(8))
                .wrapping_add(4);
            mem.u32(name)?;
            mem.set_u32(name, u32::MAX)?;
            logic(cpu, u32::MAX);
            let first = mem.u32(local(cpu, -0xc))?;
            cmp(cpu, first, cpu.esi);
            if first as i32 > cpu.esi as i32 {
                cpu.eax = mem.u32(local(cpu, -4))?;
                cpu.esi = cpu.ebx;
                return at.call(cpu, mem, 0x22_eb18, 10);
            }
            mem.set_u32(local(cpu, -8), 1)?;
            if count(cpu, mem)? {
                return handle(cpu, mem);
            }
            details(cpu, mem)
        }
        10 => {
            mem.set_u32(local(cpu, -8), 1)?;
            if count(cpu, mem)? {
                return handle(cpu, mem);
            }
            details(cpu, mem)
        }
        11 => {
            if !zero8(cpu, cpu.eax) {
                return advance(cpu, mem);
            }
            row_of(at, cpu, mem)
        }
        12 => {
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            cpu.edx = mem.u32(local(cpu, -0x10))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.edx = mem.u32(handles(cpu, cpu.edx))?;
            cpu.eax = logic(cpu, cpu.eax & cpu.edi);
            let row = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
            mem.set_u32(row.wrapping_add(4), cpu.edx)?;
            cpu.eax = mem.u32(local(cpu, -8))?;
            let shown = mem.u32(local(cpu, -0xc))?;
            cmp(cpu, cpu.eax, shown);
            if (cpu.eax as i32) < shown as i32 {
                cpu.eax = cpu.esi;
                cpu.esi = cpu.ebx;
                return at.call(cpu, mem, 0x22_eb18, 13);
            }
            next_row(cpu, mem)?;
            advance(cpu, mem)
        }
        13 => {
            cpu.esi = mem.u32(local(cpu, -4))?;
            next_row(cpu, mem)?;
            advance(cpu, mem)
        }
        14 => {
            cpu.esi = logic(cpu, 0);
            let rows = mem.u32(local(cpu, -0xc))?;
            cmp(cpu, rows, cpu.esi);
            if rows as i32 > cpu.esi as i32 {
                cpu.edx = cpu.eax;
                loop {
                    mem.u32(cpu.edx)?;
                    mem.set_u32(cpu.edx, u32::MAX)?;
                    logic(cpu, u32::MAX);
                    push(cpu, mem, VARIANT_DWORDS)?;
                    cpu.eax = logic(cpu, 0);
                    cpu.edi = cpu.edx.wrapping_add(4);
                    cpu.ecx = pop(cpu, mem)?;
                    cpu.esi = inc(cpu, cpu.esi);
                    rep_stosd(cpu, mem)?;
                    cpu.edx = add(cpu, cpu.edx, 0x248);
                    let rows = mem.u32(local(cpu, -0xc))?;
                    cmp(cpu, cpu.esi, rows);
                    if cpu.esi as i32 >= rows as i32 {
                        break;
                    }
                }
            }
            at.call(cpu, mem, 0x24_c0c4, 15)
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

/// `0x24a298`: counts a filled row and steps the name buffer.
fn next_row(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    increment_local(cpu, mem, -8)?;
    cpu.esi = add(cpu, cpu.esi, 0x80);
    mem.set_u32(local(cpu, -4), cpu.esi)
}

/// ECX the screen: shows why a saved profile can't be loaded.
fn saved_profile_error(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let show = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, cpu.eax)?;
        push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
        at.call(cpu, mem, 0x14_8c3e, 2)
    };
    match at.step {
        0 => {
            cpu.eax = logic(cpu, 0);
            let listed = mem.u8(cpu.ecx.wrapping_add(0x89))?;
            cmp8(cpu, listed.into(), cpu.eax);
            if listed != 0 {
                return show(cpu, mem);
            }
            at.call(cpu, mem, 0x18_f911, 1)
        }
        1 => {
            cpu.ecx = logic(cpu, 0);
            logic_flags(cpu, cpu.eax as u16 as i16 as u32);
            cpu.ecx = u32::from(cpu.eax as u16 != 0);
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = cpu.ecx;
            show(cpu, mem)
        }
        _ => mem.ret(cpu, 4),
    }
}

/// ECX the screen, `[ebp+0x78]` the input source, `[ebp+0x7c]` the list
/// selection: acts on the chosen profile row.
fn choose_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let ebp = |cpu: &CpuAbi, offset: i32| local(cpu, offset);
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.ebp = add(cpu, cpu.ebp, 0x70);
        leave(cpu, mem)?;
        mem.ret(cpu, 8)
    };
    // `0x24a366`: closes the screen.
    let close = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = mem.u32(cpu.ebx)?;
        cpu.ecx = cpu.ebx;
        at.virtual_call(cpu, mem, 0x30, 3)
    };
    // `0x24a49c`: binds the pushed handler and runs it.
    let prompt = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = mem.u32(cpu.ebx)?;
        mem.u32(ebp(cpu, 0x58))?;
        mem.set_u32(ebp(cpu, 0x58), 0)?;
        logic(cpu, 0);
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.edx = logic(cpu, 0);
        cpu.edx = inc(cpu, cpu.edx);
        cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
        push(cpu, mem, 4)?;
        push(cpu, mem, 3)?;
        cpu.eax = set_word(cpu.eax, 6);
        push(cpu, mem, cpu.edx)?;
        cpu.edx = logic(cpu, 0);
        cpu.ecx = ebp(cpu, 0x4c);
        at.call(cpu, mem, BIND_HANDLER, 16)
    };
    // `0x24a4cc`: signs the player in and closes.
    let sign_in = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = mem.u32(ebp(cpu, 0x7c))?;
        cpu.ebx = logic(cpu, 0);
        at.call(cpu, mem, 0x24_b664, 18)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x70);
            reserve(cpu, 0x274);
            cpu.eax = mem.u32(ebp(cpu, 0x7c))?;
            cpu.eax = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(ebp(cpu, 0x6c), cpu.ebx)?;
            at.call(cpu, mem, 0x16_bae0, 1)
        }
        1 => {
            cpu.edi = cpu.eax;
            cpu.esi = logic(cpu, 0);
            cmp(cpu, cpu.edi, cpu.esi);
            if cpu.edi == cpu.esi {
                return finish(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
            cmp(cpu, cpu.edx, u32::MAX);
            if cpu.edx == u32::MAX {
                cpu.eax = mem.u32(ebp(cpu, 0x78))?;
                cpu.eax = mem.u32(cpu.eax)?;
                push_memory(cpu, mem, cpu.eax.wrapping_add(4))?;
                cpu.ecx = cpu.ebx;
                return at.call(cpu, mem, 0x24_a2e7, 2);
            }
            cpu.eax = ebp(cpu, -0x204);
            at.call(cpu, mem, 0x1a_0540, 6)
        }
        2 => {
            if zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            let listed = mem.u8(cpu.ebx.wrapping_add(0x89))?;
            cmp8(cpu, listed.into(), 0);
            if listed != 0 {
                return finish(cpu, mem);
            }
            close(cpu, mem)
        }
        3 => {
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_call(cpu, mem, 0x2c, 4)
        }
        4 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x14_800c, 5)
        }
        5 => finish(cpu, mem),
        6 => {
            if zero8(cpu, cpu.eax) {
                // A profile that no longer reads: offers to delete it.
                cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
                mem.set_u32(PENDING_DELETE, cpu.eax)?;
                cpu.eax = mem.u32(ebp(cpu, 0x78))?;
                mem.set_u8(cpu.ebx.wrapping_add(0x8a), 1)?;
                cpu.eax = mem.u32(cpu.eax)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                push(cpu, mem, cpu.esi)?;
                cpu.edx = logic(cpu, 0);
                push(cpu, mem, cpu.esi)?;
                cpu.edx = inc(cpu, cpu.edx);
                push(cpu, mem, 0x24_aad1)?;
                cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
                for value in [cpu.edx, 4, 0x77, 1] {
                    push(cpu, mem, value)?;
                }
                return at.call(cpu, mem, 0x19_b5af, 21);
            }
            let listed = mem.u8(cpu.ebx.wrapping_add(0x89))?;
            cmp8(cpu, listed.into(), 0);
            if listed != 0 {
                push_memory(cpu, mem, cpu.edi.wrapping_add(4))?;
                cpu.edi = mem.u32(ebp(cpu, 0x78))?;
                cpu.eax = mem.u32(cpu.edi)?;
                mem.set_u32(ebp(cpu, 0x58), cpu.esi)?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.edx = ebp(cpu, -0x204);
                return at.call(cpu, mem, 0x14_8ada, 7);
            }
            cpu.eax = mem.u32(ebp(cpu, 0x78))?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.esi = cpu.eax;
            cpu.esi = imul(cpu, cpu.esi, 0xc70);
            cpu.esi = add(cpu, cpu.esi, 0x54_eae8);
            cpu.edx = cpu.esi;
            mem.set_u32(ebp(cpu, 0x7c), cpu.esi)?;
            at.call(cpu, mem, 0x24_b621, 10)
        }
        7 => {
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, 0x2b_aa9b)?;
            cpu.edx = inc(cpu, cpu.edx);
            cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
            push(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            push(cpu, mem, cpu.edx)?;
            cpu.edx = logic(cpu, 0);
            cpu.ecx = ebp(cpu, 0x4c);
            at.call(cpu, mem, BIND_HANDLER, 8)
        }
        8 => {
            cpu.eax = cpu.ecx;
            push(cpu, mem, cpu.eax)?;
            let callback = mem.u32(ebp(cpu, 0x68))?;
            at.call(cpu, mem, callback, 9)
        }
        9 => {
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax != cpu.esi {
                mem.set_u32(cpu.eax.wrapping_add(0x614), cpu.esi)?;
                mem.set_u32(cpu.eax.wrapping_add(0x6a0), cpu.esi)?;
            }
            finish(cpu, mem)
        }
        10 => {
            cpu.edi = mem.u32(cpu.edi.wrapping_add(4))?;
            at.call(cpu, mem, 0x24_b652, 11)
        }
        11 => {
            cpu.eax = ebp(cpu, -0x1fc);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(ebp(cpu, 0x78))?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            at.call(cpu, mem, 0x12_0df0, 12)
        }
        12 => {
            let guest = mem.u8(cpu.ebx.wrapping_add(0x88))?;
            cmp8(cpu, guest.into(), 0);
            if guest == 0 {
                return sign_in(cpu, mem);
            }
            at.call(cpu, mem, 0x8_d7c0, 13)
        }
        13 => {
            if zero8(cpu, cpu.eax) {
                return close(cpu, mem);
            }
            for offset in [-0x24, -0x20] {
                mem.u32(ebp(cpu, offset))?;
                mem.set_u32(ebp(cpu, offset), 0)?;
                logic(cpu, 0);
            }
            cpu.ebx = mem.u32(ebp(cpu, 0x78))?;
            push(cpu, mem, 0x1a)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.eax = logic(cpu, 0);
            cpu.edi = ebp(cpu, -0x1c);
            rep_stosd(cpu, mem)?;
            cpu.eax = ebp(cpu, -0x1bc);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = ebp(cpu, -0x24);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            push_memory(cpu, mem, cpu.eax.wrapping_add(4))?;
            at.call(cpu, mem, 0x24_ab0c, 14)
        }
        14 => {
            if zero8(cpu, cpu.eax) {
                push(cpu, mem, 0x24_b4a9)?;
                return prompt(cpu, mem);
            }
            push(cpu, mem, 0x1c)?;
            cpu.edi = cpu.esi.wrapping_add(0x1e8);
            cpu.ecx = pop(cpu, mem)?;
            cpu.esi = ebp(cpu, -0x24);
            rep_movsd(cpu, mem)?;
            cpu.ecx = ebp(cpu, -0x24);
            at.call(cpu, mem, 0x6_c830, 15)
        }
        15 => {
            if zero8(cpu, cpu.eax) {
                return sign_in(cpu, mem);
            }
            push(cpu, mem, 0x2b_a45b)?;
            prompt(cpu, mem)
        }
        16 => {
            cpu.eax = cpu.ecx;
            push(cpu, mem, cpu.eax)?;
            let callback = mem.u32(ebp(cpu, 0x68))?;
            at.call(cpu, mem, callback, 17)
        }
        17 => finish(cpu, mem),
        18 => {
            cpu.esi = mem.u32(ebp(cpu, 0x6c))?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x30, 19)
        }
        19 => {
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x2c, 20)
        }
        20 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x14_800c, 5)
        }
        _ => finish(cpu, mem),
    }
}

/// ECX the profile list: drops cached details whose rows are gone and reads
/// those that are new.
fn refresh_details(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x50);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = local(cpu, -8);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            at.virtual_call(cpu, mem, 0x58, 1)
        }
        1 => {
            mem.set_u32(local(cpu, -0x10), cpu.eax)?;
            cpu.eax = mem.u32(local(cpu, -8))?;
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            cpu.eax = logic(cpu, u32::MAX);
            cpu.ecx = local(cpu, -0x50);
            at.call(cpu, mem, 0x16_30b0, 2)
        }
        2 => {
            mem.u32(local(cpu, -4))?;
            mem.set_u32(local(cpu, -4), 0)?;
            logic(cpu, 0);
            cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x14))?;
            collect_rows(at, cpu, mem)
        }
        3 => {
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.ecx = mem.u32(local(cpu, -4))?;
                let slot = local(cpu, -0x50).wrapping_add(cpu.ecx.wrapping_mul(4));
                mem.set_u32(slot, cpu.eax)?;
            }
            next_collected(cpu, mem)?;
            collect_rows(at, cpu, mem)
        }
        4 => {
            if !zero8(cpu, cpu.eax) {
                return next_detail(at, cpu, mem);
            }
            push(cpu, mem, VARIANT_DWORDS)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.eax = logic(cpu, 0);
            rep_stosd(cpu, mem)?;
            cpu.edx = mem.u32(cpu.ebx)?;
            cpu.esi = cpu.ebx.wrapping_add(0xc);
            at.call(cpu, mem, 0x21_5b50, 5)
        }
        _ => next_detail(at, cpu, mem),
    }
}

/// `0x24a582`: the next list item.
fn next_collected(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ebx = mem.u32(cpu.ebx.wrapping_add(0x18))?;
    increment_local(cpu, mem, -4)?;
    Ok(())
}

/// `0x24a588`: collects the profiles the list's items show, then matches the
/// cached details against them.
fn collect_rows(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        logic(cpu, cpu.ebx);
        if cpu.ebx == 0 {
            break;
        }
        let count = mem.u32(local(cpu, -4))?;
        cmp(cpu, count, 0x10);
        if count as i32 >= 0x10 {
            break;
        }
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x70))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
            return at.call(cpu, mem, 0x16_bae0, 3);
        }
        next_collected(cpu, mem)?;
    }
    cpu.esi = logic(cpu, 0);
    let rows = mem.u32(local(cpu, -8))?;
    cmp(cpu, rows, cpu.esi);
    if rows as i32 > 0 {
        cpu.ecx = mem.u32(local(cpu, -0x10))?;
        loop {
            cpu.edx = mem.u32(cpu.ecx)?;
            cpu.eax = logic(cpu, 0);
            loop {
                let slot = local(cpu, -0x50).wrapping_add(cpu.eax.wrapping_mul(4));
                let shown = mem.u32(slot)?;
                cmp(cpu, cpu.edx, shown);
                if cpu.edx == shown {
                    let current = mem.u32(CURRENT_PROFILE)?;
                    cmp(cpu, cpu.edx, current);
                    if cpu.edx != current {
                        mem.set_u32(slot, u32::MAX)?;
                        logic(cpu, u32::MAX);
                        break;
                    }
                }
                cpu.eax = inc(cpu, cpu.eax);
                cmp(cpu, cpu.eax, 0x10);
                if cpu.eax as i32 >= 0x10 {
                    break;
                }
            }
            cmp(cpu, cpu.eax, 0x10);
            if cpu.eax == 0x10 {
                cmp(cpu, cpu.edx, u32::MAX);
                if cpu.edx != u32::MAX {
                    mem.u32(cpu.ecx)?;
                    mem.set_u32(cpu.ecx, u32::MAX)?;
                    logic(cpu, u32::MAX);
                }
            }
            cpu.esi = inc(cpu, cpu.esi);
            cpu.ecx = add(cpu, cpu.ecx, 0x248);
            let rows = mem.u32(local(cpu, -8))?;
            cmp(cpu, cpu.esi, rows);
            if cpu.esi as i32 >= rows as i32 {
                break;
            }
        }
    }
    mem.u32(local(cpu, -4))?;
    mem.set_u32(local(cpu, -4), 0)?;
    logic(cpu, 0);
    detail_slots(at, cpu, mem)
}

/// `0x24a63f`: the next collected profile.
fn next_detail(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let slot = increment_local(cpu, mem, -4)?;
    cmp(cpu, slot, 0x10);
    if (slot as i32) < 0x10 {
        return detail_slots(at, cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x24a5d2`: caches a collected profile's details in a free slot.
fn detail_slots(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, -4))?;
    cpu.edx = mem.u32(local(cpu, -0x50).wrapping_add(cpu.eax.wrapping_mul(4)))?;
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx == u32::MAX {
        return next_detail(at, cpu, mem);
    }
    cpu.ebx = logic(cpu, 0);
    let rows = mem.u32(local(cpu, -0xc))?;
    cmp(cpu, rows, cpu.ebx);
    if rows as i32 <= 0 {
        return next_detail(at, cpu, mem);
    }
    cpu.eax = mem.u32(local(cpu, -0x10))?;
    loop {
        let owner = mem.u32(cpu.eax)?;
        cmp(cpu, owner, u32::MAX);
        if owner == u32::MAX {
            break;
        }
        cpu.ebx = inc(cpu, cpu.ebx);
        cpu.eax = add(cpu, cpu.eax, 0x248);
        let rows = mem.u32(local(cpu, -0xc))?;
        cmp(cpu, cpu.ebx, rows);
        if cpu.ebx as i32 >= rows as i32 {
            break;
        }
    }
    logic(cpu, cpu.ebx);
    if (cpu.ebx as i32) < 0 {
        return next_detail(at, cpu, mem);
    }
    let rows = mem.u32(local(cpu, -0xc))?;
    cmp(cpu, cpu.ebx, rows);
    if cpu.ebx as i32 >= rows as i32 {
        return next_detail(at, cpu, mem);
    }
    cpu.ebx = imul(cpu, cpu.ebx, 0x248);
    cpu.ebx = add(cpu, cpu.ebx, mem.u32(local(cpu, -0x10))?);
    mem.set_u32(cpu.ebx, cpu.edx)?;
    let current = mem.u32(CURRENT_PROFILE)?;
    cmp(cpu, cpu.edx, current);
    cpu.edi = cpu.ebx.wrapping_add(4);
    if cpu.edx == current {
        push(cpu, mem, VARIANT_DWORDS)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.esi = EDITED_VARIANT;
        rep_movsd(cpu, mem)?;
        return next_detail(at, cpu, mem);
    }
    cpu.eax = cpu.edi;
    at.call(cpu, mem, 0x1a_0540, 4)
}

/// ECX the list, `[esp+4]` a profile: its cached appearance, or null.
fn find_appearance(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem)?;
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.edx = local(cpu, -4);
        push(cpu, mem, cpu.edx)?;
        return at.virtual_call(cpu, mem, 0x58, 1);
    }
    cpu.esi = logic(cpu, 0);
    cpu.ecx = logic(cpu, 0);
    let rows = mem.u32(local(cpu, -4))?;
    cmp(cpu, rows, cpu.esi);
    if rows as i32 > 0 {
        cpu.edx = cpu.eax;
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.edi = mem.u32(cpu.edx)?;
            let wanted = mem.u32(local(cpu, 8))?;
            cmp(cpu, cpu.edi, wanted);
            if cpu.edi == wanted {
                cpu.ecx = imul(cpu, cpu.ecx, 0x248);
                cpu.esi = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0x11c);
                break;
            }
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.edx = add(cpu, cpu.edx, 0x248);
            let rows = mem.u32(local(cpu, -4))?;
            cmp(cpu, cpu.ecx, rows);
            if cpu.ecx as i32 >= rows as i32 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the list, `[esp+4]` a profile, `[esp+8]` whether to format its saved
/// game path: the row's path or name buffer.
fn profile_path(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 8)
    };
    // `0x24a750`: the row's name.
    let name = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.ebx = imul(cpu, cpu.ebx, 0x248);
        cpu.edi = cpu.ebx.wrapping_add(cpu.eax).wrapping_add(0xc);
        cpu.esi = pop(cpu, mem)?;
        finish(cpu, mem)
    };
    // `concatenate(destination, source, 0x31)`, cleaned up by the caller.
    let append = |cpu: &mut CpuAbi, mem: &mut Guest, source: u32, step: usize| -> Outcome {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, source)?;
        push(cpu, mem, cpu.edi)?;
        at.call(cpu, mem, 0x32_1fcd, step)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x28);
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edx = local(cpu, -4);
            push(cpu, mem, cpu.edx)?;
            at.virtual_call(cpu, mem, 0x58, 1)
        }
        1 => {
            cpu.ebx = logic(cpu, 0);
            let rows = mem.u32(local(cpu, -4))?;
            cmp(cpu, rows, cpu.ebx);
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            cpu.edi = 0x45_0aac;
            if rows as i32 <= 0 {
                return finish(cpu, mem);
            }
            cpu.ecx = cpu.eax;
            loop {
                cpu.edx = mem.u32(cpu.ecx)?;
                let wanted = mem.u32(local(cpu, 8))?;
                cmp(cpu, cpu.edx, wanted);
                if cpu.edx == wanted {
                    break;
                }
                cpu.ebx = inc(cpu, cpu.ebx);
                cpu.ecx = add(cpu, cpu.ecx, 0x248);
                let rows = mem.u32(local(cpu, -4))?;
                cmp(cpu, cpu.ebx, rows);
                if cpu.ebx as i32 >= rows as i32 {
                    return finish(cpu, mem);
                }
            }
            let format = mem.u8(local(cpu, 0xc))?;
            cmp8(cpu, format.into(), 0);
            push(cpu, mem, cpu.esi)?;
            if format == 0 {
                return name(cpu, mem);
            }
            cpu.ecx = cpu.ebx;
            cpu.ecx = imul(cpu, cpu.ecx, 0x248);
            cpu.esi = cpu.ecx.wrapping_add(cpu.eax);
            cpu.edx = cpu.esi.wrapping_add(0x4c);
            let saved = mem.u8(cpu.edx)?;
            cmp8(cpu, saved.into(), 0);
            if saved == 0 {
                return name(cpu, mem);
            }
            mem.read::<2>(local(cpu, -0x28))?;
            mem.write(local(cpu, -0x28), 0u16.to_le_bytes())?;
            logic(cpu, 0);
            push(cpu, mem, 7)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.eax = logic(cpu, 0);
            cpu.edi = local(cpu, -0x26);
            rep_stosd(cpu, mem)?;
            push(cpu, mem, 0xf)?;
            mem.write(cpu.edi, (cpu.eax as u16).to_le_bytes())?;
            cpu.edi = cpu
                .edi
                .wrapping_add(if direction(cpu) == 4 { 2 } else { u32::MAX - 1 });
            cpu.eax = pop(cpu, mem)?;
            cpu.ecx = local(cpu, -0x28);
            at.call(cpu, mem, 0x13_fc90, 2)
        }
        2 => {
            push(cpu, mem, 0x31)?;
            cpu.edi = cpu.esi.wrapping_add(0x1e4);
            cpu.ecx = cpu.esi.wrapping_add(0xc);
            cpu.esi = pop(cpu, mem)?;
            at.call(cpu, mem, 0x13_fac0, 3)
        }
        3 => append(cpu, mem, 0x45_9ef4, 4),
        4 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = local(cpu, -0x28);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x32_1fcd, 5)
        }
        5 => append(cpu, mem, 0x45_9ef0, 6),
        _ => {
            cpu.ebx = imul(cpu, cpu.ebx, 0x248);
            cpu.eax = mem.u32(local(cpu, -8))?;
            cpu.esp = add(cpu, cpu.esp, 0x24);
            let end = cpu.ebx.wrapping_add(cpu.eax).wrapping_add(0x246);
            mem.read::<2>(end)?;
            mem.write(end, 0u16.to_le_bytes())?;
            logic(cpu, 0);
            cpu.esi = pop(cpu, mem)?;
            finish(cpu, mem)
        }
    }
}

/// EDI the screen: the cached details of the focused profile, or null.
fn focused_details(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        cpu.eax = cpu.ebx;
        cpu.ebx = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 0)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.edi;
            cpu.ebx = logic(cpu, 0);
            at.call(cpu, mem, 0x24_c447, 1)
        }
        1 => {
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bae0, 2)
        }
        2 => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, cpu.ebx);
            if cpu.esi == cpu.ebx {
                return finish(cpu, mem);
            }
            let profile = mem.u32(cpu.esi.wrapping_add(4))?;
            cmp(cpu, profile, u32::MAX);
            if profile == u32::MAX {
                return finish(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = local(cpu, -4);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            at.virtual_call(cpu, mem, 0x58, 3)
        }
        _ => {
            cpu.ecx = logic(cpu, 0);
            let rows = mem.u32(local(cpu, -4))?;
            cmp(cpu, rows, cpu.ebx);
            if rows as i32 > cpu.ebx as i32 {
                cpu.esi = mem.u32(cpu.esi.wrapping_add(4))?;
                cpu.edx = cpu.eax;
                loop {
                    let owner = mem.u32(cpu.edx)?;
                    cmp(cpu, owner, cpu.esi);
                    if owner == cpu.esi {
                        cpu.ecx = imul(cpu, cpu.ecx, 0x248);
                        cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
                        cpu.ebx = cpu.ecx;
                        break;
                    }
                    cpu.ecx = inc(cpu, cpu.ecx);
                    cpu.edx = add(cpu, cpu.edx, 0x248);
                    let rows = mem.u32(local(cpu, -4))?;
                    cmp(cpu, cpu.ecx, rows);
                    if cpu.ecx as i32 >= rows as i32 {
                        break;
                    }
                }
            }
            finish(cpu, mem)
        }
    }
}

/// ECX the profile select screen.
fn profiles_post_initialize(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, 6)?;
            cpu.edi = cpu.ecx;
            at.call(cpu, mem, GET_CHILD, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            at.call(cpu, mem, 0x5_9330, 2)
        }
        2 => {
            let low = cpu.eax as u8;
            sub_flags(cpu, 0, low.into(), 8);
            cpu.eax = set_low(cpu.eax, low.wrapping_neg());
            push(cpu, mem, cpu.esi)?;
            cpu.eax = borrow(cpu);
            cpu.eax = neg(cpu, cpu.eax);
            cpu.esi = logic(cpu, 0);
            at.call(cpu, mem, 0x25_3c3a, 3)
        }
        _ => {
            cpu.ecx = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x22_f672))
        }
    }
}

/// ECX an emblem widget, EAX its source, `[esp+8]` whether to hide it.
fn show_emblem(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.ecx;
        logic(cpu, cpu.ebx);
        if cpu.ebx != 0 {
            let hide = mem.u8(cpu.esp.wrapping_add(0xc))?;
            cmp8(cpu, hide.into(), 0);
            if hide == 0 {
                push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
                return at.call(cpu, mem, 0x2b_10a3, 1);
            }
            mem.set_u8(cpu.ebx.wrapping_add(0x6e), 0)?;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn initialize_profiles(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x23_021e, 1)
        }
        1 => {
            cpu.esi = add(cpu, cpu.esi, 0x614);
            at.call(cpu, mem, 0x24_9fcc, 2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// EAX the screen: copies the focused profile's details into it.
fn cache_details(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.esi.wrapping_add(0x614);
        return at.call(cpu, mem, 0x24_a763, 1);
    }
    logic(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.edi = cpu.esi.wrapping_add(0x176c);
        cpu.ecx = 0x92;
        cpu.esi = cpu.eax;
        rep_movsd(cpu, mem)?;
    } else {
        cpu.eax = cpu.esi.wrapping_add(0x176c);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EDI the screen: whether the focused row creates a new profile.
fn creating_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.edi.wrapping_add(0x614);
            at.call(cpu, mem, 0x24_c447, 1)
        }
        1 => {
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x684))?;
            at.call(cpu, mem, 0x16_bae0, 2)
        }
        _ => {
            logic(cpu, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            let cached = cpu.edi.wrapping_add(0x19b4);
            if cpu.eax != 0 {
                let profile = mem.u32(cpu.eax.wrapping_add(4))?;
                cmp(cpu, profile, u32::MAX);
                cpu.eax = set_low(cpu.eax, u8::from(profile == u32::MAX));
                mem.set_u8(cached, cpu.eax as u8)?;
            } else {
                let value = mem.u8(cached)?;
                cpu.eax = set_low(cpu.eax, value);
            }
            mem.ret(cpu, 0)
        }
    }
}

/// ECX the profile select screen: the focused row's description, emblem and
/// labels.
fn describe_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let ebp = |cpu: &CpuAbi, offset: i32| local(cpu, offset);
    // `push ebx; push b; push a`, then the screen's child lookup.
    let child =
        |cpu: &mut CpuAbi, mem: &mut Guest, a: u32, b: u32, target: u32, step: usize| -> Outcome {
            cpu.ecx = mem.u32(ebp(cpu, 0x74))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, b)?;
            push(cpu, mem, a)?;
            at.call(cpu, mem, target, step)
        };
    let labelled = |cpu: &mut CpuAbi, mem: &mut Guest, label: u32, step: usize| -> Outcome {
        push(cpu, mem, label)?;
        at.call(cpu, mem, SET_LABEL, step)
    };
    // `cmp [ebp+0x70], bl`: whether the row creates a profile.
    let creating = |cpu: &mut CpuAbi, mem: &Guest| -> Result<bool, GuestFault> {
        let value = mem.u8(ebp(cpu, 0x70))?;
        cmp8(cpu, value.into(), cpu.ebx);
        Ok(value != cpu.ebx as u8)
    };
    // `mov ecx, [ebp+0x6c]` and the appearance read.
    let appearance = |cpu: &mut CpuAbi, mem: &mut Guest, out: [i32; 2], step: usize| -> Outcome {
        cpu.ecx = mem.u32(ebp(cpu, 0x6c))?;
        for offset in out {
            cpu.eax = ebp(cpu, offset);
            push(cpu, mem, cpu.eax)?;
        }
        cpu.ecx = add(cpu, cpu.ecx, 4);
        at.call(cpu, mem, 0x1a_06f0, step)
    };
    // `0x24aa84`: the two emblem previews.
    let emblems = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push_memory(cpu, mem, ebp(cpu, 0x70))?;
        cpu.ecx = mem.u32(ebp(cpu, 0x74))?;
        push(cpu, mem, 6)?;
        push(cpu, mem, 8)?;
        at.call(cpu, mem, 0x22_ee47, 23)
    };
    let player_model = |cpu: &mut CpuAbi, mem: &mut Guest| child(cpu, mem, 6, 7, GET_CHILD, 20);
    let biped = |cpu: &mut CpuAbi, mem: &mut Guest| child(cpu, mem, 6, 6, GET_CHILD, 10);
    let secondary = |cpu: &mut CpuAbi, mem: &mut Guest| child(cpu, mem, 6, 5, GET_CHILD, 8);
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x78);
            reserve(cpu, 0x98);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            mem.set_u32(ebp(cpu, 0x74), cpu.edi)?;
            at.call(cpu, mem, 0x22_e391, 1)
        }
        1 => at.call(cpu, mem, 0x24_a855, 2),
        2 => {
            mem.set_u8(ebp(cpu, 0x70), cpu.eax as u8)?;
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x24_a828, 3)
        }
        3 => {
            cpu.esi = cpu.eax.wrapping_add(0x11c);
            cpu.edi = ebp(cpu, 0x54);
            for _ in 0..3 {
                movsd(cpu, mem)?;
            }
            cpu.ebx = logic(cpu, 0);
            let new = creating(cpu, mem)?;
            mem.set_u32(ebp(cpu, 0x6c), cpu.eax)?;
            movsd(cpu, mem)?;
            if new {
                mem.set_u8(ebp(cpu, 0x3e), 1)?;
                mem.set_u32(ebp(cpu, -0x20), 0x20)?;
            } else {
                cpu.eax = add(cpu, cpu.eax, 0xc);
                mem.set_u32(ebp(cpu, -0x1c), cpu.eax)?;
                cpu.esi = ebp(cpu, 0x54);
                cpu.edi = ebp(cpu, 0x28);
                for _ in 0..4 {
                    movsd(cpu, mem)?;
                }
                mem.set_u32(ebp(cpu, -0x20), 3)?;
            }
            push(cpu, mem, 1)?;
            push_memory(cpu, mem, ebp(cpu, 0x74))?;
            cpu.eax = ebp(cpu, -0x20);
            at.call(cpu, mem, 0x22_f042, 4)
        }
        4 => child(cpu, mem, 6, 3, 0x22_ee47, 5),
        5 => child(cpu, mem, 6, 4, GET_CHILD, 6),
        6 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, cpu.ebx);
            cpu.esi = 0x700_0001;
            if cpu.edi == cpu.ebx {
                return secondary(cpu, mem);
            }
            let new = creating(cpu, mem)?;
            cpu.eax = cpu.esi;
            if !new {
                cpu.eax = mem.u32(ebp(cpu, 0x6c))?;
                cpu.eax = mem.u8(cpu.eax.wrapping_add(0x105))?.into();
                cpu.eax = sub(cpu, cpu.eax, cpu.ebx);
                if cpu.eax == 0 {
                    cpu.eax = cpu.esi;
                } else {
                    let mut label = None;
                    for name in [0x800_02f5, 0x600_02f6, 0xf00_02f7] {
                        cpu.eax = dec(cpu, cpu.eax);
                        if cpu.eax == 0 {
                            label = Some(name);
                            break;
                        }
                    }
                    match label {
                        Some(name) => cpu.eax = name,
                        None => cpu.eax = logic(cpu, 0),
                    }
                }
            }
            labelled(cpu, mem, cpu.eax, 7)
        }
        7 => {
            mem.set_u8(cpu.edi.wrapping_add(0x6e), 1)?;
            secondary(cpu, mem)
        }
        8 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, cpu.ebx);
            if cpu.edi == cpu.ebx {
                return biped(cpu, mem);
            }
            if !creating(cpu, mem)? {
                cpu.eax = mem.u32(ebp(cpu, 0x6c))?;
                cpu.eax = mem.u8(cpu.eax.wrapping_add(0x104))?.into();
                cpu.eax = sub(cpu, cpu.eax, cpu.ebx);
                if cpu.eax != 0 {
                    let mut label = None;
                    for name in [0x900_03e4, 0x500_03e5, 0xb00_03e6] {
                        cpu.eax = dec(cpu, cpu.eax);
                        if cpu.eax == 0 {
                            label = Some(name);
                            break;
                        }
                    }
                    match label {
                        Some(name) => cpu.esi = name,
                        None => cpu.esi = logic(cpu, 0),
                    }
                }
            }
            labelled(cpu, mem, cpu.esi, 9)
        }
        9 => {
            mem.set_u8(cpu.edi.wrapping_add(0x6e), 1)?;
            biped(cpu, mem)
        }
        10 => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, cpu.ebx);
            if cpu.esi == cpu.ebx {
                return player_model(cpu, mem);
            }
            if creating(cpu, mem)? {
                return at.call(cpu, mem, 0x25_3c06, 18);
            }
            appearance(cpu, mem, [0x64, 0x68], 11)
        }
        11 => {
            push(cpu, mem, 1)?;
            at.call(cpu, mem, 0x19_c4e0, 12)
        }
        12 => {
            cpu.ecx = mem.u32(ebp(cpu, 0x68))?;
            cmp(cpu, cpu.ecx, cpu.eax);
            if cpu.ecx != cpu.eax {
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, 1)?;
                return at.call(cpu, mem, 0x19_c440, 13);
            }
            tag_of(at, cpu, mem)
        }
        13 => {
            cpu.ecx = cpu.eax;
            tag_of(at, cpu, mem)
        }
        14 => {
            cmp(cpu, cpu.eax, cpu.ebx);
            if cpu.eax == cpu.ebx {
                return at.call(cpu, mem, 0x25_3c06, 18);
            }
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x2a_fd10, 15)
        }
        15 => {
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x3c, 16)
        }
        16 => {
            cpu.edx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.eax;
            let target = mem.u32(cpu.edx.wrapping_add(4))?;
            at.call(cpu, mem, target, 17)
        }
        17 | 19 => player_model(cpu, mem),
        18 => {
            push_memory(cpu, mem, cpu.eax.wrapping_add(0x24))?;
            cpu.edi = cpu.esi;
            at.call(cpu, mem, SET_LABEL, 19)
        }
        20 => {
            cmp(cpu, cpu.eax, cpu.ebx);
            mem.set_u32(ebp(cpu, 0x64), cpu.eax)?;
            if cpu.eax == cpu.ebx {
                return emblems(cpu, mem);
            }
            let new = creating(cpu, mem)?;
            cpu.esi = 0x600_00b8;
            if new {
                return service_tag(at, cpu, mem);
            }
            appearance(cpu, mem, [0x68, 0x6c], 21)
        }
        21 => {
            cpu.eax = mem.u32(ebp(cpu, 0x68))?;
            cpu.eax = sub(cpu, cpu.eax, cpu.ebx);
            if cpu.eax == 0 {
                cpu.esi = 0x400_028e;
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax != 0 {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        cpu.esi = 0x600_028f;
                    } else {
                        cpu.eax = dec(cpu, cpu.eax);
                        if cpu.eax == 0 {
                            cpu.esi = 0x900_0290;
                        }
                    }
                }
            }
            service_tag(at, cpu, mem)
        }
        22 => emblems(cpu, mem),
        23 => {
            push_memory(cpu, mem, ebp(cpu, 0x70))?;
            cpu.ecx = mem.u32(ebp(cpu, 0x74))?;
            for value in [cpu.ebx, cpu.ebx, cpu.ebx, 7] {
                push(cpu, mem, value)?;
            }
            at.call(cpu, mem, GET_CHILD, 24)
        }
        24 => {
            cpu.ecx = cpu.eax;
            cpu.eax = ebp(cpu, 0x54);
            at.call(cpu, mem, 0x24_a7ec, 25)
        }
        25 => {
            push_memory(cpu, mem, ebp(cpu, 0x70))?;
            cpu.ecx = mem.u32(ebp(cpu, 0x74))?;
            for value in [1, cpu.ebx, 1, 7] {
                push(cpu, mem, value)?;
            }
            at.call(cpu, mem, GET_CHILD, 26)
        }
        26 => {
            cpu.ecx = cpu.eax;
            cpu.eax = ebp(cpu, 0x54);
            at.call(cpu, mem, 0x24_a7ec, 27)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.ebp = add(cpu, cpu.ebp, 0x78);
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// `0x24a9f0`: resolves the biped tag index in ECX, if there is one.
fn tag_of(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx == u32::MAX {
        return at.call(cpu, mem, 0x25_3c06, 18);
    }
    push(cpu, mem, cpu.ecx)?;
    at.call(cpu, mem, 0x19_c1f0, 14)
}

/// `0x24aa7b`: writes the label in ESI to the widget at `[ebp+0x64]`.
fn service_tag(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(local(cpu, 0x64))?;
    push(cpu, mem, cpu.esi)?;
    at.call(cpu, mem, SET_LABEL, 22)
}

fn delete_confirmed(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push_memory(cpu, mem, PENDING_DELETE)?;
        return at.call(cpu, mem, 0x14_8b27, 1);
    }
    forget_delete(cpu, mem)?;
    cpu.eax = set_low(cpu.eax, 1);
    mem.ret(cpu, 4)
}

/// Whether a saved game variant can still be imported.
fn may_import(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
        cpu.ebx = pop(cpu, mem)?;
        mem.ret(cpu, 0)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            let imported = mem.u8(IMPORTED)?;
            cmp8(cpu, imported.into(), cpu.ebx);
            if imported != 0 {
                return finish(cpu, mem);
            }
            at.call(cpu, mem, 0x8_d7c0, 1)
        }
        1 => {
            if zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            at.call(cpu, mem, 0x33_03c7, 2)
        }
        _ => {
            cmp(cpu, cpu.eax, 1);
            if cpu.eax == 1 {
                cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            }
            finish(cpu, mem)
        }
    }
}

/// `[ebp+0xc]` receives the 0x70-byte record named `[ebp+0x10]`, if found.
fn find_import(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        let found = mem.u8(local(cpu, -1))?;
        cpu.eax = set_low(cpu.eax, found);
        leave(cpu, mem)?;
        mem.ret(cpu, 0xc)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x708);
            mem.set_u8(local(cpu, -1), 0)?;
            at.call(cpu, mem, 0x24_aae8, 1)
        }
        1 => {
            if zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 0x10))?;
            let first = mem.u8(cpu.eax)?;
            cmp8(cpu, first.into(), 0);
            mem.set_u8(IMPORTED, 1)?;
            if first == 0 {
                return finish(cpu, mem);
            }
            cpu.eax = local(cpu, -0x708);
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x6_c800, 2)
        }
        _ => {
            cpu.eax &= 0xffff;
            logic(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return finish(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.edx = local(cpu, -0x708);
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            loop {
                logic(cpu, cpu.edx);
                cpu.eax = 0x43_e5e1;
                if cpu.edx != 0 {
                    cpu.eax = cpu.edx.wrapping_add(0xc);
                }
                cpu.esi = mem.u32(local(cpu, 0x10))?;
                if same_name(cpu, mem)? {
                    cpu.eax = logic(cpu, 0);
                } else {
                    // `sbb eax, eax; sbb eax, -1`, whose flags the test drops.
                    cpu.eax = borrow(cpu);
                    let carry = cpu.eflags & CF;
                    cpu.eax = cpu.eax.wrapping_add(1).wrapping_sub(carry);
                }
                logic(cpu, cpu.eax);
                if cpu.eax == 0 {
                    cpu.edi = mem.u32(local(cpu, 0xc))?;
                    push(cpu, mem, 0x1c)?;
                    cpu.ecx = pop(cpu, mem)?;
                    cpu.esi = cpu.edx;
                    rep_movsd(cpu, mem)?;
                    mem.set_u8(local(cpu, -1), 1)?;
                }
                cpu.edx = add(cpu, cpu.edx, 0x70);
                let old = mem.u32(local(cpu, -8))?;
                mem.set_u32(local(cpu, -8), old.wrapping_sub(1))?;
                let left = dec(cpu, old);
                if left == 0 {
                    break;
                }
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            finish(cpu, mem)
        }
    }
}

/// `0x24ab63`: the inlined byte comparison of `[eax]` against `[esi]`, two
/// bytes a turn. It leaves the flags of the deciding compare.
fn same_name(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    loop {
        for offset in [0, 1] {
            let byte = mem.u8(cpu.eax.wrapping_add(offset))?;
            cpu.ebx = set_low(cpu.ebx, byte);
            cpu.ecx = set_low(cpu.ecx, byte);
            let other = mem.u8(cpu.esi.wrapping_add(offset))?;
            cmp8(cpu, byte.into(), other.into());
            if byte != other {
                return Ok(false);
            }
            if offset == 0 && zero8(cpu, cpu.ecx) {
                return Ok(true);
            }
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.eax = inc(cpu, cpu.eax);
        cpu.esi = inc(cpu, cpu.esi);
        cpu.esi = inc(cpu, cpu.esi);
        if zero8(cpu, cpu.ecx) {
            return Ok(true);
        }
    }
}

/// ECX a widget, EAX a game variant: shows the game type's bitmap.
fn game_type_bitmap(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
        let (frame, pushes) = match cpu.eax {
            1 => (6, true),
            2 => (0, false),
            3 => (3, true),
            4 => (1, false),
            7 => (4, true),
            8 => (8, true),
            9 => (7, true),
            _ => (0xa, true),
        };
        cpu.eax = match cpu.eax {
            1..=4 | 7..=9 => 0,
            other => other.wrapping_sub(9),
        };
        if pushes {
            push(cpu, mem, frame)?;
            cpu.edx = pop(cpu, mem)?;
        } else {
            cpu.edx = frame;
        }
        logic(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            return at.call(cpu, mem, 0x2b_0a14, 1);
        }
    } else {
        mem.set_u8(cpu.ecx.wrapping_add(0x6e), 1)?;
    }
    mem.ret(cpu, 0)
}

/// ECX the pregame lobby, `[ebp+8]` the input event `{type, player, button}`.
fn lobby_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    // `0x250b9e`: returns BL.
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
        cpu.ebx = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        mem.ret(cpu, 4)
    };
    // `0x250b94`: the screen's base handler.
    let base = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, cpu.edi)?;
        cpu.ecx = cpu.esi;
        at.call(cpu, mem, 0x23_00ea, 3)
    };
    // The player's joined byte at `+0x814`.
    let joined = |cpu: &CpuAbi| {
        cpu.esi
            .wrapping_add(cpu.eax.wrapping_mul(4))
            .wrapping_add(0x814)
    };
    let player = |cpu: &mut CpuAbi, mem: &Guest| -> Result<(), GuestFault> {
        cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
        Ok(())
    };
    // `0x250bb9` and `0x250bba`: joins or leaves with EDX or EBX.
    let set_joined = |cpu: &mut CpuAbi, mem: &mut Guest, value: u32| -> Outcome {
        push(cpu, mem, value)?;
        at.call(cpu, mem, 0x25_0cda, 5)
    };
    let cycle = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.ecx = cpu.esi;
        at.call(cpu, mem, 0x25_0d5c, 15)
    };
    let announce = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, 2)?;
        cpu.eax = pop(cpu, mem)?;
        at.call(cpu, mem, 0x23_6299, 21)
    };
    let ready = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = mem.u32(cpu.edi.wrapping_add(4))?;
        at.call(cpu, mem, 0x25_11b6, 12)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x5_9330, 1)
        }
        1 => {
            cpu.ebx = logic(cpu, 0);
            cpu.ebx = inc(cpu, cpu.ebx);
            if zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            at.call(cpu, mem, 0x14_917c, 2)
        }
        2 => {
            if !zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            cpu.edi = mem.u32(local(cpu, 8))?;
            player(cpu, mem)?;
            cpu.ecx = cpu.eax;
            cpu.ecx = imul(cpu, cpu.ecx, 0xc70);
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x54_e8e0))?;
            cpu.ecx = shr(cpu, cpu.ecx, 4);
            logic8(cpu, cpu.ebx & cpu.ecx);
            if cpu.ebx & cpu.ecx & 0xff == 0 {
                // A controller with no profile.
                let kind = mem.u32(cpu.edi)?;
                cmp(cpu, kind, 5);
                if kind != 5 {
                    return finish(cpu, mem);
                }
                cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
                logic(cpu, cpu.eax);
                if cpu.eax != 0 {
                    cmp(cpu, cpu.eax, 0xc);
                    if cpu.eax != 0xc {
                        return finish(cpu, mem);
                    }
                }
                return at.call(cpu, mem, 0x19_9fd6, 16);
            }
            cpu.ecx = mem.u32(cpu.edi)?;
            cpu.ecx = dec(cpu, cpu.ecx);
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                let state = mem.u8(joined(cpu))?;
                cmp8(cpu, state.into(), 0);
                if state == 0 {
                    return base(cpu, mem);
                }
                push(cpu, mem, u32::MAX)?;
                return cycle(cpu, mem);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                let state = mem.u8(joined(cpu))?;
                cmp8(cpu, state.into(), 0);
                if state == 0 {
                    return base(cpu, mem);
                }
                push(cpu, mem, cpu.ebx)?;
                return cycle(cpu, mem);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                return base(cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(8))?;
            cpu.edx = logic(cpu, 0);
            cpu.ecx = sub(cpu, cpu.ecx, cpu.edx);
            let button = if cpu.ecx == 0 {
                0
            } else {
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    1
                } else {
                    cpu.ecx = dec(cpu, cpu.ecx);
                    if cpu.ecx == 0 {
                        2
                    } else {
                        cpu.ecx = sub(cpu, cpu.ecx, 3);
                        if cpu.ecx == 0 {
                            5
                        } else {
                            cpu.ecx = sub(cpu, cpu.ecx, 7);
                            if cpu.ecx == 0 {
                                0
                            } else {
                                cpu.ecx = dec(cpu, cpu.ecx);
                                if cpu.ecx == 0 { 1 } else { u32::MAX }
                            }
                        }
                    }
                }
            };
            match button {
                // A or Start.
                0 => {
                    let state = mem.u8(joined(cpu))?;
                    cmp8(cpu, state.into(), cpu.edx);
                    if state != cpu.edx as u8 {
                        return set_joined(cpu, mem, cpu.edx);
                    }
                    at.call(cpu, mem, 0x19_a902, 13)
                }
                // B or Back.
                1 => {
                    let state = mem.u8(joined(cpu))?;
                    cmp8(cpu, state.into(), cpu.edx);
                    if state != cpu.edx as u8 {
                        player(cpu, mem)?;
                        mem.set_u8(joined(cpu), cpu.edx as u8)?;
                        player(cpu, mem)?;
                        let team = joined(cpu).wrapping_add(2);
                        mem.read::<2>(team)?;
                        mem.write(team, u16::MAX.to_le_bytes())?;
                        logic(cpu, u32::MAX);
                        return finish(cpu, mem);
                    }
                    at.call(cpu, mem, 0x5_92f0, 9)
                }
                // X.
                2 => {
                    let state = mem.u8(joined(cpu))?;
                    cmp8(cpu, state.into(), cpu.edx);
                    if state != cpu.edx as u8 {
                        return set_joined(cpu, mem, cpu.edx);
                    }
                    at.call(cpu, mem, 0x19_a902, 6)
                }
                5 => {
                    cpu.ecx = cpu.eax;
                    at.call(cpu, mem, 0x25_10aa, 4)
                }
                _ => base(cpu, mem),
            }
        }
        3 => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            finish(cpu, mem)
        }
        4 => base(cpu, mem),
        5 => finish(cpu, mem),
        6 => {
            if zero8(cpu, cpu.eax) {
                player(cpu, mem)?;
                return set_joined(cpu, mem, cpu.ebx);
            }
            at.call(cpu, mem, 0x19_9f34, 7)
        }
        7 => {
            player(cpu, mem)?;
            push(cpu, mem, 0xa)?;
            at.call(cpu, mem, 0x19_a7e9, 8)
        }
        8 => {
            if !zero8(cpu, cpu.eax) {
                return finish(cpu, mem);
            }
            player(cpu, mem)?;
            set_joined(cpu, mem, cpu.ebx)
        }
        9 => {
            if zero8(cpu, cpu.eax) {
                return ready(cpu, mem);
            }
            at.call(cpu, mem, 0x19_a902, 10)
        }
        10 => {
            if zero8(cpu, cpu.eax) {
                return ready(cpu, mem);
            }
            push_memory(cpu, mem, cpu.edi.wrapping_add(4))?;
            at.call(cpu, mem, 0x25_122f, 11)
        }
        11 | 12 | 15 | 20 | 21 => finish(cpu, mem),
        13 => {
            if zero8(cpu, cpu.eax) {
                return base(cpu, mem);
            }
            push_memory(cpu, mem, cpu.edi.wrapping_add(4))?;
            at.call(cpu, mem, 0x25_106c, 14)
        }
        14 => base(cpu, mem),
        16 => {
            logic(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return announce(cpu, mem);
            }
            at.call(cpu, mem, 0x19_a902, 17)
        }
        17 => {
            if !zero8(cpu, cpu.eax) {
                return announce(cpu, mem);
            }
            at.call(cpu, mem, 0x19_a279, 18)
        }
        18 => {
            cmp(cpu, cpu.eax, 3);
            if cpu.eax != 3 {
                return announce(cpu, mem);
            }
            at.call(cpu, mem, 0x6_c7e0, 19)
        }
        _ => {
            mem.set_u8(local(cpu, 8), cpu.eax as u8)?;
            push_memory(cpu, mem, local(cpu, 8))?;
            push_memory(cpu, mem, cpu.edi.wrapping_add(4))?;
            at.call(cpu, mem, 0x19_05bf, 20)
        }
    }
}

/// `[esp+4]` the player, `[esp+8]` another: whether they may change settings.
fn may_change_settings(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            cpu.eax = stack(cpu, mem, 4)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = set_low(cpu.ebx, 1);
            at.call(cpu, mem, 0x19_00a5, 1)
        }
        1 if zero8(cpu, cpu.eax) => {
            cpu.eax = stack(cpu, mem, 8)?;
            at.call(cpu, mem, 0x19_06da, 2)
        }
        2 => {
            if !zero8(cpu, cpu.eax) {
                cpu.ebx = set_low(cpu.ebx, 0);
                logic(cpu, 0);
            }
            at.call(cpu, mem, 0x6_c7e0, 3)
        }
        step => {
            if step == 3 && !zero8(cpu, cpu.eax) {
                cpu.ebx = set_low(cpu.ebx, 0);
                logic(cpu, 0);
            }
            cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// The player settings list's selection: binds the chosen row's screen.
fn player_settings_select(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 8)
    };
    let done = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        finish(cpu, mem)
    };
    // `0x2b517d`: stores the focused row for the screen being opened.
    let remember = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = cpu.esi;
        at.call(cpu, mem, 0x1a_2c81, 5)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x200);
            cpu.eax = mem.u32(local(cpu, 0xc))?;
            cpu.eax = mem.u32(cpu.eax)?;
            cmp(cpu, cpu.eax, u32::MAX);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            if cpu.eax == u32::MAX {
                return finish(cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            mem.u32(local(cpu, -0x14))?;
            mem.set_u32(local(cpu, -0x14), 0)?;
            logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x30, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_call(cpu, mem, 0x2c, 2)
        }
        2 => {
            push(cpu, mem, 0)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.eax)?;
            let pointer = mem.u32(local(cpu, 8))?;
            source_mask(cpu, mem, pointer)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            push(cpu, mem, cpu.edx)?;
            cpu.edx = logic(cpu, 0);
            at.call(cpu, mem, BIND_HANDLER, 3)
        }
        3 => {
            cpu.eax = read_word(mem, cpu.edi.wrapping_add(2))? as i16 as u32;
            cpu.eax = sub(cpu, cpu.eax, cpu.edx);
            let mut handler = None;
            if cpu.eax == 0 {
                handler = Some(0x23_1db5);
            } else {
                for row in [0x2b_4f17, 0x2b_4ed2, 0x2b_2801] {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        handler = Some(row);
                        break;
                    }
                }
            }
            if let Some(handler) = handler {
                mem.set_u32(local(cpu, -4), handler)?;
            }
            let bound = mem.u32(local(cpu, -4))?;
            cmp(cpu, bound, 0);
            if bound == 0 {
                return done(cpu, mem);
            }
            let current = mem.u32(CURRENT_PROFILE)?;
            cmp(cpu, current, u32::MAX);
            if current != u32::MAX {
                return at.call(cpu, mem, 0x14_8bff, 4);
            }
            remember(cpu, mem)
        }
        4 => remember(cpu, mem),
        5 => {
            cpu.ecx = cpu.eax;
            cpu.ebx = local(cpu, 0xc);
            cpu.eax = local(cpu, -0x200);
            at.call(cpu, mem, 0x18_fc44, 6)
        }
        6 => {
            push_memory(cpu, mem, local(cpu, 0xc))?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x1a_2c81, 7)
        }
        7 => {
            cpu.edx = local(cpu, -0x200);
            at.call(cpu, mem, 0x14_8ada, 8)
        }
        8 => {
            cpu.eax = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            let callback = mem.u32(local(cpu, -4))?;
            at.call(cpu, mem, callback, 9)
        }
        _ => done(cpu, mem),
    }
}

/// `[esp+4]` the edit menu: labels its help text for the focused row.
fn edit_menu_label(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        mem.ret(cpu, 8)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, 6)?;
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, GET_CHILD, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return finish(cpu, mem);
            }
            cpu.ecx = read_word(mem, cpu.esi.wrapping_add(0x70))? as i16 as u32;
            cmp(cpu, cpu.ecx, 0);
            let mut label = (cpu.ecx == 0).then_some(0x1300_02ef);
            if label.is_none() {
                for row in [
                    0x1300_02f0,
                    0x0c00_0302,
                    0x0d00_0301,
                    0x1200_02f2,
                    0x1200_02f1,
                ] {
                    cpu.ecx = dec(cpu, cpu.ecx);
                    if cpu.ecx == 0 {
                        label = Some(row);
                        break;
                    }
                }
            }
            cpu.ecx = match label {
                Some(label) => label,
                None => logic(cpu, u32::MAX),
            };
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.edi = cpu.eax;
            at.call(cpu, mem, SET_LABEL, 2)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            finish(cpu, mem)
        }
    }
}

/// ECX the edit menu, `[esp+4]` the input event.
fn edit_menu_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.ebx = pop(cpu, mem)?;
        mem.ret(cpu, 4)
    };
    let base = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = cpu.ebx;
        at.call(cpu, mem, 0x23_00ea, 7)
    };
    let close = |cpu: &mut CpuAbi, mem: &mut Guest| at.call(cpu, mem, 0x14_8bff, 3);
    match at.step {
        0 => {
            cpu.eax = stack(cpu, mem, 4)?;
            let kind = mem.u32(cpu.eax)?;
            cmp(cpu, kind, 5);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.ecx;
            if kind != 5 {
                return base(cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                cpu.ecx = sub(cpu, cpu.ecx, 0xc);
                if cpu.ecx != 0 {
                    return base(cpu, mem);
                }
            }
            let dirty = mem.u8(cpu.ebx.wrapping_add(0x9b4))?;
            cmp8(cpu, dirty.into(), 0);
            push(cpu, mem, cpu.esi)?;
            if dirty == 0 {
                return close(cpu, mem);
            }
            cpu.esi = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.eax = cpu.esi;
            cpu.eax = imul(cpu, cpu.eax, 0xc70);
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x54_e8e0))?;
            cpu.ecx = shr(cpu, cpu.ecx, 4);
            logic8(cpu, cpu.ecx & 1);
            if cpu.ecx & 1 != 0 {
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(CURRENT_PROFILE)?;
                cpu.esi = cpu.eax.wrapping_add(0x54_eae8);
                return at.call(cpu, mem, 0x24_b70d, 1);
            }
            cpu.eax = mem.u32(CURRENT_PROFILE)?;
            cpu.ecx = cpu.esi;
            at.call(cpu, mem, 0x19_060a, 2)
        }
        1 => {
            cpu.edi = pop(cpu, mem)?;
            close(cpu, mem)
        }
        2 => close(cpu, mem),
        3 => {
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_call(cpu, mem, 0x54, 4)
        }
        4 => {
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_call(cpu, mem, 0x50, 5)
        }
        5 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x14_800c, 6)
        }
        6 => {
            cpu.eax = set_low(cpu.eax, 1);
            cpu.esi = pop(cpu, mem)?;
            finish(cpu, mem)
        }
        _ => finish(cpu, mem),
    }
}

/// EBX the screen being constructed; five arguments go to its base, then the
/// edited variant is snapshotted.
fn construct_variant_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        push_memory(cpu, mem, local(cpu, 0x18))?;
        cpu.eax = cpu.ebx;
        for offset in [0x14, 0x10, 0xc, 8] {
            push_memory(cpu, mem, local(cpu, offset))?;
        }
        return at.call(cpu, mem, 0x23_0451, 1);
    }
    push(cpu, mem, VARIANT_DWORDS)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = cpu.ebx.wrapping_add(0x618);
    cpu.esi = EDITED_VARIANT;
    mem.set_u32(cpu.ebx, 0x45_d2b8)?;
    mem.set_u8(cpu.ebx.wrapping_add(0x614), 1)?;
    rep_movsd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x14)
}

/// ECX the screen: backing out restores the snapshotted variant.
fn variant_screen_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return mem.ret(cpu, 4);
    }
    cpu.eax = stack(cpu, mem, 4)?;
    let kind = mem.u32(cpu.eax)?;
    cmp(cpu, kind, 5);
    cpu.edx = cpu.ecx;
    if kind == 5 {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            cpu.ecx = sub(cpu, cpu.ecx, 0xc);
        }
        if cpu.ecx == 0 {
            let changed = mem.u8(cpu.edx.wrapping_add(0x614))?;
            cmp8(cpu, changed.into(), 0);
            if changed != 0 {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, VARIANT_DWORDS)?;
                cpu.ecx = pop(cpu, mem)?;
                cpu.esi = cpu.edx.wrapping_add(0x618);
                cpu.edi = EDITED_VARIANT;
                rep_movsd(cpu, mem)?;
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
            }
        }
    }
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.edx;
    at.call(cpu, mem, 0x23_00ea, 1)
}

/// The arguments the three screen constructors pass on to `0x2c87be`, with the
/// list at `+0x7f8` as the fifth.
fn construct_base(at: At, cpu: &mut CpuAbi, mem: &mut Guest, screen: u32) -> Outcome {
    cpu.esi = cpu.ebx.wrapping_add(0x7f8);
    push(cpu, mem, cpu.esi)?;
    for _ in 0..3 {
        push_memory(cpu, mem, cpu.esp.wrapping_add(0x18))?;
    }
    push(cpu, mem, screen)?;
    at.call(cpu, mem, 0x2c_87be, 1)
}

/// EAX the screen, EDI which category.
fn construct_category(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            cpu.eax = cpu.edi;
            cmp(cpu, cpu.eax, 0);
            push(cpu, mem, cpu.esi)?;
            if cpu.eax != 0 {
                cpu.eax = 0xe9;
            } else {
                push(cpu, mem, 0x31)?;
                cpu.eax = pop(cpu, mem)?;
            }
            construct_base(at, cpu, mem, cpu.eax)
        }
        1 => {
            push(cpu, mem, cpu.edi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x18))?;
            mem.set_u32(cpu.ebx, 0x45_d328)?;
            at.call(cpu, mem, 0x2c_b018, 2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebx.wrapping_add(0xa9c), cpu.edi)?;
            cpu.eax = cpu.ebx;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

/// EAX the screen.
fn construct_mode(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.eax;
            construct_base(at, cpu, mem, 0x32)
        }
        1 => {
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            mem.set_u32(cpu.ebx, 0x45_d398)?;
            at.call(cpu, mem, 0x2c_b23f, 2)
        }
        _ => {
            let chosen = cpu.ebx.wrapping_add(0xa98);
            mem.u32(chosen)?;
            mem.set_u32(chosen, 0)?;
            logic(cpu, 0);
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = cpu.ebx;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

/// EAX the screen.
fn construct_options(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.eax;
            construct_base(at, cpu, mem, 0x34)
        }
        1 => {
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            mem.set_u32(cpu.ebx, 0x45_d408)?;
            at.call(cpu, mem, 0x2c_b3e0, 2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = cpu.ebx;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

/// ECX a category screen: the loader that reopens it.
fn category_loader(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0xa9c))?;
    cmp(cpu, cpu.eax, 0);
    cpu.eax = if cpu.eax == 0 { 0x2c_8858 } else { 0x2c_8896 };
    mem.ret(cpu, 0)
}

/// EAX the load request, ESI the chosen mode.
fn load_mode(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let show = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
        mem.set_u32(cpu.edi.wrapping_add(0xa9c), cpu.esi)?;
        mem.set_u32(cpu.edi.wrapping_add(0xa98), cpu.esi)?;
        at.call(cpu, mem, SHOW_SCREEN, 3)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 0xaa0)?;
            cpu.ebx = cpu.eax;
            at.call(cpu, mem, ALLOCATE, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.edi = logic(cpu, 0);
                return show(cpu, mem);
            }
            cpu.ecx = logic(cpu, 0);
            cpu.ecx = read_word(mem, cpu.ebx.wrapping_add(2))?.into();
            push(cpu, mem, cpu.ecx)?;
            push_memory(cpu, mem, cpu.ebx.wrapping_add(8))?;
            push_memory(cpu, mem, cpu.ebx.wrapping_add(4))?;
            at.call(cpu, mem, 0x2c_8a02, 2)
        }
        2 => {
            cpu.edi = cpu.eax;
            show(cpu, mem)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// The four mode rows: loads the screen with its mode in ESI.
fn activate_mode(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    cpu.eax = stack(cpu, mem, 4)?;
    push(cpu, mem, cpu.esi)?;
    match at.entry() {
        0x2c_8998 => cpu.esi = logic(cpu, 0),
        0x2c_89a8 => {
            cpu.esi = logic(cpu, 0);
            cpu.esi = inc(cpu, cpu.esi);
        }
        entry => {
            push(cpu, mem, if entry == 0x2c_89b9 { 2 } else { 3 })?;
            cpu.esi = pop(cpu, mem)?;
        }
    }
    at.call(cpu, mem, 0x2c_8954, 1)
}

/// ECX a mode: the handler for its row.
fn mode_handler(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    cpu.ecx = sub(cpu, cpu.ecx, cpu.eax);
    let mut handler = (cpu.ecx == 0).then_some(0x2c_8998);
    if handler.is_none() {
        for row in [0x2c_89a8, 0x2c_89b9, 0x2c_89ca] {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                handler = Some(row);
                break;
            }
        }
    }
    if let Some(handler) = handler {
        cpu.eax = handler;
    }
    mem.ret(cpu, 0)
}

fn mode_load_function(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xa9c))?;
    Ok(TransferAbi::jump(0x2c_89db))
}

/// The tail of the two list labels: the list at `+0x7f8`, then the screen.
fn label_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(0x22_f672))
}

/// ECX a category screen: focuses its current time limit.
fn time_limit_label(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        let limit = mem.u8(OPTIONS)?;
        cpu.eax = set_low(cpu.eax, limit);
        cmp8(cpu, cpu.eax, 0xff);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        if limit as i8 >= -1 {
            cmp8(cpu, cpu.eax, 0x12);
            if (limit as i8) < 0x12 {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0xa9c))?;
                let value = mem.u8(cpu.eax.wrapping_add(OPTIONS))?;
                cpu.eax = set_word(cpu.eax, value as i8 as u16);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = cpu.esi.wrapping_add(0x7f8);
                return at.call(cpu, mem, 0x24_c591, 1);
            }
        }
    }
    label_tail(cpu, mem)
}

fn option_label(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = OPTIONS + 4;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x15_3850, 1)
        }
        1 if !zero8(cpu, cpu.eax) => {
            let value = mem.u8(OPTIONS + 4)?;
            cpu.eax = set_word(cpu.eax, value as i8 as u16);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.esi.wrapping_add(0x7f8);
            at.call(cpu, mem, 0x24_c591, 2)
        }
        _ => label_tail(cpu, mem),
    }
}

/// `[esp+4]` the screen: names the focused row and its current value.
fn describe_option(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        mem.ret(cpu, 8)
    };
    let labelled = |cpu: &mut CpuAbi, mem: &mut Guest, label: u32, step: usize| -> Outcome {
        push(cpu, mem, label)?;
        at.call(cpu, mem, SET_LABEL, step)
    };
    // The option byte at `OPTIONS + index`, zero extended into EAX.
    let option = |cpu: &mut CpuAbi, mem: &Guest, index: u32| -> Result<(), GuestFault> {
        cpu.eax = logic(cpu, 0);
        cpu.eax = mem.u8(OPTIONS + index)?.into();
        Ok(())
    };
    // `0x2c8cee`: the value name goes to the second widget.
    let value = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.edi = cpu.esi;
        labelled(cpu, mem, cpu.eax, 14)
    };
    let named = |cpu: &mut CpuAbi, mem: &mut Guest, target: u32| -> Outcome {
        push(cpu, mem, cpu.eax)?;
        at.call(cpu, mem, target, 11)
    };
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 8)?;
            for value in [cpu.esi, cpu.edi, 0, 0, 6] {
                push(cpu, mem, value)?;
            }
            cpu.ecx = cpu.ebx;
            at.call(cpu, mem, GET_CHILD, 1)
        }
        1 => {
            push(cpu, mem, 0)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, 6)?;
            cpu.ecx = cpu.ebx;
            cpu.edi = cpu.eax;
            at.call(cpu, mem, GET_CHILD, 2)
        }
        2 => {
            logic(cpu, cpu.edi);
            cpu.esi = cpu.eax;
            if cpu.edi == 0 {
                return finish(cpu, mem);
            }
            logic(cpu, cpu.esi);
            if cpu.esi == 0 {
                return finish(cpu, mem);
            }
            cpu.eax = read_word(mem, cpu.ebx.wrapping_add(0x70))? as i16 as u32;
            cmp(cpu, cpu.eax, 0);
            if cpu.eax == 0 {
                return labelled(cpu, mem, 0x0c00_02f8, 12);
            }
            for (title, step) in [
                (0x1200_02f9, 10),
                (0x1200_02fa, 9),
                (0x1200_02fb, 8),
                (0x1200_02fc, 7),
                (0x1100_02fd, 5),
                (0x1100_02fe, 3),
            ] {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    return labelled(cpu, mem, title, step);
                }
            }
            finish(cpu, mem)
        }
        3 => {
            option(cpu, mem, 6)?;
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x14_9da5, 4)
        }
        4 | 6 | 11 => value(cpu, mem),
        5 => {
            option(cpu, mem, 5)?;
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x14_9b5a, 6)
        }
        step @ (7..=10) => {
            option(cpu, mem, 10 - step as u32)?;
            named(cpu, mem, 0x14_986f)
        }
        12 => {
            cpu.ecx = mem.u8(OPTIONS + 4)? as i8 as u32;
            at.call(cpu, mem, 0x23_65e0, 13)
        }
        13 => value(cpu, mem),
        _ => finish(cpu, mem),
    }
}

/// ECX the screen: previews the edited emblem and its colors.
fn preview_emblems(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x78);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(local(cpu, -4), cpu.ebx)?;
            at.call(cpu, mem, 0x22_e391, 1)
        }
        1 => {
            cpu.esi = OPTIONS;
            cpu.edi = local(cpu, -0x30);
            for _ in 0..3 {
                movsd(cpu, mem)?;
            }
            push(cpu, mem, 1)?;
            movsd(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = local(cpu, -0x78);
            mem.set_u32(local(cpu, -0x74), 0x54_e5e0)?;
            mem.set_u32(local(cpu, -0x78), 3)?;
            at.call(cpu, mem, 0x22_f042, 2)
        }
        2 => {
            cpu.edi = logic(cpu, 0);
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 7)?;
            cpu.ecx = cpu.ebx;
            at.call(cpu, mem, GET_CHILD, 3)
        }
        3 => {
            cpu.ebx = cpu.eax;
            cpu.esi = OPTIONS;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x2b_10a3, 4)
        }
        4 => {
            cpu.ecx = mem.u32(local(cpu, -4))?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, 7)?;
            at.call(cpu, mem, GET_CHILD, 5)
        }
        5 => {
            cpu.ebx = cpu.eax;
            push(cpu, mem, 1)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x2b_10a3, 6)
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

/// `shr r, count` by 2 to 31.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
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

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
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

/// INC on a frame slot commits the flags only after the write succeeds.
fn increment_local(cpu: &mut CpuAbi, mem: &mut Guest, offset: i32) -> Result<u32, GuestFault> {
    let slot = local(cpu, offset);
    let old = mem.u32(slot)?;
    mem.set_u32(slot, old.wrapping_add(1))?;
    Ok(inc(cpu, old))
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
fn push_memory(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let value = mem.u32(at)?;
    push(cpu, mem, value)
}

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        movsd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(direction(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

/// Runs the body holding `pc`, its entry or one of its continuations.
fn run(site: &'static Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let step = site
        .resumes
        .iter()
        .position(|&r| r == pc)
        .map_or(0, |i| i + 1);
    (site.run)(At { site, step }, cpu, mem)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown profile menu method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate profile menu method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected profile menu method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(site, entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(site, pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
