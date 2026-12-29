//! What a connection can be made of: the materials the two sides wear, by
//! names short enough to ask with, and how large each one's picture is on
//! them.

use building_kit::{Material, MaterialKind};
use mesh_edit::math::{length, sub};

use crate::answer::What;
use crate::area::{Skin, area_of, corners, facing, nearest_between};
use crate::lip::Lip;
use crate::open::FLOOR;

/// The most names that are asked with.
const MOST: usize = 120;
/// How near the edges a material counts as what is worn there.
const NEAR: f32 = 6.0;
/// Pictures a unit where nothing says.
const USUAL: f32 = 0.5;

/// What the level is made of, the most used first.
#[derive(Clone, Debug, PartialEq)]
pub struct Materials {
    /// Shaders, by path.
    pub paths: Vec<String>,
    /// What each is called in the question: no two alike.
    pub names: Vec<String>,
    /// How many times each one's picture goes into a unit.
    scale: Vec<f32>,
    floor: usize,
    wall: usize,
    glass: Option<usize>,
}

#[derive(Default)]
struct Worn {
    path: String,
    area: f32,
    picture: f32,
    /// On floors and on walls near the edges.
    floor: f32,
    wall: f32,
}

fn is_glass(path: &str) -> bool {
    let path = path.to_lowercase();
    path.contains("glass") || path.contains("window")
}

/// Whether a connection could be made of it.
fn is_made_of(path: &str) -> bool {
    match Material::new(path, false).kind {
        MaterialKind::Clear => is_glass(path),
        MaterialKind::Dressing => false,
        // `level_read` calls a face with no shader `(no shader)`.
        _ => !path.is_empty() && !path.starts_with('('),
    }
}

/// The last word of each path, with the one before it where two are alike.
fn names(paths: &[String]) -> Vec<String> {
    let last = |path: &str, n: usize| {
        let parts: Vec<&str> = path.rsplit(['\\', '/']).take(n).collect();
        parts.into_iter().rev().collect::<Vec<_>>().join("/").to_lowercase()
    };
    let mut out: Vec<String> = Vec::with_capacity(paths.len());
    for path in paths {
        let is_new = |name: &String| paths.iter().filter(|p| last(p.as_str(), name.split('/').count()) == *name).count() == 1;
        let name = (1..=4).map(|n| last(path, n)).find(is_new);
        out.push(name.unwrap_or_else(|| path.to_lowercase()));
    }
    out
}

impl Materials {
    pub(crate) fn new(skins: [&Skin; 2], lips: [&Lip; 2]) -> Materials {
        let mut worn: Vec<Worn> = Vec::new();
        for (skin, lip) in skins.into_iter().zip(lips) {
            let of: Vec<Option<usize>> = skin.materials.iter().map(|path| {
                if !is_made_of(path) {
                    return None;
                }
                let known = worn.iter().position(|w| w.path.eq_ignore_ascii_case(path));
                Some(known.unwrap_or_else(|| {
                    worn.push(Worn { path: path.clone(), ..Worn::default() });
                    worn.len() - 1
                }))
            }).collect();
            for face in &skin.faces {
                let Some(Some(at)) = of.get(usize::from(face.material)) else { continue };
                let t = corners(face);
                let area = area_of(t);
                let [a, b, c] = face.corners.map(|c| c.uv);
                let picture = 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs();
                let w = &mut worn[*at];
                w.area += area;
                w.picture += picture;
                if t.iter().any(|p| length(sub(nearest_between(lip.line, *p), *p)) <= NEAR) {
                    let up = facing(face)[2];
                    if up >= FLOOR {
                        w.floor += area;
                    } else if up.abs() < FLOOR {
                        w.wall += area;
                    }
                }
            }
        }
        worn.retain(|w| w.area > 0.0);
        if worn.is_empty() {
            // Sides of nothing but plants and sky still wear something.
            let path = skins.iter().find_map(|s| s.materials.first()).cloned().unwrap_or_default();
            worn.push(Worn { path, ..Worn::default() });
        }
        worn.sort_by(|a, b| b.area.total_cmp(&a.area).then_with(|| a.path.cmp(&b.path)));
        worn.truncate(MOST);
        let most = |by: &dyn Fn(&Worn) -> f32| {
            let solid = (0..worn.len()).filter(|i| !is_glass(&worn[*i].path));
            solid.max_by(|i, j| by(&worn[*i]).total_cmp(&by(&worn[*j])).then(j.cmp(i))).unwrap_or(0)
        };
        let (area, picture) = worn.iter().fold((0.0, 0.0), |(a, p), w| (a + w.area, p + w.picture));
        let scale = |area: f32, picture: f32| {
            let scale = (picture / area.max(1e-6)).sqrt();
            (0.01..=50.0).contains(&scale).then_some(scale)
        };
        let usual = scale(area, picture).unwrap_or(USUAL);
        let paths: Vec<String> = worn.iter().map(|w| w.path.clone()).collect();
        Materials {
            names: names(&paths),
            scale: worn.iter().map(|w| scale(w.area, w.picture).unwrap_or(usual)).collect(),
            floor: most(&|w| w.floor),
            wall: most(&|w| w.wall),
            glass: worn.iter().position(|w| is_glass(&w.path)),
            paths,
        }
    }

    /// The one that is called `name`.
    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        let same = |n: &String| n.eq_ignore_ascii_case(name);
        self.names.iter().position(same).or_else(|| self.paths.iter().position(same))
    }

    /// What a `what` wears when nobody says. None for a window in a level
    /// with no glass.
    pub(crate) fn usual(&self, what: What) -> Option<usize> {
        match what {
            What::Floor | What::Ramp => Some(self.floor),
            What::Wall | What::Roof | What::Beam => Some(self.wall),
            What::Window => self.glass,
        }
    }

    pub(crate) fn has_glass(&self) -> bool {
        self.glass.is_some()
    }

    /// How many times a unit has the picture of material `at`.
    pub(crate) fn scale(&self, at: usize) -> f32 {
        self.scale.get(at).copied().unwrap_or(USUAL)
    }
}
