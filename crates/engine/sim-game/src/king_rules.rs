//! King of the Hill rules that override the base mode.

use crate::default_rules::{PlayerTrait, TraitField};

/// A player whose hill counter (player `+0x1b8`) is positive takes the
/// mode's hill traits. Otherwise the variant's own traits apply.
pub fn has_hill_traits(hill_counter: i16) -> bool {
    hill_counter > 0
}

/// The hill traits are packed separately from the variant's traits. Unknown
/// traits are absent even when there is no active variant to read.
pub fn test_hill_trait<E>(
    id: i32,
    flags: impl FnOnce(PlayerTrait) -> Result<u32, E>,
) -> Result<Option<TraitField>, E> {
    let (which, bit) = match id {
        1 => (PlayerTrait::ActiveCamo, 4),
        2 => (PlayerTrait::ExtraDamage, 2),
        3 => (PlayerTrait::DamageResistance, 3),
        _ => return Ok(None),
    };
    Ok(Some(TraitField(flags(which)? >> bit)))
}
