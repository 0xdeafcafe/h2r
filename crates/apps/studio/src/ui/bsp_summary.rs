//! Structure facts and the route into World Geometry. The document bar
//! already identifies the structure and offers Form and Bytes.

use dear_imgui_rs::Ui;
use geometry_edit::areas;
use tags::repo::TagKey;

use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::WholeAction;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::{bar, form, layout};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};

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
            "This structure is outside the open level",
            "Open the map that holds this structure, or pick one of \
             this level's structures in Geometry."
                .to_owned(),
        ),
        Missing::Many(n) => (
            "More than one structure has this path",
            format!("{n} of the open level's structures share it, so ick will not guess which to edit. Pick one in Geometry."),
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
            "world units",
            if lo[0] <= hi[0] {
                format!("{:.0} x {:.0} x {:.0}", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2])
            } else {
                "None: no cluster geometry was read".to_owned()
            },
        ),
    ]
}

/// Never ask Geometry to edit a guessed match. Read-only structures can
/// still be inspected and the level can still be framed.
pub(super) fn draw(ui: &Ui, app: &mut App, key: &TagKey, actions: &mut Vec<Action>) {
    let groups = app.bsp_groups();
    let found = lookup(&groups, key);
    layout::column(ui, |column| {
        column.gap(space::GROUP);
        let (label, does) = route(ui, found, column);
        column.put(|_| controls(ui, app, found.ok(), actions, label, does));
        if found.is_ok() {
            column.put(|_| facts(ui, app, key));
        }
    });
}

fn route(
    ui: &Ui, found: Result<&areas::BspGroup, Missing>, column: &mut layout::Column<'_>,
) -> (&'static str, &'static str) {
    match found {
        Err(missing) => {
            let (title, detail) = missing_words(missing);
            column.put(|width| feedback::explain(ui, Level::Warning, &format!("{title}. {detail}"), width));
            ("Show level structures", "Opens Geometry to choose a structure from the open level")
        }
        Ok(group) if !group.clusters.iter().any(|c| c.local) => {
            column.put(|width| feedback::explain(ui, Level::Info, &read_only_words(group.clusters.len()), width));
            ("Show in Geometry", "Shows this structure in the World for inspection")
        }
        _ => ("Edit geometry", "Opens this structure in the World with Geometry selected"),
    }
}

fn controls(ui: &Ui, app: &mut App, found: Option<&areas::BspGroup>, actions: &mut Vec<Action>, label: &str, does: &str) {
    let off = app.world_tool_off(WorldTool::Geometry);
    bar::action_group_spaced(ui, space::GROUP, |row| {
        if row.show(Button::new("bsp-open-geometry", label, does).tone(Tone::Primary).off(off.as_deref())) {
            match app.open_world().and_then(|()| app.take_world_tool(WorldTool::Geometry)) {
                Err(why) => app.error(why),
                Ok(()) => {
                    if let Some(group) = found
                        && app.bsp.whole.as_ref().is_none_or(|whole| whole.tag != group.tag)
                    {
                        actions.push(Action::Bsp(BspAction::Whole(WholeAction::Open { tag: Some(group.tag), instances: false })));
                    }
                }
            }
        }
        let no_level = (!app.session.is_open()).then_some("Open a level first");
        if row.show(Button::new("bsp-frame", "Frame level", "Fits the whole level in the World").off(no_level)) {
            match app.open_world() {
                Ok(()) => actions.push(Action::FrameAll),
                Err(why) => app.error(why),
            }
        }
    });
}

fn facts(ui: &Ui, app: &mut App, key: &TagKey) {
    let rows = rows(app, key);
    let labels: Vec<(&str, &str)> = rows.iter().map(|(l, u, _)| (*l, *u)).collect();
    let label_width = form::layout::section_column(ui, &labels);
    layout::column(ui, |column| {
        column.gap((size::PROPERTY - size::field()).max(0.0));
        for (label, unit, value) in &rows {
            let unread = value.starts_with("None:");
            column.put(|_| {
                form::layout::fact_row(ui, label, if unread { "" } else { unit }, value, label_width, unread.then_some(theme::DIM));
            });
        }
    });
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
        assert_eq!(title, "This structure is outside the open level");
        assert!(detail.contains("Geometry"));
        let (title, detail) = missing_words(Missing::Many(2));
        assert_eq!(title, "More than one structure has this path");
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
        assert_eq!(rows.last().unwrap(), &("Bounds", "world units", "None: no cluster geometry was read".to_owned()));
    }
}
