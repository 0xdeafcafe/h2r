//! Faces made by hand that stand in a map as a thing of their own: what
//! bridges or fills the open edges of a slice (docs/apps/studio/
//! whole-levels.md, "Open edges").
//!
//! They are few, so the map's list has them in numbers beside where they
//! stand, and nothing else has to be found again to build with them. From
//! there on they are a structure like any other: moved, sliced, counted.

use std::fmt::Write;

use building_kit::{Corner, Face, MaterialKind, Part};
use mesh_edit::math::{Vec3, cross, length, normalize, sub};
use serde::Deserialize;

use crate::collide::{Collision, Solid};
use crate::level::{EMPTY, grow, points};
use crate::pack::{Look, Packed, Stand, Summary};
use crate::recipe::{Kind, Recipe, State, Style};
use crate::slice::middle_of;

/// What the key of one begins with, and of nothing else.
pub const KEY: &str = "handmade-";
/// The most faces of one.
pub const MOST: usize = 4000;
/// Twice the area of a face that is nothing.
const SLIVER: f32 = 2e-6;

/// The material of a face, and where the picture it is drawn with is.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    pub shader: String,
    pub kind: MaterialKind,
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default)]
    pub cut_out: bool,
    /// The picture is with the player's own buildings, and not in the pack.
    #[serde(default)]
    pub own: bool,
}

impl Wear {
    /// What a face with `look` wears, of a building of the player's `own` or
    /// of the pack.
    pub fn of(look: &Look, own: bool) -> Wear {
        Wear { shader: look.shader.clone(), kind: look.kind, picture: look.picture.clone(), cut_out: look.cut_out, own }
    }

    fn look(&self) -> Look {
        Look { shader: self.shader.clone(), kind: self.kind, picture: self.picture.clone(), cut_out: self.cut_out }
    }

    /// The last part of its shader's path.
    pub fn name(&self) -> &str {
        self.shader.rsplit('\\').next().unwrap_or(&self.shader)
    }
}

/// A face to make, in the map. It is seen from the side its corners go
/// counter-clockwise round.
#[derive(Clone, Debug, PartialEq)]
pub struct HandFace {
    pub wear: Wear,
    /// Each with its place on the picture after it.
    pub corners: [[f32; 5]; 3],
}

impl HandFace {
    pub fn points(&self) -> [Vec3; 3] {
        self.corners.map(|[x, y, z, ..]| [x, y, z])
    }
}

/// A face as the map's list has it.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// Into [`Handmade::looks`].
    pub look: u16,
    pub corners: [[f32; 5]; 3],
}

/// One of them, in its own space.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handmade {
    /// Another one when anything of it is.
    pub key: String,
    pub name: String,
    pub looks: Vec<Wear>,
    pub faces: Vec<Row>,
}

impl Handmade {
    /// `faces`, which are in the map, as one thing called `name`, and where
    /// it stands. Those that are nothing are left out.
    pub fn new(name: &str, faces: &[HandFace]) -> Result<(Handmade, Stand), String> {
        if !faces.iter().flat_map(|f| f.corners).flatten().all(f32::is_finite) {
            return Err("its corners are not all numbers".into());
        }
        let is_one = |f: &&HandFace| {
            let [a, b, c] = f.points();
            length(cross(sub(b, a), sub(c, a))) > SLIVER
        };
        let faces: Vec<&HandFace> = faces.iter().filter(is_one).collect();
        if faces.len() > MOST {
            return Err(format!("it has {} faces, and one made by hand has at most {MOST}", faces.len()));
        }
        let low = faces.iter().flat_map(|f| f.points()).map(|p| p[2]).fold(f32::INFINITY, f32::min);
        let at = middle_of(faces.iter().map(|f| f.points()), (low * 8.0).floor() / 8.0).ok_or("it has no faces")?;
        let mut looks: Vec<Wear> = Vec::new();
        let mut rows = Vec::new();
        for f in faces {
            let look = looks.iter().position(|w| *w == f.wear).unwrap_or_else(|| {
                looks.push(f.wear.clone());
                looks.len() - 1
            });
            let own = |[x, y, z, u, v]: [f32; 5]| [x - at[0], y - at[1], z - at[2], u, v];
            rows.push(Row { look: look as u16, corners: f.corners.map(own) });
        }
        let mut made = Handmade { key: String::new(), name: name.to_owned(), looks, faces: rows };
        made.key = format!("{KEY}{:016x}", hash(&made.body()));
        Ok((made, Stand { at, turn: 0.0 }))
    }

    /// Why it is none, if it is none.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        if !self.key.starts_with(KEY) {
            return Some("its key is not that of a thing made by hand");
        }
        if self.faces.is_empty() || self.faces.len() > MOST {
            return Some("it has no faces, or too many");
        }
        if self.faces.iter().any(|f| usize::from(f.look) >= self.looks.len()) {
            return Some("a face wears a look it does not have");
        }
        let numbers = self.faces.iter().flat_map(|f| f.corners).flatten().all(f32::is_finite);
        (!numbers).then_some("its corners are not all numbers")
    }

    /// It as the pack would hold it: every face drawn and solid.
    pub fn packed(&self) -> Packed {
        let mut bounds = EMPTY;
        let faces: Vec<Face> = self.faces.iter().map(|f| {
            let at = f.corners.map(|[x, y, z, ..]| [x, y, z]);
            at.iter().for_each(|p| grow(&mut bounds, *p));
            let normal = normalize(cross(sub(at[1], at[0]), sub(at[2], at[0])));
            let corners = f.corners.map(|[x, y, z, u, v]| Corner { position: [x, y, z], normal, uv: [u, v] });
            Face { corners, material: f.look, part: Part::Room(0) }
        }).collect();
        let solids = faces.iter().map(|f| Solid { ring: points(f).to_vec(), material: Some(f.material), flags: 0, placement: None });
        let collision = Collision { materials: self.looks.iter().map(|w| w.shader.clone()).collect(), solids: solids.collect() };
        let mut packed = Packed {
            summary: self.summary(),
            materials: self.looks.iter().map(Wear::look).collect(),
            faces,
            openings: Vec::new(),
            collision,
            things: Vec::new(),
            rims: Vec::new(),
            joints: Vec::new(),
        };
        packed.count(bounds);
        packed
    }

    fn summary(&self) -> Summary {
        let recipe = Recipe {
            key: self.key.clone(),
            name: self.name.clone(),
            part_of: None,
            level: String::new(),
            bsp: 0,
            style: Style::Human,
            kind: Kind::Bridge,
            tags: Vec::new(),
            state: State::Named,
            ground: 0.0,
            front: 0.0,
            keep_ground: true,
            placements: None,
            cut: Vec::new(),
            leave: Default::default(),
            capped: false,
            close: Vec::new(),
            note: String::new(),
        };
        Summary {
            recipe,
            from: "Made by hand".into(),
            size: [0.0; 3],
            triangles: 0,
            objects: 0,
            holes_closed: 0,
            holes_left: 0,
            joints: 0,
            rims: 0,
            solid_faces: 0,
            ladders: 0,
            open: 0.0,
            open_objects: 0,
            things: Vec::new(),
            parted: 0,
            missing: Vec::new(),
        }
    }

    pub(crate) fn write(&self, out: &mut String) {
        let _ = write!(out, "\n[[handmade]]\nkey = {}\n{}", quoted(&self.key), self.body());
    }

    /// All of it but its key.
    fn body(&self) -> String {
        let mut out = format!("name = {}\nlooks = [\n", quoted(&self.name));
        for w in &self.looks {
            let kind = serde_json::to_string(&w.kind).unwrap_or_default();
            let _ = write!(out, "  {{ shader = {}, kind = {kind}", quoted(&w.shader));
            if let Some(picture) = &w.picture {
                let _ = write!(out, ", picture = {}", quoted(picture));
            }
            for (word, is) in [("cut_out", w.cut_out), ("own", w.own)] {
                if is {
                    let _ = write!(out, ", {word} = true");
                }
            }
            out.push_str(" },\n");
        }
        out.push_str("]\nfaces = [\n");
        for f in &self.faces {
            let _ = writeln!(out, "  {{ look = {}, corners = {:?} }},", f.look, f.corners);
        }
        out.push_str("]\n");
        out
    }
}

/// A name in quotes is written the same in JSON and in TOML.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// FNV-1a.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placed::Placements;
    use crate::slice::Plane;

    fn wear(shader: &str) -> Wear {
        Wear { shader: shader.into(), kind: MaterialKind::Metal, picture: Some("pictures/a.png".into()), cut_out: false, own: true }
    }

    /// A floor 4 by 2 at a height of 3.3, seen from above.
    fn floor() -> Vec<HandFace> {
        let [a, b, c, d] = [[10.0, 0.0, 3.3, 0.0, 0.0], [14.0, 0.0, 3.3, 2.0, 0.0], [14.0, 2.0, 3.3, 2.0, 1.0], [10.0, 2.0, 3.3, 0.0, 1.0]];
        let face = |corners| HandFace { wear: wear("a\\\\b\\trim \"old\""), corners };
        vec![face([a, b, c]), face([a, c, d]), face([a, a, b])]
    }

    #[test]
    fn faces_become_a_thing_that_is_drawn_and_solid_where_they_were() {
        let (made, stand) = Handmade::new("Bridge", &floor()).unwrap();
        assert_eq!((stand.at, made.faces.len(), made.looks.len()), ([12.0, 1.0, 3.25], 2, 1), "one of the three is nothing");
        let packed = made.packed();
        assert_eq!((packed.faces.len(), packed.collision.solids.len(), packed.summary.solid_faces), (2, 2, 2));
        assert!(packed.faces.iter().flat_map(|f| f.corners).all(|c| c.normal == [0.0, 0.0, 1.0]));
        assert_eq!(packed.summary.size, [4.0, 2.0, 0.0]);
        let back = stand.point(packed.faces[0].corners[1].position);
        assert!((0..3).all(|k| (back[k] - [14.0, 0.0, 3.3][k]).abs() < 1e-4), "{back:?}");
        assert!(Handmade::new("Bridge", &[]).is_err());
    }

    #[test]
    fn a_map_keeps_it_in_numbers_and_loses_it_with_the_last_that_stands() {
        let (made, stand) = Handmade::new("The \"new\" bridge", &floor()).unwrap();
        let mut all = Placements::default();
        let id = all.add_handmade(&made, stand);
        let text = all.to_toml();
        assert_eq!(Placements::parse(&text), Ok(all.clone()), "{text}");
        assert_eq!(all.name(&made.key), Some("The \"new\" bridge"));
        assert!(all.stands_as(&all.clone()));

        let shape: Vec<[Vec3; 3]> = made.packed().faces.iter().map(points).collect();
        let behind = all.slice(id, &Plane { at: [12.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] }, &shape).unwrap().unwrap();
        let left = all.get(behind).unwrap().of(&made.packed());
        assert_eq!(left.summary.size[0], 2.0);
        assert_eq!(all.add_as(&all.clone(), behind, stand), Ok(3));
        for id in [id, behind, 3] {
            all.remove(id).unwrap();
        }
        assert!(all.handmade.is_empty());
    }

    #[test]
    fn a_file_with_a_face_that_wears_nothing_is_refused() {
        let (mut made, stand) = Handmade::new("Bridge", &floor()).unwrap();
        made.faces[0].look = 4;
        let mut all = Placements::default();
        all.add_handmade(&made, stand);
        assert!(Placements::parse(&all.to_toml()).unwrap_err().contains("look"));
    }
}
