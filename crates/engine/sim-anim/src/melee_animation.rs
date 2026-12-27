//! Animation selection for the melee character-physics mode.

use std::cmp::Ordering;

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum AnimationOverride {
    Melee = 4,
}

/// Inputs and output of the melee animation selection. An unordered
/// comparison is represented by `None`.
pub trait MeleeAnimation {
    type Error;

    fn enabled(&mut self) -> Result<bool, Self::Error>;
    fn progress_against_minimum(&mut self) -> Result<Option<Ordering>, Self::Error>;
    fn set_override(&mut self, animation: AnimationOverride) -> Result<(), Self::Error>;
}

pub fn update_animation<M: MeleeAnimation>(melee: &mut M) -> Result<(), M::Error> {
    if melee.enabled()?
        && matches!(
            melee.progress_against_minimum()?,
            Some(Ordering::Equal | Ordering::Greater)
        )
    {
        melee.set_override(AnimationOverride::Melee)?;
    }
    Ok(())
}
