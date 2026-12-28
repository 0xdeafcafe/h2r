//! How a map's whole picture is drawn under Dynamic lighting: its contrast
//! and how strong its colours are (docs/engine/native-render/post/glamour.md,
//! "A map's own contrast and colour"). It goes with the map's saved
//! environment ([`crate::environment::EnvDoc::grade`]) and, one number at a
//! time ([`NAMES`]), to a renderer that runs. Game-neutral.

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    /// How much of an S curve there is: 0 is none, which is retail's.
    pub contrast: f32,
    /// How strong colours are: 1 is as they are, which is retail's.
    pub colour: f32,
}

/// The numbers' `render.param` names: the contrast and the colour.
pub const NAMES: [&str; 2] = ["grade.contrast", "grade.colour"];
/// The least and the most of each.
pub const CONTRAST: [f32; 2] = [0.0, 0.5];
pub const COLOUR: [f32; 2] = [0.5, 1.3];

impl Default for Grade {
    fn default() -> Self {
        Self { contrast: 0.0, colour: 1.0 }
    }
}

impl Grade {
    pub fn check(&self) -> Result<(), String> {
        let within = |v: f32, [least, most]: [f32; 2]| (least..=most).contains(&v);
        if within(self.contrast, CONTRAST) && within(self.colour, COLOUR) {
            return Ok(());
        }
        let ([a, b], [c, d]) = (CONTRAST, COLOUR);
        Err(format!("grade.contrast is {a} to {b} and grade.colour {c} to {d}"))
    }

    pub fn json(&self) -> Value {
        json!({"contrast": self.contrast, "colour": self.colour})
    }

    /// A field that is missing is retail's.
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let Value::Object(fields) = v else { return Err("grade is an object".into()) };
        if let Some(k) = fields.keys().find(|k| !["contrast", "colour"].contains(&k.as_str())) {
            return Err(format!("grade.{k} is not a field (contrast, colour)"));
        }
        let number = |k: &str, or: f32| match fields.get(k) {
            None | Some(Value::Null) => Ok(or),
            Some(x) => x.as_f64().map(|f| f as f32).ok_or_else(|| format!("grade.{k} is a number")),
        };
        let retail = Self::default();
        let grade = Self { contrast: number("contrast", retail.contrast)?, colour: number("colour", retail.colour)? };
        grade.check()?;
        Ok(grade)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_back_and_refuses_what_is_out_of_range() {
        let grade = Grade { contrast: 0.2, colour: 0.9 };
        assert_eq!(Grade::from_json(&grade.json()), Ok(grade));
        assert_eq!(Grade::from_json(&json!({})), Ok(Grade::default()));
        for bad in [json!({"contrast": 0.9}), json!({"colour": 0.0}), json!({"color": 1.0}), json!(1)] {
            assert!(Grade::from_json(&bad).is_err(), "{bad}");
        }
        assert!(Grade { contrast: f32::NAN, colour: 1.0 }.check().is_err());
    }
}
