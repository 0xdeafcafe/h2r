//! The picks on a posed model and the silhouettes that show them.

use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::geometry::{Camera, Mat4, transform};
use scenario_edit::native_view::preview::{Matrix, Piece};

use crate::App;
use crate::app::model_view::{
    Posed,
    pick::{self, PartShape},
};
use crate::viewport::selection_outline::{Outline, OutlineDepth, Style};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Under {
    Part(String),
    Thing(String),
}

/// Geometry and masks for one camera and pose, dropped when the picture changes.
#[derive(Default)]
pub(crate) struct Surfaces {
    regions: Option<Vec<PartShape>>,
    fittings: Option<Vec<PartShape>>,
    depth: Option<([u32; 2], OutlineDepth)>,
    selected: Outline,
    hovered: Outline,
}

impl Surfaces {
    pub(crate) fn regions(&mut self, app: &mut App, tag: TagId, posed: &Posed) -> &[PartShape] {
        if self.regions.is_none() {
            self.regions = app.model_part_shapes(tag, posed);
        }
        self.regions.as_deref().unwrap_or_default()
    }

    pub(crate) fn fittings(&mut self, posed: &Posed) -> &[PartShape] {
        self.fittings
            .get_or_insert_with(|| pick::thing_shapes(posed))
    }

    pub(crate) fn at(
        &mut self,
        app: &mut App,
        tag: TagId,
        posed: &Posed,
        camera: &Camera,
        aspect: f32,
        at: [f32; 2],
    ) -> Option<Under> {
        let part = pick::at(self.regions(app, tag, posed), camera, aspect, at)
            .map(|(s, far)| (Under::Part(s.region.clone()), far));
        let thing = pick::at(self.fittings(posed), camera, aspect, at)
            .map(|(s, far)| (Under::Thing(s.region.clone()), far));
        part.into_iter()
            .chain(thing)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(what, _)| what)
    }

    pub(crate) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        tag: TagId,
        picture: &Projection<'_>,
        what: &Under,
        style: Style,
    ) -> bool {
        let (shapes, name) = match what {
            Under::Part(name) => {
                self.regions(app, tag, picture.posed);
                (&self.regions, name)
            }
            Under::Thing(name) => {
                self.fittings(picture.posed);
                (&self.fittings, name)
            }
        };
        let Some(shapes) = shapes.as_ref().filter(|shapes| {
            shapes
                .iter()
                .any(|s| s.region == *name && !s.faces.is_empty())
        }) else {
            return false;
        };
        let mut key = DefaultHasher::new();
        what.hash(&mut key);
        let outline = match style {
            Style::Selected => &mut self.selected,
            Style::Hovered => &mut self.hovered,
        };
        let depth = &mut self.depth;
        outline.update(key.finish(), picture.size, |outline| {
            let matrix = picture.camera.view_proj(picture.aspect);
            if depth.as_ref().is_none_or(|(size, _)| *size != picture.size) {
                *depth = Some((picture.size, picture.depth(&matrix)));
            }
            outline.enable_depth();
            for shape in shapes.iter().filter(|s| s.region == *name) {
                let vertices = shape.points.iter().map(|&p| clip(&matrix, p));
                outline.mesh(vertices, shape.faces.as_flattened());
            }
            if let Some((_, depth)) = depth {
                outline.apply_occlusion(depth);
            }
        });
        outline.draw(ui, picture.rect, style);
        true
    }
}

pub(crate) struct Projection<'a> {
    posed: &'a Posed,
    camera: &'a Camera,
    aspect: f32,
    rect: [f32; 4],
    size: [u32; 2],
}

impl<'a> Projection<'a> {
    pub(crate) fn new(
        posed: &'a Posed,
        camera: &'a Camera,
        aspect: f32,
        origin: [f32; 2],
        room: [f32; 2],
    ) -> Self {
        let [x, y] = origin;
        let [w, h] = room;
        Self {
            posed,
            camera,
            aspect,
            rect: [x, y, w, h],
            size: room.map(|v| v.round().max(1.0) as u32),
        }
    }

    fn depth(&self, matrix: &Mat4) -> OutlineDepth {
        let mut depth = OutlineDepth::default();
        depth.reset(self.size);
        let mut cover = |piece: &Piece, nodes: &[Matrix]| {
            let model = &piece.model.model;
            let vertices: Vec<_> = model
                .vertices
                .iter()
                .map(|v| clip(matrix, model.skin(v, nodes)))
                .collect();
            for draw in &model.draws {
                let start = draw.first_index as usize;
                let Some(indices) = model.indices.get(start..start + draw.index_count as usize)
                else {
                    continue;
                };
                for face in indices.as_chunks::<3>().0 {
                    if let [Some(a), Some(b), Some(c)] =
                        face.map(|i| vertices.get(i as usize).copied())
                    {
                        depth.push_clip([a, b, c]);
                    }
                }
            }
        };
        cover(&self.posed.piece, &self.posed.nodes);
        for thing in &self.posed.things {
            cover(&thing.piece, &thing.nodes);
        }
        depth
    }
}

fn clip(matrix: &Mat4, [x, y, z]: [f32; 3]) -> [f32; 4] {
    transform(matrix, [x, y, z, 1.0])
}
