//! The faces a person made by hand in a map's geometry, a hole filled or a
//! gap bridged, in its builds (docs/apps/studio/whole-levels.md, "Joining by
//! hand").
//!
//! ```text
//! Save  ─► the map with them in its structure, and sources/<map>/made_faces.json
//! build ─► a new structure, which has none ─► stood in it again from that
//! ```
//!
//! They stay where they were made: what they joined can be moved away from
//! them. Only a face made by hand is kept, never one of a disc's.

use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};
use structure_import::join::{Corner, collision_of, join, mesh_of};
use structure_import::{Material, Options, Scene, names};

use crate::{Error, Result};

/// Where a package keeps them: `sources/<map>/made_faces.json`.
pub const FILE: &str = "made_faces.json";

/// How far off a face another may be and still be on it, in world units.
const ON: f32 = 1e-3;

type Vec3 = [f32; 3];

/// One triangle, in the map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// The path of the shader it wears.
    pub shader: String,
    /// Where each corner is, and its place on the picture.
    pub corners: [[f32; 5]; 3],
}

/// The faces made by hand in one map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    pub faces: Vec<Face>,
    /// Whether they were made on something of the player's disc: their corners
    /// are where its are, so a map with them has the disc's mark even when
    /// that is gone from it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub of_the_disc: bool,
}

/// One mesh of the map that was changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changed {
    /// Its triangles as the map had them.
    pub was: Vec<Face>,
    pub now: Vec<Now>,
}

/// One triangle of a mesh as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub face: Face,
    /// The one of [`Changed::was`] it was.
    pub from: Option<usize>,
    /// Whether a person made it since the map was opened.
    pub by_hand: bool,
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Face {
    fn points(&self) -> [Vec3; 3] {
        self.corners.map(|[x, y, z, ..]| [x, y, z])
    }

    /// The way it faces; none of a face that is nothing.
    fn normal(&self) -> Option<Vec3> {
        let [a, b, c] = self.points();
        let n = cross(sub(b, a), sub(c, a));
        let long = dot(n, n).sqrt();
        (long > 1e-9).then(|| n.map(|v| v / long))
    }

    /// Whether `part` is on it and faces the same way: a build cuts a face
    /// where two rooms meet, so one is found by its parts.
    fn holds(&self, part: &Face) -> bool {
        let (Some(n), Some(its)) = (self.normal(), part.normal()) else { return false };
        if dot(n, its) < 0.999 {
            return false;
        }
        let [a, b, c] = self.points();
        let [p, q, r] = part.points();
        let middle: Vec3 = std::array::from_fn(|k| (p[k] + q[k] + r[k]) / 3.0);
        if dot(n, sub(middle, a)).abs() > ON {
            return false;
        }
        let edges = [(a, b), (b, c), (c, a)];
        edges.iter().all(|(from, to)| dot(n, cross(sub(*to, *from), sub(middle, *from))) >= 0.0)
    }
}

impl Made {
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    fn holding(&self, part: &Face) -> Option<usize> {
        self.faces.iter().position(|f| f.holds(part))
    }

    /// These after `meshes` were changed: with those made since, without
    /// those that were deleted, and the others as they are.
    pub fn after(&self, meshes: &[Changed]) -> Made {
        // Which of the faces each triangle was a part of.
        let owners: Vec<Vec<Option<usize>>> =
            meshes.iter().map(|m| m.was.iter().map(|f| self.holding(f)).collect()).collect();
        let mut touched = vec![false; self.faces.len()];
        for (mesh, owners) in meshes.iter().zip(&owners) {
            let mut same = vec![false; mesh.was.len()];
            for now in &mesh.now {
                if let Some(from) = now.from.filter(|i| mesh.was.get(*i) == Some(&now.face)) {
                    same[from] = true;
                }
            }
            for (owner, same) in owners.iter().zip(same) {
                if let Some(face) = owner.filter(|_| !same) {
                    touched[face] = true;
                }
            }
        }
        let kept = self.faces.iter().zip(&touched).filter(|(_, touched)| !**touched);
        let mut faces: Vec<Face> = kept.map(|(f, _)| f.clone()).collect();
        for (mesh, owners) in meshes.iter().zip(&owners) {
            for now in &mesh.now {
                // One that was cut has no number of its own any more.
                let owner = match now.from {
                    Some(from) => owners.get(from).copied().flatten(),
                    None => self.holding(&now.face),
                };
                if now.by_hand || owner.is_some_and(|face| touched[face]) {
                    faces.push(now.face.clone());
                }
            }
        }
        Made { faces, of_the_disc: self.of_the_disc }
    }

    /// `base`, built with `options`, with them in it, drawn and solid.
    pub(crate) fn stand_in(&self, base: Scene, options: &Options) -> Result<Scene> {
        if self.is_empty() {
            return Ok(base);
        }
        let mut shaders: Vec<&str> = Vec::new();
        let mut faces: Vec<([Corner; 3], u32)> = Vec::new();
        for face in &self.faces {
            let Some(normal) = face.normal() else { continue };
            let known = shaders.iter().position(|s| *s == face.shader);
            let material = known.unwrap_or_else(|| {
                shaders.push(&face.shader);
                shaders.len() - 1
            });
            let corners = face.corners.map(|[x, y, z, u, v]| ([x, y, z], normal, [u, v]));
            faces.push((corners, material as u32));
        }
        let rings: Vec<([Vec3; 3], u32)> = faces.iter().map(|(c, m)| (c.map(|(at, ..)| at), *m)).collect();
        let scene = Scene {
            up: structure_import::Up::Z,
            metres: Some(structure_import::level::METRES_PER_UNIT),
            materials: shaders.iter().map(|s| look(&base.materials, s)).collect(),
            meshes: vec![mesh_of("made by hand", faces), collision_of(rings.iter().map(|(ring, m)| (ring.as_slice(), *m)))],
            notes: Vec::new(),
        };
        join(&base, options, &scene).map_err(|e| Error::Structure(format!("the faces made by hand: {e}")))
    }
}

/// What a face that wore `shader` in the built map is drawn with in the next.
/// A shader the build made of a picture goes with the old structure, and is
/// named after the material, so it is that material again; with a number when
/// several have the name.
fn look(materials: &[Material], shader: &str) -> Material {
    let full = |m: &Material| names::parse(&m.name).full();
    let leaf = shader.rsplit('\\').next().unwrap_or(shader).to_lowercase();
    let first = leaf.trim_end_matches(|c: char| c.is_ascii_digit()).strip_suffix('_').unwrap_or(&leaf);
    let drawn = || materials.iter().filter(|m| names::parse(&m.name).drawn());
    let named = |want: &str| drawn().find(|m| structure_import::build::stem(&full(m)) == want);
    let found = drawn().find(|m| full(m).eq_ignore_ascii_case(shader)).or_else(|| named(&leaf)).or_else(|| named(first));
    match found {
        // Without what its name says of the faces that wore it.
        Some(m) => Material { name: full(m), two_sided: false, ..m.clone() },
        None => Material { name: shader.to_owned(), colour: [1.0; 4], picture: None, two_sided: false, cut_out: false },
    }
}

fn fail(at: &Path, e: impl std::fmt::Display) -> Error {
    Error::Structure(format!("{}: {e}", at.display()))
}

/// Those of the map that keeps `sources` (`sources/<map>` of a package).
pub fn read(sources: &Path) -> Result<Made> {
    let at = sources.join(FILE);
    match hostfs::read(&at) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| fail(&at, e)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Made::default()),
        Err(e) => Err(fail(&at, e)),
    }
}

/// Keeps `made` in `sources` as those of the map, or that it has none.
pub fn write(sources: &Path, made: &Made) -> Result<()> {
    let at = sources.join(FILE);
    if made.is_empty() {
        return crate::build::remove_if_there(&at).map_err(|e| fail(&at, e));
    }
    let text = serde_json::to_vec(made).map_err(|e| fail(&at, e))?;
    content::store::write_atomic(&at, &text).map_err(|e| fail(&at, e))
}

#[cfg(test)]
#[path = "made_tests.rs"]
mod tests;
