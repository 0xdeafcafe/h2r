//! The position and facing of a scenario netgame flag.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetpointPose {
    pub position: [f32; 3],
    pub facing: f32,
}

impl NetpointPose {
    pub const POSITION_OFFSETS: [u32; 3] = [0, 4, 8];
    /// Facing in radians counter-clockwise from +x.
    pub const FACING_OFFSET: u32 = 12;

    /// Read the position components in field order.
    pub fn read_position<E>(mut read: impl FnMut(u32) -> Result<f32, E>) -> Result<[f32; 3], E> {
        let [x, y, z] = Self::POSITION_OFFSETS;
        Ok([read(x)?, read(y)?, read(z)?])
    }

    pub fn read_facing<E>(read: impl FnOnce(u32) -> Result<f32, E>) -> Result<f32, E> {
        read(Self::FACING_OFFSET)
    }

    /// Read the pose prefix, preserving the bits of each field.
    pub fn position_and_facing<E>(mut read: impl FnMut(u32) -> Result<f32, E>) -> Result<Self, E> {
        Ok(Self {
            position: Self::read_position(&mut read)?,
            facing: Self::read_facing(read)?,
        })
    }
}
