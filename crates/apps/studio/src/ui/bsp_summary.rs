//! The structure BSP's bench (docs/apps/studio/benches.md, G1): the level's
//! World lens of an `sbsp` is a summary of what the structure holds, and
//! **Frame in viewport**; the raw form is the Fields lens.

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};
use geometry_edit::areas;
use tags::repo::TagKey;

use crate::app::{Action, App};
use crate::theme;
use crate::ui::controls;

/// The rows of the summary: `(label, value)`.
pub(super) fn rows(app: &mut App, key: &TagKey) -> Vec<(&'static str, String)> {
    let groups = app.bsp_groups();
    let geoms = app.bsp_geoms();
    let mine: Vec<_> = groups.iter().filter(|g| g.name.eq_ignore_ascii_case(&key.path)).collect();
    // A name the map spells another way shows every structure rather than none.
    let mine = if mine.is_empty() { groups.iter().collect() } else { mine };
    let clusters: usize = mine.iter().map(|g| g.clusters.len()).sum();
    let instances: usize = mine.iter().map(|g| g.instances.len()).sum();
    let faces: usize = mine.iter().map(|g| g.faces()).sum();
    let tags: Vec<_> = mine.iter().map(|g| g.tag).collect();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for g in geoms.iter().filter(|g| !g.is_empty() && tags.contains(&g.target.tag)) {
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

/// The bench: the rows, then **Frame in viewport**.
pub(super) fn draw(ui: &Ui, app: &mut App, key: &TagKey, actions: &mut Vec<Action>) {
    let rows = rows(app, key);
    if let Some(_t) = ui.begin_table_with_flags("##bsp-summary", 2, dear_imgui_rs::TableFlags::ROW_BG) {
        let label_w = (ui.content_region_avail()[0] * 0.4).clamp(96.0, 180.0);
        ui.table_setup_column("Row", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(label_w)));
        ui.table_setup_column("Value", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        for (label, value) in &rows {
            ui.table_next_row();
            ui.table_next_column();
            ui.text_colored(theme::DIM, label);
            ui.table_next_column();
            ui.text(controls::fit_text(ui, value, ui.content_region_avail()[0]));
        }
    }
    ui.spacing();
    if controls::action(ui, "Frame in viewport", "bsp-frame") {
        actions.push(Action::FrameAll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_of_nothing_read_says_so() {
        let mut app = App::new();
        let key = TagKey::new(map::FourCC(*b"sbsp"), "levels\\a\\a");
        let rows = rows(&mut app, &key);
        assert_eq!(rows[0], ("Clusters", "0 clusters".to_owned()));
        assert_eq!(rows.last().unwrap(), &("Bounds", "not read yet".to_owned()));
    }
}
