//! The tag page's aside (docs/apps/studio/tag-editing.md, "The tag
//! sheet"): the preview, a sound's player, Links and the tag's folded
//! facts, beside the form on a page 1100 points wide and up. Links list
//! one row per destination, its field paths under it
//! (`predicted_resources[1, 5, 9]`), equal rows collapsed to a count.

use dear_imgui_rs::Ui;
use serde_json::Value;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::package_journal::ChangeRef;
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::changes_page::{self, history};
use crate::ui::controls::{self, drawer};
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

struct TagChange {
    change: ChangeRef,
    package_name: String,
    at: String,
    by: String,
}

#[derive(Default)]
pub(super) struct TagHistory {
    changes: Vec<TagChange>,
    errors: Vec<String>,
}

impl TagHistory {
    pub(super) fn read(app: &App, tag: &str) -> Self {
        use ::workspace::journal::Row;

        let mut history = Self::default();
        for package in app.package_summaries().iter() {
            match app.change_list(&package.id) {
                Ok(all) => {
                    for c in all.iter().rev().filter(|c| c.rows.iter().any(|r| match r {
                        Row::Field(f) => f.key.eq_ignore_ascii_case(tag),
                        Row::Patch(p) => p.key.eq_ignore_ascii_case(tag),
                        Row::File(f) => f.item.as_ref().and_then(|i| i.tag.as_deref()).is_some_and(|t| t.eq_ignore_ascii_case(tag)),
                        Row::Item(i) => i.before.iter().chain(&i.after).filter_map(|i| i.tag.as_deref()).any(|t| t.eq_ignore_ascii_case(tag)),
                        Row::Header(_) => false,
                    })) {
                        history.changes.push(TagChange {
                            change: ChangeRef::new(&package.id, c), package_name: package.name.clone(),
                            at: c.at.clone(), by: c.by.clone(),
                        });
                    }
                }
                Err(error) => history.errors.push(format!("{}: {error}", package.name)),
            }
        }
        history.changes.sort_by(|a, b| b.at.cmp(&a.at));
        history
    }

    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.errors.is_empty()
    }

    pub(super) fn draw(&self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if !self.changes.is_empty() {
            let height = theme::row_h() + ui.text_line_height_with_spacing();
            theme::bounded_list(ui, "##tag-journal", 0.0, height, self.changes.len(), 6, || {
                for entry in &self.changes {
                    let c = &entry.change;
                    let id = format!("##tag-history-{}-{}", c.package, c.id);
                    let identity = format!("{} · {}", history::when(&entry.at), history::author(&entry.by));
                    let hit = drawer::Row::new(&id, &c.name).draw(ui);
                    controls::tooltip_data(ui, &[c.name.as_str(), &entry.package_name, &identity]);
                    ui.text_disabled(theme::fit(ui, &format!("{} · {identity}", entry.package_name), ui.content_region_avail()[0]));
                    if hit.clicked {
                        changes_page::open_change(app, &c.package, &c.id);
                    }
                }
            });
        }
        for error in &self.errors {
            let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::ERROR);
            ui.text_wrapped(error);
        }
        if controls::ghost(ui, "Open project history", "open-project-history") {
            actions.push(Action::HistoryWindow(true));
        }
    }
}

/// The aside's parts, top to bottom; `rows` is how many rows a Links kind
/// shows before **Show all**.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut super::TagsUi,
    t: &TagEntry,
    key: &TagKey,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    sound: bool,
    rows: usize,
    actions: &mut Vec<Action>,
) {
    // Budget for Links with one row in each direction, then the
    // History fold and its first two-line entry. Size against the
    // viewport so scrolling never grows the preview under the pointer.
    let room = (ui.window_size()[1] - 240.0).max(72.0);
    preview(ui, app, st, t, key, gpu, pictures, sound, room);
    super::links(ui, app, st, &Address::tag(key), t.id, rows, actions);
    super::more(ui, app, st, t, actions);
}

/// The preview well, and a sound's player under it.
#[allow(clippy::too_many_arguments)]
pub fn preview(
    ui: &Ui,
    app: &mut App,
    st: &mut super::TagsUi,
    t: &TagEntry,
    key: &TagKey,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    sound: bool,
    room: f32,
) {
    let well = super::preview::Visual::well_height(ui.content_region_avail()[0]).min(room);
    st.visual.draw_in_well(ui, app, key, gpu, pictures, "tag-form", well);
    if sound {
        st.sound.draw_compact(ui, app, t.id, t.group.0 == *b"lsnd");
    }
}

/// How many links the tag has, uses and used by, as the Index counts them
/// (the drawer's **Links** button); none while the Index is not ready.
pub fn link_total(app: &mut App, st: &mut super::TagsUi, address: &Address) -> Option<usize> {
    if st.links.as_ref().is_none_or(|(at, data)| at != address || data.is_none()) {
        st.links = Some((address.clone(), crate::api::bench::links_up_to(app, address, 200)));
    }
    let data = st.links.as_ref().and_then(|(_, d)| d.as_ref())?;
    let total: u64 = edge_counts(data).into_iter().filter(|(e, _)| e == "uses" || e == "used by").map(|(_, n)| n).sum();
    Some(total as usize)
}

/// Field paths that differ only in their last index, joined under one:
/// `predicted_resources[1]`, `[5]`, `[9]` read
/// `predicted_resources[1, 5, 9]`. Other paths are listed apart, comma
/// separated, each once.
pub fn join_paths(paths: &[&str]) -> String {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for p in paths {
        let (stem, index) = match p.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
            Some((stem, i)) if !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()) => (stem.to_owned(), Some(i.to_owned())),
            _ => ((*p).to_owned(), None),
        };
        let at = out.iter().position(|(s, _)| *s == stem);
        match (at, index) {
            (Some(k), Some(i)) if !out[k].1.is_empty() => {
                if !out[k].1.contains(&i) {
                    out[k].1.push(i);
                }
            }
            (Some(_), None) => {}
            (_, i) => out.push((stem, i.into_iter().collect())),
        }
    }
    out.into_iter()
        .map(|(stem, list)| if list.is_empty() { stem } else { format!("{stem}[{}]", list.join(", ")) })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The Index's groups as `(edge, count)`.
pub fn edge_counts(data: &Value) -> Vec<(String, u64)> {
    data["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| (g["edge"].as_str().unwrap_or_default().to_owned(), g["count"].as_u64().unwrap_or(0)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_to_one_destination_join_their_indices() {
        assert_eq!(
            join_paths(&["predicted_resources[1]", "predicted_resources[5]", "predicted_resources[9]"]),
            "predicted_resources[1, 5, 9]"
        );
        assert_eq!(join_paths(&["model", "model"]), "model");
        assert_eq!(join_paths(&["model", "attachments[0].type"]), "model, attachments[0].type");
        assert_eq!(join_paths(&["parts[2]", "parts[2]"]), "parts[2]");
    }

    #[test]
    fn the_link_total_counts_uses_and_used_by() {
        let data = serde_json::json!({"groups": [
            {"edge": "uses", "count": 60},
            {"edge": "used by", "count": 7},
            {"edge": "in maps", "count": 3},
        ]});
        let total: u64 = edge_counts(&data).iter().filter(|(e, _)| e == "uses" || e == "used by").map(|(_, n)| n).sum();
        assert_eq!(total, 67);
    }
}
