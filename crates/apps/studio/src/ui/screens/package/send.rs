//! **Send to a game**: the level the package is played on, and the game
//! that gets it, Studio's own or the one it is paired with
//! (`package.play`).

use std::collections::BTreeMap;

use dear_imgui_rs::Ui;
use serde_json::{Value, json};

use super::command;
use crate::app::App;
use crate::app::package_doc::method as m;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

pub(super) const LIST: &str = "##package-send-list";
const LIST_W: f32 = size::DIALOG_PREVIEW;
const LIST_ROWS: usize = 14;

/// Prefer the current level unless every applicable item names other maps.
fn initial_map<'a>(
    maps: impl Iterator<Item = &'a String> + Clone,
    open: Option<&str>,
    items: &[Value],
) -> Option<&'a str> {
    let changes = items.iter().filter(|item| item["changes_map"] == true);
    let named = |map: &str| changes.clone().any(|item| {
        item["maps"].as_array().is_some_and(|names| names.iter()
            .filter_map(Value::as_str).any(|n| map.eq_ignore_ascii_case(n)))
    });
    if let Some(current) = open.and_then(|open| maps.clone().find(|m| m.eq_ignore_ascii_case(open)))
        && (named(current) || changes.clone().any(|i| i["maps"].is_string()))
    {
        return Some(current);
    }
    maps.clone().find(|m| named(m)).map(String::as_str)
}

/// Every level here: the disc's, then the Map Pack's.
fn every(app: &App) -> Vec<String> {
    let mut all = app.maps().to_vec();
    all.extend(app.mappack_maps().into_iter().filter(|n| !app.maps().contains(n)));
    all
}

/// A level's name in the game, with its file's when that is another.
fn named(app: &App, map: &str) -> String {
    match app.halo2_card(map).map(|c| c.name.as_str()).filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(map)) {
        Some(name) => format!("{name} ({map})"),
        None => map.to_owned(),
    }
}

/// What the page keeps of its sends.
#[derive(Default)]
pub(super) struct Send {
    /// The level picked for each package.
    picked: BTreeMap<String, String>,
    find: String,
}

impl Send {
    /// The level `read` is sent on without asking.
    pub(super) fn map(&self, app: &App, read: &Value) -> Option<String> {
        let all = every(app);
        let id = read["id"].as_str()?;
        if let Some(map) = self.picked.get(id).filter(|m| all.contains(m)) {
            return Some(map.clone());
        }
        let items = read["items"].as_array().map_or(&[][..], Vec::as_slice);
        initial_map(all.iter(), app.loaded_map(), items).map(str::to_owned)
    }

    /// Why it can't be sent at all.
    pub(super) fn off(app: &App, read: &Value) -> Option<&'static str> {
        if read["on"] != true {
            Some("Turn the package on first")
        } else if app.source().is_none() {
            Some("Open your disc or a folder of levels first")
        } else {
            None
        }
    }

    /// Send it on the level picked last, or ask for one.
    pub(super) fn go(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        if let Some(why) = Self::off(cx.app, read) {
            return cx.app.info(why);
        }
        match self.map(cx.app, read) {
            Some(map) => play(cx, read, &map),
            None => menu::open_below(cx.ui, LIST, false),
        }
    }

    /// The list of levels, while it is open.
    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>, ui: &Ui, read: &Value) {
        let Some(_list) = menu::popup(ui, LIST) else { return };
        let tip = Tip::new("Find a level", "Shows only the levels with these words");
        search(ui, "package-send-find", tip, "Find a level", &mut self.find, LIST_W);
        let find = self.find.trim().to_lowercase();
        let now = self.map(cx.app, read);
        let of = |map: &str| {
            read["items"].as_array().into_iter().flatten().filter_map(|i| i["maps"].as_array()).flatten().any(|m| m.as_str().is_some_and(|m| m.eq_ignore_ascii_case(map)))
        };
        let (own, rest): (Vec<_>, Vec<_>) = every(cx.app)
            .into_iter()
            .map(|map| (named(cx.app, &map), map))
            .filter(|(name, _)| name.to_lowercase().contains(&find))
            .partition(|(_, map)| of(map));
        let mut to = None;
        let rows = (own.len() + rest.len() + 2).clamp(3, LIST_ROWS);
        scroll(ui, "##package-send-rows", [LIST_W, rows as f32 * size::dialog_row()], || {
            if own.is_empty() && rest.is_empty() {
                feedback::empty(ui, "package-send-none", Icon::Search, "No level by that name", "", None, [LIST_W, 2.0 * size::dialog_row()]);
            }
            for (group, maps) in [("It is for these", &own), ("Every other level", &rest)] {
                if maps.is_empty() {
                    continue;
                }
                menu::group(ui, group);
                for (name, map) in maps {
                    let row = MenuRow::new(map, name).icon(Icon::Level).does("Builds the package on this level and plays it");
                    if row.check(now.as_deref() == Some(map)).show(ui) {
                        to = Some(map.clone());
                    }
                }
            }
        });
        if let Some(map) = to {
            self.picked.insert(read["id"].as_str().unwrap_or_default().to_owned(), map.clone());
            play(cx, read, &map);
            ui.close_current_popup();
        }
    }
}

fn play(cx: &mut Cx<'_, '_>, read: &Value, map: &str) {
    command(cx, m::PACKAGE_PLAY, json!({"id": read["id"], "map": map}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_prefers_the_open_map_when_its_scope_allows_it() {
        let maps = ["alpha".to_owned(), "beta".to_owned()];
        let open = Some("ALPHA");
        let everywhere = json!({"changes_map":true, "maps":"all"});
        let beta = json!({"changes_map":true, "maps":["BETA"]});
        let data = json!({"changes_map":false, "maps":"all"});
        assert_eq!(initial_map(maps.iter(), open, &[beta.clone(), everywhere]), Some("alpha"));
        assert_eq!(initial_map(maps.iter(), open, &[data, beta]), Some("beta"));
        let absent = json!({"changes_map":true, "maps":["gamma"]});
        assert_eq!(initial_map(maps.iter(), open, &[absent]), None);
    }
}
