//! Which game Play plays the level in: this one, or the original Xbox's file
//! of it (docs/apps/studio/xbox-export.md, "Play it as the original has it").
//! One list of rows for every place that offers it. The list beside Play has
//! them through [`beside_play`] alone, so a wider choice of where to play
//! takes [`rows`] in and that call goes.

use dear_imgui_rs::Ui;

use super::kit::menu::{self, MenuRow};
use crate::app::App;
use crate::app::xbox::PlayAs;

/// The row beside Play that opens the choice.
pub(in crate::ui) fn beside_play(ui: &Ui, app: &mut App) {
    menu::sub(ui, "play-as", "Play it as", "This game, or the file the original Xbox gets", None, || rows(ui, app));
}

/// The choice itself, for a list that is open.
pub(in crate::ui) fn rows(ui: &Ui, app: &mut App) {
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
