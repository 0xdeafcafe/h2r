//! How the screens link together (docs/apps/studio/design/menu-flow.md):
//! the game's own, whose links were read from its code and are kept in
//! `ui_flow/game.flow`; what only our Rust knows, in `ui_flow/ours.flow` with
//! a line of the file that opens it; and what the screens' files and
//! `links.yaml` open, read from them as they are edited ([`sites`]). A few
//! buttons of the game's own menus go elsewhere while a package says so, in a
//! `links.yaml` of its own (docs/extensions/game/ui-game-buttons.md). Each
//! link keeps where it was
//! read ([`How`]), and one nobody has read stays an open end ([`To::Unread`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde::Serialize;

use super::pieces::Front;
use super::screen_kit::ui_kit::data::game_links::{self, SENT};
use super::screen_kit::ui_kit::data::{self, ScreenDoc};
use super::ui_screens::UiScreens;
use super::ui_screens::edit::ours::{SHARED, path_of};

pub mod check;
pub mod in_game;
pub mod layout;
#[cfg(feature = "native")]
pub mod made;
pub mod paths;
pub mod sites;
mod table;

pub use sites::{Opens, Site};

/// Wherever the player is: what opens anywhere leaves from it.
pub const ANYWHERE: &str = "place:any";
/// Where the game begins.
pub const START: &str = "place:boot";
/// The area of the screens nothing opens.
pub const UNOPENED: &str = "unopened";

/// The areas, by the names the tables have for them, as they are read.
pub const AREAS: [(&str, &str); 16] = [
    ("boot", "Start"),
    ("any", "At any time"),
    ("menu", "Main menu"),
    ("campaign", "Campaign"),
    ("live", "Xbox Live"),
    ("players", "Players"),
    ("lobby", "Lobby"),
    ("variants", "Game variants"),
    ("settings", "Settings"),
    ("theater", "Theater"),
    ("ingame", "In the game"),
    ("forge", "Forge"),
    ("messages", "Messages"),
    ("samples", "Samples"),
    (UNOPENED, "Nothing opens these"),
    ("other", "The rest"),
];

/// The place of area `id` in [`AREAS`].
pub fn area(id: &str) -> usize {
    AREAS.iter().position(|(a, _)| *a == id).unwrap_or(AREAS.len() - 1)
}

/// The same title for a game screen in the tree, Properties and Flow.
pub(crate) fn game_title(tag: &str) -> Option<&'static str> {
    table::game().screens.iter().find(|s| s.tag.as_deref() == Some(tag)).map(|s| s.name.as_str())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Screen,
    /// Over the screen it was opened from.
    Dialog,
    /// Drawn over whatever is there, and mostly not pressed.
    Overlay,
    /// Over the game while it is played.
    Pause,
    /// Somewhere that is not a screen.
    Place,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Self::Screen => "Screen",
            Self::Dialog => "Dialog",
            Self::Overlay => "Overlay",
            Self::Pause => "In-game menu",
            Self::Place => "Not a screen",
        }
    }
}

/// How a link is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// Read in the game's code, at an address.
    Code,
    /// Read in a tag.
    Tag,
    /// Read in our Rust.
    Rust,
    /// A screen's own file says so.
    File,
    /// Not read: assumed.
    Guess,
}

impl How {
    pub const ALL: [Self; 5] = [Self::Code, Self::Tag, Self::Rust, Self::File, Self::Guess];

    pub fn words(self) -> &'static str {
        match self {
            Self::Code => "Read in the game's code",
            Self::Tag => "Read in a tag",
            Self::Rust => "Read in our Rust",
            Self::File => "In the screen's file",
            Self::Guess => "Assumed, not read",
        }
    }
}

/// Where a press goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    Screen(usize),
    /// A screen by a name there is no screen of.
    Missing(String),
    /// The one before.
    Back,
    /// It does something where it is.
    Stays,
    /// Nobody has read it.
    Unread,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// `game:6`, `place:boot`, or the name of one of ours.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Its place in [`AREAS`].
    pub area: usize,
    /// The game's own: its tag's name.
    pub tag: Option<String>,
    /// It has a tag or a file, and so a picture. One of ours that Rust
    /// draws alone has none here.
    pub file: bool,
}

impl Screen {
    pub fn front(&self) -> Option<Front> {
        match &self.tag {
            _ if self.shut().is_some() => None,
            Some(tag) => Some(Front::Menu(tag.clone())),
            None => Some(Front::Ours(self.id.clone())),
        }
    }

    /// Why there is no picture of it and nothing to open, if there is not.
    pub fn shut(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Place => Some("It is a place in the game, and no screen"),
            _ if !self.file => Some("Rust draws it in the game, with no file: there is no picture of it here"),
            _ => None,
        }
    }
}

/// Why a link of ours stays where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Picker,
    Keyboard,
    Act,
    Property,
    Question,
    Settings,
    Game,
    Event,
    Film,
    Thing,
    Ready,
    /// A button of the game's whose press can't be another's.
    Press(&'static str),
}

impl Why {
    /// Of what Rust opens: `to` from `from`, by `press`.
    fn of(from: &str, press: &str, to: &str) -> Self {
        match to {
            _ if press == "event" => Self::Event,
            "forge.question" => Self::Question,
            "game:167" => Self::Keyboard,
            _ if to.starts_with("kit.picker") => Self::Picker,
            _ if to.starts_with("game:") => Self::Game,
            _ if matches!(from, "game:19" | "video") => Self::Settings,
            _ if to.starts_with("theater.") => Self::Film,
            _ if to.starts_with("forge.") => Self::Thing,
            _ => Self::Ready,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Picker => "A setting chooses from its own values, and only the kit's list shows those",
            Self::Keyboard => "What is typed goes into the row, and only the game's keyboard types it",
            Self::Act => "Rust does it, and it opens nothing",
            Self::Property => "The page it opens is of that property, and no other page shows it",
            Self::Question => "It asks before it does something, and Rust makes that question for it",
            Self::Settings => "The row takes its name and its picture from the page it opens",
            Self::Game => "The game's screen is set up for this press as it opens",
            Self::Event => "It comes by itself, with no button that could go elsewhere",
            Self::Film => "The film starts or stops with it",
            Self::Thing => "It opens the page of the thing the row stands for",
            Self::Ready => "Rust gets this screen ready as it opens it",
            Self::Press(why) => why,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    /// `A`, `B`, `Start`, or `event` for what comes without a press.
    pub press: String,
    /// The button of the screen: `row.3`, or its id in the screen's file.
    pub row: Option<String>,
    /// What the button says, or when it comes. Ours, not the game's text.
    pub words: String,
    pub to: To,
    pub how: How,
    /// The address, the tag's field, or the file it was read in.
    pub at: String,
    pub note: String,
    /// The entry of the file that says it, for one that can be set.
    pub site: Option<Site>,
    /// Why one of ours, or of the game's that was read, can't be.
    pub stays: Option<Why>,
    /// Where the game sends a button of its own that a package sends
    /// elsewhere.
    pub was: Option<&'static str>,
}

impl Link {
    /// The button, or the pad's when it is no row.
    pub fn port(&self) -> &str {
        self.row.as_deref().unwrap_or(&self.press)
    }

    /// Why it can't be sent to another screen; none for one that can.
    pub fn fixed(&self) -> Option<String> {
        if self.site.is_some() {
            return None;
        }
        Some(match self.how {
            How::Code if matches!(self.stays, Some(Why::Press(_))) => self.stays.map_or("", Why::words).to_owned(),
            How::Rust | How::File => {
                let why = self.stays.unwrap_or(Why::Ready).words();
                if self.how == How::Rust { format!("{why}. {} opens it", self.at) } else { format!("{why}. It is in {}", self.at) }
            }
            How::Tag => format!("{}: the game's code picks the screen by it", self.at),
            How::Code | How::Guess if self.to == To::Unread => "Nobody has read what the game does here".to_owned(),
            How::Code | How::Guess => {
                let at = if self.at.is_empty() { String::new() } else { format!(", at {}", self.at) };
                format!("The game's code names the screen{at}. No tag holds it, and this press has not been read well enough for a package to change it")
            }
        })
    }
}

/// Every screen and every link.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub screens: Vec<Screen>,
    pub links: Vec<Link>,
    by: HashMap<String, usize>,
}

/// How much is known of the links.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Share {
    pub links: usize,
    pub code: usize,
    pub tag: usize,
    pub rust: usize,
    pub file: usize,
    pub guess: usize,
    /// Presses nobody has read, which are open ends.
    pub unread: usize,
    /// Those that can be sent to another screen.
    pub editable: usize,
}

impl Graph {
    /// The graph of the game's screens and these of ours.
    pub fn of(docs: &BTreeMap<String, ScreenDoc>) -> Self {
        let mut graph = Self::default();
        let game = table::game();
        let ours = table::ours();
        graph.add(Screen { id: ANYWHERE.to_owned(), name: "Wherever the player is".to_owned(), kind: Kind::Place, area: area("any"), tag: None, file: false });
        for screen in &game.screens {
            graph.add(screen.clone());
        }
        for (name, doc) in docs.iter().filter(|(name, _)| *name != SHARED && *name != SENT) {
            graph.add(Screen { id: name.clone(), name: named(name), kind: kind(doc), area: ours.area(name), tag: None, file: true });
        }
        // One Rust draws gets a file one day: the file is it then.
        for screen in ours.screens.iter().filter(|s| !docs.contains_key(&s.id)) {
            graph.add(screen.clone());
        }
        for row in game.links.iter().chain(&ours.links) {
            let id: &str = if row.from == "*" { ANYWHERE } else { &row.from };
            let Some(from) = graph.at(id) else { continue };
            let to = match row.to.as_str() {
                "back" => To::Back,
                "stays" => To::Stays,
                "?" => To::Unread,
                to => graph.to(to),
            };
            let stays = (row.how == How::Rust).then(|| Why::of(&row.from, &row.press, &row.to));
            let link = Link { from, press: row.press.clone(), row: row.row.clone(), words: row.words.clone(), to, how: row.how, at: row.at.clone(), note: row.note.clone(), site: None, stays, was: None };
            let button = row.row.as_deref().and_then(|id| game_links::find(&row.from, id));
            let link = match button {
                Some(button) => graph.game_button(link, button, docs.get(SENT)),
                None => link,
            };
            graph.links.push(link);
        }
        for (name, doc) in docs.iter().filter(|(name, _)| *name != SENT) {
            for opens in sites::of(doc) {
                graph.opens(name, opens);
            }
        }
        graph.set_aside();
        graph
    }

    /// The link of a button a package can send elsewhere, as `sent` has it:
    /// the package's `links.yaml`.
    fn game_button(&self, link: Link, button: &'static game_links::Button, sent: Option<&ScreenDoc>) -> Link {
        if let Err(why) = button.call {
            return Link { stays: Some(Why::Press(why)), ..link };
        }
        let id = format!("{} {}", button.screen, button.id);
        let entry = sent.and_then(|doc| doc.links.get(&id));
        let link = Link { site: Some(Site::Game(id)), ..link };
        let Some(entry) = entry else { return link };
        let was = self.at(button.opens).map_or(button.opens, |n| self.screens[n].name.as_str());
        let note = format!("while the package is on; without it, {was}");
        Link { to: self.to(&entry.open), how: How::File, at: path_of(SENT), note, was: Some(button.opens), ..link }
    }

    fn add(&mut self, screen: Screen) {
        self.by.insert(screen.id.clone(), self.screens.len());
        self.screens.push(screen);
    }

    /// The link of an entry of `name`'s file, which is on the screen it names
    /// when that is `links.yaml`.
    fn opens(&mut self, name: &str, opens: Opens) {
        let (on, button) = opens.site.on();
        let Some(from) = self.at(on.unwrap_or(name)) else { return };
        let (to, note) = match opens.to.as_str() {
            sites::PICKER => (self.to("kit.picker.game"), "the kit's picker, over the values the file gives"),
            sites::KEYBOARD => (self.to("game:167"), "the game's keyboard"),
            sites::ACT => (To::Stays, "Rust does it, and the menu closes"),
            to => (self.to(to), ""),
        };
        let stays = sites::stays(&opens);
        let link = Link { from, press: opens.press.clone(), row: Some(button.to_owned()), words: opens.words.clone(), to, how: How::File, at: path_of(name), note: note.to_owned(), site: stays.is_none().then(|| opens.site.clone()), stays, was: None };
        self.links.push(link);
    }

    fn to(&self, id: &str) -> To {
        self.at(id).map_or_else(|| To::Missing(id.to_owned()), To::Screen)
    }

    /// Puts the screens nothing opens in an area of their own.
    fn set_aside(&mut self) {
        let reached = self.reached();
        let (samples, unopened) = (area("samples"), area(UNOPENED));
        for (n, s) in self.screens.iter_mut().enumerate() {
            if !reached.contains(&n) && s.kind != Kind::Place && s.area != samples {
                s.area = unopened;
            }
        }
    }

    pub fn at(&self, id: &str) -> Option<usize> {
        self.by.get(id).copied()
    }

    /// The screen `front` shows.
    pub fn find(&self, front: &Front) -> Option<usize> {
        match front {
            Front::Ours(name) => self.at(name),
            Front::Menu(tag) => self.screens.iter().position(|s| s.tag.as_ref() == Some(tag)),
            _ => None,
        }
    }

    /// The links that leave screen `n`, by their place in the graph.
    pub fn out(&self, n: usize) -> impl Iterator<Item = (usize, &Link)> {
        self.links.iter().enumerate().filter(move |(_, l)| l.from == n)
    }

    /// The main menu's Campaign button opens the destination in links.yaml.
    /// Keep the original route in the source graph, but show just the active
    /// button in its original position, including after a destination edit.
    pub fn buttons(&self, n: usize) -> impl Iterator<Item = (usize, &Link)> {
        let campaign = (self.screens[n].id == "game:6").then(|| self.out(n).find(|(_, l)| l.port() == "campaign")).flatten();
        self.out(n).filter_map(move |(i, link)| match (link.port(), campaign) {
            ("row.0", Some(active)) => Some(active),
            ("campaign", Some(_)) => None,
            _ => Some((i, link)),
        })
    }

    /// The links that open screen `n`.
    pub fn openers(&self, n: usize) -> impl Iterator<Item = (usize, &Link)> {
        self.links.iter().enumerate().filter(move |(_, l)| l.to == To::Screen(n))
    }

    /// Whether B on screen `n` goes to the one before: it does on every
    /// screen that has no B of its own.
    pub fn goes_back(&self, n: usize) -> bool {
        self.screens[n].kind != Kind::Place && !self.out(n).any(|(_, l)| l.press == "B" && l.to != To::Back)
    }

    /// The screens the start of the game, or any moment of it, comes to.
    pub fn reached(&self) -> BTreeSet<usize> {
        self.depths().into_iter().enumerate().filter_map(|(n, d)| d.map(|_| n)).collect()
    }

    /// How many links each screen is from the start, at the least. What
    /// opens at any time is as far as the first menu.
    pub fn depths(&self) -> Vec<Option<usize>> {
        let mut depth = vec![None; self.screens.len()];
        let mut open: std::collections::VecDeque<usize> = [START, ANYWHERE].iter().filter_map(|id| self.at(id)).collect();
        for n in &open {
            depth[*n] = Some(0);
        }
        while let Some(n) = open.pop_front() {
            for (_, link) in self.out(n) {
                if let To::Screen(to) = link.to
                    && depth[to].is_none()
                {
                    depth[to] = depth[n].map(|d| d + 1);
                    open.push_back(to);
                }
            }
        }
        depth
    }

    pub fn share(&self) -> Share {
        let of = |how: How| self.links.iter().filter(|l| l.how == how && l.to != To::Unread).count();
        Share {
            links: self.links.len(),
            code: of(How::Code),
            tag: of(How::Tag),
            rust: of(How::Rust),
            file: of(How::File),
            guess: of(How::Guess),
            unread: self.links.iter().filter(|l| l.to == To::Unread).count(),
            editable: self.links.iter().filter(|l| l.site.is_some()).count(),
        }
    }

    /// The whole of it as `flow.graph` gives it and Export writes it.
    pub fn json(&self) -> serde_json::Value {
        let links: Vec<_> = self.links.iter().map(|l| self.link_json(l)).collect();
        let screens: Vec<_> = self
            .screens
            .iter()
            .enumerate()
            .map(|(n, s)| {
                serde_json::json!({
                    "id": s.id, "name": s.name, "kind": s.kind, "area": AREAS[s.area].0, "tag": s.tag, "goes_back": self.goes_back(n),
                })
            })
            .collect();
        let areas: Vec<_> = AREAS.iter().map(|(id, name)| serde_json::json!({"id": id, "name": name})).collect();
        serde_json::json!({ "screens": screens, "links": links, "areas": areas, "share": self.share() })
    }

    pub fn link_json(&self, l: &Link) -> serde_json::Value {
        let (to, goes) = match &l.to {
            To::Screen(n) => (Some(self.screens[*n].id.as_str()), "screen"),
            To::Missing(id) => (Some(id.as_str()), "missing"),
            To::Back => (None, "back"),
            To::Stays => (None, "stays"),
            To::Unread => (None, "unread"),
        };
        serde_json::json!({
            "from": self.screens[l.from].id, "button": l.port(), "press": l.press, "words": l.words, "to": to, "goes": goes,
            "how": l.how, "at": l.at, "note": l.note, "fixed": l.fixed(), "was": l.was,
        })
    }
}

/// The graph as it was read last, and what it was read from.
#[derive(Default)]
pub struct Kept {
    /// What each file opens, and how many screens this session made.
    of: (BTreeMap<String, Vec<Opens>>, usize),
    graph: Option<Arc<Graph>>,
}

impl UiScreens {
    /// The graph, read again only once a screen opens something else: every
    /// frame asks.
    pub fn flow(&mut self) -> Arc<Graph> {
        let same = self.flow.of.1 == self.made.len() && self.edit.ours.kept().iter().all(|(n, doc)| self.flow.of.0.get(n).is_some_and(|was| *was == sites::of(doc)));
        if let Some(graph) = self.flow.graph.clone().filter(|_| same) {
            return graph;
        }
        let docs = docs(self);
        let graph = Arc::new(Graph::of(&docs));
        let of = docs.iter().map(|(n, doc)| (n.clone(), sites::of(doc))).collect();
        self.flow = Kept { of: (of, self.made.len()), graph: Some(graph.clone()) };
        graph
    }

    /// The files may be others: they are read again when they are asked for.
    pub(super) fn forget_flow(&mut self) {
        self.flow = Kept::default();
    }
}

/// The documents of our screens, of `links.yaml` by the name [`SHARED`], and
/// of the package's by [`SENT`], as they are shown: edited, else their files,
/// else as they were built in.
pub fn docs(screens: &mut UiScreens) -> BTreeMap<String, ScreenDoc> {
    let mut names: BTreeSet<String> = super::screen_kit::ui_kit::screens::NAMES.iter().map(|n| (*n).to_owned()).collect();
    names.extend(data::names().into_iter().map(str::to_owned));
    names.extend(screens.made.iter().cloned());
    names.insert(SHARED.to_owned());
    names.insert(SENT.to_owned());
    names.into_iter().filter_map(|n| screens.edit.ours.look(&n).ok().map(|doc| (n, doc))).collect()
}

fn kind(doc: &ScreenDoc) -> Kind {
    match doc.kind.as_str() {
        _ if doc.screen.contains("pause") => Kind::Pause,
        _ if doc.floating.is_some() => Kind::Overlay,
        "list" => Kind::Screen,
        _ => Kind::Dialog,
    }
}

/// A screen of ours by its file's name, in words: `forge.wave-problems` is
/// "Forge wave problems".
fn named(id: &str) -> String {
    let words = id.replace(['.', '-', '_'], " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A name for a screen opened from `from`, from its title: `forge.my-page` for
/// My page on a screen of Forge.
pub fn named_new(from: &str, title: &str) -> String {
    let family = from.split('.').next().filter(|f| data::plain(f)).unwrap_or("screen");
    let words: String = title.trim().to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' }).collect();
    let words = words.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    format!("{family}.{words}")
}

#[cfg(test)]
mod tests;
