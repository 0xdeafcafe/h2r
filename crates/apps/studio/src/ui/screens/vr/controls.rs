//! The controllers: a picture of both with what each button does, and the
//! actions by name. An action is picked, then put on a button by a press in
//! the picture, or on the controller itself while a game runs.

use dear_imgui_rs::Key;

use super::{Does, Request, fact, part, run};
use crate::app::vr_desk::VrDesk;
use crate::play::vr_editor::{EditorOp, KeysOp};
use crate::play::vr_keys::{INPUTS, KeyMap, SLOTS, slot};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pads::{self, Pad};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, live, row, touch};
use crate::ui::shell::Cx;

pub(super) struct Controls {
    open: [bool; 2],
}

impl Default for Controls {
    fn default() -> Self {
        Self { open: [true; 2] }
    }
}

/// Put the action `slot` on `input`. The action that was there takes the
/// button it leaves.
fn put(desk: &mut VrDesk, id: &str, input: &str) -> Result<(), String> {
    let mut to = desk.keys.clone();
    to.bind(id, input)?;
    desk.settle();
    desk.edit_keys(&format!("Move {}", slot(id).map_or(id, |s| s.name)), to);
    desk.action = None;
    Ok(())
}

/// Put one action back on the button it is shipped on, or all of them.
fn put_back(desk: &mut VrDesk, id: Option<&str>) -> Result<(), String> {
    let mut to = desk.keys.clone();
    to.reset(id)?;
    desk.settle();
    let name = id.and_then(slot).map_or_else(|| "Put every button back".to_owned(), |s| format!("Put {} back", s.name));
    desk.edit_keys(&name, to);
    Ok(())
}

/// A press on a button of the picture: the picked action goes there, or
/// what the button does is picked.
fn press(desk: &mut VrDesk, input: &str) -> Result<(), String> {
    let here = desk.keys.slot_of(input);
    match desk.action {
        Some(action) if Some(action) != here => put(desk, action, input),
        Some(_) => {
            desk.action = None;
            Ok(())
        }
        None => {
            desk.action = here;
            Ok(())
        }
    }
}

/// What the picture says of each button.
fn words(keys: &KeyMap, action: Option<&str>, waiting: Option<&str>) -> Vec<(&'static str, String)> {
    let picked = action.and_then(slot);
    INPUTS
        .iter()
        .map(|i| {
            let here = keys.slot_of(i.id).and_then(slot);
            let does = match (picked, here) {
                _ if waiting.is_some() => "Waiting for a button on the controller. Esc stops it".to_owned(),
                (Some(p), Some(h)) if p.id != h.id => format!("Puts {} here, and {} where it was", p.name, h.name),
                (Some(p), None) => format!("Puts {} here", p.name),
                (Some(_), Some(_)) => "It is on this button. Press another to move it".to_owned(),
                (None, Some(h)) => format!("In the game: {}. Press it, then another button, to move it", h.does),
                (None, None) => "Nothing is on it".to_owned(),
            };
            (here.map_or("Nothing", |h| h.name), does)
        })
        .collect()
}

impl Controls {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let waiting = cx.studio.play.play.editor.keys.listening.clone();
        let paired = cx.studio.play.play.is_paired();
        let mut done = Ok(());
        bar::pane_tools(ui, w, size::TOOL, |end| match end {
            bar::End::Left => {
                let off = if !paired {
                    Some("Start a VR test first: the press comes from the game")
                } else {
                    (cx.app.vr_desk.action.is_none() && waiting.is_none()).then_some("Pick an action first")
                };
                let does = "Waits for a button on the controller, and puts the picked action on it";
                if Tool::new("vr-listen", Icon::Controller, "Press it on the controller", does).key(Bound::Own("L")).switch(waiting.is_some()).off(off).show(ui) {
                    run(cx, Does::Listen);
                }
            }
            bar::End::Right => {
                let off = cx.app.vr_desk.keys.is_factory().then_some("Every action is where it is shipped");
                if Tool::new("vr-buttons-back", Icon::Repeat, "Put them all back", "Every action on the button it is shipped on").off(off).show(ui) {
                    done = put_back(&mut cx.app.vr_desk, None);
                }
            }
        });
        let applied = cx.studio.play.play.editor.keys.applied;
        touch::scroll(ui, "##vr-controls", [w, (h - size::PANE_TOOLS).max(1.0)], || {
            let said = words(&cx.app.vr_desk.keys, cx.app.vr_desk.action, waiting.as_deref());
            let action = waiting.as_deref().or(cx.app.vr_desk.action);
            let keys = &cx.app.vr_desk.keys;
            let pads: Vec<Pad<'_>> = INPUTS
                .iter()
                .zip(&said)
                .map(|(i, (words, does))| {
                    let here = keys.slot_of(i.id);
                    let mine = here.is_some() && here == action;
                    Pad { input: i.id, name: i.name, words, does, picked: mine && waiting.is_none(), waits: mine && waiting.is_some(), changed: here.is_some_and(|s| keys.changed(s)) }
                })
                .collect();
            let [x, y] = ui.cursor_screen_pos();
            let room = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(1.0);
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::EDGE]);
            let pressed = pads::show(ui, "vr-pad", &pads, room);
            let foot = ui.item_rect_max()[1];
            touch::end_at(ui, [x, foot.max(ui.cursor_screen_pos()[1]) + space::EDGE]);
            if let Some(n) = pressed.filter(|_| waiting.is_none()) {
                done = press(&mut cx.app.vr_desk, INPUTS[n].id);
            }
            let old = (applied == Some(false)).then(|| (Level::Info, "The game goes by this from its next build, once it is saved".to_owned()));
            live::note(ui, "vr-keys-said", old.as_slice());
            let [actions, fixed] = &mut self.open;
            part(ui, "vr-actions", "Actions", "", actions, || {
                for s in SLOTS {
                    if let Err(why) = action_row(cx, s.id, waiting.as_deref()) {
                        done = Err(why);
                    }
                }
            });
            part(ui, "vr-fixed", "Always the same", "", fixed, || {
                fact(ui, "walk", "Left stick", "walk", "Goes where the head looks");
                fact(ui, "turn", "Right stick", "turn", "Turns smoothly. The head turns the view too");
                fact(ui, "menu", "Menu", "menu", "Tap for the menu, hold to centre the screen");
            });
        });
        if let Err(why) = done {
            cx.app.info(why);
        }
    }
}

fn action_row(cx: &mut Cx<'_, '_>, id: &'static str, waiting: Option<&str>) -> Result<(), String> {
    let ui = cx.ui;
    let Some(s) = slot(id) else { return Ok(()) };
    let desk = &mut cx.app.vr_desk;
    let on = desk.keys.get(id).and_then(|i| INPUTS.iter().find(|x| x.id == i));
    let changed = desk.keys.changed(id);
    let waits = waiting == Some(id);
    let value = if waits { "press a button" } else { on.map_or("nothing", |i| i.name) };
    let does = format!("In the game: {}", s.does);
    let key = format!("vr-action-{id}");
    let mut row = row::Row::new(&key, s.name).list().note(value).does(&does).changed(changed).selected(waits || desk.action == Some(id), cx.focused);
    if changed {
        row = row.trail(Icon::Undo, "Put it back", "On the button it is shipped on");
    }
    let hit = row.show(ui);
    let mut back = hit.trail || (changed && (hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace)));
    if hit.clicked {
        desk.action = Some(id);
    }
    let mut listen = hit.opened;
    if let Some(_menu) = menu::context(ui, &key, &hit.at) {
        if MenuRow::new("vr-action-listen", "Press it on the controller").does("Waits for a button and puts it there").icon(Icon::Controller).key(Bound::Own("L")).show(ui) {
            listen = true;
        }
        let same = (!changed).then_some("It is on the button it is shipped on");
        if MenuRow::new("vr-action-back", "Put it back").does("On the button it is shipped on").icon(Icon::Undo).off(same).show(ui) {
            back = true;
        }
    }
    if back {
        return put_back(desk, Some(id));
    }
    if listen {
        desk.action = Some(id);
        super::ask(cx, Request::VrEditor(EditorOp::Keys(KeysOp::Listen(id.to_owned()))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_picks_what_a_button_does_and_the_next_moves_it() {
        let mut desk = VrDesk::default();
        press(&mut desk, "a").unwrap();
        assert_eq!(desk.action, Some("jump"));
        press(&mut desk, "b").unwrap();
        assert_eq!((desk.keys.get("jump"), desk.keys.get("crouch")), (Some("b"), Some("a")), "the two trade");
        assert_eq!(desk.action, None);
        assert_eq!(desk.step_name(true), Some("Move Jump"));
        press(&mut desk, "b").unwrap();
        press(&mut desk, "b").unwrap();
        assert_eq!(desk.action, None, "the same button lets it go");
        put_back(&mut desk, Some("jump")).unwrap();
        assert!(desk.keys.is_factory());
        desk.step(true);
        desk.step(true);
        assert!(desk.keys.is_factory(), "and both undo");
    }

    #[test]
    fn a_button_says_what_a_press_on_it_would_do() {
        let keys = KeyMap::default();
        let of = |action, n: usize| words(&keys, action, None)[n].1.clone();
        assert_eq!(of(None, 0), "In the game: jump. Press it, then another button, to move it");
        assert_eq!(of(Some("jump"), 1), "Puts Jump here, and Crouch where it was");
        assert_eq!(of(Some("jump"), 0), "It is on this button. Press another to move it");
        assert!(words(&keys, None, Some("jump"))[3].1.starts_with("Waiting"));
    }
}
