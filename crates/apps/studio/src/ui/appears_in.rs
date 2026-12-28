//! **Appears in**: the kinds of game a placed thing is there for, as Level's
//! Properties and a Forge variant's both show it
//! (docs/apps/studio/design/world.md, "Select"). A row is a kind, and
//! under it are the game types that play with that kind's weapons and
//! vehicles (`App::game_types_by_kind`), each of which opens on a press.
//!
//! A placed item's four slots cannot say every set. A choice they cannot
//! hold is kept here as a [`Draft`], with why under it, until it is one
//! they can or the selection moves on.

use dear_imgui_rs::Ui;
use forge_doc::games::{self, GameSet};

use crate::app::game_setup::game_content::Listed;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::DIFFER;
use crate::ui::kit::form::Property;
use crate::ui::kit::layout::{self, Column, Pad};
use crate::ui::kit::row::{Row, row_inset};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};

/// A row: a kind of game, by the engines a tick on it means.
struct Kind {
    name: &'static str,
    engines: &'static [i32],
    does: &'static str,
}

const DOES: &str = "Whether it is there in these games";
const SLAYER: Kind = Kind {
    name: "Slayer",
    engines: &[2],
    does: "Whether it is there in these games. Party games and Firefight go by Slayer, unless their script says which game it uses",
};
const ODDBALL: Kind = Kind { name: "Oddball", engines: &[3], does: DOES };
const KING: Kind = Kind { name: "King of the Hill", engines: &[4], does: DOES };
const JUGGERNAUT: Kind = Kind { name: "Juggernaut", engines: &[7], does: DOES };
const TERRITORIES: Kind = Kind { name: "Territories", engines: &[8], does: DOES };

/// What the thing is, which is how its games are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thing {
    /// A weapon or vehicle that comes back: four slots, where Capture the
    /// Flag and Assault are one.
    Item,
    /// Scenery, a crate or a machine of a Forge variant: any set.
    Object,
}

impl Thing {
    fn kinds(self) -> &'static [Kind] {
        const FLAGS: &str = "Whether it is there in these games. The two share one place in the level's file";
        match self {
            Self::Item => &[
                SLAYER,
                Kind { name: "Capture the Flag and Assault", engines: &[1, 9], does: FLAGS },
                ODDBALL,
                KING,
                JUGGERNAUT,
                TERRITORIES,
            ],
            Self::Object => &[
                SLAYER,
                Kind { name: "Capture the Flag", engines: &[1], does: DOES },
                Kind { name: "Assault", engines: &[9], does: DOES },
                ODDBALL,
                KING,
                JUGGERNAUT,
                TERRITORIES,
            ],
        }
    }

    /// Whether the thing can be kept with these games.
    fn holds(self, set: GameSet) -> bool {
        !set.is_empty() && (self == Self::Object || games::encode(set).is_ok())
    }
}

impl Kind {
    fn on(&self, set: GameSet) -> bool {
        self.engines.iter().any(|e| set.has(*e))
    }

    /// `set` with this kind the other way.
    fn turned(&self, set: GameSet) -> GameSet {
        let mut engines = set.engines();
        if self.on(set) {
            engines.retain(|e| !self.engines.contains(e));
        } else {
            engines.extend(self.engines);
        }
        GameSet::of(&engines)
    }
}

/// A choice on show that is not what the thing has.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    /// What is selected, and the games it had when the choice began.
    of: (u64, GameSet, bool),
    set: GameSet,
}

/// The page's own state for the band.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Draft(Option<Held>);

/// What a press in the band asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    /// Keep the selection with these games.
    Set(GameSet),
    /// Open this page: a game type's, or the list of them all.
    Open(String),
}

/// The band over one selection.
#[derive(Clone, Copy)]
pub(crate) struct AppearsIn<'a> {
    /// Its rows' ids start with this: `<id>-2` is Slayer's.
    pub id: &'a str,
    pub thing: Thing,
    /// Names the selection, so a choice begun on another is dropped.
    pub selection: u64,
    /// The first one's games.
    pub set: GameSet,
    /// Whether another of the selection has other games.
    pub differ: bool,
    pub games: &'a [Listed],
}

/// The names under a row before the rest are a count.
const NAMES: usize = 3;

impl AppearsIn<'_> {
    /// The words beside the band's name: what it has, not what is chosen
    /// and cannot be kept yet.
    pub(crate) fn note(&self) -> String {
        let kinds = self.thing.kinds();
        let on = kinds.iter().filter(|k| k.on(self.set)).count();
        match kinds.len() - on {
            _ if self.differ => DIFFER.to_owned(),
            0 => "every game".to_owned(),
            1 => "all but 1".to_owned(),
            _ => format!("{on} of {}", kinds.len()),
        }
    }

    pub(crate) fn body(&self, ui: &Ui, draft: &mut Draft) -> Option<Ask> {
        let of = (self.selection, self.set, self.differ);
        draft.0 = draft.0.filter(|held| held.of == of);
        let every = !self.differ && self.set == GameSet::ALL;
        let only = draft.0.is_some() || !(every || self.differ);
        let mut ask = None;
        match self.which(ui, if only { 1 } else if every { 0 } else { usize::MAX }) {
            Some(0) => {
                draft.0 = None;
                ask = (!every).then_some(Ask::Set(GameSet::ALL));
            }
            // Nothing is kept until a tick changes.
            Some(_) if !only => draft.0 = Some(Held { of, set: self.set }),
            _ => {}
        }
        if !only {
            return ask;
        }
        let set = draft.0.map_or(self.set, |held| held.set);
        let kinds = self.thing.kinds();
        let last = kinds.iter().filter(|k| k.on(set)).count() == 1;
        layout::column(ui, |column| {
            for kind in kinds {
                let on = kind.on(set);
                let id = format!("{}-{}", self.id, kind.engines[0]);
                let row = Row::new(&id, kind.name).list().tick(on).does(kind.does).off((on && last).then_some("Keep at least one kind of game"));
                if column.put(|w| row.show_width(ui, w)).clicked {
                    let next = kind.turned(set);
                    let same = !self.differ && next == self.set;
                    if !same && self.thing.holds(next) {
                        draft.0 = None;
                        ask = Some(Ask::Set(next));
                    } else {
                        draft.0 = (!same || every).then_some(Held { of, set: next });
                    }
                }
                if let Some(page) = self.names(ui, column, kind) {
                    ask = Some(Ask::Open(page));
                }
            }
            column.put(|w| {
                let id = format!("{}-party", self.id);
                let why = "Party games use the kind named by their rules";
                Row::new(&id, "Party games").list().does(why).off(Some(why)).show_width(ui, w);
            });
            column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                inner.put(|_| {
                    use crate::ui::kit::words;
                    words::wrapped(ui, "Each row is a kind of game. Your game types appear under the kind their rules name.");
                    words::wrapped(ui, "Press a name to open that game type.");
                });
            });
            if let Some((level, why)) = self.unsaved(draft.0) {
                column.inset(Pad::sides(space::EDGE, space::ICON), |inner| inner.put(|w| feedback::explain(ui, level, why, w)));
            }
        });
        ask
    }

    /// Every game or Only these; the one pressed.
    fn which(&self, ui: &Ui, on: usize) -> Option<usize> {
        let [row, switch, every, only] = ["in", "which", "every", "only"].map(|part| format!("{}-{part}", self.id));
        let words = [
            ("Every game", "It is there whatever is played"),
            ("Only these", "Pick the kinds of game it is there in"),
        ];
        let mut picked = None;
        Property { id: &row, tip: Tip::new("In", "The games it is there in"), fixed: true, ..Default::default() }.show(ui, |w, _| {
            let narrow = tabs::switch_width(ui, &words) > w;
            picked = tabs::named_choices(ui, &switch, &[every.as_str(), only.as_str()], &words, &[], on, narrow.then_some(w));
        });
        picked
    }

    /// The game types of a kind, under its name; the page of one pressed.
    fn names(&self, ui: &Ui, column: &mut Column<'_>, kind: &Kind) -> Option<String> {
        let of: Vec<&Listed> = self.games.iter().filter(|g| kind.engines.contains(&g.engine)).collect();
        // One more is named rather than counted.
        let named = if of.len() <= NAMES + 1 { of.len() } else { NAMES };
        let rest = format!("{} more", of.len() - named);
        let mut links: Vec<(&str, String, String)> =
            of[..named].iter().map(|g| (g.title.as_str(), format!("Opens this game type. {}", g.source), g.page.clone())).collect();
        if named < of.len() {
            links.push((rest.as_str(), "Opens the list of every game type".to_owned(), "game-content".to_owned()));
        }
        if links.is_empty() {
            return None;
        }
        let ids: Vec<String> = (0..links.len()).map(|n| format!("{}-{}-name-{n}", self.id, kind.engines[0])).collect();
        let buttons: Vec<Button<'_>> = links.iter().zip(&ids).map(|((words, does, _), id)| Button::new(id, words, does).tone(Tone::Link)).collect();
        let sizes: Vec<[f32; 2]> = buttons.iter().map(|b| [b.natural(ui), size::button()]).collect();
        let mut pressed = None;
        // Under the row's name, past its tick.
        let left = 2.0 * row_inset() + size::ICON;
        column.inset(Pad { left, top: 0.0, right: space::EDGE, bottom: space::ICON }, |inner| {
            inner.put(|w| {
                layout::flow(ui, w, [space::WORD, 0.0], &sizes, |n, cell| {
                    if buttons[n].width(cell.width()).show(ui) {
                        pressed = Some(n);
                    }
                });
            });
        });
        pressed.map(|n| links[n].2.clone())
    }

    /// Why what is ticked is not what it has, and what would make it so.
    fn unsaved(&self, held: Option<Held>) -> Option<(Level, &'static str)> {
        let set = held?.set;
        Some(if self.thing.holds(set) {
            (Level::Info, if self.differ { "Nothing has changed yet. A tick gives them all the same games." } else { "Untick the games it should stay out of." })
        } else {
            // Six rows, and one slot each: the only set there is no way to
            // write is five of them with Capture the Flag and Assault on.
            (Level::Warning, "Not saved yet. The level's file has room for four kinds of game, or for all but Capture the Flag and Assault. Untick one more.")
        })
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn listed(engine: i32, title: &str) -> Listed {
        Listed { engine, title: title.into(), source: "Package mine".into(), page: format!("game-type:{title}") }
    }

    /// The band over one thing, which keeps what is asked of it.
    struct Page {
        h: Headless,
        thing: Thing,
        set: GameSet,
        differ: bool,
        selection: u64,
        games: Vec<Listed>,
        draft: Draft,
        asks: Vec<Ask>,
    }

    impl Page {
        fn new(thing: Thing, set: GameSet) -> Self {
            let h = Headless::new([480.0, 720.0], 1.0).unwrap();
            let mut page = Self { h, thing, set, differ: false, selection: 1, games: Vec::new(), draft: Draft::default(), asks: Vec::new() };
            page.frame();
            page
        }

        fn band<'a>(&self, games: &'a [Listed]) -> AppearsIn<'a> {
            AppearsIn { id: "games", thing: self.thing, selection: self.selection, set: self.set, differ: self.differ, games }
        }

        fn frame(&mut self) {
            let games = self.games.clone();
            let band = self.band(&games);
            let (mut draft, mut ask) = (self.draft, None);
            self.h
                .draw(|ui| {
                    ui.window("Appears in")
                        .position([20.0, 20.0], dear_imgui_rs::Condition::Always)
                        .size([360.0, 660.0], dear_imgui_rs::Condition::Always)
                        .build(|| ask = band.body(ui, &mut draft));
                })
                .unwrap();
            self.draft = draft;
            if let Some(Ask::Set(set)) = &ask {
                (self.set, self.differ) = (*set, false);
            }
            self.asks.extend(ask);
        }

        fn press(&mut self, id: &str) {
            let (_, at) = self.h.scene.find(id).unwrap();
            for down in [false, true, false] {
                self.h.mouse(at, down);
                self.frame();
            }
            self.frame();
        }

        fn has(&self, id: &str) -> bool {
            self.h.scene.find(id).is_ok()
        }

        fn note(&self) -> String {
            self.band(&[]).note()
        }
    }

    #[test]
    fn only_these_from_every_game_waits_for_a_set_the_file_can_hold() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut page = Page::new(Thing::Item, GameSet::ALL);
        assert_eq!(page.note(), "every game");
        assert!(!page.has("##games-2"), "every game needs no list");
        page.press("##games-only");
        for row in ["##games-2", "##games-1", "##games-3", "##games-4", "##games-7", "##games-8"] {
            assert!(page.has(row), "{row}");
        }
        assert!(!page.has("##games-9"), "Assault shares Capture the Flag's row");
        assert!(page.asks.is_empty(), "nothing is written by looking");

        // All but Juggernaut is five kinds, which four slots do not hold.
        page.press("##games-7");
        assert!(page.asks.is_empty() && page.draft.0.is_some());
        assert_eq!(page.note(), "every game", "the band says what the item has");
        let held = page.band(&[]).unsaved(page.draft.0).unwrap();
        assert!(held.0 == Level::Warning && held.1.starts_with("Not saved yet."), "{held:?}");

        page.press("##games-8");
        assert_eq!(page.asks, [Ask::Set(GameSet::of(&[1, 2, 3, 4, 9]))]);
        assert!(page.draft.0.is_none());
        assert_eq!(page.note(), "4 of 6");
        assert!(page.has("##games-2"), "the list stays");

        page.press("##games-every");
        assert_eq!(page.asks.last(), Some(&Ask::Set(GameSet::ALL)));
        assert!(!page.has("##games-2"));
    }

    #[test]
    fn all_but_the_flag_games_is_kept_in_one_press() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut page = Page::new(Thing::Item, GameSet::ALL);
        page.press("##games-only");
        page.press("##games-1");
        assert_eq!(page.asks, [Ask::Set(GameSet::of(&[2, 3, 4, 7, 8]))]);
        assert_eq!(page.note(), "all but 1");
    }

    #[test]
    fn the_last_kind_stays_on_and_a_choice_goes_with_its_selection() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut page = Page::new(Thing::Item, GameSet::of(&[2]));
        assert_eq!(page.note(), "1 of 6");
        page.press("##games-2");
        assert!(page.asks.is_empty());

        page.set = GameSet::ALL;
        page.press("##games-only");
        page.press("##games-7");
        assert!(page.draft.0.is_some());
        page.selection = 2;
        page.frame();
        assert!(page.draft.0.is_none() && !page.has("##games-2"), "another item has its own games");
    }

    #[test]
    fn several_that_differ_say_so_and_a_tick_goes_to_them_all() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut page = Page::new(Thing::Item, GameSet::of(&[2]));
        page.differ = true;
        page.frame();
        assert_eq!(page.note(), DIFFER);
        assert!(!page.has("##games-2"), "neither answer is all of theirs");
        page.press("##games-only");
        assert!(page.asks.is_empty());
        page.press("##games-3");
        assert_eq!(page.asks, [Ask::Set(GameSet::of(&[2, 3]))]);
    }

    #[test]
    fn an_object_takes_any_games() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut page = Page::new(Thing::Object, GameSet::ALL);
        page.press("##games-only");
        page.press("##games-9");
        assert_eq!(page.asks, [Ask::Set(GameSet::of(&[1, 2, 3, 4, 7, 8]))]);
        assert_eq!(page.note(), "all but 1");
    }

    #[test]
    fn game_types_are_under_their_kind_and_open_on_a_press() {
        let _context = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut page = Page::new(Thing::Item, GameSet::of(&[2, 7]));
        page.games = vec![listed(9, "Bomb Run"), listed(7, "Clint Eastwood")];
        page.games.extend(["One", "Two", "Three", "Four", "Five"].map(|title| listed(2, title)));
        page.frame();
        assert!(page.has("Bomb Run###games-1-name-0"), "Assault's are with Capture the Flag's");
        assert!(page.has("Three###games-2-name-2") && page.has("2 more###games-2-name-3"));
        assert!(!page.has("Four###games-2-name-3") && !page.has("##games-3-name-0"));
        assert!(crate::probe::says("Appears in", "Press a name to open that game type."));
        page.press("###games-party");
        assert!(page.asks.is_empty(), "Party games do not have a separate tick");
        page.press("Clint Eastwood###games-7-name-0");
        page.press("2 more###games-2-name-3");
        assert_eq!(page.asks, [Ask::Open("game-type:Clint Eastwood".into()), Ask::Open("game-content".into())]);
        assert_eq!(page.set, GameSet::of(&[2, 7]), "a name is no tick");
    }
}
