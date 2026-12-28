//! The guide: every page there is, by name, with its words, and what each
//! thing to make opens for somebody who tries it
//! (docs/apps/studio/design/guide.md). The pages of the editors are text
//! files of their own (`assets/guide/`), read once ([`read`]); Getting
//! started, what can be made and every key are put together from what the
//! editor knows.

use std::borrow::Cow;
use std::sync::LazyLock;

use super::App;
#[cfg(not(feature = "native"))]
use super::cinematics::authored::Template;
use super::graph::Address;
use super::shell::{Dest, Doc, LinkPage, Page};
use super::shortcuts::Context;
use super::world_tool::WorldTool;

/// The address of a page of the guide, `guide:<page>`.
pub const KIND: &str = "guide";
/// The pages that have no text of their own.
pub const START: &str = "start";
pub const KEYS: &str = "keys";
/// What the page of something to make begins with: `make-sound`.
pub const MAKE: &str = "make-";

/// Where a page stands in the list of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    /// Over the folders, or under them.
    Alone,
    Make,
    Editors,
    Keeping,
}

impl Shelf {
    pub const FOLDERS: [Shelf; 3] = [Shelf::Make, Shelf::Editors, Shelf::Keeping];

    pub fn title(self) -> &'static str {
        match self {
            Shelf::Alone => "Guide",
            Shelf::Make => "Make",
            Shelf::Editors => "The editors",
            Shelf::Keeping => "Keeping and sharing",
        }
    }
}

/// One line of a section: words, or something with a name and what there is
/// to say of it. A step has its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Words(&'static str),
    Point(&'static str),
    Named { name: &'static str, about: &'static str },
    Step { name: &'static str, about: &'static str },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub lines: Vec<Line>,
}

/// A page read from its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub title: &'static str,
    /// What is done here, and what is safe.
    pub lead: &'static str,
    /// The ways to open what it is about.
    pub opens: Vec<&'static str>,
    /// Where its keys work.
    pub keys: Vec<Context>,
    /// The pages to read after it, and why.
    pub next: Vec<(&'static str, &'static str)>,
    pub sections: Vec<Section>,
}

/// `key: a; b` of a page's head.
fn listed(line: &'static str) -> Vec<&'static str> {
    line.split(';').map(str::trim).filter(|w| !w.is_empty()).collect()
}

/// A page's text. What it does not understand is an error with its line: a
/// page is part of the program, and a test reads them all.
pub fn parse(text: &'static str) -> Result<Text, String> {
    let mut out = Text { title: "", lead: "", opens: Vec::new(), keys: Vec::new(), next: Vec::new(), sections: Vec::new() };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        let why = |what: &str| format!("line {}: {what}: {line}", n + 1);
        if line.is_empty() {
            continue;
        }
        if let Some(title) = line.strip_prefix("## ") {
            out.sections.push(Section { title, lines: Vec::new() });
        } else if let Some(title) = line.strip_prefix("# ") {
            out.title = title;
        } else if let Some(section) = out.sections.last_mut() {
            section.lines.push(line_of(line).ok_or_else(|| why("a name with nothing said of it"))?);
        } else if let Some(all) = line.strip_prefix("opens:") {
            out.opens = listed(all);
        } else if let Some(all) = line.strip_prefix("keys:") {
            for id in all.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                out.keys.push(Context::ALL.into_iter().find(|c| c.id() == id).ok_or_else(|| why("no keys work in a place called that"))?);
            }
        } else if let Some(all) = line.strip_prefix("next:") {
            for one in listed(all) {
                let (id, about) = one.split_once('=').ok_or_else(|| why("a page to read next, and why"))?;
                out.next.push((id.trim(), about.trim()));
            }
        } else if out.lead.is_empty() {
            out.lead = line;
        } else {
            return Err(why("a second line before the first section"));
        }
    }
    if out.title.is_empty() || out.lead.is_empty() {
        return Err("a page has a title, and a line about it".to_owned());
    }
    Ok(out)
}

fn line_of(line: &'static str) -> Option<Line> {
    let step = line.split_once(". ").filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|(_, rest)| rest);
    let Some(rest) = step.or_else(|| line.strip_prefix("- ")) else { return Some(Line::Words(line)) };
    let Some((name, about)) = rest.strip_prefix('*').and_then(|r| r.split_once("*: ")) else {
        // A point may begin with a button's name.
        return step.is_none().then_some(Line::Point(rest));
    };
    Some(if step.is_some() { Line::Step { name, about } } else { Line::Named { name, about } })
}

macro_rules! texts {
    ($($shelf:ident: $($id:literal),+;)+) => {
        /// The pages with a text of their own, as the list has them.
        const TEXTS: &[(&str, Shelf, &str)] = &[$($(($id, Shelf::$shelf, include_str!(concat!("../../assets/guide/", $id, ".md")))),+),+];
    };
}

texts! {
    Editors: "level", "geometry", "ground", "water", "building", "sky", "people", "asset", "model", "rig", "mocap", "material", "effect", "picture", "sound", "voice", "cinematic", "short-film", "captures", "hud", "words", "headset", "game-types", "scripts", "tags", "values";
    Keeping: "packages", "history", "games", "playing", "checks", "devices", "original-xbox", "assistant", "spark", "settings";
    Alone: "wrong";
}

static READ: LazyLock<Vec<Option<Text>>> = LazyLock::new(|| TEXTS.iter().map(|(.., text)| parse(text).ok()).collect());

/// The text of page `id`, for one that has its own.
pub fn read(id: &str) -> Option<&'static Text> {
    let n = TEXTS.iter().position(|(known, ..)| *known == id)?;
    READ[n].as_ref()
}

/// Every page of `shelf`, in order.
pub fn pages(shelf: Shelf) -> Vec<&'static str> {
    let texts = TEXTS.iter().filter(move |(_, on, _)| *on == shelf).map(|(id, ..)| *id);
    match shelf {
        Shelf::Alone => [START, KEYS].into_iter().chain(texts).collect(),
        Shelf::Make => TOPICS.iter().map(|t| t.page).collect(),
        _ => texts.collect(),
    }
}

/// The page called `id`, under the name it is kept by.
pub fn known(id: &str) -> Option<&'static str> {
    let shelves = [Shelf::Alone, Shelf::Make, Shelf::Editors, Shelf::Keeping];
    shelves.into_iter().flat_map(pages).find(|known| *known == id)
}

pub fn shelf(id: &str) -> Shelf {
    if topic_of(id).is_some() { Shelf::Make } else { TEXTS.iter().find(|(known, ..)| *known == id).map_or(Shelf::Alone, |(_, shelf, _)| *shelf) }
}

/// Its name in the list, over the page and on its tab.
pub fn title(id: &str) -> &'static str {
    match id {
        START => "Getting started",
        KEYS => "Every key",
        _ => topic_of(id).map(|t| t.name).or_else(|| read(id).map(|t| t.title)).unwrap_or("Guide"),
    }
}

/// Every word of page `id`, as Markdown; `None` for a page that is drawn
/// from what Studio has (its keys, the first steps).
pub fn whole(id: &str) -> Option<Cow<'static, str>> {
    if let Some((.., text)) = TEXTS.iter().find(|(known, ..)| *known == id) {
        return Some(Cow::Borrowed(text));
    }
    let topic = topic_of(id)?;
    let steps: String = topic.steps.iter().enumerate().map(|(i, step)| format!("{}. {step}\n", i + 1)).collect();
    Some(Cow::Owned(format!("# {}\n\n{}\n\n{}\n\n{steps}", topic.name, topic.lead, topic.about)))
}

/// Whether what `id` says has every word of `find`.
pub fn says(id: &str, find: &str) -> bool {
    let mut words = title(id).to_lowercase();
    if let Some(topic) = topic_of(id) {
        for more in [topic.about, topic.lead].iter().chain(&topic.steps) {
            words.push(' ');
            words.push_str(&more.to_lowercase());
        }
    }
    if let Some((.., text)) = TEXTS.iter().find(|(known, ..)| *known == id) {
        words.push_str(&text.to_lowercase());
    }
    find.to_lowercase().split_whitespace().all(|w| words.contains(w))
}

/// What trying something opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tries {
    /// The level, with this tool in hand.
    Tool(WorldTool),
    /// A tag of the level: its group, and words that are in its name, the
    /// best first.
    Tag([u8; 4], &'static [&'static str]),
    /// A sound of the level, on the Sound screen.
    Sound(&'static [&'static str]),
    /// The level's colours, changed together.
    Colours,
    Voice,
    Cinematic,
    Hud,
    /// A script that starts from this game type.
    GameType(&'static str),
}

/// One line of what opens, or of what is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opens {
    /// The page of the guide whose icon it has.
    pub like: &'static str,
    pub name: &'static str,
    pub note: &'static str,
}

const fn opens(like: &'static str, name: &'static str, note: &'static str) -> Opens {
    Opens { like, name, note }
}

/// Something that can be made.
#[derive(Clone, Copy, Debug)]
pub struct Topic {
    pub id: &'static str,
    /// Its page of the guide: [`MAKE`] and its id.
    pub page: &'static str,
    pub name: &'static str,
    /// What there is to it in a few words, for a small card.
    pub about: &'static str,
    /// The same in a line, for a large one.
    pub line: &'static str,
    /// What somebody does, and has when they are done.
    pub lead: &'static str,
    pub steps: [&'static str; 4],
    /// The page of the editor it is made in.
    pub editor: &'static str,
    /// The level it is tried in, whose picture its card has; "" for one that
    /// needs none.
    pub level: &'static str,
    pub tries: Tries,
    pub opens: &'static [Opens],
    /// What it needs beside the disc; "" for nothing.
    pub needs: &'static str,
}

impl Topic {
    /// The level whose picture shows it; "" for one that no level shows.
    pub fn picture(&self) -> &'static str {
        if matches!(self.id, "level" | "building" | "sky" | "colour" | "cinematic") { self.level } else { "" }
    }
}

const GAME_LAST: &str = "The game, only for the last step";

pub static TOPICS: [Topic; 10] = [
    Topic {
        id: "level",
        page: "make-level",
        name: "A level",
        about: "Weapons, bases, starts",
        line: "Put in weapons, vehicles and starts, and shape the ground",
        lead: "Put a weapon of your choice in Coagulation, move a few things, and play it a moment later.",
        steps: ["Press `Shift+A` over the ground and pick a weapon", "Press a thing and drag it", "Keep it with `Cmd+S`", "Play it with `F5`"],
        editor: "level",
        level: "coagulation",
        tries: Tries::Tool(WorldTool::Place),
        opens: &[opens("level", "coagulation", "your changes go to Practice")],
        needs: GAME_LAST,
    },
    Topic {
        id: "building",
        page: "make-building",
        name: "A building",
        about: "Rooms that fit",
        line: "Rooms and stairs that fit each other, inside and out",
        lead: "Have a few buildings made of the game's own pieces, pick one, and stand it by the wheel in Zanzibar.",
        steps: [
            "Pick a style and press *Make buildings*",
            "Press a picture to take that one in hand",
            "Press *Place* to stand it in the level",
            "Walk through it with `F5`",
        ],
        editor: "building",
        level: "zanzibar",
        tries: Tries::Tool(WorldTool::Building),
        opens: &[opens("level", "zanzibar", "to stand it in"), opens("building", "Building", "the tool")],
        needs: GAME_LAST,
    },
    Topic {
        id: "sky",
        page: "make-sky",
        name: "Sky and fog",
        about: "Hours, moon, mist",
        line: "The hour, the moon, the clouds and the mist",
        lead: "Turn Beaver Creek to evening, lay mist along the river, and look at it from the bridge.",
        steps: [
            "Drag the sun over *The day*",
            "Press `M` and drag the ring of the fog nearer",
            "Press *Lay mist*, then drag its arrow up or down",
            "Keep it with `Cmd+S`",
        ],
        editor: "sky",
        level: "beavercreek",
        tries: Tries::Tool(WorldTool::Sky),
        opens: &[opens("level", "beavercreek", "your changes go to Practice")],
        needs: "",
    },
    Topic {
        id: "model",
        page: "make-model",
        name: "A model or a vehicle",
        about: "Shape, damage, drive",
        line: "Change its shape, its parts, and how it breaks",
        lead: "Take the Warthog apart: other parts, another look, and how much it stands before it breaks.",
        steps: [
            "Press *New from this* and name your look",
            "Press a cell and pick another version of a part",
            "Press `2`, pick a part, and set how much it stands",
            "See it in the game with `Cmd+Enter`",
        ],
        editor: "model",
        level: "coagulation",
        tries: Tries::Tag(*b"vehi", &["warthog"]),
        opens: &[opens("model", "warthog", "your changes go to Practice"), opens("level", "coagulation", "to see it in")],
        needs: GAME_LAST,
    },
    Topic {
        id: "colour",
        page: "make-colour",
        name: "Colours and textures",
        about: "Recolour, or paint",
        line: "Recolour a level, or paint on a thing",
        lead: "Give Lockout another season: its sky, lights and pictures in other colours, as one step you can take back.",
        steps: ["Pick what to change: sky, lights, pictures", "Pick a set of colours", "Drag the line over the picture for before and after", "Keep it with `Cmd+S`"],
        editor: "picture",
        level: "lockout",
        tries: Tries::Colours,
        opens: &[opens("level", "lockout", "your changes go to Practice")],
        needs: "",
    },
    Topic {
        id: "sound",
        page: "make-sound",
        name: "A sound",
        about: "Cut, mix, hear it",
        line: "Cut it, mix it and hear it where it is in the level",
        lead: "Take a door of the game, trim it, take the quiet end off, and hear it on the door in Zanzibar.",
        steps: [
            "Drag over the quiet end and press `Delete`",
            "Fade the start in with `[`",
            "Even it out with `N`",
            "Keep it with `Cmd+S`, then press *Hear it in the game*",
        ],
        editor: "sound",
        level: "zanzibar",
        tries: Tries::Sound(&["door", "open"]),
        opens: &[opens("sound", "A door that opens", "your changes go to Practice"), opens("level", "zanzibar", "to hear it in")],
        needs: GAME_LAST,
    },
    Topic {
        id: "voice",
        page: "make-voice",
        name: "A voice line",
        about: "A line and its mouth",
        line: "A new line for somebody, and their mouth to go with it",
        lead: "Type something nobody ever said, hear a few takes of it, and keep the best one.",
        steps: [
            "Get the voice ready under *Set up*",
            "Type the line and press `Cmd+Enter`",
            "Go through the takes with `Left` and `Right`, and keep one with `Enter`",
            "Open *Lips* and press *From the words*",
        ],
        editor: "voice",
        level: "",
        tries: Tries::Voice,
        opens: &[opens("voice", "The voice you had open last, or the announcer", "")],
        needs: "A voice set up on this computer, or your own key for the announcer's lines",
    },
    Topic {
        id: "cinematic",
        page: "make-cinematic",
        name: "A cinematic",
        about: "Shots, people, words",
        line: "Shots, people, words and music on one timeline",
        lead: "Begin with two shots of Ascension and a cut between them, and bring somebody in.",
        steps: [
            "Look where you want and press `C` for a shot",
            "Drop a person on the timeline, then a line on them",
            "Play it here with `Space`",
            "Play it in the game with `Cmd+Enter`",
        ],
        editor: "cinematic",
        level: "ascension",
        tries: Tries::Cinematic,
        opens: &[opens("cinematic", "A new cinematic", "two shots to begin with"), opens("level", "ascension", "where it is filmed")],
        needs: GAME_LAST,
    },
    Topic {
        id: "hud",
        page: "make-hud",
        name: "A HUD",
        about: "Over the game, menus",
        line: "What is drawn over the game, and the menus",
        lead: "Move the shield bar, and see it on every shape of screen before you play with it.",
        steps: [
            "Drag a piece, or move it with the arrows",
            "Press *Every shape* to see it on every screen",
            "Hold `B` to see what was there",
            "Press *Hold it in the game*",
        ],
        editor: "hud",
        level: "beavercreek",
        tries: Tries::Hud,
        opens: &[opens("hud", "The HUD of the level", "your changes go to Practice"), opens("level", "beavercreek", "to see it over")],
        needs: GAME_LAST,
    },
    Topic {
        id: "game-type",
        page: "make-game-type",
        name: "A game type",
        about: "Write, try, play",
        line: "Write the rules, try them, play them",
        lead: "Start from Slayer, change what a point is worth, and play a round of it.",
        steps: ["Change a number in *Options*", "Run its tests with `F9`", "Keep it with `Cmd+S`", "Send it to a game with `Cmd+Enter`"],
        editor: "game-types",
        level: "",
        tries: Tries::GameType("Slayer"),
        opens: &[opens("game-types", "Slayer", "a copy of its script")],
        needs: GAME_LAST,
    },
];

pub fn topic(id: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|t| t.id == id)
}

/// The one whose page `id` is.
pub fn topic_of(id: &str) -> Option<&'static Topic> {
    topic(id.strip_prefix(MAKE)?)
}

/// The page, and what is picked on Getting started, that `address` names:
/// `guide:start/sound` is that page with A sound picked. One that is not
/// there is Getting started.
pub fn at(address: &Address) -> Option<(&'static str, Option<&'static Topic>)> {
    let Address::Other { kind, rest } = address else { return None };
    if kind != KIND {
        return None;
    }
    let (page, picked) = rest.split_once('/').unwrap_or((rest, ""));
    Some((known(page).unwrap_or(START), topic(picked)))
}

/// The address `key` names, when it is a page of the guide that there is.
pub fn address(key: &str) -> Option<Address> {
    let rest = key.strip_prefix(KIND)?.strip_prefix(':')?;
    let page = rest.split('/').next().unwrap_or(rest);
    known(page).map(|_| Address::Other { kind: KIND.into(), rest: rest.into() })
}

/// The tag of `names` whose name has the most of `words`, the shortest of
/// those: `door_open` before `door_open_far`.
fn best<'a, T>(names: impl Iterator<Item = (T, &'a str)>, words: &[&str]) -> Option<T> {
    let has = |name: &str| words.iter().filter(|w| name.contains(*w)).count();
    names
        .map(|(id, name)| (id, name.to_ascii_lowercase()))
        .filter(|(_, name)| words.first().is_none_or(|w| name.contains(w)))
        .min_by_key(|(_, name)| (std::cmp::Reverse(has(name)), name.len(), name.clone()))
        .map(|(id, _)| id)
}

impl App {
    /// Show `page` of the guide, with Back to the one before.
    pub fn open_guide(&mut self, page: &str) -> Result<(), String> {
        let address = address(&format!("{KIND}:{page}")).ok_or_else(|| format!("the guide has no page called {page}"))?;
        self.go(Dest::Hop { address, lens: "primary".to_owned() })
    }

    /// The page of the guide in front, or the one it was left on.
    pub fn guide_page(&self) -> &'static str {
        let link = self.frame.chain.current().filter(|l| LinkPage::of(&l.address) == Some(LinkPage::Guide));
        let left = if self.frame.guide.is_empty() { START } else { self.frame.guide };
        link.and_then(|l| at(&l.address)).map_or(left, |(page, _)| page)
    }

    /// Open what `tries` is about, in the level that is open.
    pub(super) fn try_there(&mut self, tries: Tries) -> Result<(), String> {
        self.try_in_level(tries)?;
        // What opened behind the guide comes in front of it.
        match self.front_doc() {
            Some(doc) if self.front_page() == Page::Link(LinkPage::Guide) => self.go(Dest::Doc(doc)),
            _ => Ok(()),
        }
    }

    fn try_in_level(&mut self, tries: Tries) -> Result<(), String> {
        // A level that has just landed still has the tags of the one before:
        // their ids are other things in it.
        self.sync_tags();
        match tries {
            Tries::Tool(tool) => {
                self.open_page("world")?;
                self.take_world_tool(tool)
            }
            Tries::Tag(group, words) => {
                let group = map::FourCC(group);
                let named = self.tags.tags().iter().filter(|t| t.group == group).map(|t| (t.id, t.name.as_str()));
                let tag = best(named, words).ok_or("This level has nothing of that kind")?;
                self.go(Dest::Doc(Doc::Tag(tag)))
            }
            Tries::Sound(words) => {
                let sounds = self.tags.tags().iter().filter(|t| t.group == map::FourCC(*b"snd!")).map(|t| (t.id, t.name.as_str()));
                let tag = best(sounds, words).ok_or("This level has no door that makes a sound")?;
                self.mix_open_sound(tag, 0, 0).map(drop)
            }
            Tries::GameType(name) => {
                let made = self.rules_replace(super::rules_edit::Replacement::Starter(name.to_owned()))?;
                // With a script that is not saved, that is asked about first.
                if made { self.open_page("rules") } else { Ok(()) }
            }
            other => self.try_more(other),
        }
    }
}

/// No package of its own is made to practise on in the browser: what is tried
/// is the level that is open, and closing it lets the changes go.
#[cfg(not(feature = "native"))]
impl App {
    /// Why each of the topics cannot be tried here, in their order.
    pub fn try_offs(&self) -> Vec<Option<String>> {
        TOPICS.iter().map(|topic| self.try_off(topic)).collect()
    }

    /// Why `topic` cannot be tried here.
    pub fn try_off(&self, topic: &Topic) -> Option<String> {
        const NOT_HERE: &str = "Not in the browser: it is in ick for your computer";
        match topic.tries {
            Tries::Voice | Tries::Hud | Tries::Colours => Some(NOT_HERE.to_owned()),
            Tries::Tool(tool) => self.world_tool_off(tool),
            _ if !topic.level.is_empty() && !self.session.is_open() => Some("Open a level on Home first".to_owned()),
            _ => None,
        }
    }

    pub fn try_it(&mut self, id: &str) -> Result<(), String> {
        let topic = topic(id).ok_or_else(|| format!("there is nothing to try called {id}"))?;
        match self.try_off(topic) {
            Some(why) => Err(why),
            None => self.try_there(topic.tries),
        }
    }

    fn try_more(&mut self, tries: Tries) -> Result<(), String> {
        match tries {
            Tries::Cinematic => {
                self.cinematic_new("Practice", Template::TwoShot, None).map_err(|e| e.message().to_owned())?;
                self.open_page("cinematics")
            }
            _ => Err("Not in the browser".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every page's text reads, and names only pages and keys there are.
    #[test]
    fn every_page_reads_and_leads_to_pages_there_are() {
        for (id, _, text) in TEXTS {
            let page = parse(text).unwrap_or_else(|why| panic!("{id}: {why}"));
            assert!(!page.opens.is_empty() && !page.next.is_empty() && !page.sections.is_empty(), "{id}");
            for (next, about) in &page.next {
                assert!(known(next).is_some_and(|n| n != *id) && !about.is_empty(), "{id} leads to {next}");
            }
            for section in &page.sections {
                assert!(!section.lines.is_empty(), "{id}: {}", section.title);
            }
        }
    }

    /// Nothing in a page is typed as it would be on the web.
    #[test]
    fn a_page_has_only_the_marks_there_are() {
        for (id, _, text) in TEXTS {
            for (n, line) in text.lines().enumerate() {
                let odd = |c: char| line.matches(c).count() % 2 == 1;
                assert!(!odd('*') && !odd('`') && !line.contains("**") && !line.contains("]("), "{id} line {}: {line}", n + 1);
                assert!(!line.contains('\u{2014}'), "{id} line {}: {line}", n + 1);
            }
        }
    }

    /// A row a page sends somebody to is in the menu bar, where the page
    /// says it is.
    #[test]
    fn a_page_names_only_rows_the_menus_have() {
        use crate::app::commands::catalogue::{CATALOGUE, Menu, SUBMENUS};
        for (id, _, text) in TEXTS {
            for name in text.lines().flat_map(|line| line.split('*').skip(1).step_by(2)) {
                let way: Vec<&str> = name.split(" > ").collect();
                let Some(menu) = Menu::ALL.into_iter().find(|m| way.len() > 1 && m.title() == way[0]) else { continue };
                let there = CATALOGUE.iter().filter(|d| d.menu == menu).any(|d| {
                    let row = d.label.trim_end_matches(['.', '\u{2026}']);
                    let last = way[way.len() - 1].trim_end_matches(['.', '\u{2026}']);
                    let sub = SUBMENUS.contains(&(menu, d.group));
                    row == last && if sub { way.len() == 3 && way[1] == d.group } else { way.len() == 2 }
                });
                assert!(there || SUBMENUS.contains(&(menu, way[1])) && way.len() == 2, "{id}: no row {name}");
            }
        }
    }

    #[test]
    fn every_page_has_one_name_and_one_place() {
        let all: Vec<&str> = [Shelf::Alone, Shelf::Make, Shelf::Editors, Shelf::Keeping].into_iter().flat_map(pages).collect();
        for (n, id) in all.iter().enumerate() {
            assert!(!all[n + 1..].contains(id), "{id} is there twice");
            assert!(pages(shelf(id)).contains(id), "{id}");
            assert_ne!(title(id), "Guide", "{id} has no name");
            let (page, picked) = at(&address(&format!("guide:{id}")).unwrap()).unwrap();
            assert!(page == *id && picked.is_none(), "{id}");
        }
        assert!(address("guide:nothing").is_none() && address("tag:weap:a").is_none());
    }

    #[test]
    fn each_topic_has_its_page_its_editor_and_what_it_opens() {
        for (n, a) in TOPICS.iter().enumerate() {
            assert_eq!(a.page, format!("{MAKE}{}", a.id));
            assert_eq!(shelf(a.editor), Shelf::Editors, "{}", a.id);
            assert!(!a.opens.is_empty() && a.opens.iter().all(|o| read(o.like).is_some()), "{}", a.id);
            assert!(TOPICS[n + 1..].iter().all(|b| a.id != b.id && a.name != b.name), "{}", a.id);
        }
        assert_eq!(at(&address("guide:start/sound").unwrap()).unwrap().1.unwrap().name, "A sound");
    }

    #[test]
    fn the_plainest_tag_with_most_of_the_words_is_tried() {
        let names = [(1, "sound\\door_open_far"), (2, "sound\\door_open"), (3, "sound\\door"), (4, "sound\\open")];
        assert_eq!(best(names.into_iter(), &["door", "open"]), Some(2));
        assert_eq!(best(names.into_iter(), &["lift"]), None);
    }

    #[test]
    fn a_page_is_found_by_what_it_says() {
        assert!(says("make-sound", "zanzibar door") && says("sound", "drop a wav"));
        assert!(!says("sound", "warthog") && says(START, "getting"));
    }
}
