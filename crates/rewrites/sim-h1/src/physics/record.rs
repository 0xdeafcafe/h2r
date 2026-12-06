//! The mass point record (`0x130` bytes, one per `phys` mass point) that
//! `0x83970` clears and fills each tick and the integrator and the
//! structure collide read (docs/rewrites/h1-physics.md, "Vehicle step").
//! Every offset is the executable's (**E**, `0x83970`, `0x82380`).

/// The record's length.
pub const LEN: usize = 0x130;

/// Record flag bits (`+0x00`).
pub mod flag {
    /// The point's speed squared is under `1/900` (`0x842cc`).
    pub const SLOW: u32 = 1 << 0;
    /// The ground probe found the point inside a surface (`0x842e9`).
    pub const GROUND: u32 = 1 << 1;
    /// The surface is an object's, or a feature flagged so (`0x82453`).
    pub const FOREIGN: u32 = 1 << 2;
    /// The point is under water (`0x84305`).
    pub const WATER: u32 = 1 << 3;
    /// The antigravity ray hit (`0x844ca`).
    pub const HOVER: u32 = 1 << 4;
}

/// A friction term (`0x24` bytes): the force, and the parts of it along
/// and across the mass point's friction axis that `0x80f80` scales.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Friction {
    pub force: [f32; 3],
    pub parallel: [f32; 3],
    pub perpendicular: [f32; 3],
}

/// One mass point's record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Record {
    /// `+0x00`: [`flag`] bits.
    pub flags: u32,
    /// `+0x04`: the point in the world.
    pub position: [f32; 3],
    /// `+0x10`: its forward in the world.
    pub forward: [f32; 3],
    /// `+0x28`: its up in the world.
    pub up: [f32; 3],
    /// `+0x34`: the structure BSP leaf at the point (`0x17a8b0`), and
    /// `+0x38` its cluster; `0x58020` reads them for the water depth.
    pub leaf: u32,
    pub cluster: i16,
    /// `+0x3c`: the point from the centre of mass.
    pub offset: [f32; 3],
    /// `+0x48`: its velocity, `angular x offset + velocity`.
    pub velocity: [f32; 3],
    /// `+0x54`: the velocity along the ground surface (and the powered
    /// ground friction's push on it).
    pub tangent: [f32; 3],
    /// `+0x60`: the ground plane `normal . x = d` the probe found, or the
    /// probe's default (`0x1fb658`: `z = -256`).
    pub plane: [f32; 4],
    /// `+0x70`: the surface's Halo 1 material type, -1 for none.
    pub material: i16,
    /// `+0x74`: how far the point's sphere is inside the ground.
    pub depth: f32,
    /// `+0x7c`: how far the point is under water (`0x58020`).
    pub water_depth: f32,
    /// `+0x80`: the ground spring's force along the normal, and `+0x84`
    /// its vector.
    pub ground: f32,
    pub ground_force: [f32; 3],
    /// `+0x90`.
    pub ground_friction: Friction,
    /// `+0xb4`: the buoyancy, and `+0xb8` its vector `(0, 0, lift)`.
    pub lift: f32,
    pub lift_force: [f32; 3],
    /// `+0xc4`.
    pub water_friction: Friction,
    /// `+0xe8`.
    pub air_friction: Friction,
    /// `+0x10c`: the powered forces: water and air lift, thrust,
    /// antigravity.
    pub powered: [f32; 3],
    /// `+0x118`: the sum of the forces on the point, and `+0x124` its
    /// torque about the centre of mass.
    pub force: [f32; 3],
    pub torque: [f32; 3],
}

impl Record {
    /// The record's bytes as the executable holds them; the words
    /// `0x83970` never writes (`+0x1c..+0x28`, `+0x3a`, `+0x72`, `+0x78`)
    /// are its cleared zeros.
    pub fn to_bytes(&self) -> [u8; LEN] {
        let mut b = [0u8; LEN];
        let mut put = |at: usize, v: &[f32]| {
            for (i, f) in v.iter().enumerate() {
                b[at + 4 * i..at + 4 * i + 4].copy_from_slice(&f.to_le_bytes());
            }
        };
        put(0x04, &self.position);
        put(0x10, &self.forward);
        put(0x28, &self.up);
        put(0x3c, &self.offset);
        put(0x48, &self.velocity);
        put(0x54, &self.tangent);
        put(0x60, &self.plane);
        put(0x74, &[self.depth]);
        put(0x7c, &[self.water_depth, self.ground]);
        put(0x84, &self.ground_force);
        for (at, f) in [(0x90, &self.ground_friction), (0xc4, &self.water_friction), (0xe8, &self.air_friction)] {
            put(at, &f.force);
            put(at + 0xc, &f.parallel);
            put(at + 0x18, &f.perpendicular);
        }
        put(0xb4, &[self.lift]);
        put(0xb8, &self.lift_force);
        put(0x10c, &self.powered);
        put(0x118, &self.force);
        put(0x124, &self.torque);
        b[0..4].copy_from_slice(&self.flags.to_le_bytes());
        b[0x34..0x38].copy_from_slice(&self.leaf.to_le_bytes());
        b[0x38..0x3a].copy_from_slice(&self.cluster.to_le_bytes());
        b[0x70..0x72].copy_from_slice(&self.material.to_le_bytes());
        b
    }
}
