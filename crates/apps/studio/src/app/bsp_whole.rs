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
//! The viewport drives it as Blender's edit mode does
//! (`viewport/bsp_whole.rs`): the keymap, G/R/S as a live drag
//! ([`WholeAction::Drag`], each frame put in place of the last, so a
//! proportional edit reads the surface as it was when the drag began),
//! box, lasso and paint selection, retexturing from the BSP's materials
//! and painting onto a face's base map through its texture coordinates.
//! The operations that build (a pull, a slice, a mirror) are
//! `app::bsp_build`'s.
//!
//! The window and the agent API (`bsp.whole.*`, `api/bsp_whole.rs`) both
//! go through [`WholeAction`].

use std::sync::Arc;

use geometry_edit::mesh_edit::math;
use geometry_edit::mesh_edit::{Affine, Falloff, MergeAt, Mesh, MeshOp, SelectHow, SelectMode};
use geometry_edit::whole::{Dab, Pull, Steps, SurfaceHit, Whole};
#[cfg(feature = "native")]
use geometry_edit::GeometrySession;
use geometry_edit::{CollisionState, Target, TargetKind, TargetRead, changes_surface};
use map::TagId;
#[cfg(feature = "native")]
use scenario_edit::geometry::RawFiles;
use scenario_edit::geometry::{Camera, Ray};
#[cfg(feature = "native")]
use scenario_edit::save::MapSource;

use super::App;
use super::bsp_areas::AreaMode;
use super::bsp_build::{BuildOp, BuildTools, Trying};
use super::mesh_tool::{self, ToolKey};
use super::side_reads::{Kind, Then, Want};
use super::textures::BitmapAction;
use crate::viewport::desk::Desk;

/// The merge key of a live drag's steps (G, R, S, the gizmo): one undo
/// step, its level rebuilt when it ends.
pub const DRAG_KEY: u64 = 0x5748_4f4c_4544_5241;
/// The merge key of a paint selection's dabs.
pub const SELECT_KEY: u64 = 0x5748_4f4c_4553_454c;

/// The whole BSP that is open.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeBsp {
    pub tag: TagId,
    /// Instanced geometry definitions are open too (editing them leaves
    /// their own collision as the file has it, so Keep collision in step
    /// refuses a surface edit of one).
    pub instances: bool,
    /// The BSP's materials, read when it opened.
    pub materials: Vec<WholeMaterial>,
    /// A live drag's last frame: the session's revision after it, so the
    /// next frame takes it back first. Anything else that changed the
    /// session since (an undo) starts the drag over from there.
    pub drag: Option<u64>,
    /// An operation being tried (`app::bsp_build`), its last frame `drag`'s.
    pub trying: Option<Trying>,
    /// A paint stroke on a base map: the bitmap and the last pixel.
    pub painting: Option<(TagId, [f32; 2])>,
    /// The bitmap painted last, which the pane offers to save.
    pub last_painted: Option<TagId>,
}

/// One of the BSP's materials: its shader and the shader's base map.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeMaterial {
    pub index: u16,
    pub shader: Option<TagId>,
    /// The shader's tag name, or `material <n>` without one.
    pub name: String,
    /// The bitmap a paint stroke on its faces lands in.
    pub base: Option<TagId>,
    /// Water needs the scene behind it. Its first bitmap can be a
    /// distortion map, unsuitable as a colour swatch.
    pub water: bool,
}

/// A whole structure as it is read, to open: its meshes and its materials.
pub(super) struct StructureRead {
    pub(super) targets: Vec<TargetRead>,
    pub(super) materials: Vec<WholeMaterial>,
}

/// Read structure `tag` of `source`, with `instances` its instanced
/// definitions too. It touches no session, so it runs anywhere.
#[cfg(feature = "native")]
pub(super) fn read_structure(source: &MapSource, tag: TagId, instances: bool) -> Result<StructureRead, String> {
    let mut map = source.open().map_err(|e| e.to_string())?;
    let mut raw = RawFiles::open(source).map_err(|e| e.to_string())?;
    let materials = read_materials(&mut map, tag);
    let targets = GeometrySession::read_structure(&mut map, &mut raw, tag, instances).map_err(|e| e.to_string())?;
    Ok(StructureRead { targets, materials })
}

/// The tools' settings in the Geometry tool while the whole BSP is open:
/// proportional editing, the selection tool and the paint brush.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeTools {
    /// Proportional editing (O): a drag moves the surround too.
    pub soft: bool,
    /// How far the surround follows, in world units; the wheel changes it
    /// while a drag runs.
    pub radius: f32,
    pub falloff: Falloff,
    pub select: SelectTool,
    /// The paint selection's radius, world units.
    pub select_radius: f32,
    /// Paint onto the texture under the pointer instead of selecting.
    pub paint: bool,
}

impl Default for WholeTools {
    fn default() -> Self {
        WholeTools { soft: true, radius: 4.0, falloff: Falloff::Smooth, select: SelectTool::Box, select_radius: 1.5, paint: false }
    }
}

impl WholeTools {
    /// The radius a drag uses: none with proportional editing off.
    pub fn drag_radius(&self) -> f32 {
        if self.soft { self.radius } else { 0.0 }
    }
}

/// What a left drag in the World does with the whole BSP open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectTool {
    Box,
    Lasso,
    /// Faces under a circle that follows the pointer.
    Paint,
}

impl SelectTool {
    pub const ALL: [SelectTool; 3] = [SelectTool::Box, SelectTool::Lasso, SelectTool::Paint];
    pub fn name(self) -> &'static str {
        match self {
            SelectTool::Box => "Box",
            SelectTool::Lasso => "Lasso",
            SelectTool::Paint => "Paint",
        }
    }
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
    /// Every face of one room, by its cluster's number.
    Room(u32),
    Grow,
    Shrink,
    /// The faces whose centre is within `radius` of `centre`: a paint
    /// selection's dab, set, added or taken away by `how`.
    Sphere { centre: [f32; 3], radius: f32, how: SelectHow },
    /// What is inside a box (two corners) or a lasso (three points or
    /// more) drawn on the picture `camera` makes at `aspect`, in its 0..1;
    /// with `facing`, only what faces the eye.
    Screen { camera: Camera, aspect: f32, shape: Vec<[f32; 2]>, mode: Option<SelectMode>, how: SelectHow, facing: bool },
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
    /// The selection laid onto one plane through its centre, across its
    /// mean normal, the surround within `radius` following.
    Flatten { radius: f32, falloff: Falloff },
    /// One brush dab.
    Dab { kind: Dab, centre: [f32; 3], radius: f32, strength: f32, falloff: Falloff, axis: [f32; 3] },
    /// The selection mapped by `matrix` (rows, about `pivot`, else the
    /// origin), the surround following: what a G, R or S drag and the
    /// gizmo send.
    Transform { matrix: [[f32; 4]; 3], pivot: Option<[f32; 3]>, radius: f32, falloff: Falloff },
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
    /// A click that takes the whole piece it meets: every face joined to
    /// the one under the ray, over seams, as far as the surgery settings
    /// go (`app::bsp_surgery::Surgery::connected`).
    PickPiece { origin: [f32; 3], dir: [f32; 3], extend: bool },
    Select(WholeSelect),
    /// An operation of the Geometry tool with these numbers, as one undo
    /// step. `ray` is the pointer's, which a cut goes through.
    Build { op: BuildOp, tools: BuildTools, ray: Option<([f32; 3], [f32; 3])> },
    /// The same, tried: each `Try` takes the last back, until
    /// [`WholeAction::DragEnd`] keeps it or puts it back.
    Try { op: BuildOp, tools: BuildTools, ray: Option<([f32; 3], [f32; 3])> },
    /// MeshOps on every cluster with a selection (selection ops on every
    /// cluster), as ONE undo step; a transform without a pivot turns
    /// about the whole selection's centre.
    Op { ops: Vec<MeshOp>, merge: Option<u64> },
    Shape(WholeShape),
    /// One frame of a live drag: the drag's last frame taken back and
    /// this edit made from the surface as the drag found it, as one undo
    /// step. A selection-only edit is a paint selection's dab, merged.
    Drag(WholeShape),
    /// A paint selection's dab, merged with the drag's others.
    SelectDrag(WholeSelect),
    /// The drag ends: kept (its level rebuilt) or, with `cancel`, taken
    /// back with nothing to redo.
    DragEnd { cancel: bool },
    /// A command of the keymap on the whole selection, with the tool's
    /// numbers. `ray` is the pointer's, which a loop cut goes through.
    Key { key: ToolKey, ray: Option<([f32; 3], [f32; 3])> },
    /// Paint at the ray onto the base map of the face it meets, with the
    /// Textures tool's brush and colour (one stroke until `PaintEnd`). A
    /// ray that meets nothing, or a face with no base map, paints nothing.
    Paint { origin: [f32; 3], dir: [f32; 3] },
    PaintEnd,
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
    /// The operation being tried, and why its numbers cannot be done.
    pub trying: Option<(BuildOp, Option<String>)>,
}

/// Why no whole BSP is open.
pub const NOT_OPEN: &str = "the level's geometry is not open: open a level, then its geometry (bsp.whole.open)";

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

impl Desk<'_> {
    /// The whole BSP's open targets, in file order.
    pub(crate) fn whole_targets(&self) -> Vec<Target> {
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
    pub(crate) fn whole_meshes(&self) -> Vec<(Target, Arc<Mesh>)> {
        self.whole_targets()
            .into_iter()
            .filter_map(|t| Some((t, self.modeling.session.mesh(t)?.clone())))
            .collect()
    }

    /// The selected faces' mean normal over the whole BSP (+z with none),
    /// and the selection's centre.
    pub(crate) fn whole_frame(&self) -> ([f32; 3], Option<[f32; 3]>) {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let w = Whole::new(&refs);
        (w.mean_normal(), w.centre())
    }

    /// The surface under a ray over the whole BSP.
    pub(crate) fn whole_hit(&self, ray: &Ray) -> Option<SurfaceHit> {
        let meshes = self.whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        Whole::new(&refs).hit(ray.origin, ray.dir)
    }
}

/// Whether `t` is room `n`: its cluster.
fn is_room(t: Target, n: u32) -> bool {
    t.kind == TargetKind::Cluster && t.index == n
}

impl App {
    /// How many faces the open level's structure has: as it was read, with
    /// what was put in and taken out of its areas since.
    pub(crate) fn structure_faces(&self) -> usize {
        let clusters = self.modeling.session.open_targets().into_iter().filter(|t| t.kind == TargetKind::Cluster);
        clusters.fold(self.session.world().0.len(), |n, t| self.faces_now(t, n))
    }

    /// `read`, a count with the faces `t` was read with in it, with those it
    /// has now in their place.
    pub(crate) fn faces_now(&self, t: Target, read: usize) -> usize {
        let g = &self.modeling.session;
        if g.ops(t).is_empty() {
            return read;
        }
        let faces = |mesh: Option<&Arc<Mesh>>| mesh.map_or(0, |m| m.face_count());
        (read + faces(g.mesh(t))).saturating_sub(faces(g.original(t)))
    }

    pub(super) fn run_whole(&mut self, a: WholeAction) -> Result<(), String> {
        self.sync_modeling();
        match a {
            WholeAction::Open { tag, instances } => self.whole_open(tag, instances),
            WholeAction::Close => {
                self.reads.forget(Kind::Model);
                let ended = self.whole_try_end(false);
                self.whole_paint_end();
                self.bsp.whole = None;
                self.bsp.health = None;
                ended?;
                self.info("left the whole BSP: edited clusters stay open and still save");
                Ok(())
            }
            other => {
                if self.bsp.whole.is_none() {
                    return Err(NOT_OPEN.into());
                }
                // Anything but its next frame keeps what is being tried.
                if !matches!(other, WholeAction::Try { .. } | WholeAction::DragEnd { .. }) {
                    self.whole_try_end(false)?;
                }
                match other {
                    WholeAction::Pick { origin, dir, extend, mode } => self.whole_pick(Ray { origin, dir }, extend, mode),
                    WholeAction::PickPiece { origin, dir, extend } => self.whole_pick_piece(Ray { origin, dir }, extend),
                    WholeAction::Build { op, tools, ray } => {
                        self.whole_build(op, tools, ray.map(|(origin, dir)| Ray { origin, dir }))
                    }
                    WholeAction::Try { op, tools, ray } => {
                        self.whole_try(op, tools, ray.map(|(origin, dir)| Ray { origin, dir }))
                    }
                    WholeAction::Select(s) => self.whole_select(s),
                    WholeAction::Op { ops, merge } => self.whole_op(ops, merge),
                    WholeAction::Shape(s) => {
                        let steps = self.whole_shape_steps(s)?;
                        self.whole_apply(steps, None)
                    }
                    WholeAction::Drag(s) => self.whole_drag(s),
                    WholeAction::SelectDrag(s) => {
                        let steps = self.whole_select_steps(s);
                        self.modeling.session.apply_many(&steps, Some(SELECT_KEY)).map(|_| ()).map_err(|e| e.to_string())
                    }
                    WholeAction::DragEnd { cancel } => self.whole_drag_end(cancel),
                    WholeAction::Key { key, ray } => self.whole_key(key, ray.map(|(origin, dir)| Ray { origin, dir })),
                    WholeAction::Paint { origin, dir } => self.whole_paint(Ray { origin, dir }),
                    WholeAction::PaintEnd => {
                        self.whole_paint_end();
                        Ok(())
                    }
                    WholeAction::Open { .. } | WholeAction::Close => unreachable!("handled above"),
                }
            }
        }
    }

    /// [`WholeAction::Open`].
    fn whole_open(&mut self, tag: Option<TagId>, instances: bool) -> Result<(), String> {
        #[cfg(not(feature = "native"))]
        if self.areas_wait(super::Action::Bsp(super::bsp_edit::BspAction::Whole(WholeAction::Open { tag, instances }))) {
            return Ok(());
        }
        let groups = self.areas.groups_read(&self.session)?;
        let tag = tag
            .or(self.areas.selected.map(|t| t.tag))
            .or_else(|| groups.first().map(|g| g.tag))
            .ok_or("this map has no structure BSP to open")?;
        let group = groups.iter().find(|g| g.tag == tag).ok_or_else(|| format!("{:08x} is not a structure BSP of this map", tag.0))?;
        if group.clusters.iter().chain(&group.instances).all(|r| !r.local) {
            return Err("this BSP belongs to a shared cache and cannot be saved here".into());
        }
        #[cfg(not(feature = "native"))]
        if let Some(why) = self.whole_refusal(tag) {
            return Err(why);
        }
        let want = Want::Structure { rev: self.session.world_rev(), tag, instances };
        let again = super::bsp_edit::BspAction::Whole(WholeAction::Open { tag: Some(tag), instances });
        if self.read_waits(&want, Some(Then::Run(super::Action::Bsp(again)))) {
            return Ok(());
        }
        let read = match self.take_structure(&want) {
            Some(read) => read?,
            #[cfg(feature = "native")]
            None => read_structure(&self.session.source().cloned().ok_or("no map is open")?, tag, instances)?,
            // It was in a moment ago, or this would still wait.
            #[cfg(not(feature = "native"))]
            None => return Err("the level's geometry was not read".into()),
        };
        // One area at a time was the tab's edit mode: leave it, keeping its edits.
        if let Some(open) = self.modeling.session.active {
            self.modeling.session.close(open);
        }
        let keep = self.bsp.keep_collision;
        self.modeling.session.keep_collision(tag, keep);
        let StructureRead { targets, materials } = read;
        #[cfg(feature = "native")]
        let materials = self.with_added(tag, materials)?;
        let opened = self.modeling.session.open_structure_read(targets);
        self.areas.mode = AreaMode::Geometry;
        self.areas.hover = None;
        self.bsp.health = None;
        self.bsp.whole =
            Some(WholeBsp { tag, instances, materials, drag: None, trying: None, painting: None, last_painted: None });
        let faces: usize = self.desk().whole_meshes().iter().map(|(_, m)| m.face_count()).sum();
        self.info(format!("opened the whole BSP: {} areas, {faces} faces", opened.len()));
        Ok(())
    }

    /// `listed`, the materials of structure `tag` as the map has them, and
    /// those faces were given since (`App::add_slot`).
    #[cfg(feature = "native")]
    fn with_added(&self, tag: TagId, mut listed: Vec<WholeMaterial>) -> Result<Vec<WholeMaterial>, String> {
        let added = self.modeling.session.added_materials(tag);
        if added.is_empty() {
            return Ok(listed);
        }
        let mut map = self.session.source().ok_or("no map is open")?.open().map_err(|e| e.to_string())?;
        for element in added {
            let shader = TagId(u32::from_le_bytes([element[0xc], element[0xd], element[0xe], element[0xf]]));
            listed.push(material_at(&mut map, listed.len(), shader));
        }
        Ok(listed)
    }

    /// `steps` as one undo step of the whole BSP, the run before it sealed.
    pub(super) fn whole_apply(&mut self, steps: Steps, merge: Option<u64>) -> Result<(), String> {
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
        let meshes = self.desk().whole_meshes();
        let refs: Vec<_> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        // A part edited on its own can have a different mode from room
        // zero. Use the same mode as the switch, facts and box selection.
        let mode = mode.unwrap_or_else(|| whole_mode(&refs));
        let hit = Whole::new(&refs).hit(ray.origin, ray.dir);
        let mut steps = Steps::new();
        for (t, m) in &meshes {
            let mut ops = Vec::new();
            if m.selection().mode() != mode {
                ops.push(MeshOp::Mode { mode });
            }
            let here = hit.filter(|h| h.target == *t);
            match here {
                Some(h) => {
                    let id = match mode {
                        SelectMode::Face => Some(h.face.0),
                        _ => super::mesh_tool::pick(m, mode, &ray),
                    };
                    if let Some(id) = id {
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
        if let WholeSelect::Room(n) = s
            && !self.desk().whole_targets().into_iter().any(|t| is_room(t, n))
        {
            return Err(format!("the level has no room {n} open"));
        }
        let steps = self.whole_select_steps(s);
        self.whole_apply(steps, None)
    }

    fn whole_select_steps(&self, s: WholeSelect) -> Steps {
        let meshes = self.desk().whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        match s {
            WholeSelect::All => each(&refs, |_| vec![MeshOp::SelectAll]),
            WholeSelect::None => each(&refs, |m| if m.selection().is_empty() { vec![] } else { vec![MeshOp::SelectNone] }),
            WholeSelect::Invert => each(&refs, |_| vec![MeshOp::SelectInvert]),
            WholeSelect::Normal { dir, angle, linked } => whole.select_normal(dir, angle, linked),
            WholeSelect::Linked => whole.select_linked(),
            WholeSelect::Room(n) => {
                let mut steps = Steps::new();
                for (t, m) in &refs {
                    let mut ops = Vec::new();
                    if m.selection().mode() != SelectMode::Face {
                        ops.push(MeshOp::Mode { mode: SelectMode::Face });
                    }
                    if is_room(*t, n) {
                        ops.push(MeshOp::SelectAll);
                    } else if !m.selection().is_empty() {
                        ops.push(MeshOp::SelectNone);
                    }
                    if !ops.is_empty() {
                        steps.push((*t, ops));
                    }
                }
                steps
            }
            WholeSelect::Grow => whole.grow(),
            WholeSelect::Shrink => whole.shrink(),
            WholeSelect::Sphere { centre, radius, how } => whole.select_sphere(centre, radius, how),
            WholeSelect::Screen { camera, aspect, shape, mode, how, facing } => {
                let mode = mode.unwrap_or_else(|| whole_mode(&refs));
                let eye = facing.then(|| camera.eye());
                whole.select_screen(|p| camera.project(p, aspect), &shape, mode, how, eye)
            }
            WholeSelect::Box { lo, hi, mode, how } => {
                let mut steps = Steps::new();
                for (t, m) in &refs {
                    let mode = mode.unwrap_or(m.selection().mode());
                    let mut ops = Vec::new();
                    if m.selection().mode() != mode {
                        ops.push(MeshOp::Mode { mode });
                    }
                    let ids = box_ids(m, mode, lo, hi);
                    if !ids.is_empty() || how == SelectHow::Set {
                        ops.push(MeshOp::Select { ids, how });
                    }
                    if !ops.is_empty() {
                        steps.push((*t, ops));
                    }
                }
                steps
            }
        }
    }

    /// [`WholeAction::Op`].
    pub(super) fn whole_op(&mut self, ops: Vec<MeshOp>, merge: Option<u64>) -> Result<(), String> {
        let meshes = self.desk().whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        // One extrude of faces goes over the seams between areas, where a
        // wall on each side would be left inside.
        if let [MeshOp::ExtrudeFaces { offset }] = ops[..]
            && offset != [0.0; 3]
            && whole.selected_face_count() > 0
        {
            let steps = whole.pull(Pull { distance: math::length(offset), taper: 0.0, axis: Some(offset), alone: false });
            return self.whole_apply(steps, merge);
        }
        let centre = whole.centre();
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
        let steps = self.whole_stitched(steps);
        self.whole_apply(steps, merge)
    }

    /// [`WholeAction::Shape`]'s steps, from the meshes as they are.
    fn whole_shape_steps(&self, shape: WholeShape) -> Result<Steps, String> {
        let meshes = self.desk().whole_meshes();
        let refs: Vec<(Target, &Mesh)> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
        let whole = Whole::new(&refs);
        let needs_selection = !matches!(shape, WholeShape::Dab { .. });
        if needs_selection && whole.selected_points().is_empty() {
            return Err("select something first: the edit works on the selection".into());
        }
        let steps = match shape {
            WholeShape::Soft { translate, rotate, scale, pivot, radius, falloff } => {
                let mut xf = Affine::scale(scale);
                for (axis, angle) in [([1.0, 0.0, 0.0], rotate[0]), ([0.0, 1.0, 0.0], rotate[1]), ([0.0, 0.0, 1.0], rotate[2])] {
                    if angle != 0.0 {
                        xf = compose(&Affine::rotate(axis, angle), &xf);
                    }
                }
                for k in 0..3 {
                    xf.rows[k][3] += translate[k];
                }
                whole.soft_transform(xf.rows, pivot, radius, falloff)
            }
            WholeShape::Transform { matrix, pivot, radius, falloff } => {
                whole.soft_transform(matrix, Some(pivot.unwrap_or([0.0; 3])), radius, falloff)
            }
            WholeShape::Raise { distance, axis, radius, falloff } => whole.raise(distance, axis, radius, falloff),
            WholeShape::Smooth { iterations, factor, radius, falloff } => whole.smooth(iterations, factor, radius, falloff),
            WholeShape::Flatten { radius, falloff } => whole.flatten(radius, falloff),
            WholeShape::Dab { kind, centre, radius, strength, falloff, axis } => {
                whole.dab(kind, centre, radius, strength, falloff, axis)
            }
        };
        if steps.is_empty() && !matches!(shape, WholeShape::Transform { .. }) {
            return Err("the edit moves nothing (a radius of 0 moves the selection alone; is it already there?)".into());
        }
        Ok(steps)
    }

    /// [`WholeAction::Drag`]: the last frame taken back, this one made
    /// from the surface the drag began on, merged into one step whose
    /// level is rebuilt when it ends.
    fn whole_drag(&mut self, shape: WholeShape) -> Result<(), String> {
        self.whole_take_frame_back();
        let steps = self.whole_shape_steps(shape)?;
        if steps.is_empty() {
            return Ok(());
        }
        self.modeling.session.apply_many(&steps, Some(DRAG_KEY)).map_err(|e| e.to_string())?;
        let rev = self.modeling.session.rev();
        if let Some(w) = &mut self.bsp.whole {
            w.drag = Some(rev);
        }
        Ok(())
    }

    /// [`WholeAction::DragEnd`].
    fn whole_drag_end(&mut self, cancel: bool) -> Result<(), String> {
        if let Some(why) = self.desk().whole_trying().map(|t| t.error.clone()) {
            self.whole_try_end(cancel)?;
            return why.filter(|_| !cancel).map_or(Ok(()), Err);
        }
        let rev = self.modeling.session.rev();
        let live = self.bsp.whole.as_mut().and_then(|w| w.drag.take()) == Some(rev);
        if cancel {
            if live {
                self.modeling.session.take_back();
            }
            return Ok(());
        }
        self.modeling.session.seal();
        match self.modeling.session.take_refusal() {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    /// [`WholeAction::Key`]: a key of the Blender keymap on the whole
    /// selection. Selections reach every cluster over the seams; an op
    /// runs on every cluster that has a selection, with one pivot and one
    /// normal for all of them; the ones the Geometry tool has are its
    /// operations, with its numbers.
    fn whole_key(&mut self, key: ToolKey, ray: Option<Ray>) -> Result<(), String> {
        let params = self.modeling.tool.params.clone();
        let centre = self.desk().whole_frame().1;
        let tools = self.bsp.build;
        let ray = ray.map(|r| (r.origin, r.dir));
        let build = |op| Ok::<_, String>(Some(WholeAction::Build { op, tools, ray }));
        let select = |s| Ok::<_, String>(Some(WholeAction::Select(s)));
        let op = |op: MeshOp| Ok::<_, String>(Some(WholeAction::Op { ops: vec![op], merge: None }));
        // A corner, an edge or a face is picked from here on, not a piece.
        if matches!(key, ToolKey::Vert | ToolKey::Edge | ToolKey::Face) {
            self.bsp.build.piece = false;
        }
        let action = match key {
            ToolKey::Move | ToolKey::Rotate | ToolKey::Scale => {
                return Err("G, R and S are drags: start one in the World (bsp.whole.drag)".into());
            }
            ToolKey::Vert => op(MeshOp::Mode { mode: SelectMode::Vert }),
            ToolKey::Edge => op(MeshOp::Mode { mode: SelectMode::Edge }),
            ToolKey::Face => op(MeshOp::Mode { mode: SelectMode::Face }),
            ToolKey::All => select(WholeSelect::All),
            ToolKey::Deselect => select(WholeSelect::None),
            ToolKey::Invert => select(WholeSelect::Invert),
            ToolKey::Linked => select(WholeSelect::Linked),
            ToolKey::More => select(WholeSelect::Grow),
            ToolKey::Less => select(WholeSelect::Shrink),
            ToolKey::Extrude => build(BuildOp::Pull),
            ToolKey::Inset => build(BuildOp::Inset),
            ToolKey::Bevel => build(BuildOp::Bevel),
            ToolKey::LoopCut => build(BuildOp::Cut),
            ToolKey::Subdivide => build(BuildOp::Divide),
            ToolKey::Weld => build(BuildOp::Weld),
            ToolKey::Delete => build(BuildOp::Delete),
            // Two open loops in one area are joined, anything else filled.
            ToolKey::Fill => build(if self.desk().whole_meshes().iter().any(|(_, m)| mesh_tool::bridge_pair(m).is_some()) {
                BuildOp::Bridge
            } else {
                BuildOp::Fill
            }),
            ToolKey::Merge => op(MeshOp::Merge {
                at: match (params.merge_at, centre) {
                    // Every cluster's part goes to the one centre, so the
                    // copies along a seam land together.
                    (MergeAt::Center, Some(c)) => MergeAt::Cursor(c),
                    (other, _) => other,
                },
            }),
            other => {
                // The rest are the single area's ops as they are:
                // dissolve, duplicate, triangulate, quads, flip, normals.
                let meshes = self.desk().whole_meshes();
                let (_, m) = meshes
                    .iter()
                    .find(|(_, m)| !m.selection().is_empty())
                    .ok_or("nothing is selected in the whole BSP")?;
                match mesh_tool::key_ops(other, &params, m, None)? {
                    mesh_tool::Dispatch::Ops(ops) => Ok(Some(WholeAction::Op { ops, merge: None })),
                    mesh_tool::Dispatch::Gizmo(_) => Ok(None),
                }
            }
        }?;
        match action {
            Some(a) => self.run_whole(a),
            None => Ok(()),
        }
    }

    /// [`WholeAction::Paint`]: the texture coordinate under the ray, on
    /// the base map of its face's shader, painted with the Textures tool's
    /// brush as one stroke. A jump to another bitmap, or across a texture
    /// seam (more than four brush widths), starts a new stroke.
    fn whole_paint(&mut self, ray: Ray) -> Result<(), String> {
        let Some(hit) = self.desk().whole_hit(&ray) else {
            return Ok(());
        };
        let w = self.bsp.whole.as_ref().ok_or(NOT_OPEN)?;
        let material = w.materials.iter().find(|m| m.index == hit.material);
        let Some(base) = material.and_then(|m| m.base) else {
            return Err(format!(
                "{}: no base map to paint on",
                material.map_or_else(|| format!("material {}", hit.material), |m| m.name.clone())
            ));
        };
        // A page reads the picture first: the drag goes on once it is in.
        #[cfg(not(feature = "native"))]
        if !self.textures.open.contains_key(&base) {
            self.sync_textures();
            self.sync_tags();
            if self.read_waits(&Want::Bitmap { rev: self.picture_world(), tag: base }, None) {
                return Ok(());
            }
        }
        self.ensure_bitmap(base)?;
        let (width, height) = self
            .textures
            .open
            .get(&base)
            .and_then(|o| o.images.first())
            .map(|i| (i.width as f32, i.height as f32))
            .ok_or("the base map has no image")?;
        // The map tiles: a coordinate past 0..1 wraps.
        let at = [hit.uv[0].rem_euclid(1.0) * width, hit.uv[1].rem_euclid(1.0) * height];
        let jump = (self.textures.brush.size * 4.0).max(8.0);
        let same = self.bsp.whole.as_ref().and_then(|w| w.painting).filter(|(tag, last)| {
            *tag == base && self.textures.stroke == Some(base) && ((at[0] - last[0]).powi(2) + (at[1] - last[1]).powi(2)).sqrt() <= jump
        });
        if same.is_none() {
            self.whole_paint_end();
            self.bitmap_action(BitmapAction::StrokeBegin { tag: base, layer: bitmap_edit::LayerId::new(0, 0, 0) })?;
        }
        self.bitmap_action(BitmapAction::StrokeTo { x: at[0], y: at[1] })?;
        if let Some(w) = &mut self.bsp.whole {
            w.painting = Some((base, at));
            w.last_painted = Some(base);
        }
        Ok(())
    }

    /// [`WholeAction::PaintEnd`]: the stroke kept as one undo step of
    /// the bitmap.
    pub(super) fn whole_paint_end(&mut self) {
        if let Some(w) = &mut self.bsp.whole
            && w.painting.take().is_some()
            && self.textures.stroke.is_some()
        {
            let _ = self.bitmap_action(BitmapAction::StrokeEnd);
        }
    }

    /// How many faces of the whole BSP use each material.
    pub fn whole_material_faces(&self) -> std::collections::BTreeMap<u16, usize> {
        let mut out = std::collections::BTreeMap::new();
        for (_, m) in self.desk().whole_meshes() {
            for f in m.face_ids() {
                *out.entry(m.face_material(f)).or_default() += 1;
            }
        }
        out
    }

    /// The material of the selected faces, when they share one.
    pub fn whole_selected_material(&self) -> Option<u16> {
        let mut found = None;
        for (_, m) in self.desk().whole_meshes() {
            for f in m.selection().faces().filter(|&f| m.is_face(f)) {
                let k = m.face_material(f);
                match found {
                    None => found = Some(k),
                    Some(j) if j != k => return None,
                    _ => {}
                }
            }
        }
        found
    }

    /// The whole BSP's state, when one is open.
    pub fn whole_status(&mut self) -> Option<WholeStatus> {
        self.sync_modeling();
        let w = self.bsp.whole.clone()?;
        let meshes = self.desk().whole_meshes();
        let g = &self.modeling.session;
        let selected_meshes: Vec<&Arc<Mesh>> = meshes.iter().map(|(_, m)| m).filter(|m| !m.selection().is_empty()).collect();
        let first = (!meshes.is_empty()).then(|| whole_mode(&meshes.iter().map(|(t, m)| (*t, &**m)).collect::<Vec<_>>()));
        let collision = meshes
            .iter()
            .map(|(t, _)| g.collision_state(*t))
            // A rebuilt cluster must not mask a pending drag or a stale instance.
            .max_by_key(|c| match c {
                CollisionState::Pending => 3,
                CollisionState::Stale => 2,
                CollisionState::InStep { .. } => 1,
                CollisionState::File => 0,
            })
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
            trying: self.desk().whole_trying().map(|t| (t.op, t.error.clone())),
        };
        let label = self.bsp_name(w.tag);
        Some(WholeStatus { label: geometry_edit::areas::short_name(&label).to_owned(), ..status })
    }
}

/// The select mode of the whole BSP: the first cluster with a selection's,
/// else the first cluster's.
pub fn whole_mode(refs: &[(Target, &Mesh)]) -> SelectMode {
    refs.iter()
        .find(|(_, m)| !m.selection().is_empty())
        .or(refs.first())
        .map_or(SelectMode::Face, |(_, m)| m.selection().mode())
}

/// The structure's materials: element 0x20 bytes at +0xa4, the shader's
/// tag id at +0xc (docs/formats/map/map-format.md), and each shader's base
/// map (`native_render::load::base_map`). A BSP whose list does not read
/// has none (and retexturing and painting say so).
pub(super) fn read_materials<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, tag: TagId) -> Vec<WholeMaterial> {
    let shaders = (|| -> Option<Vec<TagId>> {
        let t = map.tag(tag).ok()?.clone();
        let location = t.location?;
        let bytes = map.read_tag_bytes(tag).ok()?;
        let view = tags::geometry::TagView::new(&bytes, location.address);
        let head = view.at(0, 0xac).ok()?;
        let block = view.block(head, 0xa4, 0x20).ok()?;
        Some(block.into_iter().map(|e| TagId(u32::from_le_bytes([e[0xc], e[0xd], e[0xe], e[0xf]]))).collect())
    })()
    .unwrap_or_default();
    shaders
        .into_iter()
        .enumerate()
        .map(|(i, id)| material_at(map, i, id))
        .collect()
}

/// The material at `index` whose shader is the tag `id`, with the
/// shader's name and base map.
pub(super) fn material_at<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, index: usize, id: TagId) -> WholeMaterial {
    let shader = map.tag(id).ok().filter(|t| t.group.0 == *b"shad").map(|t| (t.id, t.name.clone()));
    let base = shader.as_ref().and_then(|(id, _)| native_render::load::base_map(map, *id));
    let water = shader.is_some() && scenario_edit::scene::shader_bitmaps(map, id)
        .is_ok_and(|(template, _)| scenario_edit::scene::is_water_template(&template));
    WholeMaterial {
        index: index as u16,
        water,
        name: shader
            .as_ref()
            .and_then(|(_, n)| n.clone())
            .map_or_else(|| format!("material {index}"), |n| n),
        shader: shader.map(|(id, _)| id),
        base,
    }
}

/// The elements of `mode`'s kind inside the world box `lo` to `hi`: a
/// vertex inside it, an edge or a face with every vertex inside.
pub fn box_ids(mesh: &Mesh, mode: SelectMode, lo: [f32; 3], hi: [f32; 3]) -> Vec<u32> {
    let inside = |v| {
        let q = mesh.position(v);
        (0..3).all(|k| q[k] >= lo[k].min(hi[k]) && q[k] <= lo[k].max(hi[k]))
    };
    match mode {
        SelectMode::Vert => mesh.vert_ids().filter(|&v| inside(v)).map(|v| v.0).collect(),
        SelectMode::Edge => mesh.edge_ids().filter(|&e| mesh.edge_verts(e).into_iter().all(inside)).map(|e| e.0).collect(),
        SelectMode::Face => mesh.face_ids().filter(|&f| mesh.face_verts(f).into_iter().all(inside)).map(|f| f.0).collect(),
    }
}

/// `ops_of(mesh)` for every cluster, the ones with none left out.
fn each(refs: &[(Target, &Mesh)], ops_of: impl Fn(&Mesh) -> Vec<MeshOp>) -> Steps {
    refs.iter().filter_map(|(t, m)| Some((*t, ops_of(m))).filter(|(_, o)| !o.is_empty())).collect()
}

/// `a` after `b`.
pub fn compose(a: &Affine, b: &Affine) -> Affine {
    let mut rows = [[0.0f32; 4]; 3];
    for i in 0..3 {
        for j in 0..4 {
            rows[i][j] = (0..3).map(|k| a.rows[i][k] * b.rows[k][j]).sum::<f32>() + if j == 3 { a.rows[i][3] } else { 0.0 };
        }
    }
    Affine { rows }
}
