//! What a model's file says: where each part is, how many triangles it has,
//! where it is open, and which parts are still joined to another.

use std::collections::{BTreeMap, HashMap};

use crate::doc::{Model, Role};
use crate::steps::Facts;

/// One mesh of a model's file, in the model's space ([`crate::marks`]).
#[derive(Clone, Copy, Debug)]
pub struct Raw<'a> {
    pub name: &'a str,
    pub points: &'a [[f32; 3]],
    pub triangles: &'a [[u32; 3]],
}

/// The box round one part.
#[derive(Clone, Debug, PartialEq)]
pub struct Shaped {
    pub name: String,
    pub low: [f32; 3],
    pub high: [f32; 3],
}

impl Shaped {
    pub fn middle(&self) -> [f32; 3] {
        std::array::from_fn(|n| (self.low[n] + self.high[n]) / 2.0)
    }

    pub fn size(&self) -> [f32; 3] {
        std::array::from_fn(|n| self.high[n] - self.low[n])
    }
}

/// The box round all of `parts`; none when there are none.
pub fn whole(parts: &[Shaped]) -> Option<Shaped> {
    let mut all = parts.first()?.clone();
    all.name = String::new();
    for p in parts {
        for n in 0..3 {
            all.low[n] = all.low[n].min(p.low[n]);
            all.high[n] = all.high[n].max(p.high[n]);
        }
    }
    Some(all)
}

/// Each mesh of a file with a triangle in it, boxed.
pub fn boxes(meshes: &[Raw<'_>]) -> Vec<Shaped> {
    let mut out = Vec::new();
    for m in meshes {
        let mut used = m.triangles.iter().flatten().filter_map(|i| m.points.get(*i as usize)).peekable();
        let Some(first) = used.peek().copied().copied() else { continue };
        let (mut low, mut high) = (first, first);
        for p in used {
            for n in 0..3 {
                low[n] = low[n].min(p[n]);
                high[n] = high[n].max(p[n]);
            }
        }
        out.push(Shaped { name: m.name.to_owned(), low, high });
    }
    out
}

/// Edges with one triangle. Corners at one place are one corner, so a seam
/// of the paint is no hole.
fn open_edges(m: &Raw<'_>) -> usize {
    let mut at: HashMap<[u32; 3], u32> = HashMap::new();
    let same: Vec<u32> = m
        .points
        .iter()
        .map(|p| {
            let next = at.len() as u32;
            // `+ 0.0` makes the two zeros one.
            *at.entry(p.map(|v| (v + 0.0).to_bits())).or_insert(next)
        })
        .collect();
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for t in m.triangles {
        let [a, b, c] = t.map(|i| same.get(i as usize).copied().unwrap_or_default());
        if a == b || b == c || c == a {
            continue;
        }
        for (x, y) in [(a, b), (b, c), (c, a)] {
            *edges.entry((x.min(y), x.max(y))).or_default() += 1;
        }
    }
    edges.values().filter(|n| **n == 1).count()
}

/// What is measured of the file, against the parts `model` lists.
pub fn facts(model: &Model, meshes: &[Raw<'_>], materials: Vec<String>) -> Facts {
    let moves = |r: Role| matches!(r, Role::Wheel | Role::TurretYaw | Role::TurretPitch);
    Facts {
        triangles: meshes.iter().map(|m| m.triangles.len()).sum(),
        materials,
        joined: model.parts.iter().filter(|p| moves(p.role) && !meshes.iter().any(|m| m.name == p.name)).map(|p| p.name.clone()).collect(),
        off_ground: whole(&boxes(meshes)).map_or(0.0, |b| b.low[2]),
        holes: meshes.iter().map(open_edges).sum(),
    }
}

/// What a part is, by the words in its name.
pub fn role(name: &str) -> Role {
    let name = name.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if says(&["wheel", "tyre", "tire"]) && !says(&["steering"]) {
        Role::Wheel
    } else if says(&["barrel", "gun", "cannon", "pitch"]) {
        Role::TurretPitch
    } else if says(&["turret", "yaw"]) {
        Role::TurretYaw
    } else if says(&["door", "hatch"]) {
        Role::Door
    } else if says(&["panel", "bonnet", "hood", "bumper", "mudguard", "fender", "mirror", "bed"]) {
        Role::Panel
    } else {
        Role::Body
    }
}

/// `name` as the document can hold it, and not one of `taken`.
pub fn name_from(name: &str, fallback: &str, taken: &BTreeMap<String, usize>) -> String {
    let mut plain = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' };
        if c != '_' || !plain.ends_with('_') {
            plain.push(c);
        }
    }
    let plain = plain.trim_matches('_');
    let plain: String = if plain.is_empty() { fallback } else { plain }.chars().take(27).collect();
    if !taken.contains_key(&plain) {
        return plain;
    }
    (2..).map(|n| format!("{plain}_{n}")).find(|n| !taken.contains_key(n)).unwrap_or(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Part;

    const TETRA: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
    const CORNERS: [[f32; 3]; 4] = [[0.0, 0.0, 0.5], [1.0, 0.0, 0.5], [0.0, 1.0, 0.5], [0.0, 0.0, 1.5]];

    #[test]
    fn a_closed_shape_has_no_holes_and_an_open_one_does() {
        let closed = Raw { name: "body", points: &CORNERS, triangles: &TETRA };
        let open = Raw { triangles: &TETRA[..3], ..closed };
        let model = Model { parts: vec![Part { name: "wheel_fl".into(), role: Role::Wheel, pivot: [0.0; 3] }], ..Model::default() };
        let f = facts(&model, &[closed], vec!["paint".into()]);
        assert_eq!((f.holes, f.triangles, f.off_ground), (0, 4, 0.5));
        assert_eq!(f.joined, ["wheel_fl"]);
        assert_eq!(facts(&Model::default(), &[open], Vec::new()).holes, 3);
    }

    #[test]
    fn names_say_what_parts_are() {
        assert_eq!(role("Wheel_FL"), Role::Wheel);
        assert_eq!(role("steering_wheel"), Role::Body);
        assert_eq!(role("turret"), Role::TurretYaw);
        assert_eq!(role("door.L"), Role::Door);
        let mut taken = BTreeMap::new();
        assert_eq!(name_from("Door.L ", "part", &taken), "door_l");
        taken.insert("door_l".to_owned(), 0);
        assert_eq!(name_from("Door-L", "part", &taken), "door_l_2");
        assert_eq!(name_from("***", "part", &taken), "part");
    }
}
