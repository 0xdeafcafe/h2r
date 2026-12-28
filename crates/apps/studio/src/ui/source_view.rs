//! A package item shown from its authored source before it is in a map
//! (`Doc::SourceAsset`): a tag's YAML.
//! The Bench shows it while it has no address on the chain.
use dear_imgui_rs::Ui;

use crate::app::assets;
use crate::app::App;

pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    doc: crate::app::Doc,
) {
    use assets::SourceView;
    let Some(source) = app.source_asset(doc) else { return };
    if let SourceView::CampaignEvolved { scan, container, name, metadata } = &source.view {
        let (id, container, name, metadata) = (*scan, container.clone(), name.clone(), metadata.clone());
        if let Some(scan) = app.campaign_evolved_scan().filter(|s| s.id() == id).cloned() {
            let asset = scan.asset_result(&container, &name).unwrap_or(metadata);
            super::campaign_evolved_scan::inspector(ui, app, &scan, &asset);
        } else {
            crate::ui::kit::words::group_header(ui, &name);
            crate::ui::kit::words::wrapped(ui, "This source was replaced. Reopen its container to inspect the asset again.");
        }
        return;
    }
    match &source.view {
        SourceView::Tag(yaml) => {
            let room = ui.content_region_avail();
            crate::ui::kit::touch::scroll(ui, "##tag-source", room, || {
                if crate::ui::kit::markdown::code(ui, "tag-source-copy", "YAML", yaml, ui.content_region_avail()[0]) {
                    crate::ui::console::copy_text(ui, yaml);
                }
            });
        }
        SourceView::Model(_) | SourceView::Picture(_) | SourceView::VrGrip(_) | SourceView::CampaignEvolved { .. } => {}
    }
}
