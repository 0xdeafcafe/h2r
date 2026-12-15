//! The character picker and the lip-sync sound's picker: every map's posable objects by map, a search, a pick.

use super::*;

/// Every map's posable objects, a group per map (the one shown first),
/// each by kind and name; the one on the page is marked. While maps are
/// still read a progress line heads the list. The pick, if one was made.
pub(super) fn catalog_list(ui: &Ui, app: &mut App, query: &str, height: f32, id: &str) -> Option<(String, TagId)> {
    let first = app.shown_map_name().map(str::to_owned);
    let on = app.pose.character.as_ref().map(|c| (first.clone(), c.object));
    let cat = app.pose_catalog();
    let (reading, read, total) = (cat.reading(), cat.maps.len(), cat.total);
    let groups = pose_catalog::by_map(&cat.maps, query, first.as_deref());
    if reading {
        crate::ui::states::loading_step(ui, &format!("Reading the maps' characters: {read} of {total}"));
    }
    if groups.is_empty() && !reading {
        crate::ui::states::empty(
            ui,
            if query.trim().is_empty() {
                "No map of the source has an object whose model has a skeleton and an animation graph"
            } else {
                "No character matches"
            },
        );
        return None;
    }
    let mut picked = None;
    // A height of 0 fills what is left of the window.
    let size = if height > 0.0 { [0.0, height.max(80.0)] } else { [0.0, 0.0] };
    theme::fixed_pane(ui, &format!("##{id}-list"), size, || {
        let inner = ui.content_region_avail()[0];
        for g in &groups {
            theme::list_caption(ui, g.map);
            for r in &g.rows {
                let mut four = [b' '; 4];
                for (o, b) in four.iter_mut().zip(r.group.bytes()) {
                    *o = b;
                }
                let (glyph, colour) = theme::type_glyph::tag(FourCC(four));
                let short = r.name.rsplit(['\\', '/']).next().unwrap_or(&r.name);
                let current = on.as_ref().is_some_and(|(m, o)| {
                    *o == r.object && m.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(g.map))
                });
                let item = controls::MenuItem::new((), format!("{id}-{}-{:x}", g.map, r.object.0), glyph, short, r.name.clone())
                    .colour(colour)
                    .current(current);
                if controls::rich_row(ui, &item, inner) {
                    picked = Some((g.map.to_owned(), r.object));
                }
            }
        }
    });
    picked
}

/// Put a picked character on the page and say how it went.
pub(super) fn pick_character(app: &mut App, map: &str, object: TagId) {
    let r = app.pose_pick(map, object).map(|c| format!("{} is on the page", c.name)).map_err(|e| e.to_string());
    said(app, r);
}

/// The picker: a search, then every map's posable objects by map
/// ([`catalog_list`]). A pick opens it.
pub(super) fn characters_dialog(ui: &Ui, app: &mut App) {
    let mut want = app.pose.characters.open;
    let mut query = std::mem::take(&mut app.pose.characters.query);
    let mut picked = None;
    controls::dialog(ui, CHARACTERS, &mut want, [440.0, 320.0], [640.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-character-search", "Search characters", &mut query, width);
        let height = (ui.content_region_avail()[1] - theme::control_h() - 8.0).max(160.0);
        picked = catalog_list(ui, app, &query, height, "pose-character");
        controls::ghost(ui, "Close", "pose-character-close")
    });
    app.pose.characters.open = want;
    app.pose.characters.query = query;
    if let Some((map, object)) = picked {
        app.pose.characters.open = false;
        pick_character(app, &map, object);
    }
}

/// The lip-sync sound's picker: the map's sounds by folder.
pub(super) fn sounds_dialog(ui: &Ui, app: &mut App) {
    let picker = &mut app.pose.sounds;
    let mut want = picker.open;
    let mut query = std::mem::take(&mut picker.query);
    let rows = picker.rows.take();
    let on = app.pose.mouth.sound.as_ref().map(|s| s.0);
    let mut picked = None;
    controls::dialog(ui, SOUNDS, &mut want, [440.0, 320.0], [640.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-sound-search", "Search sounds", &mut query, width);
        let rows = match &rows {
            Some(Ok(rows)) => rows.as_slice(),
            Some(Err(why)) => {
                crate::ui::states::empty(ui, why);
                return controls::ghost(ui, "Close", "pose-sound-close");
            }
            None => &[],
        };
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let shown: Vec<&(TagId, String)> =
            rows.iter().filter(|(_, n)| words.iter().all(|w| n.to_lowercase().contains(w.as_str()))).collect();
        if shown.is_empty() {
            crate::ui::states::empty(ui, if rows.is_empty() { "This map has no sounds" } else { "No sound matches" });
        }
        let folder = |n: &str| n.rsplit_once(['\\', '/']).map_or(String::new(), |(f, _)| f.to_owned());
        let mut count = shown.len();
        count += shown.windows(2).filter(|w| folder(&w[0].1) != folder(&w[1].1)).count() + 1;
        theme::bounded_list(ui, "##pose-sound-list", width, 38.0, count, 10, || {
            let inner = ui.content_region_avail()[0];
            let mut last: Option<String> = None;
            for (id, name) in &shown {
                let f = folder(name);
                if last.as_deref() != Some(f.as_str()) {
                    theme::list_caption(ui, if f.is_empty() { "Sounds" } else { &f });
                    last = Some(f);
                }
                let short = name.rsplit(['\\', '/']).next().unwrap_or(name);
                let item = controls::MenuItem::new((), format!("pose-sound-{:x}", id.0), icon::SOUND, short, name.clone())
                    .current(on == Some(*id));
                if controls::rich_row(ui, &item, inner) {
                    picked = Some(*id);
                }
            }
        });
        controls::ghost(ui, "Close", "pose-sound-close")
    });
    let picker = &mut app.pose.sounds;
    picker.open = want;
    picker.query = query;
    picker.rows = rows;
    if let Some(sound) = picked {
        app.pose.sounds.open = false;
        let r = app.pose_lipsync(sound, 0).map(|w| match w {
            Some(_) => "The mouth follows the sound's lip-sync curve".to_owned(),
            None => "The sound has no lip-sync curve: the mouth stays closed".to_owned(),
        });
        said(app, r);
    }
}

