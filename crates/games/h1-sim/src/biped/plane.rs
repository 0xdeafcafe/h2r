//! The stand-in stages the oracle (level 4) and the unit tests run the
//! biped step with: not Halo 1's. The move is a free plane: the position
//! takes the velocity, an airborne biped takes Halo 1's gravity, and one
//! that reaches the plane stops on it and is no longer airborne. Halo 1's
//! physics and move are slice 14 (docs/games/h1/physics.md, "Slices").

use super::{Biped, Definition, Requests, Stages, flag};
use crate::physics::GRAVITY;
use crate::world::World;

/// A free plane at `height`, and the answers of the host's stages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FreePlane {
    pub height: f32,
    /// What the unit animation update answers this tick: whether the jump
    /// launches.
    pub jump: bool,
    /// The contact points a jump played its effect at, in order.
    pub effects: Vec<u16>,
    /// The requests the last tick left.
    pub requests: Requests,
}

impl FreePlane {
    pub fn new(height: f32) -> Self {
        FreePlane { height, ..FreePlane::default() }
    }

    /// The free plane's move of `b` for one tick.
    pub fn advance(&self, b: &mut Biped) {
        let f = &mut b.frame;
        if b.state.flags & flag::AIRBORNE != 0 {
            f.velocity[2] -= GRAVITY;
        }
        for i in 0..3 {
            f.position[i] += f.velocity[i];
        }
        if f.position[2] <= self.height {
            f.position[2] = self.height;
            f.velocity[2] = f.velocity[2].max(0.0);
            b.state.flags &= !flag::AIRBORNE;
        }
    }
}

impl Stages for FreePlane {
    fn seated(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Err(super::SEATED)
    }
    fn physics(&mut self, b: &mut Biped, _: &Definition, requests: &mut Requests, _: &mut dyn World) -> Result<(), &'static str> {
        self.advance(b);
        self.requests = *requests;
        Ok(())
    }
    fn after(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Ok(())
    }
    fn animation(&mut self, _: &mut Biped, _: &Requests) -> Result<bool, &'static str> {
        Ok(std::mem::take(&mut self.jump))
    }
    fn actor_jump(&mut self, _: u32, _: f32, _: bool, _: &mut [f32; 3]) {}
    fn jump_effect(&mut self, contact: u16) {
        self.effects.push(contact);
    }
    fn contact_effect(&mut self, _: u16, _: u16) {}
    fn ragdoll(&mut self, _: &Biped) {}
    fn melee_start(&mut self, _: &Biped) -> Option<[u8; 2]> {
        None
    }
    fn melee_strike(&mut self, _: &Biped) {}
    fn actor_fall(&mut self, _: &Biped, _: u32) {}
    fn remove(&mut self, _: &Biped) {}
    fn vehicle_callout(&mut self, _: &Biped, _: u32) {}
    fn exit_seat(&mut self, _: &Biped) {}
    fn eject(&mut self, _: &Biped) {}
}
