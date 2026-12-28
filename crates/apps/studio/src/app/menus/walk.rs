//! Going through the menus in the picture as a player does
//! (docs/apps/studio/design/hud-ui.md, "Play"). A press on a screen of ours
//! is answered by the screen's own code; where one on a screen of the game's
//! goes is read from the flow (`app::ui_flow`), and where that has more than
//! one answer (an account in use, a cable that is out) it is asked. No game
//! runs: a screen that needs live data shows its sample.

use std::collections::VecDeque;

use super::moments::Moment;
use super::places::name_of;
use super::{View, WalkStep, states_of};
use crate::app::App;
use crate::app::audition::sound_named;
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::app::ui_flow::{Graph, To};

/// How long a step of a way is shown before the next, in seconds.
const HOLD: f32 = 0.7;

/// The sound of a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    Move,
    Go,
    Back,
    Refused,
}

/// The game's own number of a sound where its code says it
/// (`game_core::ui_back`, and the refusal of a locked row).
const BACK: usize = 4;
const REFUSED: usize = 2;

/// Which of `names`, the sounds the menus make in their order, `sound` is.
/// The numbers of the highlight's and of a press' are not known: theirs are
/// found by what they are called, and where nothing is called so there is no
/// sound.
fn sound_in(names: &[Option<String>], sound: Sound) -> Option<&str> {
    let named = |words: &[&str]| {
        names.iter().flatten().map(String::as_str).find(|name| {
            let leaf = name.rsplit('\\').next().unwrap_or(name).to_lowercase();
            words.iter().any(|w| leaf.contains(w))
        })
    };
    match sound {
        Sound::Move => named(&["cursor"]),
        Sound::Go => named(&["a_button", "select", "forward", "advanc", "choose"]),
        Sound::Back => names.get(BACK)?.as_deref(),
        Sound::Refused => names.get(REFUSED)?.as_deref(),
    }
}

/// Where the walk goes once the screen it is on is gone.
#[derive(Clone, Debug, PartialEq)]
struct Next {
    front: Front,
    /// The row lit there: it is come back to.
    back: Option<usize>,
}

#[derive(Default)]
pub struct Walk {
    pub on: bool,
    /// The screens it came by, and the row that was lit on each.
    came: Vec<(Front, usize)>,
    /// Which of the screen's stops is lit.
    pub lit: usize,
    /// What the last press did.
    pub said: String,
    /// Where the last press may go, to pick one of.
    pub ask: Vec<(String, Front)>,
    /// A way that is shown, a step after another.
    steps: VecDeque<WalkStep>,
    /// The button of the step that is shown is lit already.
    shown: bool,
    wait: f32,
    next: Option<Next>,
    /// What can be lit on a screen of the game's, by the picture it is of.
    stops: Option<(Front, u64, Vec<String>)>,
    sounds: Option<Vec<Option<String>>>,
}

impl Walk {
    /// Whether it goes on by itself: the next screen, or the next step.
    pub fn going(&self) -> bool {
        self.on && (self.next.is_some() || !self.steps.is_empty())
    }
}

/// What a press of ours did, as its code says it
/// (`game_core::ui_kit::page::ListEffect` and those beside it).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Did {
    Nothing,
    Moved,
    Opens(String),
    Closes,
    /// One of the game's screens opens.
    Game,
    /// It did something where it is.
    Acts,
}

fn did(effect: &str) -> Did {
    let effect = effect.trim();
    let quoted = || effect.split('"').nth(1).map(str::to_owned);
    match effect.split(['(', ' ', '{']).next().unwrap_or_default() {
        "" | "None" => Did::Nothing,
        "Focus" | "Redraw" => Did::Moved,
        "Open" => quoted().map_or(Did::Acts, Did::Opens),
        "Close" | "Cancel" => Did::Closes,
        "Retail" => Did::Game,
        _ => Did::Acts,
    }
}

/// Where a press of `press` on `front` goes, with row `row` lit: what each
/// way says, and where it leads. The links of the row are ahead of those that
/// name none.
fn ways(graph: &Graph, front: &Front, press: &str, row: Option<&str>) -> Vec<(String, To)> {
    let Some(n) = graph.find(front) else { return Vec::new() };
    let of = |row: Option<&str>| -> Vec<(String, To)> {
        let mut out: Vec<(String, To)> = Vec::new();
        for (_, link) in graph.out(n).filter(|(_, l)| {
            let at = l.row.as_deref().map(|id| id.split_once(':').map_or(id, |(row, _)| row));
            l.press == press && at == row
        }) {
            if out.iter().all(|(_, to)| *to != link.to) {
                out.push((link.words.clone(), link.to.clone()));
            }
        }
        out
    };
    let own = row.map(|row| of(Some(row))).unwrap_or_default();
    if own.is_empty() { of(None) } else { own }
}

/// The word the flow has for a press.
fn word(input: Input) -> &'static str {
    match input {
        Input::A => "A",
        Input::B | Input::Back => "B",
        Input::X => "X",
        Input::Y => "Y",
        Input::Start => "Start",
        Input::Up | Input::Down | Input::Left | Input::Right => "",
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Starts the walk where the page is, or ends it.
    pub(super) fn menus_play(&mut self, on: bool) -> Result<(), String> {
        if on && !self.menus_picked().is_some_and(|front| front.is_menu()) {
            return Err("Pick a menu first: a HUD has no presses".to_owned());
        }
        let sounds = self.menus.walk.sounds.take();
        self.menus.walk = Walk { on, sounds, ..Walk::default() };
        self.menus.play.rest();
        // It is gone through as large as there is room for.
        if on && self.menus_view() != View::Screens {
            return self.menus_go(View::Screens);
        }
        Ok(())
    }

    /// Shows the way through `steps`.
    pub(super) fn menus_walk(&mut self, steps: Vec<WalkStep>) {
        let Some(first) = steps.first() else { return };
        self.menus_pick(first.screen.clone());
        let sounds = self.menus.walk.sounds.take();
        self.menus.walk = Walk { on: true, steps: steps.into(), wait: HOLD, sounds, ..Walk::default() };
    }

    /// What can be lit on `front`, a screen of the game's: the rows of its
    /// list, or its buttons from the top down.
    fn menus_stops(&mut self, front: &Front) -> Vec<String> {
        let Some(rev) = self.ui_screens.shot().map(|s| s.rev) else { return Vec::new() };
        if let Some((of, at, stops)) = &self.menus.walk.stops
            && of == front
            && *at == rev
        {
            return stops.clone();
        }
        let mut stops = Vec::new();
        if let Some(view) = self.ui_screens.edit_view() {
            stops = view.widgets.iter().filter(|w| w.id.starts_with("row.0.")).map(|w| w.id.clone()).collect();
            if stops.is_empty() {
                let mut buttons: Vec<_> = view.widgets.iter().filter(|w| w.id.starts_with("button.")).map(|w| (w.pixels(), w.id.clone())).collect();
                buttons.sort_by_key(|([x, y, ..], _)| (*y, *x));
                stops = buttons.into_iter().map(|(_, id)| id).collect();
            }
        }
        self.menus.walk.stops = Some((front.clone(), rev, stops.clone()));
        stops
    }

    /// The row of the game's list that is lit now.
    pub(super) fn menus_lit(&mut self, front: &Front) -> Option<(usize, usize)> {
        if !self.menus.walk.on || !matches!(front, Front::Menu(_)) {
            return None;
        }
        let stops = self.menus_stops(front);
        stops.get(self.menus.walk.lit)?.strip_prefix("row.0.")?.parse().ok().map(|row| (0, row))
    }

    /// The button that is lit now, where the picture has nothing of its own
    /// to show it: its name, and its box in the picture.
    pub fn menus_lit_button(&mut self, front: &Front) -> Option<(String, [f32; 4])> {
        if !self.menus.walk.on || !matches!(front, Front::Menu(_)) {
            return None;
        }
        let id = self.menus_stops(front).get(self.menus.walk.lit).filter(|id| id.starts_with("button.")).cloned()?;
        let [x, y, w, h] = self.ui_screens.edit_widget(&id).ok()?.pixels().map(|v| v as f32);
        Some(("Lit".to_owned(), [x, y, x + w, y + h]))
    }

    /// A press of the pad on the screen the walk is on.
    pub(super) fn menus_press(&mut self, input: Input) -> Result<(), String> {
        if !self.menus.walk.on {
            self.menus_play(true)?;
        }
        let front = self.menus_picked().ok_or("Pick a menu first")?;
        // One on its way out takes no more.
        if self.menus.walk.next.is_some() {
            return Ok(());
        }
        self.menus.walk.ask.clear();
        self.menus.walk.steps.clear();
        // What was still coming in is there.
        self.menus.play.rest();
        match front {
            Front::Ours(_) => self.walk_ours(&front, input),
            _ => self.walk_game(&front, input),
        }
        Ok(())
    }

    fn walk_ours(&mut self, front: &Front, input: Input) {
        let effect = self.ui_screens.press(input).unwrap_or_default();
        let effect = effect.split_once(": ").map_or("", |(_, e)| e).to_owned();
        match did(&effect) {
            Did::Moved => self.walk_said(Sound::Move, "Another row is picked"),
            Did::Opens(name) if !states_of(&name).is_empty() => self.walk_go(Front::Ours(name)),
            Did::Opens(name) => self.walk_said(Sound::Go, &format!("It opens {name}, which has no picture here")),
            Did::Closes => self.walk_back(),
            Did::Game => self.walk_by(front, input, None),
            Did::Acts => self.walk_said(Sound::Go, "It does something in the game, and stays"),
            Did::Nothing if word(input).is_empty() => self.menus.walk.said.clear(),
            Did::Nothing => self.walk_said(Sound::Refused, "Nothing happens"),
        }
    }

    fn walk_game(&mut self, front: &Front, input: Input) {
        let stops = self.menus_stops(front);
        let step = match input {
            Input::Up => -1,
            Input::Down => 1,
            Input::Left | Input::Right => return self.menus.walk.said.clear(),
            _ => {
                let row = stops.get(self.menus.walk.lit).and_then(|id| id.strip_prefix("row.0.")).map(|n| format!("row.{n}"));
                return self.walk_by(front, input, row.as_deref());
            }
        };
        let to = self.menus.walk.lit.saturating_add_signed(step).min(stops.len().saturating_sub(1));
        if to == self.menus.walk.lit {
            return self.menus.walk.said.clear();
        }
        self.menus.walk.lit = to;
        self.walk_said(Sound::Move, "");
    }

    /// Goes where the flow says a press does.
    fn walk_by(&mut self, front: &Front, input: Input, row: Option<&str>) {
        let press = word(input);
        let graph = self.ui_screens.flow();
        let ways = ways(&graph, front, press, row);
        let mut to: Vec<(String, Front)> = Vec::new();
        for (words, goal) in &ways {
            if let To::Screen(n) = goal
                && let Some(front) = graph.screens[*n].front()
            {
                to.push((if words.is_empty() { name_of(&front) } else { words.clone() }, front));
            }
        }
        match to.len() {
            1 => self.walk_go(to.remove(0).1),
            0 => match ways.first() {
                Some((_, To::Stays)) => self.walk_said(Sound::Go, "It does something in the game, and stays"),
                Some((_, To::Back)) => self.walk_back(),
                Some((_, To::Screen(n))) => {
                    let why = graph.screens[*n].shut().unwrap_or("It leads into a level");
                    self.walk_said(Sound::Go, why);
                }
                Some((_, To::Missing(name))) => self.walk_said(Sound::Refused, &format!("It opens {name}, which isn't there")),
                Some((_, To::Unread)) => self.walk_said(Sound::Refused, "Where it goes is not known"),
                // Any screen without a B of its own goes back with it.
                None if press == "B" => self.walk_back(),
                None => self.walk_said(Sound::Refused, "Where it goes is not known"),
            },
            _ => {
                self.menus.walk.said = "It depends. Pick what happens".to_owned();
                self.menus.walk.ask = to;
            }
        }
    }

    fn walk_said(&mut self, sound: Sound, said: &str) {
        self.menus.walk.said = said.to_owned();
        self.walk_sound(sound);
    }

    /// Plays `sound` of the menus, where the map that is open has it. A press
    /// is as good without.
    fn walk_sound(&mut self, sound: Sound) {
        if self.menus.walk.sounds.as_ref().is_none_or(Vec::is_empty) {
            self.menus.walk.sounds = Some(self.ui_screens.sound_names());
        }
        let name = self.menus.walk.sounds.as_deref().and_then(|names| sound_in(names, sound)).map(str::to_owned);
        if let Some(id) = name.and_then(|name| sound_named(self.shown_tags(), &name)) {
            let _ = self.sound_play(id, 0, 0, 0);
        }
    }

    /// Leaves for `front`, one of the ways of the last press.
    pub(super) fn walk_go(&mut self, front: Front) {
        self.walk_said(Sound::Go, "");
        self.menus.walk.ask.clear();
        if let Some(now) = self.menus_picked() {
            self.menus.walk.came.push((now, self.menus.walk.lit));
        }
        self.walk_leave(Next { front, back: None }, Moment::Press);
    }

    fn walk_back(&mut self) {
        let Some((front, lit)) = self.menus.walk.came.pop() else {
            return self.walk_said(Sound::Refused, "There is no screen before this one");
        };
        self.walk_said(Sound::Back, "");
        self.walk_leave(Next { front, back: Some(lit) }, Moment::Close);
    }

    /// The screen goes as `moment` has it, a screen of ours as it closes.
    fn walk_leave(&mut self, next: Next, moment: Moment) {
        let ours = matches!(self.menus_picked(), Some(Front::Ours(_)));
        self.menus.walk.next = Some(next);
        self.menus.play.start(if ours { Moment::Close } else { moment });
    }

    fn walk_arrive(&mut self, next: Next) {
        self.menus_pick(next.front.clone());
        let back = next.back.is_some();
        self.menus.walk.lit = next.back.unwrap_or(0);
        self.menus.walk.said = name_of(&next.front);
        let ours = matches!(next.front, Front::Ours(_));
        self.menus.play.start(if back && !ours { Moment::Back } else { Moment::Open });
    }

    /// The walk goes on by `dt` seconds: the screen that was left for is
    /// there, or the next step of a way is shown.
    pub(super) fn menus_walk_on(&mut self, dt: f32) {
        if !self.menus.walk.on || self.menus.play.on {
            return;
        }
        if let Some(next) = self.menus.walk.next.take() {
            return self.walk_arrive(next);
        }
        let Some(step) = self.menus.walk.steps.front().cloned() else { return };
        self.menus.walk.wait -= dt;
        if self.menus.walk.wait > 0.0 {
            return;
        }
        self.menus.walk.wait = HOLD;
        let Some(press) = step.press else {
            self.menus.walk.steps.clear();
            self.menus.walk.said = "That is the way".to_owned();
            return;
        };
        if !self.menus.walk.shown {
            self.menus.walk.shown = true;
            let row = press.strip_prefix("row.").and_then(|n| n.parse::<usize>().ok());
            let stop = row.and_then(|row| self.menus_stops(&step.screen).iter().position(|id| *id == format!("row.0.{row}")));
            if let Some(stop) = stop.filter(|stop| *stop != self.menus.walk.lit) {
                self.menus.walk.lit = stop;
                self.walk_sound(Sound::Move);
            }
            self.menus.walk.said = match press.as_str() {
                "event" => "It goes on by itself".to_owned(),
                _ if row.is_some() => "Press A".to_owned(),
                "A" | "B" | "X" | "Y" | "Start" => format!("Press {press}"),
                id => format!("Press A on {id}"),
            };
            return;
        }
        self.menus.walk.shown = false;
        self.menus.walk.steps.pop_front();
        if let Some(next) = self.menus.walk.steps.front().map(|s| s.screen.clone()) {
            if press == "B" && self.menus.walk.came.last().is_some_and(|(front, _)| *front == next) {
                self.walk_back();
            } else {
                self.walk_go(next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_press_of_ours_did_is_read_from_its_words() {
        assert_eq!(did("None"), Did::Nothing);
        assert_eq!(did(""), Did::Nothing);
        assert_eq!(did("Focus(3)"), Did::Moved);
        assert_eq!(did("Open(\"clankers\")"), Did::Opens("clankers".into()));
        assert_eq!(did("Open { card: 1, screen: Some(\"mods\") }"), Did::Opens("mods".into()));
        assert_eq!(did("Open { card: 1, screen: None }"), Did::Acts);
        assert_eq!(did("Close"), Did::Closes);
        assert_eq!(did("Close { signed_up: false }"), Did::Closes);
        assert_eq!(did("Cancel"), Did::Closes);
        assert_eq!(did("Retail(\"settings\")"), Did::Game);
        assert_eq!(did("Stepped(\"sound on\")"), Did::Acts);
    }

    #[test]
    fn a_sound_is_found_by_the_number_the_game_has_or_by_its_name() {
        let names: Vec<Option<String>> = ["a\\cursor1", "a\\a_button", "a\\fail", "x", "a\\b_button"].map(|n| Some(n.to_owned())).into();
        assert_eq!(sound_in(&names, Sound::Move), Some("a\\cursor1"));
        assert_eq!(sound_in(&names, Sound::Go), Some("a\\a_button"));
        assert_eq!(sound_in(&names, Sound::Back), Some("a\\b_button"));
        assert_eq!(sound_in(&names, Sound::Refused), Some("a\\fail"));
        assert_eq!(sound_in(&[], Sound::Back), None);
    }

    #[test]
    fn the_way_of_a_row_is_ahead_of_the_screens_own() {
        let graph = Graph::of(&std::collections::BTreeMap::new());
        let main = Front::Menu(crate::app::ui_screens::menu::MAIN_MENU_TAG.to_owned());
        let settings = ways(&graph, &main, "A", Some("row.4"));
        assert_eq!(settings.len(), 1);
        assert!(matches!(&settings[0].1, To::Screen(n) if graph.screens[*n].id == "game:19"));
        let live = ways(&graph, &main, "A", Some("row.1"));
        let destinations: Vec<&str> = live.iter().map(|(_, to)| match to {
            To::Screen(n) => graph.screens[*n].id.as_str(),
            other => panic!("unexpected Xbox Live destination: {other:?}"),
        }).collect();
        assert_eq!(destinations, ["game:30", "game:20", "game:7"]);
        let friends = [("Friends".to_owned(), To::Screen(graph.at("game:26").unwrap()))];
        assert_eq!(ways(&graph, &main, "Y", None), friends);
        assert_eq!(ways(&graph, &main, "Y", Some("row.4")), friends);
        assert!(ways(&graph, &main, "X", None).is_empty());
    }
}
