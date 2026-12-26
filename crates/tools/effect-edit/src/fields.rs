//! The effect's fields by name, and the plain ones a person sets.

use serde::{Deserialize, Serialize};
use tags::defs::{Record, Str, Target, Val};

use crate::view::List;
use crate::{Result, refuse};

/// The value of a plain field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plain {
    Number(f32),
    /// A whole number, or a choice by its place in [`Field::choices`].
    Whole(i64),
    /// Several numbers in a row, such as a least and a most.
    Numbers(Vec<f32>),
    /// The bits that are set, by their place in [`Field::choices`].
    Flags(u32),
}

/// A plain field of an item, an emitter or the effect itself.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    /// Its name in the tag's definition, which [`crate::Edit::Field`] takes.
    pub field: &'static str,
    pub label: &'static str,
    pub value: Plain,
    /// The words of a choice or of flags.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub choices: &'static [&'static str],
}

/// A field's name, its label and its choices.
type Row = (&'static str, &'static str, &'static [&'static str]);

const MADE_IN: &[&str] = &["Anywhere", "Above water", "Under water", "Nowhere"];
/// A part has no fourth choice.
const PART_IN: &[&str] = &["Anywhere", "Above water", "Under water"];
const MADE_WHEN: &[&str] = &["Always", "Violent only", "Not violent only"];

const EFFECT: &[Row] = &[
    ("damage_radius", "Damage radius", &[]),
    ("always_play_distance", "Always plays within", &[]),
    ("never_play_distance", "Never plays past", &[]),
];

const PART: &[Row] = &[
    ("create_in", "Made in", PART_IN),
    ("disposition", "Made when", &[]),
    ("flags", "Options", &[]),
    ("velocity_bounds", "Speed, least and most", &[]),
    ("velocity_cone_angle", "Speed spread", &[]),
    (
        "angular_velocity_bounds",
        "Turning speed, least and most",
        &[],
    ),
    ("radius_modifier_bounds", "Size, least and most", &[]),
    ("a_scales", "Scaled by the effect's first scale", &[]),
    ("b_scales", "Scaled by the effect's second scale", &[]),
];

const PUSH: &[Row] = &[
    ("create_in", "Made in", PART_IN),
    ("disposition", "Made when", &[]),
    ("acceleration", "Push", &[]),
    ("inner_cone_angle", "Full push within", &[]),
    ("outer_cone_angle", "No push past", &[]),
];

const PARTICLES: &[Row] = &[
    (
        "coordinate_system",
        "Moves with",
        &["The world", "The marker", "Its parent"],
    ),
    ("environment", "Made in", MADE_IN),
    ("disposition", "Made when", MADE_WHEN),
    (
        "camera_mode",
        "Seen in",
        &["Any view", "First person", "Third person", "Both"],
    ),
    ("sort_bias", "Drawn earlier or later", &[]),
    (
        "flags",
        "Options",
        &[
            "Glow",
            "Cinematics",
            "Looping particle",
            "Off",
            "Takes the effect's speed",
            "Not drawn",
            "Drawn when zoomed",
            "Spread between ticks",
            "Persistent particle",
            "Costly visibility",
        ],
    ),
    ("fade", "Fades in near the camera: from, over", &[]),
    ("lod", "Fades out far away: from, over", &[]),
];

const EMITTER: &[Row] = &[
    (
        "emission_shape",
        "Emitter shape",
        &[
            "Sprayer",
            "Disc",
            "Globe",
            "Implode",
            "Tube",
            "Halo",
            "Impact contour",
            "Impact area",
            "Debris",
            "Line",
        ],
    ),
    ("translational_offset", "Offset", &[]),
    ("relative_direction", "Direction (degrees)", &[]),
];

fn rows(list: List) -> &'static [Row] {
    match list {
        List::Parts => PART,
        List::Pushes => PUSH,
        List::Particles => PARTICLES,
        List::Beams => &[],
    }
}

/// The plain fields of an item.
pub fn of_item(list: List, r: &Record) -> Vec<Field> {
    all(rows(list), r)
}

pub fn of_emitter(r: &Record) -> Vec<Field> {
    all(EMITTER, r)
}

pub fn of_effect(r: &Record) -> Vec<Field> {
    all(EFFECT, r)
}

pub fn set_item(list: List, r: &mut Record, field: &str, value: &Plain) -> Result<()> {
    put(rows(list), r, field, value)
}

pub fn set_emitter(r: &mut Record, field: &str, value: &Plain) -> Result<()> {
    put(EMITTER, r, field, value)
}

pub fn set_effect(r: &mut Record, field: &str, value: &Plain) -> Result<()> {
    put(EFFECT, r, field, value)
}

/// `fade` and `lod` keep a distance, a length and one over that length. The
/// last one follows.
fn follows(field: &str) -> bool {
    matches!(field, "fade" | "lod")
}

fn all(rows: &[Row], r: &Record) -> Vec<Field> {
    rows.iter()
        .filter_map(|&(field, label, choices)| {
            let value = match r.get(field)? {
                Val::Float(v) => Plain::Number(*v),
                Val::Int(v) => Plain::Whole(*v),
                Val::Enum(v) => Plain::Whole(i64::from(*v)),
                Val::Flags(v) => Plain::Flags(*v),
                Val::List(_) => {
                    let mut v = floats(r, field).ok()?;
                    if follows(field) {
                        v.truncate(2);
                    }
                    Plain::Numbers(v)
                }
                _ => return None,
            };
            Some(Field {
                field,
                label,
                value,
                choices,
            })
        })
        .collect()
}

fn put(rows: &[Row], r: &mut Record, field: &str, value: &Plain) -> Result<()> {
    let Some(&(_, label, choices)) = rows.iter().find(|row| row.0 == field) else {
        return refuse(format!("there is no `{field}` to set here"));
    };
    let finite = match value {
        Plain::Number(v) => v.is_finite(),
        Plain::Numbers(v) => v.iter().all(|v| v.is_finite()),
        Plain::Whole(v) => {
            if !choices.is_empty() && !(0..choices.len() as i64).contains(v) {
                return refuse(format!("\"{label}\" has no choice {v}"));
            }
            true
        }
        Plain::Flags(_) => true,
    };
    if !finite {
        return refuse(format!("\"{label}\" takes numbers"));
    }
    let slot = slot(r, field)?;
    let new = match (&*slot, value) {
        (Val::Float(_), Plain::Number(v)) => Val::Float(*v),
        (Val::Int(_), Plain::Whole(v)) => Val::Int(*v),
        (Val::Enum(_), Plain::Whole(v)) => Val::Enum(*v as u32),
        (Val::Flags(_), Plain::Flags(v)) => Val::Flags(*v),
        (Val::Int(_), Plain::Flags(v)) => Val::Int(i64::from(*v)),
        (Val::List(old), Plain::Numbers(v)) => {
            let mut v = v.clone();
            if follows(field) && v.len() == 2 {
                v.push(if v[1] > 0.0 { 1.0 / v[1] } else { 1.0 });
            }
            if v.len() != old.len() {
                return refuse(format!(
                    "\"{label}\" takes {} numbers",
                    old.len() - usize::from(follows(field))
                ));
            }
            Val::floats(&v)
        }
        _ => return refuse(format!("\"{label}\" does not take that kind of value")),
    };
    *slot = new;
    Ok(())
}

// --------------------------------------------------------- by name, checked

pub fn slot<'a>(r: &'a mut Record, name: &str) -> Result<&'a mut Val> {
    match r.get_mut(name) {
        Some(v) => Ok(v),
        None => refuse(format!("the effect has no `{name}`")),
    }
}

pub fn int(r: &Record, name: &str) -> Result<i64> {
    match r.get(name) {
        Some(Val::Int(v)) => Ok(*v),
        _ => refuse(format!("the effect has no whole number `{name}`")),
    }
}

pub fn float(r: &Record, name: &str) -> Result<f32> {
    match r.get(name) {
        Some(Val::Float(v)) => Ok(*v),
        _ => refuse(format!("the effect has no number `{name}`")),
    }
}

pub fn floats(r: &Record, name: &str) -> Result<Vec<f32>> {
    let number = |v: &Val| match v {
        Val::Float(v) => Some(*v),
        _ => None,
    };
    match r.get(name) {
        Some(Val::List(l)) => match l.iter().map(number).collect() {
            Some(v) => Ok(v),
            None => refuse(format!("`{name}` is not a list of numbers")),
        },
        _ => refuse(format!("the effect has no numbers `{name}`")),
    }
}

/// A least and a most. A tag can have them the wrong way round.
pub fn pair(r: &Record, name: &str) -> Result<[f64; 2]> {
    match floats(r, name)?[..] {
        [a, b] => Ok([a, b].map(f64::from)),
        _ => refuse(format!("`{name}` is not two numbers")),
    }
}

/// A block's elements. A block the tag only counts is empty when its count
/// is.
pub fn block<'a>(r: &'a Record, name: &str) -> Result<&'a [Record]> {
    match r.get(name) {
        Some(Val::Block(list)) => Ok(list),
        Some(Val::Unresolved { count: 0, .. }) => Ok(&[]),
        Some(Val::Unresolved { .. }) => refuse(format!("`{name}` points outside the effect")),
        _ => refuse(format!("the effect has no list `{name}`")),
    }
}

/// A block to change. An empty one that was only counted becomes a list.
pub fn block_mut<'a>(r: &'a mut Record, name: &str) -> Result<&'a mut Vec<Record>> {
    block(r, name)?;
    let v = slot(r, name)?;
    if !matches!(v, Val::Block(_)) {
        *v = Val::Block(Vec::new());
    }
    match v {
        Val::Block(list) => Ok(list),
        _ => refuse(format!("the effect has no list `{name}`")),
    }
}

/// The struct a curve and what drives it are kept in.
pub fn inner<'a>(r: &'a Record, name: &str) -> Result<&'a Record> {
    match r.get(name) {
        Some(Val::Struct(s)) => Ok(s),
        _ => refuse(format!("the effect has no `{name}`")),
    }
}

pub fn inner_mut<'a>(r: &'a mut Record, name: &str) -> Result<&'a mut Record> {
    match slot(r, name)? {
        Val::Struct(s) => Ok(s),
        _ => refuse(format!("the effect has no `{name}`")),
    }
}

/// A string, or none for the empty one.
pub fn text(v: Option<&Val>) -> Option<String> {
    match v {
        Some(Val::String(Str::Text(s))) if !s.is_empty() => Some(s.clone()),
        Some(Val::String(Str::Index(i))) => Some(format!("string {i:#x}")),
        _ => None,
    }
}

/// A reference's tag path, or none.
pub fn path(target: &Target) -> Option<String> {
    match target {
        Target::Null => None,
        Target::Key(k) => Some(k.path.clone()),
        Target::Id(id) => Some(id.to_string()),
    }
}

/// The last part of a tag path, which is what a person calls it.
pub fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}
