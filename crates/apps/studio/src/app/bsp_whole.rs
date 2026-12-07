//! The whole BSP as one editable mesh (docs/apps/studio/bsp-editing.md,
//! "The whole BSP"): every cluster of a structure opened together
//! (`GeometrySession::open_structure`), a click or a command reaching
//! all of them at once, and the edits that read the whole surface (a soft
//! raise, smoothing, a brush, selection by normal) from
//! `geometry_edit::whole`. The cluster split stays internal: each
//! cluster is still its own mesh, written as its own section, and the
//! structure's level collision, portals and pathfinding are rebuilt once
//! over every changed cluster ([`GeometrySession::apply_many`]).
//!
//! The window and the agent API (`bsp.whole.*`, `api/bsp_whole.rs`) both
//! go through [`WholeAction`].

use std::sync::Arc;

use geometry_edit::mesh_edit::{Falloff, Mesh, MeshOp, SelectHow, SelectMode};
use geometry_edit::whole::{Dab, Steps, Whole};
use geometry_edit::{CollisionState, Target, TargetKind, changes_surface};
use map::TagId;
use scenario_edit::geometry::{Ray, RawFiles};

use super::App;
use super::bsp_areas::AreaMode;

/// The whole BSP that is open.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeBsp {
    pub tag: TagId,
    /// Instanced geometry definitions are open too (editing them leaves
    /// their own collision as the file has it, so Keep collision in step
    /// refuses a surface edit of one).
    pub instances: bool,
}

/// What a whole-BSP selection command does.
#[derive(Clone, Debug, PartialEq)]
pub enum WholeSelect {
    All,
    None,
    Invert,
    /// Faces within `angle` degrees of `dir` (the selected faces' mean
    /// normal by default), every one of them or, with `linked`, the ones
    /// joined to the selection.
    Normal { dir: Option<[f32; 3]>, angle: f32, linked: bool },
    /// Everything joined to the selection over cluster seams.
    Linked,
    Grow,
    Shrink,
    /// The faces whose centre is within `radius` of `centre`: a paint
    /// selection's dab, `add`ed to the selection or replacing it.
    Sphere { centre: [f32; 3], radius: f32, add: bool },
    /// Elements of the select mode (`mode`, else the clusters' own)
    /// inside a world box, in every cluster.
    Box { lo: [f32; 3], hi: [f32; 3], mode: Option<SelectMode>, how: SelectHow },
}

/// An edit that reads the whole surface.
#[derive(Clone, Debug, PartialEq)]
pub enum WholeShape {
    /// The selection moved by `translate`, rotated by `rotate` (radians
    /// about each axis in turn, about the pivot) and scaled by `scale`,
    /// the surround within `radius` following by `falloff`.
    Soft {
        translate: [f32; 3],
        rotate: [f32; 3],
        scale: [f32; 3],
        pivot: Option<[f32; 3]>,
        radius: f32,
        falloff: Falloff,
    },
    /// The selection raised by `distance` along `axis` (its mean normal
    /// by default), the surround following.
    Raise { distance: f32, axis: Option<[f32; 3]>, radius: f32, falloff: Falloff },
    /// Smooth: each iteration moves the selection `factor` of the way to
    /// its neighbours' centre; with a `radius` the surround too, which
    /// rounds off a plateau's edge.
    Smooth { iterations: u32, factor: f32, radius: f32, falloff: Falloff },
    /// One brush dab.
    Dab { kind: Dab, centre: [f32; 3], radius: f32, strength: f32, falloff: Falloff, axis: [f32; 3] },
}

/// One whole-BSP command.
#[derive(Clone, Debug, PartialEq)]
pub enum WholeAction {
    /// Open every cluster of `tag` (the picked area's, else the map's
    /// first structure).
    Open { tag: Option<TagId>, instances: bool },
    /// Leave the whole BSP; edited clusters stay open and their edits
    /// still save.
    Close,
    /// A click in the World: the element under the ray, on whichever
    /// cluster it meets.
    Pick { origin: [f32; 3], dir: [f32; 3], extend: bool, mode: Option<SelectMode> },
    Select(WholeSelect),
    /// MeshOps on every cluster with a selection (selection ops on every
    /// cluster), as ONE undo step; a transform without a pivot turns
    /// about the whole selection's centre.
    Op { ops: Vec<MeshOp>, merge: Option<u64> },
    Shape(WholeShape),
}

/// Where the whole BSP stands, for the tab and `bsp.whole.state`.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeStatus {
    pub tag: TagId,
    pub label: String,
    pub instances: bool,
    /// Open clusters, and open instanced definitions.
    pub clusters: usize,
    pub definitions: usize,
    pub verts: usize,
    pub faces: usize,
    pub mode: Option<SelectMode>,
    pub selected: usize,
    /// Clusters that hold a selection.
    pub selected_clusters: usize,
    /// Clusters whose surface an edit changed.
    pub edited: usize,
    pub collision: CollisionState,
    pub keep_collision: bool,
    pub lightmap_stale: usize,
    pub can_undo: bool,
}

/// Why no whole BSP is open.
pub const NOT_OPEN: &str = "no whole BSP is open (bsp.whole.open)";

/// A selection op only reads or sets the selection.
fn is_selection_op(op: &MeshOp) -> bool {
    !changes_surface(op)
        && matches!(
            op,
            MeshOp::Mode { .. }
                | MeshOp::Select { .. }
                | MeshOp::SelectAll
                | MeshOp::SelectNone
                | MeshOp::SelectInvert
                | MeshOp::SelectMore
                | MeshOp::SelectLess
                | MeshOp::SelectLinked
                | MeshOp::SelectMaterial { .. }
                | MeshOp::SelectGroup { .. }
                | MeshOp::SelectLoop { .. }
        )
}

impl App {
    /// The whole BSP's open targets, in file order.
    pub fn whole_targets(&self) -> Vec<Target> {
        let Some(w) = &self.bsp.whole else {
            return Vec::new();
        };
        self.modeling
            .session
            .open_targets()
            .into_iter()
            .filter(|t| t.tag == w.tag && (t.kind == TargetKind::Cluster || (w.instances && t.kind == TargetKind::InstanceDef)))
            .collect()
    }

    /// The whole BSP's meshes as they are now.
    fn whole_meshes(&self) -> Vec<(Target, Arc<Mesh>)> {
        self.whole_targets()
            .into_iter()
            .filter_map(|t| Some((t, self.modeling.session.mesh(t)?.clone())))
            .collect()
    }

    /// The selected faces' mean normal over the whole BSP (+z with none),
    /// and the selection's centre.
    pub fn whole_frame(&self) -> ([f32; 3], Option<[f32; 3]>) {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let w = Whole::new(&refs);
        (w.mean_normal(), w.centre())
    }

    pub(super) fn run_whole(&mut self, a: WholeAction) -> Result<(), String> {
        self.sync_modeling();
        match a {
            WholeAction::Open { tag, instances } => self.whole_open(tag, instances),
            WholeAction::Close => {
                self.bsp.whole = None;
                self.info("left the whole BSP: edited clusters stay open and still save");
                Ok(())
            }
            other => {
                if self.bsp.whole.is_none() {
                    return Err(NOT_OPEN.into());
                }
                match other {
                    WholeAction::Pick { origin, dir, extend, mode } => self.whole_pick(Ray { origin, dir }, extend, mode),
                    WholeAction::Select(s) => self.whole_select(s),
                    WholeAction::Op { ops, merge } => self.whole_op(ops, merge),
                    WholeAction::Shape(s) => self.whole_shape(s),
                    WholeAction::Open { .. } | WholeAction::Close => unreachable!("handled above"),
                }
            }
        }
    }

    /// [`WholeAction::Open`].
    fn whole_open(&mut self, tag: Option<TagId>, instances: bool) -> Result<(), String> {
        let groups = self.bsp_groups();
        let tag = tag
            .or(self.areas.selected.map(|t| t.tag))
            .or_else(|| groups.first().map(|g| g.tag))
            .ok_or("this map has no structure BSP to open")?;
        let group = groups.iter().find(|g| g.tag == tag).ok_or_else(|| format!("{:08x} is not a structure BSP of this map", tag.0))?;
        if group.clusters.iter().chain(&group.instances).all(|r| !r.local) {
            return Err("this BSP belongs to a shared cache and cannot be saved here".into());
        }
        let source = self.session.source().cloned().ok_or("no map is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
        // One area at a time was the tab's edit mode: leave it, keeping its edits.
        if let Some(open) = self.modeling.session.active {
            self.modeling.session.close(open);
        }
        let keep = self.bsp.keep_collision;
        self.modeling.session.keep_collision(tag, keep);
        let opened = self.modeling.session.open_structure(&mut map, &mut raw, tag, instances).map_err(|e| e.to_string())?;
        self.areas.mode = AreaMode::Geometry;
        self.areas.hover = None;
        self.bsp.whole = Some(WholeBsp { tag, instances });
        let faces: usize = self.whole_meshes().iter().map(|(_, m)| m.face_count()).sum();
        self.info(format!("opened the whole BSP: {} areas, {faces} faces", opened.len()));
        Ok(())
    }

    /// `steps` as one undo step of the whole BSP, the run before it sealed.
    fn whole_apply(&mut self, steps: Steps, merge: Option<u64>) -> Result<(), String> {
        if merge.is_none() {
            self.modeling.session.seal();
            if let Some(why) = self.modeling.session.take_refusal() {
                return Err(why);
            }
        }
        if steps.is_empty() {
            return Ok(());
        }
        self.modeling.session.apply_many(&steps, merge).map(|_| ()).map_err(|e| e.to_string())
    }

    /// [`WholeAction::Pick`].
    fn whole_pick(&mut self, ray: Ray, extend: bool, mode: Option<SelectMode>) -> Result<(), String> {
        let meshes = self.whole_meshes();
        let hit = meshes
            .iter()
            .filter_map(|(t, m)| Some((m.raycast(ray.origin, ray.dir)?.0, *t, m)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let mode = mode.unwrap_or_else(|| meshes.first().map_or(SelectMode::Face, |(_, m)| m.selection().mode()));
        let mut steps = Steps::new();
        for (t, m) in &meshes {
            let mut ops = Vec::new();
            if m.selection().mode() != mode {
                ops.push(MeshOp::Mode { mode });
            }
            let here = hit.as_ref().filter(|h| h.1 == *t);
            match here {
                Some((_, _, m)) => {
                    if let Some(id) = super::mesh_tool::pick(m, mode, &ray) {
                        ops.push(MeshOp::Select { ids: vec![id], how: if extend { SelectHow::Toggle } else { SelectHow::Set } });
                    }
                }
                // A click elsewhere takes the selection off the others,
                // unless it extends it.
                None if !extend && !m.selection().is_empty() => ops.push(MeshOp::SelectNone),
                None => {}
            }
            if !ops.is_empty() {
                steps.push((*t, ops));
            }
        }
        if hit.is_none() && extend {
            return Ok(());
        }
        self.whole_apply(steps, None)
    }

    /// [`WholeAction::Select`].
    fn whole_select(&mut self, s: WholeSelect) -> Result<(), String> {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        let steps = match s {
            WholeSelect::All => each(&refs, |_| vec![MeshOp::SelectAll]),
            WholeSelect::None => each(&refs, |m| if m.selection().is_empty() { vec![] } else { vec![MeshOp::SelectNone] }),
            WholeSelect::Invert => each(&refs, |_| vec![MeshOp::SelectInvert]),
            WholeSelect::Normal { dir, angle, linked } => whole.select_normal(dir, angle, linked),
            WholeSelect::Linked => whole.select_linked(),
            WholeSelect::Grow => whole.grow(),
            WholeSelect::Shrink => whole.shrink(),
            WholeSelect::Sphere { centre, radius, add } => whole.select_sphere(centre, radius, add),
            WholeSelect::Box { lo, hi, mode, how } => {
                let mut steps = Steps::new();
                for (t, m) in &refs {
                    let mode = mode.unwrap_or(m.selection().mode());
                    let mut ops = Vec::new();
                    if m.selection().mode() != mode {
                        ops.push(MeshOp::Mode { mode });
                    }
                    let ids = crate::api::bsp_mesh::box_ids(m, mode, lo, hi);
                    if !ids.is_empty() || how == SelectHow::Set {
                        ops.push(MeshOp::Select { ids, how });
                    }
                    if !ops.is_empty() {
                        steps.push((*t, ops));
                    }
                }
                steps
            }
        };
        self.whole_apply(steps, None)
    }

    /// [`WholeAction::Op`].
    fn whole_op(&mut self, ops: Vec<MeshOp>, merge: Option<u64>) -> Result<(), String> {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let centre = Whole::new(&refs).centre();
        // A transform about nothing in particular turns about the whole.
        let ops: Vec<MeshOp> = ops
            .into_iter()
            .map(|op| match op {
                MeshOp::Transform { matrix, pivot: None } => MeshOp::Transform { matrix, pivot: centre },
                other => other,
            })
            .collect();
        let selection_only = ops.iter().all(is_selection_op);
        let steps: Steps = refs
            .iter()
            .filter(|(_, m)| selection_only || !m.selection().is_empty())
            .map(|(t, _)| (*t, ops.clone()))
            .collect();
        if steps.is_empty() {
            return Err("nothing is selected in the whole BSP".into());
        }
        self.whole_apply(steps, merge)
    }

    /// [`WholeAction::Shape`].
    fn whole_shape(&mut self, shape: WholeShape) -> Result<(), String> {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        let needs_selection = !matches!(shape, WholeShape::Dab { .. });
        if needs_selection && whole.selected_points().is_empty() {
            return Err("select something first: the edit works on the selection".into());
        }
        let steps = match shape {
            WholeShape::Soft { translate, rotate, scale, pivot, radius, falloff } => {
                let mut xf = geometry_edit::mesh_edit::Affine::scale(scale);
                for (axis, angle) in [([1.0, 0.0, 0.0], rotate[0]), ([0.0, 1.0, 0.0], rotate[1]), ([0.0, 0.0, 1.0], rotate[2])] {
                    if angle != 0.0 {
                        let r = geometry_edit::mesh_edit::Affine::rotate(axis, angle);
                        xf = compose(&r, &xf);
                    }
                }
                for k in 0..3 {
                    xf.rows[k][3] += translate[k];
                }
                whole.soft_transform(xf.rows, pivot, radius, falloff)
            }
            WholeShape::Raise { distance, axis, radius, falloff } => whole.raise(distance, axis, radius, falloff),
            WholeShape::Smooth { iterations, factor, radius, falloff } => whole.smooth(iterations, factor, radius, falloff),
            WholeShape::Dab { kind, centre, radius, strength, falloff, axis } => {
                whole.dab(kind, centre, radius, strength, falloff, axis)
            }
        };
        if steps.is_empty() {
            return Err("the edit moves nothing (a radius of 0 moves the selection alone; is it already there?)".into());
        }
        self.whole_apply(steps, None)
    }

    /// The whole BSP's state, when one is open.
    pub fn whole_status(&mut self) -> Option<WholeStatus> {
        self.sync_modeling();
        let w = self.bsp.whole.clone()?;
        let meshes = self.whole_meshes();
        let g = &self.modeling.session;
        let selected_meshes: Vec<&Arc<Mesh>> = meshes.iter().map(|(_, m)| m).filter(|m| !m.selection().is_empty()).collect();
        let first = meshes.first().map(|(_, m)| m.selection().mode());
        let collision = meshes
            .iter()
            .map(|(t, _)| g.collision_state(*t))
            .find(|c| matches!(c, CollisionState::InStep { .. } | CollisionState::Pending | CollisionState::Stale))
            .unwrap_or(CollisionState::File);
        let status = WholeStatus {
            tag: w.tag,
            label: String::new(),
            instances: w.instances,
            clusters: meshes.iter().filter(|(t, _)| t.kind == TargetKind::Cluster).count(),
            definitions: meshes.iter().filter(|(t, _)| t.kind == TargetKind::InstanceDef).count(),
            verts: meshes.iter().map(|(_, m)| m.vert_count()).sum(),
            faces: meshes.iter().map(|(_, m)| m.face_count()).sum(),
            mode: first,
            selected: selected_meshes.iter().map(|m| m.selection().len()).sum(),
            selected_clusters: selected_meshes.len(),
            edited: meshes.iter().filter(|(t, _)| g.ops(*t).iter().any(changes_surface)).count(),
            collision,
            keep_collision: g.keeps_collision(w.tag),
            lightmap_stale: meshes.iter().map(|(t, _)| g.lightmap_stale_faces(*t).len()).sum(),
            can_undo: g.can_undo(),
        };
        let label = self.bsp_name(w.tag);
        Some(WholeStatus { label: geometry_edit::areas::short_name(&label).to_owned(), ..status })
    }
}

/// `ops_of(mesh)` for every cluster, the ones with none left out.
fn each(refs: &[(Target, &Mesh)], ops_of: impl Fn(&Mesh) -> Vec<MeshOp>) -> Steps {
    refs.iter().filter_map(|(t, m)| Some((*t, ops_of(m))).filter(|(_, o)| !o.is_empty())).collect()
}

/// `a` after `b`.
fn compose(a: &geometry_edit::mesh_edit::Affine, b: &geometry_edit::mesh_edit::Affine) -> geometry_edit::mesh_edit::Affine {
    let mut rows = [[0.0f32; 4]; 3];
    for i in 0..3 {
        for j in 0..4 {
            rows[i][j] = (0..3).map(|k| a.rows[i][k] * b.rows[k][j]).sum::<f32>() + if j == 3 { a.rows[i][3] } else { 0.0 };
        }
    }
    geometry_edit::mesh_edit::Affine { rows }
}
