//! The light a level's own sky gives, for the clouds and the mist
//! (docs/engine/native-render/post/clouds.md, "A sky of the level's own").
//!
//! A level under a sky document has its sun or moon in its sky tag, which
//! says how strong the light on the ground is and where it stands. The
//! clouds and the mist are lit by the renderer, whose sun is white at the
//! hour the level was made for; this is what it takes in place of that. It
//! goes with the map's saved environment
//! ([`crate::environment::EnvDoc::own_light`]) and, one number at a time
//! ([`NAMES`]), to a renderer that runs. Game-neutral.

use serde_json::{Value, json};

/// Linear light, 1 on a white surface that shows white. Only of a sky whose
/// clock stands: a day that runs has the renderer's own sun and moon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnLight {
    /// The sun or the moon, whichever casts, as the ground gets it. Black
    /// with neither up.
    pub lamp: [f32; 3],
    /// The sky's light from above, and what comes from below.
    pub above: [f32; 3],
    pub below: [f32; 3],
    /// The share of the lamp the sky's painted clouds let through, which
    /// clouds over them do not lose.
    pub through: f32,
}

/// The numbers' `render.param` names, in [`OwnLight::values`]' order.
pub const NAMES: [&str; 10] = [
    "own.lamp.r", "own.lamp.g", "own.lamp.b", "own.above.r", "own.above.g", "own.above.b", "own.below.r", "own.below.g", "own.below.b", "own.through",
];

/// The brightest a number may be.
pub const MOST: f32 = 64.0;
/// The least of a lamp that is taken as let through.
const LEAST_THROUGH: f32 = 0.05;

impl OwnLight {
    pub fn values(&self) -> [f32; 10] {
        let ([a, b, c], [d, e, f], [g, h, i]) = (self.lamp, self.above, self.below);
        [a, b, c, d, e, f, g, h, i, self.through]
    }

    /// `None` when one of them is no number.
    pub fn of_values(v: [f32; 10]) -> Option<Self> {
        let light = Self { lamp: [v[0], v[1], v[2]], above: [v[3], v[4], v[5]], below: [v[6], v[7], v[8]], through: v[9] };
        light.check().is_ok().then_some(light)
    }

    pub fn check(&self) -> Result<(), String> {
        let good = self.values().iter().all(|v| v.is_finite() && (0.0..=MOST).contains(v)) && self.through <= 1.0;
        if good { Ok(()) } else { Err(format!("own_light: each colour is 0 to {MOST} and through 0 to 1")) }
    }

    /// The lamp over the painted clouds.
    pub fn over_clouds(&self) -> [f32; 3] {
        self.lamp.map(|v| v / self.through.clamp(LEAST_THROUGH, 1.0))
    }

    pub fn json(&self) -> Value {
        json!({"lamp": self.lamp, "above": self.above, "below": self.below, "through": self.through})
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let colour = |k: &str| -> Result<[f32; 3], String> {
            let parts: Vec<f32> = v[k].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|f| f as f32).collect();
            parts.try_into().map_err(|_| format!("own_light.{k} is three numbers"))
        };
        let through = v["through"].as_f64().ok_or("own_light.through is a number")? as f32;
        let light = Self { lamp: colour("lamp")?, above: colour("above")?, below: colour("below")?, through };
        light.check()?;
        Ok(light)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOON: OwnLight = OwnLight { lamp: [0.26, 0.12, 0.01], above: [0.02, 0.01, 0.04], below: [0.01, 0.0, 0.0], through: 0.5 };

    #[test]
    fn it_reads_back_from_a_file_and_from_its_numbers() {
        assert_eq!(OwnLight::from_json(&MOON.json()), Ok(MOON));
        assert_eq!(OwnLight::of_values(MOON.values()), Some(MOON));
        assert_eq!(NAMES.len(), MOON.values().len());
        assert!(OwnLight::from_json(&json!({"lamp": [1, 1]})).is_err());
        let mut unset = MOON.values();
        unset[4] = f32::NAN;
        assert_eq!(OwnLight::of_values(unset), None, "a renderer told of a part of it has none");
        assert!(OwnLight { through: 1.5, ..MOON }.check().is_err());
    }

    #[test]
    fn clouds_have_the_lamp_before_the_painted_ones_take_of_it() {
        assert_eq!(MOON.over_clouds(), MOON.lamp.map(|v| v / 0.5));
        assert!(OwnLight { through: 0.0, ..MOON }.over_clouds()[0].is_finite());
    }
}
