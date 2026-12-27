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
use crate::ui::kit::tips;

/// The card, first in its pane.
pub(super) fn background_card(ui: &Ui, app: &mut App, st: &PoseUi) {
    let changed = app.pose.background != Default::default() || app.pose.sky.is_some() || app.pose.level.is_some() || app.pose.spot.is_some();
    let acts = [controls::drawer::Act::button("Reset", "pose-background-reset", ButtonKind::Ghost)
        .off((!changed).then_some("The background is the stage's own"))
        .tip("Back to the default studio background and shadow")];
    let head = controls::CardHead::new("Background").acts(&acts);
    if controls::card(ui, "##pose-background-card", head, || body(ui, app, st)).is_some() {
        app.pose.background = Default::default();
        app.pose.sky = None;
        app.pose.level = None;
        app.pose.spot = None;
    }
}

/// What each of `Kind::ALL` stands the character against.
const KIND_DOES: [&str; 5] = [
    "A plain floor that curves up into a wall",
    "One colour behind the character",
    "A level's sky, all round the character",
    "A place in a level, with that level's light",
    "Nothing behind the character, for a picture to lay over another",
];

fn body(ui: &Ui, app: &mut App, st: &PoseUi) {
    let mut b = app.pose.background;
    let at = Kind::ALL.iter().position(|k| *k == b.kind).unwrap_or(0);
    let labels: Vec<&str> = Kind::ALL.iter().map(|k| k.label()).collect();
    let width = ui.content_region_avail()[0];
    if let Some(i) = controls::choice(ui, "Background", &labels, &KIND_DOES, "pose-background-kind", at, width) {
        b.kind = Kind::ALL[i];
    }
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
                tips::says(ui, "Off, the backdrop's colour alone: no floor and no shadow");
            });
            controls::field_row(ui, "Shadow", "", column, |w| {
                let _off = theme::off_if(ui, no_floor, NO_FLOOR);
                let bar = ValueBar { label: "Strength", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
                controls::value_bar(ui, "pose-background-shadow", &mut b.sweep.shadow, w, bar);
                tips::says(ui, "How dark the shadow under the feet is (0 is none), darkest under each sole");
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
                tips::says(ui, "Pick the map whose sky stands around the character");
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
                tips::says(ui, "Turns the sky about the character, the camera staying where it is");
                ui.same_line_with_spacing(0.0, 8.0);
                let _off = theme::off_if(ui, b.sky_turn.is_none(), "The turn is the sky's own: the way that sees most of it");
                if tips::told(ui, controls::ghost(ui, "Auto", "pose-background-sky-turn-auto"), "Turns the sky back to the way that shows most of it") {
                    b.sky_turn = None;
                }
            });
            if let Some(line) = &st.sky_line {
                controls::note(ui, line, None);
            }
        }
        Kind::Level => level_rows(ui, app, st, &mut b),
        Kind::Transparent => {

            controls::note(ui, "The checker shows transparency; renders leave it out.", None);
        }
    }
    let b = b.clamped();
    if b != app.pose.background {
        app.pose.background = b;
    }
}

/// The Sky and Level backgrounds' map picker: a search, then the source's
/// maps by group (Campaign, Multiplayer, Other;
/// `pose_background::sky_groups`), each by its title over its file name,
/// the one shown marked. A pick shows its sky, or stands the character in
/// its level. One dialog serves both (`level` picks which).
pub(super) fn skies_dialog(ui: &Ui, app: &mut App) {
    maps_dialog(ui, app, false);
    maps_dialog(ui, app, true);
}

fn maps_dialog(ui: &Ui, app: &mut App, level: bool) {
    let picker = if level { &mut app.pose.levels } else { &mut app.pose.skies };
    let mut want = picker.open;
    let mut query = std::mem::take(&mut picker.query);
    let on = if level { app.pose_level_map() } else { app.pose_sky_map() };
    let maps = app.pose_sky_maps();
    let mut picked = None;
    let (title, key) = if level { (LEVELS, "pose-level") } else { (SKIES, "pose-sky") };
    controls::dialog(ui, title, &mut want, [380.0, 320.0], [560.0, 640.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, &format!("{key}-search"), "Search maps", &mut query, width);
        let groups = crate::app::pose_background::sky_groups(&maps, &query);
        if groups.is_empty() {
            crate::ui::states::empty(ui, if maps.is_empty() { "Open a disc or a folder of maps first" } else { "No map matches" });
            return false;
        }
        let rows: usize = groups.iter().map(|g| g.1.len() + 1).sum();
        theme::bounded_list(ui, &format!("##{key}-list"), width, 38.0, rows, 12, || {
            let inner = ui.content_region_avail()[0];
            for (group, names) in &groups {
                theme::list_caption(ui, group);
                for (stem, title) in names {
                    let item = controls::MenuItem::new((), format!("{key}-{stem}"), icon::MAP, *title, format!("{stem}.map"))
                        .current(on.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(stem)));
                    if controls::rich_row(ui, &item, inner) {
                        picked = Some((*stem).to_owned());
                    }
                }
            }
        });
        false
    });
    let picker = if level { &mut app.pose.levels } else { &mut app.pose.skies };
    picker.open = want;
    picker.query = query;
    if let Some(map) = picked {
        picker.open = false;
        let done = if level { app.pose_level_pick(Some(&map)) } else { app.pose_sky_pick(Some(&map)) };
        if let Err(why) = done {
            app.pose.said = Some(Err(why));
        }
    }
}

/// The Level kind's rows: the map and **Change...**, the spots (the World
/// view's target, the scenario's starting locations and camera points, the
/// saved ones), the facing, whether the level lights the character, and
/// saving the spot stood on.
fn level_rows(ui: &Ui, app: &mut App, st: &PoseUi, b: &mut crate::app::pose_background::Background) {
    use crate::app::pose_spots::{Spot, SpotKind};
    let map = app.pose_level_map();
    let title = map.as_deref().map(|m| app.pose_sky_title(m));
    let column = controls::field_column(ui, &[("Level", ""), ("Spot", ""), ("Facing", ""), ("Light", ""), ("Save", "")]);
    controls::field_row(ui, "Level", "", column, |_| {
        controls::readout(ui, title.as_deref().unwrap_or("No map"), Some(theme::TEXT));
        ui.same_line_with_spacing(0.0, 10.0);
        if controls::ghost(ui, "Change\u{2026}", "pose-background-level-change") {
            app.pose.levels.open = true;
        }
        tips::says(ui, "Pick the map whose level the character stands in");
    });
    if let Some(line) = &st.level_line {
        controls::note(ui, line, None);
    }
    let Some(map) = map else { return };
    let on = st.game.spot().cloned();
    let own = st.game.level_spots();
    let saved = app.pose_map_spots_saved(&map);
    let mut picked: Option<Result<Spot, String>> = None;
    controls::field_row(ui, "Spot", "", column, |w| {
        let groups: [(&str, Vec<&Spot>); 3] = [
            ("Starting locations", own.iter().filter(|s| s.kind == SpotKind::Start).collect()),
            ("Camera points", own.iter().filter(|s| s.kind == SpotKind::Camera).collect()),
            ("Saved", saved.iter().collect()),
        ];
        let rows: usize = 1 + groups.iter().filter(|g| !g.1.is_empty()).map(|g| g.1.len() + 1).sum::<usize>();
        theme::bounded_list(ui, "##pose-spot-list", w, 38.0, rows, 6, || {
            let inner = ui.content_region_avail()[0];
            let world = controls::MenuItem::new((), "pose-spot-world".to_owned(), icon::MAP, "From the World view", "The World view's target")
                .current(on.as_ref().is_some_and(|s| s.kind == SpotKind::World));
            if controls::rich_row(ui, &world, inner) {
                picked = Some(app.pose_world_spot(&map));
            }
            for (caption, spots) in &groups {
                if spots.is_empty() {
                    continue;
                }
                theme::list_caption(ui, caption);
                for (i, s) in spots.iter().enumerate() {
                    let at = format!("{:.1}, {:.1}, {:.1}", s.position[0], s.position[1], s.position[2]);
                    let item = controls::MenuItem::new((), format!("pose-spot-{}-{i}", s.kind.name()), icon::MAP, s.name.as_str(), at)
                        .current(on.as_ref().is_some_and(|o| o.kind == s.kind && o.name == s.name));
                    if controls::rich_row(ui, &item, inner) {
                        picked = Some(Ok((*s).clone()));
                    }
                }
            }
        });
    });
    match picked {
        Some(Ok(spot)) => {
            app.pose.spot = Some(spot);
            b.level_facing = None;
        }
        Some(Err(why)) => app.pose.said = Some(Err(why)),
        None => {}
    }
    controls::field_row(ui, "Facing", "", column, |w| {
        let reset = 64.0;
        let mut facing = b.level_facing.or(on.as_ref().map(|s| s.facing)).unwrap_or(0.0);
        let bar = ValueBar { label: "Facing", lo: -180.0, hi: 180.0, decimals: 0, unit: "\u{b0}" };
        if controls::value_bar(ui, "pose-background-level-facing", &mut facing, (w - reset - 8.0).max(80.0), bar) {
            b.level_facing = Some(facing);
        }
        tips::says(ui, "The way the character faces in the level, the camera turning with it");
        ui.same_line_with_spacing(0.0, 8.0);
        let _off = theme::off_if(ui, b.level_facing.is_none(), "The facing is the spot's own");
        if tips::told(ui, controls::ghost(ui, "Spot's", "pose-background-level-facing-auto"), "Turns the character back to the way this spot faces") {
            b.level_facing = None;
        }
    });
    controls::field_row(ui, "Light", "", column, |_| {
        controls::toggle(ui, "Lit by the level", "pose-background-level-light", &mut b.level_light);
        tips::says(ui, "On, the level's light under the spot lights the character; off, the Lighting card's rig");
    });
    controls::field_row(ui, "Save", "", column, |w| {
        let button = 120.0;
        ui.set_next_item_width((w - button - 8.0).max(80.0));
        tips::told(ui, ui.input_text("##pose-spot-name", &mut app.pose.spot_name).hint("Name this spot").build(), "Spot name: what this place in the level is called in the list");
        ui.same_line_with_spacing(0.0, 8.0);
        let _off = theme::off_if(ui, on.is_none() || app.pose.spot_name.trim().is_empty(), "Name the spot first");
        if controls::ghost(ui, "Save this spot", "pose-background-spot-save") {
            if let Some(spot) = &on {
                let spot = Spot { facing: b.level_facing.unwrap_or(spot.facing), ..spot.clone() };
                let name = std::mem::take(&mut app.pose.spot_name);
                match app.pose_spot_save(&map, &spot, &name) {
                    Ok(_) => {
                        b.level_facing = None;
                        app.pose.said = Some(Ok(format!("Saved the spot {name}")));
                    }
                    Err(why) => app.pose.said = Some(Err(why)),
                }
            }
        }
        tips::says(ui, "Keep this spot and facing for this map (pose-spots.json)");
    });
}
