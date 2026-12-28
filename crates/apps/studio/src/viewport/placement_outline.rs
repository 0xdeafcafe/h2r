//! Geometry sources for World Select and Forge. The displayed live transform
//! takes precedence over the authored placement, including attached objects.

use std::collections::{BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::gameplay_view::{Annotation, Target};
use scenario_edit::geometry::{Bounds, Camera, Marker, Mat4, Vec3, glyph_scale, mul, transform};
use scenario_edit::layers::LayerId;
use scenario_edit::marker_view::game_markers::Palette;
use scenario_edit::render::Instance;
use scenario_edit::{BlockKind, Session};

use super::desk::Desk;
use super::mirror::{LiveMesh, ObjectShape, Scene};
use super::selection_outline::{Outline, OutlineDepth, Style};

type Row = (BlockKind, usize);

#[derive(Default)]
pub(super) struct Outlines {
    picked: Outline,
    pointed: Outline,
    depth: OutlineDepth,
    occluders: OutlineDepth,
    depth_key: Option<(u64, [u32; 2])>,
}

impl Outlines {
    pub(super) fn draw(&self, ui: &Ui, rect: [f32; 4]) {
        self.pointed.draw(ui, rect, Style::Hovered);
        self.picked.draw(ui, rect, Style::Selected);
    }

    pub(super) fn refresh(
        &mut self,
        desk: &Desk<'_>,
        camera: &Camera,
        size: [u32; 2],
        selection: &[Row],
        hover: Option<Target>,
        live: Option<&Scene>,
        live_hover: Option<u32>,
        annotations: &[Annotation],
        palette: &Palette,
    ) {
        let session = desk.session;
        let aspect = size[0] as f32 / size[1].max(1) as f32;
        let matrix = camera.view_proj(aspect);
        let mut frame = DefaultHasher::new();
        matrix.map(|v| v.map(f32::to_bits)).hash(&mut frame);
        session.world_rev().hash(&mut frame);
        session.art_rev().hash(&mut frame);
        session.native_loaded().hash(&mut frame);
        desk.tags_rev().hash(&mut frame);
        let structure = desk.layers.visible(LayerId::Structure);
        let objects = desk.layers.visible(LayerId::Objects);
        structure.hash(&mut frame);
        objects.hash(&mut frame);
        let depth_key = (frame.finish(), size);
        session.markers_rev().hash(&mut frame);
        desk.layers.visible(LayerId::Markers).hash(&mut frame);

        let hover_row = match hover {
            Some(Target::Placement(b, i))
                if !selection.contains(&(b, i)) && live_hover.is_none() =>
            {
                Some((b, i))
            }
            _ => None,
        };
        let empty = Scene::default();
        let live = live.unwrap_or(&empty);
        let shapes = if objects {
            &live.outline_shapes[..]
        } else {
            &[]
        };
        let parents: HashMap<_, _> = shapes.iter().map(|shape| (shape.id, shape)).collect();
        let selected_live = |s: &ObjectShape| {
            s.selected && s.row.is_none_or(|(block, _)| desk.layers.placement(block))
        };
        let picked_live: Vec<_> = shapes
            .iter()
            .filter(|shape| has_root(shape, &parents, selected_live))
            .collect();
        let pointed_live: Vec<_> = shapes
            .iter()
            .filter(|shape| {
                live_hover.is_some()
                    && has_root(shape, &parents, |s| Some(s.id) == live_hover)
                    && !has_root(shape, &parents, selected_live)
            })
            .collect();

        let show_markers = desk.layers.visible(LayerId::Markers);
        let resolve = |rows: &[Row], linked: &[&ObjectShape]| -> Vec<Source<'_>> {
            rows.iter()
                .filter_map(|&row| {
                    let (b, i) = row;
                    if b == BlockKind::Decals
                        || !desk.layers.placement(b)
                        || linked.iter().any(|s| s.row == Some(row))
                    {
                        return None;
                    }
                    let marker = session
                        .markers()
                        .iter()
                        .find(|m| (m.block, m.index) == row)?;
                    if objects && has_model(session, marker) {
                        return Some(Source::Model(marker));
                    }
                    if show_markers {
                        annotations
                            .iter()
                            .find(|a| a.covers(Target::Placement(b, i)))
                            .map(Source::Glyph)
                    } else {
                        None
                    }
                })
                .collect()
        };
        let picked = resolve(selection, &picked_live);
        let pointed = resolve(hover_row.as_slice(), &pointed_live);

        let has_shapes = !picked.is_empty()
            || !pointed.is_empty()
            || !picked_live.is_empty()
            || !pointed_live.is_empty();
        if has_shapes && self.depth_key != Some(depth_key) {
            self.depth.reset(size);
            if structure {
                for tri in session.world().0 {
                    self.depth.push_clip(tri.p.map(|p| clip(&matrix, p)));
                }
            }
            self.depth_key = Some(depth_key);
        }

        let static_depth = &self.depth;
        let occluders = &mut self.occluders;
        for (outline, sources, live_shapes) in [
            (&mut self.picked, picked, picked_live),
            (&mut self.pointed, pointed, pointed_live),
        ] {
            let mut key = frame.clone();
            for source in &sources {
                match source {
                    Source::Model(marker) => {
                        Target::Placement(marker.block, marker.index).hash(&mut key)
                    }
                    Source::Glyph(a) => a.target.hash(&mut key),
                }
                matches!(source, Source::Glyph(_)).hash(&mut key);
            }
            for shape in &live_shapes {
                shape.id.hash(&mut key);
                shape.tag.0.hash(&mut key);
                instance_matrix(&shape.transform)
                    .map(|v| v.map(f32::to_bits))
                    .hash(&mut key);
            }
            let area = sources
                .iter()
                .filter_map(|s| match s {
                    Source::Model(m) => {
                        model_bounds(session, m.object?, None).map(|b| (b, Instance::of(m, false)))
                    }
                    Source::Glyph(a) => Some((a.bounds, Instance::IDENTITY)),
                })
                .chain(live_shapes.iter().filter_map(|s| {
                    Some((
                        model_bounds(session, s.tag, s.mesh.as_deref())?,
                        s.transform,
                    ))
                }))
                .filter_map(|(bounds, at)| {
                    screen_bounds(bounds, &mul(&matrix, &instance_matrix(&at)))
                })
                .reduce(union);
            let near = |tag, at: &Instance, bare| {
                let area = area?;
                let bounds = screen_bounds(
                    model_bounds(session, tag, bare)?,
                    &mul(&matrix, &instance_matrix(at)),
                )?;
                (bounds.min[2] <= area.max[2]
                    && (0..2).all(|axis| {
                        area.min[axis] <= bounds.max[axis] && bounds.min[axis] <= area.max[axis]
                    }))
                .then_some(())
            };
            let placed = session.markers().iter().filter_map(|m| {
                let row = (m.block, m.index);
                let tag = m.object?;
                let at = Instance::of(m, false);
                (objects && !live.linked.contains(&row) && desk.layers.placement(m.block)
                    && !sources.iter().any(|s| matches!(s, Source::Model(selected) if (selected.block, selected.index) == row)))
                    .then_some(())?;
                near(tag, &at, None)?;
                Some((tag, at, None))
            });
            let streamed = shapes.iter().filter_map(|s| {
                (!live_shapes.iter().any(|picked| picked.id == s.id)).then_some(())?;
                near(s.tag, &s.transform, s.mesh.as_deref())?;
                Some((s.tag, s.transform, s.mesh.as_deref()))
            });
            let occluding: Vec<_> = if area.is_some() {
                placed.chain(streamed).collect()
            } else {
                Vec::new()
            };
            for (tag, at, _) in &occluding {
                tag.0.hash(&mut key);
                instance_matrix(at)
                    .map(|v| v.map(f32::to_bits))
                    .hash(&mut key);
            }
            outline.update(key.finish(), size, |o| {
                let use_depth = (!sources.is_empty() || !live_shapes.is_empty())
                    && (structure || !occluding.is_empty());
                if use_depth {
                    o.enable_depth();
                }
                let eye = camera.eye();
                // A grouped hill can be named by several rows, but its
                // marker need only be projected once.
                let mut glyphs = BTreeSet::new();
                for source in sources {
                    match source {
                        Source::Model(m) => {
                            if let Some(tag) = m.object {
                                model(o, session, tag, None, &matrix, &Instance::of(m, false));
                            }
                        }
                        Source::Glyph(a) if glyphs.insert(a.target) => {
                            for tri in a.outline_glyphs(palette).as_chunks::<3>().0 {
                                o.push_clip(tri.map(|v| {
                                    let s = glyph_scale(eye, v.center);
                                    clip(
                                        &matrix,
                                        std::array::from_fn(|i| {
                                            v.center[i] + (v.position[i] - v.center[i]) * s
                                        }),
                                    )
                                }));
                            }
                        }
                        Source::Glyph(_) => {}
                    }
                }
                for shape in live_shapes {
                    model(
                        o,
                        session,
                        shape.tag,
                        shape.mesh.as_deref(),
                        &matrix,
                        &shape.transform,
                    );
                }
                if use_depth {
                    if occluding.is_empty() {
                        o.apply_occlusion(static_depth);
                    } else {
                        occluders.copy_from(static_depth);
                        for (tag, at, bare) in occluding {
                            mesh(session, tag, bare, &matrix, &at, |vertices, indices| {
                                for ids in indices.as_chunks::<3>().0 {
                                    if let [Some(a), Some(b), Some(c)] =
                                        ids.map(|i| vertices.get(i as usize).copied())
                                    {
                                        occluders.push_clip([a, b, c]);
                                    }
                                }
                            });
                        }
                        o.apply_occlusion(occluders);
                    }
                }
            });
        }
    }
}

enum Source<'a> {
    Model(&'a Marker),
    Glyph(&'a Annotation),
}

fn has_root(
    shape: &ObjectShape,
    by_id: &HashMap<u32, &ObjectShape>,
    test: impl Fn(&ObjectShape) -> bool,
) -> bool {
    let mut at = shape;
    for _ in 0..by_id.len() {
        if test(at) {
            return true;
        }
        let Some(parent) = at.parent.and_then(|id| by_id.get(&id)) else {
            return false;
        };
        at = parent;
    }
    false
}

pub(super) fn has_model(session: &Session, marker: &Marker) -> bool {
    session.has_placement_model(marker)
        || (session.native_loaded()
            && marker
                .object
                .is_some_and(|tag| session.native_models().and_then(|n| n.of(tag)).is_some()))
}

fn clip(matrix: &Mat4, [x, y, z]: Vec3) -> [f32; 4] {
    transform(matrix, [x, y, z, 1.0])
}

fn instance_matrix(instance: &Instance) -> Mat4 {
    [instance.x, instance.y, instance.z, instance.t]
}

/// A conservative frustum bound. When the box straddles the near plane,
/// keep it in consideration instead of dropping a foreground occluder.
fn screen_bounds(local: Bounds, matrix: &Mat4) -> Option<Bounds> {
    let mut bounds = Bounds::EMPTY;
    let mut cut = false;
    for corner in 0..8 {
        let p = std::array::from_fn(|i| {
            if corner & (1 << i) == 0 {
                local.min[i]
            } else {
                local.max[i]
            }
        });
        let [x, y, z, w] = clip(matrix, p);
        if w <= 0.0 || z < 0.0 {
            cut = true;
        } else {
            bounds.add([x / w, y / w, z / w]);
        }
    }
    if bounds.is_empty() {
        return None;
    }
    if cut {
        bounds.min = [-1.0, -1.0, 0.0];
        bounds.max[0] = 1.0;
        bounds.max[1] = 1.0;
    }
    if bounds.min[0] > 1.0 || bounds.max[0] < -1.0 || bounds.min[1] > 1.0 || bounds.max[1] < -1.0 {
        return None;
    }
    Some(bounds)
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    Bounds {
        min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
        max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
    }
}

fn model_bounds(session: &Session, tag: TagId, bare: Option<&LiveMesh>) -> Option<Bounds> {
    if let Some(bare) = bare {
        return Some(bare.bounds);
    }
    if let Some(model) = session
        .scene()
        .and_then(|s| s.objects.get(&tag).and_then(|&i| s.models.get(i)))
        && !model.bounds.is_empty()
    {
        return Some(model.bounds);
    }
    if session.native_loaded()
        && let Some(bound) = session
            .native_models()
            .and_then(|models| models.of(tag)?.model.bounds)
    {
        return Some(Bounds {
            min: bound.min,
            max: bound.max,
        });
    }
    None
}

pub(super) fn model(
    outline: &mut Outline,
    session: &Session,
    tag: TagId,
    bare: Option<&LiveMesh>,
    view: &Mat4,
    at: &Instance,
) {
    if let Some(bare) = bare {
        let matrix = mul(view, &instance_matrix(at));
        outline.mesh(bare.points.iter().map(|&p| clip(&matrix, p)), &bare.indices);
    } else {
        mesh(session, tag, None, view, at, |vertices, indices| {
            outline.mesh(vertices.iter().copied(), indices)
        });
    }
}

fn mesh(
    session: &Session,
    tag: TagId,
    bare: Option<&LiveMesh>,
    view: &Mat4,
    at: &Instance,
    mut batch: impl FnMut(&[[f32; 4]], &[u32]),
) {
    let matrix = mul(view, &instance_matrix(at));
    if let Some(bare) = bare {
        let vertices: Vec<_> = bare.points.iter().map(|&p| clip(&matrix, p)).collect();
        batch(&vertices, &bare.indices);
    } else if let Some(model) = session
        .scene()
        .and_then(|scene| scene.objects.get(&tag).and_then(|&i| scene.models.get(i)))
        && !model.bounds.is_empty()
    {
        let mut clip_vertices = Vec::new();
        for part in model
            .batches
            .iter()
            .filter(|batch| !batch.blend.see_through())
        {
            clip_vertices.clear();
            clip_vertices.extend(part.vertices.iter().map(|v| clip(&matrix, v.position)));
            batch(&clip_vertices, &part.indices);
        }
    } else if session.native_loaded()
        && let Some(model) = session.native_models().and_then(|n| n.of(tag))
    {
        let model = &model.model;
        let vertices: Vec<_> = model
            .vertices
            .iter()
            .map(|v| clip(&matrix, v.position))
            .collect();
        for draw in &model.draws {
            let at = draw.first_index as usize;
            if let Some(indices) = model.indices.get(at..at + draw.index_count as usize) {
                batch(&vertices, indices);
            }
        }
    }
}
