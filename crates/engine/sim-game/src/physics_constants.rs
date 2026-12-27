//! The physics constants a map starts with.
//!
//! The block holds three scalars, a velocity frame of three floats and a
//! tick. A reset copies the scalar and velocity defaults and clears the tick.

/// Byte offsets of the scalars, gravity first.
pub const SCALARS: [u32; 3] = [0x0, 0x4, 0x8];
/// Byte offset of the velocity frame.
pub const VELOCITY_FRAME: u32 = 0xc;
/// Byte offset of the tick.
pub const TICK: u32 = 0x18;

/// Where the defaults come from and where the block is written. Values pass
/// through as float bits.
pub trait Constants {
    type Error;

    /// The default for the scalar at `SCALARS[index]`.
    fn scalar_default(&mut self, index: usize) -> Result<u32, Self::Error>;

    /// One axis of the default velocity frame.
    fn velocity_default(&mut self, axis: usize) -> Result<u32, Self::Error>;

    /// Stores a word of the block.
    fn set(&mut self, offset: u32, bits: u32) -> Result<(), Self::Error>;
}

/// Puts every constant back to its default.
pub fn reset<C: Constants>(constants: &mut C) -> Result<(), C::Error> {
    for (index, offset) in SCALARS.into_iter().enumerate() {
        let bits = constants.scalar_default(index)?;
        constants.set(offset, bits)?;
    }
    constants.set(TICK, 0)?;
    for (axis, offset) in (0..3).zip((VELOCITY_FRAME..).step_by(4)) {
        let bits = constants.velocity_default(axis)?;
        constants.set(offset, bits)?;
    }
    Ok(())
}
