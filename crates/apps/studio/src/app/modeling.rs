//! The Modeling tool on the app (docs/tools/mesh-edit/modeling.md): the open map's
//! geometry session, its undo, the writes it hands the save, and how far
//! each edit has reached the paired game, whose picture the World is
//! ([`InGame`]; docs/tools/mesh-edit/modeling.md, "In the World").

use super::App;
use super::side_reads::{Kind, Then, Want};
use std::sync::Arc;

use geometry_edit::mesh_edit::{Brush, Falloff, Mesh, MeshOp, Stroke};
use geometry_edit::{GeometrySession, Target, TargetInfo, TargetKind, WriteClass};
use scenario_edit::geometry::RawFiles;
use scenario_edit::native_view::preview::SectionEdit;
use scenario_edit::{BspPatch, GeometryChanges, GeometryGrown, RawPatch, Session};
use serde_json::Value;
use tags::collision::shape_edit::{self, ShapeEdit};
use tags::collision::{PHMO, PhysicsModel, ShapeType};

/// Why a save with geometry edits is refused while the session switch is
/// off.
pub const UNVERIFIED_REFUSAL: &str =
    "geometry writes are unverified: turn on Edit > Allow unverified geometry writes to save them";

/// What the Model tab draws of section `section`'s open `mesh`: `None`
/// when it is still what was imported.
pub(crate) fn section_edit(section: usize, mesh: &Mesh) -> Option<SectionEdit> {
    let e = mesh.export();
    let unedited = mesh.source().is_some_and(|s| {
        e.positions.len() == s.positions.len()
            && e.triangles == s.triangles
            && e.materials == s.materials
            && e.corners.iter().all(|c| c.dirty == 0)
    });
    (!unedited).then(|| SectionEdit {
        section,
        uvs: e.corners.iter().map(|c| c.uv).collect(),
        normals: e.corners.iter().map(|c| c.normal).collect(),
        skins: e.skins.iter().map(|s| s.map(|s| (s.nodes, s.weights))).collect(),
        positions: e.positions,
        triangles: e.triangles,
        groups: e.groups,
        materials: e.materials,
    })
}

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
    for_rev: Option<u64>,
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
    let source = session.source().cloned().ok_or("no scenario is open")?;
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
        }
    }

    /// Set (or, with `None`, drop) structure `tag`'s level collision edit.
    pub fn set_level_collision(&mut self, tag: map::TagId, edit: Option<geometry_edit::level_collision::LevelEdit>) {
        self.sync_modeling();
        if self.modeling.session.set_collision_boxes(tag, edit) {
            self.modeling.level_collision_rev += 1;
        }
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
        let source = self.session.source().cloned().ok_or("no scenario is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
        geometry_edit::list_model(&mut map, &mut raw, model).map_err(|e| e.to_string())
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
                let done = if undo {
                    self.modeling.session.undo()
                } else {
                    self.modeling.session.redo()
                };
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
            self.error(format!("modeling: {e}"));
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
                let source = self.session.source().cloned().ok_or("no scenario is open")?;
                let mut map = source.open().map_err(|e| e.to_string())?;
                geometry_edit::level_collision::read(&mut map, structure).and_then(|s| s.add_box(lo, hi, material))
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
        let source = self.session.source().cloned().ok_or("no scenario is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
        for &x in &lower {
            self.modeling.session.open(&mut map, &mut raw, x).map_err(|e| e.to_string())?;
        }
        self.modeling.session.open(&mut map, &mut raw, t).map_err(|e| e.to_string())?;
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
        let source = self.session.source().cloned().ok_or("no scenario is open")?;
        let read = self.take_model(&Want::Model { rev: self.session.world_rev(), target: t });
        let info = if let Some(read) = read {
            self.modeling.session.open_read(read?)
        } else {
            let mut map = source.open().map_err(|e| e.to_string())?;
            let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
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
                " (in a shared cache: read only)"
            }
        ));
        // Editing an area is the geometry mode on that area.
        self.bsp_groups();
        self.areas.note_open(t);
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
        let c = self.geometry_changes();
        let r = self.session.set_geometry_changes(c);
        self.ok_or_log(r);
    }

    /// Why a save would be refused for the geometry edits now, if it would.
    pub fn geometry_save_refusal(&self) -> Option<String> {
        self.geometry_changes().refusal
    }

    /// What [`Self::push_geometry_changes`] hands the save: the session's
    /// writes and each level collision edit's (patches in place, grown
    /// blocks in the metadata).
    pub(crate) fn geometry_changes(&self) -> GeometryChanges {
        let mut c = self.geometry_writes();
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
        let g = &self.modeling.session;
        let mut c = GeometryChanges::default();
        if g.has_changes() {
            match g.changes() {
                Ok(p) => {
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
        c
    }

    /// The unsaved shapes of the open map's render models, as a save would
    /// write them, or why it would not; none with no shape edited, or while
    /// the session is over a map no longer shown.
    pub(crate) fn model_shape_changes(&self) -> Option<Result<GeometryChanges, String>> {
        let g = &self.modeling.session;
        let edited = |t: &Target| t.kind == TargetKind::ModeSection && g.class(*t).is_some_and(|c| c != WriteClass::Unchanged);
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

    /// How far open target `t`'s edit has reached the paired game: `None` while
    /// it is not open, has no edit and nothing of it waits in Pending, or
    /// the session is still over a map no longer open.
    pub fn modeling_in_game(&self, t: Target) -> Option<InGame> {
        if self.modeling.for_rev != Some(self.session.world_rev()) {
            return None;
        }
        let class = self.modeling.session.class(t)?;
        in_game(t, class, self.play_edits_blocked().as_deref(), self.pairing.pending.as_slice())
    }

    /// The furthest-behind [`Self::modeling_in_game`] of the whole BSP's
    /// own targets (`Desk::whole_targets`): its strip's one line. Other
    /// open targets (a model section, a `coll` BSP, another structure) are
    /// not the whole BSP's.
    pub fn geometry_in_game(&self) -> Option<InGame> {
        self.desk().whole_targets()
            .into_iter()
            .filter_map(|t| self.modeling_in_game(t))
            .max_by_key(InGame::rank)
    }

    /// Why Play sends no edit now, as Play last published it
    /// (`Play::edits_blocked`): "not paired" before Play has published.
    fn play_edits_blocked(&self) -> Option<String> {
        match &self.pairing.published {
            None => Some(NOT_PAIRED.to_owned()),
            Some(p) => p["edits_blocked"].as_str().map(str::to_owned),
        }
    }
}

/// `Play::edits_blocked`'s reasons the panel words itself.
const NOT_PAIRED: &str = "not paired";
const VIEW_MODE: &str = "View mode";

/// How far a geometry edit has reached the paired game. The World draws
/// only that game, so an edit can show only once the game has taken it
/// (`play/raw_sync.rs` for the mesh, `play/collision_sync.rs` for a
/// collision BSP); Studio draws no second copy of the level over it
/// (docs/tools/mesh-edit/modeling.md, "In the World"). Pending says what
/// the game has not acknowledged; an empty Pending says the game took the
/// bytes, not that the picture already shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InGame {
    /// Nothing of it is pending: the game acknowledged the bytes. `grown`:
    /// the section went as a new block, which shows once it pages in and
    /// the native world reloads. `model`: a render model's section, which
    /// shows in each native copy of the model after that copy reloads.
    Taken { grown: bool, model: bool },
    /// In Pending as `now`: on its way. `grown`: the level rebuilds for a
    /// moment while the section's new block pages in.
    Sending { grown: bool },
    /// The mesh went, but a tag block of the edit grows (a sculpted
    /// structure's portal), which the game's copy has no room for: it
    /// takes effect on a reload. The row's reason.
    GrownBlock(String),
    /// Play sends no edit: no game is paired.
    NotPaired,
    /// Play sends no edit: the paired game is in View mode.
    ViewMode,
    /// Play sends no edit, for this reason (another map, a refused game).
    Blocked(String),
    /// Held under Reload with this reason: the game cannot take it live.
    AfterReload(String),
    /// The game answered that it holds other bytes than Studio sent.
    Conflict(String),
}

impl InGame {
    /// The order the whole BSP's line picks from: the furthest behind wins.
    fn rank(&self) -> u8 {
        match self {
            InGame::Taken { grown: false, .. } => 0,
            InGame::Taken { grown: true, .. } => 1,
            InGame::Sending { grown: false } => 2,
            InGame::Sending { grown: true } => 3,
            InGame::GrownBlock(_) => 4,
            InGame::NotPaired | InGame::ViewMode | InGame::Blocked(_) => 5,
            InGame::AfterReload(_) => 6,
            InGame::Conflict(_) => 7,
        }
    }

    /// Whether the whole edit has gone, or is going, to the game live.
    pub fn sent(&self) -> bool {
        matches!(self, InGame::Taken { .. } | InGame::Sending { .. })
    }

    /// The panel's line.
    pub fn line(&self) -> String {
        match self {
            InGame::Taken { model: true, .. } => {
                "Sent: the game took it; each copy of the model shows it once that copy reloads".into()
            }
            InGame::Taken { grown: false, .. } => "Sent: the game took it, nothing of it is pending".into(),
            InGame::Taken { grown: true, .. } => {
                "Sent: the game took the new block; the section shows once it pages in and the level reloads".into()
            }
            InGame::Sending { grown: false } => "Sending to the game: it shows on the next frame once taken".into(),
            InGame::Sending { grown: true } => {
                "Sending to the game: the level rebuilds for a moment, then the section shows".into()
            }
            InGame::GrownBlock(why) => format!("Partly after a reload: {why}"),
            InGame::NotPaired => "Not in the World: no game is paired".into(),
            InGame::ViewMode => "Not sent: the paired game is in View mode".into(),
            InGame::Blocked(why) => format!("Not sent to the game: {why}"),
            InGame::AfterReload(why) => format!("Shows after a reload: {why}"),
            InGame::Conflict(why) => format!("Conflict with the game: {why}"),
        }
    }

    /// What to do to see it, when the World does not show all of it yet.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            InGame::Taken { .. } | InGame::Sending { .. } | InGame::Blocked(_) => None,
            InGame::GrownBlock(_) => {
                Some("The rest of the edit went to the game. Reload map in Play's Pending list applies the grown block.")
            }
            InGame::NotPaired => Some("The World draws the paired game. Play the map to see the edit: Play sends it to the game."),
            InGame::ViewMode => Some("Turn on Send edits to game in Play to send it."),
            InGame::AfterReload(_) => Some(
                "Until then the World shows what the game last took. Reload map in Play's Pending list to see it, or undo the edit.",
            ),
            InGame::Conflict(_) => Some("Send in Play's Pending list tries again; Reload map there starts the game from the file."),
        }
    }
}

/// [`InGame`] for target `t`, whose edit is of `class`, from why Play
/// sends nothing (`blocked`, `Play::edits_blocked`) and Pending's rows
/// (`play::tag_sync::row`: `doc`, `tag`, `path`, `effect`, `why`,
/// `conflict`, `grown`). A target's rows are the ones whose path is its
/// id: the mesh's (`geometry`) or a `coll` BSP's (`collision`). A cluster
/// also reads its structure's level collision row, and a structure target
/// (cluster, instanced geometry) the structure's grown block rows
/// (`geometry`, path `grown:<block>:<pair>`, `tag` its structure). `None`
/// with no edit and no row.
pub fn in_game(t: Target, class: WriteClass, blocked: Option<&str>, pending: &[Value]) -> Option<InGame> {
    let id = t.id();
    let structure = matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef);
    let level = (t.kind == TargetKind::Cluster).then(|| format!("structure_collision:{:08x}:0", t.tag.0));
    let tag = format!("{:#010x}", t.tag.0);
    let grown_block = |r: &Value| {
        structure
            && r["doc"] == "geometry"
            && r["tag"] == tag.as_str()
            && r["path"].as_str().is_some_and(|p| p.starts_with("grown:"))
    };
    let rows: Vec<&Value> = pending
        .iter()
        .filter(|r| matches!(r["doc"].as_str(), Some("geometry" | "collision")))
        .filter(|r| r["path"].as_str().is_some_and(|p| p == id || level.as_deref() == Some(p)) || grown_block(r))
        .collect();
    if class == WriteClass::Unchanged && rows.is_empty() {
        return None;
    }
    match blocked {
        Some(NOT_PAIRED) => return Some(InGame::NotPaired),
        Some(VIEW_MODE) => return Some(InGame::ViewMode),
        Some(why) => return Some(InGame::Blocked(why.to_owned())),
        None => {}
    }
    let why = |r: &Value| {
        let why = r["why"].as_str().unwrap_or_default();
        if r["doc"] == "collision" && t.kind == TargetKind::Cluster {
            format!("level collision: {why}")
        } else {
            why.to_owned()
        }
    };
    let grown = class == WriteClass::Grown;
    let model = t.kind == TargetKind::ModeSection;
    rows.into_iter()
        .map(|r| {
            if r["conflict"] == true {
                InGame::Conflict(why(r))
            } else if grown_block(r) && r["effect"] != "now" {
                InGame::GrownBlock(why(r))
            } else if r["effect"] == "now" {
                InGame::Sending { grown: grown || r["grown"] == true }
            } else {
                InGame::AfterReload(why(r))
            }
        })
        .max_by_key(InGame::rank)
        .or(Some(InGame::Taken { grown, model }))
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
        assert_eq!(section_edit(2, &mesh), None);
        mesh.apply(&MeshOp::SelectAll).expect("select");
        assert_eq!(section_edit(2, &mesh), None, "a selection is not an edit");
        mesh.apply(&MeshOp::Flip).expect("flip");
        let edit = section_edit(2, &mesh).expect("edited");
        assert_eq!((edit.section, edit.materials.as_slice()), (2, &[4u16][..]));
        assert_ne!(edit.triangles, [[0, 1, 2]]);
    }

    fn cluster() -> Target {
        Target::new(TargetKind::Cluster, scenario_edit::fixture::id(4), 0)
    }

    fn row(doc: &str, path: &str, effect: &str, why: &str) -> Value {
        serde_json::json!({"doc": doc, "path": path, "effect": effect, "why": why})
    }

    #[test]
    fn an_unedited_target_with_nothing_pending_has_no_line() {
        assert_eq!(in_game(cluster(), WriteClass::Unchanged, None, &[]), None);
        assert_eq!(in_game(cluster(), WriteClass::Unchanged, Some(NOT_PAIRED), &[]), None);
    }

    #[test]
    fn with_no_game_or_in_view_mode_the_edit_is_not_in_the_world_and_says_what_to_do() {
        let t = cluster();
        let off = in_game(t, WriteClass::Grown, Some(NOT_PAIRED), &[]).unwrap();
        assert_eq!(off, InGame::NotPaired);
        assert!(!off.sent());
        assert!(off.hint().unwrap().contains("Play the map"));
        let view = in_game(t, WriteClass::InPlace, Some(VIEW_MODE), &[]).unwrap();
        assert_eq!(view, InGame::ViewMode);
        assert!(view.hint().unwrap().contains("Send edits to game"));
        let other = in_game(t, WriteClass::InPlace, Some("the game runs zanzibar"), &[]).unwrap();
        assert_eq!(other.line(), "Not sent to the game: the game runs zanzibar");
    }

    #[test]
    fn a_paired_edit_reads_its_own_pending_row() {
        let t = cluster();
        let other = Target::new(TargetKind::Cluster, t.tag, 1);
        // Nothing pending: the game took the bytes, which is all Pending can say.
        let taken = in_game(t, WriteClass::InPlace, None, &[]).unwrap();
        assert_eq!(taken, InGame::Taken { grown: false, model: false });
        assert!(taken.line().contains("took it") && !taken.line().contains("World shows"), "{}", taken.line());
        assert_eq!(in_game(t, WriteClass::Grown, None, &[]), Some(InGame::Taken { grown: true, model: false }));
        // Another cluster's row is not this one's.
        let elsewhere = [row("geometry", &other.id(), "reload", "not loaded")];
        assert_eq!(in_game(t, WriteClass::InPlace, None, &elsewhere), Some(InGame::Taken { grown: false, model: false }));
        // A topology change on its way: the level rebuilds for a moment.
        let mut sending = row("geometry", &t.id(), "now", "a grown section: the level rebuilds for a moment");
        sending["grown"] = serde_json::json!(true);
        let s = in_game(t, WriteClass::Grown, None, &[sending]).unwrap();
        assert_eq!(s, InGame::Sending { grown: true });
        assert!(s.sent() && s.hint().is_none());
        assert!(s.line().contains("rebuilds"));
    }

    #[test]
    fn a_held_or_conflicting_row_names_its_reason_and_the_furthest_behind_wins() {
        let t = cluster();
        let held = row("geometry", &t.id(), "reload", "the section is bucket-lit");
        let r = in_game(t, WriteClass::Grown, None, std::slice::from_ref(&held)).unwrap();
        assert_eq!(r, InGame::AfterReload("the section is bucket-lit".into()));
        assert!(!r.sent());
        assert!(r.hint().unwrap().contains("Reload map"));
        // The structure's level collision row is read for a cluster, named.
        let level = format!("structure_collision:{:08x}:0", t.tag.0);
        let mut conflict = row("collision", &level, "now", "the game holds other blocks");
        conflict["conflict"] = serde_json::json!(true);
        let c = in_game(t, WriteClass::InPlace, None, &[held, conflict.clone()]).unwrap();
        assert_eq!(c, InGame::Conflict("level collision: the game holds other blocks".into()));
        // An undo on its way back to the file still has its line.
        let undo = row("geometry", &t.id(), "now", "moved vertices show on the next frame");
        assert_eq!(in_game(t, WriteClass::Unchanged, None, &[undo]), Some(InGame::Sending { grown: false }));
        // A model section does not read a structure's collision.
        let mode = Target::new(TargetKind::ModeSection, t.tag, 0);
        let taken = in_game(mode, WriteClass::InPlace, None, &[conflict]).unwrap();
        assert_eq!(taken, InGame::Taken { grown: false, model: true });
        assert!(taken.line().contains("once that copy reloads"), "a taken model edit does not claim the World shows it");
    }

    #[test]
    fn a_grown_portal_block_of_the_structure_is_partly_after_a_reload() {
        let t = cluster();
        let portal = serde_json::json!({
            "doc": "geometry",
            "tag": format!("{:#010x}", t.tag.0),
            "path": "grown:portal vertices:0x00001000",
            "effect": "reload",
            "why": "the portal vertices block grows; it takes effect on a reload",
        });
        let r = in_game(t, WriteClass::InPlace, None, std::slice::from_ref(&portal)).unwrap();
        assert_eq!(r, InGame::GrownBlock("the portal vertices block grows; it takes effect on a reload".into()));
        assert!(!r.sent());
        assert!(r.hint().unwrap().contains("Reload map"));
        // The mesh still on its way does not hide the block that waits.
        let sending = row("geometry", &t.id(), "now", "moved vertices show on the next frame");
        assert!(matches!(in_game(t, WriteClass::InPlace, None, &[sending, portal.clone()]), Some(InGame::GrownBlock(_))));
        // Another structure's block, or a model section, is not this one's.
        let other = Target::new(TargetKind::Cluster, scenario_edit::fixture::id(5), 0);
        assert_eq!(in_game(other, WriteClass::InPlace, None, std::slice::from_ref(&portal)), Some(InGame::Taken { grown: false, model: false }));
        let mode = Target::new(TargetKind::ModeSection, t.tag, 0);
        assert_eq!(in_game(mode, WriteClass::InPlace, None, &[portal]), Some(InGame::Taken { grown: false, model: true }));
    }

    #[test]
    fn the_app_reads_play_s_published_state_and_pending_for_an_open_cluster() {
        use scenario_edit::fixture;
        let dir = std::env::temp_dir().join(format!("h2s-modeling-in-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("textured.map");
        std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.dispatch(super::super::Action::OpenSource(map));
        let t = cluster();
        app.dispatch(super::super::Action::Model(ModelAction::Open(t)));
        assert_eq!(app.modeling_in_game(t), None, "open, not edited");
        let mesh = app.modeling.session.mesh(t).expect("open").clone();
        let v = mesh.vert_ids().next().expect("a vertex");
        let [x, y, z] = mesh.position(v);
        app.modeling
            .session
            .apply(t, &[MeshOp::MoveVerts { moves: vec![(v.0, [x, y, z + 0.5])] }], None)
            .expect("moved");
        // Before Play has published anything there is no game.
        assert_eq!(app.modeling_in_game(t), Some(InGame::NotPaired));
        app.pairing.published = Some(serde_json::json!({"state": "connected", "edits_blocked": "View mode"}));
        assert_eq!(app.modeling_in_game(t), Some(InGame::ViewMode));
        app.pairing.published = Some(serde_json::json!({"state": "connected", "edits_blocked": null}));
        assert_eq!(app.modeling_in_game(t), Some(InGame::Taken { grown: false, model: false }));
        app.pairing.pending.push(row("geometry", &t.id(), "now", "moved vertices show on the next frame"));
        assert_eq!(app.modeling_in_game(t), Some(InGame::Sending { grown: false }));
        // The whole BSP's line reads only the whole BSP's targets: none is open.
        assert!(app.desk().whole_targets().is_empty());
        assert_eq!(app.geometry_in_game(), None, "an edited cluster outside the whole BSP is not its line");
        let _ = std::fs::remove_dir_all(dir);
    }
}
