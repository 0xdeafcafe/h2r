//! The package's level coverage, from the same resolution as Levels.

use std::collections::BTreeSet;

use dear_imgui_rs::TableColumnWidth;

use crate::app::changes_disc::MapDiff;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::row::Table;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::mid;
use crate::ui::kit::words;
use crate::ui::screens::parts::facts::band;
use crate::ui::shell::Cx;

const THUMBNAIL: [f32; 2] = [68.0, 40.0];
const LEVEL_ROW: f32 = 52.0;

pub(super) fn draw(cx: &mut Cx<'_, '_>, width: f32, shut: &mut BTreeSet<&'static str>) {
    let ui = cx.ui;
    let view = cx.app.changes_disc();
    let view = match &*view {
        Ok(view) => view,
        Err(why) => {
            if band(ui, shut, "package-sharing-levels-band", "Levels in the package", "") {
                feedback::explain(ui, Level::Warning, why, width);
            }
            return;
        }
    };
    let maps = view.maps.iter().filter(|map| map.count() > 0 || !map.skipped.is_empty());
    let count = words::thousands(maps.clone().count());
    if !band(ui, shut, "package-sharing-levels-band", "Levels in the package", &count) {
        return;
    }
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
    let Some(table) = Table::plain(ui, "package-sharing-levels", 3, [width, 0.0]) else { return };
    table.column("Picture", Some(TableColumnWidth::fixed(THUMBNAIL[0])));
    table.column("Level", Some(TableColumnWidth::stretch(1.0)));
    table.column("Status", Some(TableColumnWidth::fixed(size::ICON)));
    for map in maps {
        table.row(LEVEL_ROW);
        table.cell(0);
        let art = cx.app.campaign_level_picture("halo2", &map.map);
        let picture = art.as_ref().and_then(|art| {
            cx.studio.map_list.picture(cx.gpu, &format!("package-sharing-level/{}", map.map), art)
        });
        if let Some((picture, art)) = picture.zip(art) {
            crate::ui::kit::card::picture::in_well(ui, THUMBNAIL[1], [art.width as f32, art.height as f32], picture);
        } else {
            icon::draw(ui, Icon::Level, ui.cursor_screen_pos());
        }
        table.cell(1);
        let name = cx.app.name_of_map(&map.map);
        let detail = summary(map);
        let tip = Tip::new(&name, &detail).picture(picture);
        let room = ui.content_region_avail()[0];
        words::body(ui, words::fit(ui, &name, room));
        tips::last(ui, &tip);
        words::caption_label(ui, &words::fit(ui, &detail, room));
        tips::last(ui, &tip);
        table.cell(2);
        let status = if !map.skipped.is_empty() { Some(Level::Warning) } else if view.tree && map.count() > 0 { Some(Level::Done) } else { None };
        if let Some(status) = status {
            let [x, y] = ui.cursor_screen_pos();
            icon::draw(ui, status.icon(), [x, mid(y, THUMBNAIL[1], size::ICON)]);
        }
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
