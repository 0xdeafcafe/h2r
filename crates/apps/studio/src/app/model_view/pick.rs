//! One part of the model in the picture: which one a point is over, the
//! line around it and where it is (docs/apps/studio/design/model.md). A
//! part is a region drawn with one of its permutations; each is built once
//! on its own and kept ([`App::model_parts`]), so finding one under the
//! pointer never touches the picture's own piece.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::posed_nodes;
use scenario_edit::native_view::preview::{Matrix, Piece};

use super::{Posed, project};
use crate::app::anim::player;
use crate::app::art_reads::is_reading;
use crate::app::{App, tag_api};

/// A region and the permutation it is drawn with.
pub type Worn = (String, String);

/// A part where the pose puts it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartShape {
    pub region: String,
    pub permutation: String,
    pub points: Vec<[f32; 3]>,
    pub faces: Vec<[u32; 3]>,
}

impl PartShape {
    fn new((region, permutation): Worn, piece: &Piece, nodes: &[Matrix]) -> Self {
        let model = &piece.model.model;
        Self {
            region,
            permutation,
            points: model
                .vertices
                .iter()
                .map(|v| model.skin(v, nodes))
                .collect(),
            faces: model
                .indices
                .chunks_exact(3)
                .map(|t| [t[0], t[1], t[2]])
                .collect(),
        }
    }

    /// Its box in model space: what framing it frames.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut points = self.points.iter();
        let first = *points.next()?;
        Some(points.fold((first, first), |(lo, hi), p| {
            (
                std::array::from_fn(|k| lo[k].min(p[k])),
                std::array::from_fn(|k| hi[k].max(p[k])),
            )
        }))
    }

    /// The box it covers in the picture, 0..1 from the top left. None when
    /// all of it is behind the eye.
    pub fn place(&self, camera: &Camera, aspect: f32) -> Option<([f32; 2], [f32; 2])> {
        self.points
            .iter()
            .filter_map(|&p| project(camera, aspect, p))
            .fold(None, |b: Option<([f32; 2], [f32; 2])>, (p, _)| {
                let (lo, hi) = b.unwrap_or((p, p));
                Some((
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                ))
            })
    }

    /// How far away the nearest face of it under `at` is.
    fn depth_at(&self, camera: &Camera, aspect: f32, at: [f32; 2]) -> Option<f32> {
        nearest(&self.points, &self.faces, camera, aspect, at).map(|(_, far)| far)
    }

    /// The lines around it as `camera` sees it, 0..1 from the top left, each
    /// closed. It is looked at on a grid of `cells`, and what is in front of
    /// it does not count.
    pub fn outline(&self, camera: &Camera, aspect: f32, cells: [usize; 2]) -> Vec<Vec<[f32; 2]>> {
        let size = [cells[0] as f32, cells[1] as f32];
        let seen: Vec<Option<[f32; 2]>> = self
            .points
            .iter()
            .map(|&p| project(camera, aspect, p).map(|(uv, _)| [uv[0] * size[0], uv[1] * size[1]]))
            .collect();
        let mut mask = Mask::new(cells);
        for f in &self.faces {
            if let [Some(a), Some(b), Some(c)] = f.map(|i| seen.get(i as usize).copied().flatten())
            {
                mask.face([a, b, c]);
            }
        }
        let lines = mask.lines();
        lines
            .into_iter()
            .map(|l| {
                l.into_iter()
                    .map(|p| [p[0] / size[0], p[1] / size[1]])
                    .collect()
            })
            .collect()
    }
}

/// Which of `faces` is nearest the eye under `at` (0..1 from the picture's
/// top left), and how far away it is there.
pub(super) fn nearest(
    points: &[[f32; 3]],
    faces: &[[u32; 3]],
    camera: &Camera,
    aspect: f32,
    at: [f32; 2],
) -> Option<(usize, f32)> {
    let seen: Vec<_> = points.iter().map(|&p| project(camera, aspect, p)).collect();
    let face = |(n, f): (usize, &[u32; 3])| {
        let [a, b, c] = f.map(|i| seen.get(i as usize).copied().flatten());
        let (a, b, c) = (a?, b?, c?);
        let cross = |p: [f32; 2], q: [f32; 2]| {
            (q[0] - p[0]) * (at[1] - p[1]) - (q[1] - p[1]) * (at[0] - p[0])
        };
        let (w0, w1, w2) = (cross(b.0, c.0), cross(c.0, a.0), cross(a.0, b.0));
        let area = w0 + w1 + w2;
        let inside =
            (w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0) || (w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0);
        (inside && area.abs() > 1e-9).then(|| (n, (w0 * a.1 + w1 * b.1 + w2 * c.1) / area))
    };
    let under = faces.iter().enumerate().filter_map(face);
    under.min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The part nearest the eye under `at` (0..1 from the picture's top left),
/// and how far away it is there.
pub fn at<'a>(
    shapes: &'a [PartShape],
    camera: &Camera,
    aspect: f32,
    at: [f32; 2],
) -> Option<(&'a PartShape, f32)> {
    shapes
        .iter()
        .filter_map(|s| Some((s, s.depth_at(camera, aspect, at)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// What `posed` carries as shapes: each by the point it is fitted to in
/// place of a region.
pub fn thing_shapes(posed: &Posed) -> Vec<PartShape> {
    let shape = |t: &super::fitted::Thing| PartShape::new((t.marker.clone(), String::new()), &t.piece, &t.nodes);
    posed.things.iter().map(shape).collect()
}

/// Which cells of a grid something covers.
struct Mask {
    w: usize,
    h: usize,
    on: Vec<bool>,
}

impl Mask {
    fn new([w, h]: [usize; 2]) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        Self {
            w,
            h,
            on: vec![false; w * h],
        }
    }

    fn has(&self, x: i64, y: i64) -> bool {
        let inside = x >= 0 && y >= 0 && x < self.w as i64 && y < self.h as i64;
        inside && self.on[y as usize * self.w + x as usize]
    }

    fn set(&mut self, p: [f32; 2]) {
        if p[0] >= 0.0 && p[1] >= 0.0 && p[0] < self.w as f32 && p[1] < self.h as f32 {
            self.on[p[1] as usize * self.w + p[0] as usize] = true;
        }
    }

    /// The cells whose middle is in the face, and those its edges run
    /// through, so a rod thinner than a cell shows too.
    fn face(&mut self, f: [[f32; 2]; 3]) {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil();
            // Off the picture by more than its own size: nothing to see.
            if !(0.0..=4.0 * (self.w + self.h) as f32).contains(&steps) {
                continue;
            }
            for i in 0..=steps as usize {
                let t = i as f32 / steps.max(1.0);
                self.set([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        let range = |k: usize, max: usize| {
            let lo = f
                .iter()
                .map(|p| p[k])
                .fold(f32::INFINITY, f32::min)
                .floor()
                .max(0.0);
            let hi = f
                .iter()
                .map(|p| p[k])
                .fold(f32::NEG_INFINITY, f32::max)
                .ceil()
                .min(max as f32);
            lo as usize..hi.max(0.0) as usize
        };
        let cross = |p: [f32; 2], q: [f32; 2], x: f32, y: f32| {
            (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
        };
        for y in range(1, self.h) {
            for x in range(0, self.w) {
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                let w = [0, 1, 2].map(|k| cross(f[k], f[(k + 1) % 3], cx, cy));
                if w.iter().all(|w| *w >= 0.0) || w.iter().all(|w| *w <= 0.0) {
                    self.on[y * self.w + x] = true;
                }
            }
        }
    }

    /// The closed lines between what is covered and what is not, their
    /// steps rounded off.
    fn lines(&self) -> Vec<Vec<[f32; 2]>> {
        // Each cell's open sides, going round it one way.
        let mut next: HashMap<(i64, i64), Vec<(i64, i64)>> = HashMap::new();
        let mut starts = Vec::new();
        for y in 0..self.h as i64 {
            for x in 0..self.w as i64 {
                if !self.has(x, y) {
                    continue;
                }
                let sides = [
                    (!self.has(x, y - 1), (x, y), (x + 1, y)),
                    (!self.has(x + 1, y), (x + 1, y), (x + 1, y + 1)),
                    (!self.has(x, y + 1), (x + 1, y + 1), (x, y + 1)),
                    (!self.has(x - 1, y), (x, y + 1), (x, y)),
                ];
                for (_, from, to) in sides.into_iter().filter(|s| s.0) {
                    next.entry(from).or_default().push(to);
                    starts.push(from);
                }
            }
        }
        let mut lines = Vec::new();
        for start in starts {
            let mut line = Vec::new();
            let mut at = start;
            while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
                line.push([at.0 as f32, at.1 as f32]);
                at = to;
            }
            if line.len() >= 4 {
                lines.push(line);
            }
        }
        // Holes of a cell or two are the grid's, not the part's.
        let most = lines.iter().map(Vec::len).max().unwrap_or(0);
        lines.retain(|l| l.len() > 12 || l.len() == most);
        lines.into_iter().map(|l| round_off(round_off(l))).collect()
    }
}

/// A closed line through the middles of `line`'s sides.
fn round_off(line: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let n = line.len();
    (0..n)
        .map(|i| {
            let (a, b) = (line[i], line[(i + 1) % n]);
            [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
        })
        .collect()
}

impl App {
    /// Each of `worn` built on its own, the way the picture draws it, kept
    /// until the model or its unsaved geometry changes.
    pub fn model_parts(
        &mut self,
        tag: TagId,
        worn: &[Worn],
    ) -> Result<Vec<Result<Arc<Piece>, String>>, String> {
        self.model_view_source(tag)?;
        let source = self.model_view.source.as_ref().ok_or("no model read")?;
        let missing: Vec<Worn> = worn
            .iter()
            .filter(|w| !source.parts.contains_key(*w))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let disc = self.disc();
            let (mut map, mut files) = self.painted_shown_map()?.open()?;
            let source = self.model_view.source.as_mut().ok_or("no model read")?;
            let (pickable, regions, key) = (&mut source.pickable, &source.regions, source.target.tag);
            let mut one = |(region, permutation): &Worn| {
                let picks: Vec<_> = regions
                    .iter()
                    .map(|r| (r.name.clone(), (r.name == *region).then(|| permutation.clone())))
                    .collect();
                pickable
                    .piece(&mut map, &mut files, key, &picks)
                    .map(Arc::new)
            };
            // All of them in one read: their pictures are in the same files.
            let mut of = std::hash::DefaultHasher::new();
            (key.0, &missing).hash(&mut of);
            let read = disc.read(("model parts", of.finish()), || {
                Ok(missing.iter().map(&mut one).collect::<Vec<_>>())
            });
            match read {
                Ok(pieces) => source.parts.extend(missing.into_iter().zip(pieces)),
                Err(why) => {
                    source.pickable.forget_decoded();
                    return Err(why);
                }
            }
        }
        let source = self.model_view.source.as_ref().ok_or("no model read")?;
        Ok(worn
            .iter()
            .map(|w| {
                source
                    .parts
                    .get(w)
                    .cloned()
                    .unwrap_or_else(|| Err("not read".into()))
            })
            .collect())
    }

    /// Every part `posed` draws, where it is. None while they are on their
    /// way from the disc.
    pub fn model_part_shapes(&mut self, tag: TagId, posed: &Posed) -> Option<Vec<PartShape>> {
        let worn = &posed.piece.picked;
        let parts = match self.model_parts(tag, worn) {
            Ok(parts) => parts,
            Err(why) if is_reading(&why) => return None,
            Err(_) => return Some(Vec::new()),
        };
        let shape = |(w, p): (&Worn, Result<Arc<Piece>, String>)| {
            Some(PartShape::new(w.clone(), &*p.ok()?, &posed.nodes))
        };
        Some(worn.iter().zip(parts).filter_map(shape).collect())
    }

    /// One version of a part by itself, at rest: its own picture.
    pub fn model_part_pose(&mut self, tag: TagId, region: &str, permutation: &str) -> Result<Posed, String> {
        let worn = [(region.to_owned(), permutation.to_owned())];
        let piece = self.model_parts(tag, &worn)?.pop().ok_or("not read")??;
        let nodes = posed_nodes(&piece.skeleton, &player::rest(piece.skeleton.len()), &Matrix::IDENTITY)?;
        let bounds = piece.bounds().ok_or("this version draws nothing")?;
        Ok(Posed {
            parents: piece.skeleton.iter().map(|n| n.parent).collect(),
            sphere: crate::app::anim::sphere_of(Some(bounds)),
            reach: piece.reach(),
            visible: Default::default(),
            piece,
            nodes,
            things: Vec::new(),
            bounds,
            markers: Vec::new(),
            entry: None,
            frame: 0.0,
            notes: Vec::new(),
        })
    }

    /// Material `material` of the render model `mode` is `shader`, a tag as
    /// `group:name`, on every part that has it. One undo step.
    pub fn model_part_shader(&mut self, mode: TagId, material: usize, shader: &str) -> Result<(), String> {
        let name = shader.rsplit(['\\', ':']).next().unwrap_or(shader);
        self.tag_step(format!("{name} on the model"), |app| {
            super::set(app, mode, &format!("materials[{material}].shader"), serde_json::json!(shader))
        })
    }

    /// How many frames the animation `name` of `tag`'s model has.
    pub fn model_clip_frames(&mut self, tag: TagId, name: &str) -> Option<usize> {
        self.model_view_source(tag).ok()?;
        let chain = self.model_view_chain()?.as_ref().ok()?;
        let found = chain.animations.iter().find(|e| e.name == name)?;
        Some(found.frames)
    }

    /// The shaders `region` is made of when it shows `permutation`, as
    /// `group:name`, with the element of the render model each is in.
    pub fn model_part_shaders(
        &mut self,
        tag: TagId,
        region: &str,
        permutation: &str,
    ) -> Vec<(usize, String)> {
        let worn = [(region.to_owned(), permutation.to_owned())];
        let Some(Ok(piece)) = self.model_parts(tag, &worn).ok().and_then(|mut p| p.pop()) else {
            return Vec::new();
        };
        let model = &piece.model.model;
        let mut used: Vec<usize> = model
            .draws
            .iter()
            .chain(&model.transparents)
            .map(|d| usize::from(d.material))
            .collect();
        used.sort_unstable();
        used.dedup();
        let read = tag_api::read_tag(self.shown_tags(), piece.mode).unwrap_or_default();
        used.into_iter()
            .map(|m| {
                (
                    m,
                    read["fields"]["materials"][m]["shader"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
