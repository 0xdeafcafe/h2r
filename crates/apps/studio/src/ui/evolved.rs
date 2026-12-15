use super::{Ui, icon, theme};

/// Draw the read-only Campaign Evolved container inventory.
pub(super) fn inspector(ui: &Ui, view: &evolved_view::EvolvedView) {
    ui.text_colored(
        theme::WARN,
        format!("{} Campaign Evolved {}: read only", icon::EYE, view.name),
    );
    ui.text_wrapped(&format!("Mount point: {}", view.mount_point));
    ui.separator();
    theme::group_header(ui, "Container package tree");
    for (directory, files) in &view.directories {
        ui.text_wrapped(if directory.is_empty() { "/" } else { directory });
        for file in files {
            ui.text_disabled(format!(
                "  {} · {} B",
                file.path.rsplit('/').next().unwrap_or(&file.path),
                file.size
            ));
        }
    }
    ui.separator();
    theme::group_header(ui, "Unreal levels");
    ui.text(format!(
        "{} .umap  ·  {} .uasset  ·  {} .ubulk",
        view.unreal.umap, view.unreal.uasset, view.unreal.ubulk
    ));
    theme::group_header(ui, &format!("Tag sources ({})", view.tags.len()));
    for tag in &view.tags {
        ui.text_wrapped(&tag.name);
        ui.text_disabled(format!(
            "{}  ·  .uasset {} B  ·  .ubulk {} B",
            tag.class,
            tag.asset_bytes
                .map_or_else(|| "—".to_owned(), |n| n.to_string()),
            tag.bulk_bytes
                .map_or_else(|| "—".to_owned(), |n| n.to_string())
        ));
        match (&tag.group, tag.version, tag.strings) {
            (Some(group), Some(version), Some(strings)) => {
                ui.text_disabled(format!("{group}  ·  v{version}  ·  {strings} strings"))
            }
            _ => {
                if let Some(error) = &tag.framing_error {
                    ui.text_colored(theme::WARN, error);
                }
            }
        }
    }
    if let Some(scenario) = &view.scenario {
        theme::group_header(ui, "Decoded scenario");
        ui.text(format!(
            "{} BSPs  ·  {} player starts  ·  {} trigger volumes",
            scenario.bsps.len(),
            scenario.player_starts.len(),
            scenario.trigger_volumes
        ));
        for bsp in &scenario.bsps {
            ui.text_wrapped(&format!("{}  ·  lighting {}", bsp.path, bsp.lighting));
            ui.text_disabled(format!(".uasset {:?} B  ·  .ubulk {:?} B  ·  {} clusters  ·  {} materials  ·  {} instances", bsp.asset_bytes, bsp.bulk_bytes, bsp.clusters.unwrap_or(0), bsp.materials.unwrap_or(0), bsp.instances.unwrap_or(0)));
        }
    }
    ui.text_disabled(
        "Source containers are read only. Unreal packages are inventoried, not loaded.",
    );
}
