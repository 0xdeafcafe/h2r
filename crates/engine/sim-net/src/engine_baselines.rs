//! Initial replication state before the first game engine update.

use crate::globals::Common;
use crate::player::PlayerFields;

/// Start at normal speed with no referenced player.
pub fn player(normal_speed: f32) -> PlayerFields {
    PlayerFields {
        f14: normal_speed,
        d1c: -1,
        ..PlayerFields::default()
    }
}

/// No entries are present yet. Each absent entry has the same sentinel
/// as an omitted entry in the shared globals decoder.
pub fn global() -> Common {
    Common {
        wa: [-1; 9],
        ..Common::default()
    }
}
