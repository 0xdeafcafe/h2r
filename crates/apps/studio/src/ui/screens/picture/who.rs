//! Who sees what is painted: the open level alone, or every level that has
//! the picture (docs/apps/studio/design/picture.md, "Who sees it").

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::picture_levels::Changes;
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::{opens, words_in};

const DOES: &str = "Which levels have what you paint. What is saved of it already goes with the choice";

/// Why the one that is asked for cannot be had.
fn off(is: &Changes) -> Option<&'static str> {
    is.level.is_none().then_some("Open a level to keep a change to it alone")
}

fn change(app: &mut App, tag: &str, everywhere: bool) {
    if let Err(why) = app.picture_change_in(tag, everywhere) {
        app.info(why);
    }
}

/// The band.
pub(super) fn draw(ui: &Ui, app: &mut App, open: &mut bool) {
    let Some(tag) = app.pixels.tag.clone() else { return };
    let Some(is) = app.picture_changes(&tag) else { return };
    if !opens(ui, "picture-who", "Who sees it", "", open) {
        return;
    }
    let names = ["This level only", "Every level"];
    let on = usize::from(is.everywhere);
    let tip = Tip::new("Changes", DOES);
    let row = Property { id: "picture-changes", tip, value: names[on], off: off(&is), ..Property::default() };
    let mut to = None;
    row.show(ui, |w, _| {
        to = Combo::new("picture-changes-in", tip, names[on], w).off(off(&is)).choose(ui, &names, on);
    });
    let level = is.level.as_deref().map(|l| app.name_of_map(l));
    let words = match (is.everywhere, level, is.levels) {
        (false, Some(level), _) => format!("{level} gets its own copy. Every other level keeps the game's."),
        (true, _, Some(1)) => "It is in one level.".to_owned(),
        (true, _, Some(n)) => format!("All {n} levels that have it change."),
        _ => "Every level that has it changes.".to_owned(),
    };
    words_in(ui, &words);
    if let Some(n) = to.filter(|n| *n != on) {
        change(app, &tag, n == 1);
    }
}

const ONLY: &str = "Only in this level";

/// How wide [`only`] is.
pub(super) fn only_wide(ui: &Ui) -> f32 {
    (size::CHECK + space::TAB + ui.calc_text_size(ONLY)[0]).ceil()
}

/// The same as a box to tick.
pub(super) fn only(ui: &Ui, app: &mut App) {
    let Some(tag) = app.pixels.tag.clone() else { return };
    let Some(is) = app.picture_changes(&tag) else { return };
    let mut on = !is.everywhere;
    if crate::ui::kit::button::check(ui, "picture-seen-only", &Tip::new(ONLY, DOES), &mut on, false, off(&is)) {
        change(app, &tag, !on);
    }
}
