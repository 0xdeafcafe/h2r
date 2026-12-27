//! File > Export > Original Xbox (docs/apps/studio/xbox-export.md): what the
//! file will have of the level and what it will not, a line for each, before
//! a person says where it goes. What stops it names what to change
//! (`app::xbox`).
use dear_imgui_rs::{ChildFlags, Key, Ui, WindowFlags};

use super::kit::button::Button;
use super::kit::feedback::{self, Level};
use super::kit::menu::{self, Foot, MenuRow};
use super::kit::words;
use super::problems::ProblemsUi;
use super::{controls, file_dialog, states};
use crate::app::App;
use crate::app::frame::Drawer;
use crate::app::xbox::{AREA, PlayAs, State};
use crate::theme;
use crate::ui::kit::tokens as t;
use ::workspace::xbox::{Check, Fate};

const POPUP: &str = "Export for the original Xbox (2004)###xbox-export";
const WIDTH: f32 = 560.0;
/// The most of the work area the rows take before they scroll.
const ROWS: f32 = 0.5;

fn level(fate: Fate) -> Level {
    match fate {
        Fate::Stops => Level::Error,
        Fate::LeftOut => Level::Warning,
        Fate::Turned | Fate::Kept => Level::Info,
    }
}

/// The rows that pick which game Play plays the level in: the World's switch
/// and the list beside Play.
pub(in crate::ui) fn play_as_rows(ui: &Ui, app: &mut App) {
    let (now, off) = (app.plays_as(), app.xbox_export_off());
    for to in PlayAs::ALL {
        let off = off.filter(|_| to == PlayAs::Xbox);
        let row = MenuRow::new(&format!("play-as-{}", to.id()), to.label()).does(to.does()).radio(to == now).off(off).show(ui);
        if row
            && to != now
            && let Err(why) = app.set_plays_as(to)
        {
            app.error(why);
        }
    }
    menu::rule(ui);
    let screen = app.xbox_screen();
    let does = "The size and shape of the original's own picture, with bars round it";
    if MenuRow::new("play-as-screen", "640 by 480, 4:3").does(does).check(screen).off(off).show(ui) {
        app.set_xbox_screen(!screen);
    }
}

/// Why no file is written of what was checked.
fn stopped(check: &Check) -> Option<&'static str> {
    (!check.fits()).then_some("Change what is listed first, then export it again")
}

/// Draws the window while `app.xbox.asks`.
pub(super) fn modal(ui: &Ui, app: &mut App, problems: &mut ProblemsUi) {
    if !app.xbox.asks {
        return;
    }
    if !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let mut shown = true;
    let Some(_modal) = controls::auto_dialog(ui, POPUP, Some(&mut shown)) else {
        if !shown {
            app.leave_xbox_export();
        }
        return;
    };
    let width = controls::dialog_width(ui, WIDTH);
    let off = body(ui, app, width);
    ui.spacing();
    let problems_button = Button::new(
        "xbox-problems",
        "Show in Problems",
        "Lists them in Problems, where each opens what it is about, and checks the level again as you change it",
    )
    .dialog(ui);
    let hit =
        menu::dialog_foot_after(ui, "xbox-export", "Choose where to save\u{2026}", false, off, Some(&problems_button));
    let done = match hit {
        Some(Foot::Does) => save(app),
        Some(Foot::Other) => {
            app.watch_xbox(true);
            app.frame.drawer = Some(Drawer::Problems);
            problems.source = Some(AREA);
            true
        }
        Some(Foot::Leaves) => true,
        None => ui.is_key_pressed(Key::Escape),
    };
    if done {
        app.leave_xbox_export();
        ui.close_current_popup();
    }
}

/// Asks where the file goes and writes it. Whether it was written.
fn save(app: &mut App) -> bool {
    let dialog = file_dialog::FileDialog::new().set_title("Export for the original Xbox").add_filter("Map", &["map"]);
    let Some(path) = dialog.set_file_name(app.xbox_save_name()).save_file() else { return false };
    match app.write_xbox(&path) {
        Ok(_) => true,
        Err(why) => {
            app.error(why);
            false
        }
    }
}

/// What the file is. Why it can't be written yet, if it can't.
fn body(ui: &Ui, app: &App, width: f32) -> Option<&'static str> {
    let made = match app.xbox_state() {
        State::Working => {
            states::loading_step(ui, "Making the level for the original Xbox");
            // Its width as it will be, so the window does not jump.
            ui.dummy([width, 0.0]);
            return Some("The level is being made");
        }
        State::Failed(why) => {
            states::failed(ui, "The level was not made", why);
            ui.dummy([width, 0.0]);
            return Some("The level was not made");
        }
        State::Done(made) => made,
    };
    let room: Vec<String> = made.check.gauges.iter().take(2).map(|g| format!("{}: {}", g.what, g.told())).collect();
    words::paragraph(ui, &room.join("     "), t::LABEL, width);
    if made.check.rows.is_empty() {
        feedback::explain(ui, Level::Done, "All of the level is in it, as it is here", width);
    }
    let tallest = ui.main_viewport().work_size()[1] * ROWS;
    controls::next_popup_size([0.0, 0.0], [f32::MAX, tallest]);
    let inner = width - ui.clone_style().scrollbar_size();
    theme::scroll_region(
        ui,
        "##xbox-rows",
        [width, 0.0],
        WindowFlags::empty(),
        ChildFlags::AUTO_RESIZE_Y,
        "what is not in the file, which scrolls",
        || {
            for fate in Fate::ALL {
                let mut rows = made.check.of(fate).peekable();
                if rows.peek().is_none() {
                    continue;
                }
                theme::section(ui, fate.label());
                for row in rows {
                    feedback::explain(ui, level(fate), &row.told(), inner);
                }
            }
        },
    );
    if made.of_disc {
        let says = "It holds geometry of your own disc, so it goes to your own Xbox and to nobody else. A file beside it says so";
        feedback::explain(ui, Level::Info, says, width);
    }
    stopped(&made.check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::workspace::xbox::{Place, Row};

    #[test]
    fn a_file_with_something_to_change_is_not_offered() {
        let row = |fate| Row { fate, what: "x".into(), why: "y".into(), place: Place::Map };
        let of = |fates: &[Fate]| Check { rows: fates.iter().map(|f| row(*f)).collect(), gauges: Vec::new() };
        assert_eq!(stopped(&of(&[Fate::LeftOut, Fate::Turned, Fate::Kept])), None);
        assert!(stopped(&of(&[Fate::Stops, Fate::Kept])).is_some());
        assert_eq!(Fate::ALL.map(level).map(|l| l == Level::Error), [true, false, false, false]);
    }
}
