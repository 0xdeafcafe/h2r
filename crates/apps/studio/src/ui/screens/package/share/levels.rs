//! The package's level coverage, from the same resolution as Levels.

use std::collections::BTreeSet;

use crate::app::changes_disc::MapDiff;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::words;
use crate::ui::screens::changes::parts::level;
use crate::ui::screens::parts::facts::band;
use crate::ui::shell::Cx;

pub(super) fn draw(cx: &mut Cx<'_, '_>, width: f32, shut: &mut BTreeSet<&'static str>) {
    let ui = cx.ui;
    if cx.app.changes_reading() {
        if band(ui, shut, "package-sharing-levels-band", "Levels in the package", "") {
            feedback::explain(ui, Level::Info, "Reading what it changes\u{2026}", width);
        }
        return;
    }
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
    let _table = ui.push_id("package-sharing-levels");
    for map in maps {
        let detail = summary(map);
        let status = if !map.skipped.is_empty() { Some(Level::Warning) } else if view.tree && map.count() > 0 { Some(Level::Done) } else { None };
        level(cx, width, &format!("package-sharing-level/{}", map.map), &map.map, &detail, "", status);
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
