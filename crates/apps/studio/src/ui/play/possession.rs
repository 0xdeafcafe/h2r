//! Who you are in the running level: the list behind the Play bar's tool,
//! and the keys that count while the game has the keyboard
//! (docs/apps/studio/editor-play.md, "Get in or take over").
use dear_imgui_rs::{Key, Ui};

use crate::App;
use crate::app::Action;
use crate::play::possession::{self, Near, Op, request};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;

/// The keys of [`possession::POWERS`], and their rows in the shortcut table.
const KEYS: [(Key, &str); 3] = [
    (Key::F7, "What who you took over can do: the first thing"),
    (Key::F8, "What who you took over can do: the second"),
    (Key::F9, "What who you took over can do: the third"),
];
/// How many of a kind are listed, the nearest first.
const SHOWN: usize = 8;
/// Metres to a world unit.
const METRES: f32 = 3.048;

pub(in crate::ui) fn send(app: &mut App, op: Op) {
    if let Err(why) = request(app, op) {
        app.error(why);
    }
}

/// Only called with keyboard capture and focus. The ordinary input map
/// doesn't send these keys to the game.
pub(in crate::ui) fn shortcuts(ui: &Ui, app: &mut App) {
    let state = &app.pairing.possession;
    if state.busy() || state.seated() || state.held().is_none() || ui.io().want_text_input() {
        return;
    }
    let pressed = KEYS.iter().position(|(key, _)| ui.is_key_pressed_with_repeat(*key, false));
    let ability = pressed.and_then(|i| state.snapshot.as_ref()?.abilities.get(i)).map(|ability| ability.id.clone());
    if let Some(id) = ability {
        send(app, Op::Ability(id));
    }
}

/// The Play bar's list: what you are and can do, and the way back, then the
/// vehicles and the characters near you.
pub(in crate::ui) fn rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let state = &app.pairing.possession;
    let wait = state.busy().then_some("Asking the game who is near");
    let mut asked = None;
    if let Some(name) = state.label() {
        menu::group(ui, &if state.seated() { format!("You are in: {name}") } else { format!("You are: {name}") });
        let abilities = state.snapshot.iter().flat_map(|s| &s.abilities).filter(|_| !state.seated());
        for (i, ability) in abilities.enumerate() {
            let key = KEYS.get(i).map_or(Bound::None, |(_, row)| Bound::Panel(row));
            let id = format!("power-{}", ability.id);
            if MenuRow::new(&id, &ability.label).does("Does it now").icon(Icon::Event).key(key).off(wait).show(ui) {
                asked = Some(Op::Ability(ability.id.clone()));
            }
        }
        let (words, does) = back_words(state.seated());
        if MenuRow::new("possess-back", words).does(does).icon(Icon::Back).key(Bound::Own("Escape")).off(wait).show(ui) {
            actions.push(Action::GiveBack);
        }
        menu::rule(ui);
    }
    let near = possession::near(app);
    for (vehicle, words, icon) in [(true, "Get in", Icon::Vehicle), (false, "Take over", Icon::Players)] {
        let of: Vec<&Near> = near.iter().filter(|n| n.body.vehicle == vehicle).take(SHOWN).collect();
        menu::group(ui, words);
        if of.is_empty() {
            let (none, why) = if vehicle { ("No vehicle is near", "The level has none now") } else { ("Nobody is near", "Nobody else is on foot and alive now") };
            MenuRow::new(if vehicle { "possess-no-vehicle" } else { "possess-nobody" }, none).off(Some(wait.unwrap_or(why))).show(ui);
        }
        for n in of {
            let id = format!("possess-{:08x}", n.body.unit);
            if MenuRow::new(&id, &named(n)).does(&does(n)).icon(icon).mark(n.picked).off(wait).show(ui) {
                actions.push(Action::TakeOver(Some(n.body.unit)));
            }
        }
    }
    if let Some(op) = asked {
        send(app, op);
    }
}

/// The way back's words, and what it does.
pub(in crate::ui) fn back_words(seated: bool) -> (&'static str, &'static str) {
    if seated {
        ("Get out", "Everybody in it gets out, and you go on on foot")
    } else {
        ("Back to your own body", "You go on where you stood. They go on by themselves")
    }
}

/// Its name and how far it is.
fn named(n: &Near) -> String {
    format!("{}, {:.0} m", n.body.name, n.away * METRES)
}

fn does(n: &Near) -> String {
    match (n.body.vehicle, n.powers.is_empty()) {
        (true, _) => "Puts you at the wheel of it, wherever it is".to_owned(),
        (false, true) => "You are them until you press Escape".to_owned(),
        (false, false) => format!("You are them until you press Escape. They can: {}", n.powers.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shortcuts;
    use crate::play::possession::{Body, POWERS};

    /// Each key is the one the hint under the picture names, and pauses or
    /// folds nothing.
    #[test]
    fn the_keys_are_the_hints_and_nothing_elses() {
        for ((_, row), key) in KEYS.iter().zip(POWERS) {
            assert_eq!(Bound::Panel(row).chord(), key);
            let all = shortcuts::all();
            let elsewhere = |r: &&shortcuts::Row| r.context == shortcuts::Context::Global && r.chord.label() == key;
            assert_eq!(all.iter().filter(elsewhere).count(), 0, "{key}");
        }
    }

    #[test]
    fn a_row_says_who_and_how_far() {
        let body = Body { unit: 1, vehicle: false, name: "Elite".into() };
        let near = Near { body, away: 10.0, picked: false, powers: vec!["Cloak".into(), "Leap".into()] };
        assert_eq!(named(&near), "Elite, 30 m");
        assert_eq!(does(&near), "You are them until you press Escape. They can: Cloak, Leap");
    }
}
