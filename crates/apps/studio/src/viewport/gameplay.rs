//! The gameplay annotations over the level (docs/apps/studio/view-gameplay-objects.md,
//! GO1): the shown markers, volumes and model boxes indexed once per
//! placement upload, and packed again on their own when only the hover or
//! the selected volume changes.
use std::collections::BTreeSet;

use scenario_edit::gameplay_view::{self, Annotation, Target};
use scenario_edit::marker_view::{Placed, game_markers::Palette};
use scenario_edit::render::Viewport;
use scenario_edit::{BlockKind, Session, geometry};

use crate::app::App;

/// The index of `placed` and the boxes of the shown placements' models;
/// a live-linked placement's model is the stream's, at the object, so it
/// has no box here.
pub(crate) fn index(
    app: &App,
    placed: Vec<Placed>,
    shown: &[geometry::Marker],
    linked: &BTreeSet<(BlockKind, usize)>,
) -> Vec<Annotation> {
    let session = &app.session;
    let bounds: Vec<(geometry::Marker, geometry::Bounds)> = shown
        .iter()
        .filter(|m| !linked.contains(&(m.block, m.index)))
        .filter_map(|m| Some((*m, session.placement_bounds(m)?)))
        .collect();
    gameplay_view::index(placed, &bounds, &app.layers)
}

/// Pack `index` in its states (the selection, the selected volume, the
/// pointer's target) with the plates turned to `eye`, and upload it.
pub(crate) fn upload(
    vp: &mut Viewport,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    app: &App,
    index: &[Annotation],
    eye: geometry::Vec3,
    hover: Option<Target>,
) {
    let session = &app.session;
    let batches = gameplay_view::pack_selection(
        index,
        &Palette::default(),
        Some(eye),
        &session.selection(),
        session.selected_volume(),
        hover,
    );
    vp.set_gameplay(device, queue, &batches);
}

/// What the pointer's ray names: the placement the viewport would pick,
/// else the trigger volume.
pub(crate) fn hover_target(
    session: &Session,
    ray: &geometry::Ray,
    layers: &scenario_edit::layers::Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
) -> Option<Target> {
    if let Some((block, index)) = session.pick_visible_linked(ray, layers, linked) {
        return Some(Target::Placement(block, index));
    }
    session.pick_volume(ray, layers).map(Target::Volume)
}
