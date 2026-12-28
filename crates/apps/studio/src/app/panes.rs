//! Where the panes round a document are, as they were last left
//! (docs/apps/studio/frame.md, "Docking"). Each screen keeps its own
//! arrangement, under its key; the pages with no screen of their own share
//! [`PAGES`]. `ui::shell` draws from it and `layout.set` writes the same,
//! and the session keeps it.
//!
//! Which of the window's own panes at the foot is open (Problems, Output,
//! the Console...) is `Frame::drawer`'s, on every page alike. Their sizes
//! are kept under `WINDOW`.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

/// The key of the pages with no screen of their own.
pub const PAGES: &str = "page";
/// The key of Home, which starts with its left folded to the names at the
/// edge. Its own cards are the way in, and a level unfolds it again.
pub const HOME: &str = "home";
/// The id of the Library, the pane Cmd+L goes to.
pub const LIBRARY: &str = "library";
/// The id of the Level, what is in the level in front.
pub const LEVEL: &str = "level";
/// The id of the Package, what is saved to it.
pub const PACKAGE: &str = "package";
/// The Package on a package's own page: the list of them all, which has the
/// place and the tab of [`PACKAGE`] there.
pub const PACKAGES: &str = "packages";
/// The id of the assistant.
pub const ASSISTANT: &str = "assistant";
/// Its word among the window's own panes at the foot while it is put away.
/// Pressed, it brings the assistant to its own place.
pub const CHAT: &str = "chat";
/// The key the window's own panes are closed under: closed on one page,
/// they are closed on all.
pub const WINDOW: &str = "window";
/// In a snapshot: nobody had arranged the window yet.
const FRESH: &str = "fresh";

/// The Level, the Library and the Package are part of the window: their
/// place can be put away to its edge, where their names stay, and nothing
/// closes them.
pub fn stays(id: &str) -> bool {
    [LEVEL, LIBRARY, PACKAGE, PACKAGES].contains(&id)
}

/// Where a pane sits. Those of one place share it, as tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    Left,
    /// The right, over [`Place::Below`].
    Right,
    Below,
    /// Under the document.
    Foot,
}

impl Place {
    /// In the order the keys go to them (Option+1 the first with a pane).
    pub const ALL: [Place; 4] = [Place::Left, Place::Right, Place::Below, Place::Foot];

    pub fn id(self) -> &'static str {
        match self {
            Place::Left => "left",
            Place::Right => "right",
            Place::Below => "below",
            Place::Foot => "foot",
        }
    }

    pub fn parse(id: &str) -> Option<Place> {
        Self::ALL.into_iter().find(|p| p.id() == id.trim().to_ascii_lowercase())
    }

    /// The measurement a drawer's grip changes. Both right-hand places
    /// slide out with the full height of their column.
    pub fn drawer_size(self) -> Place {
        if self == Self::Below { Self::Right } else { self }
    }
}

/// One screen's arrangement: what differs from how it starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// How wide a place is (how tall, for `Below` and `Foot`).
    pub sizes: BTreeMap<Place, f32>,
    /// What each pane asks for, by measurement. A null entry uses the
    /// pane's own default even if the place has a saved size.
    size_by_pane: BTreeMap<String, BTreeMap<Place, Option<f32>>>,
    /// The pane in front at a place.
    pub front: BTreeMap<Place, String>,
    /// The panes that are not where they start.
    pub moved: BTreeMap<String, Place>,
    /// The panes closed: the Window menu brings one back.
    pub shut: BTreeSet<String>,
    /// The places put away to the window's edge.
    pub away: BTreeSet<Place>,
    /// The places docked by hand on a page that starts with them away.
    pub kept_out: BTreeSet<Place>,
}

impl Layout {
    /// Bring pane `id`, which sits at `place`, in front there: open, and
    /// not put away.
    pub fn show(&mut self, id: &str, place: Place) {
        self.shut.remove(id);
        self.away.remove(&place);
        self.front.insert(place, id.to_owned());
    }

    /// Dock pane `id` at `place`, in front. `home` is where it starts.
    pub fn dock(&mut self, id: &str, place: Place, home: Place) {
        if place == home {
            self.moved.remove(id);
        } else {
            self.moved.insert(id.to_owned(), place);
        }
        self.show(id, place);
    }

    /// Where pane `id` is, `home` being where it starts.
    pub fn place(&self, id: &str, home: Place) -> Place {
        self.moved.get(id).copied().unwrap_or(home)
    }

    /// Pane `id` is not closed, and its place not put away.
    pub fn shows(&self, id: &str, home: Place) -> bool {
        !self.shut.contains(id) && !self.away.contains(&self.place(id, home))
    }

    /// Give a place its size, or `None` for its usual one.
    pub fn resize(&mut self, place: Place, to: Option<f32>) {
        self.clear_sizes(place);
        match to.filter(|v| v.is_finite() && *v > 0.0) {
            Some(v) => self.sizes.insert(place, v.round()),
            None => self.sizes.remove(&place),
        };
    }

    fn clear_sizes(&mut self, place: Place) {
        self.size_by_pane.retain(|_, sizes| {
            sizes.remove(&place);
            !sizes.is_empty()
        });
    }

    fn snapshot(&self) -> Value {
        json!({
            "sizes": self.sizes.iter().map(|(p, v)| (p.id().to_owned(), json!(v))).collect::<serde_json::Map<_, _>>(),
            "size_by_pane": self.size_by_pane.iter().map(|(id, sizes)| {
                let sizes = sizes.iter().map(|(p, v)| (p.id().to_owned(), json!(v))).collect::<serde_json::Map<_, _>>();
                (id.clone(), Value::Object(sizes))
            }).collect::<serde_json::Map<_, _>>(),
            "front": self.front.iter().map(|(p, id)| (p.id().to_owned(), json!(id))).collect::<serde_json::Map<_, _>>(),
            "moved": self.moved.iter().map(|(id, p)| (id.clone(), json!(p.id()))).collect::<serde_json::Map<_, _>>(),
            "shut": self.shut,
            "away": self.away.iter().map(|p| p.id()).collect::<Vec<_>>(),
            "kept_out": self.kept_out.iter().map(|p| p.id()).collect::<Vec<_>>(),
        })
    }

    /// What reads of a snapshot; the rest is as it starts.
    fn restore(value: &Value) -> Self {
        let map = |key: &str| value[key].as_object().into_iter().flatten();
        let list = |key: &str| value[key].as_array().into_iter().flatten().filter_map(Value::as_str);
        let mut layout = Self {
            front: map("front").filter_map(|(p, id)| Some((Place::parse(p)?, id.as_str()?.to_owned()))).collect(),
            moved: map("moved").filter_map(|(id, p)| Some((id.clone(), Place::parse(p.as_str()?)?))).collect(),
            shut: list("shut").map(str::to_owned).collect(),
            away: list("away").filter_map(Place::parse).collect(),
            kept_out: list("kept_out").filter_map(Place::parse).collect(),
            ..Self::default()
        };
        for (place, size) in map("sizes") {
            if let Some(place) = Place::parse(place) {
                layout.resize(place, size.as_f64().map(|v| v as f32));
            }
        }
        for (id, sizes) in map("size_by_pane") {
            for (place, value) in sizes.as_object().into_iter().flatten() {
                if let Some(place) = Place::parse(place) {
                    if value.is_null() {
                        layout.size_by_pane.entry(id.clone()).or_default().insert(place, None);
                    } else if let Some(value) = points(value.as_f64().map(|n| n as f32)) {
                        layout.size_by_pane.entry(id.clone()).or_default().insert(place, Some(value));
                    }
                }
            }
        }
        layout
    }
}

pub const PANE_MIN: f32 = 80.0;

fn points(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && *v > 0.0).map(|v| v.round().max(PANE_MIN))
}

/// A pane of the page in front, as the last frame had it.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub id: &'static str,
    pub words: &'static str,
    pub place: Place,
    /// Where it starts; `None` for one that stays where it is.
    pub home: Option<Place>,
    /// It is not closed.
    pub open: bool,
    /// Its place is docked, not put away.
    pub docked: bool,
    /// Its content shows, at `x, y` and `w, h` big.
    pub rect: Option<[f32; 4]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panes {
    kept: BTreeMap<String, Layout>,
    /// A window nobody has arranged yet: the first document opened docks
    /// Problems under it.
    pub fresh: bool,
    /// Something asked for a pane at the left of Home, which shows for as
    /// long as Home is in front. A choice by hand is in the layout.
    glimpse: bool,
    /// The key of the page last drawn, and its panes.
    pub screen: &'static str,
    pub seen: Vec<Seen>,
    /// Pin commands from `shell.panel`, answered by the shell on its next frame.
    pub(crate) pins: Vec<(&'static str, bool)>,
    /// Every pane is at the window's edge until one is asked for, on every
    /// page. The shell's own, which an agent can turn over too.
    pub(crate) folded: bool,
}

impl Panes {
    /// The key of the page in front, as the last frame had it.
    pub fn key(&self) -> &'static str {
        if self.screen.is_empty() { PAGES } else { self.screen }
    }

    /// The left is folded in two places, Home and everywhere else, and a
    /// choice made in one holds there. Home starts folded and the rest
    /// open. Away on one page of the rest it is away on all of them, so
    /// that the side does not come and go between tabs.
    pub fn layout(&self, screen: &str) -> Layout {
        let mut layout = self.kept.get(screen).cloned().unwrap_or_default();
        layout.shut.retain(|id| !stays(id));
        let away = if screen == HOME {
            !self.glimpse && !layout.kept_out.contains(&Place::Left)
        } else {
            self.kept.get(WINDOW).is_some_and(|l| l.away.contains(&Place::Left))
        };
        if away {
            layout.away.insert(Place::Left);
        }
        layout
    }

    /// Put `place` away to the window's edge, by hand.
    pub fn put_away(&mut self, screen: &str, place: Place) {
        match (screen, place) {
            (HOME, Place::Left) => {
                self.glimpse = false;
                self.edit(HOME).kept_out.remove(&place);
            }
            (_, Place::Left) => {
                self.edit(WINDOW).away.insert(place);
            }
            _ => {
                self.edit(screen).away.insert(place);
            }
        }
    }

    /// Dock `place` again, by hand.
    pub fn take_out(&mut self, screen: &str, place: Place) {
        self.edit(screen).away.remove(&place);
        match (screen, place) {
            (HOME, Place::Left) => {
                self.edit(HOME).kept_out.insert(place);
            }
            (_, Place::Left) => {
                self.edit(WINDOW).away.remove(&place);
            }
            _ => {}
        }
    }

    /// Dock `place` because something asked for a pane there (a search, a
    /// link). At Home's left it is for this visit, and Home's own choice
    /// stays as it was made.
    pub fn bring(&mut self, screen: &str, place: Place) {
        if (screen, place) == (HOME, Place::Left) {
            self.edit(HOME).away.remove(&place);
            self.glimpse = true;
        } else {
            self.take_out(screen, place);
        }
    }

    /// [`Layout::show`] on `screen`, its place docked ([`Panes::bring`]).
    pub fn show(&mut self, screen: &str, id: &str, place: Place) {
        self.bring(screen, place);
        self.edit(screen).show(id, place);
    }

    /// The page drawn, and its panes.
    pub fn drew(&mut self, screen: &'static str, seen: Vec<Seen>) {
        self.glimpse &= screen == HOME;
        (self.screen, self.seen) = (screen, seen);
    }

    pub fn edit(&mut self, screen: &str) -> &mut Layout {
        self.kept.entry(screen.to_owned()).or_default()
    }

    /// A pane's saved size, where a saved null selects its own default.
    pub fn pane_size(&self, screen: &str, pane: &str, at: Place) -> Option<Option<f32>> {
        self.kept.get(screen)?.size_by_pane.get(pane)?.get(&at).copied()
    }

    /// Save a size for this pane, including a reset of the place's default.
    pub fn size_pane(&mut self, screen: &str, pane: &str, at: Place, to: Option<f32>) {
        self.fresh = false;
        self.edit(screen).size_by_pane.entry(pane.to_owned()).or_default().insert(at, points(to));
    }

    /// The window-wide height takes precedence when explicitly set.
    pub fn clear_foot_sizes(&mut self) {
        for layout in self.kept.values_mut() {
            layout.clear_sizes(Place::Foot);
        }
    }

    /// `screen` starts with the panes at `away` put away, for as long as
    /// nobody has arranged it.
    pub fn starts(&mut self, screen: &str, away: &[Place]) {
        if !self.kept.contains_key(screen) {
            self.edit(screen).away.extend(away);
        }
    }

    /// Whether the window's own pane `id` is closed.
    pub fn window_shut(&self, id: &str) -> bool {
        self.kept.get(WINDOW).is_some_and(|l| l.shut.contains(id))
    }

    /// Where the last frame drew pane `id`.
    pub fn rect(&self, id: &str) -> Option<[f32; 4]> {
        self.seen.iter().find(|p| p.id == id).and_then(|p| p.rect)
    }

    /// Every pane back where it starts.
    pub fn reset(&mut self) {
        self.kept.clear();
        self.glimpse = false;
        self.pins.clear();
        self.fresh = true;
    }

    /// Null while there is nothing to keep, so the next start is fresh too.
    /// What was chosen for Home is kept before any document is opened.
    pub fn snapshot(&self) -> Value {
        if self.fresh {
            let home = self.kept.get(HOME).filter(|l| !l.kept_out.is_empty());
            return home.map_or(Value::Null, |l| json!({ HOME: l.snapshot(), FRESH: true }));
        }
        let kept = self.kept.iter().filter(|(_, l)| **l != Layout::default());
        Value::Object(kept.map(|(key, l)| (key.clone(), l.snapshot())).collect())
    }

    /// What a snapshot kept.
    pub fn restore(value: &Value) -> Panes {
        let kept = value.as_object().into_iter().flatten().filter(|(key, _)| *key != FRESH).map(|(key, l)| (key.clone(), Layout::restore(l)));
        Panes { kept: kept.collect(), fresh: value[FRESH] == true, ..Panes::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_pane_is_in_front_and_going_home_forgets_the_move() {
        let mut layout = Layout::default();
        layout.shut.insert("links".into());
        layout.away.insert(Place::Right);
        layout.dock("links", Place::Right, Place::Below);
        assert_eq!(layout.moved.get("links"), Some(&Place::Right));
        assert_eq!(layout.front.get(&Place::Right).map(String::as_str), Some("links"));
        assert!(layout.shut.is_empty() && layout.away.is_empty(), "a pane that is moved shows");
        layout.dock("links", Place::Below, Place::Below);
        assert!(layout.moved.is_empty());
    }

    #[test]
    fn the_session_keeps_each_screens_own_and_a_bad_one_starts_as_new() {
        let mut panes = Panes::default();
        panes.edit("tag").resize(Place::Left, Some(301.4));
        panes.edit("tag").away.insert(Place::Below);
        panes.edit("world").front.insert(Place::Left, "level".into());
        // Looked at and left alone: nothing to keep.
        panes.edit("home");
        let kept = panes.snapshot();
        assert!(kept.get("home").is_none());
        let back = Panes::restore(&kept);
        assert_eq!(back.layout("tag"), panes.layout("tag"));
        assert_eq!(back.layout("tag").sizes.get(&Place::Left), Some(&301.0));
        assert_eq!(back.layout("world"), panes.layout("world"));
        let bad = Panes::restore(&json!({ "tag": { "sizes": "wide", "moved": { "links": "ceiling" } }, "world": { "shut": ["links"] } }));
        assert_eq!(bad.layout("tag"), Layout::default());
        assert!(bad.layout("world").shut.contains("links"));
        assert_eq!(Panes::restore(&Value::Null), Panes::default());
    }

    #[test]
    fn the_left_is_put_away_for_every_level_page_and_its_own_tabs_never_close() {
        let left = |panes: &Panes, page: &str| !panes.layout(page).away.contains(&Place::Left);
        let mut panes = Panes::default();
        panes.put_away("world", Place::Left);
        assert!(!left(&panes, "tag") && !left(&panes, PAGES), "away on one, away on all");
        panes.show("tag", LIBRARY, Place::Left);
        assert!(left(&panes, "world"));
        panes.put_away("world", Place::Right);
        assert!(!panes.layout("tag").away.contains(&Place::Right));
        for id in [LEVEL, LIBRARY, PACKAGE] {
            panes.edit("world").shut.insert(id.to_owned());
            assert!(panes.layout("world").shows(id, Place::Left), "{id}");
        }
    }

    #[test]
    fn home_starts_folded_and_a_choice_by_hand_holds_for_its_own_place() {
        let left = |panes: &Panes| [HOME, "world"].map(|page| !panes.layout(page).away.contains(&Place::Left));
        let mut panes = Panes::default();
        assert_eq!(left(&panes), [false, true], "folded on Home, open on a level");
        panes.take_out(HOME, Place::Left);
        assert_eq!(left(&panes), [true, true]);
        panes.put_away("world", Place::Left);
        assert_eq!(left(&panes), [true, false], "each has its own");
        let mut back = Panes::restore(&panes.snapshot());
        assert_eq!(left(&back), [true, false], "and the session keeps both");
        back.put_away(HOME, Place::Left);
        back.take_out("world", Place::Left);
        assert_eq!(left(&back), [false, true]);
        assert_eq!(left(&Panes::restore(&back.snapshot())), [false, true]);
        // Chosen before any document: kept, and the window is still new.
        let mut new = Panes { fresh: true, ..Panes::default() };
        assert_eq!(new.snapshot(), Value::Null);
        new.take_out(HOME, Place::Left);
        let new = Panes::restore(&new.snapshot());
        assert!(new.fresh && left(&new) == [true, true]);
        let mut reset = new;
        reset.reset();
        assert_eq!(left(&reset), [false, true]);
    }

    #[test]
    fn what_something_asks_for_on_home_shows_for_that_visit() {
        let away = |panes: &Panes| panes.layout(HOME).away.contains(&Place::Left);
        let mut panes = Panes::default();
        panes.drew(HOME, Vec::new());
        panes.show(HOME, LIBRARY, Place::Left);
        panes.drew(HOME, Vec::new());
        assert!(!away(&panes));
        assert!(panes.snapshot()[HOME]["kept_out"].as_array().is_none_or(Vec::is_empty), "no choice was made");
        panes.drew("world", Vec::new());
        assert!(away(&panes), "folded again on the way back");
        panes.show(HOME, LIBRARY, Place::Left);
        panes.put_away(HOME, Place::Left);
        assert!(away(&panes), "put away by hand it goes at once");
        // On a level the ask is the level's, as it was.
        panes.put_away("world", Place::Left);
        panes.show("world", LIBRARY, Place::Left);
        assert!(!panes.layout("world").away.contains(&Place::Left));
    }

    #[test]
    fn a_start_is_for_a_screen_nobody_has_arranged() {
        let mut panes = Panes::default();
        panes.starts("model-wrap", &[Place::Left]);
        assert!(panes.layout("model-wrap").away.contains(&Place::Left));
        // Docked by hand, it stays so.
        panes.edit("model-wrap").show("model", Place::Left);
        panes.starts("model-wrap", &[Place::Left]);
        assert!(panes.layout("model-wrap").away.is_empty());
        assert!(panes.layout("model").away.is_empty());
    }

    #[test]
    fn a_size_that_is_no_size_gives_the_usual_one() {
        let mut layout = Layout::default();
        layout.resize(Place::Foot, Some(220.0));
        layout.resize(Place::Foot, Some(f32::NAN));
        assert!(layout.sizes.is_empty());
    }
}
