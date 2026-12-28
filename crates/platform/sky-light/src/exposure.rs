//! A map's adaptive exposure under Dynamic lighting, as saved with the map
//! (docs/engine/native-render/lighting/adaptive-exposure.md): where the
//! frame's brightness is steered to, how far the exposure may move by day
//! and by night, and how fast. It is the `"exposure"` object of the map's
//! environment ([`crate::environment::EnvDoc::exposure`]).
//!
//! Stops are powers of two of the light, 0 the exposure the retail-matched
//! Dynamic light draws with.

use serde_json::{Value, json};

/// The log2 mean luminance the exposure steers the frame to (a quarter).
pub const TARGET: f32 = -2.0;
/// The day's bounds on the exposure, in stops: about half a stop either way.
pub const DAY_MIN: f32 = -0.5;
pub const DAY_MAX: f32 = 0.5;
/// The night's bounds, which a dark sun widens to.
pub const NIGHT_MIN: f32 = -1.0;
// Keep shaded rooms below their daylight brightness as the eye adapts.
pub const NIGHT_MAX: f32 = 0.75;
/// The largest share of the way to the target the exposure moves a tick
/// (30 a second).
pub const RATE: f32 = 0.02;
/// The stops the dials may take, and the target's range.
pub const STOPS_MAX: f32 = 6.0;
pub const TARGET_MIN: f32 = -8.0;
pub const TARGET_MAX: f32 = 0.0;
pub const RATE_MIN: f32 = 0.001;
pub const RATE_MAX: f32 = 0.2;

/// The adaptive exposure's settings of a map.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExposureDoc {
    /// The log2 mean luminance the frame is steered to, -8 to 0.
    pub target: f32,
    /// By day, the least and most stops, each within +-[`STOPS_MAX`].
    pub day_min: f32,
    pub day_max: f32,
    /// By night, the least and most stops.
    pub night_min: f32,
    pub night_max: f32,
    /// The largest share of the way to the target a tick moves, 0.001 to 0.2.
    pub rate: f32,
}

impl Default for ExposureDoc {
    fn default() -> Self {
        Self { target: TARGET, day_min: DAY_MIN, day_max: DAY_MAX, night_min: NIGHT_MIN, night_max: NIGHT_MAX, rate: RATE }
    }
}

impl ExposureDoc {
    pub fn json(&self) -> Value {
        json!({
            "target": self.target,
            "day_min": self.day_min,
            "day_max": self.day_max,
            "night_min": self.night_min,
            "night_max": self.night_max,
            "rate": self.rate,
        })
    }

    /// A doc from its JSON (a missing field is the default's), checked.
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let Value::Object(m) = v else { return Err("exposure is an object".into()) };
        const KEYS: [&str; 6] = ["target", "day_min", "day_max", "night_min", "night_max", "rate"];
        if let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!("exposure.{k} is not a field ({})", KEYS.join(", ")));
        }
        let d = Self::default();
        let num = |k: &str, or: f32| -> Result<f32, String> {
            match m.get(k) {
                None | Some(Value::Null) => Ok(or),
                Some(x) => x.as_f64().map(|f| f as f32).ok_or_else(|| format!("exposure.{k} is a number")),
            }
        };
        let day_max = num("day_max", d.day_max)?;
        let doc = Self {
            target: num("target", d.target)?,
            day_min: num("day_min", d.day_min)?,
            day_max,
            night_min: num("night_min", d.night_min)?,
            night_max: num("night_max", d.night_max.max(day_max))?,
            rate: num("rate", d.rate)?,
        };
        doc.check()?;
        Ok(doc)
    }

    /// Every field finite and in its range, each min at most its max, and
    /// the night's band holding the day's.
    pub fn check(&self) -> Result<(), String> {
        let stops = |k: &str, v: f32| {
            if v.is_finite() && v.abs() <= STOPS_MAX { Ok(()) } else { Err(format!("exposure.{k} is -{STOPS_MAX} to {STOPS_MAX} stops")) }
        };
        if !(self.target.is_finite() && (TARGET_MIN..=TARGET_MAX).contains(&self.target)) {
            return Err(format!("exposure.target is {TARGET_MIN} to {TARGET_MAX}"));
        }
        stops("day_min", self.day_min)?;
        stops("day_max", self.day_max)?;
        stops("night_min", self.night_min)?;
        stops("night_max", self.night_max)?;
        if self.day_min > self.day_max || self.night_min > self.night_max {
            return Err("exposure: a min is at most its max".into());
        }
        if self.night_min > self.day_min || self.night_max < self.day_max {
            return Err("exposure: the night's band holds the day's".into());
        }
        if !(self.rate.is_finite() && (RATE_MIN..=RATE_MAX).contains(&self.rate)) {
            return Err(format!("exposure.rate is {RATE_MIN} to {RATE_MAX}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_pass_and_a_doc_round_trips() {
        let d = ExposureDoc::default();
        d.check().unwrap();
        assert_eq!(ExposureDoc::from_json(&d.json()).unwrap(), d);
        let doc = ExposureDoc { target: -3.0, day_max: 0.75, night_max: 4.0, rate: 0.05, ..d };
        assert_eq!(ExposureDoc::from_json(&doc.json()).unwrap(), doc);
        assert_eq!(ExposureDoc::from_json(&json!({})).unwrap(), d, "a missing field is the default's");
    }

    #[test]
    fn night_adaptation_preserves_the_difference_between_sunlight_and_shade() {
        let d = ExposureDoc::default();
        assert!(2.0_f32.powf(d.night_max - d.day_max) * 0.5 < 1.0);
        let wide = ExposureDoc::from_json(&json!({"day_max": 1.5})).unwrap();
        assert_eq!(wide.night_max, wide.day_max);
        assert_eq!(ExposureDoc::from_json(&json!({"night_max": 3.0})).unwrap().night_max, 3.0);
    }

    #[test]
    fn out_of_range_dials_are_refused() {
        for bad in [
            json!({"target": 1.0}),
            json!({"day_min": 1.0, "day_max": 0.5}),
            json!({"night_max": 0.25}),
            json!({"day_max": 7.0}),
            json!({"rate": 0.0}),
            json!({"rate": 1.0}),
            json!({"speed": 1.0}),
            json!({"target": "dim"}),
        ] {
            assert!(ExposureDoc::from_json(&bad).is_err(), "{bad}");
        }
        assert!(ExposureDoc::from_json(&json!(3)).is_err());
    }
}
