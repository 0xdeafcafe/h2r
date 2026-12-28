//! Explicit Halo 1 / Halo 3 queries use tag.search's converted catalog.
//! A converted tag opens from the same list as other results and takes
//! its source level and dependency check to the shared Bring dialog.
use crate::ui::kit::bar::action_group;
use crate::ui::kit::words;
use crate::app::{
    App,
    cross_game::{Availability, Candidate, Discovery},
};

use crate::ui::kit::{
    button::{Button, Tone}, feedback::{self, Level}, icon::Icon, menu::{self, MenuRow}, row::{Row, Rows},
    tips, tokens::size,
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
        self.selected = next;
        let enter = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS)
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            && ui.is_key_pressed(Key::Enter);
        let mut open = enter.then_some(self.selected);
        Rows::default().scroll(ui, "##matches", [0.0, 0.0], || {
            if keyboard {
                let top = next as f32 * size::row();
                if top < ui.scroll_y() || top + size::row() > ui.scroll_y() + ui.content_region_avail()[1] {
                    ui.set_scroll_y(top);
                }
            }
            for i in dear_imgui_rs::ListClipper::new(result.hits.len()).items_height(size::row()).begin(ui).iter() {
                let hit = &result.hits[i];
                let name = crate::app::tag_tree::leaf(&hit.key.path).replace('_', " ");
                let state = match hit.availability {
                    Availability::InScenario => "Here",
                    Availability::Available => "Add",
                    Availability::CheckRequired => "Check",
                    Availability::Blocked => "Blocked",
                };
                let does = format!("{} · {}", hit.key.path, hit.reason);
                let off = reason(app, hit);
                let id = format!("converted-hit-{i}");
                let row = Row::new(&id, &name)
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
                if row.opened {
                    open = Some(i);
                }
                if let Some(_menu) = menu::context(ui, &id, &row.at) {
                    let label = if hit.here { "Open tag" } else { "Bring into level…" };
                    if MenuRow::new("converted-open", label).off(off.as_deref()).show(ui) {
                        next = i;
                        open = Some(i);
                    }
                    if MenuRow::new("converted-copy", "Copy path").icon(Icon::Copy).show(ui) {
                        crate::ui::console::copy_text(ui, &::workspace::edits::key_text(&hit.key));
                    }
                }
            }
        });
        self.selected = next;
        if let Some(hit) = open.and_then(|i| result.hits.get(i)) {
            if let Some(why) = reason(app, hit) {
                app.info(why);
            } else if hit.here {
                let level = app.loaded_map().map(str::to_owned);
                super::open_editor(app, &crate::app::graph::Address::tag(&hit.key).to_string(), level.as_deref());
            } else {
                crate::ui::bring::from_levels(app, &::workspace::edits::key_text(&hit.key), &hit.maps.iter().cloned().collect::<Vec<_>>());
            }
        }
    }
}

fn reason(app: &App, hit: &Candidate) -> Option<String> {
    if hit.here {
        None
    } else if hit.availability == Availability::Blocked {
        Some(crate::plain::shown(&hit.reason).into_owned())
    } else {
        app.loaded_map().is_none().then(|| "Open a level to check what the tag needs".to_owned())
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
}
