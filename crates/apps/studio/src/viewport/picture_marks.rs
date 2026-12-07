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

use std::collections::BTreeSet;

use scenario_edit::gameplay_view::{Annotation, Projected};
use scenario_edit::geometry::Camera;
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
}

impl PictureMarks {
    /// Draws the captions over the picture at `rect` (x, y, w, h in points)
    /// seen from `camera`, and returns their rectangles for the selection's
    /// label to keep clear of.
    pub(crate) fn draw(&mut self, ui: &dear_imgui_rs::Ui, app: &App, camera: &Camera, rect: [f32; 4], labelled: bool) -> Vec<[f32; 4]> {
        let size = [rect[2].max(1.0) as u32, rect[3].max(1.0) as u32];
        self.refresh(app, camera, size);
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
            let wall = if app.layers.visible(LayerId::Structure) { session.world().0 } else { &[] };
            mirror::update_labels(&mut self.labels, camera.eye(), wall, &self.projected);
            self.view = Some((*camera, size));
        }
    }

    /// The captions as last made, for the tests.
    #[cfg(test)]
    pub(crate) fn labels(&self) -> &[mirror::Label] {
        &self.labels
    }
}
