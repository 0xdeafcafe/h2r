//! What it is all drawn at: a HUD's shield, rounds and grenades, by hand or
//! from the player in the paired game, and the states, samples and presses
//! of a menu. Nothing here is saved.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{StyleVar, Ui};
use hud_edit::state::{Grenade, Source};
use hud_edit::{Hud, HudState};
use serde_json::{Value as Json, json};

use super::Facts;
use super::values::{conditions, read_name};
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::app::App;
use crate::app::{Action, Pick};
use crate::ui::kit::bar;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::flags::{Flag, flags};
use crate::ui::kit::field::{Change, Combo, Number};
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::tabs;
use crate::ui::screens::parts::{leaf, opens, words_in};
use crate::ui::shell::Cx;

/// The presses of a pad, two to a row.
const PAD: [[(Input, &str, &str); 2]; 5] = [
    [(Input::Up, "Up", "Presses up on the pad"), (Input::Down, "Down", "Presses down on the pad")],
    [(Input::Left, "Left", "Presses left on the pad"), (Input::Right, "Right", "Presses right on the pad")],
    [(Input::A, "A", "Picks what is lit"), (Input::B, "B", "Goes back")],
    [(Input::X, "X", "Presses X"), (Input::Y, "Y", "Presses Y")],
    [(Input::Back, "Back", "Presses Back"), (Input::Start, "Start", "Presses Start")],
];

const GRENADES: [(&str, &str); 2] = [("Frag", "Frag grenades are in the hand"), ("Plasma", "Plasma grenades are in the hand")];

#[derive(Default)]
pub(super) struct State {
    labels: Option<(u64, Vec<String>)>,
    /// The shield and the health go with the player's.
    follows: bool,
    /// The state the game's HUD is held at.
    held: Option<HudState>,
    /// The bands that are open, by their words. All start folded.
    open: BTreeMap<&'static str, bool>,
}

/// The conditions of the state's word `n` a person sets: the others follow
/// what the state has already.
fn by_hand(n: usize) -> Vec<Flag<'static>> {
    conditions(n).into_iter().filter(|c| c.name.is_empty()).map(|c| Flag { does: "The pieces that wait for it show while it is so. What it is in the game is not known", ..c }).collect()
}

/// The values the pieces of `hud` read, each once, but for the one that is
/// always nothing.
fn read_by(hud: &Hud) -> Vec<u8> {
    let all: BTreeSet<u8> = hud.widgets.iter().flat_map(|w| w.inputs()).filter(|n| *n != 0).collect();
    all.into_iter().collect()
}

/// The state as the game takes it, by the names of its inputs.
fn inputs(state: &HudState) -> Json {
    json!({
        "shield": state.shield,
        "body": state.body,
        "frags": state.frags,
        "plasmas": state.plasmas,
        "heat": state.heat,
        "battery": state.battery,
        "rounds": f32::from(state.rounds_loaded) / f32::from(state.magazine.max(1)),
    })
}

/// The state with the shield and the health of the player in the game.
fn of_player(app: &App, state: &HudState) -> Option<HudState> {
    let [shield, body] = app.hud_vitals()?;
    let whole = |v: f32| (v.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
    Some(HudState { shield: whole(shield), body: whole(body), ..state.clone() })
}

/// A number of the state in a row of its own.
struct Row<'a> {
    id: &'a str,
    name: &'a str,
    does: &'a str,
    /// Only a fraction of a whole gets a bar. A spare count has no denominator.
    whole: Option<f32>,
    most: f32,
    unit: &'a str,
}

impl Row<'_> {
    fn show(&self, ui: &Ui, value: &mut f32) {
        let tip = Tip::new(self.name, self.does);
        let row = Property { id: self.id, tip, fixed: true, ..Property::default() };
        row.show(ui, |w, _| {
            let field = Number::new(self.id, tip, w).step(1.0, 0).ends([0.0, self.most]).unit(self.unit);
            field.show_meter(ui, value, self.whole.map(|whole| [0.0, whole]));
        });
    }
}

fn percent(ui: &Ui, id: &str, name: &str, does: &str, value: &mut f32) {
    let mut v = *value * 100.0;
    let was = v;
    Row { id, name, does, whole: Some(100.0), most: 100.0, unit: "%" }.show(ui, &mut v);
    if v != was {
        *value = (v / 100.0).clamp(0.0, 1.0);
    }
}

fn count(ui: &Ui, id: &str, name: &str, does: &str, most: u16, value: &mut u16) {
    let mut v = f32::from(*value);
    Row { id, name, does, whole: None, most: f32::from(most), unit: "" }.show(ui, &mut v);
    *value = v.round() as u16;
}

/// Keep the checks and actions together, even when the pane is narrow
/// enough that the last one has to go on a line of its own.
fn controls(ui: &Ui, draw: impl FnOnce(&mut bar::ActionGroup<'_>)) {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
            inner.put(|_| bar::action_group_spaced(ui, space::TAB, draw));
        });
    });
}

fn check(row: &mut bar::ActionGroup<'_>, id: &str, name: &str, does: &str, on: &mut bool, off: Option<&str>) {
    let width = (size::CHECK + space::tab() + row.ui().calc_text_size(name)[0]).ceil();
    row.item(width, |ui| button::check(ui, id, &Tip::new(name, does), on, false, off));
}

fn tick(ui: &Ui, id: &str, name: &str, does: &str, on: &mut bool, off: Option<&str>) {
    let tip = Tip::new(name, does);
    Property { id, tip, fixed: true, off, ..Property::default() }.tick(ui, on);
}

impl State {
    /// What goes with the game, once a frame whether the pane shows or not.
    pub(super) fn follow(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        let paired = cx.studio.hud_paired();
        self.follows &= paired;
        if !paired {
            self.held = None;
        }
        if !matches!(front, Front::Hud(_)) {
            return;
        }
        let now = cx.app.hud.state.clone();
        if self.follows
            && let Some(to) = of_player(cx.app, &now)
            && to != now
        {
            cx.actions.push(Action::HudState(Box::new(to)));
        }
        if self.held.as_ref().is_some_and(|held| *held != now)
            && let Ok(send) = cx.studio.hud_sender()
        {
            send(Some(inputs(&now)));
            self.held = Some(now);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##hud-state", |column| column.put(|_| {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            match &f.front {
                Front::Hud(_) => self.hud(cx),
                Front::Package(name) => super::package::state(cx, name),
                _ => menu(cx, &mut self.labels),
            }
        }));
    }

    fn hud(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        self.game(cx);
        let now = cx.app.hud.state.clone();
        let mut to = now.clone();
        percent(ui, "state-shield", "Shield", "How full the shield is", &mut to.shield);
        percent(ui, "state-health", "Health", "How much health is left", &mut to.body);
        let mut rounds = f32::from(to.rounds_loaded);
        let whole = (to.magazine > 0).then_some(f32::from(to.magazine));
        Row { id: "state-rounds", name: "Rounds", does: "Set by hand, even while following the player", whole, most: 999.0, unit: "" }.show(ui, &mut rounds);
        to.rounds_loaded = rounds.round() as u16;
        count(ui, "state-holds", "Of", "How many rounds the weapon holds", 999, &mut to.magazine);
        count(ui, "state-spare", "Spare", "How many rounds are carried beside it", 999, &mut to.rounds_reserve);
        percent(ui, "state-heat", "Heat", "How hot the weapon is", &mut to.heat);
        percent(ui, "state-battery", "Battery", "How much charge is left in the weapon", &mut to.battery);
        let tip = Tip::new("Grenades", "Which grenades are in the hand");
        Property { id: "state-grenade", tip, fixed: true, ..Property::default() }.show(ui, |_, _| {
            if let Some(n) = tabs::switch(ui, "state-grenade", &GRENADES, usize::from(to.grenade == Grenade::Plasma)) {
                to.grenade = if n == 1 { Grenade::Plasma } else { Grenade::Frag };
            }
        });
        let (mut frags, mut plasmas) = (u16::from(to.frags), u16::from(to.plasmas));
        count(ui, "state-frags", "Frag", "How many frag grenades are carried", 9, &mut frags);
        count(ui, "state-plasmas", "Plasma", "How many plasma grenades are carried", 9, &mut plasmas);
        (to.frags, to.plasmas) = (frags as u8, plasmas as u8);
        controls(ui, |row| {
            check(row, "state-sight", "Sight", "Look through the weapon's sight", &mut to.zoomed, None);
            check(row, "state-gate", "As the game", "Show only the pieces visible in this state", &mut to.gate, None);
        });
        let with = cx.app.hud.session.as_ref().map_or(0, |session| session.with.len());
        let count = if with > 0 { with.to_string() } else { String::new() };
        if self.band(ui, "Drawn with it", &count) {
            beside(cx);
        }
        if to.gate && self.band(ui, "Conditions", "") {
            for (n, word) in to.words.iter_mut().enumerate() {
                let (id, name) = (format!("state-word-{n}"), format!("Set {}", ["A", "B", "C", "D"][n]));
                let tip = Tip::new(&name, "What else is so in the game, which decides the pieces that show");
                let mut v = u32::from(*word);
                Property { id: &id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                    if flags(ui, &id, &mut v, None, &by_hand(n), w, None, None) {
                        *word = v as u16;
                    }
                });
            }
        }
        if self.band(ui, "What the pieces read", "") {
            values(cx, &mut to);
        }
        if to != now {
            // What is set by hand stays: the player's would take it back.
            self.follows &= to.shield == now.shield && to.body == now.body;
            cx.actions.push(Action::HudState(Box::new(to)));
        }
    }

    fn band(&mut self, ui: &Ui, words: &'static str, count: &str) -> bool {
        opens(ui, &format!("state-band-{words}"), words, count, self.open.entry(words).or_default())
    }

    /// Between the state and the paired game's.
    fn game(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let player = of_player(cx.app, &cx.app.hud.state);
        let sender = cx.studio.hud_sender();
        let hold = sender.as_ref().err().map(String::as_str);
        let none = match (cx.studio.hud_paired(), &player) {
            (false, _) => hold.or(Some("No game is paired")),
            (true, None) => Some("Nobody is playing in the game"),
            _ => None,
        };
        controls(ui, |row| {
            if row.show(Button::new("state-take", "From the game", "Copy the player's shield and health once").off(none))
                && let Some(to) = player
            {
                cx.actions.push(Action::HudState(Box::new(to)));
            }
            check(row, "state-follow", "Follow", "Keep shield and health in step with the player. Set rounds by hand", &mut self.follows, none);
            let (words, does) = if self.held.is_some() {
                ("Release", "Show the player's own values on the game's HUD again")
            } else {
                ("Hold in game", "Send preview values to the game's HUD until released. The player stays unchanged")
            };
            if row.show(Button::new("state-hold", words, does).off(hold))
                && let Ok(send) = &sender
            {
                self.held = if self.held.is_some() { None } else { Some(cx.app.hud.state.clone()) };
                send(self.held.as_ref().map(inputs));
            }
        });
    }
}

/// The values the HUD's pieces read, as the state gives them. One set here
/// stays until its mark is pressed.
fn values(cx: &mut Cx<'_, '_>, to: &mut HudState) {
    let ui = cx.ui;
    let all = cx.app.hud.session.as_ref().and_then(|s| s.hud()).map(read_by).unwrap_or_default();
    if all.is_empty() {
        return words_in(ui, "No piece of it reads a value");
    }
    for n in all {
        let (value, from) = to.input(n);
        let by_hand = matches!(from, Source::Manual);
        let id = format!("state-value-{n}");
        let name = read_name(n).map_or_else(|| format!("Value {n}"), str::to_owned);
        let does = match from {
            Source::Unknown => "What the game hands the pieces here is not known, so they are drawn at 1. Set another to see them at it",
            Source::Manual => "Set by hand. Its mark takes the state's own again",
            Source::Known(_) => "What the state above gives the pieces. Set another to see them at it",
        };
        let tip = Tip::new(&name, does);
        let change = if by_hand { Change::Everywhere } else { Change::None };
        let (mut v, said) = (value, format!("{value:.2}"));
        let mut moved = false;
        let hit = Property { id: &id, tip, change, value: &said, ..Property::default() }.show(ui, |w, _| {
            moved = Number::new(&id, tip, w).step(0.01, 2).ends([0.0, 10.0]).change(change).show(ui, &mut v);
        });
        if hit.reset {
            to.inputs.remove(&n);
        } else if moved && v.is_finite() {
            to.inputs.insert(n, v);
        }
    }
}

/// The other HUDs of the map, to draw with this one: the game draws the
/// player's and the weapon's, or the vehicle's, together.
fn beside(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(s) = cx.app.hud.session.as_ref() else { return };
    let others: Vec<_> = s.huds.iter().filter(|h| Some(h.id) != s.current).collect();
    if others.is_empty() {
        return words_in(ui, "The map has no other HUD");
    }
    for h in others {
        let mut on = s.with.contains(&h.id);
        let was = on;
        let does = format!("Draws {} over this one, as the game does while both are in use. Its pieces are not picked here", h.name);
        tick(ui, &format!("state-with-{:x}", h.id.0), leaf(&h.name), &does, &mut on, None);
        if on != was {
            cx.actions.push(Action::HudWith(h.id, on));
        }
    }
}

/// The states of a screen of ours and the pad that goes through them, or
/// the samples of one of the game's menus.
fn menu(cx: &mut Cx<'_, '_>, labels: &mut Option<(u64, Vec<String>)>) {
    let ui = cx.ui;
    let screens = &mut cx.app.ui_screens;
    let (all, at) = screens.states();
    let ours = matches!(screens.pick, Some(Pick::Native { .. }));
    let rev = screens.shot().map(|shot| shot.rev);
    let shown = if let Some(Pick::Native { screen, .. }) = &screens.pick && let Some(rev) = rev {
        if labels.as_ref().is_none_or(|(was, _)| *was != rev) {
            *labels = Some((rev, super::super::menus::state_labels(screens, screen, &all)));
        }
        labels.as_ref().map(|(_, words)| words)
    } else {
        None
    };
    let names: Vec<_> = all.iter().enumerate().map(|(i, name)| {
        shown.and_then(|words| words.get(i)).or(name.as_ref()).map_or("As the disc has it", String::as_str)
    }).collect();
    let tip = if ours { Tip::new("State", "What the screen shows: which row is lit, what is open") } else { Tip::new("Sample", "What its lists are filled with") };
    let none = (names.len() < 2).then_some("It has no other");
    let mut to = None;
    Property { id: "state-of", tip, fixed: true, off: none, ..Property::default() }.show(ui, |w, _| {
        to = Combo::new("state-of", tip, names.get(at).copied().unwrap_or("None"), w).off(none).choose(ui, &names, at);
    });
    if let Some(name) = to.and_then(|n| all.get(n)) {
        let pick = match screens.pick.clone() {
            Some(Pick::Native { screen, .. }) => Pick::Native { screen, state: name.clone().unwrap_or_default() },
            Some(Pick::Retail { tag, .. }) => Pick::Retail { tag, sample: name.clone() },
            None => return,
        };
        cx.actions.push(Action::UiPick(pick));
    }
    if !ours {
        return words_in(ui, "The game's own code fills this menu, so a pad does nothing here");
    }
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |pad| {
        pad.gap(space::FIELD);
        for pair in PAD {
            pad.band(size::button(), |row| {
                layout::across(ui, row.size(), &[Len::REST; 2], space::FIELD, |n, cell| {
                    let (input, words, does) = pair[n];
                    if Button::new(&format!("pad-{words}"), words, does).width(cell.width()).show(ui) {
                        cx.actions.push(Action::UiPress(input));
                    }
                });
            });
        }
    }));
    if let Some(last) = cx.app.ui_screens.last.clone() {
        words_in(ui, &last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{Button as Mouse, Step};
    use dear_imgui_rs::Key;

    #[test]
    fn game_controls_stay_together_and_rounds_and_grenades_change_the_preview() {
        super::super::placement::with_panel(|h, app| {
            let [take, follow, hold] = ["###state-take", "###state-follow", "###state-hold"].map(|id| h.scene.find(id).unwrap().0);
            assert_eq!((take[1], hold[1]), (follow[1], follow[1]));
            assert!(take[2] <= follow[0] && follow[2] <= hold[0]);
            let before = app.hud.state.clone();
            h.step(app, &Step::Click("###state-take".into(), Mouse::Left)).unwrap();
            assert_eq!(app.hud.state, before, "no player is paired");

            h.step(app, &Step::Click("##state-rounds".into(), Mouse::Left)).unwrap();
            h.step(app, &Step::Type("24".into())).unwrap();
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            h.frames(app, 3).unwrap();
            assert_eq!(app.hud.state.rounds_loaded, 24);
            assert_eq!(app.hud.state.magazine, before.magazine);
            assert!(app.hud.widget_at([66.0, 48.0]).is_some(), "the fixture's frag count");
            h.step(app, &Step::Click("###state-grenade-1".into(), Mouse::Left)).unwrap();
            assert_eq!(app.hud.state.grenade, Grenade::Plasma);
            assert_eq!(app.hud.state.rounds_loaded, 24);
            assert!(app.hud.widget_at([66.0, 48.0]).is_none(), "the frag count is hidden");
            assert!(h.scene.find("###hud-placement-0").is_ok(), "the picked piece stays in view");
        });
    }

    #[test]
    fn the_game_is_told_every_value_by_a_name_it_knows() {
        let state = HudState { rounds_loaded: 9, magazine: 36, frags: 3, ..HudState::default() };
        let told = inputs(&state);
        assert_eq!(told["rounds"], 0.25);
        assert_eq!(told["frags"], 3);
        for name in told.as_object().unwrap().keys() {
            assert!(["shield", "body", "frags", "plasmas", "heat", "rounds", "battery"].contains(&name.as_str()), "{name}");
        }
        let empty = HudState { magazine: 0, rounds_loaded: 0, ..HudState::default() };
        assert_eq!(inputs(&empty)["rounds"], 0.0);
    }

    #[test]
    fn a_condition_set_by_hand_is_one_the_state_does_not_set() {
        let state = HudState { words: [u16::MAX; 4], ..HudState::default() };
        for (n, word) in state.masks().into_iter().enumerate() {
            let hand: u16 = by_hand(n).iter().map(|c| 1u16 << c.bit).sum();
            assert_eq!(word & hand, hand, "the state keeps what is set in {n}");
        }
        assert_eq!((by_hand(0).len(), by_hand(1).len()), (13, 16));
    }

    #[test]
    fn a_value_is_listed_once_and_nothing_is_not() {
        let widget = |inputs: [u8; 4]| {
            let mut bytes = vec![0; hud_edit::WidgetKind::Bitmap.size()];
            for (n, field) in ["in0", "in1", "in2", "in3"].into_iter().enumerate() {
                let f = hud_edit::WidgetKind::Bitmap.fields().iter().find(|f| f.key == field).unwrap();
                bytes[f.offset] = inputs[n];
            }
            hud_edit::Widget { key: hud_edit::WidgetKey { kind: hud_edit::WidgetKind::Bitmap, index: 0 }, address: 0, original: bytes.clone(), bytes, name: String::new() }
        };
        let hud = Hud { id: map::TagId(0), name: String::new(), widgets: vec![widget([16, 0, 0, 17]), widget([17, 1, 0, 0])] };
        assert_eq!(read_by(&hud), [1, 16, 17]);
    }

    #[test]
    fn the_pad_has_every_press_once() {
        let mut names: Vec<_> = PAD.iter().flatten().map(|(_, words, _)| *words).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 10);
    }

    #[test]
    fn a_state_is_not_taken_from_a_game_that_is_not_there() {
        assert!(of_player(&App::new(), &HudState::default()).is_none());
    }
}
