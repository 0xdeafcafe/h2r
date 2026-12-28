//! What it is all drawn at: a HUD's shield, rounds and grenades, by hand or
//! from the player in the paired game, and the states, samples and presses
//! of a menu. Nothing here is saved.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{StyleVar, Ui};
use hud_edit::state::{Grenade, Source};
use hud_edit::{Hud, HudState};
#[cfg(feature = "native")]
use serde_json::{Value as Json, json};

use super::Facts;
use super::picture::states;
use super::values::{conditions, read_name};
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::input::Input;
#[cfg(feature = "native")]
use crate::app::App;
use crate::app::{Action, Pick};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::flags::{Flag, flags};
use crate::ui::kit::field::{Change, Combo, Number};
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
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
    /// The shield and the health go with the player's.
    #[cfg(feature = "native")]
    follows: bool,
    /// The state the game's HUD is held at.
    #[cfg(feature = "native")]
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
#[cfg(feature = "native")]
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
#[cfg(feature = "native")]
fn of_player(app: &App, state: &HudState) -> Option<HudState> {
    let (_, object) = app.pairing.player()?;
    let whole = |v: f32| (v.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
    Some(HudState { shield: whole(object.shield), body: whole(object.body), ..state.clone() })
}

/// A number of the state in a row of its own.
struct Row<'a> {
    id: &'a str,
    name: &'a str,
    does: &'a str,
    ends: [f32; 2],
    unit: &'a str,
}

impl Row<'_> {
    fn show(&self, ui: &Ui, value: &mut f32) {
        let tip = Tip::new(self.name, self.does);
        let row = Property { id: self.id, tip, fixed: true, ..Property::default() };
        row.show(ui, |w, _| {
            Number::new(self.id, tip, w).step(1.0, 0).ends(self.ends).unit(self.unit).show(ui, value);
        });
    }
}

fn percent(ui: &Ui, id: &str, name: &str, does: &str, value: &mut f32) {
    let mut v = *value * 100.0;
    let was = v;
    Row { id, name, does, ends: [0.0, 100.0], unit: "%" }.show(ui, &mut v);
    if v != was {
        *value = (v / 100.0).clamp(0.0, 1.0);
    }
}

fn count(ui: &Ui, id: &str, name: &str, does: &str, most: u16, value: &mut u16) {
    let mut v = f32::from(*value);
    Row { id, name, does, ends: [0.0, f32::from(most)], unit: "" }.show(ui, &mut v);
    *value = v.round().clamp(0.0, f32::from(most)) as u16;
}

fn tick(ui: &Ui, id: &str, name: &str, does: &str, on: &mut bool, off: Option<&str>) {
    let tip = Tip::new(name, does);
    Property { id, tip, fixed: true, off, ..Property::default() }.show(ui, |_, _| {
        button::check(ui, id, &tip, on, false, off);
    });
}

impl State {
    /// What goes with the game, once a frame whether the pane shows or not.
    #[cfg(feature = "native")]
    pub(super) fn follow(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        let paired = cx.studio.play.play.is_paired();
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
        if self.held.as_ref().is_some_and(|held| *held != now) {
            cx.studio.play.play.hold_hud(Some(inputs(&now)));
            self.held = Some(now);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        scroll(ui, "##hud-state", cx.room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            match &f.front {
                Front::Hud(_) => self.hud(cx),
                Front::Package(name) => super::package::state(cx, name),
                _ => menu(cx),
            }
        });
    }

    fn hud(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        #[cfg(feature = "native")]
        self.game(cx);
        let now = cx.app.hud.state.clone();
        let mut to = now.clone();
        percent(ui, "state-shield", "Shield", "How full the shield is", &mut to.shield);
        percent(ui, "state-health", "Health", "How much health is left", &mut to.body);
        count(ui, "state-rounds", "Rounds", "How many rounds are in the weapon", 999, &mut to.rounds_loaded);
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
        tick(ui, "state-sight", "Sight", "It looks through the weapon's sight", &mut to.zoomed, None);
        tick(ui, "state-gate", "As the game", "Draws only the pieces the game would at this state", &mut to.gate, None);
        if to.gate && self.band(ui, "Conditions") {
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
        if self.band(ui, "What the pieces read") {
            values(cx, &mut to);
        }
        if self.band(ui, "Drawn with it") {
            beside(cx);
        }
        if to != now {
            // What is set by hand stays: the player's would take it back.
            #[cfg(feature = "native")]
            {
                self.follows &= to.shield == now.shield && to.body == now.body;
            }
            cx.actions.push(Action::HudState(Box::new(to)));
        }
    }

    fn band(&mut self, ui: &Ui, words: &'static str) -> bool {
        opens(ui, &format!("state-band-{words}"), words, "", self.open.entry(words).or_default())
    }

    /// Between the state and the paired game's.
    #[cfg(feature = "native")]
    fn game(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let player = of_player(cx.app, &cx.app.hud.state);
        let hold = cx.studio.play.play.hud_hold_off();
        let none = match (cx.studio.play.play.is_paired(), &player) {
            (false, _) => Some("No game is paired"),
            (true, None) => Some("Nobody is playing in the game"),
            _ => None,
        };
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        bar::action_group_spaced(ui, space::icon(), |row| {
            if row.show(Button::new("state-take", "From the game", "Takes the shield and the health of the player in the game").off(none))
                && let Some(to) = player
            {
                cx.actions.push(Action::HudState(Box::new(to)));
            }
            let words = if self.held.is_some() { "Let go" } else { "Hold it in the game" };
            let does = if self.held.is_some() { "The game's HUD shows the player's own values again" } else { "The game's HUD shows this state. The player is not changed" };
            if row.show(Button::new("state-hold", words, does).off(hold.as_deref())) {
                self.held = if self.held.is_some() { None } else { Some(cx.app.hud.state.clone()) };
                cx.studio.play.play.hold_hud(self.held.as_ref().map(inputs));
            }
        });
        end_at(ui, [x, y + size::BUTTON + 2.0 * space::ICON]);
        tick(ui, "state-follow", "Follow", "The shield and the health go with the player's as they change", &mut self.follows, none);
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
fn menu(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let (on, all) = states(cx.app);
    let ours = matches!(cx.app.ui_screens.pick, Some(Pick::Native { .. }));
    let mut names: Vec<&str> = all.iter().map(String::as_str).collect();
    if !ours {
        names.insert(0, "As the disc has it");
    }
    let at = on.as_ref().and_then(|on| names.iter().position(|n| n == on)).unwrap_or(0);
    let tip = if ours { Tip::new("State", "What the screen shows: which row is lit, what is open") } else { Tip::new("Sample", "What its lists are filled with") };
    let none = (names.len() < 2).then_some("It has no other");
    let mut to = None;
    Property { id: "state-of", tip, fixed: true, off: none, ..Property::default() }.show(ui, |w, _| {
        to = Combo::new("state-of", tip, names.get(at).copied().unwrap_or("None"), w).off(none).choose(ui, &names, at);
    });
    let picked = to.and_then(|n| Some((n, *names.get(n)?)));
    if let Some((n, name)) = picked {
        let pick = match cx.app.ui_screens.pick.clone() {
            Some(Pick::Native { screen, .. }) => Pick::Native { screen, state: name.to_owned() },
            Some(Pick::Retail { tag, .. }) => Pick::Retail { tag, sample: (n > 0).then(|| name.to_owned()) },
            None => return,
        };
        cx.actions.push(Action::UiPick(pick));
    }
    if !ours {
        return words_in(ui, "The game's own code fills this menu, so a pad does nothing here");
    }
    let [x, mut y] = ui.cursor_screen_pos();
    y += space::ICON;
    let wide = ((cx.room[0] - 2.0 * space::EDGE - space::FIELD) * 0.5).max(1.0);
    for row in PAD {
        for (n, (input, words, does)) in row.into_iter().enumerate() {
            ui.set_cursor_screen_pos([x + space::EDGE + n as f32 * (wide + space::FIELD), y]);
            if Button::new(&format!("pad-{words}"), words, does).width(wide).show(ui) {
                cx.actions.push(Action::UiPress(input));
            }
        }
        y += size::BUTTON + space::FIELD;
    }
    end_at(ui, [x, y]);
    if let Some(last) = cx.app.ui_screens.last.clone() {
        words_in(ui, &last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
