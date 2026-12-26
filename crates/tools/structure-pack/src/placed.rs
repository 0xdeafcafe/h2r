//! The structures placed in a level, as the level keeps them
//! (docs/apps/studio/structure-pack.md, "In a level"): which one and where,
//! in words and numbers. The geometry is in the pack, never here, so this
//! file can be given to anyone.

use std::fmt::Write;

use mesh_edit::math::Vec3;
use serde::Deserialize;

use crate::along::ThingKind;
use crate::pack::Stand;
use crate::recipe::Recipe;

/// The file, beside the level's other sources.
pub const FILE: &str = "placed.toml";
pub const FORMAT: u32 = 1;

/// Something a structure brought into the level's scenario.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brought {
    pub kind: ThingKind,
    /// Its row in the level it is from.
    pub index: u32,
    /// Where it was put. It is not there any more once someone moves it.
    pub at: Vec3,
}

/// One structure of the pack, standing in a level.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    /// Its own name in this level, which never changes.
    pub id: u32,
    pub key: String,
    pub at: Vec3,
    #[serde(default)]
    pub turn: f32,
    #[serde(default, rename = "brought")]
    pub things: Vec<Brought>,
}

impl Placed {
    pub fn stand(&self) -> Stand {
        Stand {
            at: self.at,
            turn: self.turn,
        }
    }
}

/// All of a level's.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placements {
    pub format: u32,
    #[serde(default)]
    pub placed: Vec<Placed>,
    /// The recipe of each structure above, so that another player's pack can
    /// be built to have it.
    #[serde(default, rename = "structure")]
    pub recipes: Vec<Recipe>,
}

impl Default for Placements {
    fn default() -> Placements {
        Placements {
            format: FORMAT,
            placed: Vec::new(),
            recipes: Vec::new(),
        }
    }
}

impl Placements {
    pub fn parse(text: &str) -> Result<Placements, String> {
        let read: Placements = toml::from_str(text).map_err(|e| e.to_string())?;
        if read.format != FORMAT {
            return Err(format!(
                "format {} is not {FORMAT}, the one this build reads",
                read.format
            ));
        }
        for (i, p) in read.placed.iter().enumerate() {
            let bad = |why: &str| Err(format!("placed structure {}: {why}", p.id));
            if read.placed[..i].iter().any(|other| other.id == p.id) {
                return bad("it is there twice");
            }
            if !p.at.iter().chain([&p.turn]).all(|x| x.is_finite()) {
                return bad("at and turn are numbers");
            }
            if !read.recipes.iter().any(|r| r.key == p.key) {
                return bad(&format!("there is no recipe for {}", p.key));
            }
        }
        for r in &read.recipes {
            if let Some(why) = r.problems().into_iter().next() {
                return Err(format!("structure {}: {why}", r.key));
            }
        }
        Ok(read)
    }

    /// Stands a structure in the level, and gives it its number.
    pub fn add(&mut self, recipe: &Recipe, stand: Stand) -> u32 {
        let id = self
            .placed
            .iter()
            .map(|p| p.id)
            .max()
            .map_or(1, |id| id + 1);
        self.placed.push(Placed {
            id,
            key: recipe.key.clone(),
            at: stand.at,
            turn: stand.turn,
            things: Vec::new(),
        });
        match self.recipes.iter_mut().find(|r| r.key == recipe.key) {
            Some(had) => had.clone_from(recipe),
            None => self.recipes.push(recipe.clone()),
        }
        id
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Placed> {
        self.placed.iter_mut().find(|p| p.id == id)
    }

    /// Takes one away. Its recipe goes with the last of its kind.
    pub fn remove(&mut self, id: u32) -> Option<Placed> {
        let at = self.placed.iter().position(|p| p.id == id)?;
        let gone = self.placed.remove(at);
        let placed = &self.placed;
        self.recipes
            .retain(|r| placed.iter().any(|p| p.key == r.key));
        Some(gone)
    }

    pub fn to_toml(&self) -> String {
        let mut out = format!("format = {}\n", self.format);
        for p in &self.placed {
            let _ = write!(
                out,
                "\n[[placed]]\nid = {}\nkey = \"{}\"\nat = {:?}\nturn = {:?}\n",
                p.id, p.key, p.at, p.turn
            );
            for t in &p.things {
                let kind = serde_json::to_string(&t.kind).unwrap_or_default();
                let _ = write!(
                    out,
                    "\n[[placed.brought]]\nkind = {kind}\nindex = {}\nat = {:?}\n",
                    t.index, t.at
                );
            }
        }
        self.recipes.iter().for_each(|r| r.write(&mut out));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::recipe;
    use crate::recipe::Volume;

    fn tower(key: &str) -> Recipe {
        Recipe {
            key: key.into(),
            ..recipe(vec![Volume::Rooms { rooms: vec![3] }])
        }
    }

    #[test]
    fn a_level_keeps_words_and_numbers_and_reads_them_back() {
        let mut p = Placements::default();
        let stand = Stand {
            at: [1.5, -2.0, 0.25],
            turn: 90.0,
        };
        assert_eq!(p.add(&tower("tower"), stand), 1);
        assert_eq!(p.add(&tower("tower"), stand), 2);
        p.placed[1].things.push(Brought {
            kind: ThingKind::Machine,
            index: 4,
            at: [1.0, 0.0, 3.0],
        });
        let text = p.to_toml();
        assert_eq!(Placements::parse(&text), Ok(p.clone()), "{text}");
        assert_eq!(p.recipes.len(), 1);
        assert_eq!(p.placed[0].stand(), stand);
    }

    #[test]
    fn a_recipe_leaves_with_the_last_of_its_kind() {
        let mut p = Placements::default();
        let stand = Stand {
            at: [0.0; 3],
            turn: 0.0,
        };
        let ids = ["tower", "tower", "bridge"].map(|key| p.add(&tower(key), stand));
        p.remove(ids[0]).unwrap();
        assert_eq!(p.recipes.len(), 2);
        p.remove(ids[1]).unwrap();
        assert_eq!(p.recipes.len(), 1);
        assert!(p.remove(ids[1]).is_none());
        // A number is not given out twice while a later one is there.
        assert_eq!(p.add(&tower("tower"), stand), 4);
    }

    #[test]
    fn a_file_that_says_nothing_of_its_structure_is_refused() {
        let text = "format = 1\n[[placed]]\nid = 1\nkey = \"tower\"\nat = [0.0, 0.0, 0.0]\n";
        let why = Placements::parse(text).unwrap_err();
        assert_eq!(why, "placed structure 1: there is no recipe for tower");
        assert!(Placements::parse("format = 2\n").is_err());
        assert!(Placements::parse("format = 1\nfaces = [1]\n").is_err());
    }
}
