//! The structure BSP's bench (docs/apps/studio/benches.md, G1): the level's
//! World lens of an `sbsp` is a summary of what the structure holds, on the
//! data-view kit (docs/apps/studio/design-standards.md, "Data views"): a
//! page header with **Edit geometry** and **Frame scenario**, the facts in
//! one label column, and a state that says why the geometry cannot be
//! edited here and where to go instead. The raw form is the Tag data tab.

use dear_imgui_rs::Ui;
use geometry_edit::areas;
use tags::repo::TagKey;

use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::WholeAction;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App};
use crate::{theme, ui::kit::button::ButtonKind};
use crate::ui::kit::view_head::HeadAction;
use crate::ui::kit::view_head::PageHead;
use crate::ui::kit::view_head::ViewState;
use crate::ui::kit::tips::Bound;

/// Why a library tag names no one structure of the open scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Missing {
    /// No BSP of the open scenario has its path.
    None,
    /// This many share its path.
    Many(usize),
}

/// The open scenario's structure at `key`'s full path. A library tag may
/// refer to a different level: never match just its leaf, nor take the
/// first of several.
fn lookup<'a>(groups: &'a [areas::BspGroup], key: &TagKey) -> Result<&'a areas::BspGroup, Missing> {
    let matching: Vec<&areas::BspGroup> = groups.iter().filter(|g| g.name.eq_ignore_ascii_case(&key.path)).collect();
    match matching.as_slice() {
        [one] => Ok(one),
        [] => Err(Missing::None),
        many => Err(Missing::Many(many.len())),
    }
}

/// What the page says when the structure is not one of the open
/// scenario's: its title and what to do.
fn missing_words(missing: Missing) -> (&'static str, String) {
    match missing {
        Missing::None => (
            "Not a BSP of the open scenario",
            "Its geometry is read only through the map that holds it. Open that map, or pick one of \
             this scenario's BSPs in Geometry."
                .to_owned(),
        ),
        Missing::Many(n) => (
            "More than one BSP has this path",
            format!("{n} of the open scenario's BSPs share it, so ick will not guess which to edit. Pick one in Geometry."),
        ),
    }
}

/// Why a structure with no cluster of its own in this map is read-only.
fn read_only_words(clusters: usize) -> String {
    let all = match clusters {
        1 => "Its one cluster is".to_owned(),
        n => format!("All {n} of its clusters are"),
    };
    format!("{all} stored in shared.map or another map's cache, which ick shows but never writes. Edit it from the map that owns it.")
}

/// The rows of the summary: `(label, unit, value)`.
pub(super) fn rows(app: &mut App, key: &TagKey) -> Vec<(&'static str, &'static str, String)> {
    let groups = app.bsp_groups();
    let geoms = app.areas.geoms(&app.session);
    let mine = lookup(&groups, key).ok();
    let clusters = mine.map_or(0, |g| g.clusters.len());
    let instances = mine.map_or(0, |g| g.instances.len());
    let faces = mine.map_or(0, areas::BspGroup::faces);
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for g in geoms.iter().filter(|g| !g.is_empty() && mine.is_some_and(|m| m.tag == g.target.tag)) {
        for k in 0..3 {
            lo[k] = lo[k].min(g.min[k]);
            hi[k] = hi[k].max(g.max[k]);
        }
    }
    let plural = |n: usize, one: &str, many: &str| format!("{} {}", crate::ui::kit::words::thousands(n), if n == 1 { one } else { many });
    vec![
        ("Clusters", "", plural(clusters, "cluster", "clusters")),
        ("Instanced geometry", "", plural(instances, "definition", "definitions")),
        ("Faces", "", plural(faces, "face", "faces")),
        (
            "Bounds",
            "wu",
            if lo[0] <= hi[0] {
                format!("{:.0} x {:.0} x {:.0}", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2])
            } else {
                "None: no cluster geometry was read".to_owned()
            },
        ),
    ]
}

/// The bench: the header and its commands, the state when the geometry
/// cannot be edited, then the facts.
pub(super) fn draw(ui: &Ui, app: &mut App, key: &TagKey, actions: &mut Vec<Action>) {
    let groups = app.bsp_groups();
    let found = lookup(&groups, key);
    let read_only = found.ok().filter(|g| !g.clusters.iter().any(|c| c.local)).map(|g| read_only_words(g.clusters.len()));
    let off = match (&found, &read_only) {
        (Err(_), _) => Some("Not a BSP of the open scenario"),
        (Ok(_), Some(_)) => Some("Its clusters are not stored in this map"),
        _ => None,
    };
    let title = key.path.rsplit(['\\', '/']).next().unwrap_or(&key.path);
    let head = [
        HeadAction { text: "Edit geometry", id: "bsp-open-geometry", kind: ButtonKind::Primary, off },
        HeadAction { text: "Frame scenario", id: "bsp-frame", kind: ButtonKind::Secondary, off: None },
    ];
    // Home frames the level only while the World is in front.
    let does = [
        ("Opens this BSP in the World's Geometry tab, to change its surface", Bound::None),
        ("Goes to the World and fits the whole level in the view", Bound::None),
    ];
    let clicked = crate::ui::kit::view_head::page_header_told(ui, &PageHead {
        glyph: theme::type_glyph::tag(key.group),
        title,
        kind: "structure BSP",
        path: &key.path,
        write: None,
        actions: &head,
    }, &does);
    match clicked {
        Some(0) => {
            if let Ok(group) = found
                && app.choose_level_tab(LevelTab::Geometry)
                && app.bsp.whole.as_ref().is_none_or(|whole| whole.tag != group.tag)
            {
                actions.push(Action::Bsp(BspAction::Whole(WholeAction::Open { tag: Some(group.tag), instances: false })));
            }
        }
        Some(1) => {
            super::frame::show_map(app);
            actions.push(Action::FrameAll);
        }
        _ => {}
    }
    let pick = match (found, &read_only) {
        (Err(missing), _) => {
            let (title, detail) = missing_words(missing);
            crate::ui::kit::view_head::view_state(ui, ViewState::NoSource, title, &detail, Some(("Show this scenario's BSPs", "bsp-show-geometry")))
        }
        (Ok(_), Some(why)) => {
            crate::ui::kit::view_head::view_state(ui, ViewState::ReadOnly, "Geometry is read-only here", why, Some(("Show in Geometry", "bsp-show-geometry")))
        }
        _ => false,
    };
    if pick {
        app.choose_level_tab(LevelTab::Geometry);
    }
    if found.is_err() {
        return;
    }
    let rows = rows(app, key);
    let labels: Vec<(&str, &str)> = rows.iter().map(|(l, u, _)| (*l, *u)).collect();
    let column = crate::ui::kit::form::layout::section_column(ui, &labels);
    for (label, unit, value) in &rows {
        let unread = value.starts_with("None:");
        crate::ui::kit::form::layout::fact_row(ui, label, if unread { "" } else { unit }, value, column, unread.then_some(theme::DIM));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_uses_the_full_structure_path_or_stays_closed() {
        let key = TagKey::new(map::FourCC(*b"sbsp"), r"levels\b\room");
        let group = |id, name: &str| areas::BspGroup {
            tag: map::TagId(id),
            name: name.into(),
            label: "room".into(),
            clusters: vec![],
            instances: vec![],
        };
        let groups = [group(1, r"levels\a\room"), group(2, r"levels\B\room")];
        assert_eq!(lookup(&groups, &key).unwrap().tag, map::TagId(2));
        assert_eq!(lookup(&groups[..1], &key).unwrap_err(), Missing::None);
        assert_eq!(lookup(&[group(2, &key.path), group(3, &key.path)], &key).unwrap_err(), Missing::Many(2));
    }

    #[test]
    fn a_structure_that_cannot_be_edited_says_why_and_where_to_go() {
        let (title, detail) = missing_words(Missing::None);
        assert_eq!(title, "Not a BSP of the open scenario");
        assert!(detail.contains("Geometry"));
        let (title, detail) = missing_words(Missing::Many(2));
        assert_eq!(title, "More than one BSP has this path");
        assert!(detail.starts_with("2 of"));
        assert!(read_only_words(1).starts_with("Its one cluster is stored in shared.map"));
        assert!(read_only_words(12).starts_with("All 12 of its clusters are"));
    }

    #[test]
    fn a_summary_of_nothing_read_says_so() {
        let mut app = App::new();
        let key = TagKey::new(map::FourCC(*b"sbsp"), "levels\\a\\a");
        let rows = rows(&mut app, &key);
        assert_eq!(rows[0], ("Clusters", "", "0 clusters".to_owned()));
        assert_eq!(rows.last().unwrap(), &("Bounds", "wu", "None: no cluster geometry was read".to_owned()));
    }
}
