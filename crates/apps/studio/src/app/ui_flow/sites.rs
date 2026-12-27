//! Where a file says what a button opens: a screen's `links:`, its rows,
//! the properties of a Forge page, its cards and the actions of a floating
//! menu, and `links.yaml` for the screens with no file. Those that can be
//! set are one edit of the file each (`Ours::edit_doc`), and go only where
//! the game can open the screen from them ([`takes`]).

use super::super::screen_kit::ui_kit::data::{ScreenDoc, game_links, links};
use super::super::screen_kit::ui_kit::screens::NAMES;
use super::Why;

/// What a property's `open:` may say that is no screen's name.
pub const PICKER: &str = "picker";
pub const KEYBOARD: &str = "keyboard";
pub const ACT: &str = "act";

/// The menu of the object a Forge player aims at, and the pages it has.
const OBJECT_MENU: &str = "forge.object-actions";
const OBJECT_PAGES: [&str; 2] = ["forge.coordinates", "forge.properties"];

/// An entry of a file, by its id there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Site {
    /// Of `links:`: `coop`, and `coop:guest` for the screen it opens while
    /// the condition `guest` holds. In `links.yaml` the screen it is on
    /// comes first, `game:186 coop:guest`.
    Link(String),
    Row(String),
    Prop(String),
    /// Every card that names no screen of its own.
    Cards,
    Card(String),
    Action(String),
    /// A button of a menu of the game's own, `game:6 row.2`: an entry of a
    /// package's `links.yaml` while it goes elsewhere, and none otherwise.
    Game(String),
}

impl Site {
    pub fn id(&self) -> &str {
        match self {
            Self::Link(id) | Self::Row(id) | Self::Prop(id) | Self::Card(id) | Self::Action(id) | Self::Game(id) => id,
            Self::Cards => "cards",
        }
    }

    /// The screen it is on, as `links.yaml` has it, and the button there.
    /// None for an entry of the screen's own file.
    pub fn on(&self) -> (Option<&str>, &str) {
        match self {
            Self::Link(id) | Self::Game(id) => id.split_once(' ').map_or((None, id), |(screen, button)| (Some(screen), button)),
            _ => (None, self.id()),
        }
    }
}

/// The button of the game's a [`Site::Game`] is.
fn pressed(site: &Site) -> Option<&'static game_links::Button> {
    match (site, site.on()) {
        (Site::Game(_), (Some(screen), id)) => game_links::find(screen, id),
        _ => None,
    }
}

/// The link of a [`Site::Link`] id, and the condition.
fn branch(id: &str) -> (&str, Option<&str>) {
    let button = id.find(' ').map_or(0, |n| n + 1);
    match id[button..].find(':') {
        Some(n) => (&id[..button + n], Some(&id[button + n + 1..])),
        None => (id, None),
    }
}

/// An entry that opens something, and what: a screen's name, or one of
/// [`PICKER`], [`KEYBOARD`] and [`ACT`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opens {
    pub site: Site,
    pub press: String,
    pub words: String,
    pub to: String,
}

/// Everything `doc` opens, in the file's order.
pub fn of(doc: &ScreenDoc) -> Vec<Opens> {
    let mut out = Vec::new();
    for (id, link) in &doc.links {
        for (when, to) in link.branches() {
            let (id, words) = match when {
                Some(when) => (format!("{id}:{when}"), format!("{} ({when})", link.text)),
                None => (id.clone(), link.text.clone()),
            };
            let press = link.press.clone().unwrap_or_else(|| "A".to_owned());
            out.push(Opens { site: Site::Link(id), press, words, to: to.to_owned() });
        }
    }
    let mut add = |site: Site, words: &str, to: Option<&String>| {
        if let Some(to) = to {
            out.push(Opens { site, press: "A".to_owned(), words: words.to_owned(), to: to.clone() });
        }
    };
    for (id, r) in &doc.rows {
        add(Site::Row(id.clone()), &r.text, r.open.as_ref());
    }
    for (id, p) in &doc.props {
        add(Site::Prop(id.clone()), &p.text, Some(&p.open));
    }
    if let Some(cards) = &doc.cards {
        add(Site::Cards, "A card", cards.open.as_ref());
        for (id, c) in &cards.items {
            add(Site::Card(id.clone()), &c.name, c.open.as_ref());
        }
    }
    if let Some(floating) = &doc.floating {
        for (id, a) in &floating.actions {
            // What Rust does by a name closes the menu and opens nothing.
            let does = a.act.as_ref().map(|_| ACT.to_owned());
            add(Site::Action(id.clone()), &a.text, a.open.as_ref().or(does.as_ref()));
        }
    }
    out
}

/// Why the entry can't be sent to any other screen, if it can't.
pub fn stays(opens: &Opens) -> Option<Why> {
    match (&opens.site, opens.to.as_str()) {
        (_, PICKER) => Some(Why::Picker),
        (_, KEYBOARD) => Some(Why::Keyboard),
        (_, ACT) => Some(Why::Act),
        (Site::Prop(_), _) => Some(Why::Property),
        _ => None,
    }
}

/// The entry of `doc` with this id, when it can be sent to another screen.
pub fn find(doc: &ScreenDoc, id: &str) -> Option<Opens> {
    of(doc).into_iter().find(|o| o.site.id() == id && stays(o).is_none())
}

/// Whether the entry `site` of screen `from` may open our screen `to`, or
/// why not. The screens nothing in the game opens, the kit's samples and
/// those made here, may open any.
pub fn takes(from: &str, site: &Site, to: &str) -> Result<(), String> {
    match site {
        Site::Link(id) => {
            let (screen, _) = site.on();
            let button = branch(id).0;
            let button = button.split_once(' ').map_or(button, |(_, b)| b);
            links::takes(screen.unwrap_or(from), button, to).map(|_| ())
        }
        Site::Prop(_) => Err(Why::Property.words().to_owned()),
        Site::Game(id) => match pressed(site) {
            // Where the game sends it: the package says nothing of it then.
            Some(b) if b.opens == to => b.call.map(|_| ()).map_err(str::to_owned),
            Some(b) => game_links::takes(b.screen, b.id, to).map(|_| ()),
            None => Err(format!("{id} is not a button a package can send elsewhere")),
        },
        Site::Action(_) if from == OBJECT_MENU => {
            if OBJECT_PAGES.contains(&to) { Ok(()) } else { Err(format!("An object's menu has the object's coordinates and its properties, and {to} is neither")) }
        }
        Site::Row(id) if links::opened(from) => {
            links::takes(from, id, to)?;
            if NAMES.contains(&to) { Ok(()) } else { Err(format!("A row of a settings page opens a screen with a file, and {to} has none")) }
        }
        _ => Ok(()),
    }
}

/// Sends the button at `site` to the screen `to`. One of the game's that
/// goes where the game sends it has no entry.
pub fn set(doc: &mut ScreenDoc, site: &Site, to: &str) -> Result<(), String> {
    takes(&doc.screen, site, to)?;
    if let Some(button) = pressed(site) {
        if button.opens == to {
            doc.links.shift_remove(site.id());
        } else {
            doc.links.insert(site.id().to_owned(), game_links::entry(button, to));
        }
        return Ok(());
    }
    let to = to.to_owned();
    let found = match site {
        Site::Link(id) => {
            let (link, when) = branch(id);
            doc.links.get_mut(link).is_some_and(|l| l.set(when, &to)).then_some(())
        }
        Site::Row(id) => doc.rows.get_mut(id).map(|r| r.open = Some(to)),
        Site::Prop(id) => doc.props.get_mut(id).map(|p| p.open = to),
        Site::Cards => doc.cards.as_mut().map(|c| c.open = Some(to)),
        Site::Card(id) => doc.cards.as_mut().and_then(|c| c.items.get_mut(id)).map(|c| c.open = Some(to)),
        Site::Action(id) => doc.floating.as_mut().and_then(|f| f.actions.get_mut(id)).map(|a| {
            a.open = Some(to);
            a.act = None;
        }),
        Site::Game(_) => None,
    };
    found.ok_or_else(|| format!("{} has no {}", doc.screen, site.id()))
}
