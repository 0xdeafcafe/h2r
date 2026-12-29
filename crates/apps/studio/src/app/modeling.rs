//! The Modeling tool on the app (docs/tools/mesh-edit/modeling.md): the open map's
//! geometry session, its undo, the writes it hands the save, and how far
//! each edit has reached the paired game, whose picture the World is
//! ([`InGame`]; docs/tools/mesh-edit/modeling.md, "In the World").

use super::App;
use super::side_reads::{Kind, Then, Want};
use std::sync::Arc;

#[cfg(feature = "native")]
use geometry_edit::material_list::{self, Taken};
use geometry_edit::mesh_edit::{Brush, Falloff, Mesh, MeshOp, Stroke};
use geometry_edit::{GeometrySession, Target, TargetInfo, TargetKind, WriteClass};
use scenario_edit::geometry::RawFiles;
use scenario_edit::native_view::preview::SectionEdit;
use scenario_edit::{BspPatch, GeometryChanges, GeometryGrown, RawPatch, Session};
use tags::collision::shape_edit::{self, ShapeEdit};
use tags::collision::{PHMO, PhysicsModel, ShapeType};

#[cfg(feature = "native")]
mod in_game;
#[cfg(feature = "native")]
pub(super) mod made;
mod meshes;
mod own;
mod section;

#[cfg(feature = "native")]
pub use in_game::{InGame, in_game};
pub(crate) use own::OwnShape;
use section::section_edit;

/// Why a save with geometry edits is refused while the session switch is
/// off.
pub const UNVERIFIED_REFUSAL: &str = if cfg!(feature = "native") {
    "To save these geometry edits, turn on Allow unverified geometry writes in Tools > Write rules. Only a person can turn it on, and it is off each time ick starts"
} else {
    "To save these geometry edits, turn on Allow unverified geometry writes in Tools > Settings > General. Only a person can turn it on, and it is off each time ick starts"
};

/// The Modeling tool's state.
#[derive(Default)]
pub struct Modeling {
    pub session: GeometrySession,
    /// "Allow unverified geometry writes": off by default, and while off
    /// a save with geometry edits is refused.
    pub allow_unverified: bool,
    /// Bumped on an explicit box edit. Undo and redo also invalidate
    /// the staging and map review caches through the geometry revision.
    pub level_collision_rev: u64,
    /// The sculpt brush's settings (docs/tools/mesh-edit/modeling.md, "Sculpting").
    pub brush: BrushSettings,
    /// Edit mode's tool panel: each op's parameters, the overlays, and
    /// the last op for the redo panel ([`super::mesh_tool`]).
    pub tool: super::mesh_tool::MeshTool,
    /// The map the session is over (`Session::world_rev`).
    pub(super) for_rev: Option<u64>,
    /// The level, the edits and whether its collision was read, when what
    /// they add was last shown ([`App::show_added_collision`]).
    collision_shown: Option<(u64, u64, bool)>,
    /// What is saved of the models made of files ([`own`]).
    own_saved: own::Saved,
    /// The faces made by hand that the map was opened with, once one of its
    /// saves asked ([`made`]).
    #[cfg(feature = "native")]
    made_was: Option<starter_map::made::Made>,
}

#[cfg(not(feature = "native"))]
impl Modeling {
    /// Nothing open and nothing edited, with the switch that lets a save
    /// write it as it is.
    pub(super) fn forget(&mut self) {
        *self = Self { allow_unverified: self.allow_unverified, ..Self::default() };
    }
}

/// The viewport brush's settings: while `on`, a left drag over the target
/// in edit mode is one stroke, applied when the button lifts.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushSettings {
    pub on: bool,
    pub brush: Brush,
    pub radius: f32,
    pub strength: f32,
    pub falloff: Falloff,
    /// Flatten's height; `None` is the stroke's first point's.
    pub height: Option<f32>,
    /// The longest edge a stroke leaves; `None` is a quarter of the radius.
    pub detail: Option<f32>,
}

impl Default for BrushSettings {
    fn default() -> Self {
        BrushSettings {
            on: false,
            brush: Brush::Raise,
            radius: 2.0,
            strength: 0.5,
            falloff: Falloff::Smooth,
            height: None,
            detail: None,
        }
    }
}

impl BrushSettings {
    /// A stroke along `points` with these settings, the brush's up +z.
    pub fn stroke(&self, points: Vec<[f32; 3]>) -> Stroke {
        Stroke {
            brush: self.brush,
            points,
            radius: self.radius,
            strength: self.strength,
            falloff: self.falloff,
            height: self.height,
            axis: None,
            detail: self.detail,
        }
    }
}

/// `ops` on `target` as one undo step of its own: the run before it
/// sealed, then the ops applied. What a key, a panel button and a click
/// in the viewport dispatch.
pub fn step(target: Target, ops: Vec<MeshOp>) -> [ModelAction; 2] {
    [ModelAction::Seal, ModelAction::Apply { target, ops, merge: None }]
}

/// One Modeling command.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelAction {
    /// Open a target in edit mode (reading its section).
    Open(Target),
    /// Leave edit mode on a target; its edits stay.
    Close(Target),
    /// Apply ops to an open target as one undo step, or one merged step
    /// per `merge` key until [`ModelAction::Seal`].
    Apply {
        target: Target,
        ops: Vec<MeshOp>,
        merge: Option<u64>,
    },
    /// Edit how much of an open model section follows each bone, as one
    /// undo step or a merged one
    /// (docs/tools/anim-edit/animation-documents.md, "The rig").
    Rig {
        target: Target,
        edit: geometry_edit::RigEdit,
        merge: Option<u64>,
    },
    /// Replace a collision BSP with the current mesh of a render section.
    CollisionFromRender {
        render: Target,
        target: Target,
        materials: Vec<u16>,
    },
    /// End a merged run (a gizmo drag).
    Seal,
    Undo,
    Redo,
    /// The redo panel: take back the last op and apply `ops` in its
    /// place, one undo step again. Refused once anything else has changed
    /// the session since that op ([`super::mesh_tool::LastOp`]).
    RedoLast { ops: Vec<MeshOp> },
    /// **Use for lower LODs** on a model section: point every lower level
    /// of detail of each permutation that draws it at it (`on`), or leave
    /// them as they were. One undo step, saved as patches of the
    /// permutations' LOD indices
    /// (`geometry_edit::GeometrySession::set_use_for_lower_lods`).
    UseForLowerLods { target: Target, on: bool },
    /// **Use for lower LODs**, auto: open the sections the model
    /// section's lower levels name and fill each with the section
    /// simplified to its ratio of `ratios`, nearest level first; one undo
    /// step (`geometry_edit::GeometrySession::auto_lower_lods`).
    AutoLowerLods { target: Target, ratios: Vec<f32> },
    /// Add a closed box solid inside `[lo, hi]` to structure `structure`'s
    /// level collision, onto the solids added before
    /// (`geometry_edit::level_collision::LevelEdit::add_box`). A paired
    /// game gets it live (`play::collision_sync`); a save writes it.
    AddCollisionBox {
        structure: map::TagId,
        lo: [f32; 3],
        hi: [f32; 3],
        material: u16,
    },
    /// Drop every solid added to `structure`'s level collision: the file's
    /// collision again, in the save and in a paired game.
    ClearCollision { structure: map::TagId },
}

/// The open map's structure targets.
pub(crate) fn structure_targets(session: &Session) -> Result<Vec<TargetInfo>, String> {
    let source = session.source().cloned().ok_or("no level is open")?;
    let mut map = source.open().map_err(|e| e.to_string())?;
    // A wide twin's counts are its `wgeo` render block's, which, like the
    // part tables it is checked against, is in the map's own file.
    let local = source.open().map_err(|e| e.to_string())?;
    let mut raw = RawFiles::new(vec![(map::ResourceFile::Local, local)]);
    Ok(geometry_edit::list(&mut map, &mut raw))
}

impl App {
    fn physics_payload(&self, tag: map::TagId) -> Result<(u32, Vec<u8>), String> {
        let entry = self
            .tags
            .tag(tag)
            .filter(|t| t.group == PHMO)
            .ok_or("select a physics model (phmo) tag in the open scenario")?;
        let bytes = self
            .tags
            .read(tag, entry.address, entry.size)
            .filter(|b| !b.is_empty())
            .ok_or("physics model has no local payload")?;
        Ok((entry.address, bytes))
    }

    pub(crate) fn physics_model(&self, tag: map::TagId) -> Result<PhysicsModel, String> {
        let (base, bytes) = self.physics_payload(tag)?;
        PhysicsModel::decode(&bytes, base).map_err(|e| e.to_string())
    }

    pub(super) fn edit_physics_shape(
        &mut self,
        tag: map::TagId,
        kind: ShapeType,
        index: usize,
        edit: &ShapeEdit,
    ) -> Result<(), String> {
        let (base, bytes) = self.physics_payload(tag)?;
        let words = shape_edit::plan(&bytes, base, kind, index, edit).map_err(|e| e.to_string())?;
        if words.is_empty() {
            return Ok(());
        }
        let writes = words
            .into_iter()
            .map(|(offset, word)| {
                base.checked_add(offset as u32)
                    .map(|at| (at, word))
                    .ok_or("physics shape address overflows")
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.tags.write_words(tag, format!("edit physics {kind:?} {index}"), writes)?;
        self.info("Physics shape updated. Rigid-body bounds and mass properties may be stale.");
        Ok(())
    }

    /// Drop the geometry session when another map (or none) opens.
    pub(crate) fn sync_modeling(&mut self) {
        let rev = Some(self.session.world_rev());
        if self.modeling.for_rev != rev {
            self.modeling.session.clear();
            self.modeling.tool.last = None;
            self.modeling.level_collision_rev += 1;
            self.modeling.for_rev = rev;
            self.modeling.own_saved.clear();
            #[cfg(feature = "native")]
            {
                self.modeling.made_was = None;
            }
            // The tool was open on the level that went. It would say it is
            // open with nothing in it, and never open the next one.
            if self.bsp.whole.is_some() {
                self.whole_paint_end();
                (self.bsp.whole, self.bsp.health) = (None, None);
            }
        }
        // One made of a file is written in that ([`own`]).
        let own = self.own_modes();
        self.modeling.session.set_apart(own);
        // The meshes, the tags and what is placed number their steps
        // together (`app::map_undo`).
        self.modeling.session.share_steps(self.tags.step_clock());
    }

    /// Set (or, with `None`, drop) structure `tag`'s level collision edit.
    pub fn set_level_collision(&mut self, tag: map::TagId, edit: Option<geometry_edit::level_collision::LevelEdit>) {
        self.sync_modeling();
        if self.modeling.session.set_collision_boxes(tag, edit) {
            self.modeling.level_collision_rev += 1;
        }
    }

    fn added_collision_key(&self) -> (u64, u64, bool) {
        (self.session.world_rev(), self.modeling.session.rev(), self.session.collision().is_some())
    }

    /// [`Self::show_added_collision`] between frames: while a worker makes the
    /// level's plan of the collision, a change would have to copy all of it,
    /// so it waits.
    pub(super) fn show_added_collision_in_turn(&mut self) -> bool {
        if !self.session.collision_lent() {
            return self.show_added_collision();
        }
        if self.modeling.collision_shown != Some(self.added_collision_key()) {
            crate::perf::keep_drawing("added collision");
        }
        false
    }

    /// The solids the edits add to the level's collision, among the surfaces
    /// the collision view draws and `collision.at` meets. Says whether they
    /// changed.
    pub(crate) fn show_added_collision(&mut self) -> bool {
        let world = self.session.world_rev();
        let key = self.added_collision_key();
        if self.modeling.collision_shown == Some(key) {
            return false;
        }
        self.modeling.collision_shown = Some(key);
        let Some(level) = self.session.collision() else { return false };
        let boxes = self.modeling.session.collision_boxes().iter().filter(|_| self.modeling.for_rev == Some(world));
        let added = boxes
            .filter_map(|(tag, edit)| Some((level.bsps.iter().position(|bsp| bsp == tag)?, edit)))
            .flat_map(|(bsp, edit)| {
                let file = edit.source.level.bsp.surfaces.len();
                scenario_edit::collision_view::surfaces_of(bsp, &edit.added.level.bsp).into_iter().filter(move |s| s.surface >= file)
            })
            .map(|mut s| {
                s.class = scenario_edit::collision_view::SurfaceClass::CollisionOnly;
                s
            })
            .collect();
        self.session.set_added_collision(added)
    }

    /// The open map's structure targets, and a render model's sections
    /// when `model` names one.
    pub fn modeling_targets(
        &mut self,
        model: Option<map::TagId>,
    ) -> Result<Vec<TargetInfo>, String> {
        let Some(model) = model else {
            return structure_targets(&self.session);
        };
        let meshes = self.level_meshes()?;
        self.disc().read(("model sections", u64::from(model.0)), || {
            let (mut map, mut raw) = meshes.open()?;
            geometry_edit::list_model(&mut map, &mut raw, model).map_err(|e| e.to_string())
        })
    }

    pub(super) fn run_model(&mut self, action: ModelAction) {
        self.sync_modeling();
        if matches!(action, ModelAction::Open(_) | ModelAction::Close(_)) {
            // The mesh picked last is the one opened.
            self.reads.forget(Kind::Model);
        }
        if let ModelAction::Open(t) = &action
            && self.target_waits(*t, super::Action::Model(action.clone()))
        {
            return;
        }
        let r = match action {
            ModelAction::Open(t) => self.open_model_target(t),
            ModelAction::Close(t) => {
                self.modeling.session.close(t);
                Ok(())
            }
            ModelAction::Apply { target, ops, merge } => {
                let done = self
                    .modeling
                    .session
                    .apply(target, &ops, merge)
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                // The redo panel offers a step of its own again.
                if done.is_ok() && merge.is_none() && super::mesh_tool::redoable(&ops) {
                    self.modeling.tool.last = Some(super::mesh_tool::LastOp {
                        target,
                        ops,
                        rev: self.modeling.session.rev(),
                    });
                }
                done
            }
            ModelAction::Rig { target, edit, merge } => self
                .modeling
                .session
                .rig(target, &edit, merge)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            ModelAction::RedoLast { ops } => self.redo_last_op(ops),
            ModelAction::CollisionFromRender { render, target, materials } => self
                .modeling
                .session
                .collision_from_render(render, target, &materials)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            // Sealing a drag on a cluster in step rebuilds its level; a
            // rebuild that is refused takes the drag back and says why.
            ModelAction::Seal => {
                self.modeling.session.seal();
                self.modeling.session.take_refusal().map_or(Ok(()), Err)
            }
            ModelAction::Undo | ModelAction::Redo => {
                let undo = action == ModelAction::Undo;
                let step = if undo { self.modeling.session.step_serial() } else { self.modeling.session.redo_serial() };
                // The pictures that were repainted with it go with it.
                if let Some(why) = step.and_then(|step| self.carried_refusal(step, undo)) {
                    return self.error(why);
                }
                let done = if undo {
                    self.modeling.session.undo()
                } else {
                    self.modeling.session.redo()
                };
                if let Some(step) = step.filter(|_| done) {
                    self.carried_follow(step, undo);
                }
                self.surgery.instance = self.surgery.instance.filter(|&(i, p)| {
                    self.modeling.session.snipped().get(i).is_some_and(|d| p < d.placements.len())
                });
                let msg = match (done, undo) {
                    (true, true) => "undid the geometry edit",
                    (true, false) => "redid the geometry edit",
                    (false, true) => "nothing to undo",
                    (false, false) => "nothing to redo",
                };
                self.info(msg);
                Ok(())
            }
            ModelAction::UseForLowerLods { target, on } => self
                .modeling
                .session
                .set_use_for_lower_lods(target, on)
                .map(|changed| {
                    self.info(match (changed, on) {
                        (true, true) => format!("{}: lower levels of detail use this section", target.id()),
                        (true, false) => format!("{}: lower levels of detail as the file has them", target.id()),
                        (false, _) => format!("{}: no change to the levels of detail", target.id()),
                    })
                })
                .map_err(|e| e.to_string()),
            ModelAction::AutoLowerLods { target, ratios } => self.auto_lower_lods(target, &ratios),
            ModelAction::AddCollisionBox {
                structure,
                lo,
                hi,
                material,
            } => self.add_collision_box(structure, lo, hi, material),
            ModelAction::ClearCollision { structure } => {
                let had = self.modeling.session.collision_boxes().contains_key(&structure);
                self.set_level_collision(structure, None);
                self.info(if had {
                    format!("{:#010x}: level collision as the file holds it", structure.0)
                } else {
                    format!("{:#010x}: no level collision edit to clear", structure.0)
                });
                Ok(())
            }
        };
        if let Err(e) = r {
            self.error(e.to_string());
        }
        self.push_geometry_changes();
    }

    /// [`ModelAction::RedoLast`]: the last op undone and `ops` applied in
    /// its place. When `ops` are refused the last op stands as it was.
    fn redo_last_op(&mut self, ops: Vec<MeshOp>) -> Result<(), String> {
        let session = &mut self.modeling.session;
        let last = self
            .modeling
            .tool
            .last
            .clone()
            .filter(|l| l.rev == session.rev() && session.is_open(l.target))
            .ok_or("the last operation can no longer be changed: the mesh has changed since")?;
        session.seal();
        if !session.undo() {
            return Err("the last operation is not on the undo stack".into());
        }
        let done = session.apply(last.target, &ops, None).map(|_| ()).map_err(|e| e.to_string());
        let ops = match &done {
            Ok(()) => ops,
            Err(_) => {
                session.redo();
                last.ops
            }
        };
        if done.is_ok()
            && let Some(op) = ops.last()
        {
            self.modeling.tool.params.learn(op);
        }
        self.modeling.tool.last = Some(super::mesh_tool::LastOp {
            target: last.target,
            ops,
            rev: self.modeling.session.rev(),
        });
        done
    }

    /// [`ModelAction::AddCollisionBox`]: the structure's edit with the box
    /// added, its level read from the open map the first time.
    fn add_collision_box(&mut self, structure: map::TagId, lo: [f32; 3], hi: [f32; 3], material: u16) -> Result<(), String> {
        let edit = match self.modeling.session.collision_boxes().get(&structure) {
            Some(edit) => edit.add_box(lo, hi, material),
            None => {
                let source = self.session.source().cloned().ok_or("no level is open")?;
                let read = self.disc().read(("level collision", u64::from(structure.0)), || {
                    let mut map = source.open().map_err(|e| e.to_string())?;
                    geometry_edit::level_collision::read(&mut map, structure).map_err(|e| e.to_string())
                });
                #[cfg(not(feature = "native"))]
                if read.as_ref().is_err_and(|why| super::art_reads::is_reading(why)) {
                    self.reads.again(super::Action::Model(ModelAction::AddCollisionBox { structure, lo, hi, material }));
                    return Ok(());
                }
                read?.add_box(lo, hi, material)
            }
        }
        .map_err(|e| e.to_string())?;
        let surfaces = edit.added.level.bsp.surfaces.len();
        let was = edit.source.level.bsp.surfaces.len();
        self.set_level_collision(structure, Some(edit));
        self.info(format!(
            "{:#010x}: added a collision box ({} surfaces, {was} in the file)",
            structure.0, surfaces
        ));
        Ok(())
    }

    /// [`ModelAction::AutoLowerLods`]: the lower sections opened (the
    /// target stays the one in edit mode), then filled.
    fn auto_lower_lods(&mut self, t: Target, ratios: &[f32]) -> Result<(), String> {
        let lower = self.modeling.session.lower_lod_targets(t).map_err(|e| e.to_string())?;
        let all: Vec<Target> = lower.into_iter().chain([t]).collect();
        match self.open_meshes(&all) {
            Ok(unread) => unread.into_iter().next().map_or(Ok(()), Err)?,
            #[cfg(not(feature = "native"))]
            Err(why) if super::art_reads::is_reading(&why) => {
                self.reads.again(super::Action::Model(ModelAction::AutoLowerLods { target: t, ratios: ratios.to_vec() }));
                return Ok(());
            }
            Err(why) => return Err(why),
        }
        self.modeling.session.active = Some(t);
        let made = self.modeling.session.auto_lower_lods(t, ratios).map_err(|e| e.to_string())?;
        let levels: Vec<String> =
            made.iter().map(|l| format!("{} at {} ({} faces)", l.target.id(), l.ratio, l.faces)).collect();
        self.info(format!("{}: lower levels of detail filled: {}", t.id(), levels.join(", ")));
        Ok(())
    }

    /// Whether target `t` is still to be read before it opens: `again` runs
    /// once a worker has read it (`App::read_waits`).
    pub(super) fn target_waits(&mut self, t: Target, again: super::Action) -> bool {
        self.sync_modeling();
        !self.modeling.session.is_open(t)
            && self.read_waits(&Want::Model { rev: self.session.world_rev(), target: t }, Some(Then::Run(again)))
    }

    fn open_model_target(&mut self, t: Target) -> Result<(), String> {
        self.shape_opened(t);
        let read = self.take_model(&Want::Model { rev: self.session.world_rev(), target: t });
        let info = if let Some(read) = read {
            self.modeling.session.open_read(read?)
        } else {
            let (mut map, mut raw) = self.level_meshes()?.open()?;
            self.modeling
                .session
                .open(&mut map, &mut raw, t)
                .map_err(|e| e.to_string())?
        };
        self.info(format!(
            "opened {}: {} vertices, {} faces{}",
            t.id(),
            info.verts,
            info.faces,
            if info.local {
                ""
            } else {
                " (in a file every level shares: a save gives this level its own copy)"
            }
        ));
        // Editing an area is the geometry mode on that area.
        self.bsp_groups();
        self.areas.note_open(t);
        if matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef) {
            self.geometry_in_hand();
        }
        Ok(())
    }

    /// Set "Allow unverified geometry writes", and the save's refusal with
    /// it.
    pub(super) fn set_allow_unverified_geometry(&mut self, allow: bool) {
        self.modeling.allow_unverified = allow;
        self.push_geometry_changes();
    }

    /// Hand the geometry session's writes to the save: tag patches in
    /// the metadata or a BSP region, raw block patches, or why the save
    /// is refused (an edit that cannot be written in place, or the
    /// switch off). An unedited session hands nothing.
    pub(crate) fn push_geometry_changes(&mut self) {
        if !self.session.is_open() {
            return;
        }
        #[cfg_attr(not(feature = "native"), allow(unused_mut))]
        let mut c = self.geometry_changes();
        #[cfg(feature = "native")]
        if c.refusal.is_none() {
            c.refusal = self.relist_refusal();
        }
        let r = self.session.set_geometry_changes(c);
        self.ok_or_log(r);
    }

    /// Why the map's own file cannot take the geometry: the longer list of
    /// materials is written from the map, over changes made to the old one
    /// in the structure's tag. A package keeps those as lines of their own.
    #[cfg(feature = "native")]
    fn relist_refusal(&self) -> Option<String> {
        if !matches!(self.save_target(), super::SaveTarget::File(_) | super::SaveTarget::Package(_)) {
            return None;
        }
        let patches = self.tags.bsp_patches();
        let changed = |tag: map::TagId| {
            let (pair, child) = super::interact::list_at(&self.tags, tag, "materials").ok()?;
            let was = self.tags.read_source(tag, pair, 8)?;
            let (count, at) = (tags::bytes::u32_at(was, 0), tags::bytes::u32_at(was, 4));
            let end = at + count * child.size;
            Some(patches.iter().any(|p| p.address < end && at < p.address + p.bytes.len() as u32))
        };
        let worn = self.modeling.session.worn_materials();
        worn.iter().any(|&(tag, _)| changed(tag) == Some(true)).then(|| {
            "a face wears a shader the level did not list, and the list was changed in the structure's tag as well: save one, then make the other change".to_owned()
        })
    }

    /// Why a save would be refused for the geometry edits now, if it would.
    pub fn geometry_save_refusal(&self) -> Option<String> {
        self.geometry_changes().refusal
    }

    /// What [`Self::push_geometry_changes`] hands the save: the session's
    /// writes and each level collision edit's (patches in place, grown
    /// blocks in the metadata).
    pub(crate) fn geometry_changes(&self) -> GeometryChanges {
        let mut c = self.geometry_edits();
        let g = &self.modeling.session;
        let edited = g.has_changes() || !g.collision_boxes().is_empty();
        if edited && c.refusal.is_none() && !self.modeling.allow_unverified {
            c.refusal = Some(UNVERIFIED_REFUSAL.to_owned());
        }
        c
    }

    /// [`Self::geometry_changes`] whatever the switch says: a copy that is
    /// only drawn and never saved.
    pub(crate) fn geometry_writes(&self) -> GeometryChanges {
        // It goes nowhere, so it needs no mark, which not every map has room for.
        GeometryChanges { from_disc: false, ..self.geometry_edits() }
    }

    /// [`Self::geometry_writes`] with the pieces that were cut free where they
    /// stand: the World's picture, which nothing walks on. Any other copy says
    /// they are no part of the level yet.
    #[cfg(feature = "native")]
    pub(crate) fn geometry_seen(&self) -> GeometryChanges {
        GeometryChanges { from_disc: false, ..self.geometry_edits_of(GeometrySession::changes_seen) }
    }

    fn geometry_edits(&self) -> GeometryChanges {
        self.geometry_edits_of(GeometrySession::changes)
    }

    /// The patches `made` gives of the open meshes, as the changes of a copy.
    fn geometry_edits_of(&self, made: impl Fn(&GeometrySession) -> Result<geometry_edit::Patches, geometry_edit::Error>) -> GeometryChanges {
        let g = &self.modeling.session;
        let mut c = GeometryChanges::default();
        if g.has_changes() {
            match made(g) {
                Ok(p) => {
                    c.from_disc = p.from_disc;
                    c.refusal = p.grown_owned().find_map(|(tag, block)| self.empty_list(tag, block));
                    // A grown section's dependent writes save as ordinary
                    // patches; its block and pointer word as a raw append.
                    let mut tags = p.tags;
                    for a in p.appended {
                        tags.extend(a.writes);
                        c.raw_appends.push(scenario_edit::RawAppend {
                            bytes: a.bytes,
                            align: a.align,
                            pointer_space: a.pointer_space,
                            pointer_address: a.pointer_address,
                        });
                    }
                    for w in tags {
                        match w.space {
                            None => c.patches.push((w.address, w.bytes)),
                            Some(space) => c.bsp_patches.push(BspPatch {
                                space,
                                address: w.address,
                                bytes: w.bytes,
                            }),
                        }
                    }
                    c.grown.extend(p.grown.into_iter().map(|g| GeometryGrown {
                        pair_space: g.pair_space,
                        pair: g.pair,
                        count: g.count,
                        bytes: g.bytes,
                        align: g.align,
                    }));
                    c.raw_patches = p
                        .raw
                        .into_iter()
                        .map(|w| RawPatch {
                            block: w.block,
                            block_size: w.block_size,
                            offset: w.offset,
                            bytes: w.bytes,
                        })
                        .collect();
                }
                Err(e) => c.refusal = Some(e.to_string()),
            }
        }
        for (tag, edit) in g.collision_boxes() {
            // Both rewrite the same level blocks from the map's copy: one
            // would undo the other.
            if g.level_change(*tag).is_some() && c.refusal.is_none() {
                c.refusal = Some(format!(
                    "structure {:08x} has added collision boxes and a sculpted level: save one, then reopen the map for the other",
                    tag.0
                ));
            }
            let w = edit.writes();
            // The level's own collision, compiled again with the box in it.
            c.from_disc = true;
            c.refusal = c.refusal.or_else(|| w.grown.iter().find_map(|block| self.empty_list(*tag, block)));
            for p in w.patches {
                match p.space {
                    None => c.patches.push((p.address, p.bytes)),
                    Some(space) => c.bsp_patches.push(BspPatch {
                        space,
                        address: p.address,
                        bytes: p.bytes,
                    }),
                }
            }
            c.grown.extend(w.grown.into_iter().map(|g| GeometryGrown {
                pair_space: g.pair_space,
                pair: g.pair,
                count: g.count,
                bytes: g.bytes,
                align: g.align,
            }));
        }
        #[cfg(feature = "native")]
        if c.refusal.is_none()
            && let Err(why) = self.list_materials(&mut c)
        {
            c.refusal = Some(why);
        }
        c
    }

    /// Why a list written again with nothing in it stops the save, by its
    /// tag and field: the level takes no such list, and its own refusal can't
    /// say whose it is.
    fn empty_list(&self, tag: map::TagId, block: &geometry_edit::level_collision::GrownBlock) -> Option<String> {
        (block.count == 0 || block.bytes.is_empty()).then(|| {
            let name = super::edit_lines::tag_ref(&self.tags, tag).unwrap_or_else(|| format!("{:#010x}", tag.0));
            format!("the edit leaves the list {} of {name} with nothing in it, which can't be saved: undo it, or keep a part of it", block.name)
        })
    }

    /// Adds to `c` the longer list of each structure whose faces wear a
    /// material it does not list yet (`geometry_edit::material_list`).
    #[cfg(feature = "native")]
    fn list_materials(&self, c: &mut GeometryChanges) -> Result<(), String> {
        let worn = self.modeling.session.worn_materials();
        if worn.is_empty() {
            return Ok(());
        }
        let span = |at: u32, len: usize| at..at.saturating_add(len as u32);
        let mut map = self.session.source().ok_or("no map is open")?.open().map_err(|e| e.to_string())?;
        let ours = c.bsp_patches.iter().map(|p| (Some(p.space), span(p.address, p.bytes.len())));
        let tags = self.tags.bsp_patches().into_iter().map(|p| (Some(p.space), span(p.address, p.bytes.len())));
        let plain = c.patches.iter().map(|(at, bytes)| (None, span(*at, bytes.len())));
        let mut taken = Taken {
            patched: ours.chain(tags).chain(plain).collect(),
            moved: c.grown.iter().map(|g| (g.pair_space, g.pair)).collect(),
        };
        for (tag, added) in worn {
            let w = material_list::lengthen(&mut map, tag, added, &taken).map_err(|e| e.to_string())?;
            for p in w.patches {
                taken.patched.push((p.space, span(p.address, p.bytes.len())));
                match p.space {
                    None => c.patches.push((p.address, p.bytes)),
                    Some(space) => c.bsp_patches.push(BspPatch { space, address: p.address, bytes: p.bytes }),
                }
            }
            for g in w.grown {
                taken.moved.push((g.pair_space, g.pair));
                c.grown.push(GeometryGrown { pair_space: g.pair_space, pair: g.pair, count: g.count, bytes: g.bytes, align: g.align });
            }
        }
        Ok(())
    }

    /// The unsaved shapes of the open map's render models, as a save would
    /// write them, or why it would not; none with no shape edited, or while
    /// the session is over a map no longer shown.
    pub(crate) fn model_shape_changes(&self) -> Option<Result<GeometryChanges, String>> {
        let g = &self.modeling.session;
        let edited = |t: &Target| t.kind == TargetKind::ModeSection && !g.is_apart(*t) && g.class(*t).is_some_and(|c| c != WriteClass::Unchanged);
        if self.browsing().is_some()
            || self.modeling.for_rev != Some(self.session.world_rev())
            || !g.open_targets().iter().any(edited)
        {
            return None;
        }
        let mut changes = self.geometry_writes();
        Some(match changes.refusal.take() {
            Some(why) => Err(why),
            None => Ok(changes),
        })
    }

    /// The meshes of render model `mode`'s open sections, of its `sections`:
    /// none while the session is over a map no longer shown. An edit, undo
    /// or redo gives a section another [`Arc`], so comparing them says
    /// whether the Model tab's picture is stale.
    pub(crate) fn model_section_meshes(&self, mode: map::TagId, sections: usize) -> Vec<(usize, Arc<Mesh>)> {
        if self.browsing().is_some() || self.modeling.for_rev != Some(self.session.world_rev()) {
            return Vec::new();
        }
        (0..sections)
            .filter_map(|i| {
                let t = Target::new(TargetKind::ModeSection, mode, u32::try_from(i).ok()?);
                Some((i, self.modeling.session.mesh(t)?.clone()))
            })
            .collect()
    }

    /// What of `meshes`, open sections of `mode`, is drawn in place of the
    /// saved ones, with the bones their weights name.
    pub(crate) fn section_edits<'a>(
        &self,
        mode: map::TagId,
        meshes: impl IntoIterator<Item = &'a (usize, Arc<Mesh>)>,
    ) -> Vec<SectionEdit> {
        let bones = |i: usize| {
            let t = Target::new(TargetKind::ModeSection, mode, u32::try_from(i).ok()?);
            self.modeling.session.edited_bones(t)
        };
        meshes.into_iter().filter_map(|(i, mesh)| section_edit(*i, mesh, bones(*i))).collect()
    }
}

#[cfg(test)]
mod tests {
    use geometry_edit::mesh_edit::{Corner, Source};

    use super::*;

    #[test]
    fn only_an_edited_section_is_laid_over_the_saved_one() {
        let source = Source {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            corners: vec![Corner::default(); 3],
            triangles: vec![[0, 1, 2]],
            groups: vec![0],
            materials: vec![4],
            ..Source::default()
        };
        let (mut mesh, _) = Mesh::from_triangles(source).expect("a triangle");
        assert_eq!(section_edit(2, &mesh, None), None);
        mesh.apply(&MeshOp::SelectAll).expect("select");
        assert_eq!(section_edit(2, &mesh, None), None, "a selection is not an edit");
        mesh.apply(&MeshOp::Flip).expect("flip");
        let edit = section_edit(2, &mesh, Some(&[3, 8])).expect("edited");
        assert_eq!(edit.node_map.as_deref(), Some(&[3u8, 8][..]), "a stroke can bring it a bone");
        assert_eq!((edit.section, edit.materials.as_slice()), (2, &[4u16][..]));
        assert_ne!(edit.triangles, [[0, 1, 2]]);
    }
}
