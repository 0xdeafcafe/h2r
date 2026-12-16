//! The tag page's aside (docs/apps/studio/tag-editing.md, "The tag
//! sheet"): the preview, a sound's player, Links and the tag's folded
//! facts, beside the form on a page 1100 points wide and up. Links list
//! one row per destination, its field paths under it
//! (`predicted_resources[1, 5, 9]`), equal rows collapsed to a count.

use dear_imgui_rs::Ui;
use serde_json::Value;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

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
    preview(ui, app, st, t, key, gpu, pictures, sound);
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
) {
    let well = super::preview::Visual::well_height(ui.content_region_avail()[0]);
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
