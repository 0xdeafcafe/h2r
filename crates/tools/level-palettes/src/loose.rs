//! The rocks and plants that stand loose in a level's own geometry.
//!
//! A level's makers built most of its rocks and many of its trees into the
//! structure as instanced objects, so no tag places them. An object made of
//! rock counts as loose when it is a lump of a size to be put down somewhere
//! else: closed nearly all round, not flat, and not as large as a hillside.
//! The rest of the rock and ground is kept, with what ruled it out.

use std::collections::BTreeMap;

use building_kit::{Face, Part, Structure};
use serde::{Deserialize, Serialize};
use structure_pack::{Matter, Words, is_street, matter};

use crate::footing::{Floors, Footing, footing};

type Vec3 = [f32; 3];

/// Of an object's drawn area, the share that has to be rock.
const ROCK: f32 = 0.9;
/// And plant: a tree brings the soil round its foot.
const PLANT: f32 = 0.5;
/// The longest side of a loose rock, world units. Longer is a hillside.
const LONGEST: f32 = 25.0;
/// The shortest, below which it is a scrap.
const SHORTEST: f32 = 0.1;
/// The least a rock's shortest side may be of its longest.
const FLAT: f32 = 0.15;
/// How far a rock may be open: 0 is closed all round, 1 a flat sheet. One
/// sunk in the ground has no underside.
const OPEN: f32 = 0.6;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    Rock,
    Plant,
}

/// One object of a level's own geometry, however often it stands there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loose {
    pub level: String,
    pub bsp: u32,
    /// The instanced geometry definition.
    pub object: u32,
    pub subject: Subject,
    /// Shader tag paths, the most area first.
    pub materials: Vec<String>,
    /// Its extents where it first stands.
    pub extents: Vec3,
    /// The sphere round the middle of those extents.
    pub radius: f32,
    pub triangles: u32,
    pub area: f32,
    /// How many times it stands in this structure.
    pub placed: u32,
    /// The number of the placement its extents are from, and how it stands
    /// there.
    pub first: Option<u32>,
    pub footing: Footing,
    pub collision: bool,
    /// What rules it out as a loose thing.
    pub not_loose: Option<String>,
}

impl Loose {
    /// The same object in another structure or level, turned or scaled, has
    /// the same form.
    pub(crate) fn form(&self) -> (Subject, u32, i64, Vec<String>) {
        let round = self.area / (self.radius * self.radius).max(1e-6);
        let mut materials = self.materials.clone();
        materials.sort();
        (
            self.subject,
            self.triangles,
            (round * 20.0).round() as i64,
            materials,
        )
    }
}

/// What a map says of an object besides its faces.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Stands {
    /// How many times it stands in the structure.
    pub times: u32,
    /// The number of the first of those placements.
    pub first: Option<u32>,
    pub collision: bool,
}

#[derive(Default)]
struct Sum {
    faces: u32,
    /// By material.
    area: BTreeMap<u16, f32>,
    /// Each face's area along the way it faces, added up.
    facing: Vec3,
    total: f32,
    corners: Vec<Vec3>,
}

/// The rock and plant objects of `structure`, which holds each object where
/// it first stands (`Part::Object` is its definition). `stands[n]`
/// is what else the map says of object `n`. `words` are the level's own.
pub fn loose(structure: &Structure, stands: &[Stands], words: &Words) -> Vec<Loose> {
    let made: Vec<Matter> = structure
        .materials
        .iter()
        .map(|m| match matter(m, words) {
            // A length of street is no rock.
            Matter::Ground if is_street(&m.name) => Matter::Built,
            is => is,
        })
        .collect();
    let mut objects: BTreeMap<u32, Sum> = BTreeMap::new();
    for face in &structure.faces {
        let Part::Object(object) = face.part else {
            continue;
        };
        if made.get(usize::from(face.material)) == Some(&Matter::Unseen) {
            continue;
        }
        objects.entry(object).or_default().add(face);
    }
    // What goes by whether it is loose is found first: what is not is ground
    // the rest may stand on.
    let mut found = BTreeMap::new();
    for (object, sum) in &objects {
        let Some(subject) = sum.subject(&made) else {
            continue;
        };
        let (low, high) = sum.bounds();
        let not_loose = match subject {
            Subject::Rock => sum.rules_out([0, 1, 2].map(|i| high[i] - low[i])),
            Subject::Plant => None,
        };
        found.insert(*object, (subject, not_loose));
    }
    let mut floors = Floors::default();
    for face in &structure.faces {
        let is = made.get(usize::from(face.material));
        let loose = match face.part {
            Part::Object(object) => matches!(found.get(&object), Some((_, None))),
            _ => false,
        };
        if !loose && matches!(is, Some(Matter::Ground | Matter::Built)) {
            let normal = |k: usize| face.corners.iter().map(|c| c.normal[k]).sum::<f32>();
            floors.add(face.corners.map(|c| c.position), [0, 1, 2].map(normal));
        }
    }
    let none = Floors::default();
    objects
        .into_iter()
        .filter_map(|(object, sum)| {
            let stand = stands.get(object as usize).copied().unwrap_or_default();
            let (subject, not_loose) = found.remove(&object)?;
            let (low, high) = sum.bounds();
            let extents = [0, 1, 2].map(|i| high[i] - low[i]);
            let middle = [0, 1, 2].map(|i| (high[i] + low[i]) * 0.5);
            let radius = sum
                .corners
                .iter()
                .map(|c| length(sub(*c, middle)))
                .fold(0.0, f32::max);
            let mut materials: Vec<(u16, f32)> = sum.area.iter().map(|(m, a)| (*m, *a)).collect();
            materials.sort_by(|a, b| b.1.total_cmp(&a.1));
            Some(Loose {
                level: structure.level.clone(),
                bsp: structure.bsp,
                object,
                subject,
                materials: materials
                    .into_iter()
                    .filter_map(|(m, _)| structure.materials.get(usize::from(m)))
                    .map(|m| m.name.clone())
                    .collect(),
                extents,
                radius,
                triangles: sum.faces,
                area: sum.total,
                placed: stand.times,
                first: stand.first,
                footing: {
                    // A hillside is not put down anywhere.
                    let on = if not_loose.is_none() { &floors } else { &none };
                    footing(sum.corners.as_chunks::<3>().0, subject, on)
                },
                collision: stand.collision,
                not_loose,
            })
        })
        .collect()
}

impl Sum {
    fn add(&mut self, face: &Face) {
        let [a, b, c] = face.corners.map(|c| c.position);
        let across = cross(sub(b, a), sub(c, a));
        let twice = length(across);
        // The corners may be in either order; their normals say which side
        // is seen.
        let mut seen = [0.0; 3];
        for corner in &face.corners {
            for i in 0..3 {
                seen[i] += corner.normal[i];
            }
        }
        let side = if dot(across, seen) < 0.0 { -0.5 } else { 0.5 };
        for i in 0..3 {
            self.facing[i] += across[i] * side;
        }
        *self.area.entry(face.material).or_default() += twice * 0.5;
        self.total += twice * 0.5;
        self.faces += 1;
        self.corners.extend([a, b, c]);
    }

    fn subject(&self, made: &[Matter]) -> Option<Subject> {
        if self.total <= 0.0 {
            return None;
        }
        let share = |what: Matter| {
            let is = |m: u16| made.get(usize::from(m)) == Some(&what);
            let area: f32 = self
                .area
                .iter()
                .filter(|(m, _)| is(**m))
                .map(|(_, a)| a)
                .sum();
            area / self.total
        };
        if share(Matter::Plant) >= PLANT {
            Some(Subject::Plant)
        } else if share(Matter::Ground) >= ROCK {
            Some(Subject::Rock)
        } else {
            None
        }
    }

    fn bounds(&self) -> (Vec3, Vec3) {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for c in &self.corners {
            for i in 0..3 {
                low[i] = low[i].min(c[i]);
                high[i] = high[i].max(c[i]);
            }
        }
        (low, high)
    }

    fn rules_out(&self, extents: Vec3) -> Option<String> {
        let longest = extents.into_iter().fold(0.0, f32::max);
        let shortest = extents.into_iter().fold(f32::MAX, f32::min);
        let open = length(self.facing) / self.total;
        if longest > LONGEST {
            Some(format!("{longest:.0} units long, a piece of hillside"))
        } else if longest < SHORTEST {
            Some("a scrap".to_string())
        } else if shortest < longest * FLAT {
            Some("flat, a patch of ground".to_string())
        } else if open > OPEN {
            Some("open at the back, a face of rock".to_string())
        } else {
            None
        }
    }
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use building_kit::{Corner, Material};

    const ROCK_NAME: &str = r"base\cliff_a";

    /// A box with the sides `sides` (-x, +x, -y, +y, -z, +z), its triangles
    /// in mixed order and its normals out.
    fn block(at: Vec3, size: Vec3, sides: [bool; 6], material: u16, object: u32) -> Vec<Face> {
        let mut faces = Vec::new();
        for (side, _) in sides.iter().enumerate().filter(|(_, on)| **on) {
            let axis = side / 2;
            let up = side % 2 == 1;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |a: f32, b: f32| {
                let mut p = at;
                p[axis] += if up { size[axis] } else { 0.0 };
                p[u] += a * size[u];
                p[v] += b * size[v];
                let mut normal = [0.0; 3];
                normal[axis] = if up { 1.0 } else { -1.0 };
                Corner {
                    position: p,
                    normal,
                    uv: [0.0; 2],
                }
            };
            for corners in [
                [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0)],
                [corner(0.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)],
            ] {
                faces.push(Face {
                    corners,
                    material,
                    part: Part::Object(object),
                });
            }
        }
        faces
    }

    pub(crate) fn structure(level: &str, materials: &[&str], faces: Vec<Face>) -> Structure {
        Structure {
            level: level.into(),
            materials: materials.iter().map(|m| Material::new(m, false)).collect(),
            faces,
            ..Structure::default()
        }
    }

    pub(crate) const NO_FLOOR: [bool; 6] = [true, true, true, true, false, true];

    pub(crate) fn rock(size: Vec3, object: u32) -> Vec<Face> {
        block([4.0, 5.0, 6.0], size, NO_FLOOR, 0, object)
    }

    #[test]
    fn a_lump_of_street_is_no_rock() {
        let s = structure("one", &[r"base\street_straight"], rock([2.0, 1.0, 1.5], 3));
        assert_eq!(loose(&s, &[], &Words::default()), []);
    }

    #[test]
    fn a_lump_of_rock_with_no_underside_is_loose() {
        let s = structure("one", &[ROCK_NAME], rock([2.0, 1.0, 1.5], 3));
        let found = loose(
            &s,
            &[Stands {
                times: 7,
                first: Some(40),
                collision: true,
            }; 4],
            &Words::default(),
        );
        assert_eq!(found.len(), 1);
        let r = &found[0];
        assert_eq!((r.object, r.placed, r.triangles), (3, 7, 10));
        // No ground is near it, so it is sunk by a tenth of its height.
        assert_eq!((r.first, r.footing.ground), (Some(40), 6.15));
        assert!(!r.footing.met);
        assert!(r.collision);
        assert_eq!(r.subject, Subject::Rock);
        assert_eq!(r.not_loose, None);
        for (got, want) in r.extents.into_iter().zip([2.0, 1.0, 1.5]) {
            assert!((got - want).abs() < 1e-4, "{:?}", r.extents);
        }
    }

    #[test]
    fn hillsides_patches_and_faces_of_rock_are_not() {
        let why = |faces| {
            let s = structure("one", &[ROCK_NAME], faces);
            loose(&s, &[], &Words::default())[0].not_loose.clone()
        };
        let says = |found: Option<String>, word: &str| {
            assert!(
                found.as_deref().is_some_and(|w| w.contains(word)),
                "{found:?}"
            );
        };
        says(why(rock([40.0, 12.0, 12.0], 0)), "hillside");
        says(why(rock([6.0, 6.0, 0.3], 0)), "patch");
        // The front and one side of a cliff.
        let sides = [false, true, false, true, false, false];
        says(why(block([0.0; 3], [4.0, 4.0, 4.0], sides, 0, 0)), "back");
    }

    #[test]
    fn a_tree_is_a_plant_and_a_wall_is_neither() {
        let materials = [ROCK_NAME, r"base\panel", r"base\tree_bark"];
        let all = [true; 6];
        let mut faces = block([0.0; 3], [3.0, 3.0, 3.0], all, 2, 0);
        faces.extend(block([0.0; 3], [1.0, 1.0, 0.2], all, 0, 0));
        faces.extend(block([9.0; 3], [3.0, 3.0, 3.0], all, 1, 1));
        // Half rock, half panel: a building on a rock.
        faces.extend(block([20.0; 3], [3.0, 3.0, 3.0], all, 1, 2));
        faces.extend(block([20.0; 3], [3.0, 3.0, 3.0], all, 0, 2));
        let found = loose(&structure("one", &materials, faces), &[], &Words::default());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].object, found[0].subject), (0, Subject::Plant));
        assert_eq!(found[0].materials, [r"base\tree_bark", ROCK_NAME]);
    }

    #[test]
    fn rooms_and_hidden_faces_do_not_count() {
        let mut faces = rock([2.0, 1.0, 1.5], 0);
        // A hidden box round it would make it a hillside.
        faces.extend(block([-50.0; 3], [100.0; 3], [true; 6], 1, 0));
        let mut room = rock([2.0, 1.0, 1.5], 0);
        for f in &mut room {
            f.part = Part::Room(0);
        }
        faces.extend(room);
        let s = structure("one", &[ROCK_NAME, r"base\invisible_wall"], faces);
        let found = loose(&s, &[], &Words::default());
        assert_eq!((found.len(), found[0].triangles), (1, 10));
        assert_eq!(found[0].not_loose, None);
    }

    #[test]
    fn a_rock_stands_on_the_ground_of_its_level_and_on_no_other_rock() {
        let floor = |z: f32| {
            let mut faces = block([0.0, 0.0, z], [20.0, 20.0, 1.0], [false, false, false, false, false, true], 0, 0);
            for f in &mut faces {
                f.part = Part::Room(0);
            }
            faces
        };
        let ground = |others: Vec<Face>| {
            let mut faces = rock([2.0, 1.0, 1.5], 3);
            faces.extend(others);
            let s = structure("one", &[ROCK_NAME], faces);
            let found = loose(&s, &[], &Words::default());
            let r = found.iter().find(|r| r.object == 3).unwrap();
            (r.footing.met, (r.footing.ground * 100.0).round() as i32)
        };
        assert_eq!(ground(floor(5.5)), (true, 650));
        // A rock that lies against it, its top at 6.5.
        assert_eq!(ground(block([5.0, 5.2, 5.5], [2.0, 1.0, 1.0], [true; 6], 0, 4)), (false, 615));
        // As much of it a hillside is ground.
        assert_eq!(ground(block([0.0, 0.0, 5.5], [40.0, 20.0, 1.0], [true; 6], 0, 4)), (true, 650));
    }

    #[test]
    fn the_same_rock_scaled_has_the_same_form() {
        let of = |size, object| {
            let s = structure("one", &[ROCK_NAME], rock(size, object));
            loose(&s, &[], &Words::default())[0].form()
        };
        assert_eq!(of([2.0, 1.0, 1.5], 0), of([4.0, 2.0, 3.0], 5));
        assert_ne!(of([2.0, 1.0, 1.5], 0), of([2.0, 2.0, 2.0], 0));
    }
}
