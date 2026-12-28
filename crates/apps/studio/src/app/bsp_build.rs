//! Building on the whole BSP (docs/apps/studio/bsp-editing.md, "The
//! Geometry tool"): the twelve operations of the World screen's Geometry
//! tool, the numbers each takes, one tried live before it is kept, a piece
//! picked with one click, and whether the game takes the result.
//!
//! An operation is planned over every open area at once
//! (`geometry_edit::whole`) and lands as one undo step. Whatever puts
//! corners on one side of a seam between two areas puts them on the other
//! in the same step ([`App::whole_stitched`]), so the level stays closed.
//!
//! The window and the agent API (`bsp.whole.build`) both send
//! [`WholeAction::Build`](super::bsp_whole::WholeAction) and `Try`.

use std::sync::Arc;

use geometry_edit::mesh_edit::connected::Connected;
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{DeleteWhat, EdgeId, FaceId, Mesh, MeshOp, SelectHow, SelectMode, SliceKeep};
use geometry_edit::whole::{Cut, Pull, Steps, Whole};
use geometry_edit::{Health, Target, TargetKind, changes_surface};
use scenario_edit::geometry::Ray;

use super::App;
use super::bsp_whole::{DRAG_KEY, NOT_OPEN, whole_mode};
use super::mesh_tool;
use crate::viewport::desk::Desk;

/// One operation of the Geometry tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildOp {
    /// The selected faces pulled out or pushed in, or open edges drawn out.
    #[default]
    Pull,
    Inset,
    Bevel,
    /// New edges from one edge on through each face it comes to: round the
    /// ring where the faces are four-sided, a plane across the edge where
    /// they are triangles.
    Cut,
    /// Every selected edge cut into equal parts.
    Divide,
    /// The selection cut by a plane.
    Slice,
    Bridge,
    Fill,
    Mirror,
    /// One half of the selection copied over in place of the other.
    CopyHalf,
    Weld,
    Delete,
}

impl BuildOp {
    pub const ALL: [BuildOp; 12] = [
        BuildOp::Pull,
        BuildOp::Inset,
        BuildOp::Bevel,
        BuildOp::Cut,
        BuildOp::Divide,
        BuildOp::Slice,
        BuildOp::Bridge,
        BuildOp::Fill,
        BuildOp::Mirror,
        BuildOp::CopyHalf,
        BuildOp::Weld,
        BuildOp::Delete,
    ];

    /// Its name in the window.
    pub fn name(self) -> &'static str {
        match self {
            BuildOp::Pull => "Pull out",
            BuildOp::Inset => "Inset",
            BuildOp::Bevel => "Round",
            BuildOp::Cut => "Cut",
            BuildOp::Divide => "Divide",
            BuildOp::Slice => "Slice",
            BuildOp::Bridge => "Bridge",
            BuildOp::Fill => "Fill",
            BuildOp::Mirror => "Mirror",
            BuildOp::CopyHalf => "Copy half",
            BuildOp::Weld => "Weld",
            BuildOp::Delete => "Delete",
        }
    }

    /// Its name in the agent API.
    pub fn id(self) -> &'static str {
        match self {
            BuildOp::Pull => "pull",
            BuildOp::Inset => "inset",
            BuildOp::Bevel => "bevel",
            BuildOp::Cut => "cut",
            BuildOp::Divide => "divide",
            BuildOp::Slice => "slice",
            BuildOp::Bridge => "bridge",
            BuildOp::Fill => "fill",
            BuildOp::Mirror => "mirror",
            BuildOp::CopyHalf => "copy_half",
            BuildOp::Weld => "weld",
            BuildOp::Delete => "delete",
        }
    }

    pub fn parse(s: &str) -> Option<BuildOp> {
        BuildOp::ALL.into_iter().find(|op| op.id() == s)
    }

    /// Whether it is tried in the World, following the pointer or a typed
    /// number, until it is kept or put back. The rest are done at once.
    pub fn is_tried(self) -> bool {
        !matches!(self, BuildOp::Divide | BuildOp::Bridge | BuildOp::Fill | BuildOp::Weld | BuildOp::Delete)
    }

    /// Whether it works across a plane.
    pub fn has_plane(self) -> bool {
        matches!(self, BuildOp::Slice | BuildOp::Mirror | BuildOp::CopyHalf)
    }

    /// Whether its number is a share of an edge and not a length.
    pub fn is_share(self) -> bool {
        self == BuildOp::Cut
    }
}

/// Which way a pull goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// Along the selected faces' mean normal.
    #[default]
    Out,
    X,
    Y,
    /// Along Z.
    Up,
}

impl Way {
    pub const ALL: [Way; 4] = [Way::Out, Way::Up, Way::X, Way::Y];

    pub fn axis(self) -> Option<Vec3> {
        match self {
            Way::Out => None,
            Way::X => Some([1.0, 0.0, 0.0]),
            Way::Y => Some([0.0, 1.0, 0.0]),
            Way::Up => Some([0.0, 0.0, 1.0]),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Way::Out => "Straight out",
            Way::X => "Along X",
            Way::Y => "Along Y",
            Way::Up => "Straight up",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Way::Out => "out",
            Way::X => "x",
            Way::Y => "y",
            Way::Up => "up",
        }
    }
}

/// The plane a slice, a mirror and a copied half work across.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AcrossPlane {
    /// The axis it stands across: 0, 1 or 2.
    pub axis: usize,
    /// Its front is the other side.
    pub back: bool,
    /// Through the level's own middle (0 on every axis), and not the
    /// selection's.
    pub level_centre: bool,
    /// How far along the axis from there.
    pub offset: f32,
}

/// The tool's settings: the operation chosen last and every one's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildTools {
    /// The operation whose numbers the pane shows.
    pub op: BuildOp,
    /// A click takes the whole piece under it (the Geometry tool's Piece).
    pub piece: bool,
    pub pull: f32,
    /// How much narrower the far end of a pull is, 0 to 1.
    pub taper: f32,
    pub way: Way,
    /// Each face on its own: a pull and an inset.
    pub alone: bool,
    pub inset: f32,
    pub inset_depth: f32,
    pub bevel: f32,
    /// The loops a cut makes, and where one loop sits along the edge.
    pub cuts: u32,
    pub cut_at: f32,
    /// The cuts each edge gets from Divide.
    pub divide: u32,
    pub plane: AcrossPlane,
    /// What a slice leaves, and whether it caps the cut.
    pub keep: SliceKeep,
    pub fill: bool,
    /// Mirror leaves the selection and adds its mirror image.
    pub mirror_copy: bool,
    pub weld: f32,
}

impl Default for BuildTools {
    fn default() -> Self {
        BuildTools {
            op: BuildOp::Pull,
            piece: false,
            pull: 0.5,
            taper: 0.0,
            way: Way::Out,
            alone: false,
            inset: 0.1,
            inset_depth: 0.0,
            bevel: 0.1,
            cuts: 1,
            cut_at: 0.5,
            divide: 1,
            plane: AcrossPlane::default(),
            keep: SliceKeep::Both,
            fill: true,
            mirror_copy: false,
            weld: 0.01,
        }
    }
}

impl BuildTools {
    /// The number `op` is dragged by, when it is tried.
    pub fn amount(&self, op: BuildOp) -> Option<f32> {
        Some(match op {
            BuildOp::Pull => self.pull,
            BuildOp::Inset => self.inset,
            BuildOp::Bevel => self.bevel,
            BuildOp::Cut => self.cut_at,
            BuildOp::Slice | BuildOp::Mirror | BuildOp::CopyHalf => self.plane.offset,
            _ => return None,
        })
    }

    /// `op`'s number set, kept to what it can be.
    pub fn set_amount(&mut self, op: BuildOp, v: f32) {
        match op {
            BuildOp::Pull => self.pull = v,
            BuildOp::Inset => self.inset = v.max(0.0),
            BuildOp::Bevel => self.bevel = v.max(0.0),
            // A loop at an edge's end lies on the corner there.
            BuildOp::Cut => self.cut_at = v.clamp(0.01, 0.99),
            BuildOp::Slice | BuildOp::Mirror | BuildOp::CopyHalf => self.plane.offset = v,
            _ => {}
        }
    }

    /// The settings `op` is started with from the window: its plane through
    /// the centre again, and every other number as it was used last.
    pub fn started(mut self, op: BuildOp) -> BuildTools {
        self.op = op;
        if op.has_plane() {
            self.plane.offset = 0.0;
        }
        self
    }

    /// The plane as a point and a normal, the selection's centre at
    /// `centre`.
    pub fn plane_at(&self, centre: Option<Vec3>) -> (Vec3, Vec3) {
        let p = &self.plane;
        let k = p.axis.min(2);
        let mut point = if p.level_centre { [0.0; 3] } else { centre.unwrap_or([0.0; 3]) };
        point[k] += p.offset;
        let mut normal = [0.0; 3];
        normal[k] = if p.back { -1.0 } else { 1.0 };
        (point, normal)
    }
}

/// An operation being tried in the World.
#[derive(Clone, Debug, PartialEq)]
pub struct Trying {
    pub op: BuildOp,
    /// The edge a cut goes round, from the ray it was started with.
    pub through: Option<(Target, EdgeId)>,
    /// The selection's centre as it was before the try, and how far it
    /// reached from there. A cut's is the middle of its edge.
    pub about: (Vec3, f32),
    /// Why the numbers as they are cannot be done; the level is as it was
    /// before while there is one.
    pub error: Option<String>,
    /// The session's revision after the last try: anything else that
    /// changed the level since (an undo) ended it.
    pub(super) rev: u64,
}

/// What the tool says of the level's health, and for which surface.
#[derive(Clone, Debug, PartialEq)]
pub struct HealthNow {
    rev: u64,
    /// `None` for one made during a drag or a try: its counts are those
    /// from before it.
    surface: Option<u64>,
    pub health: Arc<Health>,
}

const SELECT_FIRST: &str = "select something first";

/// Whether `op` can put a corner on a seam or take a side off it.
fn reshapes(op: &MeshOp) -> bool {
    changes_surface(op)
        && !matches!(
            op,
            MeshOp::Transform { .. } | MeshOp::MoveVerts { .. } | MeshOp::SetMaterial { .. } | MeshOp::Flip | MeshOp::RecalcNormals | MeshOp::SmoothNormals { .. }
        )
}

impl Desk<'_> {
    /// The operation being tried, when one still is.
    pub(crate) fn whole_trying(&self) -> Option<&Trying> {
        let w = self.bsp.whole.as_ref()?;
        let t = w.trying.as_ref()?;
        (t.rev == self.modeling.session.rev()).then_some(t)
    }

    /// The edge a cut goes round: the one under `ray`, else the lowest
    /// selected one.
    pub(crate) fn whole_cut_edge(&self, ray: Option<&Ray>) -> Option<(Target, EdgeId)> {
        let meshes = self.whole_meshes();
        let under = ray.and_then(|ray| {
            let (_, t, m) = meshes
                .iter()
                .filter_map(|(t, m)| Some((m.raycast(ray.origin, ray.dir)?.0, *t, m)))
                .min_by(|a, b| a.0.total_cmp(&b.0))?;
            Some((t, EdgeId(mesh_tool::pick(m, SelectMode::Edge, ray)?)))
        });
        under.or_else(|| {
            meshes.iter().find_map(|(t, m)| Some((*t, m.selection().edges().filter(|&e| m.is_edge(e)).min()?)))
        })
    }

    /// What stops `op` before its numbers are looked at: nothing selected
    /// for it, or the wrong thing. `through` is a cut's edge.
    pub(crate) fn whole_build_off(&self, op: BuildOp, through: Option<(Target, EdgeId)>) -> Option<String> {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        if op == BuildOp::Cut {
            return through.is_none().then(|| "Cut: point at an edge of the level, or select one".into());
        }
        if refs.iter().all(|(_, m)| m.selection().is_empty()) {
            return Some(format!("{}: {SELECT_FIRST}", op.name()));
        }
        match (op, whole_mode(&refs)) {
            (BuildOp::Pull, SelectMode::Vert) => {
                Some("Pull out works on faces, or on edges with one face: pick those instead of points".into())
            }
            (BuildOp::Inset, SelectMode::Vert | SelectMode::Edge) => Some("Inset works on faces: pick faces instead".into()),
            (BuildOp::Bevel, SelectMode::Vert) => Some("Pick the edges to round".into()),
            _ => None,
        }
    }

    /// The rooms (clusters) that hold a selection, by number.
    pub(crate) fn whole_rooms_selected(&self) -> Vec<u32> {
        let meshes = self.whole_meshes();
        meshes.iter().filter(|(t, m)| t.kind == TargetKind::Cluster && !m.selection().is_empty()).map(|(t, _)| t.index).collect()
    }

    /// Where a try works, [`Trying::about`].
    fn whole_about(&self, through: Option<(Target, EdgeId)>) -> (Vec3, f32) {
        let meshes = self.whole_meshes();
        if let Some((t, edge)) = through
            && let Some((_, m)) = meshes.iter().find(|(u, _)| *u == t)
        {
            let [a, b] = m.edge_verts(edge).map(|v| m.position(v));
            return (math::scale(math::add(a, b), 0.5), math::length(math::sub(a, b)) * 0.5);
        }
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        (whole.centre().unwrap_or_default(), whole.reach())
    }

    /// What of the level's health is known without working it out again
    /// ([`App::whole_health`] does): for the picture.
    pub(crate) fn whole_health_seen(&self) -> Option<&Health> {
        self.bsp.whole.as_ref()?;
        self.bsp.health.as_ref().map(|h| &*h.health)
    }

    /// `op`'s steps over the whole BSP as it is.
    fn whole_build_steps(&self, op: BuildOp, tools: &BuildTools, through: Option<(Target, EdgeId)>) -> Result<Steps, String> {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        let mode = whole_mode(&refs);
        let chosen: Vec<(Target, &Mesh)> = refs.iter().filter(|(_, m)| !m.selection().is_empty()).copied().collect();
        if let Some(why) = self.whole_build_off(op, through) {
            return Err(why);
        }
        let every = |op: MeshOp| -> Steps { chosen.iter().map(|(t, _)| (*t, vec![op.clone()])).collect() };
        let (point, normal) = tools.plane_at(whole.centre());
        match op {
            BuildOp::Pull if tools.pull == 0.0 => Ok(Steps::new()),
            BuildOp::Pull => match mode {
                SelectMode::Face => {
                    Ok(whole.pull(Pull { distance: tools.pull, taper: tools.taper, axis: tools.way.axis(), alone: tools.alone }))
                }
                _ => {
                    let out = tools.way.axis().unwrap_or_else(|| beside(&chosen));
                    Ok(every(MeshOp::ExtrudeEdges { offset: math::scale(out, tools.pull) }))
                }
            },
            BuildOp::Inset => {
                Ok(every(MeshOp::Inset { thickness: tools.inset, depth: tools.inset_depth, individual: tools.alone }))
            }

            BuildOp::Bevel => Ok(every(MeshOp::Bevel { width: tools.bevel })),
            BuildOp::Cut => {
                let (t, edge) = through.ok_or("Cut: no edge")?;
                whole.cut(t, edge, tools.cuts.max(1), tools.cut_at)
            }
            BuildOp::Divide => Ok(every(MeshOp::Subdivide { cuts: tools.divide.max(1) })),
            BuildOp::Slice => whole.slice(Cut { point, normal, keep: tools.keep, fill: tools.fill }),
            BuildOp::Bridge => {
                let mut pairs = chosen.iter().filter_map(|(t, m)| Some((*t, mesh_tool::bridge_pair(m)?)));
                match (pairs.next(), pairs.next()) {
                    (Some((t, (a, b))), None) => Ok(vec![(t, vec![MeshOp::Bridge { a, b }])]),
                    (Some(_), Some(_)) => Err("Bridge joins two loops at a time: more than one area has a pair selected".into()),
                    (None, _) => Err("Bridge: pick the edges of two openings, both in one area".into()),
                }
            }
            // A box drawn round an opening has edges of the rooms beside it too.
            BuildOp::Fill => {
                let is_open = |m: &Mesh| m.selection().edges().any(|e| m.is_edge(e) && m.edge_face_count(e) == 1);
                let open: Steps = chosen.iter().filter(|(_, m)| is_open(m)).map(|(t, _)| (*t, vec![MeshOp::Fill { verts: None }])).collect();
                if open.is_empty() { Err("Fill: pick the edges round an opening".into()) } else { Ok(open) }
            }
            BuildOp::Mirror => whole.mirror(point, normal, tools.mirror_copy),
            BuildOp::CopyHalf => whole.copy_half(point, normal),
            BuildOp::Weld => Ok(every(MeshOp::Weld { distance: tools.weld })),
            BuildOp::Delete => Ok(every(MeshOp::Delete { what: match mode {
                SelectMode::Vert => DeleteWhat::Verts,
                SelectMode::Edge => DeleteWhat::Edges,
                SelectMode::Face => DeleteWhat::Faces,
            } })),
        }
    }
}

/// The mean normal of the faces beside the selected edges, +z with none.
fn beside(chosen: &[(Target, &Mesh)]) -> Vec3 {
    let mut sum = [0.0; 3];
    for (_, m) in chosen {
        let faces: std::collections::BTreeSet<FaceId> =
            m.selection().edges().filter(|&e| m.is_edge(e)).flat_map(|e| m.edge_faces(e)).collect();
        for f in faces {
            sum = math::add(sum, m.face_normal(f));
        }
    }
    let n = math::normalize(sum);
    if n == [0.0; 3] { [0.0, 0.0, 1.0] } else { n }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `steps` with what keeps the seams closed after them: where they put
    /// a corner on an area's border, the areas that meet it there get the
    /// corner too. Steps that would fail come back as they are, for
    /// applying them to say why.
    pub(super) fn whole_stitched(&self, mut steps: Steps) -> Steps {
        let seams = steps.iter().any(|(t, ops)| t.kind == TargetKind::Cluster && ops.iter().any(reshapes));
        if !seams {
            return steps;
        }
        let mut meshes = self.desk().whole_meshes();
        let before = {
            let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
            Whole::new(&refs).places()
        };
        for (t, ops) in &steps {
            let Some((_, mesh)) = meshes.iter_mut().find(|(u, _)| u == t) else {
                return steps;
            };
            if Arc::make_mut(mesh).apply_all(ops).is_err() {
                return steps;
            }
        }
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let touched: Vec<Target> = steps.iter().map(|(t, _)| *t).collect();
        for (t, ops) in Whole::new(&refs).stitch(&touched, &before) {
            match steps.iter_mut().find(|(u, _)| *u == t) {
                Some((_, has)) => has.extend(ops),
                None => steps.push((t, ops)),
            }
        }
        steps
    }

    /// [`WholeAction::Build`](super::bsp_whole::WholeAction): `op` done
    /// with `tools`' numbers, as one undo step.
    pub(super) fn whole_build(&mut self, op: BuildOp, tools: BuildTools, ray: Option<Ray>) -> Result<(), String> {
        self.bsp.build = BuildTools { op, ..tools };
        let desk = self.desk();
        let through = (op == BuildOp::Cut).then(|| desk.whole_cut_edge(ray.as_ref())).flatten();
        let steps = desk.whole_build_steps(op, &tools, through)?;
        if steps.is_empty() {
            return Err(format!("{}: the numbers change nothing", op.name()));
        }
        let steps = self.whole_stitched(steps);
        self.whole_apply(steps, None)
    }

    /// [`WholeAction::Try`](super::bsp_whole::WholeAction): the last try
    /// taken back and this one made from the level as it was, until
    /// `DragEnd` keeps it or puts it back. Numbers that cannot be done
    /// leave the level as it was and say why.
    pub(super) fn whole_try(&mut self, op: BuildOp, tools: BuildTools, ray: Option<Ray>) -> Result<(), String> {
        if !op.is_tried() {
            return Err(format!("{} is done at once and not tried", op.name()));
        }
        let going = self.desk().whole_trying().is_some_and(|t| t.op == op);
        if !going {
            self.whole_try_end(false)?;
            self.modeling.session.seal();
            if let Some(why) = self.modeling.session.take_refusal() {
                return Err(why);
            }
            let desk = self.desk();
            let through = (op == BuildOp::Cut).then(|| desk.whole_cut_edge(ray.as_ref())).flatten();
            if let Some(why) = desk.whole_build_off(op, through) {
                return Err(why);
            }
            let about = desk.whole_about(through);
            let rev = self.modeling.session.rev();
            let w = self.bsp.whole.as_mut().ok_or(NOT_OPEN)?;
            w.drag = None;
            w.trying = Some(Trying { op, through, about, error: None, rev });
        }
        self.bsp.build = BuildTools { op, ..tools };
        self.whole_take_frame_back();
        let through = self.bsp.whole.as_ref().and_then(|w| w.trying.as_ref()?.through);
        let planned = self.desk().whole_build_steps(op, &tools, through);
        // A pull of 0 changes nothing and still goes on.
        let done = match planned {
            Ok(steps) if steps.is_empty() => Ok(false),
            Ok(steps) => {
                let steps = self.whole_stitched(steps);
                self.modeling.session.apply_many(&steps, Some(DRAG_KEY)).map(|_| true).map_err(|e| e.to_string())
            }
            Err(why) => Err(why),
        };
        let rev = self.modeling.session.rev();
        if let Some(w) = &mut self.bsp.whole {
            w.drag = (done == Ok(true)).then_some(rev);
            if let Some(t) = &mut w.trying {
                t.error = done.as_ref().err().cloned();
                t.rev = rev;
            }
        }
        done.map(|_| ())
    }

    /// The live drag's or try's last frame taken back, when the level
    /// still stands as it left it.
    pub(super) fn whole_take_frame_back(&mut self) {
        let rev = self.modeling.session.rev();
        if let Some(w) = &mut self.bsp.whole
            && w.drag.take() == Some(rev)
        {
            self.modeling.session.take_back();
        }
    }

    /// The try, when there is one, kept (its collision rebuilt) or put
    /// back. One whose numbers cannot be done has left nothing to keep.
    pub(super) fn whole_try_end(&mut self, cancel: bool) -> Result<(), String> {
        let going = self.desk().whole_trying().is_some();
        let Some(w) = &mut self.bsp.whole else {
            return Ok(());
        };
        w.trying = None;
        if !going {
            return Ok(());
        }
        if cancel {
            self.whole_take_frame_back();
            return Ok(());
        }
        w.drag = None;
        self.modeling.session.seal();
        self.modeling.session.take_refusal().map_or(Ok(()), Err)
    }

    /// [`WholeAction::PickPiece`](super::bsp_whole::WholeAction).
    pub(super) fn whole_pick_piece(&mut self, ray: Ray, extend: bool) -> Result<(), String> {
        let within: Connected = self.surgery.connected;
        let desk = self.desk();
        let hit = desk.whole_hit(&ray);
        let meshes = desk.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let steps = match hit {
            Some(h) => {
                let how = if extend { SelectHow::Toggle } else { SelectHow::Set };
                Whole::new(&refs).select_piece((h.target, h.face), within, how)
            }
            None if extend => return Ok(()),
            None => refs.iter().filter(|(_, m)| !m.selection().is_empty()).map(|(t, _)| (*t, vec![MeshOp::SelectNone])).collect(),
        };
        self.whole_apply(steps, None)
    }

    /// Whether the game takes the whole BSP as it is edited. The answer
    /// stands until the surface changes. While a drag or a try runs only
    /// the opened edges are new: the rest follows when it is kept.
    pub fn whole_health(&mut self) -> Option<Arc<Health>> {
        let w = self.bsp.whole.as_ref()?;
        let tag = w.tag;
        let g = &self.modeling.session;
        let rev = g.rev();
        if let Some(h) = &mut self.bsp.health
            && h.rev == rev
        {
            return Some(h.health.clone());
        }
        if w.drag == Some(rev)
            && let Some(h) = &self.bsp.health
        {
            let health = Arc::new(Health { seal: g.opened_edges(tag), ..(*h.health).clone() });
            self.bsp.health = Some(HealthNow { rev, surface: None, health: health.clone() });
            return Some(health);
        }
        let surface = g.surface_key(tag);
        if let Some(h) = &mut self.bsp.health
            && h.surface == Some(surface)
        {
            h.rev = rev;
            return Some(h.health.clone());
        }
        let health = Arc::new(g.health(tag));
        self.bsp.health = Some(HealthNow { rev, surface: Some(surface), health: health.clone() });
        Some(health)
    }
}

#[cfg(test)]
#[path = "bsp_build_tests.rs"]
mod tests;
