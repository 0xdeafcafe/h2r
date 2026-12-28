//! Which picture a field has.

/// What a number is measured in, as far as a picture needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    None,
    Seconds,
    Ticks,
    Fraction,
    /// Stored in radians, shown in degrees.
    Angle,
    /// Degrees a second.
    Turning,
    Length,
    Other,
}

/// A field of numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Number<'a> {
    pub name: &'a str,
    /// How many numbers it has.
    pub count: usize,
    pub unit: Unit,
    /// The definition calls its two numbers a least and a most.
    pub ends: bool,
}

/// The picture of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Position,
    Radius,
    Range,
    Cone,
    Box,
    Times,
    Chance,
    Shares,
}

impl Kind {
    pub const ALL: [Self; 8] = [Self::Position, Self::Radius, Self::Range, Self::Cone, Self::Box, Self::Times, Self::Chance, Self::Shares];

    /// The word the agent API has for it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Position => "position",
            Self::Radius => "radius",
            Self::Range => "range",
            Self::Cone => "cone",
            Self::Box => "box",
            Self::Times => "times",
            Self::Chance => "chance",
            Self::Shares => "shares",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Position => "Position",
            Self::Radius => "Radius",
            Self::Range => "Range",
            Self::Cone => "Cone",
            Self::Box => "Box",
            Self::Times => "Times",
            Self::Chance => "Chance",
            Self::Shares => "Shares",
        }
    }

    /// The line under the picture.
    pub fn caption(self) -> &'static str {
        match self {
            Self::Position => "Drag the point. X, Y and Z follow",
            Self::Radius => "Drag the edge of the circle",
            Self::Range => "Two ends on one bar",
            Self::Cone => "From the middle line to the edge",
            Self::Box => "Drag a side or a corner",
            Self::Times => "One line of time for one thing",
            Self::Chance => "Filled as far as it goes",
            Self::Shares => "Every entry at once, by its part of the whole",
        }
    }
}

const POSITIONS: &[&str] = &["position", "translation", "offset", "center", "centre", "centroid", "point", "origin", "location"];
/// Words that make three numbers something other than a place.
const NO_PLACE: &[&str] = &["registration", "scale", "rotation", "direction", "normal", "vector", "axis", "velocity", "acceleration", "texture", "color", "colour", "inverse"];
const CONES: &[&str] = &["cone", "autoaim", "magnetism", "deviation", "spread", "error"];
const CHANCES: &[&str] = &["chance", "probability"];
const TIMES: &[&str] = &["time", "duration", "delay"];
/// Words after which a time is a rate, a count or a scale of one.
const NO_TIME: &[&str] = &["scale", "rate", "count", "fraction", "power", "percent", "exponent", "period"];

fn has(name: &str, words: &[&str]) -> bool {
    name.split('_').any(|w| words.contains(&w))
}

/// Which picture the field has; none when nothing says what it means.
/// `entry` is whether it is in an entry of a list, beside others.
pub fn meaning(f: &Number, entry: bool) -> Option<Kind> {
    let name = f.name;
    match f.count {
        1 => single(f, entry),
        2 if f.ends || name.ends_with("bounds") => Some(Kind::Range),
        2 if name.ends_with("_range") => Some(Kind::Range),
        3 if f.unit == Unit::Angle || f.unit == Unit::Turning => None,
        3 if name.ends_with("extents") && !name.contains("half") => Some(Kind::Box),
        3 if (name.ends_with("_box_min") || name.ends_with("_box_max")) => Some(Kind::Box),
        3 if has(name, POSITIONS) && !has(name, NO_PLACE) => Some(Kind::Position),
        // Three ranges, one for each axis.
        6 if name.ends_with("bounds") => Some(Kind::Box),
        _ => None,
    }
}

fn single(f: &Number, entry: bool) -> Option<Kind> {
    let name = f.name;
    if f.unit == Unit::Angle && has(name, CONES) {
        return Some(Kind::Cone);
    }
    // An angle is not a length, a chance or a time.
    if matches!(f.unit, Unit::Angle | Unit::Turning) {
        return None;
    }
    let last = name.rsplit('_').next().unwrap_or(name);
    if last == "radius" && matches!(f.unit, Unit::None | Unit::Length) {
        return Some(Kind::Radius);
    }
    if CHANCES.contains(&last) || name.ends_with("skip_fraction") {
        return Some(Kind::Chance);
    }
    if entry && name == "weight" {
        return Some(Kind::Shares);
    }
    let timed = matches!(f.unit, Unit::Seconds | Unit::Ticks);
    ((timed || TIMES.contains(&last) && f.unit == Unit::None) && !has(name, NO_TIME)).then_some(Kind::Times)
}

/// The words that name the lower and the upper of two fields.
const ENDS: [(&str, &str); 4] = [("minimum", "maximum"), ("min", "max"), ("lower", "upper"), ("inner", "outer")];

/// The field that is the other end of `name`, and whether `name` is the
/// upper one: `minimum_velocity` has `maximum_velocity`.
pub fn other_end(name: &str) -> Option<(String, bool)> {
    let swap = |from: &str, to: &str| {
        name.split('_').any(|w| w == from).then(|| name.split('_').map(|w| if w == from { to } else { w }).collect::<Vec<_>>().join("_"))
    };
    ENDS.iter().find_map(|(lo, hi)| swap(lo, hi).map(|n| (n, false)).or_else(|| swap(hi, lo).map(|n| (n, true))))
}

/// The fields of an object or a model whose numbers are in the model's own
/// space, so the model can be drawn under them. Any other place is drawn
/// alone: nothing says what it is measured from.
const ON_THE_MODEL: &[&str] = &["bounding_offset", "bounding_radius", "water_box_min", "water_box_max", "water_center_of_mass", "position_bounds"];

pub fn on_the_model(name: &str) -> bool {
    ON_THE_MODEL.contains(&name)
}

/// The names a circle's middle may have, beside its radius.
pub fn centres(radius: &str) -> [String; 3] {
    ["offset", "center", "position"].map(|word| match radius.strip_suffix("radius") {
        Some(before) => format!("{before}{word}"),
        None => word.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str, count: usize, unit: Unit) -> Option<Kind> {
        meaning(&Number { name, count, unit, ends: false }, false)
    }

    #[test]
    fn a_field_is_what_its_type_unit_and_name_say() {
        assert_eq!(of("translational_offset", 3, Unit::None), Some(Kind::Position));
        assert_eq!(of("bounding_radius", 1, Unit::Length), Some(Kind::Radius));
        assert_eq!(of("delay_bounds", 2, Unit::None), Some(Kind::Range));
        assert_eq!(of("autoaim_angle", 1, Unit::Angle), Some(Kind::Cone));
        assert_eq!(of("position_bounds", 6, Unit::None), Some(Kind::Box));
        assert_eq!(of("water_box_min", 3, Unit::None), Some(Kind::Box));
        assert_eq!(of("reload_time", 1, Unit::None), Some(Kind::Times));
        assert_eq!(of("melee_chance", 1, Unit::None), Some(Kind::Chance));
        assert_eq!(of("skip_fraction", 1, Unit::Fraction), Some(Kind::Chance));
        assert_eq!(of("pitch_range", 2, Unit::Angle), Some(Kind::Range));
        let two = Number { name: "combat_range", count: 2, unit: Unit::None, ends: true };
        assert_eq!(meaning(&two, false), Some(Kind::Range));
    }

    #[test]
    fn a_name_that_says_nothing_has_no_picture() {
        for (name, count, unit) in [
            ("value", 1, Unit::None),
            ("error_scale", 1, Unit::None),
            ("inverse_position", 3, Unit::None),
            ("rotation", 3, Unit::Angle),
            ("time_scale", 1, Unit::None),
            ("camera_field_of_view", 1, Unit::Angle),
            ("lod", 3, Unit::None),
            ("bounding_box_half_extents", 3, Unit::None),
            ("pair", 2, Unit::None),
        ] {
            assert_eq!(of(name, count, unit), None, "{name}");
        }
    }

    #[test]
    fn a_weight_is_a_share_only_in_a_list() {
        let weight = Number { name: "weight", count: 1, ..Number::default() };
        assert_eq!(meaning(&weight, true), Some(Kind::Shares));
        assert_eq!(meaning(&weight, false), None);
    }

    #[test]
    fn a_circle_finds_its_middle() {
        assert!(centres("bounding_radius").contains(&"bounding_offset".to_owned()));
        assert!(centres("bounding_sphere_radius").contains(&"bounding_sphere_center".to_owned()));
        assert!(on_the_model("water_box_min") && !on_the_model("position"));
    }

    #[test]
    fn two_limits_find_each_other() {
        assert_eq!(other_end("minimum_velocity"), Some(("maximum_velocity".into(), false)));
        assert_eq!(other_end("dual_error_angle_max"), Some(("dual_error_angle_min".into(), true)));
        assert_eq!(other_end("water_box_min"), Some(("water_box_max".into(), false)));
        assert_eq!(other_end("reload_time"), None);
        // Part of a word is not the word.
        assert_eq!(other_end("luminance"), None);
    }
}
