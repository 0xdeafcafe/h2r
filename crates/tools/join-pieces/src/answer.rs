//! What a model gives back: a name and a list of shapes, in the frame.
//!
//! | `what` | `from` and `to` | `size` |
//! |---|---|---|
//! | `floor`, `ramp` | along the middle of its top | width, thickness down |
//! | `roof` | along the middle of its underside | width, thickness up |
//! | `wall`, `window` | along the middle of its foot | thickness, height |
//! | `beam` | along its middle | width, height |
//!
//! `slope` leans a wall or tips a roof, in degrees, its top to the left.

use mesh_edit::math::{Vec3, length, sub};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::frame::Frame;
use crate::materials::Materials;

/// The most shapes one connection is made of.
pub const MAX_SHAPES: usize = 80;
/// The least and the most a shape is across, up or along.
const SIZE: [f32; 2] = [0.02, 40.0];
const LONGEST: f32 = 120.0;
/// The most a shape leans.
const LEAN: f32 = 75.0;
/// The most letters of a name.
const NAME: usize = 60;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Wall,
    Floor,
    Roof,
    Ramp,
    Beam,
    Window,
}

impl What {
    pub const ALL: [What; 6] = [What::Wall, What::Floor, What::Roof, What::Ramp, What::Beam, What::Window];

    pub fn key(self) -> &'static str {
        match self {
            What::Wall => "wall",
            What::Floor => "floor",
            What::Roof => "roof",
            What::Ramp => "ramp",
            What::Beam => "beam",
            What::Window => "window",
        }
    }

    /// Whether it is there to be walked on.
    pub fn is_floor(self) -> bool {
        matches!(self, What::Floor | What::Ramp)
    }
}

/// One convex piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub what: What,
    pub from: Vec3,
    pub to: Vec3,
    pub size: [f32; 2],
    #[serde(default)]
    pub slope: f32,
    /// Empty wears what the two sides do.
    #[serde(default)]
    pub material: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub name: String,
    pub shapes: Vec<Shape>,
}

/// What an answer has to look like, as a JSON Schema. `names` are the
/// materials, when they were given.
pub(crate) fn schema(names: Option<&[String]>) -> Value {
    let point = || json!({"type": "array", "items": {"type": "number"}, "description": "x, y, z"});
    let material = match names {
        Some(names) if !names.is_empty() => json!({"type": "string", "enum": names}),
        _ => json!({"type": "string", "description": "Leave it empty"}),
    };
    let shape = json!({
        "type": "object",
        "properties": {
            "what": {"type": "string", "enum": What::ALL.map(What::key)},
            "from": point(),
            "to": point(),
            "size": {"type": "array", "items": {"type": "number"}, "description": "two numbers"},
            "slope": {"type": "number", "description": "degrees, 0 for none"},
            "material": material,
        },
        "required": ["what", "from", "to", "size", "slope", "material"],
        "additionalProperties": false,
    });
    json!({
        "type": "object",
        "properties": {"name": {"type": "string"}, "shapes": {"type": "array", "items": shape}},
        "required": ["name", "shapes"],
        "additionalProperties": false,
    })
}

/// How shape `i` is spoken of: `Shape 4, a wall,`.
pub(crate) fn called(i: usize, what: What) -> String {
    format!("Shape {}, a {},", i + 1, what.key())
}

fn numbers<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let all: Vec<f32> = v.as_array()?.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
    let all: [f32; N] = all.try_into().ok()?;
    (v.as_array()?.len() == N && all.iter().all(|n| n.is_finite())).then_some(all)
}

fn shape(i: usize, v: &Value) -> Result<Shape, String> {
    let no = i + 1;
    let word = v["what"].as_str().unwrap_or_default();
    let what = What::ALL.into_iter().find(|w| w.key() == word).ok_or_else(|| {
        format!("Shape {no} is \"{word}\": it can be a wall, floor, roof, ramp, beam or window")
    })?;
    let place = |k: &str| numbers::<3>(&v[k]).ok_or_else(|| format!("{} needs three numbers for \"{k}\"", called(i, what)));
    let size = numbers::<2>(&v["size"]).ok_or_else(|| format!("{} needs two numbers for \"size\"", called(i, what)))?;
    let slope = match &v["slope"] {
        Value::Null => 0.0,
        slope => slope.as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or_else(|| format!("{} needs a number for \"slope\"", called(i, what)))?,
    };
    Ok(Shape {
        what,
        from: place("from")?,
        to: place("to")?,
        size,
        slope,
        material: v["material"].as_str().unwrap_or_default().trim().to_owned(),
    })
}

/// The JSON of `text`: all of it, or what is between its outer braces.
fn json_of(text: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str(text.trim()) {
        return Some(v);
    }
    let (from, to) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str(text.get(from..=to)?).ok()
}

impl Answer {
    /// Reads one. What is wrong is said so that whoever gave it can put it
    /// right.
    pub(crate) fn read(text: &str) -> Result<Answer, String> {
        let v = json_of(text).ok_or("It is not the JSON that was asked for")?;
        let shapes = v["shapes"].as_array().ok_or("It has no list of shapes")?;
        if shapes.is_empty() {
            return Err("It has no shapes".into());
        }
        if shapes.len() > MAX_SHAPES {
            return Err(format!("It has {} shapes, and {MAX_SHAPES} is the most", shapes.len()));
        }
        let name: String = v["name"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let name: String = name.chars().filter(|c| !c.is_control()).take(NAME).collect();
        Ok(Answer {
            name: if name.is_empty() { "Connection".into() } else { name },
            shapes: shapes.iter().enumerate().map(|(i, v)| shape(i, v)).collect::<Result<_, _>>()?,
        })
    }

    /// Why its numbers or its materials cannot be used, if they cannot.
    /// `named` says that the materials' names were given.
    pub(crate) fn problem(&self, frame: &Frame, materials: &Materials, named: bool) -> Option<String> {
        if self.shapes.is_empty() || self.shapes.len() > MAX_SHAPES {
            return Some(format!("It has {} shapes: 1 to {MAX_SHAPES} can be made", self.shapes.len()));
        }
        let [min, max] = frame.bounds();
        self.shapes.iter().enumerate().find_map(|(i, s)| {
            let called = || called(i, s.what);
            let of_it = s.from.iter().chain(&s.to).chain(&s.size).chain([&s.slope]);
            if !of_it.into_iter().all(|n| n.is_finite()) {
                return Some(format!("{} has something that is no number", called()));
            }
            for (k, axis) in ["x", "y", "z"].into_iter().enumerate() {
                for (word, at) in [("from", s.from[k]), ("to", s.to[k])] {
                    if at < min[k] || at > max[k] {
                        return Some(format!(
                            "{} is out of bounds: {axis} of \"{word}\" is {at:.1}, and it can be {:.1} to {:.1}",
                            called(), min[k], max[k]
                        ));
                    }
                }
            }
            let long = length(sub(s.to, s.from));
            if !(SIZE[0]..=LONGEST).contains(&long) {
                return Some(format!("{} is {long:.2} long: {} to {LONGEST} can be made", called(), SIZE[0]));
            }
            if let Some(size) = s.size.iter().find(|v| !(SIZE[0]..=SIZE[1]).contains(*v)) {
                return Some(format!("{} has a size of {size:.2}: {} to {} can be made", called(), SIZE[0], SIZE[1]));
            }
            if s.slope.abs() > LEAN {
                return Some(format!("{} leans {:.0} degrees: {LEAN:.0} is the most", called(), s.slope.abs()));
            }
            if s.what.is_floor() && s.slope != 0.0 {
                return Some(format!("{} has a slope: a floor or a ramp climbs by its \"from\" and \"to\"", called()));
            }
            if s.material.is_empty() {
                return named.then(|| format!("{} has no material: take one from the list", called()));
            }
            // Nobody who was not given the names is held to them.
            let is_known = !named || materials.find(&s.material).is_some();
            (!is_known).then(|| format!("{} wears \"{}\", which is not one of this level's materials", called(), s.material))
        })
    }
}
