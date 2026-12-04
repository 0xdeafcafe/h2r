//! The rules VM's inputs for the medal chain's physics events
//! (docs/formats/rules/rules-world-api.md, "Physics"). They sit beside the
//! chain so its twin test (`bounce_model_twin.rs`) and the rules host
//! (`rules::world::physics`, which re-exports them) share one conversion.

use ::rules::Input;

use super::Physics;

/// A 16.16 value for a world coordinate; a coordinate that is not finite
/// reads 0, and one outside the range saturates.
pub fn to_fixed(v: f32) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    (f64::from(v) * 65536.0)
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// A speed (units/s) as a `fixed` rounded up to the next 1/65536: for any
/// constant `c` a script can write, `speed > c` reads as `v > c` does. A
/// speed that is not finite reads 0.
pub fn to_fixed_up(v: f32) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    (f64::from(v) * 65536.0)
        .ceil()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// The VM's input for player `slot`'s physics event `p`.
pub fn input(slot: u8, p: Physics) -> Input {
    match p {
        Physics::Touchdown { down, up } => Input::Touchdown {
            player: slot,
            down: to_fixed(down),
            up: to_fixed(up),
        },
        Physics::Launch { spot, speed } => Input::Launch {
            player: slot,
            spot,
            speed: to_fixed_up(speed),
        },
        Physics::Grounded => Input::Grounded(slot),
    }
}
