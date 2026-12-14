//! The movement model the nav links are generated for (docs/live/bots/
//! navigation/bots-perception-navigation.md, "Movement profile").
//!
//! A jump, a gap and a ledge are links only when the body can make them,
//! and what it can make is the match's movement model's: the jump
//! velocity and the gravity (the biped's `MovementTable`:
//! `sim_objects::steps`) and the run speed. A [`MovementProfile`] holds
//! those three. It sets the [`crate::nav::Build`] limits
//! ([`crate::nav::Build::for_profile`]) and keys the generated files: a
//! profile that is Halo 2's keeps `<map>.<bsp>.bots`, and any other gets
//! its own (`<map>-p<hash>.<bsp>.bots`), so two movement models never read
//! one mesh and two equal profiles share one.

use std::sync::Mutex;

/// Halo 2's measured jump: leaves at 3.08 units/s (`bounce_route::JUMP_VZ`).
pub const H2_JUMP_VELOCITY: f32 = 3.08;
/// Halo 2's gravity (units/s², `bounce_route::FALL_GRAVITY`).
pub const H2_GRAVITY: f32 = 4.15;
/// Halo 2's run speed (units/s, `bounce_route::RUN_SPEED`).
pub const H2_RUN_SPEED: f32 = 2.0;

/// Halo 1's jump: the cyborg's 0.07 a tick is 2.1 units a second
/// (`h1_objects::rebuild`, unscaled by gravity).
pub const H1_JUMP_VELOCITY: f32 = 2.1;
/// Halo 1's gravity over Halo 2's (`h1_sim::gravity::factor`, ten
/// thirteenths).
pub const H1_GRAVITY_SCALE: f32 = 10.0 / 13.0;

/// What a body's jump can reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementProfile {
    /// The vertical speed a jump leaves at (world units a second).
    pub jump_velocity: f32,
    /// The gravity it falls under (world units a second squared).
    pub gravity: f32,
    /// The running speed carried through the air (world units a second).
    pub run_speed: f32,
}

impl Default for MovementProfile {
    /// Halo 2's.
    fn default() -> Self {
        MovementProfile {
            jump_velocity: H2_JUMP_VELOCITY,
            gravity: H2_GRAVITY,
            run_speed: H2_RUN_SPEED,
        }
    }
}

/// `v` when finite and positive, else `fallback`.
fn positive(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

impl MovementProfile {
    /// A profile from the match's movement table: the jump velocity, the
    /// gravity scale over Halo 2's gravity, and the run speed. A value
    /// that is not a positive number is Halo 2's.
    pub fn new(jump_velocity: f32, gravity_scale: f32, run_speed: f32) -> Self {
        MovementProfile {
            jump_velocity: positive(jump_velocity, H2_JUMP_VELOCITY),
            gravity: H2_GRAVITY * positive(gravity_scale, 1.0),
            run_speed: positive(run_speed, H2_RUN_SPEED),
        }
    }

    /// The profile of the sandbox's movement model `word` (`halo1`, `halo2`,
    /// `halo3`; anything else is Halo 2's). Halo 1's are its own constants.
    /// Halo 3's are the match's movement table, `table` (its jump velocity
    /// and gravity scale; `None` when not read, as when building ahead of
    /// play, which assumes the Spartan's, Halo 2's numbers). The run speed
    /// is Halo 2's in every model.
    pub fn of_model(word: &str, table: Option<(f32, f32)>) -> Self {
        match word.trim().to_ascii_lowercase().as_str() {
            "halo1" => Self::new(H1_JUMP_VELOCITY, H1_GRAVITY_SCALE, H2_RUN_SPEED),
            "halo3" => table.map_or_else(Self::default, |(jump, scale)| {
                Self::new(jump, scale, H2_RUN_SPEED)
            }),
            _ => Self::default(),
        }
    }

    /// The jump's top over its takeoff.
    pub fn apex(&self) -> f32 {
        self.jump_velocity * self.jump_velocity / (2.0 * self.gravity)
    }

    /// The flight of a jump landing level with its takeoff, in seconds.
    pub fn air_time(&self) -> f32 {
        2.0 * self.jump_velocity / self.gravity
    }

    /// How far a running jump carries over level ground.
    pub fn reach(&self) -> f32 {
        self.run_speed * self.air_time()
    }

    /// The numbers to the millimetre (so float noise does not make two
    /// profiles): what equality and the hash go by.
    fn quantised(&self) -> [i32; 3] {
        [self.jump_velocity, self.gravity, self.run_speed].map(|v| (v * 1000.0).round() as i32)
    }

    /// Whether it is Halo 2's, the one the unkeyed file names are for.
    pub fn is_default(&self) -> bool {
        self.quantised() == Self::default().quantised()
    }

    /// Equal profiles (to the millimetre) have one hash.
    pub fn hash(&self) -> u32 {
        let mut h: u32 = 0x811c_9dc5;
        for q in self.quantised() {
            for b in q.to_le_bytes() {
                h ^= u32::from(b);
                h = h.wrapping_mul(0x0100_0193);
            }
        }
        h
    }

    /// The name a map's files are made under: the map's own for Halo 2's
    /// profile, else with `-p<hash>` after it.
    pub fn keyed(&self, map: &str) -> String {
        if self.is_default() {
            map.to_owned()
        } else {
            format!("{map}-p{:08x}", self.hash())
        }
    }
}

/// The profile the match runs under: the files the bots read and write
/// are keyed by it ([`crate::cache::file_name`]) and the links are made
/// for it. Halo 2's until [`set_active`].
static ACTIVE: Mutex<Option<MovementProfile>> = Mutex::new(None);

/// The match's profile.
pub fn active() -> MovementProfile {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

/// Sets the match's profile, from its sandbox's movement model; set it
/// before the map's data is asked for.
pub fn set_active(profile: MovementProfile) {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(profile);
}

#[cfg(test)]
mod tests;
