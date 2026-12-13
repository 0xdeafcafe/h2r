//! The structure BSP's bench (docs/apps/studio/benches.md, G1): the level's
//! World lens of an `sbsp` is a summary of what the structure holds, and
//! **Frame scenario**; the raw form is the Fields lens.

use dear_imgui_rs::Ui;
use geometry_edit::areas;
use tags::repo::TagKey;

use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::WholeAction;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::controls;

/// A library tag may refer to a different level. Do not match just its
/// leaf or silently edit the first BSP in the current scenario.
fn structure<'a>(groups: &'a [areas::BspGroup], key: &TagKey) -> Option<&'a areas::BspGroup> {
    let mut matching = groups.iter().filter(|g| g.name.eq_ignore_ascii_case(&key.path));
    let group = matching.next()?;
    matching.next().is_none().then_some(group)
}

/// The rows of the summary: `(label, value)`.
pub(super) fn rows(app: &mut App, key: &TagKey) -> Vec<(&'static str, String)> {
    let groups = app.bsp_groups();
    let geoms = app.bsp_geoms();
    let mine = structure(&groups, key);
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
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut out = vec![
        ("Clusters", plural(clusters, "cluster", "clusters")),
        ("Instanced geometry", plural(instances, "definition", "definitions")),
        ("Faces", areas::faces_label(faces)),
    ];
    out.push((
        "Bounds",
        if lo[0] <= hi[0] {
            format!("{:.0} x {:.0} x {:.0} units", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2])
        } else {
            "not read yet".to_owned()
        },
    ));
    out
}

/// The bench: the rows, then **Frame scenario**.
pub(super) fn draw(ui: &Ui, app: &mut App, key: &TagKey, actions: &mut Vec<Action>) {
    let groups = app.bsp_groups();
    let Some(group) = structure(&groups, key) else {
        ui.text_wrapped("This structure is unavailable in the open scenario. Open its source map to edit geometry.");
        return;
    };
    let rows = rows(app, key);
    for (label, value) in &rows {
        theme::kv(ui, label, value);
    }
    ui.spacing();
    let read_only = !group.clusters.iter().any(|c| c.local);
    let reason = read_only.then_some("This structure has no editable clusters in the open scenario");
    if controls::primary_action_off(ui, "Edit geometry", "bsp-open-geometry", reason)
        && app.choose_level_tab(LevelTab::Geometry)
        && app.bsp.whole.as_ref().is_none_or(|whole| whole.tag != group.tag)
    {
        actions.push(Action::Bsp(BspAction::Whole(WholeAction::Open {
            tag: Some(group.tag),
            instances: false,
        })));
    }
    if let Some(reason) = reason {
        ui.text_disabled(reason);
    }
    if controls::action(ui, "Frame scenario", "bsp-frame") {
        super::frame::show_map(app);
        actions.push(Action::FrameAll);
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
        assert_eq!(structure(&groups, &key).unwrap().tag, map::TagId(2));
        assert!(structure(&groups[..1], &key).is_none());
        assert!(structure(&[group(2, &key.path), group(3, &key.path)], &key).is_none());
    }

    #[test]
    fn a_summary_of_nothing_read_says_so() {
        let mut app = App::new();
        let key = TagKey::new(map::FourCC(*b"sbsp"), "levels\\a\\a");
        let rows = rows(&mut app, &key);
        assert_eq!(rows[0], ("Clusters", "0 clusters".to_owned()));
        assert_eq!(rows.last().unwrap(), &("Bounds", "not read yet".to_owned()));
    }
}
