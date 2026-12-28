//! A package item shown from its authored source before it is in a map
//! (`Doc::SourceAsset`): a tag's YAML, a model's wires, a VR grip.
//! The Bench shows it while it has no address on the chain.
use dear_imgui_rs::Ui;

use crate::app::assets;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::states;

pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    doc: crate::app::Doc,
    actions: &mut Vec<Action>,
    play: &mut crate::play::Play,
    grip: &super::vr_grip::GripView,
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
        SourceView::Model(mesh) => model_view(ui, mesh),
        SourceView::VrGrip(_) => super::vr_grip::draw(ui, app, doc, actions, play, grip),
        // The Picture screen's (`screens::picture`).
        SourceView::Picture(_) | SourceView::CampaignEvolved { .. } => {}
    }
}

fn model_view(ui: &Ui, mesh: &content_kit::mesh::Mesh) {
    if mesh.triangles() == 0 {
        states::empty(ui, "This model has no triangles to draw");
        return;
    }
    let [left, top] = ui.cursor_screen_pos();
    let [width, height] = ui.content_region_avail().map(|v| v.max(1.0));
    ui.dummy([width, height]);
    let (lo, hi) = mesh.bounds();
    let extent = (0..3).map(|i| hi[i] - lo[i]).fold(f32::EPSILON, f32::max);
    let scale = width.min(height) * 0.42 / extent;
    let project = |position: [f32; 3]| {
        let [x, y, z] = std::array::from_fn(|i| position[i] - (lo[i] + hi[i]) * 0.5);
        [left + width * 0.5 + (x - y) * scale, top + height * 0.5 - (z + (x + y) * 0.4) * scale]
    };
    let draw = ui.get_window_draw_list();
    let wire = theme::ink(theme::ACCENT);
    for part in &mesh.parts {
        for &triangle in &part.triangles {
            let [a, b, c] = triangle.map(|i| project(part.vertices[usize::from(i)].position));
            for (from, to) in [(a, b), (b, c), (c, a)] {
                draw.add_line(from, to, wire).build();
            }
        }
    }
}
