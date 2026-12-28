//! Which game Play plays the level in: this one, or the original Xbox's file
//! of it (docs/apps/studio/xbox-export.md, "Play it as the original has it").
//! One list of rows for every place that offers it: the World, and beside
//! Play the wider choice of where to play ([`super::play_on`]).

use dear_imgui_rs::Ui;

use super::kit::menu::{self, MenuRow};
use crate::app::App;
use crate::app::xbox::PlayAs;

/// The choice itself, for a list that is open. A pick brings Play back to
/// this computer from a device it went to.
pub(in crate::ui) fn rows(ui: &Ui, app: &mut App) {
    let (now, off) = (app.plays_as(), app.xbox_export_off());
    let here = app.devices.goes().device.is_none();
    for to in PlayAs::ALL {
        let off = off.filter(|_| to == PlayAs::Xbox);
        let row = MenuRow::new(&format!("play-as-{}", to.id()), to.label()).does(to.does()).radio(here && to == now).off(off).show(ui);
        if row {
            let mut done = app.play_on(None);
            if to != now {
                done = done.and(app.set_plays_as(to));
            }
            if let Err(why) = done {
                app.error(why);
            }
        }
    }
    menu::rule(ui);
    let screen = app.xbox_screen();
    let does = "The size and shape of the original's own picture, with bars round it";
    if MenuRow::new("play-as-screen", "640 by 480, 4:3").does(does).check(screen).off(off).show(ui) {
        app.set_xbox_screen(!screen);
    }
}
