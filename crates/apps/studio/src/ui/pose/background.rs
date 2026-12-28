//! The Light and background pane's **Background** card (docs/apps/studio/pose-studio.md,
//! "Background"): the kind's switch (Studio, Colour, Sky, Level, Transparent),
//! then the kind's rows: the sweep's floor and backdrop colours, its Floor
//! switch and its contact shadow; the Colour's swatch and chips; the Sky's
//! map and **Change...** (the map picker, [`skies_dialog`]); the Level's map,
//! spots, facing, light and saving a spot ([`level_rows`]); a line for
//! Transparent. Every control sets `app.pose.background`
//! (`app::pose_background`), as `pose.background` does.

use super::*;
use crate::app::pose_background::{CHIPS, Kind};
use crate::ui::kit::bar::action_group_spaced;
use crate::ui::kit::button::switch_width;
use crate::ui::kit::tips;
use crate::ui::kit::tokens::space;

/// The card, first in its pane.
pub(super) fn background_card(ui: &Ui, app: &mut App, st: &PoseUi) {
    let changed = app.pose.background != app.model_view.backdrop.background() || app.pose.placed();
    let reset = action_group_spaced(ui, space::icon(), |row| {
        let hit = row.action_off("Reset background", "pose-background-reset", (!changed).then_some("The background matches the preview"));
        tips::says(ui, "Returns to the preview backdrop");
        hit
    });
    body(ui, app, st);
    if reset {
        app.pose.background = app.model_view.backdrop.background();
        app.pose.unplace();
    }
}

/// The kinds the card offers. A sky and a level are another map's, and a page
/// holds the open one alone.
const KINDS: &[Kind] = if cfg!(feature = "native") { &Kind::ALL } else { &[Kind::Grid, Kind::Studio, Kind::Colour, Kind::Level, Kind::Transparent] };

/// What a kind stands the character against.
fn does(kind: Kind) -> &'static str {
    match kind {
        Kind::Grid => "A blue grid in world units",
        Kind::Studio => "A plain floor that curves up into a wall",
        Kind::Colour => "One colour behind the character",
        Kind::Sky => "A level's sky, all round the character",
        Kind::Level => "A place in a level, with that level's light",
        Kind::Transparent => "Nothing behind the character, for a picture to lay over another",
    }
}

impl PoseUi {
    pub(in crate::ui) fn backdrop_row(ui: &Ui, app: &mut App, width: f32) {
        use crate::ui::kit::{field::Combo, menu::MenuRow, tips::Tip};
        let now = app.pose.background.kind;
        Combo::new("rig-backdrop", Tip::new("Background", "Choose what appears behind the character"), now.label(), width)
            .list(ui, || {
                for (i, &kind) in KINDS.iter().enumerate() {
                    if MenuRow::new(&format!("rig-backdrop-{i}"), kind.label()).does(does(kind)).radio(now == kind).show(ui) {
                        app.pose.background.kind = kind;
                    }
                }
            });
    }

    pub(in crate::ui) fn backdrop_colour(ui: &Ui, app: &mut App, width: f32) {
        use crate::ui::kit::{field::Combo, tips::Tip};
        let b = &mut app.pose.background;
        let options: Vec<_> = CHIPS.iter().map(|(_, label, _)| *label).collect();
        let selected = CHIPS.iter().position(|(_, _, colour)| b.colour == *colour);
        let shown = selected.map_or("Custom", |index| options[index]);
        let tip = Tip::new("Backdrop", "Choose a colour behind the character");
        if let Some(i) = Combo::new("rig-backdrop-colour", tip, shown, width)
            .off((b.kind != Kind::Colour).then_some("Choose Colour as the background kind first"))
            .choose(ui, &options, selected.unwrap_or(options.len()))
        {
            b.colour = CHIPS[i].2;
        }
    }
}

fn body(ui: &Ui, app: &mut App, st: &PoseUi) {
    let mut b = app.pose.background;
    let at = KINDS.iter().position(|k| *k == b.kind).unwrap_or(0);
    let labels: Vec<&str> = KINDS.iter().map(|k| k.label()).collect();
    let tips: Vec<&str> = KINDS.iter().map(|k| does(*k)).collect();
    let width = ui.content_region_avail()[0];
    if let Some(i) = crate::ui::kit::tabs::choice(ui, "Background", &labels, &tips, "pose-background-kind", at, width) {
        b.kind = KINDS[i];
    }
    match b.kind {
        Kind::Grid => {},
        Kind::Studio => {
            let column = crate::ui::kit::form::layout::field_column(ui, &[("Floor", ""), ("Shadow", ""), ("Backdrop", "")]);
            // With the floor off its swatch and the shadow stay, dimmed, so
            // the rows below hold their place.
            const NO_FLOOR: &str = "The floor is off: Show floor brings it back";
            let no_floor = !b.sweep.floor_shown;
            crate::ui::kit::form::layout::field_row(ui, "Floor", "", column, |_| {
                action_group_spaced(ui, space::word(), |row| {
                    row.item(crate::ui::kit::tokens::density::control_h(), |ui| {
                        let _off = crate::ui::kit::touch::disabled::off_if(ui, no_floor, NO_FLOOR);
                        crate::ui::kit::colour::field::swatch(ui, "pose-background-floor", &mut b.sweep.floor, "The floor's colour: click to pick");
                    });
                    row.item(switch_width(ui, "Show floor"), |ui| {
                        crate::ui::kit::button::flip_setting(ui, "Show floor", "pose-background-floor-shown", &mut b.sweep.floor_shown);
                        tips::says(ui, "Off, the backdrop's colour alone: no floor and no shadow");
                    });
                });
            });
            crate::ui::kit::form::layout::field_row(ui, "Shadow", "", column, |w| {
                let _off = crate::ui::kit::touch::disabled::off_if(ui, no_floor, NO_FLOOR);
                let bar = ValueBar { label: "Strength", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
                crate::ui::kit::number::value_bar(ui, "pose-background-shadow", &mut b.sweep.shadow, w, bar);
                tips::says(ui, "How dark the shadow under the feet is (0 is none), darkest under each sole");
            });
            crate::ui::kit::form::layout::field_row(ui, "Backdrop", "", column, |_| {
                crate::ui::kit::colour::field::swatch(ui, "pose-background-wall", &mut b.sweep.wall, "The backdrop's colour, where the floor curves up behind: click to pick");
            });
        }
        Kind::Colour => {
            let column = crate::ui::kit::form::layout::field_column(ui, &[("Presets", ""), ("Custom", "")]);
            crate::ui::kit::form::layout::field_row(ui, "Presets", "", column, |_| {
                action_group_spaced(ui, space::icon(), |row| {
                    for (name, label, colour) in CHIPS {
                        if row.item(crate::ui::kit::tokens::density::control_h(), |ui| crate::ui::kit::colour::swatches::colour_chip(ui, &format!("pose-background-chip-{name}"), colour, b.colour == colour, label)) {
                            b.colour = colour;
                        }
                    }
                });
            });
            crate::ui::kit::form::layout::field_row(ui, "Custom", "", column, |_| {
                action_group_spaced(ui, space::word(), |row| {
                    row.item(crate::ui::kit::tokens::density::control_h(), |ui| crate::ui::kit::colour::field::swatch(ui, "pose-background-colour", &mut b.colour, "Any colour: click to pick"));
                    let custom = b.chip().is_none();
                    let text = if custom { "In use" } else { "Pick any colour" };
                    row.item(ui.calc_text_size(text)[0], |ui| crate::ui::kit::words::readout(ui, text, Some(if custom { theme::TEXT } else { theme::DIM })));
                });
            });
        }
        #[cfg(feature = "native")]
        Kind::Sky => places::sky_rows(ui, app, st, &mut b),
        #[cfg(feature = "native")]
        Kind::Level => places::level_rows(ui, app, st, &mut b),
        // A page offers neither.
        #[cfg(not(feature = "native"))]
        Kind::Sky | Kind::Level => {
            let _ = st;
        }
        Kind::Transparent => {

            crate::ui::kit::words::note(ui, "The checker shows transparency; renders leave it out.", None);
        }
    }
    let b = b.clamped();
    if b != app.pose.background {
        app.pose.background = b;
    }
}
