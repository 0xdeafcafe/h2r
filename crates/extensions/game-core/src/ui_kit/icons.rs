//! The icons a menu or a HUD can use (docs/extensions/game/ui-icons.md):
//! `content/ui/icons.yaml` read and checked. A screen names an icon by its
//! name here, never by bitmap and image. The file says what each means, what
//! to use it for and what not, how big its ink really is and which of two
//! that look alike to take.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::ui_art;
use crate::ui_kit::data::{DataError, docs, line_in};

const FILE: &str = "icons.yaml";

/// What an icon is drawn from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Art {
    /// Image `image` of bitmap tag `tag`: the disc's, or ours beside them.
    Picture { tag: String, image: i16 },
    /// A character of the game's fonts, drawn in the line's font.
    Glyph(char),
}

/// How far an icon may be coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tint {
    /// White: takes any colour.
    White,
    /// One pale colour of its own: a tint darkens it, and it stays readable.
    One,
    /// Several colours that mean something: never tinted.
    Colour,
}

/// The maps that hold an icon's bitmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Every map.
    Anywhere,
    /// The main menu only: not in a pause menu or on a HUD.
    Menu,
    /// The maps played on only: not in the main menu.
    Match,
}

impl Place {
    /// What a picker says of it.
    pub fn words(self) -> &'static str {
        match self {
            Place::Anywhere => "Menus and matches",
            Place::Menu => "The main menu only",
            Place::Match => "Matches only",
        }
    }
}

/// A group of the catalogue. Its `use_for` and `avoid` go for every icon in
/// it that has none of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    pub name: String,
    pub words: String,
    pub use_for: String,
    pub avoid: String,
}

/// One icon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Icon {
    /// What a screen writes (`crown`).
    pub name: String,
    pub group: String,
    /// What it shows, for a picker's label.
    pub words: String,
    pub means: String,
    pub use_for: String,
    pub avoid: String,
    /// Where the game shows it, when that is known.
    pub used: Option<String>,
    /// Words to search by, beside its name and what it says.
    pub find: Vec<String>,
    pub art: Art,
    /// The same picture, drawn small.
    pub small: Option<Art>,
    /// The same picture, held down.
    pub pressed: Option<Art>,
    /// The picture's size, and the size of what is drawn in it.
    pub size: [u16; 2],
    pub ink: [u16; 2],
    /// Heights it is sharp at, best first.
    pub sizes: Vec<u16>,
    pub tint: Tint,
    pub place: Place,
    /// The icon to take instead: this one is a near copy of it.
    pub instead: Option<String>,
    /// Whether what it shows is a guess.
    pub unsure: bool,
}

impl Icon {
    pub fn art(&self) -> &Art {
        &self.art
    }

    /// Whether a screen can put it on something of any colour.
    pub fn takes_colour(&self) -> bool {
        self.tint == Tint::White
    }

    /// The nearest height at which it stays sharp to `height`.
    pub fn sharp_at(&self, height: u16) -> u16 {
        self.sizes.iter().copied().min_by_key(|s| s.abs_diff(height)).unwrap_or(self.size[1])
    }
}

/// The catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Icons {
    pub groups: Vec<Group>,
    pub icons: Vec<Icon>,
}

// ---- the file ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    groups: BTreeMap<String, GroupDoc>,
    icons: BTreeMap<String, IconDoc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupDoc {
    words: String,
    #[serde(rename = "use")]
    use_for: String,
    avoid: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PictureDoc {
    tag: String,
    image: i16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IconDoc {
    group: String,
    words: String,
    means: String,
    #[serde(rename = "use")]
    use_for: Option<String>,
    avoid: Option<String>,
    used: Option<String>,
    find: Vec<String>,
    picture: Option<PictureDoc>,
    ours: Option<String>,
    glyph: Option<String>,
    small: Option<PictureDoc>,
    pressed: Option<String>,
    count: Option<u16>,
    from: Option<u16>,
    size: [u16; 2],
    ink: [u16; 2],
    sizes: Vec<u16>,
    tint: Tint,
    #[serde(rename = "where")]
    place: Place,
    instead: Option<String>,
    #[serde(default)]
    unsure: bool,
}

/// The bitmap tag of one of our sets, whole: the set may name it by its end.
fn tag_of(set: &ui_art::Art) -> String {
    match set.bitmap {
        "mp_games2" => r"ui\screens\game_shell\pregame_lobby\mp_games2".into(),
        "difficulty_options" => r"ui\screens\game_shell\difficulty\difficulty_options".into(),
        whole => whole.into(),
    }
}

/// Our picture `id`, if it is in a set the game reads (`crate::ui_art`).
fn ours(id: &str) -> Option<Art> {
    ui_art::ALL.iter().find_map(|set| {
        let at = set.ids.iter().position(|i| *i == id)?;
        // The skulls' bases follow the disc's four difficulties; the game
        // reads no index of them, so their set has no count of its own.
        let image = set.image(id).or_else(|| i16::try_from(at + 4).ok())?;
        Some(Art::Picture { tag: tag_of(set), image })
    })
}

/// Which line each name of each section is on.
fn order_of(text: &str) -> BTreeMap<(&str, &str), usize> {
    let mut section = "";
    let mut out = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let Some(key) = line.trim_end().strip_suffix(':') else { continue };
        match key.strip_prefix("  ") {
            None => section = key,
            Some(name) if !name.starts_with(' ') => {
                out.insert((section, name), i);
            }
            Some(_) => {}
        }
    }
    out
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Icons {
    /// Reads and checks `icons.yaml`. What is wrong is named with its icon,
    /// its line and what to write.
    pub fn parse(text: &str) -> Result<Icons, DataError> {
        let err = |at: &str, what: String| {
            let mut e = DataError::new(FILE, at, what);
            e.line = line_in(text, at);
            e
        };
        if let Some((at, line, first)) = crate::ui_kit::data::key_twice(text) {
            let mut e = DataError::new(FILE, &at, format!("written twice, first on line {first}: keep one"));
            e.line = Some(line);
            return Err(e);
        }
        let file: File = serde_yaml_ng::from_str(text)
            .map_err(|e| DataError::new(FILE, "", e.to_string()))?;
        // In the file's order, which puts what goes together side by side.
        let order = order_of(text);
        let place = |section: &str, name: &str| order.get(&(section, name)).copied();
        let mut groups: Vec<_> = file.groups.into_iter().collect();
        groups.sort_by_key(|(n, _)| place("groups", n));
        let mut icons: Vec<_> = file.icons.into_iter().collect();
        icons.sort_by_key(|(n, _)| place("icons", n));

        let groups: Vec<Group> = groups
            .into_iter()
            .map(|(name, g)| Group { name, words: g.words, use_for: g.use_for, avoid: g.avoid })
            .collect();
        let mut out: Vec<Icon> = Vec::new();
        for (name, doc) in icons {
            let at = |field: &str| format!("icons.{name}.{field}");
            if !plain(&name) {
                return Err(err(&format!("icons.{name}"), "a name is small letters, digits and dashes".into()));
            }
            let Some(group) = groups.iter().find(|g| g.name == doc.group) else {
                let names: Vec<_> = groups.iter().map(|g| g.name.as_str()).collect();
                return Err(err(&at("group"), format!("no group {:?}: one of {}", doc.group, names.join(", "))));
            };
            for (field, text) in [("words", &doc.words), ("means", &doc.means)] {
                if text.trim().is_empty() {
                    return Err(err(&at(field), "say it in a few words".into()));
                }
            }
            if doc.find.is_empty() {
                return Err(err(&at("find"), "give at least one word to search by".into()));
            }
            let art = match (&doc.picture, &doc.ours, &doc.glyph) {
                (Some(p), None, None) => Art::Picture { tag: p.tag.clone(), image: p.image },
                (None, Some(id), None) => ours(id).ok_or_else(|| {
                    err(&at("ours"), format!("no picture {id:?} in ui_art: add it to its set first"))
                })?,
                (None, None, Some(code)) => u32::from_str_radix(code, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(Art::Glyph)
                    .ok_or_else(|| err(&at("glyph"), format!("{code:?} is no character: write its number, as E100")))?,
                _ => {
                    return Err(err(
                        &format!("icons.{name}"),
                        "give one of picture, ours or glyph".into(),
                    ));
                }
            };
            let [w, h] = doc.size;
            let [iw, ih] = doc.ink;
            if iw == 0 || ih == 0 || iw > w || ih > h {
                return Err(err(&at("ink"), format!("{iw} by {ih} does not fit its picture, {w} by {h}")));
            }
            if doc.sizes.is_empty() || doc.sizes.iter().any(|s| *s == 0 || *s > h) {
                return Err(err(&at("sizes"), format!("heights from 1 to its own, {h}: larger goes soft")));
            }
            let pressed = match &doc.pressed {
                Some(id) => Some(ours(id).ok_or_else(|| err(&at("pressed"), format!("no picture {id:?} in ui_art")))?),
                None => None,
            };
            if doc.from.is_some() != doc.count.is_some() {
                return Err(err(&at("from"), "count and from go together: how many, and the first one's number".into()));
            }
            let many = doc.count.unwrap_or(1);
            for k in 0..many {
                let step = |a: &Art| match a {
                    Art::Picture { tag, image } => Art::Picture { tag: tag.clone(), image: image + k as i16 },
                    Art::Glyph(c) => Art::Glyph(char::from_u32(*c as u32 + u32::from(k)).unwrap_or(*c)),
                };
                let number = doc.from.map(|f| f + k);
                out.push(Icon {
                    name: number.map_or_else(|| name.clone(), |n| format!("{name}-{n}")),
                    group: doc.group.clone(),
                    words: number.map_or_else(|| doc.words.clone(), |n| format!("{} {n}", doc.words)),
                    means: doc.means.clone(),
                    use_for: doc.use_for.clone().unwrap_or_else(|| group.use_for.clone()),
                    avoid: doc.avoid.clone().unwrap_or_else(|| group.avoid.clone()),
                    used: doc.used.clone(),
                    find: doc.find.clone(),
                    art: step(&art),
                    small: doc.small.as_ref().map(|p| step(&Art::Picture { tag: p.tag.clone(), image: p.image })),
                    pressed: pressed.clone(),
                    size: doc.size,
                    ink: doc.ink,
                    sizes: doc.sizes.clone(),
                    tint: doc.tint,
                    place: doc.place,
                    instead: doc.instead.clone(),
                    unsure: doc.unsure,
                });
            }
        }
        let mut names = BTreeSet::new();
        let mut arts: BTreeMap<String, &str> = BTreeMap::new();
        for i in &out {
            let at = format!("icons.{}", i.name);
            if !names.insert(i.name.as_str()) {
                return Err(err(&at, "two icons have this name".into()));
            }
            if let Some(first) = arts.insert(format!("{:?}", i.art), &i.name) {
                return Err(err(&at, format!("the same picture as {first}: keep one, and put the other's words in its find")));
            }
        }
        for i in &out {
            let Some(to) = &i.instead else { continue };
            let at = format!("icons.{}.instead", i.name);
            match out.iter().find(|o| o.name == *to) {
                None => return Err(err(&at, format!("no icon {to:?}"))),
                Some(o) if o.instead.is_some() => {
                    return Err(err(&at, format!("{to} is a near copy itself: name the one to use")));
                }
                Some(_) => {}
            }
        }
        Ok(Icons { groups, icons: out })
    }

    pub fn named(&self, name: &str) -> Option<&Icon> {
        self.icons.iter().find(|i| i.name == name)
    }

    /// The icons `words` ask for, best first: every word has to be found, in
    /// the name before the search words before what it says. One to use comes
    /// before its near copies. No words give them all, as they are.
    pub fn find(&self, words: &str) -> Vec<&Icon> {
        let words = words.to_lowercase();
        let words: Vec<&str> = words.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let mut hits: Vec<(u32, &Icon)> = self
            .icons
            .iter()
            .filter_map(|i| {
                let score = words.iter().map(|w| i.score(w)).try_fold(0, |sum, s| s.map(|s| sum + s))?;
                Some((score * 2 + u32::from(i.instead.is_some()), i))
            })
            .collect();
        if !words.is_empty() {
            hits.sort_by_key(|(s, _)| *s);
        }
        hits.into_iter().map(|(_, i)| i).collect()
    }
}

impl Icon {
    /// How well one word fits, 0 the best, or `None`.
    fn score(&self, word: &str) -> Option<u32> {
        let says = [&self.words, &self.means, &self.group];
        if self.name == word {
            Some(0)
        } else if self.name.split('-').any(|p| p == word) {
            Some(1)
        } else if self.find.iter().any(|f| f == word) {
            Some(2)
        } else if self.name.contains(word) || self.find.iter().any(|f| f.starts_with(word)) {
            Some(3)
        } else if says.iter().any(|s| s.to_lowercase().contains(word)) {
            Some(4)
        } else {
            None
        }
    }
}

// ---- the installed catalogue ----

static READ: OnceLock<Icons> = OnceLock::new();

/// Uses `icons` when none are in use yet: a package's own, for a tool that
/// checks it with no docs installed.
pub fn offer(icons: Icons) {
    let _ = READ.set(icons);
}

/// The catalogue of the installed docs. Panics when it does not read, as a
/// screen's doc does.
fn catalogue() -> &'static Icons {
    READ.get_or_init(|| Icons::parse(&docs::installed().icons).unwrap_or_else(|e| panic!("{e}")))
}

/// Every icon, in the file's order.
pub fn all() -> &'static [Icon] {
    &catalogue().icons
}

/// Every group, in the file's order.
pub fn groups() -> &'static [Group] {
    &catalogue().groups
}

pub fn named(name: &str) -> Option<&'static Icon> {
    catalogue().named(name)
}

/// [`Icons::find`] in the installed catalogue.
pub fn find(words: &str) -> Vec<&'static Icon> {
    catalogue().find(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::dialog;

    fn doc(icons: &str) -> String {
        format!("groups:\n  marks:\n    words: \"Marks\"\n    use: \"A mark.\"\n    avoid: \"Not a picture.\"\nicons:\n{icons}")
    }

    fn one(name: &str, art: &str, more: &str) -> String {
        format!(
            "  {name}:\n    group: marks\n    words: \"A mark\"\n    means: \"Something.\"\n    find: [dot]\n    {art}\n    size: [28, 28]\n    ink: [12, 18]\n    sizes: [28]\n    tint: white\n    where: anywhere\n{more}"
        )
    }

    #[test]
    fn the_catalogue_reads_and_every_icon_is_named_and_measured() {
        let all = all();
        assert!(all.len() > 400, "{}", all.len());
        for g in groups() {
            assert!(all.iter().any(|i| i.group == g.name), "group {} is empty", g.name);
        }
        for i in all {
            assert!(!i.use_for.is_empty() && !i.avoid.is_empty(), "{}", i.name);
            for text in [&i.words, &i.means, &i.use_for, &i.avoid] {
                assert!(!text.contains('\u{2014}'), "{}: {text}", i.name);
            }
        }
    }

    /// Every picture we drew for a menu or a HUD has a name here.
    #[test]
    fn all_our_pictures_are_in_it() {
        for set in ui_art::ALL {
            for id in set.ids {
                let art = ours(id).unwrap();
                assert!(
                    all().iter().any(|i| i.art == art || i.pressed.as_ref() == Some(&art)),
                    "{id} has no entry in content/ui/icons.yaml"
                );
            }
        }
    }

    #[test]
    fn a_run_of_pictures_is_an_icon_each() {
        let level = named("level-7").unwrap();
        assert_eq!(level.words, "Level in a coloured ring 7");
        assert_eq!(*level.art(), Art::Picture { tag: r"ui\global_bitmaps\rank_icons".into(), image: 6 });
        assert_eq!(level.small, Some(Art::Picture { tag: r"ui\global_bitmaps\rank_icons_sm".into(), image: 6 }));
        assert_eq!(*named("messages-9").unwrap().art(), Art::Picture { tag: r"ui\global_bitmaps\live_icons".into(), image: 16 });
        assert_eq!(*named("compass-1").unwrap().art(), Art::Glyph('\u{e2b0}'));
    }

    /// A dialog's header (`settings.icon`) shows the icon the catalogue has
    /// by that name.
    #[test]
    fn a_dialogs_header_shows_the_catalogues_icon() {
        for (image, name) in dialog::icon::names().enumerate() {
            let icon = named(name).unwrap_or_else(|| panic!("{name} is not in content/ui/icons.yaml"));
            let Art::Picture { tag, image: at } = icon.art() else { panic!("{name} is no picture") };
            assert!(tag.ends_with(r"\mp_games2"), "{name}: {tag}");
            assert_eq!(usize::try_from(*at), Ok(image), "{name}");
        }
    }

    #[test]
    fn a_search_finds_the_one_to_use_first() {
        let first = |words: &str| find(words).first().map(|i| i.name.as_str());
        assert_eq!(first("crown"), Some("crown"));
        assert_eq!(first("mute"), Some("voice-muted"));
        assert_eq!(first("accept"), Some("button-a"));
        assert_eq!(first("funnel"), Some("filters"));
        let speakers: Vec<_> = find("talk").iter().map(|i| i.name.as_str()).collect();
        let at = |n: &str| speakers.iter().position(|s| *s == n).unwrap();
        assert!(at("voice-talking") < at("speaker-talking"));
        assert!(find("crown zebra").is_empty());
        assert_eq!(find("").len(), all().len());
    }

    #[test]
    fn what_is_wrong_is_named_with_its_line() {
        let picture = "picture: { tag: 'ui\\a', image: 0 }";
        let ok = doc(&one("dot", picture, ""));
        assert!(Icons::parse(&ok).is_ok(), "{:?}", Icons::parse(&ok));
        let bad = |icons: String| Icons::parse(&doc(&icons)).unwrap_err().to_string();
        for (icons, want) in [
            (one("Dot", picture, ""), "assets/ui/icons.yaml:7 icons.Dot: a name is small letters, digits and dashes"),
            (one("dot", "ours: icon-nothing", ""), "assets/ui/icons.yaml:12 icons.dot.ours: no picture \"icon-nothing\" in ui_art: add it to its set first"),
            (one("dot", "glyph: \"zz\"", ""), "assets/ui/icons.yaml:12 icons.dot.glyph: \"zz\" is no character: write its number, as E100"),
            (one("dot", picture, "    glyph: \"E100\"\n"), "assets/ui/icons.yaml:7 icons.dot: give one of picture, ours or glyph"),
            (one("dot", picture, "    instead: ring\n"), "assets/ui/icons.yaml:18 icons.dot.instead: no icon \"ring\""),
            (one("dot", picture, "    count: 2\n"), "assets/ui/icons.yaml:7 icons.dot.from: count and from go together: how many, and the first one's number"),
            (one("dot", picture, "") + &one("ring", picture, ""), "assets/ui/icons.yaml:18 icons.ring: the same picture as dot: keep one, and put the other's words in its find"),
            (one("dot", picture, "").replace("ink: [12, 18]", "ink: [30, 18]"), "assets/ui/icons.yaml:14 icons.dot.ink: 30 by 18 does not fit its picture, 28 by 28"),
            (one("dot", picture, "").replace("sizes: [28]", "sizes: [56]"), "assets/ui/icons.yaml:15 icons.dot.sizes: heights from 1 to its own, 28: larger goes soft"),
            (one("dot", picture, "").replace("group: marks", "group: people"), "assets/ui/icons.yaml:8 icons.dot.group: no group \"people\": one of marks"),
            (one("dot", picture, "") + &one("dot", picture, ""), "assets/ui/icons.yaml:18 icons.dot: written twice, first on line 7: keep one"),
        ] {
            assert_eq!(bad(icons), want);
        }
    }
}
