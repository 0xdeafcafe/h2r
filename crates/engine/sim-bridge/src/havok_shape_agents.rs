//! Havok's convex-welder, transform, list and multi-ray agents and the
//! response modifiers: construction, queries, casts, filter updates and the
//! solver callbacks, run natively in place of their lifted bodies. Registers,
//! flags, SSE, x87 and stack bytes are retail's; each call retail makes stays
//! a guest call, resumed where retail returns. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, GuestFault, TransferAbi};

mod cpu;
mod families;
mod list;
mod multiray;
mod response;
#[cfg(test)]
mod tests;
mod transform;
mod welder;

use cpu::{M, Step};

pub const FEATURE: &str = "host:havok_shape_agents";
pub const NAME: &str = "Havok shape agent method";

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
    /// The functions it calls or jumps to by address.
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
    port(0x002e_1800, 34, 0x619d_5c7d_7f4c_8348, families::free_array::<0x002e_1800, 0, 0x20>,
        &[0x002e_1820], &[]),
    port(0x002e_63a0, 174, 0x90bf_5c8c_8b52_01c0, welder::construct::<0x002e_63a0>,
        &[0x002e_6406, 0x002e_6413, 0x002e_6431], &[]),
    port(0x002e_6450, 68, 0xc284_745f_6c35_ec55, welder::forwarded::<0x002e_6450, 4, 3>,
        &[0x002e_648e], &[]),
    port(0x002e_64a0, 97, 0x7992_662c_feef_a9b2, families::by_type::<0x002e_64a0, 0x118c, false>,
        &[0x002e_64d0, 0x002e_64d9, 0x002e_64f7], &[]),
    port(0x002e_6510, 68, 0xef65_4260_0302_3fd1, welder::forwarded::<0x002e_6510, 8, 3>,
        &[0x002e_654e], &[]),
    port(0x002e_6560, 97, 0x41e3_c139_39bd_0f42, families::by_type::<0x002e_6560, 0x218c, false>,
        &[0x002e_6590, 0x002e_6599, 0x002e_65b7], &[]),
    port(0x002e_65d0, 73, 0xc198_f1ec_db85_68b2, welder::forwarded::<0x002e_65d0, 0x0c, 4>,
        &[0x002e_6613], &[]),
    port(0x002e_6620, 102, 0x7d57_d759_5e53_b0cd, families::by_type::<0x002e_6620, 0x318c, true>,
        &[0x002e_6650, 0x002e_6659, 0x002e_667c], &[]),
    port(0x002e_6690, 68, 0x3071_0758_4bf6_1f79, welder::forwarded::<0x002e_6690, 0x10, 3>,
        &[0x002e_66ce], &[]),
    port(0x002e_66e0, 96, 0x1cbe_b711_7be8_e8ec, families::create::<0x002e_66e0, 0x0037_42ab, 0x10, 0x002e_63a0>,
        &[0x002e_6705, 0x002e_6731], &[0x002e_63a0]),
    port(0x002e_6740, 63, 0x0f9c_0b15_dee6_d2c8, welder::filter::<0x002e_6740>,
        &[0x002e_6779], &[]),
    port(0x002e_6780, 88, 0xb03f_0255_7f91_a3a7, families::static_penetrations::<0x002e_6780, 0x0037_42c8, 0x002e_64a0>,
        &[0x002e_67c9], &[0x002e_64a0]),
    port(0x002e_67e0, 94, 0x3e86_b412_6bd9_a93d, families::static_closest::<0x002e_67e0, 0x0037_42e8, 0x002e_6560>,
        &[0x002e_682f], &[0x002e_6560]),
    port(0x002e_6840, 124, 0xd915_3c57_ed9d_0a39, welder::penetrations_flipped::<0x002e_6840>,
        &[0x002e_68ab], &[]),
    port(0x002e_68c0, 130, 0xeca0_fe84_01b1_f7b7, welder::closest_flipped::<0x002e_68c0>,
        &[0x002e_6931], &[]),
    port(0x002e_6950, 141, 0x9792_b2a8_c4b6_3ebb, welder::collide_flipped::<0x002e_6950>,
        &[0x002e_6997], &[]),
    port(0x002e_69e0, 63, 0x695b_9f24_96fc_b940, welder::filter_flipped::<0x002e_69e0>,
        &[0x002e_6a19], &[]),
    port(0x002e_6a20, 250, 0xa670_c7d6_c3ac_baa6, families::static_reversed_cast::<0x002e_6a20, 0x0037_4350, 0x002e_6620>,
        &[0x002e_6b05], &[0x002e_6620]),
    port(0x002e_6b20, 306, 0xdc14_eed5_700d_27db, welder::cast_flipped::<0x002e_6b20>,
        &[0x002e_6c3d], &[]),
    port(0x002e_6c60, 109, 0xbee4_5dec_75f1_0463, families::create_flipped::<0x002e_6c60, 0x0037_42ab, 0x10, 0x002e_63a0, 0x0041_29a8>,
        &[0x002e_6c86, 0x002e_6cb5], &[0x002e_63a0]),
    port(0x002e_cc60, 21, 0xac23_9019_b45b_abe2, transform::cleanup::<0x002e_cc60>,
        &[0x002e_cc6b, 0x002e_cc73], &[]),
    port(0x002e_cc80, 119, 0xa2ba_2607_73b0_bc7c, transform::query::<0x002e_cc80, 0x10, 3>,
        &[0x002e_ccbb, 0x002e_ccee], &[0x002d_a450]),
    port(0x002e_cd00, 123, 0xf650_49a0_f5db_d9f8, transform::query::<0x002e_cd00, 0x0c, 4>,
        &[0x002e_cd3b, 0x002e_cd72], &[0x002d_a450]),
    port(0x002e_cd80, 140, 0x0c14_b4d1_cdea_8084, transform::static_query::<0x002e_cd80, 0x318c, true>,
        &[0x002e_cdb8, 0x002e_cdd7, 0x002e_cde3, 0x002e_ce03], &[0x002d_a450]),
    port(0x002e_ce10, 119, 0x961f_7f31_dfb7_c297, transform::query::<0x002e_ce10, 8, 3>,
        &[0x002e_ce4b, 0x002e_ce7e], &[0x002d_a450]),
    port(0x002e_ce90, 136, 0x29cf_6f26_2c6c_a1fb, transform::static_query::<0x002e_ce90, 0x218c, false>,
        &[0x002e_cec8, 0x002e_cee7, 0x002e_cef3, 0x002e_cf0f], &[0x002d_a450]),
    port(0x002e_cf20, 119, 0x2fb3_db2d_1428_51e5, transform::query::<0x002e_cf20, 4, 3>,
        &[0x002e_cf5b, 0x002e_cf8e], &[0x002d_a450]),
    port(0x002e_cfa0, 136, 0xa844_2445_16a5_9094, transform::static_query::<0x002e_cfa0, 0x118c, false>,
        &[0x002e_cfd8, 0x002e_cff7, 0x002e_d003, 0x002e_d01f], &[0x002d_a450]),
    port(0x002e_d030, 115, 0x6d76_5f0a_0b60_af08, transform::query::<0x002e_d030, 0x1c, 2>,
        &[0x002e_d06b, 0x002e_d09a], &[0x002d_a450]),
    port(0x002e_d0b0, 88, 0x30ec_4076_269b_c1ec, families::static_penetrations::<0x002e_d0b0, 0x0037_47d8, 0x002e_cfa0>,
        &[0x002e_d0f9], &[0x002e_cfa0]),
    port(0x002e_d110, 94, 0xd813_687b_3172_6000, families::static_closest::<0x002e_d110, 0x0037_47f8, 0x002e_ce90>,
        &[0x002e_d15f], &[0x002e_ce90]),
    port(0x002e_d170, 290, 0x9c64_3577_f6d5_a48d, transform::construct::<0x002e_d170, 8, 0x0c, 0>,
        &[0x002e_d1a3, 0x002e_d222, 0x002e_d249, 0x002e_d255, 0x002e_d275], &[0x002d_a450]),
    port(0x002e_d2a0, 250, 0x8b12_f839_ca21_4587, families::static_reversed_cast::<0x002e_d2a0, 0x0037_4850, 0x002e_cd80>,
        &[0x002e_d385], &[0x002e_cd80]),
    port(0x002e_d3a0, 90, 0x713c_0c95_ea33_f7c5, families::penetrations_wrapper::<0x002e_d3a0, 0x0037_47d8, 0x002e_cf20>,
        &[0x002e_d3e9], &[0x002e_cf20]),
    port(0x002e_d400, 96, 0x33fe_4228_fd54_f1b9, families::closest_wrapper::<0x002e_d400, 0x0037_47f8, 0x002e_ce10>,
        &[0x002e_d44f], &[0x002e_ce10]),
    port(0x002e_d460, 95, 0x9142_67d8_0e76_77af, families::negate_contacts::<0x002e_d460, 0x002e_cc80>,
        &[0x002e_d485], &[0x002e_cc80]),
    port(0x002e_d4c0, 23, 0x42e6_3dfe_3549_b371, families::forward::<0x002e_d4c0, 0x002e_d030>,
        &[0x002e_d4d4], &[0x002e_d030]),
    port(0x002e_d4e0, 237, 0x5008_db9d_8f6d_e477, families::reversed_cast::<0x002e_d4e0, 0x0037_4850, 0x002e_cd00>,
        &[0x002e_d5b8], &[0x002e_cd00]),
    port(0x002e_d5d0, 296, 0xde09_63b2_9c51_0697, transform::construct::<0x002e_d5d0, 0x0c, 8, 0x0041_2bc4>,
        &[0x002e_d603, 0x002e_d682, 0x002e_d6a9, 0x002e_d6b5, 0x002e_d6d5], &[0x002d_a450]),
    port(0x002e_da00, 46, 0x45ca_3152_82d6_8ed4, list::cleanup::<0x002e_da00>,
        &[0x002e_da1b, 0x002e_da2b], &[]),
    port(0x002e_da30, 95, 0xabed_8c90_ace9_6cd8, list::query::<0x002e_da30, 0x10, 3>,
        &[0x002e_da7d], &[]),
    port(0x002e_da90, 95, 0x0b5e_cacf_3ed0_56a0, list::query::<0x002e_da90, 8, 3>,
        &[0x002e_dadd], &[]),
    port(0x002e_daf0, 100, 0xb297_23c5_e4e1_5b69, list::query::<0x002e_daf0, 0x0c, 4>,
        &[0x002e_db42], &[]),
    port(0x002e_db60, 105, 0xaafd_8fa0_7b62_12f2, list::penetrations::<0x002e_db60>,
        &[0x002e_dbb0], &[]),
    port(0x002e_dbd0, 289, 0x3500_a46c_b6ed_16e1, list::update_filter::<0x002e_dbd0>,
        &[0x002e_dc33, 0x002e_dc43, 0x002e_dc5a, 0x002e_dc67, 0x002e_dc91, 0x002e_dcac, 0x002e_dcb9, 0x002e_dcc4, 0x002e_dcd5], &[0x0030_1a40]),
    port(0x002e_dd00, 363, 0x1273_54bc_4f77_3f1c, list::construct::<0x002e_dd00>,
        &[0x002e_dd69, 0x002e_dd88, 0x002e_ddc7, 0x002e_dddc, 0x002e_dde9, 0x002e_de10, 0x002e_de29], &[0x002d_9160, 0x0030_1a40]),
    port(0x002e_de70, 92, 0x0818_3b3a_8210_2863, families::destroy_children::<0x002e_de70, 0x0037_48c8>,
        &[0x002e_deb6], &[]),
    port(0x002e_ded0, 90, 0x948e_5a73_ac4c_a971, families::penetrations_wrapper::<0x002e_ded0, 0x0037_48e8, 0x002e_db60>,
        &[0x002e_df19], &[0x002e_db60]),
    port(0x002e_df30, 96, 0x23df_44c8_b52a_0f69, families::closest_wrapper::<0x002e_df30, 0x0037_4908, 0x002e_da90>,
        &[0x002e_df7f], &[0x002e_da90]),
    port(0x002e_df90, 95, 0x0a5a_1b7b_fd82_217c, families::negate_contacts::<0x002e_df90, 0x002e_da30>,
        &[0x002e_dfb5], &[0x002e_da30]),
    port(0x002e_dff0, 23, 0x7821_3e31_093f_49a1, families::forward::<0x002e_dff0, 0x002e_dbd0>,
        &[0x002e_e004], &[0x002e_dbd0]),
    port(0x002e_e010, 96, 0xe6f3_5ead_f32c_fa27, families::create::<0x002e_e010, 0x0037_494b, 0x28, 0x002e_dd00>,
        &[0x002e_e035, 0x002e_e061], &[0x002e_dd00]),
    port(0x002e_e0a0, 237, 0xf50c_363c_f517_c2c6, families::reversed_cast::<0x002e_e0a0, 0x0037_4930, 0x002e_daf0>,
        &[0x002e_e178], &[0x002e_daf0]),
    port(0x002e_e1c0, 5, 0x3299_f8b6_cc0c_d1a1, families::thunk::<0x002e_de70>,
        &[], &[0x002e_de70]),
    port(0x002e_e1d0, 109, 0xde01_e76e_8841_55d9, families::create_flipped::<0x002e_e1d0, 0x0037_494b, 0x28, 0x002e_dd00, 0x0041_2c28>,
        &[0x002e_e1f6, 0x002e_e225], &[0x002e_dd00]),
    port(0x002f_8970, 59, 0xbc43_e6fe_8103_2cdc, multiray::cleanup::<0x002f_8970>,
        &[0x002f_899a, 0x002f_89a7], &[]),
    port(0x002f_89b0, 623, 0x7ced_fddb_f2a7_7d9b, multiray::closest_points::<0x002f_89b0, 0x10>,
        &[0x002f_8a11, 0x002f_8afa, 0x002f_8bda], &[0x002d_a4d0]),
    port(0x002f_8c20, 621, 0xad12_6a14_235f_2cfa, multiray::closest_points::<0x002f_8c20, 0>,
        &[0x002f_8c81, 0x002f_8d6a, 0x002f_8e4a], &[0x002d_a4d0]),
    port(0x002f_8e90, 94, 0xea91_75a9_45fd_6fe7, families::static_closest::<0x002f_8e90, 0x0037_4c68, 0x002f_8c20>,
        &[0x002f_8edf], &[0x002f_8c20]),
    port(0x002f_8ef0, 250, 0x1694_1efa_9adb_3490, families::static_reversed_cast::<0x002f_8ef0, 0x0037_4c90, 0x002f_e830>,
        &[0x002f_8fd5], &[0x002f_e830]),
    port(0x002f_8ff0, 163, 0x4952_0531_b6ff_ea10, multiray::construct::<0x002f_8ff0>,
        &[0x002f_9066], &[0x002d_9160]),
    port(0x002f_90a0, 730, 0xd77c_1c9d_c46f_445a, multiray::collide::<0x002f_90a0>,
        &[0x002f_9104, 0x002f_91e7, 0x002f_920b, 0x002f_9237, 0x002f_92a2, 0x002f_92b9, 0x002f_92f3], &[0x002d_a4d0, 0x002d_91d0, 0x002d_a610, 0x002d_a6e0]),
    port(0x002f_9380, 92, 0x3709_9f8e_7686_f81f, families::destroy_children::<0x002f_9380, 0x0037_4c28>,
        &[0x002f_93c6], &[]),
    port(0x002f_93e0, 96, 0xb12c_abbb_cbd0_20a5, families::create::<0x002f_93e0, 0x0037_4c4b, 0x28, 0x002f_8ff0>,
        &[0x002f_9405, 0x002f_9431], &[0x002f_8ff0]),
    port(0x002f_9440, 96, 0x1df9_bf1a_c02c_f48a, families::closest_wrapper::<0x002f_9440, 0x0037_4c68, 0x002f_89b0>,
        &[0x002f_948f], &[0x002f_89b0]),
    port(0x002f_94a0, 95, 0xe505_922a_0fc7_f5fb, families::negate_contacts::<0x002f_94a0, 0x002f_90a0>,
        &[0x002f_94c5], &[0x002f_90a0]),
    port(0x002f_9530, 237, 0xa089_b03c_6123_c6d0, families::reversed_cast::<0x002f_9530, 0x0037_4c90, 0x002f_ec10>,
        &[0x002f_9608], &[0x002f_ec10]),
    port(0x002f_9650, 5, 0x7f26_d3dc_fb2c_1a76, families::thunk::<0x002f_9380>,
        &[], &[0x002f_9380]),
    port(0x002f_9660, 109, 0x8abd_2ab0_2da7_2cbe, families::create_flipped::<0x002f_9660, 0x0037_4c4b, 0x28, 0x002f_8ff0, 0x0041_2f34>,
        &[0x002f_9686, 0x002f_96b5], &[0x002f_8ff0]),
    port(0x0030_9930, 37, 0xcbbc_76fa_d55c_3ee7, families::free_array::<0x0030_9930, 5, 0x23>,
        &[0x0030_9953], &[]),
    port(0x0031_5280, 101, 0x6b4b_57d3_e3c7_9951, response::scale::<0x0031_5280>,
        &[], &[]),
    port(0x0031_52f0, 76, 0x04ec_61d1_9b4b_b717, response::restore_masses::<0x0031_52f0>,
        &[], &[]),
    port(0x0031_5340, 124, 0x5969_69bc_7997_fe77, response::set_mass_scaling::<0x0031_5340>,
        &[0x0031_53af], &[]),
    port(0x0031_53c0, 120, 0x9aeb_c46b_9090_e9f5, response::set_surface_velocity::<0x0031_53c0>,
        &[0x0031_5424], &[]),
    port(0x0031_5440, 202, 0x6310_4a62_9b66_1e56, response::velocity_callback::<0x0031_5440>,
        &[], &[]),
    port(0x0031_5510, 182, 0x6a3e_5d4a_5d46_38ca, response::destroy::<0x0031_5510>,
        &[0x0031_555d, 0x0031_5583, 0x0031_55a6, 0x0031_55b5], &[0x0031_b9e0]),
    port(0x0031_55d0, 25, 0xf1ce_5400_7a3b_e507, response::construct::<0x0031_55d0, 0x0041_4ce0>,
        &[0x0031_55d8], &[0x0031_c000]),
    port(0x0031_55f0, 19, 0xcc7c_1d3d_0b4d_fd29, response::info::<0x0031_55f0, 0x28>,
        &[0x0031_55fb], &[0x0031_bd90]),
    port(0x0031_5620, 152, 0xdc08_b385_62b2_da1c, response::build_velocity::<0x0031_5620>,
        &[0x0031_563d, 0x0031_5646, 0x0031_5678], &[0x0031_bdf0, 0x001c_f380, 0x0032_0290]),
    port(0x0031_56c0, 5, 0xbad0_5205_efd9_f617, families::thunk::<0x0031_5510>,
        &[], &[0x0031_5510]),
    port(0x0031_56d0, 40, 0x9889_3ad5_f60e_6cec, response::delete::<0x0031_56d0, 0x0031_56c0>,
        &[0x0031_56d8, 0x0031_56f2], &[0x0031_56c0]),
    port(0x0031_5700, 25, 0x5292_3671_30ed_ae68, response::construct::<0x0031_5700, 0x0041_4d0c>,
        &[0x0031_5708], &[0x0031_c000]),
    port(0x0031_5720, 22, 0x250a_89e2_1361_95b0, response::info::<0x0031_5720, 0x88>,
        &[0x0031_572b], &[0x0031_bd90]),
    port(0x0031_5740, 388, 0xc736_572c_0f41_a5b9, response::build_mass::<0x0031_5740>,
        &[0x0031_5762, 0x0031_5785, 0x0031_5832, 0x0031_5843], &[0x0031_f5e0, 0x0032_0290, 0x0031_bdf0]),
    port(0x0037_9350, 22, 0x78c1_c12e_e752_0de9, response::initialise::<0x0037_9350, 0x0048_0770, 0x0031_5700, 0x0037_9b30>,
        &[0x0037_935a, 0x0037_9364], &[0x0031_5700, 0x0032_0fb4]),
    port(0x0037_9370, 22, 0x9db3_8a01_48f5_92a9, response::initialise::<0x0037_9370, 0x0048_0880, 0x0031_55d0, 0x0037_9b20>,
        &[0x0037_937a, 0x0037_9384], &[0x0031_55d0, 0x0032_0fb4]),
    port(0x0037_9390, 22, 0x650e_246c_aad8_4839, response::initialise::<0x0037_9390, 0x0048_0990, 0x0031_c000, 0x0037_9b10>,
        &[0x0037_939a, 0x0037_93a4], &[0x0031_c000, 0x0032_0fb4]),
];

/// The vtables the bodies store, with every slot each holds.
const TABLES: &[(u32, &[u32])] = &[
    (0x0041_2970, &[0x002e_7a80, 0x0030_18f0]),
    (0x0041_2978, &[0x002e_7a80, 0x0030_1970]),
    (0x0041_2980, &[0x002e_7a50, 0x0030_18d0]),
    (
        0x0041_2988,
        &[
            0x002f_4380,
            0x002e_6450,
            0x002e_6510,
            0x002e_65d0,
            0x002e_6690,
            0x002e_cc60,
            0x002f_e820,
            0x002e_6740,
        ],
    ),
    (
        0x0041_29a8,
        &[
            0x002f_4380,
            0x002e_6840,
            0x002e_68c0,
            0x002e_6b20,
            0x002e_6950,
            0x002e_cc60,
            0x0031_bc80,
            0x002e_69e0,
        ],
    ),
    (
        0x0041_2ba4,
        &[
            0x002f_4380,
            0x002e_cf20,
            0x002e_ce10,
            0x002e_cd00,
            0x002e_cc80,
            0x002e_cc60,
            0x002f_e820,
            0x002e_d030,
        ],
    ),
    (
        0x0041_2bc4,
        &[
            0x002f_4380,
            0x002e_d3a0,
            0x002e_d400,
            0x002e_d4e0,
            0x002e_d460,
            0x002e_cc60,
            0x0031_bc80,
            0x002e_d4c0,
        ],
    ),
    (
        0x0041_2c08,
        &[
            0x002e_e070,
            0x002e_db60,
            0x002e_da90,
            0x002e_daf0,
            0x002e_da30,
            0x002e_da00,
            0x002f_e820,
            0x002e_dbd0,
        ],
    ),
    (
        0x0041_2c28,
        &[
            0x002e_e190,
            0x002e_ded0,
            0x002e_df30,
            0x002e_e0a0,
            0x002e_df90,
            0x002e_da00,
            0x0031_bc80,
            0x002e_dff0,
        ],
    ),
    (
        0x0041_2f14,
        &[
            0x002f_9500,
            0x002e_d7f0,
            0x002f_89b0,
            0x002f_ec10,
            0x002f_90a0,
            0x002f_8970,
            0x002f_e820,
            0x002d_ae30,
        ],
    ),
    (
        0x0041_2f34,
        &[
            0x002f_9620,
            0x002e_d7f0,
            0x002f_9440,
            0x002f_9530,
            0x002f_94a0,
            0x002f_8970,
            0x0031_bc80,
            0x002d_ae30,
        ],
    ),
    (
        0x0041_4cd0,
        &[0x0031_5610, 0x0007_2c70, 0x0007_2c70, 0x0007_2c70],
    ),
    (
        0x0041_4ce0,
        &[
            0x0031_56d0,
            0x002d_7210,
            0x002d_7240,
            0x0009_9810,
            0x0007_2c70,
            0x0009_9810,
            0x0009_9810,
            0x0031_bc80,
            0x0009_ac90,
            0x0031_5620,
            0x0031_55f0,
        ],
    ),
    (
        0x0041_4d0c,
        &[
            0x0031_56d0,
            0x002d_7210,
            0x002d_7240,
            0x0009_9810,
            0x0007_2c70,
            0x0009_9810,
            0x0009_9810,
            0x0031_bc80,
            0x0009_ac90,
            0x0031_5740,
            0x0031_5720,
        ],
    ),
    (0x0045_2c30, &[0x000a_9ef0]),
];

/// The other code addresses the bodies store or push: the solver callbacks,
/// the CRT destructors and the exception handlers.
const STORED: &[u32] = &[
    0x0031_5280,
    0x0031_52f0,
    0x0031_5440,
    0x0037_4288,
    0x0037_42ab,
    0x0037_42c8,
    0x0037_42e8,
    0x0037_4308,
    0x0037_4328,
    0x0037_4350,
    0x0037_47d8,
    0x0037_47f8,
    0x0037_4829,
    0x0037_4850,
    0x0037_48b3,
    0x0037_48c8,
    0x0037_48e8,
    0x0037_4908,
    0x0037_4930,
    0x0037_494b,
    0x0037_4c13,
    0x0037_4c28,
    0x0037_4c4b,
    0x0037_4c68,
    0x0037_4c90,
    0x0037_5c3e,
    0x0037_9b10,
    0x0037_9b20,
    0x0037_9b30,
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
    Unmodelled(u32),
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
        Err(Trap::Unmodelled(pc)) => {
            c.eip = pc;
            Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })))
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
            .ok_or_else(|| format!("unknown shape agent method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate shape agent method or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected shape agent method at {entry:#x}"));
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
