//! Vertex input assignments shared by particles in a draw group.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParticleRegisters {
    pub direction: u32,
    pub frame_fade: u32,
    pub primary_texcoord: u32,
    pub center: u32,
    pub scale_and_rotation: u32,
    pub corner_expand: u32,
    pub secondary_texcoord: u32,
    pub color: u32,
}

pub const fn group_registers() -> ParticleRegisters {
    ParticleRegisters {
        direction: 1,
        frame_fade: 2,
        primary_texcoord: 3,
        center: 4,
        scale_and_rotation: 5,
        corner_expand: 6,
        secondary_texcoord: 7,
        color: 8,
    }
}
