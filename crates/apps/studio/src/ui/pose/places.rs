//! The rows of the Background card for a map's sky and for a level, and the
//! dialog that picks the map (docs/apps/studio/pose-studio.md, "Background").

use super::*;
use crate::app::pose_background::Background;
use crate::ui::kit::bar::{action_group_spaced, action_width};
use crate::ui::kit::tips;
use crate::ui::kit::tokens::space;

/// The Sky kind's rows: the map and **Change...**, and how the sky is turned.
pub(super) fn sky_rows(ui: &Ui, app: &mut App, st: &PoseUi, b: &mut Background) {
    let map = app.pose_sky_map().map(|m| app.pose_sky_title(&m));
    let column = crate::ui::kit::form::layout::field_column(ui, &[("Sky", ""), ("Turn", "")]);
    crate::ui::kit::form::layout::field_row(ui, "Sky", "", column, |_| {
        let title = map.as_deref().unwrap_or("No map");
        action_group_spaced(ui, space::word(), |row| {
            row.item(ui.calc_text_size(title)[0], |ui| crate::ui::kit::words::readout(ui, title, Some(theme::TEXT)));
            if row.ghost("Change\u{2026}", "pose-background-sky-change") {
                app.pose.skies.open = true;
            }
            tips::says(ui, "Pick the map whose sky stands around the character");
        });
    });
    // The turn as drawn: the sky's own best way until one is set.
    let auto = st.game.sky_auto_turn();
    crate::ui::kit::form::layout::field_row(ui, "Turn", "", column, |w| {
        let gap = space::word();
        let reset = action_width(ui, "Auto", ButtonKind::Ghost);
        let field = (w - reset - gap).max(1.0);
        let mut turn = b.sky_turn.or(auto).unwrap_or(0.0);
        let bar = ValueBar { label: "Turn", lo: -180.0, hi: 180.0, decimals: 0, unit: "\u{b0}" };
        crate::ui::kit::bar::action_group_spaced(ui, gap, |row| {
            row.item(field, |ui| {
                if crate::ui::kit::number::value_bar(ui, "pose-background-sky-turn", &mut turn, field, bar) {
                    b.sky_turn = Some(turn);
                }
                tips::says(ui, "Turns the sky about the character, the camera staying where it is");
            });
            row.item(reset, |ui| {
                let _off = crate::ui::kit::touch::disabled::off_if(ui, b.sky_turn.is_none(), "The turn is the sky's own: the way that sees most of it");
                if tips::told(ui, crate::ui::kit::button::ghost(ui, "Auto", "pose-background-sky-turn-auto"), "Turns the sky back to the way that shows most of it") {
                    b.sky_turn = None;
                }
            });
        });
    });
    if let Some(line) = &st.sky_line {
        crate::ui::kit::words::note(ui, line, None);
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
    let lead = if level { "Choose the level behind the character." } else { "Choose a map for the sky." };
    crate::ui::kit::dialog::Dialog::new(title).lead(lead).show(ui, &mut want, |d| {
        let choice = d.body(|| {
            if d.search(&format!("{key}-search"), "Search maps", &mut query) { d.select(0); }
            let groups = crate::app::pose_background::sky_groups(&maps, &query);
            if groups.is_empty() {
                crate::ui::states::empty(ui, if maps.is_empty() { "Open a disc or a folder of maps first" } else { "No map matches" });
                return None;
            }
            let rows: Vec<_> = groups.iter().flat_map(|(group, names)| names.iter().map(move |(stem, title)| (group, *stem, *title))).collect();
            let current = rows.iter().position(|(_, stem, _)| on.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(stem))).unwrap_or_default();
            let mut at = d.cursor(rows.len(), current);
            d.list(&format!("##{key}-list"), rows.len(), false, || {
                for (i, (group, stem, title)) in rows.iter().enumerate() {
                    let id = format!("{key}-{stem}");
                    let row = crate::ui::kit::row::Row::new(&id, title).of(group).does("Uses this map");
                    if d.pick(row, at == i) { at = i; }
                }
            });
            d.select(at);
            Some(rows[at].1.to_owned())
        });
        let answer = d.action(key, "Choose", false, choice.is_none().then_some("Find a map first"));
        if answer == Some(true) { picked = choice; }
        answer.is_some()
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
pub(super) fn level_rows(ui: &Ui, app: &mut App, st: &PoseUi, b: &mut Background) {
    use crate::app::pose_spots::{Spot, SpotKind};
    let map = app.pose_level_map();
    let title = map.as_deref().map(|m| app.pose_sky_title(m));
    let column = crate::ui::kit::form::layout::field_column(ui, &[("Level", ""), ("Spot", ""), ("Facing", ""), ("Light", ""), ("Save", "")]);
    crate::ui::kit::form::layout::field_row(ui, "Level", "", column, |_| {
        let title = title.as_deref().unwrap_or("No map");
        action_group_spaced(ui, space::word(), |row| {
            row.item(ui.calc_text_size(title)[0], |ui| crate::ui::kit::words::readout(ui, title, Some(theme::TEXT)));
            if row.ghost("Change\u{2026}", "pose-background-level-change") {
                app.pose.levels.open = true;
            }
            tips::says(ui, "Pick the map whose level the character stands in");
        });
    });
    if let Some(line) = &st.level_line {
        crate::ui::kit::words::note(ui, line, None);
    }
    let Some(map) = map else { return };
    let on = st.game.spot().cloned();
    let own = st.game.level_spots();
    let saved = app.pose_map_spots_saved(&map);
    let mut picked: Option<Result<Spot, String>> = None;
    crate::ui::kit::form::layout::field_row(ui, "Spot", "", column, |w| {
        let groups: [(&str, Vec<&Spot>); 3] = [
            ("Starting locations", own.iter().filter(|s| s.kind == SpotKind::Start).collect()),
            ("Camera points", own.iter().filter(|s| s.kind == SpotKind::Camera).collect()),
            ("Saved", saved.iter().collect()),
        ];
        let rows: usize = 1 + groups.iter().filter(|g| !g.1.is_empty()).map(|g| g.1.len() + 1).sum::<usize>();
        crate::ui::kit::pane::window::bounded(ui, "##pose-spot-list", w, 38.0, rows, 6, || {
            let inner = ui.content_region_avail()[0];
            let world = crate::ui::kit::menu::rich::MenuItem::new((), "pose-spot-world".to_owned(), icon::MAP, "From the World view", "The World view's target")
                .current(on.as_ref().is_some_and(|s| s.kind == SpotKind::World));
            if crate::ui::kit::menu::rich::rich_row(ui, &world, inner) {
                picked = Some(app.pose_world_spot(&map));
            }
            for (caption, spots) in &groups {
                if spots.is_empty() {
                    continue;
                }
                crate::ui::kit::disclosure::list_caption(ui, caption);
                for (i, s) in spots.iter().enumerate() {
                    let at = format!("{:.1}, {:.1}, {:.1}", s.position[0], s.position[1], s.position[2]);
                    let item = crate::ui::kit::menu::rich::MenuItem::new((), format!("pose-spot-{}-{i}", s.kind.name()), icon::MAP, s.name.as_str(), at)
                        .current(on.as_ref().is_some_and(|o| o.kind == s.kind && o.name == s.name));
                    if crate::ui::kit::menu::rich::rich_row(ui, &item, inner) {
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
    crate::ui::kit::form::layout::field_row(ui, "Facing", "", column, |w| {
        let gap = space::word();
        let reset = action_width(ui, "Spot's", ButtonKind::Ghost);
        let field = (w - reset - gap).max(1.0);
        let mut facing = b.level_facing.or(on.as_ref().map(|s| s.facing)).unwrap_or(0.0);
        let bar = ValueBar { label: "Facing", lo: -180.0, hi: 180.0, decimals: 0, unit: "\u{b0}" };
        crate::ui::kit::bar::action_group_spaced(ui, gap, |row| {
            row.item(field, |ui| {
                if crate::ui::kit::number::value_bar(ui, "pose-background-level-facing", &mut facing, field, bar) {
                    b.level_facing = Some(facing);
                }
                tips::says(ui, "The way the character faces in the level, the camera turning with it");
            });
            row.item(reset, |ui| {
                let _off = crate::ui::kit::touch::disabled::off_if(ui, b.level_facing.is_none(), "The facing is the spot's own");
                if tips::told(ui, crate::ui::kit::button::ghost(ui, "Spot's", "pose-background-level-facing-auto"), "Turns the character back to the way this spot faces") {
                    b.level_facing = None;
                }
            });
        });
    });
    crate::ui::kit::form::layout::field_row(ui, "Light", "", column, |_| {
        crate::ui::kit::button::flip_setting(ui, "Lit by the level", "pose-background-level-light", &mut b.level_light);
        tips::says(ui, "On, the level's light under the spot lights the character; off, the Lighting card's rig");
    });
    crate::ui::kit::form::layout::field_row(ui, "Save", "", column, |w| {
        let gap = space::word();
        let button = action_width(ui, "Save this spot", ButtonKind::Ghost);
        let field = (w - button - gap).max(1.0);
        crate::ui::kit::bar::action_group_spaced(ui, gap, |row| {
            row.item(field, |ui| {
                crate::ui::kit::field::TextField::new("pose-spot-name", crate::ui::kit::tips::Tip::new("Spot name", "What this place in the level is called in the list"), "Name this spot", field).show(ui, &mut app.pose.spot_name);
            });
            row.item(button, |ui| {
                let _off = crate::ui::kit::touch::disabled::off_if(ui, on.is_none() || app.pose.spot_name.trim().is_empty(), "Name the spot first");
                if crate::ui::kit::button::ghost(ui, "Save this spot", "pose-background-spot-save") {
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
        });
    });
}
