//! Rules shared by multiplayer modes without a more specific override.

/// The base mode grants no overtime and leaves the caller's countdown intact.
pub fn time_left_in_ticks(remaining: i32) -> i32 {
    remaining
}

pub fn team_is_enemy(team: i16, other: i16) -> bool {
    team != other
}

/// The base mode has no per-player state slot. Its out flag is always set.
pub fn player_state_index() -> (Option<i32>, bool) {
    (None, true)
}

#[derive(Clone, Copy)]
pub enum PlayerTrait {
    ActiveCamo,
    ExtraDamage,
    DamageResistance,
}

/// The selected trait is the low bit. Keep the higher variant bits available
/// to consumers that need the packed field as well as the boolean.
pub struct TraitField(pub u32);

impl TraitField {
    pub fn enabled(&self) -> bool {
        self.0 & 1 != 0
    }
}

/// Unknown traits are absent even when there is no active variant to read.
pub fn test_trait<E>(
    id: i32,
    flags: impl FnOnce(PlayerTrait) -> Result<u32, E>,
) -> Result<Option<TraitField>, E> {
    let (which, bit) = match id {
        1 => (PlayerTrait::ActiveCamo, 2),
        2 => (PlayerTrait::ExtraDamage, 12),
        3 => (PlayerTrait::DamageResistance, 13),
        _ => return Ok(None),
    };
    Ok(Some(TraitField(flags(which)? >> bit)))
}
