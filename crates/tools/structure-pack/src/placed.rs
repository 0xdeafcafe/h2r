//! The structures placed in a level, as the level keeps them
//! (docs/apps/studio/structure-pack.md, "In a level"): which one and where,
//! in words and numbers. The geometry is in the pack, never here, so this
//! file can be given to anyone. Only what a person made by hand to join two of
//! them is here itself ([`crate::handmade`]), and a shared map leaves it out.

use std::fmt::Write;

use mesh_edit::math::Vec3;
use serde::Deserialize;

use crate::along::ThingKind;
use crate::handmade::Handmade;
use crate::pack::{Index, Packed, Stand};
use crate::played::Played;
use crate::recipe::Recipe;
use crate::slice::{Cut, Keep, Left, Plane, middle_of};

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

/// One structure of the pack, standing in a level: whole, or what flat cuts
/// left of it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    /// Its own name in this level, which never changes.
    pub id: u32,
    pub key: String,
    pub at: Vec3,
    #[serde(default)]
    pub turn: f32,
    /// Where of the structure `at` is. It has another middle once it is cut.
    #[serde(default)]
    pub middle: Vec3,
    /// Which of what a game is played with came along too: where players
    /// start, flags, weapons and vehicles. Only a whole level has any.
    #[serde(default)]
    pub played: Played,
    /// What is left of it is on the kept side of each.
    #[serde(default, rename = "cut")]
    pub cuts: Vec<Cut>,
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

    /// Where all of it would stand, when a part of it stands here.
    pub fn whole_stand(&self) -> Stand {
        let stand = self.stand();
        Stand {
            at: stand.point(self.middle.map(|x| 0.0 - x)),
            ..stand
        }
    }

    /// Whether the two are the same of the same structure, wherever they
    /// stand.
    pub fn is_as(&self, other: &Placed) -> bool {
        self.key == other.key
            && self.cuts == other.cuts
            && self.middle == other.middle
            && self.played == other.played
    }

    /// What tells its shape from any other's: its key, and its cuts when it
    /// has any.
    pub fn shape(&self) -> String {
        if self.cuts.is_empty() {
            return self.key.clone();
        }
        let mut out = self.key.clone();
        for cut in &self.cuts {
            let _ = write!(out, " {} {:?}", cut.keep.key(), cut.plane);
        }
        let _ = write!(out, " {:?}", self.middle);
        out
    }

    /// What of `packed`, which is all of the structure, it is.
    pub fn of(&self, packed: &Packed) -> Packed {
        let all = packed.things.iter().all(|t| self.played.brings(t.kind));
        if self.cuts.is_empty() && all {
            return packed.clone();
        }
        packed.sliced(&self.cuts, self.middle, self.played)
    }

    /// What of `faces`, which are all of the structure's, it is.
    pub fn faces(&self, faces: Vec<[Vec3; 3]>) -> Vec<[Vec3; 3]> {
        if self.cuts.is_empty() {
            return faces;
        }
        let left = Left::new(&self.cuts);
        let own = |p: Vec3| std::array::from_fn(|k| p[k] - self.middle[k]);
        let kept = faces.into_iter().flat_map(|f| left.face(f));
        kept.map(|f| f.map(own)).collect()
    }

    /// What of `rings`, the flat faces that are all of the structure's, it is.
    pub fn rings(&self, rings: &[Vec<Vec3>]) -> Vec<Vec<Vec3>> {
        if self.cuts.is_empty() {
            return rings.to_vec();
        }
        let left = Left::new(&self.cuts);
        let own = |p: Vec3| std::array::from_fn(|k| p[k] - self.middle[k]);
        let kept = rings.iter().filter_map(|r| left.ring(r));
        kept.map(|r| r.into_iter().map(own).collect()).collect()
    }

    /// Why its numbers are none, if they are not.
    fn problem(&self) -> Option<&'static str> {
        let numbers = self.at.iter().chain(&self.middle).chain([&self.turn]);
        if !numbers.into_iter().all(|x| x.is_finite()) {
            return Some("at and turn are numbers");
        }
        self.cuts.iter().find_map(Cut::problem)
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
    /// As [`Placed::played`].
    #[serde(default)]
    pub played: Played,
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
    /// As [`Placed::played`].
    #[serde(default)]
    pub played: Option<Played>,
    /// Whether a whole level stands there with its ground.
    #[serde(default)]
    pub ground: Option<bool>,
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
    /// Recipes the pack need not have: those of whole levels, which are cut
    /// for it when a map is built with them ([`crate::whole::recipe`]).
    pub wholes: Vec<Recipe>,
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
    /// The things made by hand among them, faces and all.
    #[serde(default)]
    pub handmade: Vec<Handmade>,
}

impl Default for Placements {
    fn default() -> Placements {
        Placements {
            format: FORMAT,
            placed: Vec::new(),
            recipes: Vec::new(),
            buildings: Vec::new(),
            handmade: Vec::new(),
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
            if let Some(why) = p.problem() {
                return bad(why);
            }
            if read.name(&p.key).is_none() {
                return bad(&format!("there is no recipe for {}", p.key));
            }
        }
        for h in &read.handmade {
            if let Some(why) = h.problem() {
                return Err(format!("{}: {why}", h.name));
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

    /// The thing made by hand `key` that stands in the level.
    pub fn made_by_hand(&self, key: &str) -> Option<&Handmade> {
        self.handmade.iter().find(|h| h.key == key)
    }

    /// Stands a thing made by hand in the level, and gives it its number.
    pub fn add_handmade(&mut self, made: &Handmade, stand: Stand) -> u32 {
        let id = self.stand(&made.key, stand);
        if self.made_by_hand(&made.key).is_none() {
            self.handmade.push(made.clone());
        }
        id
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
                    // `stand` is all of the building's, and a part of it stands
                    // where that has it.
                    (p.at, p.turn) = (stand.point(p.middle), stand.turn);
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

    /// Makes number `id` the whole level `recipe`, with its ground or
    /// without. Where it stands and what was cut off it stay.
    pub fn becomes(&mut self, id: u32, recipe: &Recipe) -> Result<(), String> {
        let gone = || format!("no structure {id} stands in the map");
        let p = self.get_mut(id).ok_or_else(gone)?;
        if !p.key.starts_with(crate::whole::KEY) {
            return Err(format!("{} is no whole level: only those have ground of their own", p.key));
        }
        p.key.clone_from(&recipe.key);
        if self.recipe(&recipe.key).is_none() {
            self.recipes.push(recipe.clone());
        }
        self.tidy();
        Ok(())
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
            middle: [0.0; 3],
            played: Played::default(),
            cuts: Vec::new(),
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
            p.played = m.played.unwrap_or(p.played);
        }
        let grounds = change.moves.iter().filter_map(|m| Some((m.id, m.ground?)));
        for (id, ground) in grounds {
            let had = to.get(id).map(|p| p.key.clone()).unwrap_or_default();
            let key = crate::whole::key_with(&had, ground);
            let recipe = change.wholes.iter().find(|r| r.key == key);
            let recipe = recipe.or(to.recipe(&key)).cloned();
            let recipe = recipe.ok_or_else(|| format!("move: {had} is no whole level: only those have ground of their own"))?;
            to.becomes(id, &recipe)?;
        }
        let of_pack = |key: &str| {
            let whole = change.wholes.iter().find(|r| r.key == key);
            let row = pack.get(key).map(|row| &row.summary.recipe);
            whole
                .or(row)
                .ok_or_else(|| format!("the pack has no structure {key}"))
        };
        if change.renew {
            // There is one way only to cut nothing.
            for r in to.recipes.iter_mut().filter(|r| !r.is_whole()) {
                r.clone_from(of_pack(&r.key)?);
            }
        }
        let mut ids = Vec::new();
        for a in &change.add {
            let stand = Stand {
                at: a.at,
                turn: a.turn,
            };
            let id = to.add(of_pack(&a.key)?, stand);
            if let Some(p) = to.get_mut(id) {
                p.played = a.played;
            }
            ids.push(id);
        }
        for p in &to.placed {
            if let Some(why) = p.problem() {
                return Err(format!("{}: {why}", p.key));
            }
        }
        *self = to;
        Ok(ids)
    }

    /// Cuts number `id` along `plane`, a place and a direction in the map, into
    /// two that stand where it stood. `faces` are all of its structure's, in
    /// its own space. It stays the part in front of the plane, and the answer
    /// is the number of the part behind. None where the plane does not meet it.
    pub fn slice(
        &mut self,
        id: u32,
        plane: &Plane,
        faces: &[[Vec3; 3]],
    ) -> Result<Option<u32>, String> {
        let gone = || format!("no structure {id} stands in the map");
        let whole = self.get(id).ok_or_else(gone)?.clone();
        let stand = whole.stand();
        let plane = plane
            .within(&stand, whole.middle)
            .ok_or("at and normal are numbers, and normal has a length")?;
        let part = |keep: Keep| {
            let mut p = whole.clone();
            p.cuts.push(Cut { plane, keep });
            let left = Left::new(&p.cuts);
            let kept = faces.iter().flat_map(|f| left.face(*f));
            let middle = middle_of(kept, whole.middle[2])?;
            p.at = stand.point(std::array::from_fn(|k| middle[k] - whole.middle[k]));
            p.middle = middle;
            // What came to the map goes with the part it is in.
            let own = |at: Vec3| -> Vec3 {
                let at = stand.point_back(at);
                std::array::from_fn(|k| at[k] + whole.middle[k])
            };
            p.things.retain(|t| left.owns(own(t.at)));
            Some(p)
        };
        let (Some(front), Some(mut back)) = (part(Keep::Front), part(Keep::Back)) else {
            return Ok(None);
        };
        back.id = self.stand(&whole.key, stand);
        let new = back.id;
        for p in [front, back] {
            if let Some(at) = self.get_mut(p.id) {
                *at = p;
            }
        }
        Ok(Some(new))
    }

    pub fn get(&self, id: u32) -> Option<&Placed> {
        self.placed.iter().find(|p| p.id == id)
    }

    /// Whether a whole level stands there, or what cuts left of anything.
    pub fn has_whole_or_part(&self) -> bool {
        self.recipes.iter().any(Recipe::is_whole) || self.placed.iter().any(|p| !p.cuts.is_empty())
    }

    /// What a person calls structure or building `key`.
    pub fn name(&self, key: &str) -> Option<&str> {
        let recipe = self.recipe(key).map(|r| r.name.as_str());
        let building = || self.building(key).map(|b| b.name.as_str());
        recipe.or_else(building).or_else(|| self.made_by_hand(key).map(|h| h.name.as_str()))
    }

    /// What a person calls number `id`: the later ones of a name have a
    /// number after it, in the order they came.
    pub fn title(&self, id: u32) -> Option<String> {
        let of = |p: &Placed| self.name(&p.key);
        let name = of(self.get(id)?)?;
        let before = self.placed.iter().filter(|p| p.id < id && of(p) == Some(name)).count();
        Some(match before {
            0 => name.to_owned(),
            n => format!("{name} {}", n + 1),
        })
    }

    /// Stands another of what `from` stands as number `id`.
    pub fn add_as(&mut self, from: &Placements, id: u32, stand: Stand) -> Result<u32, String> {
        let gone = || format!("no structure {id} stands in the map");
        let of = from.get(id).ok_or_else(gone)?;
        let new = match (from.recipe(&of.key), from.building(&of.key)) {
            (Some(recipe), _) => self.add(recipe, stand),
            (None, Some(building)) => self.add_building(building, stand, None)?,
            (None, None) => match from.made_by_hand(&of.key) {
                Some(made) => self.add_handmade(made, stand),
                None => return Err(gone()),
            },
        };
        if let Some(p) = self.get_mut(new) {
            (p.middle, p.played) = (of.middle, of.played);
            p.cuts.clone_from(&of.cuts);
        }
        Ok(new)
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
                let same = |q: &Placed| q.is_as(p) && q.stand() == p.stand();
                let cut = match (self.recipe(&p.key), other.recipe(&p.key)) {
                    (Some(a), Some(b)) => a.cuts_as(b),
                    // The key of any other says what it is made of.
                    (None, None) => self.name(&p.key).is_some() && other.name(&p.key).is_some(),
                    _ => false,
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
        self.handmade.retain(|h| stands(&h.key));
    }

    pub fn to_toml(&self) -> String {
        let mut out = format!("format = {}\n", self.format);
        for p in &self.placed {
            let _ = write!(
                out,
                "\n[[placed]]\nid = {}\nkey = \"{}\"\nat = {:?}\nturn = {:?}\n",
                p.id, p.key, p.at, p.turn
            );
            if p.middle != [0.0; 3] {
                let _ = writeln!(out, "middle = {:?}", p.middle);
            }
            if !p.played.is_none() {
                let _ = writeln!(out, "played = {}", p.played.to_toml());
            }
            for cut in &p.cuts {
                let _ = write!(
                    out,
                    "\n[[placed.cut]]\nplane = {:?}\nkeep = \"{}\"\n",
                    cut.plane,
                    cut.keep.key()
                );
            }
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
        self.handmade.iter().for_each(|h| h.write(&mut out));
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
    fn the_second_of_a_name_has_a_number_after_it() {
        let mut p = Placements::default();
        let stand = Stand { at: [0.0; 3], turn: 0.0 };
        for key in ["tower", "bridge", "tower"] {
            let named = Recipe { name: key.into(), ..tower(key) };
            p.add(&named, stand);
        }
        let titles = [1, 2, 3, 4].map(|id| p.title(id));
        assert_eq!(titles, [Some("tower".into()), Some("bridge".into()), Some("tower 2".into()), None]);
        p.remove(1).unwrap();
        assert_eq!(p.title(3).as_deref(), Some("tower"));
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
            played: None,
            ground: None,
        };
        let bad = Change {
            remove: vec![ids[0]],
            moves: vec![moved.clone()],
            add: vec![Add {
                key: "gate".into(),
                at: [0.0; 3],
                turn: 0.0,
                played: Played::default(),
            }],
            ..Change::default()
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
