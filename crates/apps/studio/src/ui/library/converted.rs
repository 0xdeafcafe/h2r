//! Explicit Halo 1 / Halo 3 queries use tag.search's converted catalog.
//! A checked take belongs to one result, source copy, level and package.
use crate::ui::kit::bar::action_group;
use crate::ui::kit::words;
use crate::app::{
    App,
    cross_game::{Availability, Discovery},
    patch_store::bring::Preview,
};
use crate::theme;
use crate::ui::kit::{menu::MenuRow, row::Row, tips, tokens::size};
use dear_imgui_rs::{Key, ListClipper, Ui};

pub(crate) fn game(query: &str) -> Option<&'static str> {
    match crate::api::tag_search_game(query) {
        Some("halo1") => Some("Halo 1"),
        Some("halo3") => Some("Halo 3"),
        _ => None,
    }
}

#[derive(PartialEq)]
struct Search {
    query: String,
    level: Option<String>,
    package: String,
    rev: u64,
}

#[derive(Default)]
pub(crate) struct Results {
    search: Option<Search>,
    found: Option<Result<Discovery, String>>,
    selected: usize,
    donor: String,
    checked: Option<Result<Preview, String>>,
    written: Option<String>,
}

impl Results {
    pub(super) fn shown(&self) -> Vec<String> {
        self.found
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .into_iter()
            .flat_map(|d| &d.hits)
            .map(|c| crate::app::graph::Address::tag(&c.key).to_string())
            .collect()
    }

    fn select(&mut self, i: usize) {
        if self.selected != i {
            self.selected = i;
            self.donor.clear();
            self.checked = None;
            self.written = None;
        }
    }

    pub(crate) fn draw(&mut self, ui: &Ui, app: &mut App, query: &str, title: &str) {
        let key = Search {
            query: query.to_owned(),
            level: app.loaded_map().map(str::to_owned),
            rev: app.session.world_rev(),
            package: app.patch_package(None),
        };
        let _id = ui.push_id("converted");
        action_group(ui, |row| {
            let refresh = row.ghost("Refresh", "refresh");
            if refresh || self.search.as_ref() != Some(&key) {
                *self = Self {
                    found: Some(app.cross_search(query, 120)),
                    search: Some(key),
                    ..Self::default()
                };
            }
            if let Some(Ok(result)) = &self.found {
                let text = format!("{title}   {} of {}", result.hits.len(), result.total);
                row.item(ui.calc_text_size(&text)[0], |ui| words::muted(ui, &text));
            }
        });
        let Some(found) = &self.found else { return };
        let result = match found {
            Ok(d) => d,
            Err(e) => {
                words::wrapped(ui, e);
                return;
            }
        };
        if !result.problems.is_empty() {
            words::coloured(ui,
                theme::ERROR,
                format!("{} catalog issues", result.problems.len()),
            );
            tips::says(ui, result.problems.join(" · "));
        }
        if result.hits.is_empty() {
            words::wrapped(ui, "No converted tags match. Check the conversion or try a shorter name.");
            return;
        }
        let mut next = self.selected;
        if ui.is_window_focused() {
            if ui.is_key_pressed(Key::DownArrow) {
                next = (next + 1).min(result.hits.len() - 1);
            }
            if ui.is_key_pressed(Key::UpArrow) {
                next = next.saturating_sub(1);
            }
        }
        let keyboard = next != self.selected;
        let pitch = size::ROW;
        let height = (ui.content_region_avail()[1] * 0.55).max(pitch * 2.0);
        crate::ui::kit::pane::window::fixed(ui, "##matches", [0., height], || {
            if keyboard {
                ui.set_scroll_y((next as f32 * pitch - height * 0.45).max(0.0));
            }
            for i in ListClipper::new(result.hits.len())
                .items_height(pitch)
                .begin(ui)
                .iter()
            {
                let hit = &result.hits[i];
                let name = crate::app::tag_tree::leaf(&hit.key.path);
                let state = match hit.availability {
                    Availability::InScenario => "Here",
                    Availability::Available => "Add",
                    Availability::CheckRequired => "Check",
                    Availability::Blocked => "Blocked",
                };
                let label = format!("{}  {name}", tags::defs::fourcc_text(hit.key.group));
                let end = ui.cursor_pos()[0] + ui.content_region_avail()[0]
                    - ui.calc_text_size(state)[0];
                let cut =
                    crate::ui::kit::overlay::fit_text(ui, &label, (end - ui.cursor_pos()[0] - 8.).max(1.));
                let does = format!("{} · {}", hit.key.path, hit.reason);
                if Row::from_label(&format!("{cut}##hit{i}")).list().selected(i == next, true)
                    .note(state).does(&does).show(ui).clicked
                {
                    next = i;
                }
                if hit.here {
                    crate::ui::tags::preview::offer(ui, &hit.key, &hit.reason);
                }
            }
        });
        self.select(next);
        let Some(Ok(found)) = &self.found else { return };
        let hit = &found.hits[next];
        let tag = ::workspace::edits::key_text(&hit.key);
        crate::ui::kit::pane::window::inset(ui, "##detail", [0., 0.], || {
            action_group(ui, |row| {
                if row.ghost("Copy", "path") {
                    crate::ui::console::copy_text(ui, &tag);
                }
                tips::says(ui, "Copies the tag's name and kind");
                row.item(ui.calc_text_size(&tag)[0], |ui| words::wrapped(ui, &tag));
            });
            if hit.here {
                if tips::told(ui, crate::ui::kit::button::action(ui, "Open editor", "open"), "Opens the tag in this map") {
                    let level = app.loaded_map().map(str::to_owned);
                    super::open_editor(
                        app,
                        &crate::app::graph::Address::tag(&hit.key).to_string(),
                        level.as_deref(),
                    );
                }
                return;
            }
            words::wrapped(ui, &hit.reason);
            if hit.availability == Availability::Blocked {
                return;
            }
            if self.donor.is_empty() {
                self.donor = hit.maps.first().cloned().unwrap_or_default();
            }
            if hit.maps.len() > 1 {
                if let Some(_c) =
                    tips::told(ui, crate::ui::kit::field::combo(ui, "##source", &self.donor, ui.content_region_avail()[0]), "Source map: the map the tag is taken from")
                {
                    for map in &hit.maps {
                        if MenuRow::from_label(map).mark(map == &self.donor)
                            .does("Takes the tag from this map").show(ui)
                            && self.donor != *map
                        {
                            self.donor = map.clone();
                            self.checked = None;
                            self.written = None;
                        }
                    }
                }
            } else {
                words::muted(ui, format!("From {}", self.donor));
            }
            let Some(level) = app.loaded_map().map(str::to_owned) else {
                words::wrapped(ui, "Open a destination scenario to check dependencies.");
                return;
            };
            if let Some(msg) = &self.written {
                words::wrapped(ui, msg);
                return;
            }
            let pkg = app.patch_package(None);
            words::wrapped(ui, format!("To {level} · {pkg}"));
            if tips::told(ui, crate::ui::kit::button::action(ui, "Check dependencies", "check"), "Lists the other tags it needs and whether this map has them. Writes nothing") {
                self.checked = Some((|| {
                    let maps = app.bring_default_maps()?;
                    let from = app.bring_donor(&hit.key, Some(&self.donor))?;
                    app.bring_preview_take(&pkg, &hit.key, &from, maps)
                })());
            }
            match &self.checked {
                Some(Err(e)) => words::wrapped(ui, e),
                Some(Ok(p)) => {
                    words::wrapped(ui, p.text());
                    if p.ok() && tips::told(ui, crate::ui::kit::button::action(ui, "Write take to package", "write"), "Adds the tag and all it needs to the package named above") {
                        match app.bring_write(p) {
                            Ok(_) => {
                                self.written =
                                    Some(format!("Take written to {pkg}. Build the map to use it."))
                            }
                            Err(e) => self.checked = Some(Err(e)),
                        }
                    }
                }
                None => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_converted_queries_leave_the_local_list() {
        assert_eq!(game("halo 3 minilift"), Some("Halo 3"));
        assert_eq!(game("h1 sky"), Some("Halo 1"));
        assert_eq!(game("halo 2 sky"), None);
        assert_eq!(game("sky"), None);
    }
    #[test]
    fn moving_between_hits_forgets_the_previous_check_and_source() {
        let mut r = Results {
            donor: "halo3_guardian".into(),
            checked: Some(Err("blocked".into())),
            ..Default::default()
        };
        r.select(1);
        assert!(r.donor.is_empty() && r.checked.is_none());
    }
}
