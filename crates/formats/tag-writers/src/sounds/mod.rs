//! Build, read and merge the sound headers and gestalt of a map.

pub mod convert;
pub mod gestalt;
pub mod merge;
pub mod mouth;
pub mod payload;
pub mod repo;

pub use convert::{ConvertedSound, install_sounds};
pub use gestalt::SoundGestalt;
pub use merge::{MergeMap, Moved, merge_sound, transplant, transplant_from};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("map: {0}")]
    Map(#[from] map::Error),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Halo 2 class names by value (`None`: unused).
pub const H2_NAMES: [Option<&str>; 54] = {
    let mut n = [None; 54];
    n[0] = Some("projectile_impact");
    n[1] = Some("projectile_detonation");
    n[2] = Some("projectile_flyby");
    n[4] = Some("weapon_fire");
    n[5] = Some("weapon_ready");
    n[6] = Some("weapon_reload");
    n[7] = Some("weapon_empty");
    n[8] = Some("weapon_charge");
    n[9] = Some("weapon_overheat");
    n[10] = Some("weapon_idle");
    n[11] = Some("weapon_melee");
    n[12] = Some("weapon_animation");
    n[13] = Some("object_impacts");
    n[14] = Some("particle_impacts");
    n[18] = Some("unit_footsteps");
    n[19] = Some("unit_dialog");
    n[20] = Some("unit_animation");
    n[22] = Some("vehicle_collision");
    n[23] = Some("vehicle_engine");
    n[24] = Some("vehicle_animation");
    n[26] = Some("device_door");
    n[28] = Some("device_machinery");
    n[29] = Some("device_stationary");
    n[32] = Some("music");
    n[33] = Some("ambient_nature");
    n[34] = Some("ambient_machinery");
    n[36] = Some("huge_ass");
    n[37] = Some("object_looping");
    n[38] = Some("cinematic_music");
    n[45] = Some("cortana_mission");
    n[46] = Some("cortana_cinematic");
    n[47] = Some("mission_dialog");
    n[48] = Some("cinematic_dialog");
    n[49] = Some("scripted_cinematic_foley");
    n[50] = Some("game_event");
    n[51] = Some("ui");
    n[52] = Some("test");
    n[53] = Some("multilingual_test");
    n
};
