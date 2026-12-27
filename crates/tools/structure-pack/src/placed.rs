//! The structures placed in a level, as the level keeps them
//! (docs/apps/studio/structure-pack.md, "In a level"): which one and where,
//! in words and numbers. The geometry is in the pack, never here, so this
//! file can be given to anyone.

use std::fmt::Write;

use mesh_edit::math::Vec3;
use serde::Deserialize;

use crate::along::ThingKind;
use crate::pack::{Index, Stand};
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

/// A building of the Building tool that stands in a level. Its file beside
/// this one says how it is made, and its geometry is in the player's own
/// folder: it is in no pack.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    /// Its name and what it is made of: another one when either changes.
    pub key: String,
    pub name: String,
    /// The file, beside the level's other sources.
    pub file: String,
}

/// A structure to put in a level.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub key: String,
    pub at: Vec3,
    #[serde(default)]
    pub turn: f32,
}

/// A structure of a level to put elsewhere. What is left out stays.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub id: u32,
    #[serde(default)]
    pub at: Option<Vec3>,
    #[serde(default)]
    pub turn: Option<f32>,
}

/// What to change of the structures in a level, all at once: each change
/// builds the level again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub remove: Vec<u32>,
    pub moves: Vec<Move>,
    pub add: Vec<Add>,
    /// Take the pack's cut of every structure that stands there.
    pub renew: bool,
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
    /// The buildings among them, in place of a recipe.
    #[serde(default, rename = "building")]
    pub buildings: Vec<Building>,
}

impl Default for Placements {
    fn default() -> Placements {
        Placements {
            format: FORMAT,
            placed: Vec::new(),
            recipes: Vec::new(),
            buildings: Vec::new(),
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
            if !read.recipes.iter().any(|r| r.key == p.key) && read.building(&p.key).is_none() {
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

    /// The building `key` that stands in the level.
    pub fn building(&self, key: &str) -> Option<&Building> {
        self.buildings.iter().find(|b| b.key == key)
    }

    /// Stands a structure in the level, and gives it its number.
    pub fn add(&mut self, recipe: &Recipe, stand: Stand) -> u32 {
        let id = self.stand(&recipe.key, stand);
        match self.recipes.iter_mut().find(|r| r.key == recipe.key) {
            Some(had) => had.clone_from(recipe),
            None => self.recipes.push(recipe.clone()),
        }
        id
    }

    /// Stands a building in the level, in place of the building `over` when
    /// it is given, and gives it its number. A file is one building: others
    /// that stand by the same file become this one where they are.
    pub fn add_building(
        &mut self,
        building: &Building,
        stand: Stand,
        over: Option<u32>,
    ) -> Result<u32, String> {
        if !stand.at.iter().chain([&stand.turn]).all(|x| x.is_finite()) {
            return Err("at and turn are numbers".into());
        }
        let id = match over {
            None => self.stand(&building.key, stand),
            Some(id) => {
                let is_one = |p: &&Placed| p.id == id && self.building(&p.key).is_some();
                if !self.placed.iter().any(|p| is_one(&p)) {
                    return Err(format!("no building {id} stands in the map"));
                }
                if let Some(p) = self.get_mut(id) {
                    p.key.clone_from(&building.key);
                    (p.at, p.turn) = (stand.at, stand.turn);
                }
                id
            }
        };
        let older = |b: &&Building| b.file == building.file && b.key != building.key;
        for b in self.buildings.iter().filter(older) {
            for p in self.placed.iter_mut().filter(|p| p.key == b.key) {
                p.key.clone_from(&building.key);
            }
        }
        match self.buildings.iter_mut().find(|b| b.key == building.key) {
            Some(had) => had.clone_from(building),
            None => self.buildings.push(building.clone()),
        }
        self.tidy();
        Ok(id)
    }

    fn stand(&mut self, key: &str, stand: Stand) -> u32 {
        let id = self
            .placed
            .iter()
            .map(|p| p.id)
            .max()
            .map_or(1, |id| id + 1);
        self.placed.push(Placed {
            id,
            key: key.into(),
            at: stand.at,
            turn: stand.turn,
            things: Vec::new(),
        });
        id
    }

    /// Makes `change`, or none of it and why. The answer is the number of each
    /// structure added.
    pub fn change(&mut self, pack: &Index, change: &Change) -> Result<Vec<u32>, String> {
        let mut to = self.clone();
        for id in &change.remove {
            to.remove(*id)
                .ok_or_else(|| format!("remove: no structure {id} stands in the map"))?;
        }
        for m in &change.moves {
            let p = to
                .get_mut(m.id)
                .ok_or_else(|| format!("move: no structure {} stands in the map", m.id))?;
            p.at = m.at.unwrap_or(p.at);
            p.turn = m.turn.unwrap_or(p.turn);
        }
        let of_pack = |key: &str| {
            let row = pack.get(key).map(|row| &row.summary.recipe);
            row.ok_or_else(|| format!("the pack has no structure {key}"))
        };
        if change.renew {
            for r in &mut to.recipes {
                r.clone_from(of_pack(&r.key)?);
            }
        }
        let mut ids = Vec::new();
        for a in &change.add {
            let stand = Stand {
                at: a.at,
                turn: a.turn,
            };
            ids.push(to.add(of_pack(&a.key)?, stand));
        }
        for p in &to.placed {
            if !p.at.iter().chain([&p.turn]).all(|x| x.is_finite()) {
                return Err(format!("{}: at and turn are numbers", p.key));
            }
        }
        *self = to;
        Ok(ids)
    }

    pub fn get(&self, id: u32) -> Option<&Placed> {
        self.placed.iter().find(|p| p.id == id)
    }

    /// What a person calls structure or building `key`.
    pub fn name(&self, key: &str) -> Option<&str> {
        let recipe = self.recipe(key).map(|r| r.name.as_str());
        recipe.or_else(|| self.building(key).map(|b| b.name.as_str()))
    }

    /// Stands another of what `from` stands as number `id`.
    pub fn add_as(&mut self, from: &Placements, id: u32, stand: Stand) -> Result<u32, String> {
        let gone = || format!("no structure {id} stands in the map");
        let key = &from.get(id).ok_or_else(gone)?.key;
        match (from.recipe(key), from.building(key)) {
            (Some(recipe), _) => Ok(self.add(recipe, stand)),
            (None, Some(building)) => self.add_building(building, stand, None),
            (None, None) => Err(gone()),
        }
    }

    /// Stands number `id` here as it does in `from`, in place of any that
    /// has the number.
    pub fn put(&mut self, from: &Placements, id: u32) -> Result<(), String> {
        let gone = || format!("no structure {id} stands in the map");
        let p = from.get(id).ok_or_else(gone)?.clone();
        self.remove(id);
        let new = self.add_as(from, id, p.stand())?;
        if let Some(at) = self.get_mut(new) {
            *at = p;
        }
        Ok(())
    }

    /// What the level says of structure `key`.
    pub fn recipe(&self, key: &str) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.key == key)
    }

    /// Whether the two stand the same structures in the same places, so that
    /// a level built with one needs no building for the other. What the
    /// structures brought along is not looked at.
    pub fn stands_as(&self, other: &Placements) -> bool {
        self.placed.len() == other.placed.len()
            && self.placed.iter().all(|p| {
                let same = |q: &Placed| q.key == p.key && q.stand() == p.stand();
                let cut = match (self.recipe(&p.key), other.recipe(&p.key)) {
                    (Some(a), Some(b)) => a.cuts_as(b),
                    // A building's key says what it is made of.
                    _ => self.building(&p.key).is_some() && other.building(&p.key).is_some(),
                };
                other.get(p.id).is_some_and(same) && cut
            })
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Placed> {
        self.placed.iter_mut().find(|p| p.id == id)
    }

    /// Takes one away. Its recipe goes with the last of its kind.
    pub fn remove(&mut self, id: u32) -> Option<Placed> {
        let at = self.placed.iter().position(|p| p.id == id)?;
        let gone = self.placed.remove(at);
        self.tidy();
        Some(gone)
    }

    /// Lets go of the recipes and buildings nothing stands by.
    fn tidy(&mut self) {
        let placed = &self.placed;
        let stands = |key: &str| placed.iter().any(|p| p.key == key);
        self.recipes.retain(|r| stands(&r.key));
        self.buildings.retain(|b| stands(&b.key));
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
        // A name in quotes is written the same in both.
        let quoted = |text: &str| serde_json::to_string(text).unwrap_or_default();
        for b in &self.buildings {
            let [key, name, file] = [&b.key, &b.name, &b.file].map(|t| quoted(t));
            let _ = write!(
                out,
                "\n[[building]]\nkey = {key}\nname = {name}\nfile = {file}\n"
            );
        }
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
    fn a_name_is_only_a_label_and_a_volume_is_not() {
        let one = recipe(Vec::new());
        let mut other = one.clone();
        (other.name, other.note) = ("Gate".into(), "The way in.".into());
        other.state = crate::recipe::State::Named;
        other.tags = vec!["way in".into()];
        assert!(one.cuts_as(&other));
        other.ground += 1.0;
        assert!(!one.cuts_as(&other));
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
    fn a_building_stands_by_its_own_name_and_file() {
        let temple = |key: &str| Building {
            key: key.into(),
            name: "The \"old\" temple".into(),
            file: "temple.building.yaml".into(),
        };
        let stand = |x: f32| Stand {
            at: [x, 0.0, 0.0],
            turn: 90.0,
        };
        let mut p = Placements::default();
        let tower = p.add(&tower("tower"), stand(0.0));
        let id = p.add_building(&temple("temple-1"), stand(9.0), None);
        assert_eq!(id, Ok(2));
        let text = p.to_toml();
        assert_eq!(Placements::parse(&text), Ok(p.clone()), "{text}");
        // Built again, it is the same one of the level's, and so is the other.
        assert_eq!(p.add_building(&temple("temple-1"), stand(5.0), None), Ok(3));
        let id = p.add_building(&temple("temple-2"), stand(8.0), Some(2));
        assert_eq!((id, p.placed.len(), p.buildings.len()), (Ok(2), 3, 1));
        assert_eq!(
            (p.placed[2].key.as_str(), p.placed[2].at[0]),
            ("temple-2", 5.0)
        );
        assert_eq!(
            (p.placed[1].key.as_str(), p.placed[1].at[0]),
            ("temple-2", 8.0)
        );
        assert!(
            p.add_building(&temple("a"), stand(0.0), Some(tower))
                .is_err()
        );
        assert!(p.add_building(&temple("a"), stand(f32::NAN), None).is_err());
        assert_eq!(p.name("temple-2"), Some("The \"old\" temple"));
        assert!(p.stands_as(&p.clone()), "a building stands as itself");
        let mut two = p.clone();
        assert_eq!(two.add_as(&p, 2, stand(20.0)), Ok(4));
        assert!(!two.stands_as(&p) && two.buildings.len() == 1);
        assert!(two.add_as(&p, 9, stand(20.0)).is_err());
        two.remove(1).unwrap();
        two.put(&p, 2).unwrap();
        two.put(&p, 1).unwrap();
        assert_eq!((two.get(1), two.get(2)), (p.get(1), p.get(2)));
        assert_eq!((two.placed.len(), two.recipes.len()), (4, 1));
        p.remove(2).unwrap();
        p.remove(3).unwrap();
        assert!(p.buildings.is_empty() && p.recipes.len() == 1);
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
    fn a_change_is_made_whole_or_not_at_all() {
        let mut p = Placements::default();
        let stand = Stand {
            at: [0.0; 3],
            turn: 45.0,
        };
        let ids = ["tower", "tower"].map(|key| p.add(&tower(key), stand));
        let nothing = Index::default();
        let moved = Move {
            id: ids[1],
            at: Some([4.0, 0.0, 0.0]),
            turn: None,
        };
        let bad = Change {
            remove: vec![ids[0]],
            moves: vec![moved.clone()],
            add: vec![Add {
                key: "gate".into(),
                at: [0.0; 3],
                turn: 0.0,
            }],
            renew: false,
        };
        let before = p.clone();
        let why = p.change(&nothing, &bad).unwrap_err();
        assert_eq!(why, "the pack has no structure gate");
        assert_eq!(p, before);

        let good = Change {
            add: Vec::new(),
            ..bad
        };
        assert_eq!(p.change(&nothing, &good), Ok(Vec::new()));
        assert_eq!(p.placed.len(), 1);
        assert_eq!((p.placed[0].at, p.placed[0].turn), ([4.0, 0.0, 0.0], 45.0));
        assert!(p.change(&nothing, &good).is_err(), "it is gone already");
        let far = Change {
            moves: vec![Move {
                at: Some([f32::INFINITY, 0.0, 0.0]),
                ..moved
            }],
            ..Change::default()
        };
        assert!(p.change(&nothing, &far).is_err());
        let renew = Change {
            renew: true,
            ..Change::default()
        };
        assert!(
            p.change(&nothing, &renew).is_err(),
            "the pack has none to take"
        );
    }

    #[test]
    fn two_that_stand_alike_need_no_building() {
        let stand = Stand {
            at: [1.0, 2.0, 0.0],
            turn: 90.0,
        };
        let mut one = Placements::default();
        let ids = ["tower", "bridge"].map(|key| one.add(&tower(key), stand));
        let mut other = one.clone();
        other.placed.reverse();
        other.placed[0].things.push(Brought {
            kind: ThingKind::Machine,
            index: 4,
            at: [1.0, 0.0, 3.0],
        });
        other.recipes[0].name = "Gate".into();
        assert!(one.stands_as(&other) && other.stands_as(&one));
        other.get_mut(ids[1]).unwrap().turn = 180.0;
        assert!(!one.stands_as(&other));
        let mut cut = one.clone();
        cut.recipes[0].ground += 1.0;
        assert!(!one.stands_as(&cut));
        let mut fewer = one.clone();
        fewer.remove(ids[0]).unwrap();
        assert!(!one.stands_as(&fewer) && !fewer.stands_as(&one));
        assert!(Placements::default().stands_as(&Placements::default()));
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
