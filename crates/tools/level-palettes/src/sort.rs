//! Which palette a tag belongs in, and why.
//!
//! What the tag is comes first: a vehicle is a vehicle. Then what its model
//! draws with. The words in its path come last, for a thing whose materials
//! say nothing. A thing nobody would place is set aside with the reason, and
//! one nothing speaks for is left unsorted.

use building_kit::Material;
use serde::{Deserialize, Serialize};
use structure_pack::{Matter, Words, is_street, matter};

use crate::evidence::{Evidence, Kind, Team};
use crate::maker::{Look, lower, maker, says};

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    Rocks,
    Plants,
    /// What the game strews over the ground as sprites: grass, pebbles,
    /// litter. Nothing of it can be stood on or picked up.
    Cover,
    Animals,
    Human,
    Covenant,
    Forerunner,
    Flood,
    Vehicles,
    Weapons,
    Lights,
    /// What a game is played with: flags and their bases, balls, bombs,
    /// teleporters.
    Game,
    Wreckage,
    /// Marks on a surface: scorches, stains, blood, tracks.
    Decals,
}

impl Palette {
    pub const ALL: [Palette; 14] = [
        Palette::Rocks,
        Palette::Plants,
        Palette::Cover,
        Palette::Animals,
        Palette::Human,
        Palette::Covenant,
        Palette::Forerunner,
        Palette::Flood,
        Palette::Vehicles,
        Palette::Weapons,
        Palette::Lights,
        Palette::Game,
        Palette::Wreckage,
        Palette::Decals,
    ];

    /// The word a command or a call takes.
    pub fn key(self) -> &'static str {
        match self {
            Palette::Rocks => "rocks",
            Palette::Plants => "plants",
            Palette::Cover => "cover",
            Palette::Animals => "animals",
            Palette::Human => "human",
            Palette::Covenant => "covenant",
            Palette::Forerunner => "forerunner",
            Palette::Flood => "flood",
            Palette::Vehicles => "vehicles",
            Palette::Weapons => "weapons",
            Palette::Lights => "lights",
            Palette::Game => "game",
            Palette::Wreckage => "wreckage",
            Palette::Decals => "decals",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Palette::Rocks => "Rocks",
            Palette::Plants => "Trees and plants",
            Palette::Cover => "Grass and ground cover",
            Palette::Animals => "Animals",
            Palette::Human => "Human",
            Palette::Covenant => "Covenant",
            Palette::Forerunner => "Forerunner",
            Palette::Flood => "Flood",
            Palette::Vehicles => "Vehicles",
            Palette::Weapons => "Weapons",
            Palette::Lights => "Lights and effects",
            Palette::Game => "Game",
            Palette::Wreckage => "Wreckage",
            Palette::Decals => "Decals and stains",
        }
    }

    pub fn of_key(key: &str) -> Option<Palette> {
        Palette::ALL.into_iter().find(|p| p.key() == key)
    }

    fn of_look(look: Look) -> Palette {
        match look {
            // Rocks are told apart before this is asked.
            Look::Nature => Palette::Plants,
            Look::Human => Palette::Human,
            Look::Covenant => Palette::Covenant,
            Look::Forerunner => Palette::Forerunner,
            Look::Flood => Palette::Flood,
        }
    }
}

/// Why a thing is in no palette though it could be placed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aside {
    /// What something breaks into.
    Broken,
    /// Made for a cutscene, or for the menu.
    Film,
    /// It draws nothing, or it stands in for something never made.
    Helper,
    /// Fired by a vehicle or a creature. Nobody holds it.
    Fired,
    /// It comes with the vehicle that carries it.
    Part,
    /// A piece of a level's ground, not a loose thing.
    Ground,
}

impl Aside {
    pub const ALL: [Aside; 6] = [
        Aside::Broken,
        Aside::Film,
        Aside::Helper,
        Aside::Fired,
        Aside::Part,
        Aside::Ground,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Aside::Broken => "Pieces of something broken",
            Aside::Film => "Made for cutscenes and the menu",
            Aside::Helper => "Draws nothing, or a stand-in",
            Aside::Fired => "Fired by a vehicle or a creature",
            Aside::Part => "Parts a vehicle brings with it",
            Aside::Ground => "Pieces of a level's ground",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Palette(Palette),
    Aside(Aside),
    Unsorted,
}

/// Where a thing goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Sorted {
    pub place: Place,
    /// Who made it, when anything says.
    pub look: Option<Look>,
    /// What decided it, for a person to read.
    pub why: String,
}

/// What one material says of the thing it is on.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Says {
    Rock,
    Plant,
    Made(Look),
    /// A lamp's lit face, by its name.
    Lamp(Option<Look>),
    /// Never drawn.
    Hidden,
    Nothing,
}

/// Plants the shared reader takes for ground, or has no word for.
const PLANTS: &[&str] = &[
    "grass*", "foliage*", "twig*", "flower*", "coconut*", "kelp*", "lilypad*",
];

fn read(material: &str) -> Says {
    // The decorators' own folder reads as plants whatever is in it.
    let path = lower(material).replace(r"scenarios\decorators\", "");
    let name = path.rsplit('\\').next().unwrap_or(&path);
    if says(name, "invis*") || says(name, "inviz*") {
        return Says::Hidden;
    }
    let look = maker(&path);
    // "rocket" starts as "rock" does.
    if look == Some(Look::Flood) || says(name, "rocket*") {
        return look.map_or(Says::Nothing, Says::Made);
    }
    if PLANTS.iter().any(|w| says(name, w)) {
        return Says::Plant;
    }
    match matter(&Material::new(&path, false), &Words::default()) {
        Matter::Plant => Says::Plant,
        // A thing is no piece of road: it has "road" in its name.
        Matter::Ground if is_street(name) => Says::Made(look.unwrap_or(Look::Human)),
        Matter::Ground => Says::Rock,
        Matter::Glow if lit(name) => Says::Lamp(look),
        // A screen, a power cell: lit, and not there to light a room.
        Matter::Glow | Matter::Built | Matter::Glass => look.map_or(Says::Nothing, Says::Made),
        Matter::Water => Says::Nothing,
        Matter::Unseen => Says::Hidden,
    }
}

/// Whether a name is a lamp's. A pale colour is not one.
fn lit(name: &str) -> bool {
    name.split('_').any(|w| {
        let pale = ["blue", "grey", "gray", "green"]
            .iter()
            .any(|c| w.ends_with(c));
        (w.contains("light") && !pale) || w.contains("lamp")
    })
}

/// A mark a decorator set paints on the ground or a wall, which is not a thing
/// to stand in a level: tracks, scorches, blood, stains.
const MARKS: &[&str] = &["tracks", "blast*", "blood*", "stain*", "decal*", "goo"];

fn is_mark(material: &str) -> bool {
    let name = lower(last(material));
    MARKS.iter().any(|w| says(&name, w))
}

/// The folders of what a game is played with.
const GAME: &[&str] = &[r"objects\multi\", r"objects\weapons\multiplayer\"];

fn is_game(path: &str) -> bool {
    let path = lower(path);
    GAME.iter().any(|folder| path.starts_with(folder))
}

/// What a wreck is called, in its own name or its folder's. What something
/// breaks into while a game runs is set aside before this is asked.
const WRECKS: &[&str] = &[
    "wreck*",
    "debris",
    "crashed",
    "destroyed",
    "damaged",
    "broken",
    "burned",
    "rubble",
    "junk",
];

fn is_wreck(path: &str) -> bool {
    let path = lower(path);
    path.split('\\')
        .any(|part| WRECKS.iter().any(|w| says(part, w)))
}

/// What the words of a thing's own path say, as a material would.
fn read_path(path: &str) -> Says {
    let path = lower(path);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    let rock = |part: &str| {
        ["rock*", "boulder*", "stalag*"]
            .iter()
            .any(|w| says(part, w))
    };
    if let Some(look) = maker(&path) {
        // A level's own rock: the folder names the level, the name says rock.
        return if look != Look::Flood && rock(name) {
            Says::Rock
        } else {
            Says::Made(look)
        };
    }
    let nature = path.split('\\').any(|p| p == "nature");
    if path.split('\\').any(rock) {
        Says::Rock
    } else if nature || PLANTS.iter().any(|w| says(name, w)) {
        Says::Plant
    } else {
        Says::Nothing
    }
}

/// What a tag is set aside for, before anything else is asked.
fn aside(e: &Evidence) -> Option<(Aside, &'static str)> {
    let path = lower(&e.path);
    let any = |f: &dyn Fn(&str) -> bool| path.split('\\').any(f);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    if e.kind == Kind::Weapon && !e.model {
        return Some((Aside::Fired, "it has no model to hold"));
    }
    if e.kind == Kind::Decorator {
        return None;
    }
    if any(&|p| says(p, "garbage") || says(p, "gib") || says(p, "gibs"))
        || name.contains("fragment")
    {
        return Some((Aside::Broken, "its folder is for broken pieces"));
    }
    if any(&|p| matches!(p, "cinematics" | "matte_paintings" | "ui"))
        || says(name, "cinematic*")
        || says(name, "cine")
        || says(name, "cin")
    {
        return Some((Aside::Film, "its folder is for cutscenes or the menu"));
    }
    if any(&|p| matches!(p, "incompetent" | "templates" | "special")) {
        return Some((Aside::Helper, "its folder is for stand-ins"));
    }
    None
}

/// Lights and effects among a thing's attachments.
fn shows(e: &Evidence) -> Option<&'static str> {
    let has = |group: &str| e.attachments.iter().any(|a| a == group);
    if has("ligh") || has("lens") {
        Some("a light")
    } else if has("effe") || has("cont") {
        Some("an effect")
    } else if has("lsnd") {
        Some("a sound")
    } else {
        None
    }
}

/// Which palette `e` belongs in.
pub fn sort(e: &Evidence) -> Sorted {
    let made = maker(&e.path);
    if let Some((aside, why)) = aside(e) {
        return Sorted {
            place: Place::Aside(aside),
            look: made,
            why: why.to_string(),
        };
    }
    let read: Vec<(&str, Says)> = e.materials.iter().map(|m| (m.as_str(), read(m))).collect();
    let count = Count::of(&read);
    // Who made it: its materials, then its name.
    let look = count.look().or(made);
    let palette = |palette, look, why: &str| Sorted {
        place: Place::Palette(palette),
        look,
        why: why.to_string(),
    };
    let game = "it is one of the pieces a game is played with";
    match e.kind {
        Kind::Weapon | Kind::Equipment if is_game(&e.path) => {
            return palette(Palette::Game, made, game);
        }
        Kind::Decal => return palette(Palette::Decals, made, "it is a decal"),
        // Most of what it paints is a picture on a surface, whatever it is a
        // picture of.
        Kind::Decorator if e.materials.iter().any(|m| is_mark(m)) => {
            let marks = e.materials.iter().filter(|m| is_mark(m)).take(3);
            let names: Vec<&str> = marks.map(|m| last(m)).collect();
            return palette(
                Palette::Decals,
                look,
                &format!("it paints marks ({})", names.join(", ")),
            );
        }
        // Sprites, whatever they are a picture of: a set of stones is no rock
        // to stand on.
        Kind::Decorator => {
            let look = match count.most(read_path(&e.path)) {
                Some(Says::Rock | Says::Plant) => Some(Look::Nature),
                Some(Says::Made(look)) => Some(look),
                _ => look,
            };
            let names: Vec<&str> = e.materials.iter().take(3).map(|m| last(m)).collect();
            return palette(
                Palette::Cover,
                look,
                &format!("the game strews it over the ground ({})", names.join(", ")),
            );
        }
        // A vehicle's or a weapon's name says who made it better than the
        // metal it is drawn with.
        Kind::Vehicle => return palette(Palette::Vehicles, made.or(look), "it is a vehicle"),
        Kind::Weapon => return palette(Palette::Weapons, made.or(look), "it is a weapon"),
        Kind::Equipment => {
            return palette(
                Palette::Weapons,
                made.or(look),
                "it is picked up like a weapon",
            );
        }
        Kind::Sound => return palette(Palette::Lights, made, "it is a sound with a place"),
        Kind::Creature => {
            return match (e.team, made) {
                (Some(Team::Flood), _) => palette(
                    Palette::Flood,
                    Some(Look::Flood),
                    "it is on the Flood's side",
                ),
                (Some(Team::Sentinel), _) => palette(
                    Palette::Forerunner,
                    Some(Look::Forerunner),
                    "it is on the Sentinels' side",
                ),
                (_, Some(look @ (Look::Flood | Look::Forerunner))) => {
                    palette(Palette::of_look(look), Some(look), "its name says so")
                }
                _ => palette(
                    Palette::Animals,
                    Some(Look::Nature),
                    "it is a wild creature",
                ),
            };
        }
        Kind::Scenery | Kind::Crate | Kind::Machine | Kind::Control | Kind::Geometry => {}
    }

    let drawn = read.iter().any(|(_, s)| *s != Says::Hidden);
    if !drawn {
        return match shows(e) {
            Some(what) => palette(
                Palette::Lights,
                made,
                &format!("it draws nothing itself and carries {what}"),
            ),
            // A model with no material at all is not proof of anything.
            None if e.model && read.is_empty() => by_path(e, look),
            None => Sorted {
                place: Place::Aside(Aside::Helper),
                look: made,
                why: "it draws nothing".to_string(),
            },
        };
    }

    if is_game(&e.path) {
        return palette(Palette::Game, look, game);
    }
    if is_wreck(&e.path) {
        return palette(Palette::Wreckage, look, "its name is a wreck's");
    }

    // Many things have a lamp on them. A light is called one, or is mostly lamp
    // and carries a light.
    let called = lower(&e.path).split('\\').any(lit);
    let mostly = count.lamps * 2 >= count.drawn && shows(e) == Some("a light");
    if count.lamps > 0 && (called || mostly) {
        return palette(
            Palette::Lights,
            look,
            &count.why("give off light", |s| matches!(s, Says::Lamp(_))),
        );
    }
    match count.most(read_path(&e.path)) {
        Some(Says::Rock) => palette(
            Palette::Rocks,
            Some(Look::Nature),
            &count.why("are rock or ground", |s| s == Says::Rock),
        ),
        Some(Says::Plant) => palette(
            Palette::Plants,
            Some(Look::Nature),
            &count.why("are plants", |s| s == Says::Plant),
        ),
        Some(Says::Made(look)) => palette(
            Palette::of_look(look),
            Some(look),
            &count.why(&format!("are {}", look.name()), |s| s == Says::Made(look)),
        ),
        _ => by_path(e, look),
    }
}

/// The last resort: the thing's own path.
fn by_path(e: &Evidence, look: Option<Look>) -> Sorted {
    let (place, look) = match read_path(&e.path) {
        Says::Rock => (Place::Palette(Palette::Rocks), Some(Look::Nature)),
        Says::Plant => (Place::Palette(Palette::Plants), Some(Look::Nature)),
        Says::Made(look) => (Place::Palette(Palette::of_look(look)), Some(look)),
        _ => (Place::Unsorted, look),
    };
    let why = match place {
        Place::Unsorted if e.materials.is_empty() => {
            "it names no material, and its path says nothing".to_string()
        }

        Place::Unsorted => {
            let names: Vec<&str> = e.materials.iter().take(3).map(|m| last(m)).collect();
            format!(
                "neither its materials ({}) nor its path say what it is",
                names.join(", ")
            )
        }
        _ => "its materials say nothing, its path does".to_string(),
    };
    Sorted { place, look, why }
}

/// The last part of a tag path.
fn last(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// What a thing's materials say between them.
struct Count<'a> {
    read: &'a [(&'a str, Says)],
    drawn: usize,
    lamps: usize,
}

impl<'a> Count<'a> {
    fn of(read: &'a [(&'a str, Says)]) -> Count<'a> {
        let count = |f: &dyn Fn(Says) -> bool| read.iter().filter(|(_, s)| f(*s)).count();
        Count {
            read,
            drawn: count(&|s| s != Says::Hidden),
            lamps: count(&|s| matches!(s, Says::Lamp(_))),
        }
    }

    fn times(&self, what: Says) -> usize {
        self.read.iter().filter(|(_, s)| *s == what).count()
    }

    /// What most of them say. Between two that are level, `path` decides,
    /// else nature: a planter is there for its plants.
    fn most(&self, path: Says) -> Option<Says> {
        const ALL: [Says; 6] = [
            Says::Plant,
            Says::Rock,
            Says::Made(Look::Flood),
            Says::Made(Look::Covenant),
            Says::Made(Look::Forerunner),
            Says::Made(Look::Human),
        ];
        let best = ALL
            .iter()
            .map(|s| self.times(*s))
            .max()
            .filter(|n| *n > 0)?;
        let level = || ALL.into_iter().filter(move |s| self.times(*s) == best);
        level().find(|s| *s == path).or_else(|| level().next())
    }

    /// Who made it, by the materials that say, lit ones as well.
    fn look(&self) -> Option<Look> {
        let looks = [Look::Flood, Look::Covenant, Look::Forerunner, Look::Human];
        let times = |l: Look| self.times(Says::Made(l)) + self.times(Says::Lamp(Some(l)));
        let best = looks.into_iter().map(times).max().filter(|n| *n > 0)?;
        looks.into_iter().find(|l| times(*l) == best)
    }

    /// "2 of 3 materials are plants (leaf, bark)".
    fn why(&self, what: &str, is: impl Fn(Says) -> bool) -> String {
        let names: Vec<&str> = self
            .read
            .iter()
            .filter(|(_, s)| is(*s))
            .map(|(m, _)| last(m))
            .collect();
        let shown = names.iter().take(3).copied().collect::<Vec<_>>().join(", ");
        let (n, of) = (names.len(), self.drawn);
        format!("{n} of {of} materials {what} ({shown})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scenery(path: &str, materials: &[&str]) -> Evidence {
        Evidence {
            model: true,
            materials: materials.iter().map(|m| m.to_string()).collect(),
            ..Evidence::new(Kind::Scenery, "scen", path, "one")
        }
    }

    fn place(e: &Evidence) -> Place {
        sort(e).place
    }

    #[test]
    fn materials_come_before_the_path() {
        // A plant filed under a covenant folder is a plant.
        let e = scenery(
            r"props\covenant\pot\pot",
            &[r"base\trees\palm_frond", r"base\trees\palm_bark"],
        );
        let sorted = sort(&e);
        assert_eq!(sorted.place, Place::Palette(Palette::Plants));
        assert_eq!(sorted.look, Some(Look::Nature));
        assert_eq!(
            sorted.why,
            "2 of 2 materials are plants (palm_frond, palm_bark)"
        );
    }

    #[test]
    fn the_path_decides_when_the_materials_say_nothing() {
        for (path, want) in [
            (r"props\nature\boulders\big\boulder_big", Palette::Rocks),
            (r"props\nature\shrubs\low", Palette::Plants),
            (r"props\lockout\rock_a\rock_a", Palette::Rocks),
            (r"props\covenant\box\box", Palette::Covenant),
            (r"props\zanzibar\bin\bin", Palette::Human),
        ] {
            let e = scenery(path, &[r"base\plain_grey"]);
            assert_eq!(place(&e), Place::Palette(want), "{path}");
        }
    }

    #[test]
    fn a_thing_nothing_speaks_for_is_unsorted_and_says_why() {
        let sorted = sort(&scenery(r"props\flag\flag", &[r"base\plain_grey"]));
        assert_eq!(sorted.place, Place::Unsorted);
        assert!(sorted.why.contains("plain_grey"), "{}", sorted.why);
    }

    #[test]
    fn who_made_it_goes_by_most_of_its_materials() {
        let e = scenery(
            r"props\thing\thing",
            &[
                r"base\forerunner\metals\panel_a",
                r"base\forerunner\metals\panel_b",
                r"base\human\metals\grey",
                r"base\nature\ground\pebble",
            ],
        );
        assert_eq!(place(&e), Place::Palette(Palette::Forerunner));
        // Level, so the path decides.
        let e = scenery(
            r"props\human\thing\thing",
            &[r"base\covenant\metals\a", r"base\human\metals\grey"],
        );
        assert_eq!(place(&e), Place::Palette(Palette::Human));
    }

    #[test]
    fn an_empty_model_is_what_it_carries() {
        let mut e = scenery(r"props\fires\small", &[r"base\invisible"]);
        assert_eq!(place(&e), Place::Aside(Aside::Helper));
        e.attachments = vec!["effe".into(), "lsnd".into()];
        let sorted = sort(&e);
        assert_eq!(sorted.place, Place::Palette(Palette::Lights));
        assert_eq!(sorted.why, "it draws nothing itself and carries an effect");
    }

    #[test]
    fn a_lamp_is_a_light_and_a_door_with_a_lamp_on_it_is_not() {
        let metal = r"base\human\metals\grey";
        let lit = r"base\human\lights\light_strip";
        let lights = Place::Palette(Palette::Lights);
        let human = Place::Palette(Palette::Human);
        assert_eq!(
            place(&scenery(r"a\road_lamp\road_lamp", &[lit, metal])),
            lights
        );
        let mut door = scenery(r"a\door\door", &[lit, metal]);
        assert_eq!(place(&door), human);
        door.attachments = vec!["ligh".into()];
        assert_eq!(place(&door), lights);
        door.materials.push(r"base\human\metals\tin".into());
        assert_eq!(place(&door), human);
        // A pale colour and a screen are not lamps.
        for material in [
            r"base\human\metals\tin_lightblue",
            r"base\human\tech\screen_illum",
        ] {
            assert_eq!(
                place(&scenery(r"a\light_box\light_box", &[material])),
                human
            );
        }
    }

    #[test]
    fn a_rocket_is_not_a_rock() {
        let e = scenery(r"a\tube\tube", &[r"base\human\rocket_tube"]);
        assert_eq!(place(&e), Place::Palette(Palette::Human));
    }

    #[test]
    fn what_the_tag_is_comes_first() {
        let of = |kind, path: &str| Evidence {
            model: true,
            materials: vec![r"base\nature\rocks\rock".into()],
            ..Evidence::new(kind, "", path, "one")
        };
        let car = sort(&of(Kind::Vehicle, r"a\warthog\warthog"));
        assert_eq!(car.place, Place::Palette(Palette::Vehicles));
        assert_eq!(car.look, Some(Look::Human));
        assert_eq!(
            place(&of(Kind::Weapon, r"a\smg\smg")),
            Place::Palette(Palette::Weapons)
        );
        let held_by_none = Evidence {
            model: false,
            ..of(Kind::Weapon, r"a\warthog\gun")
        };
        assert_eq!(place(&held_by_none), Place::Aside(Aside::Fired));
    }

    #[test]
    fn a_creature_goes_by_its_side() {
        let mut e = Evidence::new(Kind::Creature, "crea", r"a\gull\gull", "one");
        assert_eq!(place(&e), Place::Palette(Palette::Animals));
        e.team = Some(Team::Flood);
        assert_eq!(place(&e), Place::Palette(Palette::Flood));
        e.team = Some(Team::Sentinel);
        assert_eq!(place(&e), Place::Palette(Palette::Forerunner));
        let named = Evidence::new(Kind::Creature, "crea", r"a\flood_mite\flood_mite", "one");
        assert_eq!(place(&named), Place::Palette(Palette::Flood));
    }

    #[test]
    fn pieces_film_props_and_stand_ins_are_set_aside() {
        for (path, want) in [
            (r"a\warthog\garbage\tyre\tyre", Aside::Broken),
            (r"a\can\can_garbage_02", Aside::Broken),
            (r"a\cinematics\human\cigar", Aside::Film),
            (r"a\holo\hc_cin_volume", Aside::Film),
            (r"incompetent\column", Aside::Helper),
        ] {
            let e = scenery(path, &[r"base\human\metals\grey"]);
            assert_eq!(place(&e), Place::Aside(want), "{path}");
        }
    }

    #[test]
    fn what_a_game_is_played_with_is_in_game() {
        let game = Place::Palette(Palette::Game);
        assert_eq!(
            place(&scenery(r"objects\multi\gate\gate", &["gate", "gate_glow"])),
            game
        );
        let e = Evidence {
            model: true,
            ..Evidence::new(
                Kind::Weapon,
                "weap",
                r"objects\weapons\multiplayer\bomb\bomb",
                "one",
            )
        };
        assert_eq!(place(&e), game);
        // A level made for more than one player has rocks of its own, and a
        // box that draws nothing is still only a helper.
        let rock = scenery(
            r"scenarios\objects\multi\a\rock_a\rock_a",
            &[r"base\nature\rocks\rock"],
        );
        assert_eq!(place(&rock), Place::Palette(Palette::Rocks));
        let clear = scenery(r"objects\multi\clear_box\clear_box", &["invisible_box"]);
        assert_eq!(place(&clear), Place::Aside(Aside::Helper));
    }

    #[test]
    fn a_wreck_is_wreckage_whoever_made_it() {
        for (path, material, look) in [
            (r"a\debris_a\debris_a", "burned_metal", None),
            (
                r"a\ship_debris\ship_debris",
                r"base\covenant\metals\hull",
                Some(Look::Covenant),
            ),
            (
                r"a\pelican\crashed\strut\strut",
                r"base\human\metals\grey",
                Some(Look::Human),
            ),
            (
                r"a\hall_destroyed\panel\panel",
                r"base\human\metals\grey",
                Some(Look::Human),
            ),
        ] {
            let sorted = sort(&scenery(path, &[material]));
            assert_eq!(
                (sorted.place, sorted.look),
                (Place::Palette(Palette::Wreckage), look),
                "{path}"
            );
        }
        let mut fire = scenery(r"a\crashed\fire", &["invisible"]);
        fire.attachments = vec!["effe".into()];
        assert_eq!(place(&fire), Place::Palette(Palette::Lights));
        // What a game breaks something into is no wreck to place.
        assert_eq!(
            place(&scenery(r"a\pod\garbage\pod_destroyed", &["burned"])),
            Place::Aside(Aside::Broken)
        );
        assert_eq!(
            place(&scenery(r"a\unbroken\box", &[r"base\human\metals\grey"])),
            Place::Palette(Palette::Human)
        );
    }

    #[test]
    fn a_decal_and_a_decorator_set_of_marks_are_decals() {
        let decal = Evidence::new(Kind::Decal, "deca", r"effects\decals\scorch", "one");
        assert_eq!(place(&decal), Place::Palette(Palette::Decals));
        for (path, shaders) in [
            (
                r"scenarios\decorators\car_tracks\car_tracks",
                &["car_tracks"][..],
            ),
            (
                r"scenarios\decorators\dirty_room\dirty_room",
                &["chunks", "chunks_dark", "stains"][..],
            ),
            (
                r"scenarios\decorators\fight\fight",
                &["blastmark_big", "bloodsplat", "bits"][..],
            ),
            (r"scenarios\decorators\flood\flood_goo", &["flood_goo"][..]),
            // Without the word for a mark, the second would be rock.
            (
                r"scenarios\decorators\debris\debris",
                &["blast_mask", "rock_rubble_decal"][..],
            ),
        ] {
            let shaders = shaders.iter().map(|s| format!(r"{path}\{s}"));
            let e = Evidence {
                materials: shaders.collect(),
                ..Evidence::new(Kind::Decorator, "DECR", path, "one")
            };
            let sorted = sort(&e);
            assert_eq!(
                sorted.place,
                Place::Palette(Palette::Decals),
                "{path}: {}",
                sorted.why
            );
            assert!(sorted.why.contains("marks"), "{path}: {}", sorted.why);
        }
        // A stained wall is still somebody's wall.
        let wall = scenery(r"a\wall\wall", &[r"base\human\metals\stained"]);
        assert_eq!(place(&wall), Place::Palette(Palette::Human));
    }

    #[test]
    fn a_decorator_set_is_ground_cover_whatever_it_is_a_picture_of() {
        let set = |path: &str, shader: &str| Evidence {
            materials: vec![shader.into()],
            ..Evidence::new(Kind::Decorator, "DECR", path, "one")
        };
        for (path, shader, look) in [
            (
                r"scenarios\decorators\stones\stones",
                r"scenarios\decorators\stones\model_rock",
                Some(Look::Nature),
            ),
            (
                r"scenarios\decorators\meadow\meadow",
                r"scenarios\decorators\meadow\shaders\grass_tall",
                Some(Look::Nature),
            ),
            (
                r"scenarios\decorators\litter\litter",
                r"scenarios\decorators\litter\chunks",
                None,
            ),
        ] {
            let sorted = sort(&set(path, shader));
            assert_eq!(sorted.place, Place::Palette(Palette::Cover), "{path}");
            assert_eq!(sorted.look, look, "{path}");
        }
    }

    #[test]
    fn a_road_cone_is_no_rock() {
        let cone = |path: &str| scenery(path, &[r"a\road_cone\shaders\road_cone"]);
        let sorted = sort(&cone(r"a\road_cone\road_cone"));
        assert_eq!(sorted.place, Place::Palette(Palette::Human));
        assert_eq!(sorted.look, Some(Look::Human));
    }
}
