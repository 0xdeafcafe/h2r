//! The buttons: both controllers drawn with what each button does, and the
//! actions by name. An action is dragged onto a button, or picked and put
//! there by a press, or by a press of the controller itself while a game
//! runs. A vehicle and two weapons can have buttons of their own.

use dear_imgui_rs::Key;
use workspace::vr_tuning::{Act, Controls as Buttons, Input, Place};

use super::{Does, Request, fact, note, part, run};
use crate::app::vr_desk::VrDesk;
use crate::play::vr_editor::{EditorOp, KeysOp};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad as Padding};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pads::{self, Pad};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, drag, row, tabs};
use crate::ui::shell::Cx;

/// The least a controller is drawn at.
const LEAST: f32 = size::LIST_SIDE_MIN;

const PLACES: [(&str, &str); 3] = [
    ("On foot", "The buttons on foot. X goes to the next"),
    ("In a vehicle", "The buttons in any seat, where they differ from foot. X goes to the next"),
    ("Two weapons", "The buttons with a weapon in each hand, where they differ. X goes to the next"),
];

pub(super) struct Controls {
    open: [bool; 2],
}

impl Default for Controls {
    fn default() -> Self {
        Self { open: [true; 2] }
    }
}

fn names(acts: &[Act]) -> String {
    acts.iter().map(|a| a.name()).collect::<Vec<_>>().join(" and ")
}

/// What a drop of `act` on `input` does.
fn says(all: &Buttons, place: Place, act: Act, input: Input, both: bool) -> Result<String, String> {
    let keys = all.at(place);
    if keys.get(act) == input {
        return Err(format!("{} is on it already", act.name()));
    }
    let there = keys.on(input);
    Ok(match (there.is_empty(), both) {
        (true, _) => format!("Put {} on {}", act.name(), input.name()),
        (false, true) => format!("Put {} on {} as well as {}", act.name(), input.name(), names(&there)),
        (false, false) => format!("Put {} here, and {} where it was", act.name(), names(&there)),
    })
}

/// What a press on `input` does, where the picked action is `action`.
fn does(all: &Buttons, place: Place, input: Input, action: Option<Act>, waits: bool) -> String {
    let here = all.at(place).on(input);
    if waits {
        return "Waiting for a button on the controller. Esc stops it".to_owned();
    }
    match action {
        Some(act) => says(all, place, act, input, false).unwrap_or_else(|_| "It is on this button. Press another to move it".to_owned()),
        None if here.is_empty() => "Nothing is on it. Drag an action here".to_owned(),
        None if here.len() > 1 => format!("It does {} at once. Drag one of them off it", names(&here)),
        None => format!("In the game: {}. Drag it to another button", here[0].does()),
    }
}

/// A press on a button of the picture: the picked action goes there, or
/// what the button does is picked.
fn press(desk: &mut VrDesk, input: Input) -> Result<(), String> {
    let (place, keys) = (desk.place, desk.tuning.now.controls.at(desk.place));
    match desk.action {
        Some(act) if keys.get(act) != input => desk.put_button(place, act, input, false),
        Some(_) => {
            desk.action = None;
            Ok(())
        }
        None => {
            desk.action = keys.on(input).first().copied();
            Ok(())
        }
    }
}

/// What two actions on one button come to, in words.
fn clashes(all: &Buttons, place: Place) -> Vec<String> {
    let keys = all.at(place);
    let mut out: Vec<String> = keys.clashes().iter().map(|(input, acts)| format!("{} does {} at once", input.name(), names(acts))).collect();
    let off = keys.off();
    out.extend((!off.is_empty()).then(|| format!("No button does {}", names(&off))));
    out
}

/// The switch between the places, and the tools beside it.
pub(super) fn tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    if let Some(n) = tabs::switch(ui, "vr-place", &PLACES, cx.app.vr_desk.place as usize) {
        cx.app.vr_desk.place = Place::ALL[n];
    }
    bar::gap(ui);
    let waits = cx.studio.play.play.editor.keys.listening.is_some();
    let off = if !cx.studio.play.play.is_paired() {
        Some("Start a VR test first: the press comes from the game")
    } else {
        (cx.app.vr_desk.action.is_none() && !waits).then_some("Pick an action first")
    };
    let says = "Waits for a button on the controller, and puts the picked action on it";
    let listen = Tool::new("vr-listen", Icon::Controller, "Press it on the controller", says).key(Bound::Own("L")).switch(waits).off(off).show(ui);
    listen.then_some(Does::Listen)
}

impl Controls {
    /// Both controllers, as large as the document has room for.
    pub(super) fn board(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let waiting = cx.studio.play.play.editor.keys.listening;
        let desk = &cx.app.vr_desk;
        let (all, place) = (desk.tuning.now.controls, waiting.map_or(desk.place, |(place, _)| place));
        let (saved, keys) = (desk.tuning.saved.controls.at(place), all.at(place));
        let action = waiting.map(|(_, act)| act).or(desk.action);
        let words: Vec<(String, String)> = Input::ALL
            .iter()
            .map(|i| {
                let here = keys.on(*i);
                (if here.is_empty() { "Nothing".to_owned() } else { names(&here) }, does(&all, place, *i, action, waiting.is_some()))
            })
            .collect();
        let pads: Vec<Pad<'_>> = Input::ALL
            .iter()
            .zip(&words)
            .map(|(i, (words, does))| {
                let here = keys.on(*i);
                let mine = action.is_some_and(|a| here.contains(&a));
                Pad {
                    input: i.id(),
                    name: i.name(),
                    words,
                    does,
                    picked: mine && waiting.is_none(),
                    waits: mine && waiting.is_some(),
                    changed: here != saved.on(*i),
                    clash: here.len() > 1,
                    carries: here.first().map(|a| (a.id(), a.name())),
                }
            })
            .collect();
        let said = clashes(&all, place);
        let pad = Padding::all(space::edge());
        let mut dock = Dock::new(ui, area.pad(pad));
        dock.cut(Edge::Bottom, Len::Is(size::BAND * (said.len() + 1) as f32));
        let high = pads::high_in(dock.rest().size(), LEAST).min(size::FORM_W);
        let mut done = Ok(());
        area.scroll(ui, "##vr-board", |column| {
            let both = drag::copies(ui);
            let hit = column.inset(pad, |column| column.put(|w| {
                pads::show(ui, "vr-pad", &pads, [w, high], &|n, key| {
                    let act = Act::parse(key).ok_or("It is no action")?;
                    says(&all, place, act, Input::ALL[n], both)
                })
            }));
            column.put(|w| {
                for words in &said {
                    super::words_row(ui, words, t::WARN, w);
                }
                super::words_row(ui, "Drag what a button does to another, or an action from the list. With Option it stays beside what is there.", t::LABEL, w);
            });
            if waiting.is_some() {
                return;
            }
            if let Some((n, act)) = hit.dropped.and_then(|(n, key)| Some((n, Act::parse(&key)?))) {
                done = cx.app.vr_desk.put_button(place, act, Input::ALL[n], both);
            } else if let Some(n) = hit.pressed {
                done = press(&mut cx.app.vr_desk, Input::ALL[n]);
            }
        });
        if let Err(why) = done {
            cx.app.info(why);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let mut done = Ok(());
        let place = cx.app.vr_desk.place;
        dock.top(size::PANE_TOOLS, |area| bar::pane_tools(ui, area.width(), size::TOOL, |end| match end {
            bar::End::Left => bar::word(ui, PLACES[place as usize].0),
            bar::End::Right => {
                let desk = &mut cx.app.vr_desk;
                let ships = Buttons::default();
                let same = Act::ALL.into_iter().all(|a| if place == Place::Foot { desk.tuning.now.controls.foot.get(a) == ships.foot.get(a) } else { !desk.tuning.now.controls.is_own(place, a) });
                let (off, does) = match place {
                    Place::Foot => ("Every action is where it is shipped", "Every action on the button it is shipped on"),
                    _ => ("Every action is where it is on foot", "Every action where it is on foot"),
                };
                if Tool::new("vr-buttons-back", Icon::Repeat, "Put them all back", does).off(same.then_some(off)).show(ui) {
                    done = desk.button_back(place, None);
                }
            }
        }));
        dock.rest().scroll(ui, "##vr-controls", |column| column.put(|_| {
            let [actions, fixed] = &mut self.open;
            part(ui, "vr-actions", "Actions", "drag onto a button", actions, || {
                for act in Act::ALL {
                    if let Err(why) = action_row(cx, act) {
                        done = Err(why);
                    }
                }
            });
            part(ui, "vr-fixed", "Always the same", "", fixed, || {
                fact(ui, "walk", "Left stick", "walk", "Which way forward is, is under Comfort");
                fact(ui, "turn", "Right stick", "turn", "For as long as it is held. Its speed is under Comfort. The head turns the view too");
                fact(ui, "menu", "Menu", "menu", "Tap for the menu, hold to centre the view");
            });
            note(ui, "The buttons are the player's, not one weapon's or one vehicle's: the game has a set on foot, one for every vehicle and one for two weapons.");
        }));
        if let Err(why) = done {
            cx.app.info(why);
        }
    }
}

fn action_row(cx: &mut Cx<'_, '_>, act: Act) -> Result<(), String> {
    let ui = cx.ui;
    let waiting = cx.studio.play.play.editor.keys.listening;
    let desk = &mut cx.app.vr_desk;
    let place = desk.place;
    let (now, saved) = (desk.tuning.now.controls, desk.tuning.saved.controls);
    let keys = now.at(place);
    let (on, own) = (keys.get(act), now.is_own(place, act));
    let moved = if place == Place::Foot { on != Buttons::default().foot.get(act) } else { own };
    let waits = waiting.is_some_and(|(_, a)| a == act);
    let clash = keys.on(on).len() > 1 && on != Input::Nothing;
    let value = match (waits, clash) {
        (true, _) => "press a button".to_owned(),
        (false, true) => format!("{}, shared", on.name()),
        (false, false) => on.name().to_owned(),
    };
    let does = format!("In the game: {}. Drag it onto a button", act.does());
    let key = format!("vr-action-{}", act.id());
    let mut row = row::Row::new(&key, act.name()).list().note(&value).does(&does).changed(on != saved.at(place).get(act)).selected(waits || desk.action == Some(act), cx.focused);
    let back_does = if place == Place::Foot { "On the button it is shipped on" } else { "Where it is on foot" };
    if moved {
        row = row.trail(Icon::Undo, "Put it back", back_does);
    }
    let hit = row.show(ui);
    drag::carry(ui, &hit.at, || pads::carried(act.id(), act.name()));
    let mut back = hit.trail || (moved && (hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace)));
    if hit.clicked {
        desk.action = Some(act);
    }
    let (mut listen, mut none) = (hit.opened, false);
    if let Some(_menu) = menu::context(ui, &key, &hit.at) {
        if MenuRow::new("vr-action-listen", "Press it on the controller").does("Waits for a button and puts it there").icon(Icon::Controller).key(Bound::Own("L")).show(ui) {
            listen = true;
        }
        let off = (on == Input::Nothing).then_some("It is on no button");
        if MenuRow::new("vr-action-none", "Take it off its button").does("No button does it").icon(Icon::Remove).off(off).show(ui) {
            none = true;
        }
        let same = (!moved).then_some("It has not been moved");
        if MenuRow::new("vr-action-back", "Put it back").does(back_does).icon(Icon::Undo).off(same).show(ui) {
            back = true;
        }
    }
    if back {
        return desk.button_back(place, Some(act));
    }
    if none {
        return desk.put_button(place, act, Input::Nothing, true);
    }
    if listen {
        desk.action = Some(act);
        super::ask(cx, Request::VrEditor(EditorOp::Keys(KeysOp::Listen(place, act))));
    }
    Ok(())
}

/// The next place, for the key that goes to it.
pub(super) fn next_place(cx: &mut Cx<'_, '_>) {
    let desk = &mut cx.app.vr_desk;
    desk.place = Place::ALL[(desk.place as usize + 1) % Place::ALL.len()];
}

/// Wait for a button of the controller for the picked action, or stop.
pub(super) fn listen(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    if cx.studio.play.play.editor.keys.listening.is_some() {
        super::ask(cx, Request::VrEditor(EditorOp::Keys(KeysOp::Cancel)));
        return Ok(());
    }
    let act = cx.app.vr_desk.action.ok_or("Pick an action first")?;
    let place = cx.app.vr_desk.place;
    super::ask(cx, Request::VrEditor(EditorOp::Keys(KeysOp::Listen(place, act))));
    run(cx, Does::View(crate::app::vr_desk::View::Controls));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_picks_what_a_button_does_and_the_next_moves_it() {
        let mut desk = VrDesk::default();
        press(&mut desk, Input::A).unwrap();
        assert_eq!(desk.action, Some(Act::Jump));
        press(&mut desk, Input::B).unwrap();
        let keys = |desk: &VrDesk| desk.tuning.now.controls.foot;
        assert_eq!((keys(&desk).get(Act::Jump), keys(&desk).get(Act::Reload)), (Input::B, Input::A), "the two trade");
        assert_eq!((desk.action, desk.step_name(true)), (None, Some("Move Jump")));
        press(&mut desk, Input::B).unwrap();
        press(&mut desk, Input::B).unwrap();
        assert_eq!(desk.action, None, "the same button lets it go");
        desk.button_back(Place::Foot, None).unwrap();
        assert!(!desk.tuning.controls_dirty());
        desk.step(true);
        desk.step(true);
        assert!(!desk.dirty(), "and both undo");
    }

    #[test]
    fn a_drop_says_what_it_does_and_two_on_a_button_clash() {
        let mut all = Buttons::default();
        assert_eq!(says(&all, Place::Foot, Act::Jump, Input::B, false).unwrap(), "Put Jump here, and Reload, use where it was");
        assert!(says(&all, Place::Foot, Act::Jump, Input::A, false).is_err(), "it is there");
        assert!(clashes(&all, Place::Foot).is_empty());
        all.put(Place::Vehicle, Act::Jump, Input::B);
        assert_eq!(clashes(&all, Place::Vehicle), ["B does Jump and Reload, use at once"]);
        assert!(clashes(&all, Place::Foot).is_empty(), "on foot nothing changed");
        all.put(Place::Foot, Act::Crouch, Input::Nothing);
        assert_eq!(clashes(&all, Place::Foot), ["No button does Crouch"]);
    }

    #[test]
    fn a_button_says_what_a_press_on_it_would_do() {
        let all = Buttons::default();
        assert_eq!(does(&all, Place::Foot, Input::A, None, false), "In the game: jump. Drag it to another button");
        assert_eq!(does(&all, Place::Foot, Input::A, Some(Act::Jump), false), "It is on this button. Press another to move it");
        assert!(does(&all, Place::Foot, Input::X, Some(Act::Jump), true).starts_with("Waiting"));
    }
}
