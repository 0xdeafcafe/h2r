//! The Look tab's **Background** card (docs/apps/studio/pose-studio.md,
//! "Background"): the kind's switch (Studio, Colour, Transparent), then
//! the kind's rows: the sweep's floor and backdrop colours, its Floor
//! switch and its contact shadow; the Colour's swatch and chips; a line
//! for Transparent. Every control sets `app.pose.background`
//! (`app::pose_background`), as `pose.background` does.

use super::*;
use crate::app::pose_background::{CHIPS, Kind};

/// The card, first in the Look tab.
pub(super) fn background_card(ui: &Ui, app: &mut App) {
    let changed = app.pose.background != Default::default();
    let acts = [controls::drawer::Act::button("Reset", "pose-background-reset", ButtonKind::Ghost)
        .off((!changed).then_some("The background is the stage's own"))
        .tip("Back to the studio sweep as it comes")];
    let head = controls::CardHead::new("Background").acts(&acts);
    if controls::card(ui, "##pose-background-card", head, || body(ui, app)).is_some() {
        app.pose.background = Default::default();
    }
}

fn body(ui: &Ui, app: &mut App) {
    let mut b = app.pose.background;
    let at = Kind::ALL.iter().position(|k| *k == b.kind).unwrap_or(0);
    let labels: Vec<&str> = Kind::ALL.iter().map(|k| k.label()).collect();
    if let Some(i) = controls::segmented(ui, &labels, "pose-background-kind", at) {
        b.kind = Kind::ALL[i];
    }
    ui.set_item_tooltip("What the character stands against");
    match b.kind {
        Kind::Studio => {
            let column = controls::field_column(ui, &[("Floor", ""), ("Shadow", ""), ("Backdrop", "")]);
            controls::field_row(ui, "Floor", "", column, |_| {
                controls::swatch(ui, "pose-background-floor", &mut b.sweep.floor, "The floor's colour: click to pick");
                ui.same_line_with_spacing(0.0, 10.0);
                controls::toggle(ui, "Shown", "pose-background-floor-shown", &mut b.sweep.floor_shown);
                ui.set_item_tooltip("Off, the backdrop's colour alone: no floor and no shadow");
            });
            if b.sweep.floor_shown {
                controls::field_row(ui, "Shadow", "", column, |w| {
                    let bar = ValueBar { label: "Strength", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
                    controls::value_bar(ui, "pose-background-shadow", &mut b.sweep.shadow, w, bar);
                    ui.set_item_tooltip("How dark the contact shadow under the feet is (0 is none); it falls away from the key light");
                });
            }
            controls::field_row(ui, "Backdrop", "", column, |_| {
                controls::swatch(ui, "pose-background-wall", &mut b.sweep.wall, "The backdrop's colour, where the floor curves up behind: click to pick");
            });
        }
        Kind::Colour => {
            let column = controls::field_column(ui, &[("Colour", "")]);
            controls::field_row(ui, "Colour", "", column, |w| {
                // The swatch, a wider gap, then the chips, wrapping under
                // the swatch when the column is narrow.
                let left = ui.cursor_screen_pos()[0];
                let h = theme::control_h();
                controls::swatch(ui, "pose-background-colour", &mut b.colour, "The colour: click to pick");
                let mut used = h;
                for (i, (name, label, colour)) in CHIPS.into_iter().enumerate() {
                    let gap = if i == 0 { 12.0 } else { 4.0 };
                    if used + gap + h <= w {
                        ui.same_line_with_spacing(0.0, gap);
                        used += gap + h;
                    } else {
                        ui.set_cursor_screen_pos([left, ui.cursor_screen_pos()[1]]);
                        used = h;
                    }
                    if controls::colour_chip(ui, &format!("pose-background-chip-{name}"), colour, b.colour == colour, label) {
                        b.colour = colour;
                    }
                }
            });
        }
        Kind::Transparent => {
            controls::note(ui, "Shown as a checker. Renders keep the background see-through.", None);
        }
    }
    let b = b.clamped();
    if b != app.pose.background {
        app.pose.background = b;
    }
}
