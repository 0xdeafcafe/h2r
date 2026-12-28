//! The package's level coverage, from the same resolution as Levels.

use dear_imgui_rs::TableColumnWidth;

use crate::app::changes_disc::MapDiff;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::row::Table;
use crate::ui::kit::start;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::words;
use crate::ui::shell::Cx;

pub(super) fn draw(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let view = cx.app.changes_disc();
    let view = match &*view {
        Ok(view) => view,
        Err(why) => {
            start::section_note(ui, "Levels in the package", "", width);
            feedback::explain(ui, Level::Warning, why, width);
            return;
        }
    };
    let maps = view.maps.iter().filter(|map| map.count() > 0 || !map.skipped.is_empty());
    start::section_note(ui, "Levels in the package", &words::thousands(maps.clone().count()), width);
    if !view.tree {
        feedback::explain(ui, Level::Info, "Only known levels are listed. Their tags have not been checked.", width);
    }
    for why in &view.errors {
        feedback::explain(ui, Level::Warning, why, width);
    }
    if view.tree && maps.clone().next().is_none() {
        feedback::explain(ui, Level::Info, "It makes no changes to any level.", width);
    }
    let _ = cx.app.campaign_levels_from();
    let Some(table) = Table::plain(ui, "package-sharing-levels", 2, [width, 0.0]) else { return };
    let height = size::row();
    let picture_w = height * 16.0 / 9.0;
    table.column("Picture", Some(TableColumnWidth::fixed(picture_w)));
    table.column("Level", Some(TableColumnWidth::stretch(1.0)));
    for map in maps {
        table.row(height);
        table.cell(0);
        let art = cx.app.campaign_level_picture("halo2", &map.map);
        let picture = art.as_ref().and_then(|art| {
            cx.studio.map_list.picture(cx.gpu, &format!("package-sharing-level/{}", map.map), art)
        });
        if let Some((picture, art)) = picture.zip(art) {
            icon::fitted(ui, picture, [art.width as f32, art.height as f32], [picture_w, height]);
        } else {
            icon::draw(ui, Icon::Level, ui.cursor_screen_pos());
        }
        table.cell(1);
        let name = cx.app.name_of_map(&map.map);
        let detail = summary(map);
        let label = format!("{name} · {detail}");
        words::body(ui, words::fit(ui, &label, ui.content_region_avail()[0]));
        tips::last(ui, &Tip::new(&name, &detail).picture(picture));
    }
}

fn summary(map: &MapDiff) -> String {
    let n = map.count();
    let changes = if n == 1 { "change" } else { "changes" };
    let mut words = format!("{} {changes}", words::thousands(n));
    if !map.skipped.is_empty() {
        words.push_str(&format!(", {} skipped", words::thousands(map.skipped.len())));
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
use dear_imgui_rs::TableColumnWidth;

    use crate::app::changes_disc::SkippedDiff;

    #[test]
    fn skipped_changes_are_not_counted_as_applied() {
        let map = MapDiff {
            skipped: vec![SkippedDiff {
                name: "Paint".into(),
                what: "Colour".into(),
                patch: "paint".into(),
                why: "The tag is missing".into(),
            }],
            ..MapDiff::default()
        };
        assert_eq!(summary(&map), "0 changes, 1 skipped");
    }
}
