use crate::ui::kit::words;
use dear_imgui_rs::TreeNodeFlags;

use crate::ui::kit::form::layout::fact_row;
use crate::ui::kit::form::layout::section_column;
use super::{Ui, icon, theme};
use crate::ui::kit::tips;

/// Draw the read-only Campaign Evolved container inventory.
pub(super) fn inspector(ui: &Ui, view: &campaign_evolved_view::EvolvedView) {
    words::coloured(ui,
        theme::WARN,
        format!("{} Campaign Evolved {}: read only", icon::EYE, view.name),
    );
    let columns = section_column(ui, &[("Mount point", ""), ("Directory", ""), ("Package", "B")]);
    fact_row(ui, "Mount point", "", &view.mount_point, columns, None);
    ui.separator();
    crate::ui::kit::words::group_header(ui, &format!("Container package tree · {} directories", view.directories.len()));
    for (index, (directory, files)) in view.directories.iter().enumerate() {
        let label = if directory.is_empty() { "/" } else { directory };
        let shown = crate::ui::kit::overlay::fit_text(ui, label, ui.content_region_avail()[0].max(40.0));
        let tree = crate::ui::kit::disclosure::tree_node_with_glyph(ui, &format!("evolved-dir-{index}"), &shown, TreeNodeFlags::empty(), None);
        if shown != label { tips::says(ui, label); }
        if let Some(_tree) = tree {
            let columns = section_column(ui, &[("Package", ""), ("Size", "B")]);
            for file in files {
                fact_row(ui, "Package", "", file.path.rsplit('/').next().unwrap_or(&file.path), columns, None);
                fact_row(ui, "Size", "B", &format!("{}", file.size), columns, None);
            }
        }
    }
    ui.separator();
    crate::ui::kit::words::group_header(ui, "Unreal levels");
    words::body(ui, format!(
        "{} .umap  ·  {} .uasset  ·  {} .ubulk",
        view.unreal.umap, view.unreal.uasset, view.unreal.ubulk
    ));
    crate::ui::kit::words::group_header(ui, &format!("Tag sources ({})", view.tags.len()));
    for tag in &view.tags {
        let columns = section_column(ui, &[("Source", ""), ("Class", ""), ("Asset", "B"), ("Bulk", "B"), ("Group", "")]);
        fact_row(ui, "Source", "", &tag.name, columns, None);
        fact_row(ui, "Class", "", &tag.class, columns, None);
        fact_row(ui, "Asset", "B", &tag.asset_bytes.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
        fact_row(ui, "Bulk", "B", &tag.bulk_bytes.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
        match (&tag.group, tag.version, tag.strings) {
            (Some(group), Some(version), Some(strings)) => {
                fact_row(ui, "Tag framing", "", &format!("{group} · v{version} · {strings} strings"), columns, None)
            }
            _ => {
                if let Some(error) = &tag.framing_error {
                    words::warning(ui, crate::plain::shown(error));
                }
            }
        }
    }
    if let Some(scenario) = &view.scenario {
        crate::ui::kit::words::group_header(ui, "Decoded scenario");
        words::muted(ui, format!("{} BSPs · {} player starts · {} trigger volumes", scenario.bsps.len(), scenario.player_starts.len(), scenario.trigger_volumes));
        if let Some(_tree) = crate::ui::kit::disclosure::tree_node_with_glyph(ui, "evolved-player-starts", "Player starts", TreeNodeFlags::empty(), None) {
            let column = section_column(ui, &[("Start", ""), ("Position", "world units")]);
            for (index, position) in scenario.player_starts.iter().enumerate() {
                fact_row(ui, &format!("Start {index}"), "", &format!("{:.3}, {:.3}, {:.3}", position[0], position[1], position[2]), column, None);
            }
        }
        let columns = section_column(ui, &[("Structure BSP", ""), ("Lighting", ""), ("Asset", "B"), ("Bulk", "B"), ("Clusters", ""), ("Materials", ""), ("Instances", "")]);
        for bsp in &scenario.bsps {
            fact_row(ui, "Structure BSP", "", &bsp.path, columns, None);
            fact_row(ui, "Lighting", "", &bsp.lighting, columns, None);
            fact_row(ui, "Asset", "B", &bsp.asset_bytes.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
            fact_row(ui, "Bulk", "B", &bsp.bulk_bytes.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
            fact_row(ui, "Clusters", "", &bsp.clusters.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
            fact_row(ui, "Materials", "", &bsp.materials.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
            fact_row(ui, "Instances", "", &bsp.instances.map_or_else(|| "—".to_owned(), |n| n.to_string()), columns, None);
        }
    }
    words::muted(ui,
        "Source containers are read only. Unreal packages are inventoried, not loaded.",
    );
}
