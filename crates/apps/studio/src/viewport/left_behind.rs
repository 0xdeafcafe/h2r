//! Where what is being moved stood (docs/apps/studio/editor-scenario.md,
//! "Where it was"): each thing's own model at the place it left, see-through,
//! while the thing itself goes. One whose model is still read, and one with no
//! model, is its outline there. A structure of the player's pack is its faces.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::gameplay_view::Target;
use scenario_edit::geometry::{self, Marker, Vec3, glyph_scale, transform};
use scenario_edit::native_view::preview::Piece;
use scenario_edit::render::Instance;
use scenario_edit::{BlockKind, Session, Stood};

use super::ghost::Stand;
use super::selection_outline::{Outline, Style};
use super::stage::Stage;
use super::{Gpu, Over, ViewportView, placement_outline};

/// The model of a thing the level places.
#[derive(Clone)]
pub(crate) enum Own {
    /// It is being read.
    Reading,
    Model(Arc<Piece>),
    /// It has none.
    None,
}

/// The selection as it stood when it was last at rest.
#[derive(Default)]
pub(super) struct Left {
    rows: Vec<(BlockKind, usize)>,
    rev: Option<u64>,
    markers: Vec<Marker>,
    stood: Option<Stood>,
    /// The models of what is going.
    models: Vec<(TagId, Own)>,
    ink: Outline,
}

fn stand(m: &Marker) -> Stand {
    Stand { at: m.position, axes: m.axes, scale: m.scale }
}

fn is_same(a: &Marker, b: &Marker) -> bool {
    let near = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    near(a.position, b.position) && a.axes.iter().zip(b.axes).all(|(a, b)| near(*a, b)) && (a.scale - b.scale).abs() < 1e-4
}

/// `p`, a point of `now`, where it was on `was`.
fn back(p: Vec3, now: &Marker, was: &Marker) -> Vec3 {
    let by = geometry::sub(p, now.position);
    (0..3).fold(was.position, |at, k| geometry::add(at, geometry::scale(was.axes[k], geometry::dot(by, now.axes[k]))))
}

impl Left {
    /// Follows the selection until it goes: at rest, and when other things
    /// are picked.
    fn follow(&mut self, session: &Session, goes: bool) {
        let rows = session.selection();
        let stood = session.selected_stood();
        let same = rows == self.rows && self.stood.as_ref().map(|s| s.id) == stood.map(|s| s.id);
        let rev = session.markers_rev();
        if same && (goes || (self.rev == Some(rev) && self.stood.as_ref() == stood)) {
            return;
        }
        self.markers = session.markers().iter().filter(|m| rows.contains(&(m.block, m.index))).copied().collect();
        self.stood = stood.cloned();
        (self.rows, self.rev) = (rows, Some(rev));
        self.models.clear();
    }

    /// Each that is no longer where it was: as it was, and as it is.
    fn gone(&self, session: &Session) -> Vec<(Marker, Marker)> {
        // Both are in the order of their blocks.
        let mut rest = session.markers().iter();
        self.markers
            .iter()
            .filter_map(|was| {
                let now = rest.find(|m| (m.block, m.index) == (was.block, was.index))?;
                (!is_same(was, now)).then_some((*was, *now))
            })
            .collect()
    }

    /// The structure that is no longer where it was, as it was.
    fn gone_stood(&self, session: &Session) -> Option<&Stood> {
        let now = session.selected_stood()?;
        self.stood.as_ref().filter(|was| was.id == now.id && (was.position != now.position || was.yaw != now.yaw))
    }

    /// Whether anything of the selection is not just where it was.
    pub(super) fn is_gone(&self, session: &Session) -> bool {
        let now = session.markers();
        self.gone_stood(session).is_some() || self.markers.iter().any(|was| now.iter().find(|m| (m.block, m.index) == (was.block, was.index)).is_some_and(|m| m != was))
    }

    fn model(&mut self, stage: &mut dyn Stage, tag: TagId) -> Own {
        if let Some((_, own)) = self.models.iter().find(|(of, own)| *of == tag && !matches!(own, Own::Reading)) {
            return own.clone();
        }
        let own = stage.own_model(tag);
        if matches!(own, Own::Reading) {
            crate::perf::keep_drawing("the model of what moves");
        }
        self.models.retain(|(of, _)| *of != tag);
        self.models.push((tag, own.clone()));
        own
    }
}

impl ViewportView {
    /// Something of the selection is under way, by a handle or by the keys.
    pub(super) fn is_carrying(&self) -> bool {
        self.modal.is_some() || self.holds.any()
    }

    /// The selection goes: what it left is drawn, under every handle.
    pub(super) fn left_behind(&mut self, ui: &Ui, stage: &mut dyn Stage, gpu: &mut Gpu<'_>, over: &Over<'_>) {
        let goes = self.is_carrying();
        self.left.follow(stage.desk().session, goes);
        if !goes {
            return self.ghosts_left(ui, gpu, over);
        }
        let gone = self.left.gone(stage.desk().session);
        let mut outlined = Vec::new();
        for (was, now) in gone {
            let own = was.object.map_or(Own::None, |tag| self.left.model(stage, tag));
            let Own::Model(piece) = own else {
                outlined.push((was, now));
                continue;
            };
            let left = &mut self.tools.ghost.left;
            match left.iter_mut().find(|(of, _)| Arc::ptr_eq(of, &piece)) {
                Some((_, stands)) => stands.push(stand(&was)),
                None => left.push((piece, vec![stand(&was)])),
            }
        }
        self.ghosts_left(ui, gpu, over);
        self.outline_left(ui, stage, over, &outlined);
    }

    fn outline_left(&mut self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>, things: &[(Marker, Marker)]) {
        let session = stage.desk().session;
        let stood = self.left.gone_stood(session).cloned();
        if things.is_empty() && stood.is_none() {
            return;
        }
        let size = over.size.map(|v| v.round().clamp(1.0, 8192.0) as u32);
        let matrix = over.camera.view_proj(over.size[0] / over.size[1].max(1.0));
        let mut key = DefaultHasher::new();
        matrix.map(|v| v.map(f32::to_bits)).hash(&mut key);
        (session.art_rev(), session.native_loaded(), stood.as_ref().map(|s| s.id)).hash(&mut key);
        for (was, _) in things {
            (was.block, was.index).hash(&mut key);
            was.position.map(f32::to_bits).hash(&mut key);
            was.axes.map(|v| v.map(f32::to_bits)).hash(&mut key);
        }
        let (marks, eye) = (&self.picture_marks, over.camera.eye());
        self.left.ink.update(key.finish(), size, |ink| {
            let clip = |[x, y, z]: Vec3| transform(&matrix, [x, y, z, 1.0]);
            for (was, now) in things {
                if let Some(tag) = was.object.filter(|_| placement_outline::has_model(session, was)) {
                    placement_outline::model(ink, session, tag, None, &matrix, &Instance::of(was, false));
                    continue;
                }
                let Some(mark) = marks.index().iter().find(|a| a.covers(Target::Placement(was.block, was.index))) else { continue };
                for tri in mark.outline_glyphs(marks.palette()).as_chunks::<3>().0 {
                    ink.push_clip(tri.map(|v| {
                        let (centre, at) = (back(v.center, now, was), back(v.position, now, was));
                        let large = glyph_scale(eye, centre);
                        clip(std::array::from_fn(|i| centre[i] + (at[i] - centre[i]) * large))
                    }));
                }
            }
            for face in stood.iter().flat_map(|s| s.faces.iter().map(|face| face.map(|p| s.point(p)))) {
                ink.push_clip(face.map(clip));
            }
        });
        self.left.ink.draw(ui, over.rect(), Style::Hovered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(position: Vec3, yaw: f32) -> Marker {
        Marker { block: BlockKind::Weapons, index: 0, position, axes: geometry::rotation([yaw, 0.0, 0.0]), scale: 1.0, object: None }
    }

    #[test]
    fn a_mark_goes_back_with_the_thing_it_marks() {
        let (was, now) = (marker([1.0, 0.0, 0.0], 0.0), marker([5.0, 2.0, 0.0], std::f32::consts::FRAC_PI_2));
        // Ahead of it, wherever ahead is.
        let p = back([5.0, 3.0, 0.5], &now, &was);
        assert!(p.iter().zip([2.0, 0.0, 0.5]).all(|(a, b)| (a - b).abs() < 1e-5), "{p:?}");
        assert!(is_same(&was, &was) && !is_same(&was, &now));
        assert!(!is_same(&was, &Marker { scale: 1.2, ..was }), "one that grows is somewhere else too");
    }
}
