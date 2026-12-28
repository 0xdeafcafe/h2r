//! **Bring in a model** (docs/apps/studio/design/model.md, "States"): the
//! file that was picked and the model it would be, where the ways to start
//! one were: its size, which way is up, whose bones it has, and what is
//! changed to make it a model. Nothing of the thing changes until it is
//! taken. Reading and taking one is `app::mesh_model`.
#[cfg(feature = "native")]
use std::path::PathBuf;

use map::TagId;
use structure_import::Up;
use structure_import::model::{self as file, Take};

use super::Desk;
use super::parts::{property, short, thousands, words_in};
use super::side::names_tag;
use crate::app::App;
use crate::app::frame::plural;
#[cfg(feature = "native")]
use crate::app::mesh_model::ENDINGS;
use crate::app::mesh_model::Reading;
use crate::theme;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch;
use crate::ui::shell::Cx;

const WIDE: f32 = 460.0;
/// The ways up, and the words for them.
const UPS: [(Up, &str); 2] = [(Up::Y, "Y, as most tools have it"), (Up::Z, "Z, as the game has it")];
/// What a unit of the file may be, in metres.
const UNIT: [f32; 2] = [0.0001, 1000.0];

/// What the status bar says while a file is looked at.
pub(super) const HINT: &str = "Nothing is changed until you bring it in. That is one step of Undo.";

#[cfg(feature = "native")]
fn ask() -> Option<PathBuf> {
    FileDialog::new().set_title("Bring in a model").add_filter("Models", ENDINGS).pick_file()
}

/// Asks for a file, and shows it for `tag`.
#[cfg(feature = "native")]
pub(super) fn begin(cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
    let Some(path) = cx.studio.dialogs.then(ask).flatten() else { return };
    let read = cx.app.read_model_file(&path, &Take::default());
    show(cx, desk, tag, read);
}

/// Asks the page for a file, which is shown for `tag` once it is picked
/// (`App::mesh_came`).
#[cfg(not(feature = "native"))]
pub(super) fn begin(cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
    desk.refused = None;
    cx.app.ask_mesh(tag);
}

fn show(cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId, read: Result<Reading, String>) {
    match read {
        Ok(read) => {
            desk.refused = None;
            cx.app.model_view.mesh = Some((tag, read));
        }
        Err(why) => desk.said(cx.app, &why),
    }
}

/// Whether a file is shown for `tag`.
pub(super) fn shows(app: &App, tag: TagId) -> bool {
    app.model_view.mesh.as_ref().is_some_and(|(on, _)| *on == tag)
}

/// `3.2 by 1.4 by 1.1 m`, from the front to the back, side to side, and up.
fn size_words(size: [f32; 3]) -> String {
    size.map(file::length).join(" by ")
}

/// The file, in the middle of the picture's place.
pub(super) fn draw(cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
    let ui = cx.ui;
    let Some(read) = cx.app.model_view.mesh.as_ref().map(|(_, read)| read.clone()) else { return };
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = cx.room;
    let wide = WIDE.min(w - 2.0 * space::WORD).max(1.0);
    ui.set_cursor_screen_pos([(x + (w - wide) * 0.5).round(), y + space::WORD]);
    touch::scroll(ui, "##model-bring", [wide, (h - 2.0 * space::WORD).max(1.0)], || sheet(cx, desk, tag, &read));
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy(cx.room);
}

fn sheet(cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId, read: &Reading) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0];
    touch::text(ui, &theme::paint(), x + space::EDGE, y, size::ROW, room, t::TEXT, &read.from);
    touch::end_at(ui, [x, y + size::ROW + space::ICON]);

    let mut take = read.take.clone();
    let plan = read.plan.as_ref();
    if let Ok(plan) = plan {
        let paints = plan.model.paints.len();
        let made = format!("{} in {}", plural(plan.model.triangles(), "triangle", "triangles"), plural(plan.model.parts.len(), "part", "parts"));
        Row::new("bring-size", "Size").icon(Icon::Move).note(&size_words(plan.size)).list().does("From its front to its back, side to side, and up").show(ui);
        Row::new("bring-shape", "Shape").icon(Icon::Mesh).note(&made).list().does("What is drawn. What shots hit and what it bumps into are made of it").show(ui);
        Row::new("bring-paints", "Materials").icon(Icon::Material).note(&thousands(paints)).list().does("Each gets a picture and a shader of its own").show(ui);
    }
    let up = plan.map_or(take.up.unwrap_or(Up::Y), |p| p.up);
    let on = UPS.iter().position(|(u, _)| *u == up).unwrap_or(0);
    let words = UPS.map(|(_, words)| words);
    let tip = Tip::new("Up", "Which axis of the file points up. Turn it when it lies on its side");
    property(ui, "bring-up", tip, "", None, |w| {
        if let Some(n) = Combo::new("bring-up-field", tip, words[on], w).choose(ui, &words, on) {
            take.up = Some(UPS[n].0);
        }
    });
    let unit = file::metres(plan.map_or_else(|_| take.scale.unwrap_or_else(|| file::units(1.0)), |p| p.scale));
    let tip = Tip::new("One unit is", "How long 1 is in the file. Change it when its size is wrong: 0.01 for a file in centimetres");
    property(ui, "bring-unit", tip, "", None, |w| {
        if let Some(to) = desk.draft.number(ui, "bring-unit-field", tip, unit, w, |n| n.step(0.001, 4).unit("m").ends(UNIT)) {
            take.scale = Some(file::units(to));
        }
    });
    let own = if read.bones == 0 { "The file has no bones. Name a model of the game to have its bones and its clips".to_owned() } else { format!("The file has {} of its own. Name a model of the game to have its bones and its clips instead, matched by name", plural(read.bones, "bone", "bones")) };
    let named = take.bones.clone();
    if let Some(to) = names_tag(cx, desk, "bring-bones", Tip::new("Bones of", &own), &["hlmt"], named.as_deref(), None) {
        take.bones = to;
    }
    if let Some([have, of]) = plan.ok().and_then(|p| p.matched).filter(|m| m[1] > 0) {
        words_in(ui, &format!("{have} of its {of} bones are bones of {}.", named.as_deref().map(short).unwrap_or_default()));
    }

    match plan {
        Err(why) => words_in(ui, &format!("It can't be taken. {why}.")),
        Ok(plan) => {
            let note = if plan.notes.is_empty() { "nothing".to_owned() } else { plan.notes.len().to_string() };
            let mut open = true;
            band(ui, "bring-changes", "What is changed", &note, &mut open);
            for note in &plan.notes {
                words_in(ui, &format!("{note}."));
            }
            if plan.notes.is_empty() {
                words_in(ui, "It is taken as it is.");
            }
        }
    }
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::WORD]);
    let off = cx.app.mesh_refusal(tag).or_else(|| read.plan.as_ref().err().cloned());
    let (taken, other, back) = crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| {
        let taken = row.show(Button::new("bring-take", "Bring it in", "Gives it this model, as one step of Undo").tone(Tone::Primary).off(off.as_deref()));
        let other = row.show(Button::new("bring-other", "Another file", "Looks at another file instead"));
        let back = row.show(Button::new("bring-back", "Not this", "Goes back to the ways to start one"));
        (taken, other, back)
    });

    if taken {
        match cx.app.bring_model(tag, read) {
            Ok(_) => {
                cx.app.model_view.mesh = None;
                (desk.refused, desk.brought) = (None, true);
                cx.app.info(format!("{} is its model. Save puts it in your package", read.from));
            }
            Err(why) => desk.said(cx.app, &why),
        }
    } else if back {
        cx.app.model_view.mesh = None;
    } else if other {
        begin(cx, desk, tag);
    } else if take != read.take {
        let again = cx.app.retake_mesh(read, &take);
        show(cx, desk, tag, again);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_said_as_it_is_measured() {
        let size = [2.0, 0.5, 1.5].map(file::units);
        assert_eq!(size_words(size), "2.0 m by 50 cm by 1.5 m");
        assert!(UPS[0].1.starts_with('Y') && UPS[1].1.starts_with('Z'));
    }
}
