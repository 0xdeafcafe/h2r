//! How the light kept with a level's plants is shown while the view's
//! exposure moves (docs/engine/native-render/objects/native-decorators.md).
//!
//! A plant's light is a colour on the screen, fixed when its level was
//! made. A level whose camera moves its exposure installs a [`Curve`]: the
//! stops the view is from the ones its plants were made at, and how the
//! level's tone curve shows them. No curve: the plants draw as kept, which
//! is every level of Halo 2. Nothing the sim reads.

use std::sync::Mutex;

/// Steps of the curve, light 0 to 1.
const STEPS: usize = 64;

/// The kept light to the light to draw, by even steps of the kept one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve([f32; STEPS + 1]);

impl Curve {
    /// The curve of `shown`, taken at each step.
    pub fn of(shown: impl Fn(f32) -> f32) -> Self {
        Self(std::array::from_fn(|i| shown(i as f32 / STEPS as f32)))
    }

    /// The light a plant kept at `light` draws with.
    pub fn at(&self, light: f32) -> f32 {
        let x = light.clamp(0.0, 1.0) * STEPS as f32;
        let i = (x as usize).min(STEPS - 1);
        self.0[i] + (self.0[i + 1] - self.0[i]) * (x - i as f32)
    }
}

static CURVE: Mutex<Option<Curve>> = Mutex::new(None);

/// Draws the plants with `curve` from the next view on.
pub fn set(curve: Curve) {
    *CURVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(curve);
}

/// The curve in use.
pub fn now() -> Option<Curve> {
    *CURVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A map load or a checkpoint revert: the next level says its own.
pub fn retire() {
    *CURVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_goes_straight_between_its_steps_and_holds_its_ends() {
        let c = Curve::of(|x| 2.0 * x);
        for (light, drawn) in [(0.0, 0.0), (0.3, 0.6), (1.0, 2.0), (1.5, 2.0), (-1.0, 0.0)] {
            assert!((c.at(light) - drawn).abs() < 1e-5, "{light}: {}", c.at(light));
        }
    }
}
