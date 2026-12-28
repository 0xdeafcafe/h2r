//! Which fields are which shape, and what each hangs from. A field is here
//! only when the tag says where it is; one that is an angle or a distance with
//! no place of its own is in [`LEFT_OUT`] with the reason.

use crate::{Grip, Shape, V3};

type Group = [u8; 4];

/// What the numbers of a row are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Means {
    /// The least and the most it looks round.
    Turn,
    /// The least and the most it looks up.
    Tilt,
    /// How near, then how far off the way the marker faces, to either side.
    Entry,
    /// How wide, then how far. `whole` is a field that holds the angle from
    /// side to side, not from the middle.
    Cone { whole: bool },
    Ball,
    Offset,
}

impl Means {
    /// Its name to a program.
    pub fn id(self) -> &'static str {
        match self {
            Self::Turn => "turn",
            Self::Tilt => "tilt",
            Self::Entry => "entry",
            Self::Cone { .. } => "cone",
            Self::Ball => "ball",
            Self::Offset => "offset",
        }
    }
}

/// What a row's shape hangs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hangs {
    /// The model's first bone.
    Root,
    /// The model's first bone and the offset in this field of the tag.
    RootBy(&'static str),
    /// The marker the first of these fields beside it names, and the way of
    /// the one the first of the second names.
    Marker { at: &'static [&'static str], faces: &'static [&'static str] },
    /// The marker of the object's attachment that is this tag.
    Attached,
}

/// Fields that are one shape.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub groups: &'static [Group],
    /// The list its fields are in; empty for the tag's own.
    pub list: &'static str,
    pub fields: &'static [&'static str],
    pub means: Means,
    pub hangs: Hangs,
}

const UNITS: &[Group] = &[*b"vehi", *b"bipd"];
const OBJECTS: &[Group] = &[
    *b"vehi", *b"bipd", *b"weap", *b"eqip", *b"garb", *b"proj", *b"scen", *b"mach", *b"ctrl", *b"lifi", *b"ssce", *b"bloc", *b"crea",
];

const EYE: &[&str] = &["camera_marker_name", "seat_marker_name"];
const SEAT: &[&str] = &["seat_marker_name", "camera_marker_name"];
const DOOR: &[&str] = &["entry_marker_name"];
const OWN_EYE: &[&str] = &["camera_marker_name"];
const TARGET: &[&str] = &["marker"];

/// Every field that is a shape. What the engine does with each is in
/// docs/apps/studio/field-shapes.md.
pub const ROWS: &[Row] = &[
    Row { groups: UNITS, list: "seats", fields: &["yaw"], means: Means::Turn, hangs: Hangs::Marker { at: EYE, faces: SEAT } },
    Row { groups: UNITS, list: "seats", fields: &["pitch_range"], means: Means::Tilt, hangs: Hangs::Marker { at: EYE, faces: SEAT } },
    Row {
        groups: UNITS,
        list: "seats",
        fields: &["entry_radius", "entry_marker_cone_angle"],
        means: Means::Entry,
        hangs: Hangs::Marker { at: DOOR, faces: DOOR },
    },
    Row { groups: UNITS, list: "", fields: &["pitch_range"], means: Means::Tilt, hangs: Hangs::Marker { at: OWN_EYE, faces: OWN_EYE } },
    Row { groups: OBJECTS, list: "", fields: &["bounding_radius"], means: Means::Ball, hangs: Hangs::RootBy("bounding_offset") },
    Row { groups: OBJECTS, list: "", fields: &["bounding_offset"], means: Means::Offset, hangs: Hangs::Root },
    Row { groups: OBJECTS, list: "", fields: &["dynamic_light_sphere_offset"], means: Means::Offset, hangs: Hangs::Root },
    Row {
        groups: &[*b"hlmt"],
        list: "targets",
        fields: &["cone_angle"],
        means: Means::Cone { whole: false },
        hangs: Hangs::Marker { at: TARGET, faces: TARGET },
    },
    Row { groups: &[*b"hlmt"], list: "targets", fields: &["radius"], means: Means::Ball, hangs: Hangs::Marker { at: TARGET, faces: TARGET } },
    Row {
        groups: &[*b"ligh"],
        list: "",
        fields: &["field_of_view", "cutoff_distance"],
        means: Means::Cone { whole: true },
        hangs: Hangs::Attached,
    },
    Row { groups: &[*b"ligh"], list: "", fields: &["radius"], means: Means::Ball, hangs: Hangs::Attached },
];

/// Fields that are an angle or a distance of something, but no field says of
/// where, and why.
pub const LEFT_OUT: &[(&[Group], &[&str], &str)] = &[
    (
        &[*b"weap"],
        &["autoaim_angle", "autoaim_range", "aim_magnetism_angle", "aim_magnetism_range", "deviation_angle"],
        "It is measured from the eye of whoever holds the weapon, and the weapon names no marker for that",
    ),
    (
        &[*b"char"],
        &["look.maximum_aiming_deviation", "look.maximum_looking_deviation"],
        "It is measured from the way a body faces, and the character names no marker or bone for that",
    ),
    (UNITS, &["seats.entry_marker_facing_angle"], "It is how squarely the rider has to look at the entry marker, which is wherever the rider stands"),
    (UNITS, &["postures.pill_offset"], "The game does not say what it is measured from"),
    (OBJECTS, &["light_volume_radius"], "It makes the light's ball so many times bigger, and is no distance"),
];

/// The lists whose entries have shapes, and what one is called.
const LISTS: &[(&[Group], &str, &str)] =
    &[(UNITS, "seats", "This seat"), (&[*b"hlmt"], "targets", "This target"), (OBJECTS, "attachments", "This light")];

/// The lists of a tag of `group` whose entries have shapes, and what one is
/// called.
pub fn lists(group: Group) -> impl Iterator<Item = (&'static str, &'static str)> {
    LISTS.iter().filter(move |(groups, ..)| groups.contains(&group)).map(|(_, list, word)| (*list, *word))
}

/// The rows of `list` of a tag of `group`; an empty one is the tag's own.
pub fn rows(group: Group, list: &str) -> impl Iterator<Item = &'static Row> {
    ROWS.iter().filter(move |row| row.groups.contains(&group) && row.list == list)
}

/// The row that has the field at `place` (`seats.yaw`, with no numbers), and
/// which of its fields it is.
pub fn find(group: Group, place: &str) -> Option<(&'static Row, usize)> {
    let (list, name) = place.rsplit_once('.').unwrap_or(("", place));
    rows(group, list).find_map(|row| Some((row, row.fields.iter().position(|f| *f == name)?)))
}

/// Why the field at `place` has no shape, where it might be thought to.
pub fn why_not(group: Group, place: &str) -> Option<&'static str> {
    LEFT_OUT.iter().find(|(groups, fields, _)| groups.contains(&group) && fields.contains(&place)).map(|(.., why)| *why)
}

impl Row {
    /// How many numbers its field `n` has.
    pub fn count(&self, _n: usize) -> usize {
        match self.means {
            Means::Turn | Means::Tilt => 2,
            Means::Offset => 3,
            _ => 1,
        }
    }

    /// The shape its fields say, each as the tag stores it.
    pub fn shape(&self, fields: &[V3]) -> Shape {
        let one = |n: usize| fields.get(n).map(|v| v[0]);
        let first = fields.first().copied().unwrap_or_default();
        match self.means {
            Means::Turn => Shape::Turn { lo: first[0], hi: first[1] },
            Means::Tilt => Shape::Tilt { lo: first[0], hi: first[1] },
            Means::Entry => Shape::Entry { radius: first[0], half: one(1).unwrap_or(0.0) },
            Means::Cone { whole } => Shape::Cone { half: if whole { first[0] * 0.5 } else { first[0] }, reach: one(1) },
            Means::Ball => Shape::Ball { radius: first[0] },
            Means::Offset => Shape::Offset { by: first },
        }
    }

    /// Which of its fields `grip` changes, and which number of that.
    pub fn part(&self, grip: Grip) -> Option<(usize, usize)> {
        Some(match (self.means, grip) {
            (Means::Turn | Means::Tilt, Grip::Lo) => (0, 0),
            (Means::Turn | Means::Tilt, Grip::Hi) => (0, 1),
            (Means::Entry | Means::Ball, Grip::Radius) => (0, 0),
            (Means::Entry, Grip::Half) => (1, 0),
            (Means::Cone { .. }, Grip::Half) => (0, 0),
            (Means::Cone { .. }, Grip::Reach) if self.fields.len() > 1 => (1, 0),
            (Means::Offset, Grip::Axis(n)) if n < 3 => (0, usize::from(n)),
            _ => return None,
        })
    }

    /// What `grip` reads in the shape when the tag stores `v` for it.
    pub fn taken(&self, grip: Grip, v: f32) -> f32 {
        if self.means == (Means::Cone { whole: true }) && grip == Grip::Half { v * 0.5 } else { v }
    }

    /// The number of `grip` in `shape`, as the tag stores it.
    pub fn stored(&self, shape: &Shape, grip: Grip) -> Option<f32> {
        let v = shape.value(grip)?;
        Some(if self.means == (Means::Cone { whole: true }) && grip == Grip::Half { v * 2.0 } else { v })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seats_fields_are_found_and_a_weapons_aim_is_not() {
        assert_eq!(find(*b"vehi", "seats.yaw").map(|(row, n)| (row.means, n)), Some((Means::Turn, 0)));
        assert_eq!(find(*b"vehi", "seats.entry_marker_cone_angle").map(|(row, n)| (row.means, n)), Some((Means::Entry, 1)));
        assert_eq!(find(*b"bipd", "pitch_range").map(|(row, _)| row.list), Some(""));
        assert_eq!(find(*b"weap", "bounding_radius").map(|(row, _)| row.means), Some(Means::Ball));
        assert_eq!(find(*b"weap", "aim_magnetism_angle"), None);
        assert!(why_not(*b"weap", "aim_magnetism_angle").is_some());
        assert_eq!(why_not(*b"weap", "bounding_radius"), None);
    }

    #[test]
    fn what_a_row_reads_it_writes_back_in_the_same_place() {
        for row in ROWS {
            let fields: Vec<V3> = row.fields.iter().enumerate().map(|(n, _)| [0.25 + n as f32, 0.5, 0.75]).collect();
            let shape = row.shape(&fields);
            for &grip in shape.grips().iter().filter(|g| **g != Grip::Middle) {
                let (field, n) = row.part(grip).unwrap_or_else(|| panic!("{row:?} {grip:?}"));
                assert!(n < row.count(field));
                assert_eq!(row.stored(&shape, grip), Some(fields[field][n]), "{row:?} {grip:?}");
                assert_eq!(shape.value(grip), Some(row.taken(grip, fields[field][n])), "{row:?} {grip:?}");
            }
        }
    }

    #[test]
    fn no_field_is_both_a_shape_and_left_out() {
        for (groups, fields, why) in LEFT_OUT {
            assert!(!why.ends_with('.'));
            for (group, field) in groups.iter().flat_map(|g| fields.iter().map(move |f| (*g, *f))) {
                assert_eq!(find(group, field), None, "{field}");
            }
        }
    }
}
