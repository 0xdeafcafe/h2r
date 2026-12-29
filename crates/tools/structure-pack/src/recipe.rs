//! The recipe file: which structures the pack holds, and where in the
//! levels they are. It carries our own words and numbers only.
//!
//! ```toml
//! format = 1
//!
//! [[level]]
//! name = "a_level"          # the disc map
//! title = "A Level"
//! style = "forerunner"
//! ground = ["slide"]        # words in material names that are ground here
//!
//! [[structure]]
//! key = "a-level-tower"
//! name = "A Level tower"
//! level = "a_level"
//! bsp = 0
//! style = "forerunner"
//! kind = "tower"
//! state = "named"
//! ground = 1.5              # the height the ground met it at
//! front = 90.0              # degrees from +x towards +y
//! placements = [4, 7]       # the instanced objects that come along
//! cut = [{ prism = [[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]], from = 0.0, to = 9.0 }]
//! ```

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::matter::Words;

/// The file format this build reads and writes.
pub const FORMAT: u32 = 1;

/// The two places of a line are at least this far apart.
const SHORTEST: f32 = 0.01;

/// The committed recipes.
const BUILT_IN: &str = include_str!("../recipes/structures.toml");

/// A recipe file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipes {
    pub format: u32,
    #[serde(default, rename = "level")]
    pub levels: Vec<LevelRow>,
    #[serde(default, rename = "structure")]
    pub structures: Vec<Recipe>,
}

/// What this file says of a level as a whole.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelRow {
    /// The disc map's name.
    pub name: String,
    pub title: String,
    /// Who built most of it.
    pub style: Style,
    /// Lower-case words in a material's name that make it ground here.
    #[serde(default)]
    pub ground: Vec<String>,
    /// Lower-case words in a material's name that make it part of a
    /// structure here. They come before `ground`.
    #[serde(default)]
    pub built: Vec<String>,
    /// Lower-case words in a material's name that make it natural rock that
    /// stands by itself here, an arch or a spire. They come before the rest.
    #[serde(default)]
    pub rock: Vec<String>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Human,
    Covenant,
    Forerunner,
    Flood,
}

impl Style {
    pub fn key(self) -> &'static str {
        match self {
            Style::Human => "human",
            Style::Covenant => "covenant",
            Style::Forerunner => "forerunner",
            Style::Flood => "flood",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Most of what is built in its level.
    Level,
    Base,
    Building,
    Tower,
    Bridge,
    Platform,
    Wall,
    Room,
    /// Objects that stand together.
    Props,
    /// Natural rock that stands by itself.
    Rock,
}

impl Kind {
    /// In the order the library shows them.
    pub const ALL: [Kind; 10] = [
        Kind::Base,
        Kind::Building,
        Kind::Tower,
        Kind::Bridge,
        Kind::Platform,
        Kind::Wall,
        Kind::Room,
        Kind::Rock,
        Kind::Props,
        Kind::Level,
    ];

    /// What the library calls the group of them.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Level => "Whole levels",
            Kind::Base => "Bases",
            Kind::Building => "Buildings",
            Kind::Tower => "Towers",
            Kind::Bridge => "Bridges and walkways",
            Kind::Platform => "Platforms",
            Kind::Wall => "Walls",
            Kind::Room => "Rooms",
            Kind::Props => "Props",
            Kind::Rock => "Rock",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Level => "level",
            Kind::Base => "base",
            Kind::Building => "building",
            Kind::Tower => "tower",
            Kind::Bridge => "bridge",
            Kind::Platform => "platform",
            Kind::Wall => "wall",
            Kind::Room => "room",
            Kind::Props => "props",
            Kind::Rock => "rock",
        }
    }
}

/// How far a person has judged a row.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The finder wrote it, and its name says only which it is.
    #[default]
    Proposed,
    /// A person kept and named it.
    Named,
}

/// One structure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Lower-case letters, digits and `-`. It never changes once a map
    /// uses the structure.
    pub key: String,
    /// What the library shows.
    pub name: String,
    /// The key of the structure this is a part of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_of: Option<String>,
    pub level: String,
    #[serde(default)]
    pub bsp: u32,
    pub style: Style,
    /// What the library groups it under.
    pub kind: Kind,
    /// Lower-case words the library finds it by, besides its name, its
    /// level, its style and its kind.
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub state: State,
    /// The height the ground met it at, in the level.
    pub ground: f32,
    /// Which way its front faces, in degrees from +x towards +y.
    #[serde(default)]
    pub front: f32,
    /// Faces of ground inside the volume come along.
    #[serde(default)]
    pub keep_ground: bool,
    /// The placed objects that come along. Without this, those mostly
    /// inside the volume do.
    #[serde(default)]
    pub placements: Option<Vec<u32>>,
    /// The volume: everything inside any of these.
    pub cut: Vec<Volume>,
    #[serde(default)]
    pub leave: Leave,
    /// Every flat side of the cut is closed where something was solid, and
    /// not only where the opening is no joint.
    #[serde(default)]
    pub capped: bool,
    /// Openings to close, and what with.
    #[serde(default)]
    pub close: Vec<Close>,
    #[serde(default)]
    pub note: String,
}

/// A part of a recipe's volume.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Volume {
    /// Upright, over a convex outline, counter-clockwise seen from above.
    Prism {
        prism: Vec<[f32; 2]>,
        from: f32,
        to: f32,
    },
    /// Turned by `turn` degrees about its own upright axis.
    Box {
        centre: [f32; 3],
        size: [f32; 3],
        #[serde(default)]
        turn: f32,
    },
    /// One side of a straight line, with everything of the level there: its
    /// ground and plants, all that stops things and all that is placed
    /// (`crate::half`). It is the only volume of its recipe.
    Half {
        /// Two places on the line, from above.
        line: [[f32; 2]; 2],
        keep: Keep,
        /// Nothing below this height, and nothing above `to`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<f32>,
        /// Where players start, flags, weapons and vehicles come along too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        played: bool,
    },
    /// Whole rooms, as the disc divides the level.
    Rooms { rooms: Vec<u32> },
    /// Whole flat sides of the level's rooms, each by a place on it.
    Flats { flats: Vec<[f32; 3]> },
}

/// A side of a line, for someone who goes along it from its first place to
/// its second.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    Left,
    Right,
}

impl Keep {
    pub fn key(self) -> &'static str {
        match self {
            Keep::Left => "left",
            Keep::Right => "right",
        }
    }

    pub fn other(self) -> Keep {
        match self {
            Keep::Left => Keep::Right,
            Keep::Right => Keep::Left,
        }
    }
}

/// An opening of the cut that is closed.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Close {
    /// A place in it, or near it.
    pub at: [f32; 3],
    /// A place on the flat side of the level that closes it. Without one it
    /// is of the material most of the opening's edges have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<[f32; 3]>,
}

/// What stays behind though it is inside the volume.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Leave {
    pub placements: Vec<u32>,
    /// Lower-case words in a material's name.
    pub materials: Vec<String>,
    pub volumes: Vec<Volume>,
}

impl Recipes {
    /// The committed file.
    pub fn built_in() -> Result<Recipes, String> {
        Recipes::parse(BUILT_IN)
    }

    pub fn parse(text: &str) -> Result<Recipes, String> {
        let read: Recipes = toml::from_str(text).map_err(|e| e.to_string())?;
        let problems = read.problems();
        if problems.is_empty() {
            Ok(read)
        } else {
            Err(problems.join("\n"))
        }
    }

    pub fn level(&self, name: &str) -> Option<&LevelRow> {
        self.levels.iter().find(|l| l.name == name)
    }

    /// What is wrong with it, a line each.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.format != FORMAT {
            out.push(format!(
                "format {} is not {FORMAT}, the one this build reads",
                self.format
            ));
        }
        for (i, l) in self.levels.iter().enumerate() {
            if self.levels[..i].iter().any(|other| other.name == l.name) {
                out.push(format!("level {} is there twice", l.name));
            }
            let words = l.ground.iter().chain(&l.built).chain(&l.rock);
            out.extend(
                words
                    .filter_map(|w| word_problem(w))
                    .map(|why| format!("level {}: {why}", l.name)),
            );
        }
        for (i, s) in self.structures.iter().enumerate() {
            let mut say = |why: String| out.push(format!("structure {}: {why}", s.key));
            if self.structures[..i].iter().any(|other| other.key == s.key) {
                say("the key is there twice".into());
            }
            if self.level(&s.level).is_none() {
                say(format!("no level {}", s.level));
            }
            if let Some(whole) = &s.part_of {
                let there = |other: &Recipe| {
                    other.key == *whole && other.level == s.level && other.bsp == s.bsp
                };
                if *whole == s.key || !self.structures.iter().any(there) {
                    say(format!("no structure {whole} here for it to be part of"));
                }
            }
            s.problems().into_iter().for_each(&mut say);
        }
        out
    }

    /// The file's text. Reading it gives the same rows back.
    pub fn to_toml(&self) -> String {
        let mut out = format!("format = {}\n", self.format);
        for l in &self.levels {
            let _ = write!(
                out,
                "\n[[level]]\nname = {}\ntitle = {}\nstyle = \"{}\"\n",
                quoted(&l.name),
                quoted(&l.title),
                l.style.key()
            );
            for (what, words) in [
                ("ground", &l.ground),
                ("built", &l.built),
                ("rock", &l.rock),
            ] {
                if !words.is_empty() {
                    let _ = writeln!(out, "{what} = {}", list(words, |w| quoted(w)));
                }
            }
        }
        for s in &self.structures {
            s.write(&mut out);
        }
        out
    }
}

impl LevelRow {
    pub fn words(&self) -> Words {
        Words {
            ground: self.ground.clone(),
            built: self.built.clone(),
            rock: self.rock.clone(),
            rocks: false,
        }
    }
}

fn word_problem(word: &str) -> Option<String> {
    (word.is_empty() || word.chars().any(char::is_uppercase))
        .then(|| format!("{word:?} is not a lower-case word"))
}

impl Recipe {
    /// Whether the two cut the same faces out of the same level. What a
    /// person wrote about it may differ.
    pub fn cuts_as(&self, other: &Recipe) -> bool {
        let bare = |r: &Recipe| Recipe {
            name: String::new(),
            note: String::new(),
            tags: Vec::new(),
            state: State::default(),
            part_of: None,
            ..r.clone()
        };
        bare(self) == bare(other)
    }

    /// Whether it is one side of a line through a level, which brings
    /// everything there.
    pub fn is_half(&self) -> bool {
        self.cut.iter().any(|v| matches!(v, Volume::Half { .. }))
    }

    /// Whether what a game is played with comes along.
    pub(crate) fn brings_played(&self) -> bool {
        let played = |v: &Volume| matches!(v, Volume::Half { played: true, .. });
        self.cut.iter().any(played)
    }

    pub(crate) fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if self.key.is_empty() || !self.key.chars().all(plain) {
            out.push("a key has lower-case letters, digits and - only".into());
        }
        if self.name.trim().is_empty() {
            out.push("it has no name".into());
        }
        if self.cut.is_empty() && self.placements.as_ref().is_none_or(Vec::is_empty) {
            out.push("nothing is cut: it needs a volume or placements".into());
        }
        if self.is_half() && self.cut.len() > 1 {
            out.push("a half is the only volume of its recipe".into());
        }
        if !self.ground.is_finite() || !self.front.is_finite() {
            out.push("ground and front are numbers".into());
        }
        let places = self.close.iter().flat_map(|c| [Some(c.at), c.with]);
        if !places.flatten().flatten().all(f32::is_finite) {
            out.push("an opening to close is named by a place in it".into());
        }
        let words = self.leave.materials.iter().chain(&self.tags);
        out.extend(words.filter_map(|w| word_problem(w)));
        out.extend(
            self.cut
                .iter()
                .chain(&self.leave.volumes)
                .filter_map(Volume::problem),
        );
        out
    }

    pub(crate) fn write(&self, out: &mut String) {
        let _ = write!(
            out,
            "\n[[structure]]\nkey = {}\nname = {}\nlevel = {}\nbsp = {}\nstyle = \"{}\"\nkind = \"{}\"\nstate = \"{}\"\nground = {}\nfront = {}\n",
            quoted(&self.key),
            quoted(&self.name),
            quoted(&self.level),
            self.bsp,
            self.style.key(),
            self.kind.key(),
            match self.state {
                State::Proposed => "proposed",
                State::Named => "named",
            },
            number(self.ground),
            number(self.front),
        );
        if !self.tags.is_empty() {
            let _ = writeln!(out, "tags = {}", list(&self.tags, |w| quoted(w)));
        }
        if let Some(whole) = &self.part_of {
            let _ = writeln!(out, "part_of = {}", quoted(whole));
        }
        if self.keep_ground {
            out.push_str("keep_ground = true\n");
        }
        if let Some(placements) = &self.placements {
            let _ = writeln!(out, "placements = {}", list(placements, u32::to_string));
        }
        let _ = writeln!(out, "cut = {}", list(&self.cut, Volume::text));
        let leave = &self.leave;
        if *leave != Leave::default() {
            let _ = writeln!(
                out,
                "leave = {{ placements = {}, materials = {}, volumes = {} }}",
                list(&leave.placements, u32::to_string),
                list(&leave.materials, |w| quoted(w)),
                list(&leave.volumes, Volume::text),
            );
        }
        if self.capped {
            out.push_str("capped = true\n");
        }
        if !self.close.is_empty() {
            let _ = writeln!(out, "close = {}", list(&self.close, Close::text));
        }
        if !self.note.is_empty() {
            let _ = writeln!(out, "note = {}", quoted(&self.note));
        }
    }
}

impl Close {
    fn text(&self) -> String {
        let place = |p: &[f32; 3]| list(p, |x| number(*x));
        match &self.with {
            Some(with) => format!("{{ at = {}, with = {} }}", place(&self.at), place(with)),
            None => format!("{{ at = {} }}", place(&self.at)),
        }
    }
}

impl Volume {
    fn problem(&self) -> Option<String> {
        let numbers = |list: &[f32]| list.iter().all(|x| x.is_finite());
        match self {
            Volume::Prism { prism, from, to } => {
                if !numbers(prism.as_flattened()) || !numbers(&[*from, *to]) || !(from < to) {
                    return Some("a prism goes from a lower height to a higher one".into());
                }
                let n = prism.len();
                // Corners are written to a hundredth, so a nearly straight
                // one may read as a hair the wrong way.
                let turns = |i: usize| {
                    let [a, b, c] = [prism[i], prism[(i + 1) % n], prism[(i + 2) % n]];
                    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
                    let long = (u[0].hypot(u[1])).max(v[0].hypot(v[1]));
                    u[0] * v[1] - u[1] * v[0] > -0.02 * long
                };
                let twice: f32 = (0..n)
                    .map(|i| {
                        prism[i][0] * prism[(i + 1) % n][1] - prism[(i + 1) % n][0] * prism[i][1]
                    })
                    .sum();
                (n < 3 || !(twice > 0.0) || !(0..n).all(turns)).then(|| {
                    "a prism's outline is convex and counter-clockwise; use several for another shape".into()
                })
            }
            Volume::Box { centre, size, turn } => (!numbers(centre)
                || !numbers(&[*turn])
                || !size.iter().all(|s| *s > 0.0 && s.is_finite()))
            .then(|| "a box has a size above nothing each way".into()),
            Volume::Half { line, from, to, .. } => {
                let [a, b] = *line;
                let long = (b[0] - a[0]).hypot(b[1] - a[1]);
                if !numbers(line.as_flattened()) || !(long >= SHORTEST) {
                    return Some("a line goes through two places that are apart".into());
                }
                let low = from.unwrap_or(f32::MIN);
                let high = to.unwrap_or(f32::MAX);
                (!numbers(&[low, high]) || !(low < high))
                    .then(|| "a half goes from a lower height to a higher one".into())
            }
            Volume::Rooms { rooms } => rooms.is_empty().then(|| "no rooms are named".into()),
            Volume::Flats { flats } => (flats.is_empty() || !numbers(flats.as_flattened()))
                .then(|| "a flat side is named by a place on it".into()),
        }
    }

    fn text(&self) -> String {
        match self {
            Volume::Prism { prism, from, to } => format!(
                "{{ prism = {}, from = {}, to = {} }}",
                list(prism, |p| list(p, |x| number(*x))),
                number(*from),
                number(*to)
            ),
            Volume::Box { centre, size, turn } => format!(
                "{{ centre = {}, size = {}, turn = {} }}",
                list(centre, |x| number(*x)),
                list(size, |x| number(*x)),
                number(*turn)
            ),
            Volume::Half {
                line,
                keep,
                from,
                to,
                played,
            } => {
                let mut out = format!(
                    "{{ line = {}, keep = \"{}\"",
                    list(line, |p| list(p, |x| number(*x))),
                    keep.key()
                );
                for (name, height) in [("from", from), ("to", to)] {
                    if let Some(height) = height {
                        let _ = write!(out, ", {name} = {}", number(*height));
                    }
                }
                if *played {
                    out.push_str(", played = true");
                }
                out + " }"
            }
            Volume::Rooms { rooms } => format!("{{ rooms = {} }}", list(rooms, u32::to_string)),
            Volume::Flats { flats } => {
                format!("{{ flats = {} }}", list(flats, |p| list(p, |x| number(*x))))
            }
        }
    }
}

/// To a hundredth, for a length that only has to be near.
pub(crate) fn hundredth(x: f32) -> f32 {
    // Adding nothing turns -0 to 0.
    (x * 100.0).round() / 100.0 + 0.0
}

/// To a tenth of a thousandth: a side that lies on a corner of the level must
/// still lie on it when the file is read back.
pub(crate) fn fine(x: f32) -> f32 {
    (x * 1e4).round() / 1e4 + 0.0
}

fn number(x: f32) -> String {
    let text = format!("{:.4}", fine(x));
    let short = text.trim_end_matches('0');
    if short.ends_with('.') {
        format!("{short}0")
    } else {
        short.to_string()
    }
}

fn list<T>(items: &[T], text: impl Fn(&T) -> String) -> String {
    let items: Vec<String> = items.iter().map(text).collect();
    format!("[{}]", items.join(", "))
}

fn quoted(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
format = 1

[[level]]
name = "invented"
title = "Invented"
style = "human"
ground = ["slide"]

[[structure]]
key = "invented-tower"
name = "The \"Tall\" tower"
level = "invented"
bsp = 2
style = "human"
kind = "tower"
tags = ["tall", "look out"]
state = "named"
ground = -1.25
front = 90.0
keep_ground = true
placements = [4, 7]
cut = [{ prism = [[0.0, 0.0], [8.0, 0.0], [8.0, 6.5], [0.0, 6.5]], from = 0.0, to = 9.0 }, { centre = [1.0, 2.0, 3.0], size = [4.0, 5.0, 6.0], turn = 30.0 }, { rooms = [3] }]
leave = { placements = [9], materials = ["moss"], volumes = [{ rooms = [5] }] }
capped = true
close = [{ at = [1.0, 2.0, 3.0] }, { at = [4.0, 5.0, 6.0], with = [7.0, 8.0, 9.5] }]
note = "Two of them."
"#;

    #[test]
    fn a_file_reads_back_as_it_was_written() {
        let read = Recipes::parse(SAMPLE).unwrap();
        let text = read.to_toml();
        assert_eq!(Recipes::parse(&text).unwrap(), read, "{text}");
        assert!(
            text.contains(
                "prism = [[0.0, 0.0], [8.0, 0.0], [8.0, 6.5], [0.0, 6.5]], from = 0.0, to = 9.0"
            ),
            "{text}"
        );
        let s = &read.structures[0];
        assert_eq!(
            (s.kind, s.state, s.cut.len()),
            (Kind::Tower, State::Named, 3)
        );
        assert_eq!(s.leave.volumes, [Volume::Rooms { rooms: vec![5] }]);
        assert_eq!(s.tags, ["tall", "look out"]);
        assert!(s.capped);
        let with: Vec<_> = s.close.iter().map(|c| c.with).collect();
        assert_eq!(with, [None, Some([7.0, 8.0, 9.5])]);
    }

    #[test]
    fn a_part_names_its_whole_and_a_length_keeps_its_place() {
        let mut read = Recipes::parse(SAMPLE).unwrap();
        let mut part = read.structures[0].clone();
        part.key = "invented-tower-1".into();
        part.part_of = Some("invented-tower".into());
        part.cut = vec![Volume::Prism {
            prism: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 6.5]],
            from: 0.0,
            to: 1.2345,
        }];
        read.structures.push(part);
        assert_eq!(Recipes::parse(&read.to_toml()), Ok(read));
    }

    #[test]
    fn whole_numbers_read_as_numbers() {
        let text = SAMPLE.replace("from = 0.0, to = 9.0", "from = 0, to = 9");
        assert_eq!(
            Recipes::parse(&text).unwrap(),
            Recipes::parse(SAMPLE).unwrap()
        );
    }

    #[test]
    fn what_is_wrong_is_said() {
        let refused = |from: &str, to: &str, why: &str| {
            assert!(SAMPLE.contains(from), "{from}");
            let e = Recipes::parse(&SAMPLE.replace(from, to)).unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        refused("format = 1", "format = 9", "format 9");
        refused(
            "level = \"invented\"",
            "level = \"other\"",
            "no level other",
        );
        refused("invented-tower", "Invented tower", "lower-case letters");
        refused("[8.0, 0.0], [8.0, 6.5]", "[8.0, 6.5], [8.0, 0.0]", "convex");
        refused(
            "from = 0.0, to = 9.0",
            "from = 9.0, to = 0.0",
            "lower height",
        );
        refused("size = [4.0", "size = [0.0", "above nothing");
        refused("[\"slide\"]", "[\"Slide\"]", "lower-case word");
        refused("\"tall\"", "\"Tall\"", "lower-case word");
        refused("bsp = 2", "bps = 2", "bps");
        refused("bsp = 2", "bsp = 2\npart_of = \"nothing\"", "part of");
    }

    #[test]
    fn the_committed_file_reads_and_writes_itself() {
        let read = Recipes::built_in().unwrap();
        assert!(read.level("lockout").is_some());
        assert_eq!(Recipes::parse(&read.to_toml()).unwrap(), read);
        // Every level the disc has but the menu and the shared caches.
        assert_eq!(read.levels.len(), 27);
    }

    #[test]
    fn the_committed_structures_are_named_and_every_multiplayer_level_has_some() {
        let read = Recipes::built_in().unwrap();
        for (i, s) in read.structures.iter().enumerate() {
            assert_eq!(s.state, State::Named, "{}", s.key);
            assert!(!s.tags.is_empty(), "{} has no tags", s.key);
            let twin = read.structures[..i].iter().find(|o| o.name == s.name);
            assert!(twin.is_none(), "two are called {}", s.name);
        }
        for level in read.levels.iter().filter(|l| !l.name.starts_with('0')) {
            let mut there = read.structures.iter();
            assert!(there.any(|s| s.level == level.name), "{}", level.name);
        }
    }
}
