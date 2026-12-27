//! One object of a level's own geometry by itself, to draw a small picture
//! of (docs/apps/studio/level-palettes.md, "Pictures").

use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use building_kit::{Corner, Part, Structure};
use editor_core::MapSource;
use map::TagId;
use structure_import::Picture;
use structure_pack::{Matter, Recipes, Words, matter};

use crate::building::{self, Placements};
use crate::looks::Looks;

/// An object as it first stands in its level.
pub struct Sight {
    pub faces: Vec<Seen>,
    pub skins: Vec<Skin>,
}

/// A triangle of it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Seen {
    pub corners: [Corner; 3],
    /// Into [`Sight::skins`].
    pub skin: usize,
}

/// What some of its faces are drawn with.
pub struct Skin {
    /// None when the material has none that can be read.
    pub picture: Option<Picture>,
    /// The picture's alpha is what is cut out of it, as round leaves.
    pub cut_out: bool,
}

/// A level whose objects are looked at one by one.
pub struct Standing {
    structures: Vec<Structure>,
    shaders: Vec<Vec<TagId>>,
    words: Words,
    looks: Looks,
}

impl Standing {
    /// Reads the whole level: keep it while its objects are asked for.
    pub fn open(source: &MapSource, level: &str) -> Result<Standing> {
        let recipes = Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))?;
        let row = recipes.levels.iter().find(|row| row.name == level);
        let read = building::level(source, level, Placements::First)?;
        Ok(Standing {
            structures: read.structures,
            shaders: read.shaders,
            words: row.map(|row| row.words()).unwrap_or_default(),
            looks: Looks::open(source, level)?,
        })
    }

    /// The instanced object `object` of structure `bsp`. None when nothing of
    /// it is drawn.
    pub fn object(&mut self, bsp: u32, object: u32) -> Option<Sight> {
        let at = self.structures.iter().position(|s| s.bsp == bsp)?;
        let structure = &self.structures[at];
        let (faces, made) = seen(structure, object, &self.words);
        if faces.is_empty() {
            return None;
        }
        let skins = made.into_iter().map(|(material, cut_out)| {
            let shader = self.shaders[at].get(usize::from(material));
            let name = &structure.materials[usize::from(material)].name;
            let picture = shader.and_then(|shader| self.looks.picture(*shader, name));
            Skin { picture, cut_out }
        });
        Some(Sight {
            skins: skins.collect(),
            faces,
        })
    }
}

/// The faces of `object` that are drawn, and the materials they use: which of
/// the structure's each is, and whether it is cut out as a plant's is.
fn seen(structure: &Structure, object: u32, words: &Words) -> (Vec<Seen>, Vec<(u16, bool)>) {
    let mut made: Vec<(u16, bool)> = Vec::new();
    let mut known: BTreeMap<u16, Option<usize>> = BTreeMap::new();
    let mut faces = Vec::new();
    for face in &structure.faces {
        if face.part != Part::Object(object) {
            continue;
        }
        let skin = *known.entry(face.material).or_insert_with(|| {
            let material = structure.materials.get(usize::from(face.material))?;
            let is = matter(material, words);
            (is != Matter::Unseen).then(|| {
                made.push((face.material, is == Matter::Plant));
                made.len() - 1
            })
        });
        if let Some(skin) = skin {
            faces.push(Seen {
                corners: face.corners,
                skin,
            });
        }
    }
    (faces, made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use building_kit::{Face, Material};

    #[test]
    fn an_object_is_seen_without_the_rest_of_its_level() {
        let face = |material, part| Face {
            corners: [Corner::default(); 3],
            material,
            part,
        };
        let names = [r"base\cliff_a", r"base\fern_bush", r"base\sky"];
        let structure = Structure {
            materials: names.map(|n| Material::new(n, false)).to_vec(),
            faces: vec![
                face(0, Part::Room(3)),
                face(1, Part::Object(3)),
                face(0, Part::Object(3)),
                face(2, Part::Object(3)),
                face(1, Part::Object(3)),
                face(0, Part::Object(4)),
            ],
            ..Structure::default()
        };
        let (faces, made) = seen(&structure, 3, &Words::default());
        assert_eq!(made, [(1, true), (0, false)], "leaves are cut out");
        let skins: Vec<usize> = faces.iter().map(|f| f.skin).collect();
        assert_eq!(skins, [0, 1, 0], "and the sky is not drawn");
        assert_eq!(seen(&structure, 9, &Words::default()).0, []);
    }
}
