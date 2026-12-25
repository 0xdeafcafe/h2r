//! Havok constraints: `hkConstraint`, `hkRagdollConstraint`, the simple
//! contact constraint and its contact manager, and the spatial rigid body
//! deactivator. Calls stay guest calls.
//!
//! The contact commit `0x318c10` and the island solve `0x31c100` are hook
//! points. `hkSimpleContactConstraintBuildJacobian` `0x31f620` stays lifted.

use crate::callback_abi::{Site, site};

mod constraint;
mod contacts;
mod deactivator;
mod lifetime;
mod machine;
mod ragdoll;
mod records;

#[cfg(test)]
mod tests;

/// A site body behind the adapter's function signature.
macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| machine::run($body, pc, cpu, mem)
    };
}

const BASE_CINFO_CTOR: u32 = 0x31_b950;
const DEACTIVATOR_CINFO_BASE: u32 = 0x31_bc60;
const CONSTRAINT_UPDATE: u32 = 0x31_b960;
const RAGDOLL_UPDATE: u32 = 0x31_2a30;
const CONSTRAINT_GET_CINFO: u32 = 0x31_b970;
const OPERATOR_DELETE: u32 = 0x32_1379;
const CONTACT_CONSTRAINT_DTOR: u32 = 0x31_5510;
const RAGDOLL_DTOR: u32 = 0x31_4b40;
const CONSTRAINT_DTOR: u32 = 0x31_b9e0;
const ENTITY_REMOVE_CONSTRAINT: u32 = 0x30_bcc0;
const KEEP_CONSTRAINT: u32 = 0x27_9740;
const REFERENCED_OBJECT_DTOR: u32 = 0x0d_c370;
const ENTITY_ADD_CONSTRAINT: u32 = 0x30_bdc0;
const CONSTRAINT_CTOR: u32 = 0x31_bbd0;
const SET_ENTITY_A: u32 = 0x31_bac0;
const SET_ENTITY_B: u32 = 0x31_bb30;
const WORLD_REMOVE_CONSTRAINT: u32 = 0x30_ca30;
const CONTACT_CONSTRAINT_CTOR: u32 = 0x31_c000;
const CONTACT_MGR_CTOR: u32 = 0x31_9110;
const INIT_REMOVAL_EVENT: u32 = 0x31_83b0;
const FIRE_POINT_REMOVED: u32 = 0x31_5d90;
const FREE_CONTACT_POINT: u32 = 0x31_bc90;
const FIRE_POINT_PROCESSED: u32 = 0x31_5e00;
const INIT_PROCESS_EVENT: u32 = 0x31_8440;
const GET_ALL_USED_IDS: u32 = 0x31_8f50;
const RESERVE_MORE: u32 = 0x2d_91d0;
const RESERVE: u32 = 0x2d_9160;
const NEW_ID: u32 = 0x31_be20;
const BUILD_SHARED_SCHEMA: u32 = 0x31_e770;
const BUILD_LIMIT_SCHEMA: u32 = 0x31_f000;
const BUILD_ANGULAR_SCHEMA: u32 = 0x31_f3e0;
const BUILD_FRICTION_SCHEMA: u32 = 0x31_e900;
const ATAN2: u32 = 0x37_25e0;
const SET_RADIUS_SQRD: u32 = 0x31_4650;
const BUILD_LIMITS: u32 = 0x31_2e00;
const BUILD_CONTACT_JACOBIAN: u32 = 0x31_f620;
const MEMBER_DTOR: u32 = 0x31_b9b0;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 37] = [
    (REFERENCED_OBJECT_DTOR, 0),
    (KEEP_CONSTRAINT, 0),
    (RESERVE, 0),
    (RESERVE_MORE, 0),
    (ENTITY_REMOVE_CONSTRAINT, 4),
    (ENTITY_ADD_CONSTRAINT, 4),
    (WORLD_REMOVE_CONSTRAINT, 8),
    (RAGDOLL_UPDATE, 4),
    (BUILD_LIMITS, 20),
    (RAGDOLL_DTOR, 0),
    (SET_RADIUS_SQRD, 4),
    (CONTACT_CONSTRAINT_DTOR, 0),
    (FIRE_POINT_REMOVED, 0),
    (FIRE_POINT_PROCESSED, 0),
    (INIT_REMOVAL_EVENT, 0),
    (INIT_PROCESS_EVENT, 0),
    (GET_ALL_USED_IDS, 4),
    (CONTACT_MGR_CTOR, 12),
    (BASE_CINFO_CTOR, 0),
    (CONSTRAINT_UPDATE, 4),
    (CONSTRAINT_GET_CINFO, 4),
    (MEMBER_DTOR, 0),
    (CONSTRAINT_DTOR, 0),
    (SET_ENTITY_A, 4),
    (SET_ENTITY_B, 4),
    (CONSTRAINT_CTOR, 4),
    (DEACTIVATOR_CINFO_BASE, 0),
    (FREE_CONTACT_POINT, 4),
    (NEW_ID, 4),
    (CONTACT_CONSTRAINT_CTOR, 0),
    (BUILD_SHARED_SCHEMA, 0),
    (BUILD_FRICTION_SCHEMA, 0),
    (BUILD_LIMIT_SCHEMA, 0),
    (BUILD_ANGULAR_SCHEMA, 0),
    (BUILD_CONTACT_JACOBIAN, 0),
    (OPERATOR_DELETE, 0),
    (ATAN2, 0),
];

const CTOR_UNWIND: u32 = 0x37_5b68;
const MGR_UNWIND: u32 = 0x37_5df3;
const CREATE_UNWIND: u32 = 0x37_5e0b;
const DTOR_UNWIND: u32 = 0x37_5e8f;
const CINFO_UNWIND: u32 = 0x37_5eb3;

/// The unwind handlers the framed bodies register.
pub(crate) const REFERENCES: [u32; 5] = [
    CTOR_UNWIND,
    MGR_UNWIND,
    CREATE_UNWIND,
    DTOR_UNWIND,
    CINFO_UNWIND,
];

/// The global holding the memory manager.
const MEMORY: u32 = 0x48_0118;

/// In address order.
pub(crate) static SITES: [Site; 50] = [
    site(
        0x31_2900,
        26,
        0xb0acecbb1b1cb156,
        body!(lifetime::free_ragdoll_cinfo),
        &[0x31_2918],
    ),
    site(
        0x31_2920,
        87,
        0xa17987a65b4c7d70,
        body!(records::ragdoll_cinfo),
        &[0x31_2928],
    ),
    site(
        0x31_2a30,
        115,
        0xc327a42d51a28be0,
        body!(records::update_from_ragdoll_cinfo),
        &[],
    ),
    site(
        0x31_2ab0,
        127,
        0x0244c199889c61c7,
        body!(records::get_ragdoll_cinfo),
        &[0x31_2abe],
    ),
    site(
        0x31_2b30,
        76,
        0x4eb26fe3ac120853,
        body!(records::constraint_info),
        &[],
    ),
    site(
        0x31_2b80,
        99,
        0xd509f4cdefe8f6c8,
        body!(constraint::set_max_friction_torque),
        &[0x31_2b99, 0x31_2ba7, 0x31_2bbd, 0x31_2bcb],
    ),
    site(
        0x31_2bf0,
        348,
        0x6769b8f56f152e86,
        body!(ragdoll::is_valid),
        &[],
    ),
    site(
        0x31_2d50,
        130,
        0xe9481b5d7a995ad4,
        body!(lifetime::construct_ragdoll),
        &[0x31_2d5e, 0x31_2dcb],
    ),
    site(
        0x31_2de0,
        27,
        0x6697839d97f541ba,
        body!(records::update_ragdoll_from_cinfo),
        &[0x31_2dee, 0x31_2df6],
    ),
    site(
        0x31_2e00,
        469,
        0x85029a97b453cda8,
        body!(ragdoll::build_limits),
        &[0x31_2eec, 0x31_2fc9],
    ),
    site(
        0x31_2fe0,
        775,
        0x99399c9d736bec4c,
        body!(ragdoll::build_jacobian),
        &[
            0x31_3007, 0x31_3119, 0x31_325a, 0x31_3277, 0x31_328e, 0x31_32db,
        ],
    ),
    site(
        0x31_42c0,
        40,
        0xa307125bd7aeb253,
        body!(lifetime::delete_ragdoll),
        &[0x31_42c8, 0x31_42e2],
    ),
    site(
        0x31_4320,
        46,
        0x9434714f8d2930e2,
        body!(records::deactivator_cinfo),
        &[0x31_4328],
    ),
    site(
        0x31_4450,
        36,
        0xb2019b934a9e3c39,
        body!(records::get_deactivator_cinfo),
        &[],
    ),
    site(
        0x31_4480,
        36,
        0x19b13be22488a56d,
        body!(records::update_deactivator_from_cinfo),
        &[],
    ),
    site(
        0x31_44b0,
        196,
        0xaa1adedc3b191933,
        body!(deactivator::high_frequency),
        &[],
    ),
    site(
        0x31_4580,
        196,
        0xa092e478206ffc93,
        body!(deactivator::low_frequency),
        &[],
    ),
    site(
        0x31_4650,
        143,
        0x3ec196f261197e02,
        body!(deactivator::set_radius_sqrd),
        &[0x31_4674],
    ),
    site(
        0x31_4710,
        169,
        0x5d1aec4a45d034a4,
        body!(lifetime::construct_deactivator),
        &[0x31_47a3],
    ),
    site(
        0x31_47c0,
        109,
        0x028301198cee5a80,
        body!(lifetime::construct_deactivator_from_cinfo),
        &[],
    ),
    site(
        0x31_8e60,
        166,
        0x0bfdedfc35f83eee,
        body!(contacts::remove_contact_point),
        &[0x31_8e92, 0x31_8ea7, 0x31_8ebc, 0x31_8eca, 0x31_8ef3],
    ),
    site(
        0x31_8f10,
        23,
        0xd3d170993e53ea39,
        body!(contacts::get_contact_point),
        &[],
    ),
    site(
        0x31_8f30,
        26,
        0x856a2ff2fb02cf2e,
        body!(contacts::get_contact_point_properties),
        &[],
    ),
    site(
        0x31_8f50,
        79,
        0x29e19b78c77d7c08,
        body!(contacts::get_all_used_ids),
        &[0x31_8f82],
    ),
    site(
        0x31_8fa0,
        8,
        0x6422f56b3d0f330d,
        body!(contacts::get_all_contact_point_ids),
        &[],
    ),
    site(
        0x31_8fb0,
        204,
        0x0ed0cb72d1e534e1,
        body!(contacts::process_contact),
        &[0x31_9045, 0x31_905a, 0x31_906f],
    ),
    site(
        0x31_9080,
        24,
        0x776d862495c6ec9f,
        body!(lifetime::construct_factory),
        &[],
    ),
    site(
        0x31_90a0,
        107,
        0xe8a6d2c9043fb904,
        body!(lifetime::destruct_contact_mgr),
        &[0x31_90e8, 0x31_90f5],
    ),
    site(
        0x31_9110,
        118,
        0x5d233b999d0deafb,
        body!(lifetime::construct_contact_mgr),
        &[0x31_9146, 0x31_915e, 0x31_916a],
    ),
    site(
        0x31_91c0,
        109,
        0xafce22872cb004e6,
        body!(lifetime::create_contact_mgr),
        &[0x31_91fa, 0x31_9219],
    ),
    site(
        0x31_9280,
        13,
        0x2ab7e414a2b48677,
        body!(records::constraint_cinfo),
        &[],
    ),
    site(
        0x31_b960,
        13,
        0xa7a600fb5a1e895b,
        body!(records::update_from_cinfo),
        &[],
    ),
    site(
        0x31_b970,
        24,
        0xb97ad2f2f6bb0849,
        body!(records::get_cinfo),
        &[],
    ),
    site(
        0x31_b990,
        24,
        0x6d0678aab9561254,
        body!(constraint::entity_removed),
        &[],
    ),
    site(
        0x31_b9c0,
        31,
        0x4fb9d131bea323c4,
        body!(lifetime::delete_listener),
        &[0x31_b9d6],
    ),
    site(
        0x31_b9e0,
        204,
        0x56d367d3fa4b017a,
        body!(lifetime::destruct_constraint),
        &[
            0x31_ba22, 0x31_ba36, 0x31_ba4d, 0x31_ba5a, 0x31_ba6e, 0x31_ba85, 0x31_ba9b,
        ],
    ),
    site(
        0x31_bac0,
        97,
        0x91b67b42d64bfce6,
        body!(constraint::set_entity_a),
        &[0x31_bad8, 0x31_bae6, 0x31_bafa, 0x31_bb18],
    ),
    site(
        0x31_bb30,
        97,
        0x20f4a67f5636133d,
        body!(constraint::set_entity_b),
        &[0x31_bb48, 0x31_bb56, 0x31_bb6a, 0x31_bb88],
    ),
    site(
        0x31_bba0,
        40,
        0x5094256edf6476c3,
        body!(lifetime::delete_constraint),
        &[0x31_bba8, 0x31_bbc2],
    ),
    site(
        0x31_bbd0,
        130,
        0xafb88c02e5fcc8ff,
        body!(lifetime::construct_constraint),
        &[0x31_bc2c, 0x31_bc37],
    ),
    site(
        0x31_bc90,
        248,
        0xba7e9620a0200931,
        body!(contacts::free_contact_point),
        &[0x31_bd76],
    ),
    site(
        0x31_bd90,
        94,
        0x69a0d34d6c223cf5,
        body!(contacts::contact_constraint_info),
        &[],
    ),
    site(
        0x31_bdf0,
        40,
        0xbc501a136f8f70a1,
        body!(contacts::build_jacobian),
        &[0x31_be12],
    ),
    site(
        0x31_be20,
        87,
        0x1d3f5bf1628440f8,
        body!(contacts::new_id),
        &[0x31_be4d],
    ),
    site(
        0x31_be80,
        377,
        0x44dbfebb67203370,
        body!(contacts::allocate_contact_point),
        &[0x31_bed7, 0x31_bf08, 0x31_bf53, 0x31_bfef],
    ),
    site(
        0x31_c000,
        178,
        0x0258229d8d228097,
        body!(lifetime::construct_contact_constraint),
        &[],
    ),
    site(
        0x31_c0d0,
        40,
        0xd77bc094fd68c225,
        body!(lifetime::delete_contact_constraint),
        &[0x31_c0d8, 0x31_c0f2],
    ),
    site(
        0x31_f5e0,
        52,
        0xc901657d0069aec0,
        body!(records::init_header),
        &[],
    ),
    site(
        0x32_0290,
        43,
        0xdf61212491f3efd0,
        body!(records::add_callback),
        &[],
    ),
    site(
        0x37_5e68,
        39,
        0xbd85076decf1dce5,
        body!(lifetime::unwind_member),
        &[],
    ),
];
