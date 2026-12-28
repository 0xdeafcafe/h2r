//! Explicit Halo 1 / Halo 3 queries use tag.search's converted catalog.
//! A checked take belongs to one result, source copy, level and package.
use crate::ui::kit::bar::action_group;
use crate::ui::kit::words;
use crate::app::{
    App,
    cross_game::{Availability, Candidate, Discovery},
    patch_store::bring::Preview,
};

use crate::ui::kit::{
    button::{Button, Tone}, feedback::{self, Level}, field::{self, Combo}, menu::MenuRow, row::Row,
    tips::{self, Tip}, tokens::size, touch::scroll,
};
use dear_imgui_rs::{Key, Ui};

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
    donor_search: String,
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
            self.donor_search.clear();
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
            let refresh = row.show(Button::new("refresh", "Refresh", "Searches again for converted tags").tone(Tone::Ghost));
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
        // A selected row expands in place. The source and dependency
        // check belong to that row even when the list is scrolled.
        let Some(found) = self.found.take() else { return };
        match &found {
            Err(why) => feedback::explain(ui, Level::Error, &crate::plain::shown(why), ui.content_region_avail()[0]),
            Ok(result) => self.matches(ui, app, result),
        }
        self.found = Some(found);
    }

    fn matches(&mut self, ui: &Ui, app: &mut App, result: &Discovery) {
        if !result.problems.is_empty() {
            let note = format!("{} sources could not be read", result.problems.len());
            feedback::message(ui, Level::Warning, &note, ui.content_region_avail()[0]);
            tips::says(ui, result.problems.join(" · "));
        }
        if result.hits.is_empty() {
            feedback::empty_state(ui, "", "No matching tags", "Check the conversion or try a shorter name.");
            return;
        }
        let mut next = self.selected;
        if ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS)
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
        {
            if ui.is_key_pressed(Key::DownArrow) {
                next = (next + 1).min(result.hits.len() - 1);
            }
            if ui.is_key_pressed(Key::UpArrow) {
                next = next.saturating_sub(1);
            }
        }
        let keyboard = next != self.selected;
        self.select(next);
        crate::ui::kit::row::Rows::default().scroll(ui, "##matches", [0.0, 0.0], || {
            for (i, hit) in result.hits.iter().enumerate() {
                let name = crate::app::tag_tree::leaf(&hit.key.path).replace('_', " ");
                let state = match hit.availability {
                    Availability::InScenario => "Here",
                    Availability::Available => "Add",
                    Availability::CheckRequired => "Check",
                    Availability::Blocked => "Blocked",
                };
                let does = format!("{} · {}", hit.key.path, hit.reason);
                let row = Row::new(&format!("converted-hit-{i}"), &name)
                    .list()
                    .icon(crate::ui::tags::class::icon(hit.key.group))
                    .selected(i == self.selected, true)
                    .note(state)
                    .does(&does)
                    .show(ui);
                if row.clicked || row.opened {
                    next = i;
                }
                if hit.here {
                    crate::ui::tags::preview::offer(ui, &hit.key, &hit.reason);
                }
                if i == self.selected {
                    if keyboard { ui.set_scroll_here_y(0.25); }
                    self.detail(ui, app, hit);
                }
            }
        });
        self.select(next);
    }

    fn detail(&mut self, ui: &Ui, app: &mut App, hit: &Candidate) {
        let width = ui.content_region_avail()[0];
        let tag = ::workspace::edits::key_text(&hit.key);
        action_group(ui, |row| {
            if hit.here && tips::told(ui, row.action_off("Open", "open", None), "Opens the tag in this level") {
                let level = app.loaded_map().map(str::to_owned);
                super::open_editor(app, &crate::app::graph::Address::tag(&hit.key).to_string(), level.as_deref());
            }
            if row.ghost("Copy", "path") {
                crate::ui::console::copy_text(ui, &tag);
            }
            tips::says(ui, &tag);
        });
        if hit.here { return; }
        if hit.availability == Availability::Blocked {
            feedback::explain(ui, Level::Warning, &crate::plain::shown(&hit.reason), width);
            return;
        }
        if self.donor.is_empty() {
            self.donor = hit.maps.first().cloned().unwrap_or_default();
        }
        if hit.maps.len() > 1 {
            let tip = Tip::new("Source level", "Choose the level to take this tag from");
            Combo::new("source", tip, &app.name_of_map(&self.donor), width).list(ui, || {
                if ui.is_window_appearing() {
                    self.donor_search.clear();
                    ui.set_keyboard_focus_here();
                }
                let width = width.max(200.0);
                let tip = Tip::new("Find a level", "Search by the level name or its map file");
                field::search(ui, "converted-source-find", tip, "Find a level", &mut self.donor_search, width);
                let filter = self.donor_search.trim().to_lowercase();
                let levels: Vec<_> = hit.maps.iter().map(|m| (m, app.name_of_map(m)))
                    .filter(|(m, name)| m.to_lowercase().contains(&filter) || name.to_lowercase().contains(&filter))
                    .collect();
                let enter = ui.is_item_active() && ui.is_key_pressed(Key::Enter);
                let mut picked = None;
                scroll(ui, "##source-levels", [width, levels.len().clamp(1, 12) as f32 * size::dialog_row()], || {
                    if levels.is_empty() { words::muted(ui, "No matching level"); }
                    for (n, (map, name)) in levels.iter().enumerate() {
                        if MenuRow::new(&format!("converted-source-{n}"), name).radio(**map == self.donor).does(map).show(ui)
                            || n == 0 && enter
                        {
                            picked = Some(*map);
                        }
                    }
                });
                if let Some(map) = picked {
                    ui.close_current_popup();
                    if *map != self.donor {
                        self.donor.clone_from(map);
                        self.checked = None;
                        self.written = None;
                    }
                }
            });
        } else {
            words::wrapped(ui, format!("From {}", app.name_of_map(&self.donor)));
        }
        let Some(level) = app.loaded_map().map(|name| app.name_of_map(name)) else {
            words::wrapped(ui, "Open a level to check what the tag needs.");
            return;
        };
        if let Some(msg) = &self.written {
            feedback::explain(ui, Level::Done, msg, width);
            return;
        }
        let pkg = app.patch_package(None);
        words::wrapped(ui, format!("To {level} · {}", app.package_name(&pkg)));
        if tips::told(ui, crate::ui::kit::button::action(ui, "Check dependencies", "check"), "Check what the tag needs before adding it") {
            self.checked = Some((|| {
                let maps = app.bring_default_maps()?;
                let from = app.bring_donor(&hit.key, Some(&self.donor))?;
                app.bring_preview_take(&pkg, &hit.key, &from, maps)
            })());
        }
        match &self.checked {
            Some(Err(e)) => feedback::explain(ui, Level::Error, &crate::plain::shown(e), width),
            Some(Ok(p)) => {
                if let Some(why) = p.problems().first() {
                    feedback::explain(ui, Level::Warning, &crate::plain::shown(why), width);
                    tips::says(ui, p.text());
                    return;
                }
                for (_, reach) in &p.closure {
                    words::wrapped(ui, reach.summary());
                    tips::says(ui, p.text());
                }
                if tips::told(ui, crate::ui::kit::button::action(ui, "Add to package", "write"), "Add this tag and everything it needs") {
                    match app.bring_write(p) {
                        Ok(_) => self.written = Some(format!("Added to {}. Build the level to use it.", app.package_name(&pkg))),
                        Err(e) => self.checked = Some(Err(e)),
                    }
                }
            }
            None => {}
        }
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
