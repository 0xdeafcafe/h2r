//! The Look tab's **Background** card (docs/apps/studio/pose-studio.md,
//! "Background"): the kind's switch (Studio, Colour, Sky, Transparent),
//! then the kind's rows: the sweep's floor and backdrop colours, its Floor
//! switch and its contact shadow; the Colour's swatch and chips; the Sky's
//! map and **Change...** (the map picker, [`skies_dialog`]); a line for
//! Transparent. Every control sets `app.pose.background`
//! (`app::pose_background`), as `pose.background` does.

use super::*;
use crate::app::pose_background::{CHIPS, Kind};

/// The card, first in the Look tab.
pub(super) fn background_card(ui: &Ui, app: &mut App, st: &PoseUi) {
    let changed = app.pose.background != Default::default() || app.pose.sky.is_some();
    let acts = [controls::drawer::Act::button("Reset", "pose-background-reset", ButtonKind::Ghost)
        .off((!changed).then_some("The background is the stage's own"))
        .tip("Back to the studio sweep as it comes")];
    let head = controls::CardHead::new("Background").acts(&acts);
    if controls::card(ui, "##pose-background-card", head, || body(ui, app, st)).is_some() {
        app.pose.background = Default::default();
        app.pose.sky = None;
    }
}

fn body(ui: &Ui, app: &mut App, st: &PoseUi) {
    let mut b = app.pose.background;
    let at = Kind::ALL.iter().position(|k| *k == b.kind).unwrap_or(0);
    let labels: Vec<&str> = Kind::ALL.iter().map(|k| k.label()).collect();
    let width = ui.content_region_avail()[0];
    if let Some(i) = controls::choice(ui, "Background", &labels, "pose-background-kind", at, width) {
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
        Kind::Sky => {
            let map = app.pose_sky_map();
            let column = controls::field_column(ui, &[("Sky", "")]);
            controls::field_row(ui, "Sky", "", column, |_| {
                controls::readout(ui, map.as_deref().unwrap_or("No map"), Some(theme::TEXT));
                ui.same_line_with_spacing(0.0, 10.0);
                if controls::ghost(ui, "Change\u{2026}", "pose-background-sky-change") {
                    app.pose.skies.open = true;
                }
                ui.set_item_tooltip("Pick the map whose sky stands around the character");
            });
            if let Some(line) = &st.sky_line {
                controls::note(ui, line, None);
            }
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

/// The Sky background's map picker: a search, then the source's maps by
/// group (Campaign, Multiplayer, Other; `pose_background::sky_groups`),
/// each named by its map, the one shown marked. A pick shows its sky.
pub(super) fn skies_dialog(ui: &Ui, app: &mut App) {
    let mut want = app.pose.skies.open;
    let mut query = std::mem::take(&mut app.pose.skies.query);
    let on = app.pose_sky_map();
    let maps = app.maps().to_vec();
    let mut picked = None;
    controls::dialog(ui, SKIES, &mut want, [380.0, 320.0], [560.0, 640.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-sky-search", "Search maps", &mut query, width);
        let groups = crate::app::pose_background::sky_groups(&maps, &query);
        if groups.is_empty() {
            crate::ui::states::empty(ui, if maps.is_empty() { "Open a disc or a folder of maps first" } else { "No map matches" });
            return false;
        }
        let rows: usize = groups.iter().map(|g| g.1.len() + 1).sum();
        theme::bounded_list(ui, "##pose-sky-list", width, 38.0, rows, 12, || {
            let inner = ui.content_region_avail()[0];
            for (group, names) in &groups {
                theme::list_caption(ui, group);
                for name in names {
                    let item = controls::MenuItem::new((), format!("pose-sky-{name}"), icon::MAP, *name, format!("{name}'s own sky"))
                        .current(on.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(name)));
                    if controls::rich_row(ui, &item, inner) {
                        picked = Some((*name).to_owned());
                    }
                }
            }
        });
        false
    });
    app.pose.skies.open = want;
    app.pose.skies.query = query;
    if let Some(map) = picked {
        app.pose.skies.open = false;
        if let Err(why) = app.pose_sky_pick(Some(&map)) {
            app.pose.said = Some(Err(why));
        }
    }
}
