//! Changes of how a picture lies on the model that is shown: moves, turns
//! and sizes of the faces on it, a flat lay of them, a place of their own
//! and all of them packed (docs/apps/studio/design/model.md, "Wrap").
//!
//! The faces come by their number in the model as it is drawn
//! ([`Laid`]). They are looked up in the meshes of the parts that are
//! shown, by where their corners are and lie, and each change is one step of
//! Undo over all of those.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp, SelectHow, SelectMode, edge_flags};
use geometry_edit::{GeometrySession, Target as MeshTarget, TargetKind, TargetRead};
use map::TagId;
use scenario_edit::native_view::preview::Piece;

use super::laid::held::{self, Map};
use super::laid::points::project::Seen;
use super::laid::points::{Corner as Goes, Mode};
use super::laid::{Cuts, Laid, triangles};
use super::wrap_paint::{Paint, Rest};
use super::wrap_pins;
use crate::app::App;
use crate::app::art_reads::is_reading;

/// Why nothing of it can be changed.
pub(super) const NO_LEVEL: &str = "Open a level that has it. How its pictures lie is changed in a level that is open to edit";
const NOWHERE: &str = "These faces are not in a part that can be changed";
pub(crate) const PINNED: &str = "It has pinned points, which stay where they are. Unpin them first";
/// Why nothing is cut or joined.
pub(crate) const NO_EDGE: &str = "Pick an edge first, with Edge at the top or Shift+2";
/// How much of a square pieces that were laid flat fill, as a rule.
const FILLS: f32 = 0.7;

/// A mesh as it is, and as it will be when it is changed.
pub(super) type Change = (MeshTarget, Arc<Mesh>, Option<Mesh>);
/// A face in the mesh it is changed in.
pub(crate) type Named = (MeshTarget, FaceId);

/// What to do with the faces that are picked. Places are in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WrapOp {
    By(Map),
    Move([f32; 2]),
    /// About the middle of them, in degrees.
    Turn(f32),
    Size([f32; 2]),
    Mirror,
    /// The least turn that lines their longest side up with the picture.
    Straighten,
    /// Laid out again from the model, as sharp as the rest.
    Flat { angle: f32, gap: f32 },
    /// To where nothing lies, off a place they share.
    Own,
    /// Every piece of the material, beside each other. Refused when they
    /// don't fit so at the size they are ([`App::pack_widths`]).
    Pack,
    /// The same, made smaller when they must be.
    PackSmall,
    /// The same, with the pieces that are picked, or all of them, this many
    /// times as sharp as usual.
    Even(f32),
    /// Along sides of it ([`App::wrap_cut`], [`App::wrap_join`]).
    Cut,
    Join,
    /// Points of it stay where they are, or may move again
    /// ([`App::wrap_pin`]).
    Pin,
    /// Laid out as it is seen ([`App::wrap_seen`]).
    Lay(Seen),
}

impl WrapOp {
    /// What it does to the box `ends`, when it is a matter of that alone:
    /// those can be done to points too.
    pub(crate) fn map(self, ends: held::Ends) -> Option<Map> {
        let middle = [0, 1].map(|i| (ends[0][i] + ends[1][i]) * 0.5);
        match self {
            Self::By(map) => Some(map),
            Self::Move(by) => Some(Map::shift(by)),
            Self::Turn(by) => Some(Map::turn(middle, by)),
            Self::Size(by) => Some(Map::size(middle, by)),
            _ => None,
        }
    }
}

/// How wide the pieces of a material come out when they are packed, beside
/// what they are: 1 for no smaller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fits {
    /// On its pictures as they are. Nothing when they don't fit at any size.
    pub now: Option<f32>,
    /// On pictures of its own, when they are wider there.
    pub own: Option<f32>,
}

impl Fits {
    /// They have to be smaller where they are.
    pub(crate) fn shrinks(&self) -> bool {
        self.now.is_none_or(|now| now < 1.0)
    }

    pub(crate) fn words(&self) -> String {
        let now = match self.now {
            Some(now) => format!("There is no room to pack the pieces at their size: each would be {} as wide", percent(now)),
            None => "There is no room to pack the pieces on its picture".to_owned(),
        };
        let own = match self.own {
            Some(own) if own >= 1.0 => "On a picture of its own they keep it".to_owned(),
            Some(own) => format!("On a picture of its own it is {}", percent(own)),
            None => "A picture of its own would give them no more room".to_owned(),
        };
        format!("{now}. {own}")
    }
}

/// A share as it is said: `55%`.
pub(crate) fn percent(of: f32) -> String {
    format!("{:.0}%", of * 100.0)
}

/// What is known of the parts that are shown.
#[derive(Default)]
pub(crate) struct Wraps {
    at: Option<(Key, Result<Vec<MeshTarget>, String>)>,
    /// What of the model is not shown.
    pub(super) rest: Rest,
    /// Where it is cut and pinned, with the meshes, the model as it is drawn
    /// and the parts that was found for.
    cuts: Option<(u64, Arc<Piece>, Vec<MeshTarget>, [Cuts; 2])>,
    /// Whether two models wear one picture, with the level and the tags as
    /// they were.
    pub(super) two: Option<((u64, u64, TagId, TagId), bool)>,
    /// The other model's default look, including edited sections.
    pub(super) other_faces: Option<((u64, u64, u64, TagId), Result<usize, String>)>,
}

impl Wraps {
    pub(super) fn key(&self) -> Option<&Key> {
        self.at.as_ref().map(|(key, _)| key)
    }
}

/// The level, the tags as they are, and what is shown of which model.
pub(super) type Key = (u64, u64, TagId, Vec<(String, Option<String>)>);

/// A change that was made.
pub(crate) struct Done {
    /// What the faces are called in their meshes, to find them by once the
    /// model is drawn again.
    pub names: Vec<Named>,
    /// What there is to say of the pictures.
    pub said: Vec<String>,
}

/// A corner: where it is, and where it lies.
type Corner = ([u32; 3], [u32; 2]);

fn corner(at: [f32; 3], uv: [f32; 2]) -> Corner {
    // Nought has one form.
    (at.map(|v| (v + 0.0).to_bits()), uv.map(|v| (v + 0.0).to_bits()))
}

/// The faces of the model as it is drawn, by those of the meshes it is
/// drawn from, and the other way.
#[derive(Default)]
pub(crate) struct Names {
    of: HashMap<u32, Vec<Named>>,
    drawn: HashMap<Named, Vec<u32>>,
}

impl Names {
    fn new(piece: &Piece, meshes: &[(MeshTarget, Arc<Mesh>)]) -> Self {
        let mut at: HashMap<Corner, Vec<(usize, FaceId)>> = HashMap::new();
        for (n, (_, mesh)) in meshes.iter().enumerate() {
            for f in mesh.face_ids() {
                for l in mesh.face_loops(f) {
                    at.entry(corner(mesh.position(mesh.loop_vert(l)), mesh.corner(l).uv)).or_default().push((n, f));
                }
            }
        }
        let vertices = &piece.model.model.vertices;
        let mut out = Self::default();
        for (n, corners, material) in triangles(piece) {
            let on = corners.map(|i| vertices.get(i as usize).and_then(|v| at.get(&corner(v.position, v.uv))));
            let [Some(a), Some(b), Some(c)] = on else { continue };
            for (m, f) in a.iter().filter(|f| b.contains(f) && c.contains(f)) {
                let (target, mesh) = &meshes[*m];
                let name = (*target, *f);
                let faces = out.of.entry(n).or_default();
                if mesh.face_material(*f) == material && !faces.contains(&name) {
                    faces.push(name);
                    out.drawn.entry(name).or_default().push(n);
                }
            }
        }
        out
    }

    fn of(&self, faces: &[u32]) -> Vec<Named> {
        faces.iter().flat_map(|n| self.of.get(n).into_iter().flatten()).copied().collect()
    }

    /// The faces of the model as it is drawn that are `names`.
    pub fn drawn(&self, names: &[Named]) -> Vec<u32> {
        let mut out: Vec<u32> = names.iter().flat_map(|n| self.drawn.get(n).into_iter().flatten()).copied().collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// What is done to each mesh.
type Steps = Vec<(MeshTarget, Vec<MeshOp>)>;

/// The step that lays corners of `meshes` where `to` says.
fn laid_at(names: &Names, meshes: &[(MeshTarget, Arc<Mesh>)], to: &[Goes]) -> Steps {
    let of = corners_of(names, meshes, to).into_iter();
    of.map(|(target, corners)| (target, vec![MeshOp::UvPlace { corners }])).collect()
}

/// The corners of `meshes` that `to` names, by their face and their number
/// round it: each by its face as it is drawn, where it is on the model, and
/// where it goes.
fn corners_of(names: &Names, meshes: &[(MeshTarget, Arc<Mesh>)], to: &[Goes]) -> Vec<(MeshTarget, Vec<(u32, u32, [f32; 2])>)> {
    let bits = |p: [f32; 3]| p.map(|v| (v + 0.0).to_bits());
    let mut all: BTreeMap<(usize, u32, u32), [f32; 2]> = BTreeMap::new();
    for (face, at, uv) in to {
        for (target, f) in names.of(&[*face]) {
            let Some(n) = meshes.iter().position(|(t, _)| *t == target) else { continue };
            let mesh = &meshes[n].1;
            for (k, l) in mesh.face_loops(f).into_iter().enumerate() {
                if bits(mesh.position(mesh.loop_vert(l))) == bits(*at) {
                    all.insert((n, f.0, k as u32), *uv);
                }
            }
        }
    }
    let mut out: BTreeMap<usize, Vec<(u32, u32, [f32; 2])>> = BTreeMap::new();
    for ((n, face, corner), uv) in all {
        out.entry(n).or_default().push((face, corner, uv));
    }
    out.into_iter().map(|(n, corners)| (meshes[n].0, corners)).collect()
}

/// The step that makes sides of `meshes` a seam, or none any more: each by
/// its face as it is drawn and where its ends are on the model. A line
/// inside a face of more sides than three is no side of the mesh.
fn seams_at(names: &Names, meshes: &[(MeshTarget, Arc<Mesh>)], sides: &[(u32, [[f32; 3]; 2])], seam: bool) -> Steps {
    let bits = |p: [f32; 3]| p.map(|v| (v + 0.0).to_bits());
    let mut all: BTreeMap<usize, BTreeSet<(u32, u32)>> = BTreeMap::new();
    for (face, ends) in sides {
        let ends = ends.map(bits);
        for (target, f) in names.of(&[*face]) {
            let Some(n) = meshes.iter().position(|(t, _)| *t == target) else { continue };
            let mesh = &meshes[n].1;
            let round: Vec<_> = mesh.face_loops(f).into_iter().map(|l| bits(mesh.position(mesh.loop_vert(l)))).collect();
            let side = (0..round.len()).find(|k| {
                let side = [round[*k], round[(k + 1) % round.len()]];
                side == ends || side == [ends[1], ends[0]]
            });
            if let Some(k) = side {
                all.entry(n).or_default().insert((f.0, k as u32));
            }
        }
    }
    all.into_iter().map(|(n, sides)| (meshes[n].0, vec![MeshOp::UvSeam { sides: sides.into_iter().collect(), seam }])).collect()
}

/// `more` as part of the same step.
fn and(steps: &mut Steps, more: Steps) {
    for (target, ops) in more {
        match steps.iter_mut().find(|(t, _)| *t == target) {
            Some((_, all)) => all.extend(ops),
            None => steps.push((target, ops)),
        }
    }
}

/// Where `meshes` are cut and both sides still lie in one place, and their
/// corners that are pinned, by the faces of `piece`.
fn cuts_of(piece: &Piece, meshes: &[(MeshTarget, Arc<Mesh>)]) -> [Cuts; 2] {
    let bits = |p: [f32; 3]| p.map(|v| (v + 0.0).to_bits());
    let mut sides: Vec<(Named, [[u32; 3]; 2])> = Vec::new();
    let mut pinned: Vec<(Named, [u32; 3])> = Vec::new();
    for (target, mesh) in meshes {
        let held = mesh.loop_ids().filter(|l| mesh.uv_pinned(*l));
        pinned.extend(held.map(|l| ((*target, mesh.loop_face(l)), bits(mesh.position(mesh.loop_vert(l))))));
        for e in mesh.edge_ids().filter(|e| mesh.edge_flags(*e) & edge_flags::SEAM != 0) {
            let [a, b] = mesh.edge_verts(e);
            let loops = mesh.edge_loops(e);
            // Where each lies, the same way along the edge.
            let lies = |l| {
                let next = mesh.loop_next(l);
                let (l, next) = if mesh.loop_vert(l) == a { (l, next) } else { (next, l) };
                [mesh.corner(l).uv, mesh.corner(next).uv]
            };
            let apart = loops.windows(2).any(|w| lies(w[0]) != lies(w[1]));
            if loops.len() > 1 && !apart {
                let ends = [a, b].map(|v| bits(mesh.position(v)));
                sides.extend(loops.iter().map(|l| ((*target, mesh.loop_face(*l)), ends)));
            }
        }
    }
    if sides.is_empty() && pinned.is_empty() {
        return [Cuts::default(), Cuts::default()];
    }
    let names = Names::new(piece, meshes);
    let vertices = &piece.model.model.vertices;
    let corners: HashMap<u32, [u32; 3]> = triangles(piece).into_iter().map(|(n, c, _)| (n, c)).collect();
    let places = |n: u32| Some(corners.get(&n)?.map(|i| vertices.get(i as usize).map(|v| bits(v.position))));
    let mut pins = BTreeSet::new();
    for (name, at) in pinned {
        for n in names.drawn(&[name]) {
            let Some(there) = places(n) else { continue };
            pins.extend((0..3u8).filter(|k| there[usize::from(*k)] == Some(at)).map(|k| (n, k)));
        }
    }
    let mut out = BTreeSet::new();
    for (name, ends) in sides {
        for n in names.drawn(&[name]) {
            let Some(at) = places(n) else { continue };
            for k in 0..3 {
                let side = [at[k], at[(k + 1) % 3]];
                if side == ends.map(Some) || side == [Some(ends[1]), Some(ends[0])] {
                    out.insert((n, k as u8));
                }
            }
        }
    }
    [out, pins].map(Arc::new)
}

/// Faces, and what is done to them once they alone are picked.
type Doing = (Vec<u32>, Vec<MeshOp>);

/// How wide the pieces of `doing` are beside what they were, when all are
/// moved and made smaller alike.
fn narrowed(doing: &[Doing]) -> Option<f32> {
    let [MeshOp::UvTransform { matrix }] = &doing.first()?.1[..] else { return None };
    (matrix[0][0] < 0.995).then_some(matrix[0][0])
}

/// What `op` does to `faces` of `laid`, mesh by mesh of it.
fn plan(laid: &Laid, faces: &[u32], op: WrapOp) -> Result<Vec<Doing>, String> {
    let moved = |held: &held::Held, map: Map| {
        let map = held::sound(map)?;
        let each = held.parts.iter().map(|p| (p.faces.clone(), vec![MeshOp::UvTransform { matrix: laid.of_corners(&map, p) }]));
        Ok::<Vec<Doing>, String>(each.collect())
    };
    if matches!(op, WrapOp::Pack | WrapOp::PackSmall | WrapOp::Even(_)) {
        if !laid.pins.is_empty() {
            return Err("Some pieces have pinned points, which stay where they are. Unpin them first".to_owned());
        }
        let mut out = Vec::new();
        let all = if let WrapOp::Even(to) = op { laid.evened(faces, to) } else { laid.packed() };
        for (held, map) in all? {
            out.extend(moved(&held, map)?);
        }
        return Ok(out);
    }
    let held = laid.hold(faces).ok_or("Pick a face first")?;
    if let Some(map) = op.map(held.ends) {
        return moved(&held, map);
    }
    let middle = held.middle();
    if !matches!(op, WrapOp::Flat { .. }) && laid.pins.iter().any(|(n, _)| faces.contains(n)) {
        return Err(PINNED.to_owned());
    }
    let map = match op {
        WrapOp::Mirror => Map::size(middle, [-1.0, 1.0]),
        WrapOp::Straighten => match held.leans() {
            Some(by) if by.abs() > 0.05 => Map::turn(middle, -by),
            _ => return Err("Its longest side is straight already".to_owned()),
        },
        WrapOp::Own => laid.own_place(&held).ok_or("There is no room for it on the picture. Make it or others smaller first")?,
        WrapOp::Flat { angle, gap } => {
            let (square, at) = laid.flat_place(&held, FILLS);
            let lay = MeshOp::UvUnwrap { angle, margin: (gap * 0.5 / square).clamp(0.0, 0.1) };
            let to = MeshOp::UvTransform { matrix: laid.from_square(square, at) };
            return Ok(vec![(faces.to_vec(), vec![lay, to])]);
        }
        WrapOp::Cut | WrapOp::Join => return Err(NO_EDGE.to_owned()),
        WrapOp::Pin | WrapOp::Lay(_) => return Err("Pick something first".to_owned()),
        _ => unreachable!("done above"),
    };
    moved(&held, map)
}

#[cfg_attr(test, heard_macro::heard(looks(wrap_off, wrap_targets, wrap_meshes, wrap_drawn, wrap_cuts, pack_widths)))]
impl App {
    /// Why how the pictures of `tag`'s model lie can't be changed, when
    /// they can't.
    pub(crate) fn wrap_off(&mut self, tag: TagId) -> Option<String> {
        self.wrap_targets(tag).err()
    }

    /// The meshes of the parts of `tag`'s model that are shown, as the
    /// nearest copies of them are drawn.
    pub(super) fn wrap_targets(&mut self, tag: TagId) -> Result<Vec<MeshTarget>, String> {
        if self.browsing().is_some() || !self.session.is_open() {
            return Err(NO_LEVEL.to_owned());
        }
        let setup = self.model_setup(tag)?;
        let mode = setup.target.mode;
        let shown = setup.regions.iter().map(|r| (r.name.clone(), r.picked.clone())).collect();
        let key: Key = (self.session.world_rev(), self.shown_tags().rev(), mode, shown);
        if let Some((at, targets)) = &self.model_view.wraps.at
            && *at == key
        {
            return targets.clone();
        }
        let targets = self.read_wrap_targets(mode, &key.3);
        // Bytes that are on their way are no answer.
        if targets.as_ref().is_err_and(|why| is_reading(why)) {
            return targets;
        }
        self.model_view.wraps.at = Some((key, targets.clone()));
        targets
    }

    fn read_wrap_targets(&mut self, mode: TagId, shown: &[(String, Option<String>)]) -> Result<Vec<MeshTarget>, String> {
        let copies = self.model_copies(mode)?;
        let mut out = Vec::new();
        for (part, version) in shown {
            let of = copies.iter().find(|c| c.part == *part && Some(&c.version) == version.as_ref());
            let Some(section) = of.and_then(|c| c.sections.first()).and_then(|s| u32::try_from(*s).ok()) else { continue };
            let target = MeshTarget::new(TargetKind::ModeSection, mode, section);
            if !out.contains(&target) {
                out.push(target);
            }
        }
        if out.is_empty() { Err("Nothing of it is shown".to_owned()) } else { Ok(out) }
    }

    /// Those meshes, read where they are not in hand yet. The one in edit
    /// mode stays the one that is.
    pub(crate) fn wrap_meshes(&mut self, tag: TagId) -> Result<Vec<(MeshTarget, Arc<Mesh>)>, String> {
        let targets = self.wrap_targets(tag)?;
        self.sync_modeling();
        let unread = self.open_meshes(&targets)?;
        if let Some(why) = unread.into_iter().next() {
            return Err(why);
        }
        let session = &self.modeling.session;
        Ok(targets.into_iter().filter_map(|t| Some((t, session.mesh(t)?.clone()))).collect())
    }

    /// Reads those of `targets` that are not in hand yet: why each that
    /// can't be read can't.
    pub(crate) fn open_meshes(&mut self, targets: &[MeshTarget]) -> Result<Vec<String>, String> {
        let closed: Vec<MeshTarget> = targets.iter().copied().filter(|t| !self.modeling.session.is_open(*t)).collect();
        if closed.is_empty() {
            return Ok(Vec::new());
        }
        let read = self.read_meshes("meshes", &closed)?;
        let session = &mut self.modeling.session;
        let active = session.active;
        let mut unread = Vec::new();
        for read in read {
            match read {
                Ok(read) => drop(session.open_read(read)),
                Err(why) => unread.push(why),
            }
        }
        session.active = active;
        Ok(unread)
    }

    /// Each of `targets` as the level has it, or why it does not read. `what`
    /// tells two such reads of a model apart while their bytes are on their
    /// way.
    pub(super) fn read_meshes(&self, what: &'static str, targets: &[MeshTarget]) -> Result<Vec<Result<TargetRead, String>>, String> {
        if !self.session.is_open() {
            return Err(NO_LEVEL.to_owned());
        }
        let meshes = self.level_meshes()?;
        let of = targets.first().map_or(0, |t| (u64::from(t.tag.0) << 32) | u64::from(t.index));
        self.disc().read((what, of), || {
            let (mut map, mut raw) = meshes.open()?;
            Ok(targets.iter().map(|t| GeometrySession::read_target(&mut map, &mut raw, *t).map_err(|e| e.to_string())).collect())
        })
    }

    /// The meshes of the parts that are shown as they are, and as `steps`
    /// leave them.
    fn wrap_changes(&mut self, tag: TagId, steps: &[(MeshTarget, Vec<MeshOp>)]) -> Result<Vec<Change>, String> {
        let mut out = Vec::new();
        for (target, was) in self.wrap_meshes(tag)? {
            let mut now = None;
            if let Some((_, ops)) = steps.iter().find(|(t, _)| *t == target) {
                let mut mesh = Mesh::clone(&was);
                for op in ops {
                    mesh.apply(op).map_err(|e| e.to_string())?;
                }
                now = Some(mesh);
            }
            out.push((target, was, now));
        }
        Ok(out)
    }

    fn wrap_names(&mut self, tag: TagId) -> Result<Names, String> {
        let meshes = self.wrap_meshes(tag)?;
        let picks = self.model_setup(tag)?.picks();
        let piece = self.model_view_piece(&picks)?;
        Ok(Names::new(&piece, &meshes))
    }

    /// Which of the faces that are drawn now were changed as `names`.
    pub(crate) fn wrap_drawn(&mut self, tag: TagId, names: &[Named]) -> Vec<u32> {
        self.wrap_names(tag).map(|n| n.drawn(names)).unwrap_or_default()
    }

    /// How wide every piece of `laid`, which `tag` shows, comes out when they
    /// are packed.
    pub(crate) fn pack_widths(&mut self, tag: TagId, laid: &Laid) -> Result<Fits, String> {
        let width = |laid: &Laid| plan(laid, &[], WrapOp::PackSmall).map(|doing| narrowed(&doing).unwrap_or(1.0));
        let wider = self.laid_by_hidden(tag, laid)?;
        let now = width(wider.as_ref().unwrap_or(laid)).ok();
        if now == Some(1.0) {
            return Ok(Fits { now, own: None });
        }
        // What is in the way on those too is why they can't be packed.
        let own = width(&self.laid_on_its_own(tag, laid)?)?;
        Ok(Fits { now, own: now.is_none_or(|now| own > now * 1.02).then_some(own) })
    }

    /// Does `op` to `faces` of one material of the model `tag` shows, as one
    /// step of Undo with what `paint` says becomes of its pictures, and with
    /// the copies of its parts that are drawn from further away.
    pub(crate) fn wrap_edit(&mut self, tag: TagId, laid: &Laid, faces: &[u32], op: WrapOp, paint: Paint) -> Result<Done, String> {
        // These look for room on the picture.
        let flat = matches!(op, WrapOp::Flat { .. });
        let finds = flat || matches!(op, WrapOp::Pack | WrapOp::PackSmall | WrapOp::Even(_) | WrapOp::Own);
        let wider = if finds { self.laid_by_hidden(tag, laid)? } else { None };
        let laid = wider.as_ref().unwrap_or(laid);
        // Pinned points stay, and the rest of it stretches after what moves.
        let pinned = laid.pins.iter().any(|(n, _)| faces.contains(n));
        if let Some(map) = op.map(laid.hold(faces).map_or([[0.0; 2]; 2], |h| h.ends)).filter(|_| pinned) {
            let of = laid.picks(Mode::Face, faces.iter().copied());
            let points: Vec<u32> = laid.points_of(&of).into_iter().collect();
            return self.wrap_points(tag, laid, &points, map, paint);
        }
        let names = self.wrap_names(tag)?;
        let meshes = self.wrap_meshes(tag)?;
        let mut steps: Steps = Vec::new();
        let doing = plan(laid, faces, op)?;
        let smaller = if matches!(op, WrapOp::Pack | WrapOp::PackSmall) { narrowed(&doing) } else { None };
        if let (WrapOp::Pack, Some(by)) = (op, smaller) {
            return Err(format!("There is no room to pack the pieces at their size: each would be {} as wide", percent(by)));
        }
        for (faces, ops) in doing {
            let mut by: Vec<(MeshTarget, Vec<u32>)> = Vec::new();
            for (target, face) in names.of(&faces) {
                match by.iter_mut().find(|(t, _)| *t == target) {
                    Some((_, ids)) => ids.push(face.0),
                    None => by.push((target, vec![face.0])),
                }
            }
            if by.is_empty() {
                return Err(NOWHERE.to_owned());
            }
            if flat && by.len() > 1 {
                return Err("They are in several parts of the model. Lay the faces of one part flat at a time".to_owned());
            }
            for (target, mut ids) in by {
                ids.sort_unstable();
                ids.dedup();
                // What is laid out again comes to its pins.
                if pinned
                    && flat
                    && let Some((_, mesh)) = meshes.iter().find(|(t, _)| *t == target)
                    && let Some(corners) = wrap_pins::round_pins(laid, mesh, &ids, &ops)?
                {
                    and(&mut steps, vec![(target, vec![MeshOp::UvPlace { corners }])]);
                    continue;
                }
                let pick = [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::Select { ids, how: SelectHow::Set }];
                let ops = pick.into_iter().chain(ops.iter().cloned());
                match steps.iter_mut().find(|(t, _)| *t == target) {
                    Some((_, all)) => all.extend(ops),
                    None => steps.push((target, ops.collect())),
                }
            }
        }
        let mut said = self.wrap_do(tag, steps, paint)?;
        if let Some(by) = smaller {
            said.insert(0, format!("There was no room for the pieces at their size, so each is {} as wide", percent(by)));
        }
        Ok(Done { names: names.of(faces), said })
    }

    /// The same for points: `points` of [`Laid::points`] go where `map` puts
    /// them, with the corners alone that are there.
    pub(crate) fn wrap_points(&mut self, tag: TagId, laid: &Laid, points: &[u32], map: Map, paint: Paint) -> Result<Done, String> {
        let pinned = laid.pinned();
        let points: Vec<u32> = points.iter().copied().filter(|p| !pinned.contains(p)).collect();
        if points.is_empty() {
            return Err("It is all pinned, so it stays where it is. Unpin it first".to_owned());
        }
        let to = laid.corners_at(&points, &held::sound(map)?)?;
        let names = self.wrap_names(tag)?;
        let steps = laid_at(&names, &self.wrap_meshes(tag)?, &to);
        if steps.is_empty() {
            return Err(NOWHERE.to_owned());
        }
        let said = self.wrap_do(tag, steps, paint)?;
        let faces: BTreeSet<u32> = to.into_iter().map(|(face, ..)| face).collect();
        Ok(Done { names: names.of(&faces.into_iter().collect::<Vec<_>>()), said })
    }

    /// Where the model `tag` shows as `piece` is cut and nothing was moved
    /// apart yet, and its corners that are pinned. The tags have no place for
    /// that, so it is known while its meshes are open.
    pub(crate) fn wrap_cuts(&mut self, tag: TagId, piece: &Arc<Piece>) -> [Cuts; 2] {
        let Ok(targets) = self.wrap_targets(tag) else { return [Cuts::default(), Cuts::default()] };
        let session = &self.modeling.session;
        let rev = session.rev();
        if let Some((at, of, targets_were, cuts)) = &self.model_view.wraps.cuts
            && *at == rev
            && Arc::ptr_eq(of, piece)
            && *targets_were == targets
        {
            return cuts.clone();
        }
        let open: Vec<(MeshTarget, Arc<Mesh>)> = targets.iter().filter_map(|t| Some((*t, session.mesh(*t)?.clone()))).collect();
        let cuts = cuts_of(piece, &open);
        self.model_view.wraps.cuts = Some((rev, piece.clone(), targets, cuts.clone()));
        cuts
    }

    /// Pins `points` of `laid`, or unpins them when all of them are.
    pub(crate) fn wrap_pin(&mut self, tag: TagId, laid: &Laid, points: &BTreeSet<u32>) -> Result<Done, String> {
        if points.is_empty() {
            return Err("Pick something to pin first".to_owned());
        }
        let pinned = !points.is_subset(&laid.pinned());
        let at = laid.corners_at(&points.iter().copied().collect::<Vec<_>>(), &Map::NONE)?;
        let names = self.wrap_names(tag)?;
        let corners = corners_of(&names, &self.wrap_meshes(tag)?, &at).into_iter();
        let pin = |of: Vec<(u32, u32, [f32; 2])>| MeshOp::UvPinCorners { corners: of.into_iter().map(|(f, k, _)| (f, k)).collect(), pinned };
        let steps: Steps = corners.map(|(target, of)| (target, vec![pin(of)])).collect();
        if steps.is_empty() {
            return Err(NOWHERE.to_owned());
        }
        self.modeling.session.seal();
        self.modeling.session.apply_many(&steps, None).map_err(|e| e.to_string())?;
        self.push_geometry_changes();
        let faces: BTreeSet<u32> = at.iter().map(|(n, ..)| *n).collect();
        Ok(Done { names: names.of(&faces.into_iter().collect::<Vec<_>>()), said: Vec::new() })
    }

    /// Lays `faces` out as they are `seen`.
    pub(crate) fn wrap_seen(&mut self, tag: TagId, laid: &Laid, faces: &[u32], seen: Seen, paint: Paint) -> Result<Done, String> {
        if laid.pins.iter().any(|(n, _)| faces.contains(n)) {
            return Err(PINNED.to_owned());
        }
        let wider = self.laid_by_hidden(tag, laid)?;
        let laid = wider.as_ref().unwrap_or(laid);
        let names = self.wrap_names(tag)?;
        let mut whole: HashMap<Named, u32> = HashMap::new();
        for n in faces {
            for name in names.of(&[*n]) {
                whole.entry(name).or_insert(*n);
            }
        }
        // The triangles of a face go by the first of them.
        let to = laid.projected(faces, seen, |n| names.of(&[n]).first().and_then(|name| whole.get(name)).copied().unwrap_or(n))?;
        let steps = laid_at(&names, &self.wrap_meshes(tag)?, &to);
        if steps.is_empty() {
            return Err(NOWHERE.to_owned());
        }
        let said = self.wrap_do(tag, steps, paint)?;
        Ok(Done { names: names.of(faces), said })
    }

    /// Cuts what `laid` shows along `sides` of its points, as one step of
    /// Undo. Nothing moves: what is cut off is a piece of its own.
    pub(crate) fn wrap_cut(&mut self, tag: TagId, laid: &Laid, sides: &BTreeSet<[u32; 2]>) -> Result<Done, String> {
        if sides.is_empty() {
            return Err(NO_EDGE.to_owned());
        }
        let holding = laid.holding(sides);
        if holding.is_empty() {
            return Err("It is cut there already".to_owned());
        }
        let along = laid.sides_at(holding.iter().copied());
        let names = self.wrap_names(tag)?;
        let steps = seams_at(&names, &self.wrap_meshes(tag)?, &along, true);
        if steps.is_empty() {
            return Err("Those lines are inside one face of the mesh. Cut that face on Shape first".to_owned());
        }
        self.modeling.session.seal();
        self.modeling.session.apply_many(&steps, None).map_err(|e| e.to_string())?;
        self.push_geometry_changes();
        let faces: Vec<u32> = along.iter().map(|(n, _)| *n).collect();
        let said = if laid.parts(&holding) { Vec::new() } else { vec!["The piece still hangs together past the cut. Lay flat opens it there".to_owned()] };
        Ok(Done { names: names.of(&faces), said })
    }

    /// Joins what is on both sides of `sides` again: the smaller piece comes
    /// to lie along the larger, with its paint as `paint` says.
    pub(crate) fn wrap_join(&mut self, tag: TagId, laid: &Laid, sides: &BTreeSet<[u32; 2]>, paint: Paint) -> Result<Done, String> {
        if sides.is_empty() {
            return Err(NO_EDGE.to_owned());
        }
        let to = laid.joined(sides)?;
        let across = sides.iter().filter_map(|s| laid.across(*s));
        let along = laid.sides_at(sides.iter().copied().chain(across));
        let (names, meshes) = (self.wrap_names(tag)?, self.wrap_meshes(tag)?);
        let mut steps = laid_at(&names, &meshes, &to);
        and(&mut steps, seams_at(&names, &meshes, &along, false));
        if steps.is_empty() {
            return Err(NOWHERE.to_owned());
        }
        let said = self.wrap_do(tag, steps, paint)?;
        let faces: BTreeSet<u32> = along.iter().map(|(n, _)| *n).chain(to.iter().map(|(n, ..)| *n)).collect();
        Ok(Done { names: names.of(&faces.into_iter().collect::<Vec<_>>()), said })
    }

    /// Does `steps` to the parts that are shown, with all that goes along:
    /// what there is to say of that.
    fn wrap_do(&mut self, tag: TagId, mut steps: Steps, paint: Paint) -> Result<Vec<String>, String> {
        self.modeling.session.seal();
        let changes = self.wrap_changes(tag, &steps)?;
        let (copies, mut said) = self.wrap_far(tag, &changes)?;
        let (pictures, painted) = self.paint_along(tag, &changes, paint)?;
        steps.extend(copies);
        said.extend(painted);
        let session = &mut self.modeling.session;
        session.apply_many(&steps, None).map_err(|e| e.to_string())?;
        if let Some(serial) = session.step_serial() {
            self.repaint_with(serial, pictures)?;
        }
        self.push_geometry_changes();
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use super::super::laid::Tile;
    use super::*;
    use geometry_edit::mesh_edit::fixtures;
    use native_render::model::{Model, ModelDraw, ModelVertex};
    use scenario_edit::native_view::NativeModel;

    /// `mesh` as it is drawn.
    fn drawn(mesh: &Mesh) -> Piece {
        let e = mesh.export();
        let vertex = |n: usize| ModelVertex { position: e.positions[n], uv: e.corners[n].uv, ..ModelVertex::default() };
        let draws = vec![ModelDraw { material: e.materials[0], first_index: 0, index_count: e.triangles.len() as u32 * 3 }];
        let model = Model { vertices: (0..e.positions.len()).map(vertex).collect(), indices: e.triangles.iter().flatten().copied().collect(), draws, ..Model::default() };
        Piece { model: NativeModel::of_model(TagId(1), model), mode: TagId(1), untextured: Vec::new(), picked: Vec::new(), left_off: Vec::new(), skeleton: Vec::new(), node_names: Vec::new() }
    }

    fn hand(mesh: Mesh) -> (Names, Laid, MeshTarget, Mesh) {
        let target = MeshTarget::new(TargetKind::ModeSection, TagId(1), 0);
        let piece = drawn(&mesh);
        let material = mesh.face_material(mesh.face_ids().next().unwrap());
        let names = Names::new(&piece, &[(target, Arc::new(mesh.clone()))]);
        (names, Laid::new(&piece, material, Tile::default(), [128, 128]), target, mesh)
    }

    fn done(mesh: &mut Mesh, names: &Names, what: Vec<Doing>) {
        for (faces, ops) in what {
            let ids: Vec<u32> = names.of(&faces).iter().map(|(_, f)| f.0).collect();
            mesh.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
            mesh.apply(&MeshOp::Select { ids, how: SelectHow::Set }).unwrap();
            ops.iter().for_each(|op| {
                mesh.apply(op).unwrap();
            });
        }
    }

    #[test]
    fn what_has_to_be_smaller_to_be_packed_is_known() {
        // It is over all of the picture, so it has no room beside its edges.
        let (_, laid, ..) = hand(fixtures::grid(2, 1, 1.0));
        let by = narrowed(&plan(&laid, &[], WrapOp::PackSmall).unwrap()).unwrap();
        assert!((0.9..0.99).contains(&by), "{by}");
        let faces: Vec<u32> = (0..laid.faces() as u32).collect();
        assert_eq!(narrowed(&plan(&laid, &faces, WrapOp::Move([4.0, 0.0])).unwrap()), None);

        assert!(!Fits { now: Some(1.0), own: None }.shrinks());
        let fits = Fits { now: Some(0.55), own: Some(1.0) };
        assert!(fits.shrinks() && Fits { now: None, own: None }.shrinks());
        assert_eq!(fits.words(), "There is no room to pack the pieces at their size: each would be 55% as wide. On a picture of its own they keep it");
        assert!(Fits { own: Some(0.82), ..fits }.words().ends_with("On a picture of its own it is 82%"));
        assert!(Fits { own: None, ..fits }.words().ends_with("no more room"));
    }

    #[test]
    fn laying_flat_uses_the_bend_angle_and_the_size_of_the_gap() {
        let (_, laid, ..) = hand(fixtures::grid(2, 1, 1.0));
        let faces: Vec<_> = (0..laid.faces() as u32).collect();
        let flat = |angle, gap| {
            let steps = plan(&laid, &faces, WrapOp::Flat { angle, gap }).unwrap();
            match steps[0].1[0] {
                MeshOp::UvUnwrap { angle, margin } => (angle, margin),
                _ => panic!("Lay flat must unwrap before it places the islands"),
            }
        };
        assert_eq!(flat(23.0, 0.0), (23.0, 0.0));
        let (angle, margin) = flat(90.0, 8.0);
        assert_eq!(angle, 90.0);
        assert!(margin > flat(90.0, 4.0).1);
    }

    #[test]
    fn a_face_that_is_drawn_is_found_in_its_mesh_and_back() {
        let (names, laid, target, mesh) = hand(fixtures::grid(2, 1, 1.0));
        let faces: Vec<FaceId> = mesh.face_ids().collect();
        assert_eq!(laid.faces(), 4, "a face of four corners is drawn as two");
        assert_eq!(names.drawn(&[(target, faces[0])]).len(), 2);
        let both = names.drawn(&[(target, faces[0]), (target, faces[1])]);
        assert_eq!(both.len(), 4);
        let mut back: Vec<FaceId> = names.of(&both).into_iter().map(|(_, f)| f).collect();
        back.dedup();
        assert_eq!(back, faces);
    }

    #[test]
    fn a_cut_is_known_by_the_mesh_until_it_is_joined() {
        let (names, laid, target, mut mesh) = hand(fixtures::grid(2, 1, 1.0));
        let every: BTreeSet<[u32; 2]> = laid.picks(super::super::laid::points::Mode::Edge, 0..laid.faces() as u32).sides;
        let holding = laid.holding(&every);
        // Between the two squares, and across each: that is no side of it.
        assert_eq!(holding.len(), 3);
        let along = laid.sides_at(holding);
        let meshes = [(target, Arc::new(mesh.clone()))];
        let steps = seams_at(&names, &meshes, &along, true);
        let MeshOp::UvSeam { sides, seam: true } = &steps[0].1[0] else { panic!("sides are cut") };
        assert_eq!(sides.len(), 2, "the side between, by both squares");
        assert!(cuts_of(&drawn(&mesh), &meshes).iter().all(|c| c.is_empty()));
        mesh.apply(&steps[0].1[0]).unwrap();
        let (piece, meshes) = (drawn(&mesh), [(target, Arc::new(mesh.clone()))]);
        let [cuts, pins] = cuts_of(&piece, &meshes);
        assert_eq!((cuts.len(), pins.len()), (2, 0), "one for each face beside it");
        let cut = Laid::cut(&piece, laid.material, Tile::default(), [128, 128], cuts);
        assert_eq!((laid.pieces(), cut.pieces()), (1, 2));
        let steps = seams_at(&names, &meshes, &along, false);
        mesh.apply(&steps[0].1[0]).unwrap();
        assert!(cuts_of(&piece, &[(target, Arc::new(mesh))])[0].is_empty());
    }

    #[test]
    fn a_point_is_pinned_in_every_face_it_is_of() {
        let (names, laid, target, mut mesh) = hand(fixtures::grid(2, 1, 1.0));
        let point = laid.points().near([64.0, 0.0], 0.5);
        let at = laid.corners_at(&point, &Map::NONE).unwrap();
        let [(_, corners)] = &corners_of(&names, &[(target, Arc::new(mesh.clone()))], &at)[..] else { panic!("one mesh") };
        assert_eq!(corners.len(), 2, "a corner of both squares");
        mesh.apply(&MeshOp::UvPinCorners { corners: corners.iter().map(|(f, k, _)| (*f, *k)).collect(), pinned: true }).unwrap();
        let piece = drawn(&mesh);
        let [_, pins] = cuts_of(&piece, &[(target, Arc::new(mesh))]);
        let laid = Laid::new(&piece, laid.material, Tile::default(), [128, 128]).with_pins(pins);
        assert_eq!(laid.pinned().into_iter().collect::<Vec<_>>(), laid.points().near([64.0, 0.0], 0.5));
        let faces: Vec<u32> = (0..laid.faces() as u32).collect();
        assert!(plan(&laid, &faces, WrapOp::Mirror).is_err() && plan(&laid, &faces, WrapOp::Pack).is_err(), "they would leave it behind");
        assert!(plan(&laid, &faces, super::super::bench::Wearing::default().flat()).is_ok());
    }

    #[test]
    fn a_point_moves_alone_and_with_every_face_it_is_of() {
        let (names, laid, target, mut mesh) = hand(fixtures::grid(2, 1, 1.0));
        // The point both faces share, at the middle of the picture's top.
        let point = laid.points().near([64.0, 0.0], 0.5);
        assert_eq!(point.len(), 1);
        let to = laid.corners_at(&point, &Map::shift([12.8, 6.4])).unwrap();
        let steps = laid_at(&names, &[(target, Arc::new(mesh.clone()))], &to);
        let [(_, ops)] = &steps[..] else { panic!("one mesh: {steps:?}") };
        let MeshOp::UvPlace { corners } = &ops[0] else { panic!("corners are laid") };
        assert_eq!(corners.len(), 2, "a corner of each of its two faces, once");
        let before: Vec<[f32; 2]> = mesh.face_ids().flat_map(|f| mesh.face_corners(f)).map(|c| c.uv).collect();
        mesh.apply(&ops[0]).unwrap();
        let after: Vec<[f32; 2]> = mesh.face_ids().flat_map(|f| mesh.face_corners(f)).map(|c| c.uv).collect();
        let gone: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
        assert_eq!(gone.len(), 2);
        assert!(gone.iter().all(|(_, b)| (b[0] - 0.6).abs() < 1e-5 && (b[1] - 0.05).abs() < 1e-5));
    }

    #[test]
    fn a_move_and_a_mirror_reach_the_corners() {
        let (names, laid, target, mut mesh) = hand(fixtures::grid(2, 1, 1.0));
        let first = mesh.face_ids().next().unwrap();
        let before: Vec<[f32; 2]> = mesh.face_corners(first).iter().map(|c| c.uv).collect();
        let faces = names.drawn(&[(target, first)]);
        done(&mut mesh, &names, plan(&laid, &faces, WrapOp::Move([12.8, -6.4])).unwrap());
        for (a, b) in mesh.face_corners(first).iter().zip(&before) {
            assert!((a.uv[0] - b[0] - 0.1).abs() < 1e-5 && (a.uv[1] - b[1] + 0.05).abs() < 1e-5);
        }
        assert!(plan(&laid, &faces, WrapOp::Size([0.0, 1.0])).is_err(), "nothing is left of them");
        assert!(plan(&laid, &[], WrapOp::Mirror).is_err());
        assert!(plan(&laid, &faces, WrapOp::Straighten).is_err(), "it is straight");
    }

    #[test]
    fn faces_with_no_place_are_laid_flat_on_the_picture() {
        let mut mesh = fixtures::grid(2, 1, 1.0);
        let all: Vec<u32> = mesh.face_ids().map(|f| f.0).collect();
        mesh.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        mesh.apply(&MeshOp::Select { ids: all, how: SelectHow::Set }).unwrap();
        mesh.apply(&MeshOp::UvTransform { matrix: [[0.0, 0.0, 0.5], [0.0, 0.0, 0.5]] }).unwrap();
        let (names, laid, _, mut mesh) = hand(mesh);
        let faces = laid.survey().nowhere;
        assert_eq!(faces.len(), 4);
        done(&mut mesh, &names, plan(&laid, &faces, super::super::bench::Wearing::default().flat()).unwrap());
        let uv: Vec<[f32; 2]> = mesh.face_ids().flat_map(|f| mesh.face_corners(f)).map(|c| c.uv).collect();
        assert!(uv.iter().flatten().all(|v| (-1e-4..=1.0001).contains(v)), "{uv:?}");
        let wide = uv.iter().map(|p| p[0]).fold(f32::MIN, f32::max) - uv.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!(wide > 0.05, "{wide}");
    }
}
