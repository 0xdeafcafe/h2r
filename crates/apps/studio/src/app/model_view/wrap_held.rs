//! A weapon has one model in the player's hands and another that everybody
//! else sees. Both can wear one picture, each with a wrap of its own. What
//! was moved on the one lies elsewhere on the other until that is matched:
//! its faces go where those went that they lay on
//! (docs/apps/studio/design/model.md, "Wrap").
//!
//! Where a face lay before is known while its mesh is open, so what is
//! matched is what was moved since the level was opened.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp};
use geometry_edit::{Target as MeshTarget, TargetKind};
use map::TagId;

use super::Target;
use super::laid::Made;
use super::wrap_edit::{NO_LEVEL, PINNED};
use super::wrap_far::{Follow, Nears, Place, corners_of, ends, follow, wear_one};
use crate::app::App;
use crate::app::frame::plural;

const ONE: &str = "It has one model alone";
const OTHERS: &str = "The two wear different pictures, so there is nothing to match";
const NOTHING: &str = "Nothing was moved on this one since the level was opened";
const RESHAPED: &str = "The shape of what was moved was changed too, so where it lay before is not known";
const ALIKE: &str = "The other lies the same way already";
/// Two models closer than this share of the first's length stand in one
/// place.
const APART: f64 = 0.1;

/// The two models of a weapon.
pub(crate) struct Two {
    /// The one that shows is the one in the player's hands.
    pub hands: bool,
    /// Both wear a picture in the same way.
    pub same: Result<bool, String>,
    pub faces: Result<usize, String>,
    /// Why the other can't be laid as this one is.
    pub off: Option<String>,
}

/// How far a model in the box `far` is from where one in the box `near`
/// stands: the one in the hands can be made round another point.
fn beside(near: [Place; 2], far: [Place; 2]) -> Place {
    let mid = |of: [Place; 2], i: usize| (of[0][i] + of[1][i]) * 0.5;
    let by = [0, 1, 2].map(|i| mid(far, i) - mid(near, i));
    let long = (0..3).map(|i| near[1][i] - near[0][i]).fold(0.0, f64::max);
    if by.iter().all(|d| d.abs() <= long * APART) { [0.0; 3] } else { by }
}

/// Whether the faces of `a` are those of `b`, corner by corner.
fn one_shape(a: &Mesh, b: &Mesh) -> bool {
    a.face_ids().eq(b.face_ids()) && a.face_ids().all(|f| a.face_loops(f).len() == b.face_loops(f).len())
}

/// The pairs of materials, one of `far` and one of `near`, that lay a picture
/// in the same way.
fn pairs(far: &[Made], near: &[Made]) -> HashSet<(u16, u16)> {
    let each = far.iter().flat_map(|a| near.iter().map(move |b| (a.material, b.material)));
    each.filter(|(a, b)| wear_one((far, *a), (near, *b))).collect()
}

/// A mesh as it was opened and as it is.
type Opened = (MeshTarget, Arc<Mesh>, Arc<Mesh>);
type Steps = Vec<(MeshTarget, Vec<MeshOp>)>;

/// The steps that lay `far` as `near` was laid, and how many faces lie on
/// nothing they could go with.
fn matched(near: &[(&Mesh, &Mesh)], far: &[Opened], wears: &HashSet<(u16, u16)>) -> Result<(Steps, usize), String> {
    let nears = Nears::of(near);
    let round = ends(far.iter().flat_map(|(_, was, _)| corners_of(was)));
    let by = nears.ends().zip(round).map_or([0.0; 3], |(near, far)| beside(near, far));
    let (mut steps, mut lost) = (Vec::new(), 0);
    for (target, was, now) in far {
        // From where it lay when the other did too, not from where it was
        // moved by itself.
        let from = if one_shape(was, now) { was } else { now };
        let Follow { mut corners, lost: l } = follow(&nears, from, by, |far, near| wears.contains(&(far, near)));
        lost += l;
        corners.retain(|(f, k, uv)| now.face_corners(FaceId(*f))[*k as usize].uv != *uv);
        if corners.iter().any(|(f, k, _)| now.uv_pinned(now.face_loops(FaceId(*f))[*k as usize])) {
            return Err(format!("On the other model: {PINNED}"));
        }
        if !corners.is_empty() {
            steps.push((*target, vec![MeshOp::UvPlace { corners }]));
        }
    }
    Ok((steps, lost))
}

impl App {
    /// The other of the two models of weapon `tag`; nothing for a thing with
    /// one.
    pub(crate) fn other_model(&mut self, tag: TagId) -> Option<TagId> {
        self.model_setup(tag).ok()?.target.other
    }

    /// What there is to say of the two models of the weapon that shows
    /// `target`; nothing for a thing with one.
    pub(crate) fn wrap_two(&mut self, target: &Target) -> Option<Two> {
        let other = target.other?;
        self.sync_modeling();
        let same = self.one_picture(target.mode, other);
        let off = match &same {
            Ok(shared) => self.match_off(target.mode, *shared),
            Err(why) => Some(why.clone()),
        };
        let faces = self.other_faces(other);
        Some(Two { hands: target.hands, same, faces, off })
    }

    /// Count each drawn triangle once. Asking for the other model's pose
    /// here would replace the open model and lose the current selection.
    fn other_faces(&mut self, mode: TagId) -> Result<usize, String> {
        let key = (self.session.world_rev(), self.shown_tags().rev(), self.modeling.session.rev(), mode);
        if let Some((_, faces)) = self.model_view.wraps.other_faces.as_ref().filter(|(k, _)| *k == key) {
            return faces.clone();
        }
        let shown = self.painted_shown_map()?;
        let faces = self.disc().read(("other wrap faces", u64::from(mode.0)), || {
            let (mut map, mut files) = shown.open()?;
            let mut other = super::Pickable::read(&mut map, &mut files, mode)?;
            let meshes = self.model_section_meshes(mode, other.sections());
            let edits: Vec<_> = meshes.iter().filter_map(|(i, m)| super::section_edit(*i, m)).collect();
            if let Some(why) = other.set_edits(&edits).into_iter().next() {
                return Err(why);
            }
            let piece = other.piece(&mut map, &mut files, mode, &[])?;
            Ok(super::laid::triangles(&piece).len())
        });
        if !faces.as_ref().is_err_and(|why| crate::app::art_reads::is_reading(why)) {
            self.model_view.wraps.other_faces = Some((key, faces.clone()));
        }
        faces
    }

    /// Whether render models `a` and `b` wear a picture in the same way.
    fn one_picture(&mut self, a: TagId, b: TagId) -> Result<bool, String> {
        let key = (self.session.world_rev(), self.shown_tags().rev(), a, b);
        if let Some((_, same)) = self.model_view.wraps.two.as_ref().filter(|(at, _)| *at == key) {
            return Ok(*same);
        }
        let two = (u64::from(a.0) << 32) | u64::from(b.0);
        let read = self.disc().read(("two models", two), || Ok(!pairs(&self.all_materials(b), &self.all_materials(a)).is_empty()));
        // While a page waits for the disc it is not known yet.
        let same = read?;
        self.model_view.wraps.two = Some((key, same));
        Ok(same)
    }

    fn match_off(&self, mode: TagId, same: bool) -> Option<String> {
        if self.browsing().is_some() || !self.session.is_open() {
            return Some(NO_LEVEL.to_owned());
        }
        if !same {
            return Some(OTHERS.to_owned());
        }
        let session = &self.modeling.session;
        let ours = |t: &MeshTarget| t.kind == TargetKind::ModeSection && t.tag == mode;
        let touched = session.open_targets().iter().any(|t| ours(t) && !session.ops(*t).is_empty());
        (!touched).then(|| NOTHING.to_owned())
    }

    /// The meshes of `mode`, of the copies drawn from near alone or of all,
    /// read where they are not in hand yet, and how many can't be read.
    fn meshes_of(&mut self, mode: TagId, near: bool) -> Result<(Vec<Opened>, usize), String> {
        let most = if near { 1 } else { usize::MAX };
        let all: BTreeSet<usize> = self.model_copies(mode)?.into_iter().flat_map(|c| c.sections.into_iter().take(most)).collect();
        let targets: Vec<MeshTarget> = all.iter().map(|s| MeshTarget::new(TargetKind::ModeSection, mode, *s as u32)).collect();
        // Those that do not read are counted as missing.
        self.open_meshes(&targets)?;
        let session = &self.modeling.session;
        let read: Vec<Opened> = targets.into_iter().filter_map(|t| Some((t, session.original(t)?.clone(), session.mesh(t)?.clone()))).collect();
        let missing = all.len() - read.len();
        Ok((read, missing))
    }

    /// Lays the other model of weapon `tag` as the one that shows is laid,
    /// in one step of Undo: what is to be said of it. The pictures stay, as
    /// what was moved took its paint along on them.
    pub(crate) fn wrap_match(&mut self, tag: TagId) -> Result<Vec<String>, String> {
        let target = self.model_setup(tag)?.target;
        let (mode, other) = (target.mode, target.other.ok_or(ONE)?);
        if let Some(why) = self.wrap_two(&target).and_then(|two| two.off) {
            return Err(why);
        }
        let (near, _) = self.meshes_of(mode, true)?;
        let (far, missing) = self.meshes_of(other, false)?;
        // One whose faces are others now is taken as it is.
        let near: Vec<(&Mesh, &Mesh)> = near.iter().map(|(_, was, now)| (if one_shape(was, now) { &**was } else { &**now }, &**now)).collect();
        if !Nears::of(&near).any_moved() {
            let session = &self.modeling.session;
            let reshaped = session.open_targets().into_iter().filter(|t| t.kind == TargetKind::ModeSection && t.tag == mode);
            let reshaped = reshaped.filter_map(|t| Some((session.original(t)?, session.mesh(t)?))).any(|(was, now)| !one_shape(was, now));
            return Err(if reshaped { RESHAPED } else { NOTHING }.to_owned());
        }
        let two = (u64::from(mode.0) << 32) | u64::from(other.0);
        let wears = self.disc().read(("wears of two models", two), || Ok(pairs(&self.all_materials(other), &self.all_materials(mode))))?;
        let (steps, lost) = matched(&near, &far, &wears)?;
        let mut said = Vec::new();
        if missing > 0 {
            said.push(format!("{} of the other can't be read, so {} as {}", plural(missing, "part", "parts"), if missing == 1 { "it stays" } else { "they stay" }, if missing == 1 { "it was" } else { "they were" }));
        }
        if lost > 0 {
            said.push(format!("{} of the other may show the wrong paint, as {} where nothing of this one does", plural(lost, "face", "faces"), if lost == 1 { "it lies" } else { "they lie" }));
        }
        if steps.is_empty() {
            return Err(if said.is_empty() { ALIKE.to_owned() } else { said.join(". ") });
        }
        self.modeling.session.seal();
        self.modeling.session.apply_many(&steps, None).map_err(|e| e.to_string())?;
        self.push_geometry_changes();
        said.insert(0, "The other lies the same way now".to_owned());
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::{SelectHow, SelectMode, fixtures};

    fn apply(mesh: &Mesh, faces: &[u32], matrix: [[f32; 3]; 2]) -> Mesh {
        let mut now = mesh.clone();
        now.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        now.apply(&MeshOp::Select { ids: faces.to_vec(), how: SelectHow::Set }).unwrap();
        now.apply(&MeshOp::UvTransform { matrix }).unwrap();
        now
    }

    fn up(by: f32) -> [[f32; 3]; 2] {
        [[1.0, 0.0, 0.0], [0.0, 1.0, by]]
    }

    fn uv(mesh: &Mesh, f: u32) -> Vec<[f32; 2]> {
        mesh.face_corners(FaceId(f)).iter().map(|c| c.uv).collect()
    }

    fn close(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (0..2).all(|i| (a[i] - b[i]).abs() < 1e-5))
    }

    /// `far` once it is matched with what `near` was and is; every material
    /// goes with every other.
    fn along(near: [&Mesh; 2], far: [&Mesh; 2]) -> Option<Mesh> {
        let t = MeshTarget::new(TargetKind::ModeSection, TagId(1), 0);
        let all = |m: &Mesh| m.face_ids().map(|f| m.face_material(f)).collect::<BTreeSet<_>>();
        let wears = all(far[0]).into_iter().flat_map(|a| all(near[0]).into_iter().map(move |b| (a, b))).collect();
        let (steps, _) = matched(&[(near[0], near[1])], &[(t, Arc::new(far[0].clone()), Arc::new(far[1].clone()))], &wears).unwrap();
        let (_, ops) = steps.into_iter().next()?;
        let mut out = far[1].clone();
        ops.iter().for_each(|op| {
            out.apply(op).unwrap();
        });
        Some(out)
    }

    #[test]
    fn the_other_is_laid_as_the_one_that_was_moved() {
        let near = fixtures::grid(4, 1, 1.0);
        let far = fixtures::grid(2, 1, 2.0);
        let now = apply(&near, &[0, 1], up(0.25));
        let out = along([&near, &now], [&far, &far]).unwrap();
        assert!(close(&uv(&out, 0), &uv(&apply(&far, &[0], up(0.25)), 0)));
        assert_eq!(uv(&out, 1), uv(&far, 1), "nothing under it was moved");
        assert!(along([&near, &now], [&far, &out]).is_none(), "a second time has nothing to do");
    }

    #[test]
    fn what_was_moved_on_the_other_by_itself_goes_from_where_it_lay() {
        let near = fixtures::grid(2, 1, 1.0);
        let now = apply(&near, &[0], up(0.25));
        let far = apply(&near, &[0, 1], up(-0.5));
        let out = along([&near, &now], [&near, &far]).unwrap();
        assert!(close(&uv(&out, 0), &uv(&now, 0)));
        assert_eq!(uv(&out, 1), uv(&far, 1), "that was not moved here");
    }

    #[test]
    fn a_pinned_point_of_the_other_is_not_moved() {
        let near = fixtures::grid(2, 1, 1.0);
        let now = apply(&near, &[0], up(0.25));
        let mut far = near.clone();
        far.apply(&MeshOp::UvPinCorners { corners: vec![(0, 0)], pinned: true }).unwrap();
        let t = MeshTarget::new(TargetKind::ModeSection, TagId(1), 0);
        let material = near.face_material(FaceId(0));
        let far = [(t, Arc::new(near.clone()), Arc::new(far))];
        assert!(matched(&[(&near, &now)], &far, &[(material, material)].into()).is_err());
        assert!(matched(&[(&near, &now)], &far, &HashSet::new()).unwrap().0.is_empty(), "it wears another picture");
    }

    #[test]
    fn a_model_made_round_another_point_is_put_beside() {
        let near = [[0.0; 3], [10.0, 2.0, 2.0]];
        assert_eq!(beside(near, [[0.5, 0.0, 0.0], [9.8, 2.0, 2.0]]), [0.0; 3], "it lacks a little at its ends");
        assert_eq!(beside(near, [[5.0, 0.0, -4.0], [15.0, 2.0, -2.0]]), [5.0, 0.0, -4.0]);
    }
}
