//! The plainer copies of a part, that are drawn from further away, wear the
//! same pictures as the near one. When faces of that are moved on them, what
//! lies in the same place on the copies goes along
//! (docs/apps/studio/design/model.md, "Wrap").
//!
//! Nothing says which face of a copy is which of the near one's. It is known
//! by where it lies: the face goes with the piece its middle lies on, and of
//! several that lie there with the one that is nearest to it on the model.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use geometry_edit::mesh_edit::{Mesh, MeshOp};
use geometry_edit::{Target as MeshTarget, TargetKind};
use map::TagId;

use super::laid::{Made, Sheet};
use super::wrap_edit::Change;
use crate::app::App;
use crate::app::frame::plural;

/// Places closer than this lie in one place, in pictures.
const SAME: f64 = 1.0 / 512.0;
/// A face farther than this from all the near copy has lies on none of it.
const REACH: f64 = 1.0 / 32.0;

pub(super) type Place = [f64; 3];

fn place(p: [f32; 3]) -> Place {
    p.map(f64::from)
}

fn on_picture([u, v]: [f32; 2]) -> Place {
    [f64::from(u), f64::from(v), 0.0]
}

fn less(a: Place, b: Place) -> Place {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Place, b: Place) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How far `p` is from triangle `t`, and how much of each corner there is
/// where it lies on the plane of that; nothing for one that has no size.
fn from([a, b, c]: &[Place; 3], p: Place) -> (f64, Option<[f64; 3]>) {
    let (ab, ac, ap) = (less(*b, *a), less(*c, *a), less(p, *a));
    let (bb, bc, cc, pb, pc) = (dot(ab, ab), dot(ab, ac), dot(ac, ac), dot(ap, ab), dot(ap, ac));
    let d = bb * cc - bc * bc;
    let share = (d > 1e-8 * bb * cc).then(|| {
        let (v, w) = ((cc * pb - bc * pc) / d, (bb * pc - bc * pb) / d);
        [1.0 - v - w, v, w]
    });
    if let Some([u, v, w]) = share
        && u.min(v).min(w) >= 0.0
    {
        let off = less(ap, [0, 1, 2].map(|i| ab[i] * v + ac[i] * w));
        return (dot(off, off).sqrt(), share);
    }
    let side = |a: Place, b: Place| {
        let (along, to) = (less(b, a), less(p, a));
        let long = dot(along, along);
        let t = if long > 0.0 { (dot(to, along) / long).clamp(0.0, 1.0) } else { 0.0 };
        let off = less(to, along.map(|v| v * t));
        dot(off, off).sqrt()
    };
    (side(*a, *b).min(side(*b, *c)).min(side(*c, *a)), share)
}

/// A triangle of the near copy: where it is on the model, and where it lies
/// before and after.
struct Near {
    material: u16,
    piece: usize,
    at: [Place; 3],
    was: [Place; 3],
    now: [Place; 3],
    /// What it takes up of the picture before.
    low: [f64; 2],
    high: [f64; 2],
}

impl Near {
    /// `p` can't lie closer to it than this.
    fn least(&self, p: Place) -> f64 {
        [0, 1].map(|i| (self.low[i] - p[i]).max(p[i] - self.high[i]).max(0.0)).into_iter().fold(0.0, f64::max)
    }

    /// Where what lies at `p`, and is at `at` on the model, goes with it.
    fn takes(&self, p: Place, at: Place) -> [f32; 2] {
        let share = from(&self.was, p).1.or_else(|| from(&self.at, at).1).unwrap_or([1.0 / 3.0; 3]);
        [0, 1].map(|i| (0..3).map(|c| share[c] * self.now[c][i]).sum::<f64>() as f32)
    }
}

/// The triangles of a mesh by their pieces: those that lie side by side
/// before and after are of one.
pub(super) struct Nears {
    all: Vec<Near>,
    /// Whether each piece lies somewhere else after.
    moved: Vec<bool>,
}

/// The box round `all`.
pub(super) fn ends(all: impl Iterator<Item = Place>) -> Option<[Place; 2]> {
    let each = |a: Place, b: Place, of: fn(f64, f64) -> f64| [0, 1, 2].map(|i| of(a[i], b[i]));
    all.map(|p| [p; 2]).reduce(|a, b| [each(a[0], b[0], f64::min), each(a[1], b[1], f64::max)])
}

/// The same of the corners of `mesh`.
pub(super) fn corners_of(mesh: &Mesh) -> impl Iterator<Item = Place> {
    mesh.face_ids().flat_map(move |f| mesh.face_loops(f)).map(move |l| place(mesh.position(mesh.loop_vert(l))))
}

fn root(of: &mut [usize], mut n: usize) -> usize {
    while of[n] != n {
        of[n] = of[of[n]];
        n = of[n];
    }
    n
}

impl Nears {
    fn new(was: &Mesh, now: &Mesh) -> Self {
        Self::of(&[(was, now)])
    }

    /// Of several meshes, each as it was and as it is: both have the same
    /// faces.
    pub(super) fn of(meshes: &[(&Mesh, &Mesh)]) -> Self {
        type End = [u32; 7];
        let mut all = Vec::new();
        let mut of: Vec<usize> = Vec::new();
        let mut sides: HashMap<[End; 2], usize> = HashMap::new();
        for (was, now, f) in meshes.iter().flat_map(|(was, now)| was.face_ids().map(move |f| (*was, *now, f))) {
            let corners: Vec<([f32; 3], [f32; 2], [f32; 2])> = {
                let after = now.face_corners(f);
                was.face_loops(f).into_iter().zip(after).map(|(l, c)| (was.position(was.loop_vert(l)), was.corner(l).uv, c.uv)).collect()
            };
            let first = all.len();
            for n in 2..corners.len() {
                let t = [corners[0], corners[n - 1], corners[n]];
                let lies = t.map(|c| on_picture(c.1));
                let [low, high] = [f64::min as fn(f64, f64) -> f64, f64::max].map(|of| [0, 1].map(|i| of(of(lies[0][i], lies[1][i]), lies[2][i])));
                all.push(Near { material: was.face_material(f), piece: 0, at: t.map(|c| place(c.0)), was: lies, now: t.map(|c| on_picture(c.2)), low, high });
                of.push(first);
            }
            if all.len() == first {
                continue;
            }
            // Nought has one form.
            let end = |(at, was, now): ([f32; 3], [f32; 2], [f32; 2])| -> End { [at[0], at[1], at[2], was[0], was[1], now[0], now[1]].map(|v| (v + 0.0).to_bits()) };
            for n in 0..corners.len() {
                let mut side = [end(corners[n]), end(corners[(n + 1) % corners.len()])];
                side.sort_unstable();
                if let Some(other) = sides.insert(side, first) {
                    let (a, b) = (root(&mut of, other), root(&mut of, first));
                    of[a] = b;
                }
            }
        }
        let mut moved = vec![false; all.len()];
        for (n, t) in all.iter_mut().enumerate() {
            t.piece = root(&mut of, n);
            moved[t.piece] |= t.was != t.now;
        }
        Self { all, moved }
    }

    /// Any of it lies somewhere else after.
    pub(super) fn any_moved(&self) -> bool {
        self.moved.contains(&true)
    }

    /// The box round it on the model.
    pub(super) fn ends(&self) -> Option<[Place; 2]> {
        ends(self.all.iter().flat_map(|t| t.at))
    }

    /// The one of those `which` picks that `p` lies on, or closest to, and
    /// how close that is. One that takes up nothing of the picture is asked
    /// after those that do when `sized`.
    fn at(&self, p: Place, at: Place, sized: bool, which: impl Fn(&Near) -> bool) -> Option<(&Near, f64)> {
        let mut best: Option<(&Near, bool, f64, f64)> = None;
        for t in self.all.iter().filter(|t| which(t)) {
            if best.is_some_and(|(_, flat, lies, _)| !flat && t.least(p) > lies + SAME) {
                continue;
            }
            let (lies, share) = from(&t.was, p);
            let flat = sized && share.is_none();
            let is = |lies: f64| if lies < SAME { 0.0 } else { lies };
            let far = from(&t.at, at).0;
            if best.is_none_or(|(_, f, l, a)| (flat, is(lies), far) < (f, is(l), a)) {
                best = Some((t, flat, lies, far));
            }
        }
        best.map(|(t, _, lies, _)| (t, lies))
    }
}

/// Where the corners of a copy go.
#[derive(Debug, Default)]
pub(super) struct Follow {
    pub(super) corners: Vec<(u32, u32, [f32; 2])>,
    /// How many of its faces show what was moved there, and lie on nothing
    /// they could go with.
    pub(super) lost: usize,
}

/// What of `far` goes along when `near` is changed. `goes` says whether what
/// is of a material of `far` can go with what is of one of `near`, and
/// `beside` how far `far` is from where it stands on the model.
pub(super) fn follow(near: &Nears, far: &Mesh, beside: Place, goes: impl Fn(u16, u16) -> bool) -> Follow {
    let mut out = Follow::default();
    // A corner several faces share goes to one place.
    let mut gone: HashMap<(usize, [u32; 5]), [f32; 2]> = HashMap::new();
    for f in far.face_ids() {
        let material = far.face_material(f);
        let ours = |t: &Near| goes(material, t.material);
        let stands = |at: [f32; 3]| less(place(at), beside);
        let corners: Vec<([f32; 3], [f32; 2])> = far.face_loops(f).into_iter().map(|l| (far.position(far.loop_vert(l)), far.corner(l).uv)).collect();
        let mid = |all: &dyn Fn(usize) -> Place| [0, 1, 2].map(|i| (0..corners.len()).map(|n| all(n)[i]).sum::<f64>() / corners.len() as f64);
        let (lies, at) = (mid(&|n| on_picture(corners[n].1)), mid(&|n| stands(corners[n].0)));
        let Some((on, off)) = near.at(lies, at, false, ours) else { continue };
        if off > REACH {
            out.lost += usize::from(near.all.iter().any(|t| near.moved[t.piece] && ours(t) && from(&t.now, lies).0 < SAME));
            continue;
        }
        if !near.moved[on.piece] {
            continue;
        }
        for (n, (at, uv)) in corners.iter().enumerate() {
            let key = (on.piece, [at[0], at[1], at[2], uv[0], uv[1]].map(|v| (v + 0.0).to_bits()));
            let to = *gone.entry(key).or_insert_with(|| {
                let (p, at) = (on_picture(*uv), stands(*at));
                near.at(p, at, true, |t| t.piece == on.piece && ours(t)).map_or(*uv, |(t, _)| t.takes(p, at))
            });
            out.corners.push((f.0, n as u32, to));
        }
    }
    out
}

/// Whether two materials, each the one of that number of its model, lay a
/// picture in the same way.
pub(super) fn wear_one((made, a): (&[Made], u16), (others, b): (&[Made], u16)) -> bool {
    fn sheets(made: &[Made], m: u16) -> &[Sheet] {
        made.iter().find(|x| x.material == m).map_or(&[], |x| &x.sheets)
    }
    sheets(made, a).iter().any(|s| sheets(others, b).iter().any(|t| (s.bitmap, s.image, s.tile.unwrap_or_default()) == (t.bitmap, t.image, t.tile.unwrap_or_default())))
}

/// Steps for the copies, and what is to be said of them.
type Along = (Vec<(MeshTarget, Vec<MeshOp>)>, Vec<String>);

impl App {
    /// What becomes of the copies drawn from further away of the parts of
    /// `tag`'s model that `changes` changes.
    pub(super) fn wrap_far(&mut self, tag: TagId, changes: &[Change]) -> Result<Along, String> {
        let changed: Vec<(MeshTarget, Nears)> = changes.iter().filter_map(|(t, was, now)| Some((*t, Nears::new(was, now.as_ref()?)))).filter(|(_, n)| n.moved.contains(&true)).collect();
        let Some(mode) = changed.first().map(|(t, _)| t.tag) else { return Ok(Default::default()) };
        let copies = self.model_copies(mode)?;
        let near_of = |section: usize| changed.iter().position(|(t, _)| t.index as usize == section);
        let is_near: BTreeSet<usize> = changes.iter().map(|(t, ..)| t.index as usize).collect();
        // Each copy, with the part it goes with.
        let mut far: Vec<(usize, usize)> = Vec::new();
        let mut others = BTreeSet::new();
        for c in &copies {
            let Some(near) = c.sections.first().and_then(|s| near_of(*s)) else { continue };
            for section in c.sections[1..].iter().filter(|s| !is_near.contains(s)) {
                if copies.iter().any(|o| o.sections.contains(section) && o.sections.first().is_none_or(|s| near_of(*s).is_none())) {
                    others.insert(*section);
                } else if !far.iter().any(|(_, s)| s == section) {
                    far.push((near, *section));
                }
            }
        }
        let mut said = Vec::new();
        let mut stay = |many: usize, why: &str| {
            if many > 0 {
                said.push(format!("{} drawn from further away {} as {}: {why}", plural(many, "copy", "copies"), if many == 1 { "stays" } else { "stay" }, if many == 1 { "it was" } else { "they were" }));
            }
        };
        stay(others.len(), "other versions show the same one");
        if far.is_empty() {
            return Ok((Vec::new(), said));
        }
        let shared = &self.model_view.wraps.shared;
        let all = far.len();
        far.retain(|(_, s)| !shared.contains(s));
        stay(all - far.len(), "the shape is in a file every level shares");
        let targets: Vec<MeshTarget> = far.iter().map(|(_, s)| MeshTarget::new(TargetKind::ModeSection, mode, *s as u32)).collect();
        let unread = self.open_meshes(&targets)?;
        stay(unread.len(), "the shape can't be read");
        self.read_rest(tag)?;
        let made = &self.model_view.wraps.rest.made;
        let (mut steps, mut lost) = (Vec::new(), 0);
        for (target, (near, _)) in targets.into_iter().zip(far) {
            let Some(mesh) = self.modeling.session.mesh(target).map(Arc::clone) else { continue };
            let near = &changed[near].1;
            // A copy can have a material of its own with the same picture.
            let own: BTreeSet<u16> = near.all.iter().map(|t| t.material).collect();
            let goes = |far: u16, near: u16| if own.contains(&far) { far == near } else { wear_one((made, far), (made, near)) };
            let Follow { corners, lost: l } = follow(near, &mesh, [0.0; 3], goes);
            lost += l;
            if !corners.is_empty() {
                steps.push((target, vec![MeshOp::UvPlace { corners }]));
            }
        }
        if lost > 0 {
            said.push(format!("{} of the copies drawn from further away may show the wrong paint, as they lie where nothing of the near one does", plural(lost, "face", "faces")));
        }
        Ok((steps, said))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::{FaceId, SelectHow, SelectMode, fixtures};

    fn moved(was: &Mesh, faces: &[u32], by: [f32; 2]) -> Mesh {
        let mut now = was.clone();
        now.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        now.apply(&MeshOp::Select { ids: faces.to_vec(), how: SelectHow::Set }).unwrap();
        now.apply(&MeshOp::UvTransform { matrix: [[1.0, 0.0, by[0]], [0.0, 1.0, by[1]]] }).unwrap();
        now
    }

    fn along(was: &Mesh, now: &Mesh, far: &Mesh) -> (Mesh, usize) {
        let Follow { corners, lost } = follow(&Nears::new(was, now), far, [0.0; 3], |a, b| a == b);
        let mut out = far.clone();
        out.apply(&MeshOp::UvPlace { corners }).unwrap();
        (out, lost)
    }

    /// How far each corner of `f` went, when all went as far.
    fn went(was: &Mesh, now: &Mesh, f: u32) -> [f32; 2] {
        let by: Vec<[f32; 2]> = was.face_corners(FaceId(f)).iter().zip(now.face_corners(FaceId(f))).map(|(a, b)| [b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]]).collect();
        assert!(by.iter().all(|d| (d[0] - by[0][0]).abs() < 1e-5 && (d[1] - by[0][1]).abs() < 1e-5), "it is not torn: {by:?}");
        by[0]
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn a_plainer_copy_goes_with_what_it_lies_on() {
        let (near, far) = (fixtures::grid(4, 1, 1.0), fixtures::grid(2, 1, 2.0));
        let (out, lost) = along(&near, &moved(&near, &[0, 1], [0.0, 0.25]), &far);
        assert!(close(went(&far, &out, 0), [0.0, 0.25]));
        assert_eq!(went(&far, &out, 1), [0.0; 2]);
        assert_eq!(lost, 0);
        let (same, _) = along(&near, &near, &far);
        assert_eq!(same.face_corners(FaceId(0)), far.face_corners(FaceId(0)));
    }

    #[test]
    fn a_face_over_several_pieces_goes_whole_with_the_one_at_its_middle() {
        let (near, far) = (fixtures::grid(3, 1, 1.0), fixtures::grid(1, 1, 3.0));
        let (out, _) = along(&near, &moved(&near, &[1], [0.5, 0.0]), &far);
        assert!(close(went(&far, &out, 0), [0.5, 0.0]));
        let (out, _) = along(&near, &moved(&near, &[0, 2], [0.5, 0.0]), &far);
        assert_eq!(went(&far, &out, 0), [0.0; 2]);
    }

    #[test]
    fn of_two_that_share_a_place_the_nearest_on_the_model_is_its_own() {
        // Both faces lie on the left half.
        let near = moved(&fixtures::grid(2, 1, 1.0), &[1], [-0.5, 0.0]);
        let (out, _) = along(&near, &moved(&near, &[1], [0.25, 0.0]), &near);
        assert_eq!(went(&near, &out, 0), [0.0; 2]);
        assert!(close(went(&near, &out, 1), [0.25, 0.0]));
    }

    #[test]
    fn a_corner_that_faces_share_stays_shared() {
        let (near, far) = (fixtures::grid(5, 3, 1.0), fixtures::grid(2, 2, 2.0));
        let all: Vec<u32> = near.face_ids().map(|f| f.0).collect();
        let mut now = near.clone();
        now.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        now.apply(&MeshOp::Select { ids: all, how: SelectHow::Set }).unwrap();
        now.apply(&MeshOp::UvTransform { matrix: [[0.31, -0.17, 0.4], [0.17, 0.31, 0.1]] }).unwrap();
        let (out, _) = along(&near, &now, &far);
        let mut places: HashMap<u32, BTreeSet<[u32; 2]>> = HashMap::new();
        for f in out.face_ids() {
            for l in out.face_loops(f) {
                places.entry(out.loop_vert(l).0).or_default().insert(out.corner(l).uv.map(f32::to_bits));
            }
        }
        assert_eq!(places.len(), 9);
        assert!(places.values().all(|p| p.len() == 1), "to the last bit: {places:?}");
    }

    #[test]
    fn faces_with_no_place_are_told_apart_by_where_they_are() {
        let flat = |m: &Mesh| {
            let mut m = moved(m, &[0, 1], [0.0; 2]);
            m.apply(&MeshOp::UvTransform { matrix: [[0.0, 0.0, 0.5]; 2] }).unwrap();
            m
        };
        let near = flat(&fixtures::grid(2, 1, 1.0));
        let laid = fixtures::grid(2, 1, 1.0);
        let (out, _) = along(&near, &laid, &near);
        for f in 0..2 {
            for (a, b) in out.face_corners(FaceId(f)).iter().zip(laid.face_corners(FaceId(f))) {
                assert!(close(a.uv, b.uv), "{:?} {:?}", a.uv, b.uv);
            }
        }
    }

    #[test]
    fn a_face_that_lies_on_nothing_is_said_once_its_paint_is_another() {
        let near = fixtures::grid(2, 1, 1.0);
        let far = moved(&near, &[0, 1], [2.0, 0.0]);
        let (out, lost) = along(&near, &moved(&near, &[0], [2.0, 0.0]), &far);
        assert_eq!((went(&far, &out, 0), went(&far, &out, 1), lost), ([0.0; 2], [0.0; 2], 1));
        assert_eq!(along(&near, &moved(&near, &[0], [0.0, 1.0]), &far).1, 0, "nothing came to it");
    }
}
