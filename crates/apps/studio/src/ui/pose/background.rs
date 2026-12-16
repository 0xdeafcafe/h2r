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
        .tip("Back to the default studio background and shadow")];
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
            // With the floor off its swatch and the shadow stay, dimmed, so
            // the rows below hold their place.
            const NO_FLOOR: &str = "The floor is off: Show floor brings it back";
            let no_floor = !b.sweep.floor_shown;
            controls::field_row(ui, "Floor", "", column, |_| {
                {
                    let _off = theme::off_if(ui, no_floor, NO_FLOOR);
                    controls::swatch(ui, "pose-background-floor", &mut b.sweep.floor, "The floor's colour: click to pick");
                }
                ui.same_line_with_spacing(0.0, 10.0);
                controls::toggle(ui, "Show floor", "pose-background-floor-shown", &mut b.sweep.floor_shown);
                ui.set_item_tooltip("Off, the backdrop's colour alone: no floor and no shadow");
            });
            controls::field_row(ui, "Shadow", "", column, |w| {
                let _off = theme::off_if(ui, no_floor, NO_FLOOR);
                let bar = ValueBar { label: "Strength", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
                controls::value_bar(ui, "pose-background-shadow", &mut b.sweep.shadow, w, bar);
                ui.set_item_tooltip("How dark the contact shadow under the feet is (0 is none): dark under each sole, a soft patch falling away from the key light");
            });
            controls::field_row(ui, "Backdrop", "", column, |_| {
                controls::swatch(ui, "pose-background-wall", &mut b.sweep.wall, "The backdrop's colour, where the floor curves up behind: click to pick");
            });
        }
        Kind::Colour => {
            let column = controls::field_column(ui, &[("Presets", ""), ("Custom", "")]);
            controls::field_row(ui, "Presets", "", column, |w| {
                // The chips as one group: on one line while they fit, the
                // whole group wrapping together when they do not.
                let h = theme::control_h();
                let left = ui.cursor_screen_pos()[0];
                let mut used = 0.0;
                for (i, (name, label, colour)) in CHIPS.into_iter().enumerate() {
                    if i > 0 {
                        if used + 4.0 + h <= w {
                            ui.same_line_with_spacing(0.0, 4.0);
                        } else {
                            ui.set_cursor_screen_pos([left, ui.cursor_screen_pos()[1]]);
                            used = 0.0;
                        }
                    }
                    used += if i > 0 { 4.0 + h } else { h };
                    if controls::colour_chip(ui, &format!("pose-background-chip-{name}"), colour, b.colour == colour, label) {
                        b.colour = colour;
                    }
                }
            });
            controls::field_row(ui, "Custom", "", column, |_| {
                controls::swatch(ui, "pose-background-colour", &mut b.colour, "Any colour: click to pick");
                ui.same_line_with_spacing(0.0, 8.0);
                let custom = b.chip().is_none();
                controls::readout(ui, if custom { "In use" } else { "Pick any colour" }, Some(if custom { theme::TEXT } else { theme::DIM }));
            });
        }
        Kind::Sky => {
            let map = app.pose_sky_map().map(|m| app.pose_sky_title(&m));
            let column = controls::field_column(ui, &[("Sky", ""), ("Turn", "")]);
            controls::field_row(ui, "Sky", "", column, |_| {
                controls::readout(ui, map.as_deref().unwrap_or("No map"), Some(theme::TEXT));
                ui.same_line_with_spacing(0.0, 10.0);
                if controls::ghost(ui, "Change\u{2026}", "pose-background-sky-change") {
                    app.pose.skies.open = true;
                }
                ui.set_item_tooltip("Pick the map whose sky stands around the character");
            });
            // The turn as drawn: the sky's own best way until one is set.
            let auto = st.game.sky_auto_turn();
            controls::field_row(ui, "Turn", "", column, |w| {
                let reset = 64.0;
                let mut turn = b.sky_turn.or(auto).unwrap_or(0.0);
                let bar = ValueBar { label: "Turn", lo: -180.0, hi: 180.0, decimals: 0, unit: "\u{b0}" };
                if controls::value_bar(ui, "pose-background-sky-turn", &mut turn, (w - reset - 8.0).max(80.0), bar) {
                    b.sky_turn = Some(turn);
                }
                ui.set_item_tooltip("Turns the sky about the character, the camera staying where it is");
                ui.same_line_with_spacing(0.0, 8.0);
                let _off = theme::off_if(ui, b.sky_turn.is_none(), "The turn is the sky's own: the way that sees most of it");
                if controls::ghost(ui, "Auto", "pose-background-sky-turn-auto") {
                    b.sky_turn = None;
                }
            });
            if let Some(line) = &st.sky_line {
                controls::note(ui, line, None);
            }
        }
        Kind::Transparent => {
            controls::note(ui, "The checker shows transparency; renders leave it out.", None);
        }
    }
    let b = b.clamped();
    if b != app.pose.background {
        app.pose.background = b;
    }
}

/// The Sky background's map picker: a search, then the source's maps by
/// group (Campaign, Multiplayer, Other; `pose_background::sky_groups`),
/// each by its title over its file name, the one shown marked. A pick
/// shows its sky.
pub(super) fn skies_dialog(ui: &Ui, app: &mut App) {
    let mut want = app.pose.skies.open;
    let mut query = std::mem::take(&mut app.pose.skies.query);
    let on = app.pose_sky_map();
    let maps = app.pose_sky_maps();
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
                for (stem, title) in names {
                    let item = controls::MenuItem::new((), format!("pose-sky-{stem}"), icon::MAP, *title, format!("{stem}.map"))
                        .current(on.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(stem)));
                    if controls::rich_row(ui, &item, inner) {
                        picked = Some((*stem).to_owned());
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
