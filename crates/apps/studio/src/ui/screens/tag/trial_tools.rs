//! The rows of a trial that both builds have ([`super::try_it`]): what is
//! fired, the seat, the places of the stage, and the way out.

use dear_imgui_rs::Ui;
use map::TagId;

use crate::app::{App, tag_tree};
use crate::play::try_it::{Kind, Op, Part};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const WAIT: &str = "Wait until it is ready";

/// What starts a trial, and what that does.
pub(super) fn launch_words(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Drive => ("Drive it", "Drive this vehicle in the game"),
        Kind::Fire => ("Try firing…", "Fire this weapon or try its shot in the game"),
        Kind::Damage => ("Try it", "Shoot at this object in the game"),
    }
}

pub(super) fn weapon_to_fire(ui: &Ui, app: &App, gun: &mut Option<TagId>, width: f32) -> Option<TagId> {
    let weapons: Vec<_> = app.shown_tags().tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
    let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
    let selected = gun.and_then(|id| weapons.iter().position(|(tag, _)| *tag == id));
    let tip = Tip::new("Weapon to fire", "Choose a weapon from this level. You leave the vehicle before firing");
    let off = app.pairing.trying.on.is_some().then_some("Leave the current trial first");
    if let Some(n) = Combo::new("trial-gun", tip, selected.map_or("Choose a weapon", |i| names[i]), width)
        .icon(Icon::Weapon).off(off.or(names.is_empty().then_some("This level has no weapons"))).choose(ui, &names, selected.unwrap_or(names.len())) {
        *gun = Some(weapons[n].0);
    }
    gun.filter(|tag| weapons.iter().any(|(t, _)| tag == t))
}

pub(super) fn trial_wait(cx: &mut Cx<'_, '_>, mut dock: Dock<'_>, words: &str, still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2])) {
    let tall = feedback::explained_height(cx.ui, Level::Info, words, dock.rest().width()).max(size::PANE_TOOLS);
    dock.top(tall, |row| feedback::explain(cx.ui, Level::Info, words, row.width()));
    dock.fill(|body| still(cx, body.size()));
}

/// What it is at, whole and at the foot of `over`, on as many lines as it
/// takes. It never takes a press from the picture under it. `clear` is left
/// free under it; a picture too low for it goes without.
pub(super) fn notice(ui: &Ui, over: Area, clear: f32, level: Level, words: &str) {
    let place = notice_place(ui, over, clear, level, words);
    if place.height() < size::MESSAGE_ROW {
        return;
    }
    place.overlay(ui, |area| {
        bar::plate(ui, area.size());
        area.pad(Pad::sides(space::word(), 0.0)).draw(ui, |row| feedback::explain(ui, level, words, row.width()));
    });
}

fn notice_place(ui: &Ui, over: Area, clear: f32, level: Level, words: &str) -> Area {
    let side = space::word();
    let room = over.pad(Pad { bottom: clear, ..Pad::all(side) });
    let width = (feedback::state_width(ui, words) + size::ICON + space::WORD + 1.0).min(room.width());
    let tall = feedback::explained_height(ui, level, words, width - 2.0 * side);
    room.stick(Stick::BottomLeft, [width, tall])
}

/// Why it did not go, whole and at the foot of `over`: nobody has to find a
/// tooltip to read it. `clear` is left free under it, and what has no room
/// scrolls.
pub(super) fn refusal(ui: &Ui, over: Area, clear: f32, why: &str) {
    let side = space::word();
    let mut room = over.pad(Pad { bottom: clear, ..Pad::all(side) });
    if room.height() < size::MESSAGE_ROW {
        room = over;
    }
    let width = (feedback::state_width(ui, &crate::plain::error(why)) + size::ICON + space::WORD + 1.0).min(room.width());
    let tall = feedback::explained_height(ui, Level::Error, why, width - 2.0 * side);
    room.stick(Stick::BottomLeft, [width, tall]).overlay_controls(ui, "##tag-trial-why", |area| {
        bar::plate(ui, area.size());
        area.pad(Pad::sides(side, 0.0)).scroll(ui, "##tag-trial-why-words", |column| {
            column.put(|width| feedback::explain(ui, Level::Error, why, width));
        });
    });
}

pub(super) fn stop_trial(ui: &Ui, kind: Kind, area: Area, live: bool, leaving: bool) -> Option<Op> {
    let (words, does) = if live { (stop_words(kind), "Ends the trial") } else { ("Cancel", "Cancels this trial") };
    let stop = Button::new("tag-try-stop", words, does).key(Bound::Own("Esc")).off(leaving.then_some("The trial is being put away"));
    area.stick(Stick::Right, [stop.natural(ui), size::button()]).draw(ui, |cell| stop.width(cell.width()).show(ui)).unwrap_or(false).then_some(Op::Stop)
}

fn stop_words(kind: Kind) -> &'static str {
    if kind == Kind::Fire { "End trial" } else { "Get out" }
}

pub(super) fn tools(ui: &Ui, app: &App, kind: Kind, width: f32) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| WAIT);
    let stop = Button::new("tag-try-stop", stop_words(kind), "Ends the trial").icon(Icon::Stop).key(Bound::Own("Esc"));
    let mut op = None;
    bar::pane_bar(ui, "tag-try-tools-more", width, stop.natural(ui), |end, room| match end {
        bar::End::Left => {
            let weapons: Vec<_> = app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
            let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
            let on = view.holds.and_then(|id| weapons.iter().position(|(w, _)| *w == id));
            let tip = Tip::new("Weapon", "What is in your hands");
            let shown = on.map_or("Your own", |n| names[n]);
            if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
                op = Some(Op::Again);
            }
            bar::gap(ui);
            let width = (room - size::TOOL - bar::GAP).min(size::FORM_INLINE_MIN).max(size::TOOL);
            if let Some(n) = Combo::new("tag-try-weapon", tip, shown, width).icon(Icon::Weapon).bar().off(off).choose(ui, &names, on.unwrap_or(names.len())) {
                op = Some(Op::Hold(weapons[n].0));
            }
        }
        bar::End::Right => {
            if bar::centred(ui, size::button(), || stop.show(ui)) {
                op = Some(Op::Stop);
            }
        }
    });
    op
}

/// Where you sit in it, when there is more than one place to.
pub(super) fn seat_box(ui: &Ui, app: &App, width: f32) -> Option<Op> {
    let view = &app.pairing.trying;
    if view.seats.len() < 2 {
        return None;
    }
    let names: Vec<_> = view.seats.iter().map(String::as_str).collect();
    let on = view.seat.as_deref().and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
    let tip = Tip::new("Seat", "Where you sit in it");
    let off = view.busy.map(|_| WAIT);
    Combo::new("tag-try-seat", tip, names[on], width).off(off).choose(ui, &names, on).map(|n| Op::Seat(names[n].to_owned()))
}

/// A new one, back on its wheels, or at a part of the stage.
pub(super) fn drive_buttons(ui: &Ui, app: &App) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| WAIT);
    let mut op = None;
    if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
        op = Some(Op::Again);
    }
    let flat = off.or((!view.stage).then_some("There was no room for the stage here"));
    for (id, icon, name, does, command, off) in [
        ("tag-try-upright", Icon::Rotate, "Upright", "Turns it back on its wheels", Op::Upright, off),
        ("tag-try-ramp", Icon::Ramp, "Ramp", "Puts it before the ramp, 30 degrees and open at its end", Op::Go(Part::Ramp), flat),
        ("tag-try-slope", Icon::Raise, "Slope", "Puts it on the slope, 15 degrees", Op::Go(Part::Slope), flat),
        ("tag-try-drop", Icon::Drop, "Drop", "Puts it over a drop", Op::Go(Part::Drop), off),
    ] {
        bar::next(ui);
        let button = Button::new(id, name, does).icon(icon).off(off);
        if bar::centred(ui, size::button(), || button.show(ui)) {
            op = Some(command);
        }
    }
    op
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    #[test]
    fn a_notice_wider_than_the_picture_takes_the_lines_it_needs() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else { return };
        h.draw(|ui| {
            let words = crate::play::pair::GAME_NEVER;
            let tall = |wide: f32| notice_place(ui, Area::here(ui, [wide, 300.0]), 40.0, Level::Info, words).height();
            assert_eq!(tall(1200.0), size::MESSAGE_ROW, "one line where there is room");
            assert!(tall(340.0) > size::MESSAGE_ROW, "more where there is not");
            assert!(tall(240.0) > tall(340.0));
        }).unwrap();
    }
}
