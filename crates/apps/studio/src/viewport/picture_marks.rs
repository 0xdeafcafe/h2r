//! Studio's marks over the game's picture in the Render view
//! (docs/apps/studio/game-view.md, "Studio's marks over the picture"): the
//! placements' captions, drawn with the camera the game drew the picture
//! from (`play::camera::Pose::camera`, the editor lens), and hidden where
//! the level stands between the eye and the placement.
//!
//! The captions are the Edit view's (`mirror::label_sources`), made on the
//! CPU alone: the Render view has no viewport of its own on the GPU. The
//! depth test is the Edit view's too (`mirror::update_labels`): a ray from
//! the eye to each caption's anchor against the level's triangles, at
//! most `OCCLUSION_RAYS` rays, again only when the camera, the picture's
//! size or the placements change. No depth crosses from the game.
//!
//! The placements' markers and volumes are the Edit view's too: the
//! gameplay batches `scenario_edit` packs for the picture's camera
//! (`Projected::batches`: the glyph and fill triangles, the wire
//! segments), projected here to screen triangles and lines and drawn
//! through ImGui's draw list. They are made again only when the camera,
//! the picture's size or the placements change, so the picture owns no
//! GPU resource. They draw over the picture whole: no depth reaches Studio.

use std::collections::BTreeSet;

use scenario_edit::gameplay_view::{Annotation, Projected};
use scenario_edit::gameplay_view::Batches;
use scenario_edit::geometry::{self, Camera, transform};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::game_markers::Palette;

use super::{gameplay, mirror};
use crate::app::App;

/// What the captions were made for: the placements' revision, the layers,
/// and the game type and map text they name.
type Built = (u64, Layers, (Option<variants::GameType>, u64));

#[derive(Default)]
pub(crate) struct PictureMarks {
    sources: gameplay::Sources,
    source_rev: Option<(u64, u64)>,
    palette: Palette,
    tags_rev: Option<u64>,
    built: Option<Built>,
    index: Vec<Annotation>,
    labels: Vec<mirror::Label>,
    projected: Projected,
    view: Option<(Camera, [u32; 2])>,
    prims: Vec<Prim>,
}

/// One screen-space shape of the markers and volumes, in points from the
/// picture's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Prim {
    /// A filled triangle and its straight-alpha colour.
    Tri([[f32; 2]; 3], [f32; 4]),
    /// A line, its colour and its width in points.
    Line([f32; 2], [f32; 2], [f32; 4], f32),
}

/// Nearer than this (clip w, world units in front of the eye) a point is
/// behind the lens.
const NEAR_W: f32 = 0.01;

/// Projects the gameplay `batches` seen from `camera` into a picture
/// `size` points across, as the GPU draws them in the Edit view: fills,
/// then wires, then glyphs (grown with distance, `geometry::glyph_scale`).
/// A wire crossing the lens plane is cut there; a triangle behind it is
/// left out.
pub(crate) fn project_batches(batches: &Batches, camera: &Camera, size: [f32; 2]) -> Vec<Prim> {
    let m = camera.view_proj(size[0] / size[1].max(1.0));
    let eye = camera.eye();
    let point = |c: [f32; 4]| [(c[0] / c[3] + 1.0) * 0.5 * size[0], (1.0 - c[1] / c[3]) * 0.5 * size[1]];
    let tris = |out: &mut Vec<Prim>, v: &[scenario_edit::marker_view::Vertex]| {
        for t in v.chunks_exact(3) {
            let clip: Vec<[f32; 4]> = t
                .iter()
                .map(|v| {
                    let k = geometry::glyph_scale(eye, v.center);
                    let p: [f32; 3] = std::array::from_fn(|i| v.center[i] + (v.position[i] - v.center[i]) * k);
                    transform(&m, [p[0], p[1], p[2], 1.0])
                })
                .collect();
            if clip.iter().any(|c| c[3] < NEAR_W) {
                continue;
            }
            let (a, b, c) = (point(clip[0]), point(clip[1]), point(clip[2]));
            let color = [t[0].color[0], t[0].color[1], t[0].color[2], t[0].alpha];
            if [a, b, c].iter().flatten().all(|v| v.is_finite()) {
                out.push(Prim::Tri([a, b, c], color));
            }
        }
    };
    let mut out = Vec::new();
    tris(&mut out, &batches.fills);
    for w in &batches.wires {
        let mut a = transform(&m, [w.a[0], w.a[1], w.a[2], 1.0]);
        let mut b = transform(&m, [w.b[0], w.b[1], w.b[2], 1.0]);
        if a[3] < NEAR_W && b[3] < NEAR_W {
            continue;
        }
        let (full_a, full_b) = (a, b);
        if a[3] < NEAR_W {
            let t = (NEAR_W - a[3]) / (full_b[3] - a[3]);
            a = std::array::from_fn(|i| a[i] + (full_b[i] - a[i]) * t);
        }
        if b[3] < NEAR_W {
            let t = (NEAR_W - b[3]) / (full_a[3] - b[3]);
            b = std::array::from_fn(|i| b[i] + (full_a[i] - b[i]) * t);
        }
        let (p, q) = (point(a), point(b));
        if [p, q].iter().flatten().all(|v| v.is_finite()) {
            out.push(Prim::Line(p, q, w.color, w.width().max(1.0)));
        }
    }
    tris(&mut out, &batches.glyphs);
    out
}

/// Draws `prims` at `rect` (x, y, w, h in points), clipped to it.
fn draw_prims(ui: &dear_imgui_rs::Ui, rect: [f32; 4], prims: &[Prim]) {
    let [x, y, w, h] = rect;
    let at = |p: [f32; 2]| [x + p[0], y + p[1]];
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);
    for prim in prims {
        match *prim {
            Prim::Tri([a, b, c], color) => list.add_triangle(at(a), at(b), at(c), color).filled(true).build(),
            Prim::Line(a, b, color, width) => list.add_line(at(a), at(b), color).thickness(width).build(),
        }
    }
}

impl PictureMarks {
    /// Draws the markers and volumes, then the captions, over the picture
    /// at `rect` (x, y, w, h in points) seen from `camera`, and returns their rectangles for the selection's
    /// label to keep clear of.
    pub(crate) fn draw(&mut self, ui: &dear_imgui_rs::Ui, app: &App, camera: &Camera, rect: [f32; 4], labelled: bool) -> Vec<[f32; 4]> {
        let size = [rect[2].max(1.0) as u32, rect[3].max(1.0) as u32];
        self.refresh(app, camera, size);
        draw_prims(ui, rect, &self.prims);
        mirror::draw_labels(ui, camera, rect, &self.labels, labelled)
    }

    /// Makes the captions again when the placements, the layers or the
    /// game type changed, and tests them against the level again when the
    /// camera or the picture's `size` (points) changed.
    pub(crate) fn refresh(&mut self, app: &App, camera: &Camera, size: [u32; 2]) {
        let session = &app.session;
        let source_rev = (session.world_rev(), session.placement_rev());
        let sources_changed = self.source_rev != Some(source_rev);
        if sources_changed {
            self.sources = gameplay::Sources::read(session);
            self.source_rev = Some(source_rev);
        }
        if self.tags_rev != Some(app.tags.rev()) {
            self.palette = gameplay::map_palette(&app.tags);
            self.tags_rev = Some(app.tags.rev());
        }
        let built = (session.markers_rev(), app.layers.clone(), (mirror::edited_game_type(app), app.map_text.rev));
        let rebuilt = sources_changed || self.built.as_ref() != Some(&built);
        if rebuilt {
            self.index = self.sources.index(session.markers(), &app.layers, &BTreeSet::new());
            self.labels = mirror::label_sources(app, &self.index);
            self.built = Some(built);
        }
        if rebuilt || self.view != Some((*camera, size)) {
            self.projected.repack(&self.index, &self.palette, camera, size, &session.selection(), session.selected_volume(), None);
            self.prims = project_batches(&self.projected.batches, camera, size.map(|n| n as f32));
            let wall = if app.layers.visible(LayerId::Structure) { session.world().0 } else { &[] };
            mirror::update_labels(&mut self.labels, camera.eye(), wall, &self.projected);
            self.view = Some((*camera, size));
        }
    }

    /// The markers and volumes as last made, for the tests.
    #[cfg(test)]
    pub(crate) fn prims(&self) -> &[Prim] {
        &self.prims
    }

    /// The placements as last indexed, for the tests.
    #[cfg(test)]
    pub(crate) fn index(&self) -> &[Annotation] {
        &self.index
    }

    /// The captions as last made, for the tests.
    #[cfg(test)]
    pub(crate) fn labels(&self) -> &[mirror::Label] {
        &self.labels
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::gameplay_view::Wire;
    use scenario_edit::marker_view::Vertex;

    use super::*;

    fn camera() -> Camera {
        Camera { distance: 10.0, ..Camera::default() }
    }

    /// A wire in front of the eye is a line; one wholly behind it is
    /// left out; one crossing the lens plane is cut at it.
    #[test]
    fn wires_project_to_lines_and_stop_at_the_lens() {
        let cam = camera();
        let behind = geometry::add(cam.eye(), geometry::scale(geometry::sub(cam.eye(), cam.target), 2.0));
        let batches = Batches {
            wires: vec![
                Wire::new(cam.target, geometry::add(cam.target, [0.0, 0.0, 1.0]), [1.0; 3], 1.0, 2.0),
                Wire::new(behind, geometry::add(behind, [0.0, 0.0, 1.0]), [1.0; 3], 1.0, 2.0),
                Wire::new(cam.target, behind, [1.0; 3], 1.0, 2.0),
            ],
            ..Batches::default()
        };
        let prims = project_batches(&batches, &cam, [640.0, 480.0]);
        assert_eq!(prims.len(), 2, "{prims:?}");
        assert!(prims.iter().all(|p| matches!(p, Prim::Line(a, b, _, w) if *w == 2.0 && a.iter().chain(b).all(|v| v.is_finite()))));
    }

    /// A triangle in front of the eye is a filled triangle with the
    /// vertex's colour and alpha; one behind it is left out.
    #[test]
    fn glyph_triangles_project_to_filled_triangles() {
        let cam = camera();
        let vertex = |at: [f32; 3]| Vertex { position: at, normal: [0.0, 0.0, 1.0], color: [1.0, 0.5, 0.0], alpha: 0.5, center: at };
        let t = cam.target;
        let batches = Batches {
            glyphs: vec![vertex(t), vertex(geometry::add(t, [1.0, 0.0, 0.0])), vertex(geometry::add(t, [0.0, 0.0, 1.0]))],
            ..Batches::default()
        };
        let prims = project_batches(&batches, &cam, [640.0, 480.0]);
        assert!(matches!(prims.as_slice(), [Prim::Tri(_, [r, g, _, a])] if *r == 1.0 && *g == 0.5 && *a == 0.5), "{prims:?}");
        let behind = geometry::add(cam.eye(), geometry::sub(cam.eye(), t));
        let batches = Batches { glyphs: vec![vertex(behind); 3], ..Batches::default() };
        assert!(project_batches(&batches, &cam, [640.0, 480.0]).is_empty());
    }
}
