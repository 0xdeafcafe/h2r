//! The squad settings, variant settings and controller settings screens:
//! loaders, constructors, initialization, label population and activation.
//! Retained calls stay guest calls, so every callee and virtual method runs
//! as the lift left it. See docs/recompiler/emit/lift-pruning.md.
//!
//! A body runs from its entry (step 0) or from the continuation after one of
//! its calls, numbered in address order. Retail addresses name the labels.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:settings_screen_methods";
pub(crate) const NAME: &str = "Settings screen method";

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
    /// Calls `target`, continuing at `step`.
    fn call(self, cpu: &mut CpuAbi, mem: &mut Guest, target: u32, step: usize) -> Outcome {
        mem.call(cpu, target, self.site.resumes[step - 1])
    }
}

// In address order.
static SITES: [Site; 68] = [
    site(
        0x2b_4274,
        66,
        0x0c61_2b97_44b6_b4cf,
        load_screen,
        &[0x2b_4281, 0x2b_429d, 0x2b_42ae],
    ),
    site(
        0x2b_42b6,
        73,
        0x50cf_9de3_bcbb_e69c,
        load_screen,
        &[0x2b_42c3, 0x2b_42df, 0x2b_42f7],
    ),
    site(
        0x2b_42ff,
        77,
        0x5cce_509a_c94e_05db,
        construct,
        &[0x2b_431c, 0x2b_432a, 0x2b_4344],
    ),
    site(
        0x2b_434c,
        69,
        0x1caf_7e99_cf4a_9af1,
        post_initialize,
        &[0x2b_4389],
    ),
    site(
        0x2b_4397,
        62,
        0x5c37_2153_a7aa_edfe,
        load_screen,
        &[0x2b_43a3, 0x2b_43bf, 0x2b_43ce],
    ),
    site(
        0x2b_43d5,
        69,
        0xbf2b_80de_b9d1_ab93,
        load_screen,
        &[0x2b_43e1, 0x2b_43fd, 0x2b_4413],
    ),
    site(
        0x2b_444c,
        51,
        0x3e41_dd7e_5881_3a02,
        post_initialize,
        &[0x2b_4477],
    ),
    site(
        0x2b_4485,
        62,
        0x07f9_9a0f_d119_0bb1,
        load_screen,
        &[0x2b_4491, 0x2b_44ad, 0x2b_44bc],
    ),
    site(
        0x2b_44c3,
        69,
        0x40ba_1801_b473_9bcb,
        load_screen,
        &[0x2b_44cf, 0x2b_44eb, 0x2b_4501],
    ),
    site(
        0x2b_453a,
        37,
        0x47e3_001c_6e7f_2396,
        post_initialize,
        &[0x2b_4557],
    ),
    site(
        0x2b_4565,
        66,
        0x8d6f_216d_d020_0e47,
        load_screen,
        &[0x2b_4572, 0x2b_458e, 0x2b_459f],
    ),
    site(
        0x2b_45a7,
        73,
        0x08f6_ac05_6bd3_7452,
        load_screen,
        &[0x2b_45b4, 0x2b_45d0, 0x2b_45e8],
    ),
    site(
        0x2b_45f0,
        77,
        0x4ced_4e89_4d98_be3c,
        construct,
        &[0x2b_460d, 0x2b_461b, 0x2b_4635],
    ),
    site(
        0x2b_46a6,
        62,
        0x70e4_45e2_2812_9ed1,
        load_screen,
        &[0x2b_46b2, 0x2b_46ce, 0x2b_46dd],
    ),
    site(
        0x2b_46e4,
        69,
        0x249c_895c_9357_af77,
        load_screen,
        &[0x2b_46f0, 0x2b_470c, 0x2b_4722],
    ),
    site(
        0x2b_475b,
        40,
        0x564c_7b0b_4de8_3ed5,
        post_initialize,
        &[0x2b_477b],
    ),
    site(
        0x2b_47a7,
        62,
        0xf91d_ba58_3b1b_8dd1,
        load_screen,
        &[0x2b_47b3, 0x2b_47cf, 0x2b_47de],
    ),
    site(
        0x2b_47e5,
        69,
        0xf1ca_ea9c_cedb_65d1,
        load_screen,
        &[0x2b_47f1, 0x2b_480d, 0x2b_4823],
    ),
    site(
        0x2b_485f,
        39,
        0x7ab3_8a48_b625_110f,
        post_initialize,
        &[0x2b_487e],
    ),
    site(
        0x2b_b29f,
        60,
        0x0612_a354_a9a6_4edc,
        construct_squad_list,
        &[0x2b_b2bd, 0x2b_b2cb],
    ),
    site(
        0x2b_b2db,
        66,
        0x40b4_eb92_fa8b_7376,
        load_screen,
        &[0x2b_b2e7, 0x2b_b30b, 0x2b_b316],
    ),
    site(
        0x2b_b31d,
        66,
        0x1761_597b_2e11_5f34,
        load_screen,
        &[0x2b_b329, 0x2b_b349, 0x2b_b358],
    ),
    site(0x2b_b35f, 20, 0x961c_429c_47ec_a687, choose_handler, &[]),
    site(0x2b_b373, 17, 0xfcdf_6f2f_6555_2a24, commit_choice, &[]),
    site(
        0x2b_b3a2,
        54,
        0x328f_c187_9a79_e4c3,
        destroy_list,
        &[0x00_2bb3b9, 0x00_2bb3d1, 0x00_2bb3d6],
    ),
    site(
        0x2b_b3d8,
        21,
        0x526c_0587_eabd_b948,
        destroy_screen,
        &[0x00_2bb3e6, 0x00_2bb3eb],
    ),
    site(
        0x2b_b3ed,
        69,
        0xd953_fbb3_94f0_052d,
        load_screen,
        &[0x2b_b3f9, 0x2b_b415, 0x2b_b42b],
    ),
    site(
        0x2b_b432,
        69,
        0xd43a_3851_5bb7_2681,
        load_screen,
        &[0x2b_b43e, 0x2b_b45a, 0x2b_b470],
    ),
    site(0x2b_b4a9, 20, 0xfa47_fd42_a089_2e25, choose_handler, &[]),
    site(
        0x2b_b7dd,
        36,
        0xbf86_13bf_2280_08a6,
        squad_event,
        &[0x2b_b7f4, 0x2b_b7fc],
    ),
    site(
        0x2b_b8ac,
        51,
        0xebee_51f5_f39a_9872,
        bind_handler,
        &[0x2b_b8d7, 0x2b_b8dd],
    ),
    site(
        0x2b_b8df,
        51,
        0x7985_490b_57e8_24e8,
        bind_handler,
        &[0x2b_b90a, 0x2b_b910],
    ),
    site(
        0x2b_b912,
        51,
        0xcedb_134d_c746_afbb,
        bind_handler,
        &[0x2b_b93d, 0x2b_b943],
    ),
    site(
        0x2b_b945,
        51,
        0x3090_b168_1295_7c15,
        bind_handler,
        &[0x2b_b970, 0x2b_b976],
    ),
    site(
        0x2b_b978,
        86,
        0x3167_71b6_072b_55e6,
        announce_difficulty,
        &[0x2b_b97d, 0x2b_b9cb],
    ),
    site(
        0x2b_b9ce,
        51,
        0x9a13_905b_d62c_8e82,
        bind_handler,
        &[0x2b_b9f9, 0x2b_b9ff],
    ),
    site(
        0x2b_ba01,
        101,
        0x3f72_2478_7c04_7ccd,
        change_to_coop,
        &[
            0x2b_ba28, 0x2b_ba2f, 0x2b_ba35, 0x2b_ba3d, 0x2b_ba45, 0x2b_ba50, 0x2b_ba5a, 0x2b_ba61,
        ],
    ),
    site(
        0x2b_ba66,
        38,
        0x2cf9_e7d0_3616_3571,
        change_to_custom_game,
        &[0x2b_ba6b, 0x2b_ba72, 0x2b_ba77, 0x2b_ba82, 0x2b_ba89],
    ),
    site(
        0x2b_baad,
        30,
        0x4184_10a8_960d_fa41,
        focused_action,
        &[0x2b_bab5, 0x2b_babd],
    ),
    site(
        0x2b_bacb,
        60,
        0xc62f_d645_7242_42cc,
        load_screen,
        &[0x2b_bad7, 0x2b_baf1, 0x2b_bb00],
    ),
    site(
        0x2b_bb07,
        51,
        0x748d_75e2_df02_b807,
        construct_squad,
        &[0x2b_bb1e, 0x2b_bb33],
    ),
    site(
        0x2b_bb58,
        21,
        0xcf45_ebd1_4406_3204,
        destroy_screen,
        &[0x00_2bbb66, 0x00_2bbb6b],
    ),
    site(
        0x2b_bb6d,
        137,
        0xe72b_fa37_d914_b7ac,
        initialize_squad,
        &[
            0x2b_bb80, 0x2b_bbb3, 0x2b_bbbb, 0x2b_bbc2, 0x2b_bbcf, 0x2b_bbda, 0x2b_bbef,
        ],
    ),
    site(
        0x2b_bed0,
        54,
        0x300c_7f57_d640_325e,
        setup_event,
        &[0x2b_bee8, 0x2b_bef5, 0x2b_bf01],
    ),
    site(
        0x2b_bf06,
        60,
        0x2b52_3cd5_551f_9cf2,
        load_playlist_selection,
        &[0x2b_bf38, 0x2b_bf3e],
    ),
    site(0x2c_7a9b, 4, 0x23cb_3cdd_874a_50c6, twelve, &[]),
    site(0x2c_7a9f, 20, 0xe68e_1511_0011_bf00, choose_handler, &[]),
    site(0x2c_7ab3, 20, 0x4cd1_7923_8875_4632, choose_handler, &[]),
    site(
        0x2c_7ac7,
        98,
        0x54b0_19ba_084b_5303,
        construct_list,
        &[0x00_2c7ad2, 0x00_2c7af0],
    ),
    site(
        0x2c_7b47,
        54,
        0x613c_e766_ef99_0300,
        destroy_list,
        &[0x00_2c7b5e, 0x00_2c7b76, 0x00_2c7b7b],
    ),
    site(
        0x2c_7b7d,
        217,
        0x7abd_cfff_9838_120c,
        populate_options,
        &[
            0x2c_7b8c, 0x2c_7baf, 0x2c_7bb7, 0x2c_7bd7, 0x2c_7c1d, 0x2c_7c2e, 0x2c_7c36, 0x2c_7c3e,
        ],
    ),
    site(
        0x2c_7c56,
        304,
        0x4d45_86fb_502d_8eb0,
        describe_row,
        &[
            0x2c_7c7c, 0x2c_7c8b, 0x2c_7c9a, 0x2c_7cd8, 0x2c_7ce0, 0x2c_7cee, 0x2c_7d1f, 0x2c_7d41,
            0x2c_7d4c, 0x2c_7d69, 0x2c_7d71, 0x2c_7d7f,
        ],
    ),
    site(
        0x2c_7d86,
        61,
        0x5df0_e6c1_ca2a_c184,
        activate_row,
        &[0x2c_7d98, 0x2c_7dbe],
    ),
    site(
        0x2c_7dc3,
        76,
        0x62f9_c176_0a3b_5e2a,
        load_screen,
        &[0x2c_7dcf, 0x2c_7deb, 0x2c_7e08],
    ),
    site(
        0x2c_7e0f,
        76,
        0x8423_ceaa_f0ec_78a5,
        load_screen,
        &[0x2c_7e1b, 0x2c_7e37, 0x2c_7e54],
    ),
    site(
        0x2c_7eab,
        21,
        0x4ee3_80fb_0b34_ddf3,
        destroy_screen,
        &[0x00_2c7eb9, 0x00_2c7ebe],
    ),
    site(
        0x2c_7ec0,
        93,
        0x1bc5_243a_ec73_371d,
        variant_event,
        &[0x2c_7f09, 0x2c_7f0f, 0x2c_7f17],
    ),
    site(
        0x2c_7f1d,
        98,
        0x2999_6319_d0b3_05f9,
        construct_list,
        &[0x00_2c7f28, 0x00_2c7f46],
    ),
    site(
        0x2c_7f7f,
        188,
        0x2c9a_7d95_8052_858e,
        populate_choices,
        &[
            0x2c_7f8e, 0x2c_7fae, 0x2c_7fb6, 0x2c_7fd4, 0x2c_8001, 0x2c_8013, 0x2c_801b, 0x2c_8023,
        ],
    ),
    site(
        0x2c_803b,
        139,
        0xaa21_aca4_d3b7_7b1c,
        describe_choice,
        &[0x2c_805c, 0x2c_806c, 0x2c_80aa, 0x2c_80b1, 0x2c_80bf],
    ),
    site(
        0x2c_80c6,
        147,
        0x4bd2_26ef_32e9_23f8,
        select_current,
        &[0x2c_80f6, 0x2c_811c, 0x2c_8145, 0x2c_8155],
    ),
    site(
        0x2c_8159,
        249,
        0x11d5_d9a0_2639_bcbd,
        apply_choice,
        &[
            0x2c_8177, 0x2c_81b0, 0x2c_81df, 0x2c_81ee, 0x2c_823b, 0x2c_8244, 0x2c_824b,
        ],
    ),
    site(
        0x2c_8287,
        194,
        0x5df2_2c98_92d8_6ccb,
        refresh,
        &[
            0x2c_82a0, 0x2c_82af, 0x2c_82bd, 0x2c_82e6, 0x2c_82ee, 0x2c_82fc, 0x2c_831c, 0x2c_8324,
            0x2c_8332, 0x2c_833d, 0x2c_8344,
        ],
    ),
    site(0x2c_8349, 25, 0x67ce_9971_c8e0_a2db, set_mode, &[0x2c_835e]),
    site(
        0x2c_8362,
        66,
        0x2d41_3bd6_148d_21f5,
        load_option_list,
        &[0x2c_836e, 0x2c_838b, 0x2c_839d],
    ),
    site(
        0x2c_83a4,
        66,
        0x8fb8_3649_81f4_cad5,
        load_option_list,
        &[0x2c_83b0, 0x2c_83cd, 0x2c_83df],
    ),
    site(
        0x2c_83e6,
        142,
        0x1e24_eb34_16ae_7422,
        open_category,
        &[0x2c_8463, 0x2c_8469],
    ),
    site(
        0x2c_8474,
        68,
        0x769f_8dfe_6bf4_609f,
        open_option_list,
        &[0x2c_84a5, 0x2c_84ab],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // Constructors, screen loaders and callbacks passed as data.
    CALLEES.into_iter().map(|(target, _)| target).chain([
        0x14_750b, 0x23_0c8d, 0x23_0d6b, 0x23_25fb, 0x24_abae, 0x2b_136d, 0x2b_1b85,
    ])
}

/// Every fixed callee outside this module and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 61] = [
    (0x6_49c0, 0),
    (0x14_7f6d, 0),
    (0x14_80ff, 0),
    (0x14_9f49, 16),
    (0x16_b790, 0),
    (0x16_b840, 0),
    (0x16_bae0, 0),
    (0x19_99b3, 0),
    (0x19_a728, 4),
    (0x1a_0180, 4),
    (0x1a_47fd, 4),
    (0x1a_480d, 8),
    (0x22_e315, 0),
    (0x22_e957, 4),
    (0x22_edb8, 12),
    (0x22_eeee, 0),
    (0x22_f4cd, 0),
    (0x22_f5ca, 16),
    (0x22_f672, 0),
    (0x22_f8df, 0),
    (0x23_00ea, 4),
    (0x23_0154, 0),
    (0x23_0451, 20),
    (0x23_69b3, 4),
    (0x23_6a3a, 4),
    (0x23_6aa9, 4),
    (0x23_73be, 0),
    (0x23_74f0, 0),
    (0x24_bb60, 0),
    (0x24_c024, 4),
    (0x24_c515, 4),
    (0x24_c591, 4),
    (0x25_3b1a, 4),
    (0x2b_2327, 0),
    (0x2b_441a, 12),
    (0x2b_4508, 12),
    (0x2b_4729, 12),
    (0x2b_482a, 12),
    (0x2b_b477, 12),
    (0x2b_b4d2, 4),
    (0x2b_ba8c, 4),
    (0x2c_602e, 4),
    (0x2c_647d, 4),
    (0x2c_7e5b, 12),
    (0x2c_8252, 12),
    (0x12_1100, 0),
    (0x14_8d42, 0),
    (0x19_9a03, 4),
    (0x19_9a57, 0),
    (0x19_a76d, 0),
    (0x19_a864, 0),
    (0x19_b527, 24),
    (0x24_c447, 0),
    (0x2c_9928, 4),
    (0x2_0670, 16),
    (0x3_18d0, 16),
    (0x14_73d0, 0),
    (0x14_74e8, 0),
    (0x22_f092, 0),
    (0x24_bb00, 4),
    (0x2b_783c, 0),
];

const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const GET_CHILD: u32 = 0x22_edb8;
const FORMAT_STRING: u32 = 0x1a_0180;
const BIND_HANDLER: u32 = 0x14_9f49;
const PROFILE_VARIANT: u32 = 0x6_49c0;
const EDITED_VARIANT: u32 = 0x54_e4a0;
/// The variant the screens edit, in dwords.
const VARIANT_DWORDS: u32 = 0x4c;

/// A screen's load request handler.
struct Loader {
    entry: u32,
    size: u32,
    constructor: u32,
    /// The request stays in ESI and reaches EBX only for the show call.
    keeps_request: bool,
    /// EDI is zeroed before the allocation is compared with it.
    zeroes_first: bool,
    /// The constructor takes the allocation in EAX, not EDI.
    passes_eax: bool,
    /// Arguments the constructor takes after the request's three.
    lead: &'static [u32],
    /// Fields set after `+0x6c`: offset, value and whether it is a byte.
    writes: &'static [(u32, u32, bool)],
}

const fn loader(entry: u32, size: u32, constructor: u32) -> Loader {
    Loader {
        entry,
        size,
        constructor,
        keeps_request: false,
        zeroes_first: false,
        passes_eax: false,
        lead: &[],
        writes: &[],
    }
}

impl Loader {
    const fn keeping_request(mut self) -> Self {
        self.keeps_request = true;
        self
    }

    const fn zeroing_first(mut self) -> Self {
        self.zeroes_first = true;
        self
    }

    const fn passing_eax(mut self) -> Self {
        self.passes_eax = true;
        self
    }

    const fn leading(mut self, lead: &'static [u32]) -> Self {
        self.lead = lead;
        self
    }

    const fn writing(mut self, writes: &'static [(u32, u32, bool)]) -> Self {
        self.writes = writes;
        self
    }
}

static LOADERS: [Loader; 19] = [
    loader(0x2b_b2db, 0xdbc, 0x2b_b29f)
        .zeroing_first()
        .leading(&[0, 0xce]),
    loader(0x2b_b3ed, 0x8b8, 0x2b_b477).writing(&[(0x8b4, 0, true)]),
    loader(0x2b_b432, 0x8b8, 0x2b_b477).writing(&[(0x8b4, 1, true)]),
    loader(0x2b_bacb, 0xa30, 0x2b_bb07).passing_eax(),
    loader(0x2b_4274, 0x8bc, 0x2b_42ff).keeping_request(),
    loader(0x2b_42b6, 0x8bc, 0x2b_42ff)
        .keeping_request()
        .writing(&[(0x89c, 1, true)]),
    loader(0x2b_4397, 0x8b8, 0x2b_441a),
    loader(0x2b_43d5, 0x8b8, 0x2b_441a).writing(&[(0x89c, 1, true)]),
    loader(0x2b_4485, 0x7b8, 0x2b_4508),
    loader(0x2b_44c3, 0x7b8, 0x2b_4508).writing(&[(0x79c, 1, true)]),
    loader(0x2b_4565, 0x8bc, 0x2b_45f0).keeping_request(),
    loader(0x2b_45a7, 0x8bc, 0x2b_45f0)
        .keeping_request()
        .writing(&[(0x89c, 1, true)]),
    loader(0x2b_46a6, 0x7b8, 0x2b_4729),
    loader(0x2b_46e4, 0x7b8, 0x2b_4729).writing(&[(0x79c, 1, true)]),
    loader(0x2b_47a7, 0x7b8, 0x2b_482a),
    loader(0x2b_47e5, 0x7b8, 0x2b_482a).writing(&[(0x79c, 1, true)]),
    loader(0x2b_b31d, 0xdbc, 0x2b_b29f).leading(&[1, 0x11]),
    loader(0x2c_7dc3, 0xcc0, 0x2c_7e5b).writing(&[(0x70, 0xdd, false), (0xcbc, 0, true)]),
    loader(0x2c_7e0f, 0xcc0, 0x2c_7e5b).writing(&[(0x70, 0xde, false), (0xcbc, 1, true)]),
];

fn load_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let entry = at.site.entry;
    let l = LOADERS
        .iter()
        .find(|l| l.entry == entry)
        .expect("a loader site");
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            if l.keeps_request {
                push(cpu, mem, cpu.esi)?;
            }
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, l.size)?;
            at.call(cpu, mem, ALLOCATE, 1)
        }
        1 => {
            if !l.zeroes_first {
                logic(cpu, cpu.eax);
            }
            let request = stack(cpu, mem, if l.keeps_request { 0x10 } else { 0xc })?;
            if l.keeps_request {
                cpu.esi = request;
            } else {
                cpu.ebx = request;
            }
            if l.zeroes_first {
                cpu.edi = logic(cpu, 0);
                cmp(cpu, cpu.eax, 0);
            }
            if cpu.eax == 0 {
                if !l.zeroes_first {
                    cpu.edi = logic(cpu, 0);
                }
                return show(at, l, cpu, mem);
            }
            cpu.ecx = logic(cpu, 0);
            cpu.ecx = read_word(mem, request.wrapping_add(2))?.into();
            for &value in l.lead {
                push(cpu, mem, value)?;
            }
            if l.keeps_request {
                cpu.ebx = cpu.eax;
            } else if !l.passes_eax {
                cpu.edi = cpu.eax;
            }
            push(cpu, mem, cpu.ecx)?;
            for offset in [8, 4] {
                let value = mem.u32(request.wrapping_add(offset))?;
                push(cpu, mem, value)?;
            }
            at.call(cpu, mem, l.constructor, 2)
        }
        2 => {
            cpu.edi = cpu.eax;
            show(at, l, cpu, mem)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            if l.keeps_request {
                cpu.esi = pop(cpu, mem)?;
            }
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn show(at: At, l: &Loader, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if l.keeps_request {
        cpu.ebx = cpu.esi;
    }
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    for &(offset, value, byte) in l.writes {
        let to = cpu.edi.wrapping_add(offset);
        if byte {
            mem.set_u8(to, value as u8)?;
        } else {
            mem.set_u32(to, value)?;
        }
    }
    at.call(cpu, mem, SHOW_SCREEN, 3)
}

/// The two controller settings screens' constructors, on the screen in EBX.
fn construct(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (id, vtable, fields, sound) = if at.site.entry == 0x2b_42ff {
        (0x29, 0x45_b628, 0x2c_602e, 0xeb)
    } else {
        (0x28, 0x45_b840, 0x2c_647d, 0xea)
    };
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ebx.wrapping_add(0x614);
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, local(cpu, 0x10))?;
            cpu.eax = cpu.ebx;
            push_memory(cpu, mem, local(cpu, 0xc))?;
            push_memory(cpu, mem, local(cpu, 8))?;
            push(cpu, mem, id)?;
            at.call(cpu, mem, 0x23_0451, 1)
        }
        1 => {
            push_memory(cpu, mem, local(cpu, 0x10))?;
            mem.set_u32(cpu.ebx, vtable)?;
            at.call(cpu, mem, fields, 2)
        }
        step => {
            if step == 2 {
                mem.set_u32(cpu.ebx.wrapping_add(0x8b8), u32::MAX)?;
                logic(cpu, u32::MAX);
                let kind = mem.u32(local(cpu, 0xc))?;
                cmp(cpu, kind, 4);
                if kind != 4 {
                    push(cpu, mem, cpu.edi)?;
                    cpu.edi = sound;
                    cpu.esi = cpu.ebx;
                    return at.call(cpu, mem, 0x23_0154, 3);
                }
            } else {
                cpu.edi = pop(cpu, mem)?;
            }
            cpu.eax = cpu.ebx;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

/// Selects the controller screens' current list row and runs the base
/// initializer.
fn post_initialize(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        cpu.ecx = cpu.esi;
        cpu.esi = pop(cpu, mem)?;
        return Ok(TransferAbi::jump(0x22_f672));
    }
    let row = match at.site.entry {
        0x2b_434c => {
            cpu.eax = mem.u8(0x54_e6d9)?.into();
            enter(cpu, mem)?;
            cpu.ecx = logic(cpu, 0);
            cmp(cpu, cpu.eax, 0);
            let mut row = 0;
            if cpu.eax != 0 {
                for choice in 1..=3 {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        row = choice;
                        break;
                    }
                }
            }
            row
        }
        0x2b_444c => {
            let choice = mem.u8(0x54_e6da)?;
            cpu.eax = set_low(cpu.eax, choice);
            cmp8(cpu, choice.into(), 1);
            enter(cpu, mem)?;
            if choice < 1 {
                cpu.eax = logic(cpu, 0);
                cpu.eax = inc(cpu, cpu.eax);
            } else {
                cmp8(cpu, choice.into(), 10);
                if choice <= 10 {
                    cpu.eax = set_word(cpu.eax, choice.into());
                } else {
                    push(cpu, mem, 10)?;
                    cpu.eax = pop(cpu, mem)?;
                }
            }
            cpu.eax = dec(cpu, cpu.eax);
            cpu.eax
        }
        0x2b_453a => {
            let clear = mem.u8(0x54_e6d4)? & 1 == 0;
            logic8(cpu, u32::from(!clear));
            enter(cpu, mem)?;
            u32::from(clear)
        }
        entry => {
            // `+0x475b` shows bit 3 inverted; `+0x485f` shows bit 1.
            let inverted = entry == 0x2b_475b;
            cpu.eax = mem.u32(0x54_e6d4)? >> if inverted { 3 } else { 1 };
            enter(cpu, mem)?;
            logic8(cpu, cpu.eax & 1);
            (cpu.eax & 1) ^ u32::from(inverted)
        }
    };
    if at.site.entry != 0x2b_444c {
        cpu.eax = cpu.esi.wrapping_add(0x614);
    }
    push(cpu, mem, row)?;
    if at.site.entry == 0x2b_444c {
        cpu.eax = cpu.esi.wrapping_add(0x614);
    }
    at.call(cpu, mem, 0x24_c591, 1)
}

/// `push esi; mov esi, ecx`.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    enter_with(cpu, mem, cpu.ecx)
}

/// `push esi; mov esi, source`.
fn enter_with(cpu: &mut CpuAbi, mem: &mut Guest, source: u32) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = source;

    Ok(())
}

/// Returns one of two handlers by a flag byte on the screen.
fn choose_handler(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (flag, set, clear) = match at.site.entry {
        0x2b_b35f => (0xdb8, 0x2b_b31d, 0x2b_b2db),
        0x2b_b4a9 => (0x8b4, 0x2b_b432, 0x2b_b3ed),
        0x2c_7a9f => (0xcbc, 0x2c_7e0f, 0x2c_7dc3),
        _ => (0x9bc, 0x2c_83a4, 0x2c_8362),
    };
    let value = mem.u8(cpu.ecx.wrapping_add(flag))?;
    cmp8(cpu, value.into(), 0);
    cpu.eax = if value != 0 { set } else { clear };
    mem.ret(cpu, 0)
}

fn commit_choice(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, mem.u8(cpu.ecx.wrapping_add(0xdb8))?);
    mem.set_u8(cpu.ecx.wrapping_add(0xd9c), cpu.eax as u8)?;
    Ok(TransferAbi::jump(0x22_f672))
}

fn squad_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            let kind = mem.u32(cpu.esi)?;
            cmp(cpu, kind, 6);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if kind != 6 {
                return forward_event(at, cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.esp.wrapping_add(0x10);
            at.call(cpu, mem, 0x2b_ba8c, 1)
        }
        1 => forward_event(at, cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn forward_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edi;
    at.call(cpu, mem, 0x24_c024, 2)
}

/// Binds one handler for the controller whose request is at `[EAX]` and
/// calls the binder's callback with the block.
fn bind_handler(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            let handler = match at.site.entry {
                0x2b_b8ac => 0x2b_b2db,
                0x2b_b8df => 0x2b_1b85,
                0x2b_b912 => 0x2b_136d,
                0x2b_b945 => 0x2b_b432,
                _ => 0x23_25fb,
            };
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            cpu.eax = mem.u32(cpu.eax)?;
            mem.set_u32(local(cpu, -0x14), 0)?;
            logic(cpu, 0);
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, handler)?;
            cpu.edx = inc(cpu, cpu.edx);
            cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
            push(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            push(cpu, mem, cpu.edx)?;
            cpu.edx = logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            at.call(cpu, mem, BIND_HANDLER, 1)
        }
        1 => call_binder(at, cpu, mem, 2),
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// `mov eax, ecx; push eax; call [ebp - 4]`.
fn call_binder(at: At, cpu: &mut CpuAbi, mem: &mut Guest, step: usize) -> Outcome {
    cpu.eax = cpu.ecx;
    push(cpu, mem, cpu.eax)?;
    let target = mem.u32(local(cpu, -4))?;
    at.call(cpu, mem, target, step)
}

/// Steps EAX down the difficulty ladder to its label.
fn difficulty_label(cpu: &mut CpuAbi) -> Option<u32> {
    for label in [0x16, 0x17, 0x18, 0x19] {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            return Some(label);
        }
    }
    cmp(cpu, cpu.eax, 3);
    cpu.eax = cpu.eax.wrapping_sub(3);
    if cpu.eax == 0 {
        return Some(0x1c);
    }
    for label in [0x1d, 0x1e] {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            return Some(label);
        }
    }
    None
}

/// Shows `label` for the controller in the request whose slot is at `slot`.
fn post_label(
    at: At,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    label: u32,
    slot: u32,
    step: usize,
) -> Outcome {
    push(cpu, mem, label)?;
    cpu.ecx = mem.u32(slot)?;
    cpu.ecx = mem.u32(cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.edx = logic(cpu, 0);
    cpu.edx = inc(cpu, cpu.edx);
    cpu.eax = pop(cpu, mem)?;
    cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
    for value in [cpu.edx, 4, 3, cpu.eax] {
        push(cpu, mem, value)?;
    }
    at.call(cpu, mem, 0x2c_83e6, step)
}

fn announce_difficulty(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, PROFILE_VARIANT, 1),
        1 => {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
            if let Some(label) = difficulty_label(cpu) {
                let slot = cpu.esp.wrapping_add(4);
                return post_label(at, cpu, mem, label, slot, 2);
            }
            mem.ret(cpu, 4)
        }
        _ => mem.ret(cpu, 4),
    }
}

fn construct_squad(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            cpu.edi = cpu.eax;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, 0x17)?;
            at.call(cpu, mem, 0x22_f5ca, 1)
        }
        1 => {
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            cpu.esi = cpu.edi.wrapping_add(0x610);
            mem.set_u32(cpu.edi, 0x45_c518)?;
            at.call(cpu, mem, 0x2b_b4d2, 2)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

fn initialize_squad(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x6c);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x14_80ff, 1)
        }
        1 => {
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, 0x14)?;
            for offset in [-0x6c, -0x64, -0x60] {
                mem.set_u32(local(cpu, offset), cpu.eax)?;
            }
            cpu.esi = cpu.ebx.wrapping_add(0x610);
            mem.set_u32(local(cpu, -0x58), cpu.eax)?;
            cpu.ecx = pop(cpu, mem)?;
            mem.set_u32(local(cpu, -0x68), 1)?;
            mem.set_u32(local(cpu, -0x5c), cpu.esi)?;
            cpu.edi = local(cpu, -0x54);
            rep_stosd(cpu, mem)?;
            cpu.eax = local(cpu, -0x6c);
            cpu.ecx = cpu.ebx;
            at.call(cpu, mem, 0x22_f8df, 2)
        }
        2 => {
            cpu.eax = mem.u32(cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            let target = mem.u32(cpu.eax.wrapping_add(0x1c))?;
            at.call(cpu, mem, target, 3)
        }
        3 => {
            cpu.ecx = cpu.ebx;
            at.call(cpu, mem, 0x22_e315, 4)
        }
        4 => {
            for value in [0, 1, 6] {
                push(cpu, mem, value)?;
            }
            cpu.ecx = cpu.ebx;
            at.call(cpu, mem, GET_CHILD, 5)
        }
        step => {
            if step == 5 {
                cpu.edi = cpu.eax;
                if logic(cpu, cpu.edi) != 0 {
                    return at.call(cpu, mem, 0x19_99b3, 6);
                }
            } else if step == 6 {
                let text = if zero8(cpu, cpu.eax) {
                    0x0a00_05f8
                } else {
                    0x0b00_05f9
                };
                push(cpu, mem, text)?;
                return at.call(cpu, mem, 0x25_3b1a, 7);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// The squad settings list's constructor, on the screen in EDI.
fn construct_squad_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(0x614);
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, local(cpu, 0x10))?;
            cpu.eax = cpu.edi;
            for offset in [0xc, 8, 0x14] {
                push_memory(cpu, mem, local(cpu, offset))?;
            }
            at.call(cpu, mem, 0x23_0451, 1)
        }
        1 => {
            push_memory(cpu, mem, local(cpu, 0x10))?;
            mem.set_u32(cpu.edi, 0x45_c650)?;
            at.call(cpu, mem, 0x2c_9928, 2)
        }
        _ => {
            cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, 0x18))?);
            mem.set_u8(cpu.edi.wrapping_add(0xdb8), cpu.eax as u8)?;
            cpu.eax = cpu.edi;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            mem.ret(cpu, 0x14)
        }
    }
}

fn change_to_coop(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = logic(cpu, 0);
            let online = mem.u8(0x54_d5a0)?;
            cmp8(cpu, online.into(), cpu.ebx);
            if online == 0 {
                return at.call(cpu, mem, 0x19_9a57, 2);
            }
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            cpu.edx = inc(cpu, cpu.edx);
            push(cpu, mem, cpu.ebx)?;
            cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
            for value in [cpu.edx, 4, 0x32, 1] {
                push(cpu, mem, value)?;
            }
            at.call(cpu, mem, 0x19_b527, 1)
        }
        2 => {
            push(cpu, mem, cpu.ebx)?;
            at.call(cpu, mem, 0x19_9a03, 3)
        }
        3 => {
            cpu.eax = local(cpu, -4);
            at.call(cpu, mem, 0x12_1100, 4)
        }
        4 => {
            cpu.eax = mem.u32(local(cpu, -4))?;
            at.call(cpu, mem, 0x14_8d42, 5)
        }
        5 => {
            mem.set_u8(0x54_e7cc, cpu.ebx as u8)?;
            at.call(cpu, mem, 0x19_a76d, 6)
        }
        6 => {
            cpu.edx = mem.u32(local(cpu, 8))?;
            push(cpu, mem, 3)?;
            at.call(cpu, mem, 0x22_eeee, 7)
        }
        7 => {
            cpu.ecx = cpu.eax;
            at.call(cpu, mem, 0x22_e957, 8)
        }
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn change_to_custom_game(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, 0x19_9a57, 1),
        1 => {
            push(cpu, mem, 2)?;
            at.call(cpu, mem, 0x19_9a03, 2)
        }
        2 => at.call(cpu, mem, 0x19_a864, 3),
        3 => {
            cpu.edx = stack(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            at.call(cpu, mem, 0x22_eeee, 4)
        }
        4 => {
            cpu.ecx = cpu.eax;
            at.call(cpu, mem, 0x22_e957, 5)
        }
        _ => mem.ret(cpu, 4),
    }
}

/// EAX the list: the focused row's action, or -1.
fn focused_action(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            enter_with(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x24_c447, 1)
        }
        1 => {
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bae0, 2)
        }
        _ => {
            logic(cpu, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = if cpu.eax != 0 {
                read_word(mem, cpu.eax.wrapping_add(2))? as i16 as u32
            } else {
                logic(cpu, u32::MAX)
            };
            mem.ret(cpu, 0)
        }
    }
}

/// X on co-op Game Setup changes the difficulty.
fn setup_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            let kind = mem.u32(cpu.esi)?;
            cmp(cpu, kind, 5);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if kind == 5 {
                let button = mem.u32(cpu.esi.wrapping_add(8))?;
                cmp(cpu, button, 2);
                if button == 2 {
                    return at.call(cpu, mem, 0x19_99b3, 1);
                }
            }
            leave_event(at, cpu, mem)
        }
        1 => {
            if !zero8(cpu, cpu.eax) {
                return leave_event(at, cpu, mem);
            }
            cpu.eax = cpu.esp.wrapping_add(0xc);
            at.call(cpu, mem, 0x2b_b9ce, 2)
        }
        step => {
            if step == 2 {
                cpu.eax = set_low(cpu.eax, 1);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn leave_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edi;
    at.call(cpu, mem, 0x23_00ea, 3)
}

/// Loads the playlist selection for co-op or for one player.
fn load_playlist_selection(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            mem.set_u32(local(cpu, -0x14), 0)?;
            logic(cpu, 0);
            let coop = mem.u8(local(cpu, 8))?;
            cmp8(cpu, coop.into(), 0);
            cpu.eax = if coop != 0 { 0x23_0c8d } else { 0x23_0d6b };
            push(cpu, mem, cpu.eax)?;
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
            push(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            at.call(cpu, mem, BIND_HANDLER, 1)
        }
        1 => call_binder(at, cpu, mem, 2),
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// Opens a settings category's screen: the nine variant categories take the
/// option list's loader for them, any other page the plain one.
fn open_category(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x44);
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 8))?;
            for i in 0..9 {
                mem.set_u32(local(cpu, -0x44 + 4 * i), 0x16 + i as u32)?;
            }
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            cpu.ecx = 0x2c_7dc3;
            loop {
                let category = mem.u32(local(cpu, -0x44 + 4 * cpu.eax as i32))?;
                cmp(cpu, cpu.esi, category);
                if cpu.esi == category {
                    cpu.ecx = 0x2c_7e0f;
                    break;
                }
                cpu.eax = inc(cpu, cpu.eax);
                cmp(cpu, cpu.eax, 9);
                if cpu.eax >= 9 {
                    break;
                }
            }
            push(cpu, mem, cpu.ecx)?;
            push_memory(cpu, mem, local(cpu, 0x10))?;
            cpu.edx = logic(cpu, 0);
            push_memory(cpu, mem, local(cpu, 0xc))?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            push_memory(cpu, mem, local(cpu, 0x14))?;
            cpu.ecx = local(cpu, -0x20);
            at.call(cpu, mem, BIND_HANDLER, 1)
        }
        1 => call_binder(at, cpu, mem, 2),
        _ => {
            mem.set_u32(cpu.eax.wrapping_add(0xc9c), cpu.esi)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
    }
}

fn twelve(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 0xc)?;
    cpu.eax = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Starts the one placeholder row an empty list shows.
fn placeholder(at: At, cpu: &mut CpuAbi, mem: &mut Guest, name: u32) -> Outcome {
    push(cpu, mem, 8)?;
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, name)?;
    cpu.eax = inc(cpu, cpu.eax);
    at.call(cpu, mem, 0x1a_480d, 6)
}

/// Loads the row table into ECX and cuts the row handle in EAX to an index.
fn row_table(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    Ok(())
}

fn row_field(cpu: &CpuAbi) -> u32 {
    cpu.ecx
        .wrapping_add(cpu.eax.wrapping_mul(8))
        .wrapping_add(4)
}

/// Fills the list widget from the variant's two-column option table.
fn populate_options(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                push(cpu, mem, cpu.ebx)?;
                enter(cpu, mem)?;
                push_memory(cpu, mem, cpu.esi.wrapping_add(0x688))?;
                return at.call(cpu, mem, 0x23_6a3a, 1);
            }
            1 => {
                cpu.ebx = logic(cpu, 0);
                cmp(cpu, cpu.eax, 0);
                mem.set_u32(cpu.esi.wrapping_add(0x68c), cpu.eax)?;
                if cpu.eax != 0 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
                    cmp(cpu, cpu.eax, 0);
                    if cpu.eax as i32 > 0 {
                        push(cpu, mem, 8)?;
                        push(cpu, mem, 0x45_d21c)?;
                        return at.call(cpu, mem, 0x1a_480d, 2);
                    }
                }
                return placeholder(at, cpu, mem, 0x45_d1f8);
            }
            2 => {
                mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
                return at.call(cpu, mem, 0x16_b790, 3);
            }
            3 => {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
                let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
                cmp(cpu, count, 0);
                if count as i32 <= 0 {
                    return publish(at, cpu, mem, 0x690, 5);
                }
                push(cpu, mem, cpu.ebp)?;
                push(cpu, mem, cpu.edi)?;
                return next_option(at, cpu, mem);
            }
            4 => {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.edx = 0xffff;
                cpu.eax = logic(cpu, cpu.eax & cpu.edx);
                cpu.ecx = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
                cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.eax = logic(cpu, cpu.eax & cpu.edx);
                    cpu.edx = mem.u32(0x4e_3b44)?;
                    cpu.eax = shl_cl(cpu, cpu.eax, 4);
                    cpu.ebp = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
                }
                mem.set_u32(cpu.ecx.wrapping_add(4), cpu.ebp)?;
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
                cpu.ebx = inc(cpu, cpu.ebx);
                let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
                cmp(cpu, cpu.ebx, count);
                if (cpu.ebx as i32) < count as i32 {
                    return next_option(at, cpu, mem);
                }
                cpu.edi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                return publish(at, cpu, mem, 0x690, 5);
            }
            5 | 9 => {
                cpu.ecx = cpu.esi;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                return Ok(TransferAbi::jump(0x24_bb60));
            }
            6 => {
                mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
                return at.call(cpu, mem, 0x16_b790, 7);
            }
            7 => {
                cpu.edx = mem.u32(cpu.esi.wrapping_add(0x70))?;
                return at.call(cpu, mem, 0x16_b840, 8);
            }
            _ => {
                row_table(cpu, mem)?;
                mem.set_u32(row_field(cpu), cpu.ebx)?;
                at.step = 9;
            }
        }
    }
}

fn next_option(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x68c))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x70))?;
    cpu.edi = cpu.eax.wrapping_add(cpu.ebx.wrapping_mul(8));
    cpu.ebp = logic(cpu, 0);
    at.call(cpu, mem, 0x16_b840, 4)
}

/// Hands the list block at `[ESI + block]` to the screen.
fn publish(at: At, cpu: &mut CpuAbi, mem: &mut Guest, block: u32, step: usize) -> Outcome {
    cpu.edx = cpu.esi.wrapping_add(block);
    cpu.ecx = cpu.esi.wrapping_add(0x84);
    at.call(cpu, mem, 0x22_f4cd, step)
}

/// Fills the list widget from the variant's choice table.
fn populate_choices(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                push(cpu, mem, cpu.ebp)?;
                enter(cpu, mem)?;
                push_memory(cpu, mem, cpu.esi.wrapping_add(0x3a0))?;
                return at.call(cpu, mem, 0x23_69b3, 1);
            }
            1 => {
                cpu.ebp = logic(cpu, 0);
                cmp(cpu, cpu.eax, 0);
                mem.set_u32(cpu.esi.wrapping_add(0x3a4), cpu.eax)?;
                if cpu.eax != 0 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1c))?;
                    cmp(cpu, cpu.eax, 0);
                    if cpu.eax as i32 > 0 {
                        push(cpu, mem, cpu.ebx)?;
                        push(cpu, mem, 8)?;
                        push(cpu, mem, 0x45_d1d8)?;
                        return at.call(cpu, mem, 0x1a_480d, 2);
                    }
                }
                return placeholder(at, cpu, mem, 0x45_d1b0);
            }
            2 => {
                mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
                return at.call(cpu, mem, 0x16_b790, 3);
            }
            3 => {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
                cpu.ebx = logic(cpu, 0);
                let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
                cmp(cpu, count, 0);
                if count as i32 <= 0 {
                    return publish(at, cpu, mem, 0x388, 5);
                }
                push(cpu, mem, cpu.edi)?;
                return next_choice(at, cpu, mem);
            }
            4 => {
                row_table(cpu, mem)?;
                mem.set_u32(row_field(cpu), cpu.edi)?;
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
                cpu.ebx = inc(cpu, cpu.ebx);
                add_flags(cpu, cpu.ebp, 0xc);
                cpu.ebp = cpu.ebp.wrapping_add(0xc);
                let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
                cmp(cpu, cpu.ebx, count);
                if (cpu.ebx as i32) < count as i32 {
                    return next_choice(at, cpu, mem);
                }
                cpu.edi = pop(cpu, mem)?;
                return publish(at, cpu, mem, 0x388, 5);
            }
            5 => {
                cpu.ebx = pop(cpu, mem)?;
                at.step = 9;
            }
            6 => {
                mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
                return at.call(cpu, mem, 0x16_b790, 7);
            }
            7 => {
                cpu.edx = mem.u32(cpu.esi.wrapping_add(0x70))?;
                return at.call(cpu, mem, 0x16_b840, 8);
            }
            8 => {
                row_table(cpu, mem)?;
                mem.set_u32(row_field(cpu), cpu.ebp)?;
                at.step = 9;
            }
            _ => {
                cpu.ecx = cpu.esi;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                return Ok(TransferAbi::jump(0x24_bb60));
            }
        }
    }
}

fn next_choice(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x3a4))?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x20))?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x70))?;
    add_flags(cpu, cpu.edi, cpu.ebp);
    cpu.edi = cpu.edi.wrapping_add(cpu.ebp);
    at.call(cpu, mem, 0x16_b840, 4)
}

/// `call [vtable + 0x3c]` on the text widget at `[slot]`.
fn text_of(at: At, cpu: &mut CpuAbi, mem: &mut Guest, widget: u32, step: usize) -> Outcome {
    cpu.eax = mem.u32(widget)?;
    let target = mem.u32(cpu.eax.wrapping_add(0x3c))?;
    at.call(cpu, mem, target, step)
}

/// Sets the string at `[EBP + buffer]` on the text object in EAX.
fn set_text(at: At, cpu: &mut CpuAbi, mem: &mut Guest, buffer: i32, step: usize) -> Outcome {
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = local(cpu, buffer);
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = cpu.eax;
    let target = mem.u32(cpu.edx.wrapping_add(4))?;
    at.call(cpu, mem, target, step)
}

/// Copies the profile's variant over the buffer at `[EBP + slot]`.
fn copy_variant(cpu: &mut CpuAbi, mem: &mut Guest, slot: i32) -> Result<(), GuestFault> {
    cpu.edi = mem.u32(local(cpu, slot))?;
    push(cpu, mem, VARIANT_DWORDS)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.esi = cpu.eax;
    rep_movsd(cpu, mem)
}

/// Titles the two text widgets of a highlighted variant row.
fn describe_row(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x408);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(local(cpu, 8))?;
                cpu.eax = mem.u32(cpu.edi.wrapping_add(0x70))?;
                cmp(cpu, cpu.eax, u32::MAX);
                mem.set_u32(local(cpu, -8), cpu.ecx)?;
                if cpu.eax == u32::MAX {
                    return finish_row(cpu, mem);
                }
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x70))?;
                return at.call(cpu, mem, 0x16_bae0, 1);
            }
            1 => {
                cpu.esi = logic(cpu, 0);
                for value in [0, 0, 6] {
                    push(cpu, mem, value)?;
                }
                cpu.ecx = cpu.edi;
                cpu.ebx = cpu.eax;
                return at.call(cpu, mem, GET_CHILD, 2);
            }
            2 => {
                for value in [cpu.esi, 1, 6] {
                    push(cpu, mem, value)?;
                }
                cpu.ecx = cpu.edi;
                mem.set_u32(local(cpu, 8), cpu.eax)?;
                return at.call(cpu, mem, GET_CHILD, 3);
            }
            3 => {
                cmp(cpu, cpu.ebx, cpu.esi);
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                if cpu.ebx == cpu.esi {
                    at.step = 12;
                    continue;
                }
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
                cmp(cpu, cpu.eax, cpu.esi);
                if cpu.eax == cpu.esi {
                    at.step = 12;
                    continue;
                }
                let title = mem.u32(cpu.eax.wrapping_add(0xc))?;
                cmp(cpu, title, u32::MAX);
                if title == u32::MAX {
                    at.step = 12;
                    continue;
                }
                let widget = mem.u32(local(cpu, 8))?;
                cmp(cpu, widget, cpu.esi);
                if widget == cpu.esi {
                    at.step = 6;
                    continue;
                }
                mem.write(local(cpu, -0x208), (cpu.esi as u16).to_le_bytes())?;
                cpu.edi = mem.u32(cpu.eax.wrapping_add(0x10))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
                cpu.ecx = local(cpu, -0x208);
                push(cpu, mem, cpu.ecx)?;
                return at.call(cpu, mem, FORMAT_STRING, 4);
            }
            4 => {
                cpu.ecx = mem.u32(local(cpu, 8))?;
                return text_of(at, cpu, mem, cpu.ecx, 5);
            }
            5 => return set_text(at, cpu, mem, -0x208, 6),
            6 => {
                let widget = mem.u32(local(cpu, -4))?;
                cmp(cpu, widget, cpu.esi);
                if widget == cpu.esi {
                    at.step = 12;
                    continue;
                }
                cpu.eax = mem.u32(local(cpu, -8))?;
                let edited = mem.u8(cpu.eax.wrapping_add(0x6a8))?;
                cpu.eax = set_low(cpu.eax, edited);
                if zero8(cpu, cpu.eax) {
                    mem.set_u32(local(cpu, 8), EDITED_VARIANT)?;
                } else {
                    cpu.ecx = local(cpu, -0x138);
                    mem.set_u32(local(cpu, 8), cpu.ecx)?;
                }
                if !zero8(cpu, cpu.eax) {
                    return at.call(cpu, mem, PROFILE_VARIANT, 7);
                }
                return name_row(at, cpu, mem);
            }
            7 => {
                cmp(cpu, cpu.eax, cpu.esi);
                if cpu.eax == cpu.esi {
                    mem.set_u32(local(cpu, 8), cpu.esi)?;
                } else {
                    copy_variant(cpu, mem, 8)?;
                    cpu.esi = logic(cpu, 0);
                }
                return name_row(at, cpu, mem);
            }
            8 => {
                cpu.ebx = mem.u32(cpu.ebx.wrapping_add(4))?;
                push(cpu, mem, cpu.eax)?;
                cpu.edx = cpu.ebx;
                return at.call(cpu, mem, 0x23_6aa9, 9);
            }
            9 => {
                cmp(cpu, cpu.eax, cpu.esi);
                mem.write(local(cpu, -0x408), (cpu.esi as u16).to_le_bytes())?;
                if cpu.eax == cpu.esi {
                    at.step = 10;
                    continue;
                }
                cpu.edi = mem.u32(cpu.eax.wrapping_add(8))?;
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(0xc))?;
                cpu.ecx = local(cpu, -0x408);
                push(cpu, mem, cpu.ecx)?;
                return at.call(cpu, mem, FORMAT_STRING, 10);
            }
            10 => {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                return text_of(at, cpu, mem, cpu.ecx, 11);
            }
            11 => return set_text(at, cpu, mem, -0x408, 12),
            _ => {
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                return finish_row(cpu, mem);
            }
        }
    }
}

/// `0x2c7d34`: looks up the name of the variant at `[EBP + 8]`.
fn name_row(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.edi = mem.u32(local(cpu, 8))?;
    at.call(cpu, mem, 0x23_74f0, 8)
}

fn finish_row(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn activate_row(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            cpu.eax = stack(cpu, mem, 8)?;
            cpu.eax = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bae0, 1)
        }
        1 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                if logic(cpu, cpu.eax) != 0 {
                    cpu.ecx = logic(cpu, 0);
                    cpu.ecx = mem.u8(cpu.edi.wrapping_add(0x6a8))?.into();
                    push(cpu, mem, cpu.ecx)?;
                    cpu.ecx = logic(cpu, 0);
                    cpu.ecx = read_word(mem, cpu.edi.wrapping_add(8))?.into();
                    push(cpu, mem, cpu.ecx)?;
                    push(cpu, mem, 4)?;
                    push(cpu, mem, 3)?;
                    push_memory(cpu, mem, cpu.eax)?;
                    return at.call(cpu, mem, 0x2c_8474, 2);
                }
            }
            end_activate_row(cpu, mem)
        }
        _ => end_activate_row(cpu, mem),
    }
}

fn end_activate_row(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn variant_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 8))?;
            let kind = mem.u32(cpu.esi)?;
            cmp(cpu, kind, 5);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if kind != 5 {
                return base_event(at, cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                cmp(cpu, cpu.eax, 0xc);
                cpu.eax = cpu.eax.wrapping_sub(0xc);
                if cpu.eax != 0 {
                    return base_event(at, cpu, mem);
                }
            }
            let flag = mem.u8(cpu.edi.wrapping_add(0xcbc))?;
            cmp8(cpu, flag.into(), 0);
            if flag == 0 {
                return base_event(at, cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
            mem.set_u32(local(cpu, -0x14), 0)?;
            logic(cpu, 0);
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, 0x2b_bacb)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = shl_cl(cpu, cpu.eax, cpu.ecx);
            push(cpu, mem, 4)?;
            push(cpu, mem, 3)?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            at.call(cpu, mem, BIND_HANDLER, 1)
        }
        1 => call_binder(at, cpu, mem, 2),
        2 => base_event(at, cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn base_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edi;
    at.call(cpu, mem, 0x23_00ea, 3)
}

/// Titles the two text widgets from the highlighted choice.
fn describe_choice(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x200);
                push(cpu, mem, cpu.ebx)?;
                cpu.ebx = mem.u32(local(cpu, 8))?;
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                cmp(cpu, cpu.eax, u32::MAX);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = cpu.ecx;
                if cpu.eax == u32::MAX {
                    return finish_choice(cpu, mem);
                }
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
                return at.call(cpu, mem, 0x16_bae0, 1);
            }
            1 => {
                for value in [0, 0, 6] {
                    push(cpu, mem, value)?;
                }
                cpu.ecx = cpu.ebx;
                mem.set_u32(local(cpu, 8), cpu.eax)?;
                return at.call(cpu, mem, GET_CHILD, 2);
            }
            2 => {
                cpu.esi = cpu.eax;
                cpu.eax = mem.u32(cpu.edi.wrapping_add(0x3a4))?;
                at.step = 5;
                if logic(cpu, cpu.eax) == 0 {
                    continue;
                }
                let title = mem.u32(cpu.eax.wrapping_add(0xc))?;
                cmp(cpu, title, u32::MAX);
                if title == u32::MAX {
                    continue;
                }
                cpu.ecx = mem.u32(local(cpu, 8))?;
                if logic(cpu, cpu.ecx) == 0 || logic(cpu, cpu.esi) == 0 {
                    continue;
                }
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(4))?;
                if logic(cpu, cpu.ecx) == 0 {
                    continue;
                }
                mem.write(local(cpu, -0x200), [0; 2])?;
                logic(cpu, 0);
                cpu.edi = mem.u32(cpu.ecx.wrapping_add(8))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
                cpu.edx = local(cpu, -0x200);
                push(cpu, mem, cpu.edx)?;
                return at.call(cpu, mem, FORMAT_STRING, 3);
            }
            3 => {
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.ecx = cpu.esi;
                let target = mem.u32(cpu.eax.wrapping_add(0x3c))?;
                return at.call(cpu, mem, target, 4);
            }
            4 => return set_text(at, cpu, mem, -0x200, 5),
            _ => {
                cpu.esi = pop(cpu, mem)?;
                return finish_choice(cpu, mem);
            }
        }
    }
}

fn finish_choice(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// Selects the variant's current setting in the list of the screen in EBX.
fn select_current(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x144);
                let edited = mem.u8(cpu.ebx.wrapping_add(0x3a8))?;
                cpu.eax = set_low(cpu.eax, edited);
                if zero8(cpu, cpu.eax) {
                    mem.set_u32(local(cpu, -4), EDITED_VARIANT)?;
                } else {
                    cpu.ecx = local(cpu, -0x144);
                    mem.set_u32(local(cpu, -4), cpu.ecx)?;
                }
                let profile = !zero8(cpu, cpu.eax);
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                if profile {
                    return at.call(cpu, mem, PROFILE_VARIANT, 1);
                }
                return find_setting(at, cpu, mem);
            }
            1 => {
                if logic(cpu, cpu.eax) != 0 {
                    copy_variant(cpu, mem, -4)?;
                } else {
                    mem.set_u32(local(cpu, -4), 0)?;
                    logic(cpu, 0);
                }
                return find_setting(at, cpu, mem);
            }
            2 => {
                for offset in [-8, -0xc] {
                    mem.set_u32(local(cpu, offset), u32::MAX)?;
                }
                logic(cpu, u32::MAX);
                cpu.esi = cpu.eax;
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                mem.set_u32(local(cpu, -0x10), cpu.eax)?;
                return next_row(at, cpu, mem);
            }
            3 => {
                if zero8(cpu, cpu.eax) {
                    at.step = 4;
                    continue;
                }
                cpu.eax = mem.u32(local(cpu, -0x14))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                if logic(cpu, cpu.eax) != 0 {
                    let value = mem.u32(cpu.eax.wrapping_add(4))?;
                    cmp(cpu, value, cpu.esi);
                    if value == cpu.esi {
                        push_memory(cpu, mem, local(cpu, -0xc))?;
                        cpu.edi = cpu.ebx;
                        return at.call(cpu, mem, 0x24_c515, 4);
                    }
                }
                return next_row(at, cpu, mem);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
}

/// `0x2c810a`: finds the setting of the variant at `[EBP - 4]`, if any.
fn find_setting(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(local(cpu, -4))?;
    if logic(cpu, cpu.edi) != 0 {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x3a0))?;
        return at.call(cpu, mem, 0x23_74f0, 2);
    }
    at.step = 4;
    select_current(at, cpu, mem)
}

fn next_row(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = local(cpu, -0x14);
    at.call(cpu, mem, 0x2b_2327, 3)
}

/// Applies the highlighted choice to the edited variant and closes the list.
fn apply_choice(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x134);
                cpu.eax = mem.u32(local(cpu, 0xc))?;
                cpu.eax = mem.u32(cpu.eax)?;
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.edi = cpu.ecx;
                cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
                mem.set_u32(local(cpu, -4), cpu.edi)?;
                return at.call(cpu, mem, 0x16_bae0, 1);
            }
            1 => {
                cpu.ebx = cpu.eax;
                at.step = 5;
                if logic(cpu, cpu.ebx) == 0 {
                    continue;
                }
                let row = mem.u32(cpu.ebx.wrapping_add(4))?;
                cmp(cpu, row, 0);
                if row == 0 {
                    continue;
                }
                let edited = mem.u8(cpu.edi.wrapping_add(0x3a8))?;
                cpu.eax = set_low(cpu.eax, edited);
                if zero8(cpu, cpu.eax) {
                    mem.set_u32(local(cpu, 0xc), EDITED_VARIANT)?;
                } else {
                    cpu.ecx = local(cpu, -0x134);
                    mem.set_u32(local(cpu, 0xc), cpu.ecx)?;
                }
                if !zero8(cpu, cpu.eax) {
                    return at.call(cpu, mem, PROFILE_VARIANT, 2);
                }
                return set_setting(at, cpu, mem);
            }
            2 => {
                if logic(cpu, cpu.eax) != 0 {
                    copy_variant(cpu, mem, 0xc)?;
                    cpu.edi = mem.u32(local(cpu, -4))?;
                } else {
                    mem.set_u32(local(cpu, 0xc), 0)?;
                    logic(cpu, 0);
                }
                return set_setting(at, cpu, mem);
            }
            3 => {
                let edited = mem.u8(cpu.edi.wrapping_add(0x3a8))?;
                cmp8(cpu, edited.into(), 0);
                if edited == 0 {
                    at.step = 5;
                    continue;
                }
                push(cpu, mem, cpu.esi)?;
                return at.call(cpu, mem, 0x19_a728, 4);
            }
            4 => {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x44))?;
                if let Some(label) = difficulty_label(cpu) {
                    let slot = local(cpu, 8);
                    return post_label(at, cpu, mem, label, slot, 5);
                }
                at.step = 5;
            }
            5 => {
                push(cpu, mem, 3)?;
                cpu.edx = cpu.edi;
                return at.call(cpu, mem, 0x22_eeee, 6);
            }
            6 => {
                cpu.ecx = cpu.eax;
                return at.call(cpu, mem, 0x22_e957, 7);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// `0x2c81c7`: writes the chosen value into the variant at `[EBP + 0xc]`.
fn set_setting(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = mem.u32(local(cpu, 0xc))?;
    if logic(cpu, cpu.esi) != 0 {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
        cpu.ebx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0x3a0))?;
        return at.call(cpu, mem, 0x23_73be, 3);
    }
    at.step = 5;
    apply_choice(at, cpu, mem)
}

/// Titles the screen's two text widgets, then reselects the current value.
fn refresh(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match at.step {
            0 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x208);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.edi = logic(cpu, 0);
                for value in [0, 0, 6] {
                    push(cpu, mem, value)?;
                }
                cpu.esi = cpu.ecx;
                return at.call(cpu, mem, GET_CHILD, 1);
            }
            1 => {
                for value in [cpu.edi, 2, 6] {
                    push(cpu, mem, value)?;
                }
                cpu.ecx = cpu.esi;
                mem.set_u32(local(cpu, -8), cpu.eax)?;
                return at.call(cpu, mem, GET_CHILD, 2);
            }
            2 => {
                push_memory(cpu, mem, cpu.esi.wrapping_add(0x9b4))?;
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                return at.call(cpu, mem, 0x23_69b3, 3);
            }
            3 => {
                cpu.ebx = cpu.eax;
                cmp(cpu, cpu.ebx, cpu.edi);
                at.step = 9;
                if cpu.ebx == cpu.edi {
                    continue;
                }
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(0xc))?;
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax == u32::MAX {
                    continue;
                }
                let widget = mem.u32(local(cpu, -8))?;
                cmp(cpu, widget, cpu.edi);
                if widget == cpu.edi {
                    return second_title(at, cpu, mem);
                }
                cpu.ecx = local(cpu, -0x208);
                mem.write(local(cpu, -0x208), (cpu.edi as u16).to_le_bytes())?;
                cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x14))?;
                push(cpu, mem, cpu.ecx)?;
                return at.call(cpu, mem, FORMAT_STRING, 4);
            }
            4 => {
                cpu.ecx = mem.u32(local(cpu, -8))?;
                return text_of(at, cpu, mem, cpu.ecx, 5);
            }
            5 => return set_text(at, cpu, mem, -0x208, 6),
            6 => {
                cpu.edi = logic(cpu, 0);
                return second_title(at, cpu, mem);
            }
            7 => {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                return text_of(at, cpu, mem, cpu.ecx, 8);
            }
            8 => return set_text(at, cpu, mem, -0x208, 9),
            9 => {
                cpu.ebx = cpu.esi.wrapping_add(0x614);
                return at.call(cpu, mem, 0x2c_80c6, 10);
            }
            10 => {
                cpu.ecx = cpu.esi;
                return at.call(cpu, mem, 0x22_f672, 11);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
}

/// `0x2c82fe`: the second widget's title.
fn second_title(mut at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let widget = mem.u32(local(cpu, -4))?;
    cmp(cpu, widget, cpu.edi);
    if widget == cpu.edi {
        at.step = 9;
        return refresh(at, cpu, mem);
    }
    cpu.eax = local(cpu, -0x208);
    mem.write(local(cpu, -0x208), (cpu.edi as u16).to_le_bytes())?;
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x18))?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0xc))?;
    at.call(cpu, mem, FORMAT_STRING, 7)
}

fn set_mode(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        mem.set_u8(cpu.edi.wrapping_add(0x6c), cpu.eax as u8)?;
        cpu.eax = set_low(cpu.eax, mem.u8(cpu.esp.wrapping_add(8))?);
        mem.set_u8(cpu.edi.wrapping_add(0x9bc), cpu.eax as u8)?;
        return at.call(cpu, mem, SHOW_SCREEN, 1);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Loads the option list in its in-game or its menu mode.
fn load_option_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, 0x9c0)?;
            at.call(cpu, mem, ALLOCATE, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            cpu.ebx = stack(cpu, mem, 0xc)?;
            if cpu.eax == 0 {
                cpu.esi = logic(cpu, 0);
                return choose_mode(at, cpu, mem);
            }
            cpu.ecx = logic(cpu, 0);
            cpu.ecx = read_word(mem, cpu.ebx.wrapping_add(2))?.into();
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            push(cpu, mem, cpu.ecx)?;
            for offset in [8, 4] {
                push_memory(cpu, mem, cpu.ebx.wrapping_add(offset))?;
            }
            at.call(cpu, mem, 0x2c_8252, 2)
        }
        2 => {
            cpu.esi = cpu.eax;
            cpu.edi = pop(cpu, mem)?;
            choose_mode(at, cpu, mem)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn choose_mode(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.site.entry == 0x2c_8362 {
        push(cpu, mem, 0)?;
        cpu.eax = set_low(cpu.eax, 1);
    } else {
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
        push(cpu, mem, cpu.eax)?;
    }
    cpu.ecx = cpu.esi;
    at.call(cpu, mem, 0x2c_8349, 3)
}

/// Binds the option list's loader and records the setting it edits.
fn open_option_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            let in_game = mem.u8(local(cpu, 0x18))?;
            cmp8(cpu, in_game.into(), 0);
            cpu.eax = if in_game != 0 { 0x2c_83a4 } else { 0x2c_8362 };
            mem.set_u32(local(cpu, -0x14), 0)?;
            logic(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            push_memory(cpu, mem, local(cpu, 0x10))?;
            cpu.edx = logic(cpu, 0);
            push_memory(cpu, mem, local(cpu, 0xc))?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            push_memory(cpu, mem, local(cpu, 0x14))?;
            cpu.ecx = local(cpu, -0x20);
            at.call(cpu, mem, BIND_HANDLER, 1)
        }
        1 => call_binder(at, cpu, mem, 2),
        _ => {
            cpu.ecx = mem.u32(local(cpu, 8))?;
            mem.set_u32(cpu.eax.wrapping_add(0x9b4), cpu.ecx)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0x14)
        }
    }
}

const STATUS: u32 = 1 | 1 << 2 | 1 << 4 | 1 << 6 | 1 << 7 | 1 << 11;

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32) -> u32 {
    u32::from(result == 0) << 6
        | (result >> 31) << 7
        | u32::from((result as u8).count_ones() % 2 == 0) << 2
}

/// `inc`/`dec`: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, overflow: bool) {
    let flags = result_flags(result) | ((a ^ 1 ^ result) & 1 << 4) | u32::from(overflow) << 11;
    set_flags(cpu, STATUS & !1, flags, STATUS & !1);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, a == 0x8000_0000);
    result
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
    let flags = result_flags(result) | carry | u32::from(overflow) << 11;
    let defined = 1 | 1 << 2 | 1 << 6 | 1 << 7 | u32::from(count == 1) << 11;
    set_flags(cpu, STATUS, flags, defined);
    result
}

/// The two squad and variant lists' constructors, on the list in ESI.
fn construct_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let squad = at.site.entry == 0x2c_7ac7;
    match at.step {
        0 => {
            push_memory(cpu, mem, cpu.esp.wrapping_add(4))?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x24_bb00, 1)
        }
        1 => {
            let (rows, vtable) = if squad {
                (0xc, 0x45_d078)
            } else {
                (6, 0x45_d020)
            };
            push(cpu, mem, 0x24_abae)?;
            push(cpu, mem, rows)?;
            push(cpu, mem, 0x80)?;
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(cpu.esi, vtable)?;
            at.call(cpu, mem, 0x2_0670, 2)
        }
        _ => {
            let screen = cpu.esi;
            let (binder, handler) = if squad {
                or_minus_one(cpu, mem, screen.wrapping_add(0x688))?;
                cpu.eax = screen.wrapping_add(0x690);
                cpu.ecx = logic(cpu, 0);
                mem.set_u32(screen.wrapping_add(0x68c), 0)?;
                (cpu.eax, 0x2c_7d86)
            } else {
                cpu.eax = screen.wrapping_add(0x388);
                cpu.ecx = logic(cpu, 0);
                (cpu.eax, 0x2c_8159)
            };
            for offset in [8, 4, 0xc] {
                mem.set_u32(binder.wrapping_add(offset), 0)?;
            }
            mem.set_u32(binder, 0x45_bdb0)?;
            mem.set_u32(binder.wrapping_add(0x10), screen)?;
            mem.set_u32(binder.wrapping_add(0x14), handler)?;
            if squad {
                mem.set_u8(screen.wrapping_add(0x6a8), 0)?;
            } else {
                or_minus_one(cpu, mem, screen.wrapping_add(0x3a0))?;
                mem.set_u32(screen.wrapping_add(0x3a4), 0)?;
                mem.set_u8(screen.wrapping_add(0x3a8), 0)?;
            }
            cpu.eax = screen;
            mem.ret(cpu, 4)
        }
    }
}

/// Destroys a list in EAX: its binder's source, then its rows.
fn destroy_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (binder, rows) = if at.site.entry == 0x2c_7b47 {
        (0x690, 0xc)
    } else {
        (0x78c, 0xe)
    };
    match at.step {
        0 => {
            enter_with(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.esi.wrapping_add(binder);
            cpu.ecx = cpu.eax.wrapping_add(4);
            sub_flags(cpu, 0, cpu.eax, 32);
            let carry = cpu.eflags & 1;
            sub_flags(cpu, 0, carry, 32);
            cpu.eax = logic(cpu, 0u32.wrapping_sub(carry) & cpu.ecx);
            at.call(cpu, mem, 0x22_f092, 1)
        }
        1 => {
            push(cpu, mem, 0x14_750b)?;
            push(cpu, mem, rows)?;
            push(cpu, mem, 0x80)?;
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x3_18d0, 2)
        }
        2 => at.call(cpu, mem, 0x14_74e8, 3),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Destroys a screen in EAX: the list it holds, then the screen's base.
fn destroy_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (list, destructor) = match at.site.entry {
        0x2c_7eab => (0x614, 0x2c_7b47),
        0x2b_b3d8 => (0x614, 0x2b_b3a2),
        _ => (0x610, 0x2b_783c),
    };
    match at.step {
        0 => {
            enter_with(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.esi.wrapping_add(list);
            at.call(cpu, mem, destructor, 1)
        }
        1 => at.call(cpu, mem, 0x14_73d0, 2),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte logic result, sign from bit 7.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

/// `test r8, r8` of the low byte: whether it is zero.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic8(cpu, value);
    value as u8 == 0
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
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

fn or_minus_one(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(())
}

/// `push dword ptr [at]`.
fn push_memory(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let value = mem.u32(at)?;
    push(cpu, mem, value)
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

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(direction(cpu));
        cpu.edi = cpu.edi.wrapping_add(direction(cpu));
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
            .map_err(|_| anyhow::anyhow!("unknown settings screen method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate settings screen method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected settings screen method at {entry:#x}"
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
