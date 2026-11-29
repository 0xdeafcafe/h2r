//! Retail director record layout for the mode query. Guest-free, so it
//! builds without `runtime-glue`; `sim_seats::camera_mode` re-exports it.

use sim_players::seats::camera_mode::DirectorKind;

pub const CAMERAS: u32 = 0x004e_8c44;
pub const CAMERA_LEN: u32 = 0x140;
pub const BLEND_FIRST_PERSON: u32 = 0x0045_dbd8;
pub const FLYING_MODE: u32 = 0x0051_ec10;

pub fn director_kind(callback: u32) -> DirectorKind {
    match callback {
        0x0023_c110 => DirectorKind::FirstPerson,
        0x0023_cbb0 => DirectorKind::Following,
        0x0016_c840 => DirectorKind::Dead,
        0x0023_d090 => DirectorKind::Flying,
        _ => DirectorKind::Other,
    }
}
