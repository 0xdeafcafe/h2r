//! The YAML describes closed solids. Placement and copies come after local cuts.
use std::collections::BTreeSet;

use asset_flow::{Role, doc::is_name};
use mesh_edit::math::{Vec3, add, cross, dot, length, normalize, scale, sub};
use serde::Deserialize;

use crate::{Face, Mesh, cut, primitives, surface};

mod lines;

const LIMIT: usize = 8_000;
const TOO_MANY: &str = "too many triangles. Use fewer copies or segments to stay within 8,000";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    parts: Vec<Piece>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    name: String,
    role: Role,
    #[serde(default)]
    pivot: Vec3,
    shapes: Vec<Shape>,
}

#[derive(Deserialize)]
struct Shape {
    material: String,
    /// Optional material on faces pointing along the local Z axis.
    caps: Option<String>,
    #[serde(default)]
    at: Vec3,
    #[serde(default)]
    rotate: Vec3,
    #[serde(default = "angle")]
    smooth: f32,
    mirror: Option<Axis>,
    array: Option<Array>,
    #[serde(default)]
    cut: Vec<Shape>,
    #[serde(default)]
    panel_lines: Vec<Groove>,
    #[serde(flatten)]
    kind: Kind,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
    Z,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Array {
    count: usize,
    step: Vec3,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Groove {
    /// Centreline on the surface, cut with a round tool.
    path: Vec<Vec3>,
    width: f32,
    material: String,
}

fn angle() -> f32 {
    35.0
}
fn sides() -> usize {
    16
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Kind {
    Box {
        size: Vec3,
        #[serde(default)]
        bevel: f32,
    },
    Plate {
        size: Vec3,
        #[serde(default)]
        bevel: f32,
    },
    Loft {
        sections: Vec<Vec<Vec3>>,
    },
    Extrude {
        outline: Vec<[f32; 2]>,
        height: f32,
    },
    Revolve {
        profile: Vec<[f32; 2]>,
        #[serde(default = "sides")]
        segments: usize,
    },
    Tube {
        path: Vec<Vec3>,
        radius: f32,
        #[serde(default = "sides")]
        segments: usize,
    },
}

fn check_name(what: &str, name: &str) -> Result<(), String> {
    if !is_name(name) {
        return Err(format!(
            "{what} {name:?} needs 1 to 31 letters, digits or underscores"
        ));
    }
    // content_kit::brought::name_of folds case and trims underscores.
    // Keep an exact match between the editable name and the rig's key.
    if name.trim_matches('_') != name || name.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(format!(
            "{what} {name:?} changes on import. Use lower-case letters and digits, with underscores only between them"
        ));
    }
    Ok(())
}

fn finite(p: Vec3) -> bool {
    p.iter().all(|v| v.is_finite())
}

fn place(mut p: Vec3, degrees: Vec3, at: Vec3) -> Vec3 {
    for (i, d) in degrees.into_iter().enumerate() {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let (s, c) = d.to_radians().sin_cos();
        (p[j], p[k]) = (c * p[j] - s * p[k], s * p[j] + c * p[k]);
    }
    add(p, at)
}

fn solid(kind: &Kind, material: &str, caps: Option<&str>) -> Result<Vec<Face>, String> {
    check_name("material", material)?;
    if let Some(name) = caps {
        check_name("cap material", name)?;
    }
    let raw = primitives::make(kind)?;
    if raw.len() > LIMIT {
        return Err(TOO_MANY.into());
    }
    raw.into_iter()
        .map(|points| {
            let [a, b, c] = points;
            let normal = normalize(cross(sub(b, a), sub(c, a)));
            let name = if normal[2].abs() > 0.99999 {
                caps.unwrap_or(material)
            } else {
                material
            };
            Ok(Face {
                points,
                material: name.to_owned(),
            })
        })
        .collect()
}

fn validate(faces: &[Face]) -> Result<(), String> {
    if faces.len() > LIMIT {
        return Err(TOO_MANY.into());
    }
    let Some(first) = faces.first() else {
        return Err("nothing remains after the cut".into());
    };
    let origin = first.points[0];
    let mut volume = 0.0f64;
    for face in faces {
        let [a, b, c] = face.points;
        let normal = cross(sub(b, a), sub(c, a));
        if !face.points.iter().copied().all(finite) || !finite(normal) {
            return Err("use finite coordinates within the model's size".into());
        }
        if length(normal) <= 1e-12 {
            return Err("a face has zero size".into());
        }
        volume += f64::from(dot(sub(a, origin), normal));
    }
    if !volume.is_finite() || volume == 0.0 {
        return Err("this shape has zero size".into());
    }
    if volume < 0.0 {
        return Err("inside out. Reverse the outline".into());
    }
    Ok(())
}

impl Shape {
    fn solids(
        &self,
        path: &mut Vec<(&'static str, usize)>,
        budget: &mut usize,
    ) -> Result<Vec<Vec<Face>>, String> {
        // The first two levels locate the part and shape. Keep nested
        // entries on failure so a repair points at the offending tool.
        if path.len() > 6 {
            return Err("use at most four nested cuts".into());
        }
        if !(0.0..=180.0).contains(&self.smooth) || !finite(self.rotate) || !finite(self.at) {
            return Err("use a finite placement and a smooth angle from 0 to 180 degrees".into());
        }
        let (count, step) = self
            .array
            .as_ref()
            .map_or((1, [0.; 3]), |a| (a.count, a.step));
        if count == 0 || !finite(step) || (count > 1 && step == [0.; 3]) {
            return Err("an array needs a positive count and space between copies".into());
        }
        let mut faces = solid(&self.kind, &self.material, self.caps.as_deref())?;
        validate(&faces)?;
        let mut carve = |tool: &[Face], budget: &mut usize| -> Result<(), String> {
            *budget = budget.checked_sub(1).ok_or("use at most 128 cuts")?;
            faces = cut::subtract(&faces, tool)?;
            validate(&faces)
        };
        for (i, shape) in self.cut.iter().enumerate() {
            path.push(("cut", i));
            for tool in shape.solids(path, budget)? {
                carve(&tool, budget)?;
            }
            path.pop();
        }
        for (i, g) in self.panel_lines.iter().enumerate() {
            path.push(("panel_lines", i));
            let tool = solid(
                &Kind::Tube {
                    path: g.path.clone(),
                    radius: g.width * 0.5,
                    segments: 8,
                },
                &g.material,
                None,
            )?;
            validate(&tool)?;
            carve(&tool, budget)?;
            path.pop();
        }
        if count > LIMIT / faces.len() / (1 + usize::from(self.mirror.is_some())) {
            return Err(TOO_MANY.into());
        }
        let mut out = Vec::new();
        for i in 0..count {
            let offset = add(self.at, scale(step, i as f32));
            let mut placed = faces.clone();
            for f in &mut placed {
                f.points = f.points.map(|p| place(p, self.rotate, offset));
            }
            validate(&placed)?;
            if let Some(axis) = &self.mirror {
                let k = match axis {
                    Axis::X => 0,
                    Axis::Y => 1,
                    Axis::Z => 2,
                };
                let mut reflected = placed.clone();
                for f in &mut reflected {
                    for p in &mut f.points {
                        p[k] = -p[k];
                    }
                    f.points.swap(1, 2);
                }
                out.push(reflected);
            }
            out.push(placed);
        }
        Ok(out)
    }
}

/// Read the hand-editable document, with a part and source line for each fault.
pub fn build(text: &str) -> Result<Mesh, String> {
    if text.len() > 512 * 1024 {
        return Err("line 1: the recipe exceeds 512 KiB".into());
    }
    let doc: Document = serde_yaml_ng::from_str(text).map_err(|e| lines::describe(text, e))?;
    if doc.parts.is_empty() {
        return Err("line 1: give the model at least one part".into());
    }
    let mut seen = BTreeSet::new();
    let mut model = surface::Builder::default();
    let mut total = 0;
    let mut budget = 128;
    for (i, part) in doc.parts.iter().enumerate() {
        let fault = |shape, why: String| {
            format!("line {}: {}: {why}", lines::of(text, i, shape), part.name)
        };
        if i >= 16 {
            return Err(fault(None, "the game takes at most 16 parts".into()));
        }
        check_name("part", &part.name).map_err(|e| fault(None, e))?;
        if !seen.insert(&part.name) {
            return Err(fault(None, "two parts have this name".into()));
        }
        if !finite(part.pivot) {
            return Err(fault(
                None,
                "give the pivot three finite coordinates".into(),
            ));
        }
        if part.shapes.is_empty() {
            return Err(fault(None, "this part has no shapes".into()));
        }
        model.parts.push(asset_flow::Part {
            name: part.name.clone(),
            role: part.role,
            pivot: part.pivot,
        });
        for (j, shape) in part.shapes.iter().enumerate() {
            let mut path = vec![("parts", i), ("shapes", j)];
            for faces in shape
                .solids(&mut path, &mut budget)
                .map_err(|e| format!("line {}: {}: {e}", lines::at(text, &path), part.name))?
            {
                total += faces.len();
                if total > LIMIT {
                    return Err(fault(Some(j), format!("{total} is {TOO_MANY}")));
                }
                model
                    .add(i, shape.smooth, faces)
                    .map_err(|e| fault(Some(j), e))?;
            }
        }
    }
    model.finish().map_err(|(i, why)| {
        format!(
            "line {}: {}: {why}",
            lines::of(text, i, None),
            doc.parts[i].name
        )
    })
}
