//! Everything that can be placed, each thing once, with every map it is in.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Deserializer, Serialize};
use structure_pack::recipe::{Kind as Build, Leave, LevelRow, State};
use structure_pack::{Recipe, Style};

use crate::evidence::{Evidence, Kind, Moves, Need};
use crate::footing::Footing;
use crate::loose::{Loose, Subject};
use crate::maker::{Look, lower};
use crate::names::plain_path;
use crate::sort::{Aside, Palette, Place, sort};

/// Where an object of a level's own geometry stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub level: String,
    /// Which of the level's structures.
    pub bsp: u32,
    /// Its instanced geometry definition there.
    pub object: u32,
    /// How many times it stands there.
    pub times: u32,
    /// The number of the first placement of it there.
    pub first: Option<u32>,
}

/// Where a thing is read from, which is what placing it takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Tag {
        group: String,
        path: String,
    },
    /// No tag places it. The first is the one its size is from.
    Level(Vec<Spot>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub source: Source,
    pub place: Place,
    /// What decided the place.
    pub why: String,
    /// The style: who made it. `None` when nothing says.
    pub look: Option<Look>,
    /// Its extents, world units, from its model.
    pub extents: Option<[f32; 3]>,
    /// A sphere round it. Without `extents` it is the tag's own number,
    /// which someone typed.
    pub radius: f32,
    /// The maps it is in, in the order they were read.
    pub maps: Vec<String>,
    pub moves: Moves,
    pub collision: bool,
    /// It has a physics body.
    pub physics: bool,
    /// Shader tag paths.
    pub materials: Vec<String>,
    /// The tags its own tag and model name. The whole set a new map takes is
    /// what these reach.
    pub needs: Vec<Need>,
    /// How a rock or a plant no tag places is built again from the player's
    /// own disc: a structure of one piece, placed as the structure pack's are.
    pub recipe: Option<Recipe>,
    /// How that rock or plant stands: `recipe`'s ground is this one's.
    pub footing: Option<Footing>,
}

/// Goes up when `sort` puts things elsewhere or more is read off the disc, so
/// a kept catalogue of the old rules does not read and is made again.
const RULES: u32 = 4;

fn these_rules<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    match u32::deserialize(d)? {
        RULES => Ok(RULES),
        other => Err(serde::de::Error::custom(format!(
            "sorted by rules {other}, and these are {RULES}"
        ))),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Catalogue {
    #[serde(deserialize_with = "these_rules")]
    rules: u32,
    /// By place, then kind, then name.
    pub entries: Vec<Entry>,
    /// The levels' names for people, by map.
    pub levels: BTreeMap<String, String>,
}

impl Default for Catalogue {
    fn default() -> Catalogue {
        Catalogue {
            rules: RULES,
            entries: Vec::new(),
            levels: BTreeMap::new(),
        }
    }
}

impl Catalogue {
    /// Sorts every tag and merges what the maps share. `levels` are the
    /// recipe file's: a level's name for people and who built it. `names`
    /// gives a list of tag paths their names, each different from the rest
    /// (`forge::palette::labels`).
    pub fn build(
        tags: Vec<Evidence>,
        loose: Vec<Loose>,
        levels: &[LevelRow],
        names: &dyn Fn(&[String]) -> Vec<String>,
    ) -> Catalogue {
        let mut entries = placed_by_tag(tags, names);
        entries.extend(in_levels(loose, levels));
        entries.sort_by(order);
        let title = |row: &LevelRow| (row.name.clone(), row.title.clone());
        Catalogue {
            rules: RULES,
            entries,
            levels: levels.iter().map(title).collect(),
        }
    }

    /// Where `entry` is from, for a person to read: "Waterworks", or
    /// "Waterworks and 3 more".
    pub fn from(&self, entry: &Entry) -> String {
        let mut titles = entry.maps.iter().filter_map(|m| self.levels.get(m));
        match (titles.next(), titles.count()) {
            (Some(first), 0) => first.clone(),
            (Some(first), more) => format!("{first} and {more} more"),
            (None, _) => "No level of its own".into(),
        }
    }

    pub fn palette(&self, palette: Palette) -> impl Iterator<Item = &Entry> {
        self.at(Place::Palette(palette))
    }

    pub fn aside(&self, aside: Aside) -> impl Iterator<Item = &Entry> {
        self.at(Place::Aside(aside))
    }

    /// What nothing speaks for.
    pub fn unsorted(&self) -> impl Iterator<Item = &Entry> {
        self.at(Place::Unsorted)
    }

    fn at(&self, place: Place) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.place == place)
    }
}

/// By place and kind. Names go by letter, and "Rock 2" before "Rock 10".
fn order(a: &Entry, b: &Entry) -> Ordering {
    let key = |e: &Entry| {
        let (level, number) = match &e.source {
            Source::Level(spots) => (
                spots.first().map(|s| s.level.clone()).unwrap_or_default(),
                e.name.split(' ').find_map(|w| w.parse::<u32>().ok()),
            ),
            Source::Tag { .. } => (String::new(), None),
        };
        (e.place, e.kind, level, number, e.name.to_lowercase())
    };
    key(a).cmp(&key(b))
}

fn placed_by_tag(tags: Vec<Evidence>, names: &dyn Fn(&[String]) -> Vec<String>) -> Vec<Entry> {
    // A turret is a vehicle's part when some vehicle's model carries it.
    let carried: HashSet<String> = tags
        .iter()
        .filter(|e| e.kind == Kind::Vehicle)
        .flat_map(|e| {
            let own = lower(&e.path);
            e.carries
                .iter()
                .map(|p| lower(p))
                .filter(move |p| *p != own)
        })
        .collect();
    let mut entries: BTreeMap<(Kind, String), Entry> = BTreeMap::new();
    for e in tags {
        let path = lower(&e.path);
        let part = e.kind == Kind::Vehicle && carried.contains(&path);
        if let Some(known) = entries.get_mut(&(e.kind, path.clone())) {
            if !known.maps.contains(&e.map) {
                known.maps.push(e.map);
            }
            continue;
        }
        let mut sorted = sort(&e);
        if part {
            sorted.place = Place::Aside(Aside::Part);
            sorted.why = "another vehicle's model carries it".to_string();
        }
        let entry = Entry {
            name: String::new(),
            kind: e.kind,
            place: sorted.place,
            why: sorted.why,
            look: sorted.look,
            extents: e.extents,
            radius: e.radius,
            maps: vec![e.map.clone()],
            moves: e.moves(),
            collision: e.collision,
            physics: e.physics,
            materials: e.materials,
            needs: e.needs,
            recipe: None,
            footing: None,
            source: Source::Tag {
                group: e.group,
                path: e.path,
            },
        };
        entries.insert((e.kind, path), entry);
    }
    let mut entries: Vec<Entry> = entries.into_values().collect();
    // Two kinds may share a name: the kind tells them apart.
    for same in entries.chunk_by_mut(|a, b| a.kind == b.kind) {
        let paths: Vec<String> = same
            .iter()
            .map(|e| match &e.source {
                Source::Tag { path, .. } => plain_path(path),
                Source::Level(_) => String::new(),
            })
            .collect();
        for (entry, name) in same.iter_mut().zip(names(&paths)) {
            entry.name = name;
        }
    }
    entries
}

/// The same rock in two levels, or in two structures of one, is one entry.
fn in_levels(loose: Vec<Loose>, levels: &[LevelRow]) -> Vec<Entry> {
    let row = |level: &str| levels.iter().find(|l| l.name == level);
    let mut known: HashMap<_, usize> = HashMap::new();
    let mut entries: Vec<(Subject, Entry)> = Vec::new();
    for l in loose {
        let spot = Spot {
            level: l.level.clone(),
            bsp: l.bsp,
            object: l.object,
            times: l.placed,
            first: l.first,
        };
        // Whether it is loose goes by its extents, which a turn changes.
        let form = (l.not_loose.is_some(), l.form());
        if let Some(at) = known.get(&form) {
            let entry = &mut entries[*at].1;
            if let Source::Level(spots) = &mut entry.source {
                spots.push(spot);
            }
            if !entry.maps.contains(&l.level) {
                entry.maps.push(l.level);
            }
            entry.collision |= l.collision;
            continue;
        }
        known.insert(form, entries.len());
        let recipe = row(&l.level).and_then(|row| one_piece(&l, row.style));
        let what = match l.subject {
            Subject::Rock => (Palette::Rocks, "it is a loose piece of rock"),
            Subject::Plant => (Palette::Plants, "most of it is a plant's materials"),
        };
        let (place, why) = match l.not_loose {
            Some(why) => (Place::Aside(Aside::Ground), why),
            None => (Place::Palette(what.0), what.1.to_string()),
        };
        entries.push((
            l.subject,
            Entry {
                name: String::new(),
                kind: Kind::Geometry,
                source: Source::Level(vec![spot]),
                place,
                why,
                look: Some(Look::Nature),
                extents: Some(l.extents),
                radius: l.radius,
                maps: vec![l.level],
                moves: Moves::Still,
                collision: l.collision,
                physics: false,
                materials: l.materials,
                needs: Vec::new(),
                footing: recipe.is_some().then_some(l.footing),
                recipe,
            },
        ));
    }
    // Numbered within the level it was first read from, the largest first.
    let mut by_size: Vec<usize> = (0..entries.len()).collect();
    by_size.sort_by(|a, b| entries[*b].1.radius.total_cmp(&entries[*a].1.radius));
    let mut numbers: HashMap<(String, &str), u32> = HashMap::new();
    for i in by_size {
        let (subject, entry) = &mut entries[i];
        let level = entry.maps[0].clone();
        let word = match (*subject, entry.place) {
            (_, Place::Aside(_)) => "Ground",
            (Subject::Rock, _) => "Rock",
            (Subject::Plant, _) => "Plant",
        };
        let title = row(&level).map_or_else(|| level.clone(), |row| row.title.clone());
        let number = numbers.entry((level, word)).or_default();
        *number += 1;
        entry.name = format!("{word} {number} ({title})");
        if let Some(recipe) = &mut entry.recipe {
            recipe.name.clone_from(&entry.name);
        }
    }
    entries.into_iter().map(|(_, e)| e).collect()
}

/// The structure of one piece that `l` is, where it first stands. The key goes
/// by the object's number on the disc: it holds when the limits of what is
/// loose move, which the number in the name does not.
fn one_piece(l: &Loose, style: Style) -> Option<Recipe> {
    if l.not_loose.is_some() {
        return None;
    }
    let what = match l.subject {
        Subject::Rock => "rock",
        Subject::Plant => "plant",
    };
    let level: String = lower(&l.level)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Some(Recipe {
        key: format!("{level}-{what}-{}-{}", l.bsp, l.object),
        name: String::new(),
        part_of: None,
        level: l.level.clone(),
        bsp: l.bsp,
        style,
        kind: Build::Props,
        // It is built when a person places it, which is the judging.
        state: State::Named,
        ground: l.footing.ground,
        front: 0.0,
        keep_ground: false,
        placements: Some(vec![l.first?]),
        cut: Vec::new(),
        leave: Leave::default(),
        tags: Vec::new(),
        capped: false,
        close: Vec::new(),
        note: String::new(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::loose::Stands;
    use crate::loose::tests::{rock, structure};
    use structure_pack::{Recipes, Words};

    fn last(paths: &[String]) -> Vec<String> {
        paths
            .iter()
            .map(|p| p.rsplit('\\').next().unwrap_or(p).to_string())
            .collect()
    }

    fn levels() -> Vec<LevelRow> {
        let row = |name: &str| LevelRow {
            name: name.into(),
            title: name.to_uppercase(),
            style: Style::Forerunner,
            ground: Vec::new(),
            built: Vec::new(),
            rock: Vec::new(),
        };
        vec![row("one"), row("two")]
    }

    pub(crate) fn tag(kind: Kind, group: &str, path: &str, map: &str, material: &str) -> Evidence {
        Evidence {
            model: true,
            materials: vec![material.into()],
            ..Evidence::new(kind, group, path, map)
        }
    }

    /// A catalogue of `tags` alone.
    pub(crate) fn build(tags: Vec<Evidence>) -> Catalogue {
        Catalogue::build(tags, Vec::new(), &levels(), &last)
    }

    pub(crate) fn catalogue() -> Catalogue {
        let bark = r"base\trees\oak_bark";
        let metal = r"base\human\metals\grey";
        let mut car = tag(Kind::Vehicle, "vehi", r"a\warthog\warthog", "one", metal);
        car.carries = vec![r"A\Warthog\gun".into()];
        let tags = vec![
            tag(Kind::Vehicle, "vehi", r"a\warthog\gun", "one", metal),
            car,
            tag(Kind::Scenery, "scen", r"a\trees\oak_sm", "one", bark),
            tag(Kind::Scenery, "scen", r"a\trees\oak_sm", "two", bark),
            tag(Kind::Crate, "bloc", r"a\flag\flag", "two", r"base\plain"),
        ];
        let mut stones = Vec::new();
        // Two different rocks in one level, and the first again in another,
        // twice the size.
        for (level, size, object) in [
            ("one", [2.0, 1.0, 1.5], 0),
            ("one", [3.0, 3.0, 3.0], 1),
            ("two", [4.0, 2.0, 3.0], 8),
            ("two", [60.0, 20.0, 20.0], 9),
        ] {
            let s = structure(level, &[r"base\cliff_a"], rock(size, object));
            let stands = vec![
                Stands {
                    times: 3,
                    first: Some(20),
                    collision: true
                };
                10
            ];
            stones.extend(crate::loose(&s, &stands, &Words::default()));
        }
        Catalogue::build(tags, stones, &levels(), &last)
    }

    fn names<'a>(entries: impl Iterator<Item = &'a Entry>) -> Vec<&'a str> {
        entries.map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn a_tag_in_two_maps_is_one_entry() {
        let c = catalogue();
        let plants: Vec<&Entry> = c.palette(Palette::Plants).collect();
        assert_eq!(plants.len(), 1);
        assert_eq!(plants[0].maps, ["one", "two"]);
        // The label is written out, the tag's path is not touched.
        assert_eq!(plants[0].name, "oak_small");
        assert_eq!(
            plants[0].source,
            Source::Tag {
                group: "scen".into(),
                path: r"a\trees\oak_sm".into()
            }
        );
    }

    #[test]
    fn an_entry_says_which_levels_it_is_from() {
        let c = catalogue();
        let from = |p: Palette| c.palette(p).map(|e| c.from(e)).collect::<Vec<_>>();
        assert_eq!(from(Palette::Plants), ["ONE and 1 more"]);
        assert_eq!(from(Palette::Rocks), ["ONE", "ONE and 1 more"]);
        let rocks: Vec<&str> = c.palette(Palette::Rocks).map(Entry::own_name).collect();
        assert_eq!(rocks, ["Rock 1", "Rock 2"]);
        let mut menu = c.entries[0].clone();
        menu.maps = vec!["mainmenu".into()];
        assert_eq!(c.from(&menu), "No level of its own");
    }

    #[test]
    fn a_turret_some_vehicle_carries_is_a_part() {
        let c = catalogue();
        assert_eq!(names(c.palette(Palette::Vehicles)), ["warthog"]);
        assert_eq!(names(c.aside(Aside::Part)), ["gun"]);
    }

    #[test]
    fn the_same_rock_in_two_levels_is_one_entry_at_every_spot() {
        let c = catalogue();
        // The larger is numbered first.
        assert_eq!(
            names(c.palette(Palette::Rocks)),
            ["Rock 1 (ONE)", "Rock 2 (ONE)"]
        );
        let shared = c.palette(Palette::Rocks).nth(1).expect("two rocks");
        assert_eq!(shared.maps, ["one", "two"]);
        let Source::Level(spots) = &shared.source else {
            panic!("{:?}", shared.source);
        };
        let at: Vec<(&str, u32, u32)> = spots
            .iter()
            .map(|s| (s.level.as_str(), s.object, s.times))
            .collect();
        assert_eq!(at, [("one", 0, 3), ("two", 8, 3)]);
        assert!(shared.collision);
        assert_eq!(names(c.aside(Aside::Ground)), ["Ground 1 (TWO)"]);
    }

    #[test]
    fn a_level_rock_carries_a_recipe_the_structure_pack_reads() {
        let c = catalogue();
        let structures: Vec<Recipe> = c.entries.iter().filter_map(|e| e.recipe.clone()).collect();
        assert_eq!(structures.len(), 2);
        let first = &structures[0];
        assert_eq!(
            (first.key.as_str(), first.name.as_str()),
            ("one-rock-0-1", "Rock 1 (ONE)")
        );
        // The rocks stand at a height of 6, no ground near them, and are sunk
        // by a tenth of their height, which is 3.
        assert_eq!((first.ground, &first.placements), (6.3, &Some(vec![20])));
        let rocks = c.palette(Palette::Rocks);
        assert!(rocks.eq(c.entries.iter().filter(|e| e.footing.is_some())));
        let file = Recipes {
            format: structure_pack::recipe::FORMAT,
            levels: levels(),
            structures,
        };
        assert_eq!(Recipes::parse(&file.to_toml()).as_ref(), Ok(&file));
        // Not what a tag places, nor a piece of hillside.
        assert!(c.aside(Aside::Ground).all(|e| e.recipe.is_none()));
        assert!(c.palette(Palette::Plants).all(|e| e.recipe.is_none()));
    }

    #[test]
    fn the_written_catalogue_reads_back() {
        let c = catalogue();
        let text = serde_json::to_string(&c).expect("it writes");
        let read: Catalogue = serde_json::from_str(&text).expect("it reads");
        assert_eq!(read, c);
    }

    #[test]
    fn what_nothing_speaks_for_is_kept() {
        assert_eq!(names(catalogue().unsorted()), ["flag"]);
    }
}
