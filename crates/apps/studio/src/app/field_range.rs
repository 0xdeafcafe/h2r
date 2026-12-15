//! A field's range from its definition (`min=`, `max=`, `step=`;
//! docs/formats/tags/tag-definitions.md, "Editor attributes";
//! docs/apps/studio/tag-editing.md, "Ranges"). The range is in the unit the
//! field is shown in: degrees for an angle, stored in radians. A value out
//! of range is flagged (`tag.fields` `out_of_range`) and refused by
//! `tag.set` unless forced; nothing clamps it.
use serde_json::{Value, json};
use tags::defs::Range;
use tags::registry::{Field, Kind};

use crate::fields::row::is_angle;

/// The bounds a float is compared at: a stored single read back (an angle
/// through degrees) differs from the number typed in the last places.
const PLACES: f64 = 1e4;

/// `f`'s range, when its definition gives one and it is a number.
pub fn of(f: &Field) -> Option<&Range> {
    f.range.as_ref().filter(|_| matches!(f.kind, Kind::Int { .. } | Kind::Float { .. }))
}

/// A stored number of `f` in the unit its range is in.
fn shown(f: &Field, stored: f64) -> f64 {
    match f.kind {
        Kind::Float { .. } => {
            let x = if is_angle(f) { f64::from((stored as f32).to_degrees()) } else { f64::from(stored as f32) };
            (x * PLACES).round() / PLACES
        }
        _ => stored,
    }
}

/// The first of the stored numbers `stored` (each component of an array)
/// outside `f`'s range, in the shown unit.
pub fn outside(f: &Field, stored: &[f64]) -> Option<f64> {
    let r = of(f)?;
    stored.iter().map(|&x| shown(f, x)).find(|&x| r.outside(x))
}

/// The range in words, with the unit: `0 to 1`, `at least -1`,
/// `-90 to 90 degrees`.
pub fn words(f: &Field) -> Option<String> {
    let r = of(f)?;
    let unit = f.unit.or(is_angle(f).then_some(tags::defs::Unit::Degrees));
    Some(r.words(unit))
}

/// Why writing the stored numbers `stored` to `f` is refused: one is out of
/// its range (`force` writes it anyway).
pub fn refusal(f: &Field, stored: &[f64]) -> Option<String> {
    let x = outside(f, stored)?;
    Some(format!(
        "{}: {x} is out of range: {} (force: true writes it anyway)",
        f.name,
        words(f).unwrap_or_default()
    ))
}

/// The numbers of a stored value as `tag.read` gives it: a number, or a
/// list of them.
pub fn numbers(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_f64).collect(),
        x => x.as_f64().into_iter().collect(),
    }
}

/// `f`'s range as the API gives it: `{min, max, step, unit, words}` (null
/// for a bound the definition leaves to the storage), else null.
pub fn json(f: &Field) -> Value {
    let Some(r) = of(f) else { return Value::Null };
    let unit = f.unit.map(|u| u.word()).or(is_angle(f).then_some("degrees"));
    json!({
        "min": r.min,
        "max": r.max,
        "step": r.step,
        "unit": unit,
        "words": words(f),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::registry::Hint;

    fn field(kind: Kind, unit: Option<tags::defs::Unit>, range: Range) -> Field {
        Field {
            offset: 0,
            name: "f".into(),
            section: String::new(),
            named: true,
            kind,
            meaning: String::new(),
            doc: None,
            applies: None,
            label: None,
            unit,
            reserved: false,
            axes: Vec::new(),
            view: None,
            range: Some(range),
        }
    }

    #[test]
    fn a_value_out_of_range_is_named_with_the_range_and_an_angle_compares_in_degrees() {
        let frac = field(
            Kind::Float { count: 1, hint: Hint::Plain },
            Some(tags::defs::Unit::Fraction),
            Range { min: Some(0.0), max: Some(1.0), step: None },
        );
        assert_eq!(outside(&frac, &[0.5]), None);
        // A single read back is in range at its bound.
        assert_eq!(outside(&frac, &[f64::from(1.0f32)]), None);
        assert_eq!(outside(&frac, &[1.5]), Some(1.5));
        let why = refusal(&frac, &[-0.25]).unwrap();
        assert!(why.contains("-0.25") && why.contains("0 to 1 fraction") && why.contains("force"), "{why}");
        assert_eq!(json(&frac)["max"], json!(1.0));

        let angle = field(
            Kind::Float { count: 1, hint: Hint::Angle },
            Some(tags::defs::Unit::Degrees),
            Range { min: Some(0.0), max: Some(180.0), step: None },
        );
        // pi as a single is a hair above 180 degrees: still in range.
        assert_eq!(outside(&angle, &[std::f64::consts::PI]), None);
        assert_eq!(outside(&angle, &[4.0]), Some(229.1831));
        assert_eq!(words(&angle).as_deref(), Some("0 to 180 degrees"));

        let index = field(
            Kind::Int { bytes: 2, signed: true, count: 1 },
            None,
            Range { min: Some(-1.0), max: None, step: None },
        );
        assert_eq!(outside(&index, &[-1.0]), None);
        assert_eq!(outside(&index, &[-2.0]), Some(-2.0));
        assert_eq!(json(&index)["max"], Value::Null);
        // An array: any component.
        let colour = field(
            Kind::Float { count: 3, hint: Hint::Colour },
            None,
            Range { min: Some(0.0), max: Some(1.0), step: None },
        );
        assert_eq!(outside(&colour, &[0.0, 2.0, 0.5]), Some(2.0));
    }
}
