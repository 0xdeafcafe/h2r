//! The level editor's BSP tab as commands (docs/apps/studio/bsp-editing.md):
//! the structure's own geometry edited in the World, like Blender's edit
//! mode. A click picks the cluster under the cursor and its face, edge or
//! vertex in one go; selection, move, extrude, delete and merge are the
//! Modeling tool's `MeshOp`s (`app::modeling`, one undo step each); the
//! structure's level collision follows every surface edit
//! (`geometry_edit::GeometrySession::keep_collision`); the faces whose
//! lightmap no longer fits are counted for the rebake note; and Save puts
//! the edits in a package as a `map-patch` item.
//!
//! The window (`ui::screens::world::geometry`, the viewport's pointer) and the agent API
//! (`bsp.mesh.*`, `api/bsp_mesh.rs`) both go through [`BspAction`].

#[cfg(feature = "native")]
use std::io::Cursor;

use geometry_edit::mesh_edit::coplanar::{self, Coplanar};
use geometry_edit::mesh_edit::{MeshOp, SelectHow, SelectMode};
use geometry_edit::{CollisionState, Target, TargetKind};
#[cfg(feature = "native")]
use scenario_edit::GeometryChanges;
use scenario_edit::geometry::Ray;
#[cfg(feature = "native")]
use scenario_edit::save::MapSource;

use super::modeling::ModelAction;
use super::App;
use super::tag_doc::{TagAction, TagWrite};

pub(crate) mod properties;
#[cfg(feature = "native")]
use super::{SaveTarget, package_doc};

/// The BSP tab's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct BspEdit {
    /// Keep collision in step: every surface edit rebuilds the level
    /// collision. On by default.
    pub keep_collision: bool,
    /// How close a face must be to the picked one's plane for Select
    /// coplanar.
    pub coplanar: Coplanar,
    /// The whole BSP that is open, when one is (`app::bsp_whole`).
    pub whole: Option<super::bsp_whole::WholeBsp>,
    /// Its tools' settings: proportional editing, the selection tool, paint.
    pub whole_tools: super::bsp_whole::WholeTools,
    /// The Geometry tool's operations and their numbers (`app::bsp_build`).
    pub build: super::bsp_build::BuildTools,
    /// Whether the game takes the whole BSP, as last worked out.
    pub(super) health: Option<super::bsp_build::HealthNow>,
    /// A failed rebuild belongs to one map, geometry revision and BSP.
    rebuild_error: Option<(u64, u64, map::TagId, String)>,
}

impl Default for BspEdit {
    fn default() -> Self {
        BspEdit {
            keep_collision: true,
            coplanar: Coplanar::default(),
            whole: None,
            whole_tools: Default::default(),
            build: Default::default(),
            health: None,
            rebuild_error: None,
        }
    }
}

/// One BSP tab command.
#[derive(Clone, Debug, PartialEq)]
pub enum BspAction {
    /// A click in the World at a ray: the element of the select mode under
    /// it, on the open cluster or, nearer, on the cluster it hits, which
    /// is opened for editing. `mode` is the select mode to pick in (by
    /// default the open area's, else faces). `extend` toggles it in the
    /// selection; a click on nothing clears the selection (with `extend`,
    /// does nothing).
    Pick { origin: [f32; 3], dir: [f32; 3], extend: bool, mode: Option<SelectMode> },
    /// Open an area for editing, its structure in step as the tab has it.
    Open(Target),
    /// The selected faces grown to the faces joined to them in their
    /// planes.
    SelectCoplanar,
    /// Keep collision in step (the open area's structure, and every area
    /// the tab opens after).
    KeepCollision(bool),
    /// Retry the current structure's stale collision without another mesh edit.
    RebuildCollision(map::TagId),
    /// Put the edits in `package` (the edit target by default).
    Save { package: Option<String> },
    /// Draw the level's collision over the render mesh, alone, or not at
    /// all (`App::set_collision_view`).
    CollisionView(super::geometry_kind::CollisionView),
    /// A command on the whole BSP as one mesh (`app::bsp_whole`).
    Whole(super::bsp_whole::WholeAction),
    /// The whole BSP's tool settings (proportional editing, the
    /// selection tool, paint), as they are to be.
    WholeTools(super::bsp_whole::WholeTools),
    /// The Geometry tool's numbers, as they are to be: tried again at once
    /// while an operation is being tried.
    BuildTools(super::bsp_build::BuildTools),
    /// Change one of the level's room or surface palette indices.
    Property(TagWrite),
    /// BSP surgery (`app::bsp_surgery`, docs/apps/studio/bsp-surgery.md).
    Surgery(super::bsp_surgery::SurgeryAction),
}

/// Where the open area stands, for the tab and `bsp.mesh.state`.
#[derive(Clone, Debug, PartialEq)]
pub struct BspStatus {
    pub target: Target,
    pub label: String,
    pub local: bool,
    pub mode: SelectMode,
    pub selected: usize,
    pub verts: usize,
    pub faces: usize,
    /// MeshOps applied since the area was opened.
    pub ops: usize,
    pub collision: CollisionState,
    pub keep_collision: bool,
    /// Faces whose lightmap no longer fits: the level needs a rebake.
    pub lightmap_stale: usize,
    /// The write class's name (`unchanged`, `in_place`, `grown_raw`).
    pub class: &'static str,
    /// Why a save would be refused now, if it would.
    pub save_refusal: Option<String>,
}

impl BspStatus {
    /// The open area's geometry kind: visual, or both while its edits
    /// rebuild the level's collision.
    pub fn geometry(&self) -> super::geometry_kind::GeometryKind {
        super::geometry_kind::kind_of(self.target.kind, self.keep_collision)
    }
}

/// What [`App::save_bsp`] wrote.
#[cfg(feature = "native")]
#[derive(Clone, Debug, PartialEq)]
pub struct BspSaved {
    /// The package the patch is in, or the map file or map package the
    /// map saved to.
    pub to: String,
    /// The patch's path in the package; `None` when the map saved itself.
    pub patch: Option<String>,
    pub bytes: usize,
}

/// Why a save of no edits is refused.
pub const NOTHING_TO_SAVE: &str = "no level geometry edits to save";

/// The selection mode's name, as the agent API spells it.
pub fn mode_name(m: SelectMode) -> &'static str {
    match m {
        SelectMode::Vert => "vert",
        SelectMode::Edge => "edge",
        SelectMode::Face => "face",
    }
}

/// A refusal as a person reads it: without the area's own number in front
/// (`cluster:e38c0218:0: `), which is for the agent API.
fn in_words(why: &str) -> String {
    let said = why.split_once(": ").filter(|(area, _)| Target::parse(area).is_some()).map_or(why, |(_, said)| said);
    super::mood::capital(said)
}

impl App {
    pub(super) fn run_bsp(&mut self, a: BspAction) {
        let r = match a {
            BspAction::Whole(a) => self.run_whole(a),
            BspAction::Property(write) => {
                self.sync_tags();
                let before = self.tags.newest_step();
                self.run_map_tag(TagAction::Write(write));
                if self.tags.newest_step() != before {
                    self.modeling.session.discard_redo();
                }
                Ok(())
            }
            BspAction::WholeTools(t) => {
                self.bsp.whole_tools = t;
                Ok(())
            }
            BspAction::BuildTools(tools) => match self.desk().whole_trying().map(|t| t.op) {
                Some(op) => self.whole_try(op, tools, None),
                None => {
                    self.bsp.build = tools;
                    Ok(())
                }
            },
            // With the whole BSP open a click reaches every cluster.
            BspAction::Pick { origin, dir, extend, mode } if self.bsp.whole.is_some() => {
                self.run_whole(super::bsp_whole::WholeAction::Pick { origin, dir, extend, mode })
            }
            BspAction::Pick { origin, dir, extend, mode } => self.bsp_pick(Ray { origin, dir }, extend, mode),
            BspAction::Open(t) if self.target_waits(t, super::Action::Bsp(BspAction::Open(t))) => return,
            BspAction::Open(t) => {
                self.bsp.whole = None;
                self.bsp_open(t)
            }
            BspAction::SelectCoplanar => self.bsp_select_coplanar(),
            BspAction::KeepCollision(on) => {
                self.bsp.keep_collision = on;
                if let Some(t) = self.modeling.session.active {
                    self.modeling.session.keep_collision(t.tag, on);
                }
                if let Some(w) = &self.bsp.whole {
                    self.modeling.session.keep_collision(w.tag, on);
                }
                self.info(if on {
                    "level collision follows every edit of the structure"
                } else {
                    "Automatic rebuilds off. Sculpted or rebuilt levels still follow surface edits."
                });
                Ok(())
            }
            BspAction::RebuildCollision(tag) => self.bsp_rebuild_collision(tag),
            BspAction::CollisionView(view) => {
                self.set_collision_view(view);
                Ok(())
            }
            BspAction::Surgery(a) => self.run_surgery(a),
            // A map with a home of its own saves whole, on the worker: the
            // save says what it wrote once it has.
            #[cfg(feature = "native")]
            BspAction::Save { package: None }
                if self.aside()
                    && self.bsp_save_refusal().is_none()
                    && matches!(self.save_target(), SaveTarget::File(_) | SaveTarget::Package(_)) =>
            {
                self.run(super::Action::Save);
                Ok(())
            }
            #[cfg(feature = "native")]
            BspAction::Save { package } => self.save_bsp(package.as_deref()).map(|saved| {
                let line = match &saved.patch {
                    Some(p) => format!("saved the level geometry in {}: {p} ({} bytes)", saved.to, saved.bytes),
                    None => format!("saved the map with its level geometry: {}", saved.to),
                };
                self.info(line);
            }),
            #[cfg(not(feature = "native"))]
            BspAction::Save { .. } => self.save_bsp(),
        };
        if let Err(e) = r {
            self.error(in_words(&e));
        }
        self.push_geometry_changes();
    }

    /// The open area and whole-BSP tools rebuild the same structure.
    pub(crate) fn bsp_rebuild_tag(&self) -> Result<map::TagId, &'static str> {
        const INSTANCE: &str = "Instance collision cannot be rebuilt. Edit the surrounding cluster instead.";
        let g = &self.modeling.session;
        let tag = if let Some(w) = &self.bsp.whole {
            if w.drag == Some(g.rev()) {
                return Err("Finish the current drag before rebuilding collision");
            }
            if w.instances && self.desk().whole_targets().iter().any(|t| {
                t.kind == TargetKind::InstanceDef && g.collision_state(*t) == CollisionState::Stale
            }) {
                return Err(INSTANCE);
            }
            w.tag
        } else {
            let t = g.active.ok_or("Open a cluster or a whole BSP first")?;
            if t.kind == TargetKind::InstanceDef {
                return Err(INSTANCE);
            }
            if g.collision_state(t) == CollisionState::Pending {
                return Err("Finish the current drag before rebuilding collision");
            }
            if t.kind != TargetKind::Cluster || g.collision_state(t) != CollisionState::Stale {
                return Err("Open a cluster with stale collision first");
            }
            t.tag
        };
        g.collision_rebuild_target(tag)?;
        Ok(tag)
    }

    fn bsp_rebuild_collision(&mut self, tag: map::TagId) -> Result<(), String> {
        self.sync_modeling();
        if self.bsp_rebuild_tag()? != tag {
            return Err("The open BSP changed. Check the current geometry and retry.".into());
        }
        match self.modeling.session.rebuild_collision(tag) {
            Ok(()) => {
                self.bsp.rebuild_error = None;
                self.info("Rebuilt collision, portals and pathfinding for the edited clusters");
                Ok(())
            }
            Err(reason) => {
                let message = format!("Collision unchanged. {reason}. Check the edited surface and retry.");
                self.bsp.rebuild_error = Some((
                    self.session.world_rev(), self.modeling.session.rev(), tag, message.clone(),
                ));
                Err(message)
            }
        }
    }

    pub(crate) fn bsp_rebuild_error(&self, tag: map::TagId) -> Option<&str> {
        let (world, rev, bsp, message) = self.bsp.rebuild_error.as_ref()?;
        (*world == self.session.world_rev() && *rev == self.modeling.session.rev() && *bsp == tag)
            .then_some(message.as_str())
    }

    /// Open `t` for editing as the BSP tab does: the geometry mode on it,
    /// the area it was on left, its structure in step as the tab has it.
    /// The camera stays where it is.
    fn bsp_open(&mut self, t: Target) -> Result<(), String> {
        if !matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef) {
            return Err(format!("{} is not a cluster or instanced geometry", t.id()));
        }
        self.sync_modeling();
        let keep = self.bsp.keep_collision;
        if let Some(open) = self.modeling.session.active.filter(|o| *o != t) {
            self.modeling.session.close(open);
        }
        self.modeling.session.keep_collision(t.tag, keep);
        self.areas.sync(&self.session);
        self.geometry_in_hand();
        self.areas.selected = Some(t);
        self.areas.hover = None;
        self.run_model(ModelAction::Open(t));
        if !self.modeling.session.is_open(t) {
            return Err(format!("{} did not open", t.id()));
        }
        Ok(())
    }

    /// [`BspAction::Pick`]: what the ray meets first, the open mesh or
    /// another cluster (opened, in the mode the tab was in), selected.
    fn bsp_pick(&mut self, ray: Ray, extend: bool, mode: Option<SelectMode>) -> Result<(), String> {
        #[cfg(not(feature = "native"))]
        if self.areas_wait(super::Action::Bsp(BspAction::Pick { origin: ray.origin, dir: ray.dir, extend, mode })) {
            return Ok(());
        }
        self.sync_modeling();
        self.reads.forget(super::side_reads::Kind::Model);
        let open = self.modeling.session.active.filter(|t| self.modeling.session.mesh(*t).is_some());
        let on_open = open.and_then(|t| self.modeling.session.mesh(t)?.raycast(ray.origin, ray.dir));
        let area = self.areas.hover_at(&self.session, ray.origin, ray.dir);
        self.areas.hover = None;
        let mode = mode.unwrap_or_else(|| {
            open.and_then(|t| self.modeling.session.mesh(t))
                .map_or(SelectMode::Face, |m| m.selection().mode())
        });
        let target = match (open, on_open, area) {
            // The open mesh as edited comes first where it is as near.
            (Some(t), Some((d, _)), Some((other, e))) if other != t && e + 1e-3 < d => other,
            (Some(t), Some(_), _) => t,
            (_, _, Some((other, _))) => other,
            (Some(t), None, None) => {
                if !extend {
                    self.bsp_apply(t, vec![MeshOp::SelectNone])?;
                }
                return Ok(());
            }
            (None, _, None) => return Err("no level geometry under the pointer".into()),
        };
        if open != Some(target) {
            // The same pick again, once the cluster it hit is read.
            let again = BspAction::Pick { origin: ray.origin, dir: ray.dir, extend, mode: Some(mode) };
            if self.target_waits(target, super::Action::Bsp(again)) {
                return Ok(());
            }
            self.bsp_open(target)?;
        }
        let mesh = self.modeling.session.mesh(target).ok_or("the area did not open")?;
        let mut ops = Vec::new();
        if mesh.selection().mode() != mode {
            ops.push(MeshOp::Mode { mode });
        }
        let picked = super::mesh_tool::pick(mesh, mode, &ray);
        match (picked, extend) {
            (Some(id), _) => ops.push(MeshOp::Select {
                ids: vec![id],
                how: if extend { SelectHow::Toggle } else { SelectHow::Set },
            }),
            (None, false) => ops.push(MeshOp::SelectNone),
            (None, true) => {}
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.bsp_apply(target, ops)
    }

    /// `ops` on `t` as one undo step of its own.
    fn bsp_apply(&mut self, t: Target, ops: Vec<MeshOp>) -> Result<(), String> {
        self.modeling.session.seal();
        if let Some(why) = self.modeling.session.take_refusal() {
            return Err(why);
        }
        self.modeling.session.apply(t, &ops, None).map(|_| ()).map_err(|e| e.to_string())
    }

    /// [`BspAction::SelectCoplanar`].
    fn bsp_select_coplanar(&mut self) -> Result<(), String> {
        let t = self.modeling.session.active.ok_or("open an area of the level first")?;
        let mesh = self.modeling.session.mesh(t).ok_or("open an area of the level first")?;
        let seeds: Vec<_> = mesh.selection().faces().filter(|&f| mesh.is_face(f)).collect();
        if seeds.is_empty() {
            return Err("select a face first: Select coplanar grows it to its plane".into());
        }
        let faces = coplanar::coplanar_faces(mesh, &seeds, self.bsp.coplanar);
        let mut ops = Vec::new();
        if mesh.selection().mode() != SelectMode::Face {
            ops.push(MeshOp::Mode { mode: SelectMode::Face });
        }
        ops.push(MeshOp::Select { ids: faces.iter().map(|f| f.0).collect(), how: SelectHow::Add });
        self.bsp_apply(t, ops)
    }

    /// The open area's state, when an area of the level is open. The
    /// tab's Keep collision in step holds for it, however it was opened
    /// (the area picker, the Modeling section).
    pub fn bsp_status(&mut self) -> Option<BspStatus> {
        self.sync_modeling();
        let t = self.modeling.session.active.filter(|t| matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef))?;
        if self.modeling.session.keeps_collision(t.tag) != self.bsp.keep_collision {
            self.modeling.session.keep_collision(t.tag, self.bsp.keep_collision);
        }
        let g = &self.modeling.session;
        let mesh = g.mesh(t)?;
        let check = g.check(Some(t)).into_iter().next()?;
        let selection = mesh.selection();
        let status = BspStatus {
            target: t,
            label: String::new(),
            local: true,
            mode: selection.mode(),
            selected: selection.len(),
            verts: mesh.vert_count(),
            faces: mesh.face_count(),
            ops: check.ops,
            collision: g.collision_state(t),
            keep_collision: g.keeps_collision(t.tag),
            lightmap_stale: g.lightmap_stale_faces(t).len(),
            class: check.class.name(),
            save_refusal: self.bsp_save_refusal(),
        };
        let label = self.area_chip(t);
        let local = self
            .bsp_groups()
            .iter()
            .flat_map(|g| g.clusters.iter().chain(&g.instances))
            .find(|r| r.target == t)
            .is_none_or(|r| r.local);
        Some(BspStatus { label, local, ..status })
    }

    /// Why [`Self::save_bsp`] would be refused now, if it would.
    pub fn bsp_save_refusal(&self) -> Option<String> {
        let g = &self.modeling.session;
        if !g.has_changes() && self.modeling.session.collision_boxes().is_empty() {
            return Some(NOTHING_TO_SAVE.into());
        }
        // A save sets the placed pieces into the level first: whether it
        // can, and whether it may write geometry at all.
        if g.placed_pieces() > 0 {
            return g.settle_refusal().or_else(|| (!self.modeling.allow_unverified).then(|| super::modeling::UNVERIFIED_REFUSAL.into()));
        }
        self.geometry_changes().refusal
    }

    /// What a save does first: why it cannot be, and the placed pieces set
    /// into the level. One the format cannot hold leaves them as they were.
    pub(super) fn bsp_save_ready(&mut self) -> Result<(), String> {
        self.sync_modeling();
        if !self.session.is_open() {
            return Err("no level is open".into());
        }
        if let Some(why) = self.bsp_save_refusal() {
            return Err(why);
        }
        if self.settle_pieces()? > 0
            && let Some(why) = self.bsp_save_refusal()
        {
            self.modeling.session.take_back();
            self.push_geometry_changes();
            return Err(why);
        }
        Ok(())
    }

    /// Save the level geometry edits. A map with a home of its own (a file
    /// saved before, a map package) saves whole, edits and all. Otherwise
    /// the edits go in `package` (the edit target, else `scratch`) as a
    /// `map-patch` item: the patch from the disc map to the map with the
    /// geometry edits and no others (those are the package's edit lines).
    #[cfg(feature = "native")]
    pub fn save_bsp(&mut self, package: Option<&str>) -> Result<BspSaved, String> {
        self.bsp_save_ready()?;
        match self.save_target() {
            SaveTarget::File(path) if package.is_none() => {
                self.inline(|app| app.run(super::Action::Save));
                let bytes = std::fs::metadata(&path).map_or(0, |m| m.len() as usize);
                Ok(BspSaved { to: path.display().to_string(), patch: None, bytes })
            }
            SaveTarget::Package(dir) if package.is_none() => {
                self.inline(|app| app.run(super::Action::Save));
                Ok(BspSaved { to: dir.display().to_string(), patch: None, bytes: 0 })
            }
            SaveTarget::File(_) | SaveTarget::Package(_) => Err(
                "this level saves to its own file or map package: save it there (leave out the package)".into(),
            ),
            SaveTarget::Nothing => Err("no level is open".into()),
            SaveTarget::EditTarget(_) => self.save_bsp_patch(package),
        }
    }

    /// [`Self::save_bsp`] into a package as a `map-patch` item.
    #[cfg(feature = "native")]
    fn save_bsp_patch(&mut self, package: Option<&str>) -> Result<BspSaved, String> {
        let source = self.session.source().cloned().ok_or("no level is open")?;
        // One with a package's geometry laid over it is still the disc's.
        if (source.bytes.is_some() && self.laid_geometry().is_none()) || self.session.is_derived() {
            return Err("the open level is a package's map, not the disc's: save it with its package".into());
        }
        let map = self.session.map_name().ok_or("no level is open")?.to_owned();
        let changes = self.geometry_changes();
        let base = source.read_base().map_err(|e| format!("the disc map does not read: {e}"))?;
        let title = format!("{map} level geometry");
        let patch = self.geometry_patch(&source, &base, &changes, |c| geometry_map(&source, &c), |edited| content::patch::diff(&base, edited, &title).bytes)?;
        let pkg = self.patch_package(package);
        let data = self.data_root();
        if pkg == super::patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let put = package_doc::put_map_patch(&data, &pkg, &map, content_hash::Sha256::of(&base), &patch.bytes)
        .map_err(|e| e.to_string())?;
        self.packages_changed();
        if let Some(why) = &patch.marked {
            self.info(format!("{pkg} is built from your disc and stays on your devices: {why}"));
        }
        // The map's other edits are the package's edit lines.
        self.sync_edit_lines();
        Ok(BspSaved { to: pkg, patch: Some(put.patch), bytes: patch.bytes.len() })
    }
}

/// The open map with `c`'s writes and no others, in the order
/// `scenario_edit::save::write_patched` writes them: patches, region and
/// raw patches, appended raw blocks with their pointer words, the disc's
/// mark where they need it, grown blocks with their pairs.
#[cfg(feature = "native")]
pub fn geometry_map(source: &MapSource, c: &GeometryChanges) -> Result<Vec<u8>, String> {
    if !c.moved.is_empty() {
        return Err("a texture edit moved a tag: save the textures with the map first".into());
    }
    let fail = |e: map::Error| format!("writing the geometry: {e}");
    let mut map = source.open().map_err(|e| format!("the map does not read: {e}"))?;
    let mut e = map.edit();
    for (address, bytes) in &c.patches {
        e.patch_metadata(*address, bytes).map_err(fail)?;
    }
    for p in &c.bsp_patches {
        e.patch_bsp(p.space, p.address, &p.bytes).map_err(fail)?;
    }
    for p in &c.raw_patches {
        e.patch_raw(p.block, p.block_size, p.offset, &p.bytes).map_err(fail)?;
    }
    for a in &c.raw_appends {
        let word = e.append_raw(&a.bytes, a.align).map_err(fail)?.encode().to_le_bytes();
        match a.pointer_space {
            None => e.patch_metadata(a.pointer_address, &word),
            Some(space) => e.patch_bsp(space, a.pointer_address, &word),
        }
        .map_err(fail)?;
    }
    if c.from_disc {
        e.append_raw(&content::disc_mark::MARK, 16).map_err(fail)?;
    }
    for g in &c.grown {
        let at = e.append_metadata(&g.bytes, g.align).map_err(fail)?;
        let mut pair = g.count.to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        match g.pair_space {
            None => e.patch_metadata(g.pair, &pair),
            Some(space) => e.patch_bsp(space, g.pair, &pair),
        }
        .map_err(fail)?;
    }
    let mut out = Cursor::new(Vec::new());
    e.write_to(&mut out).map_err(fail)?;
    Ok(out.into_inner())
}

#[cfg(test)]
#[path = "bsp_edit_tests.rs"]
mod tests;
