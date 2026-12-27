//! The Flocks pane under the picture: every flock of the level, what it is
//! of, and what keeps it from doing what it says.

use ::content::creatures_doc::Flock;
use dear_imgui_rs::Key;

use super::form::thing_menu;
use super::species::called;
use super::{count, title};
use crate::app::creatures::{Change, Pick};
use crate::app::{Action, CreatureAction as Do};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::{bar, feedback, find, menu};
use crate::ui::shell::Cx;

const SEARCH_W: f32 = 180.0;

/// `Gull, birds, up to 8`.
fn note(flock: &Flock) -> String {
    let does = flock.manner().map_or("their own way".to_owned(), |m| m.name.to_lowercase());
    format!("{}, {does}, up to {}", called(&flock.creature), flock.count[1])
}

pub(super) fn show(cx: &mut Cx<'_, '_>, typed: &mut String, naming: &mut Option<Draft<(usize, String)>>) {
    let ui = cx.ui;
    let [w, h] = cx.room;
    let picked = cx.app.desk().creature_selected();
    let mut acts = Vec::new();
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    let none = picked.is_none().then_some("Pick a flock first");
    let copy = Tool::new("flocks-copy", Icon::Duplicate, "Duplicate", "Puts one like it beside it, with an area of its own").off(none);
    if let Some(pick) = picked.filter(|_| copy.show(ui)) {
        acts.push(Do::Copy(pick.flock()));
    }
    bar::next(ui);
    let go = Tool::new("flocks-go", Icon::Fit, "Go to it", "Brings the camera to what is picked").key(Bound::Own("F")).off(none);
    if let Some(pick) = picked.filter(|_| go.show(ui)) {
        acts.push(Do::Frame(pick));
    }
    bar::next(ui);
    let delete = Tool::new("flocks-delete", Icon::Delete, "Delete", "Takes what is picked out").key(Bound::Own("Delete")).off(none);
    if let Some(pick) = picked.filter(|_| delete.show(ui)) {
        acts.push(Do::Remove(pick));
    }
    let from = x + w - space::ICON - SEARCH_W;
    if ui.item_rect_max()[0] + space::WORD < from {
        ui.set_cursor_screen_pos([from, mid(y, size::PANE_TOOLS, size::SEARCH)]);
        field::search(ui, "flocks-find", Tip::new("Search flocks", "Finds a flock by its name or what it is of"), "Search", typed, SEARCH_W);
    }
    end_at(ui, [x, y + size::PANE_TOOLS]);

    let flocks = cx.app.session.flocks().to_vec();
    let search = typed.trim().to_owned();
    let found: Vec<usize> =
        (0..flocks.len()).filter(|f| search.is_empty() || find::fits(&format!("{} {}", title(&flocks[*f], *f), note(&flocks[*f])), &search).is_some()).collect();
    let room = [w, (h - size::PANE_TOOLS).max(1.0)];
    if found.is_empty() {
        let (words, hint) = if flocks.is_empty() {
            ("The level has no flocks", "Drag over the ground to draw where one stays")
        } else {
            ("Nothing matches", "Try the name of a flock or of a creature")
        };
        feedback::empty(ui, "flocks-none", Icon::Creature, words, hint, None, room);
    } else {
        scroll(ui, "##flocks", room, || {
            for f in found {
                let (flock, mine) = (&flocks[f], Pick::Flock(f));
                if let Some(draft) = naming.as_mut().filter(|draft| draft.of.0 == f && draft.of.1 == flock.name) {
                    if let Some(name) = draft.row(ui, "flocks-row-name", size::ROW) {
                        *naming = None;
                        if let Some(name) = name {
                            acts.push(Do::Change { flock: f, change: Change::Name(name), drag: false });
                        }
                    }
                    continue;
                }
                let (id, words, note) = (format!("flocks-{f}"), title(flock, f), note(flock));
                let faults = cx.app.flock_faults(f);
                let does = match faults.split_first() {
                    Some((first, [])) => (*first).to_owned(),
                    Some((first, rest)) => format!("{first}. And {} more", count(rest.len(), "thing")),
                    None => "A flock of the level".to_owned(),
                };
                let icon = if faults.is_empty() { Icon::Creature } else { Icon::Warning };
                let on = picked.is_some_and(|p| p.flock() == f);
                let row = Row::new(&id, &words).list().icon(icon).note(&note).does(&does).selected(on, cx.focused);
                let hit = row.trail_on_hover(Icon::Delete, "Delete", "Takes it out").show(ui);
                if hit.trail || hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
                    acts.push(Do::Remove(mine));
                } else if hit.opened {
                    acts.extend([Do::Select(Some(mine)), Do::Frame(mine)]);
                } else if hit.clicked {
                    acts.push(Do::Select(Some(mine)));
                }
                let mut rename = hit.rename;
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    rename |= MenuRow::new("flocks-row-rename", "Rename").does("Changes the name scripts call the flock").key(Bound::Own("F2")).show(ui);
                    thing_menu(cx, mine);
                }
                if rename {
                    *naming = Some(Draft::new((f, flock.name.clone()), &flock.name));
                    crate::perf::keep_drawing("flock rename");
                }
            }
        });
    }
    cx.actions.extend(acts.into_iter().map(Action::Creature));
}
