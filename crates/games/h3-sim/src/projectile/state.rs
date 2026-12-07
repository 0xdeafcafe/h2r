//! What a Halo 3 projectile keeps outside Halo 2's projectile body
//! (docs/games/h3/weapon-sim.md, slice 7), in the world's `H3` section: the
//! spawn's spin draw, whether it has bounced or stuck, how long it has been
//! stuck, and the settling the spike carries after it attaches.

use sim_objects::projectile_steps::Vec3;
use sim_world::{Reader, RestoreError, Writer};

/// One projectile's state, started on its first step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileState {
    /// The projectile's salted handle.
    pub handle: u32,
    /// The spin in flight, rad/s, drawn once between the block's bounds.
    pub spin: f32,
    /// A hit has happened (the firebomb's "timer after first bounce").
    pub bounced: bool,
    /// The hit was this last one: the next fuse tick reads the speed it
    /// left with against `minimum_velocity` once (`0x82341d94`: the test
    /// follows the bounce's reflection), then clears it. Stored in bit 1 of
    /// the `bounced` byte.
    pub fresh: bool,
    /// The spike has stuck.
    pub attached: bool,
    /// Ticks since it stuck.
    pub attached_ticks: u32,
    /// Ticks the projectile has been at rest.
    pub rest_ticks: u32,
    /// The direction the stuck nose settles toward (into the surface).
    pub target: Vec3,
    /// The settling's angular speed, rad/s.
    pub omega: f32,
    /// The object the spike stuck to, all ones for the level.
    pub object: u32,
    /// Where it stuck, in that object's frame (forward, left, up).
    pub local: Vec3,
}

/// No object: the spike stuck to the level, or has not stuck.
pub const NO_OBJECT: u32 = u32::MAX;

impl ProjectileState {
    /// A projectile on its first step, flying with `spin`.
    pub fn new(handle: u32, spin: f32) -> Self {
        ProjectileState {
            handle,
            spin,
            bounced: false,
            fresh: false,
            attached: false,
            attached_ticks: 0,
            rest_ticks: 0,
            target: [0.0; 3],
            omega: 0.0,
            object: NO_OBJECT,
            local: [0.0; 3],
        }
    }

    /// The spawn's draw for `handle`, in `[0, 1)`: a fixed hash, so the draw
    /// is the same on every machine without the shared random stream.
    pub fn roll(handle: u32) -> f32 {
        let h = handle.wrapping_mul(0x9e37_79b1) ^ (handle >> 15);
        (h.wrapping_mul(0x85eb_ca6b) >> 8) as f32 / (1u32 << 24) as f32
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u32(self.spin.to_bits());
        w.u8(u8::from(self.bounced) | u8::from(self.fresh) << 1);
        w.u8(u8::from(self.attached));
        w.u32(self.attached_ticks);
        w.u32(self.rest_ticks);
        for c in self.target {
            w.u32(c.to_bits());
        }
        w.u32(self.omega.to_bits());
        w.u32(self.object);
        for c in self.local {
            w.u32(c.to_bits());
        }
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let handle = r.u32()?;
        let spin = f32::from_bits(r.u32()?);
        let hit = r.u8()?;
        let bounced = flag(hit & 1)?;
        let fresh = flag(hit >> 1)?;
        let attached = flag(r.u8()?)?;
        let attached_ticks = r.u32()?;
        let rest_ticks = r.u32()?;
        let mut target = [0.0f32; 3];
        for c in &mut target {
            *c = f32::from_bits(r.u32()?);
        }
        let omega = f32::from_bits(r.u32()?);
        let object = r.u32()?;
        let mut local = [0.0f32; 3];
        for c in &mut local {
            *c = f32::from_bits(r.u32()?);
        }
        Ok(ProjectileState { handle, spin, bounced, fresh, attached, attached_ticks, rest_ticks, target, omega, object, local })
    }
}

fn flag(b: u8) -> Result<bool, RestoreError> {
    match b {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "a projectile flag past 1" }),
    }
}
