//! Forge mode: the open scenario edited as a map variant
//! (docs/apps/studio/studio-flow.md, "Forge mode").
//!
//! With the mode on, the World offers what a map variant can hold: the
//! palette's items, spawns and goals placed, the map's own placements and
//! the variant's items moved and turned with the gizmo, the fields and
//! properties the variant writes, and the budget readout. Every edit goes
//! into the variant document (`app::forge_variants`); an action that would
//! edit the scenario is refused with a one-line reason ([`refusal`]).
//!
//! The gizmo drags the scenario's placement on screen, as it does outside
//! the mode, and each finished drag is written to the variant as a move or
//! a turn of the base entry (its print read from the map's own data,
//! `forge_build::base_print`). Those drags are a display of the variant
//! over the map: they are taken back when the mode ends, so the scenario
//! is as it was, and Undo and Redo move the display with the variant. Save writes the `map-variant` item of
//! the edit target and Export writes the variant file to a path, both
//! through `forge_doc`'s variant checks. Turning the mode off leaves the
//! scenario as it was and the variant open as a document.

#[cfg(feature = "native")]
use std::path::{Path, PathBuf};

#[cfg(feature = "native")]
use forge::files::variants as store;
use forge_doc::{BlockKind, Edit, Endpoint, ForgeDoc, Limits, OpId, Placement, Sha256, Value as FieldValue};
use scenario_edit::layout::{self, Role};
use serde_json::{Value, json};

use super::forge_variants::{ForgeAction, Open, Origin, parse_target, target_text, things};
use super::game_setup::variant_doc;
use super::{Action, App, Doc};
use crate::app::bsp_areas::{AreaAction, AreaMode};

/// Forge mode's state.
#[derive(Default)]
pub struct ForgeMode {
    pub on: bool,
    /// The level's own history and selection, underneath the Forge preview.
    preview: Option<Box<scenario_edit::TryOut>>,
    /// The level's dirty flag before showing placements from the variant.
    level_dirty: bool,
    /// The game is being started in Forge, where the variant goes as its own
    /// file: the level is copied without what the mode shows over it.
    #[cfg(feature = "native")]
    pub(crate) starting: bool,
    /// The gizmo drag in progress: the placement and where it started.
    gesture: Option<Gesture>,
    /// The variant's op counts after each finished drag that is shown in
    /// the scenario (undone with the variant, taken back when the mode
    /// ends), and the ones an Undo took off.
    shown: Vec<usize>,
    unshown: Vec<usize>,
    /// The entries of each block's list in the scenario, in the order the
    /// list holds them: the map's own by their index in the map file
    /// (`Endpoint::base`), the variant's by the op that added them. A
    /// delete swaps the last entry into the slot, as the list does.
    slots: Vec<(BlockKind, Vec<Endpoint>)>,
    /// The display steps that changed a list, by the variant op count they
    /// belong to, and the ones an Undo took off.
    steps: Vec<(usize, Shape)>,
    undone: Vec<(usize, Shape)>,
    /// The map's own bytes of each base entry a delete took out, for a
    /// `Reset` to put back.
    gone: Vec<(Endpoint, Vec<u8>)>,
}

/// What a display step did to a block's list.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    /// An entry appended.
    Added { block: BlockKind, who: Endpoint },
    /// The entry at `at` swap-removed.
    Removed { block: BlockKind, at: usize, who: Endpoint },
}

#[derive(Clone, Debug, PartialEq)]
struct Gesture {
    block: BlockKind,
    index: usize,
    position: [f32; 3],
    ypr: [f32; 3],
}

/// What an area of the editor is called in the mode's answer, with the
/// one-line reason it is not offered.
pub const HIDDEN: &[(&str, &str)] = &[
    ("geometry", "A map variant holds no BSP or geometry"),
    ("lighting", "A map variant holds no lighting"),
    ("tag fields", "A map variant holds no tag fields"),
    ("scripts", "A map variant holds no scripts"),
    ("ai", "A map variant holds no AI or encounters"),
    ("placements", "A map variant moves and turns the map's placements, nothing more"),
    ("volumes", "A map variant holds no trigger volumes"),
];

pub const PLACEMENTS: &str = HIDDEN[5].1;
pub const GEOMETRY: &str = HIDDEN[0].1;
pub const VOLUMES: &str = HIDDEN[6].1;
pub const AI: &str = HIDDEN[4].1;
/// Why the World's own gizmo and placement tools are off in the mode.
pub const USE_PANEL: &str = "Forge mode adds items from the Forge palette";
pub const NO_BLOCKOUT: &str = "A map variant holds no block-out";

/// Why `action` is not done in Forge mode: it would edit the scenario or
/// something a map variant does not hold. `None` for what the mode keeps.
pub fn refusal(action: &Action) -> Option<&'static str> {
    Some(match action {
        Action::SetField { .. }
        | Action::SetArea { .. }
        | Action::NameObject { .. }
        | Action::ConvertHill(_)
        | Action::SnapToGround { .. }
        | Action::FacePoint(_)
        | Action::EditSelection { .. }
        | Action::GestureScale(_)
        | Action::PlaceAt(..)
        | Action::PlacePiece(..)
        | Action::PlaceLabelAt { .. }
        | Action::Delete
        | Action::Duplicate
        | Action::Add(_)
        | Action::DeleteEntry(..)
        | Action::DuplicateEntry(..) => PLACEMENTS,
        #[cfg(feature = "native")]
        Action::MovePlacement { .. } | Action::PlaceMapTextAt(_) => PLACEMENTS,
        #[cfg(feature = "native")]
        Action::RepairProblem(_) | Action::FixBsps(_) | Action::FixLeftOutFlags => PLACEMENTS,
        Action::VolumeGesture(_)
        | Action::SetVolumeFrame { .. }
        | Action::AddVolume { .. }
        | Action::NameVolume { .. }
        | Action::LinkBsp(_)
        | Action::LinkKill(_)
        | Action::RemoveVolume(..) => HIDDEN[6].1,
        #[cfg(feature = "native")]
        Action::BuildGround => HIDDEN[4].1,
        Action::Encounter(_) | Action::Creature(_) => HIDDEN[4].1,
        Action::Script(_) | Action::Cinematic(_) => HIDDEN[3].1,
        Action::Bsp(_) | Action::Model(_) | Action::SetAllowUnverifiedGeometry(_) | Action::SetAllowGrowth(_) => GEOMETRY,
        Action::Area(AreaAction::Mode(AreaMode::Geometry) | AreaAction::Edit(_)) => GEOMETRY,
        #[cfg(feature = "native")]
        Action::Look(_) | Action::ShaderOverride(_) | Action::Image(_) => HIDDEN[1].1,
        Action::Bitmap(_) => HIDDEN[1].1,
        Action::Tag(_) | Action::Structure(_) | Action::Own(_) => HIDDEN[2].1,
        #[cfg(feature = "native")]
        Action::InspectorTag(_) | Action::TagImport { .. } => HIDDEN[2].1,
        Action::Stand(_) => GEOMETRY,
        #[cfg(feature = "native")]
        Action::SaveMapAs(_) | Action::ExportMap(_) => "Forge mode exports the variant, not the map",
        #[cfg(feature = "native")]
        Action::OpenSource(_)
        | Action::SelectMap(_)
        | Action::OpenOwnShape
        | Action::SelectHalo1Map(_)
        | Action::SelectEvolvedMap { .. }
        | Action::OpenMapPack(_)
        | Action::OpenContent { .. }
        | Action::OpenStoreLevel { .. }
        | Action::OpenPackageEntry(_)
        | Action::NewMap { .. } => "Turn Forge mode off before opening another map",
        _ => return None,
    })
}

/// Why the API method `method` is not offered in Forge mode: it edits the
/// scenario, its BSP, its blocks, its tags or its scripts. `None` for a
/// read and for what the mode keeps.
pub fn method_refusal(method: &str) -> Option<&'static str> {
    const PLACEMENTS_M: &[&str] = &[
        "scenario.set", "scenario.add", "scenario.move", "scenario.delete", "scenario.duplicate",
        "scenario.group", "scenario.fix_flags", "tool.nudge", "tool.drop", "tool.face", "tool.place", "place.scatter",
        "place.brush", "place.launcher", "place.slide", "place.rocks", "place.unplant", "path.add", "path.set", "path.remove", "path.bake",
        "clipboard.cut", "clipboard.paste", "clipboard.duplicate", "names.set",
    ];
    const BSP_READS: &[&str] = &[".state", ".pick", ".select", ".sealed", ".materials", ".open", ".close"];
    const BLOCKOUT_READS: &[&str] =
        &["blockout.render", "blockout.describe", "blockout.gauges", "blockout.measure", "blockout.get"];
    if PLACEMENTS_M.contains(&method) {
        return Some(PLACEMENTS);
    }
    if method.starts_with("bsp.") && !BSP_READS.iter().any(|r| method.ends_with(r)) {
        return Some(GEOMETRY);
    }
    if method.starts_with("blockout.") && !BLOCKOUT_READS.contains(&method) {
        return Some(GEOMETRY);
    }
    if matches!(method, "volume.set" | "volume.add" | "volume.link_bsp" | "volume.link_kill" | "volume.remove") {
        return Some(HIDDEN[6].1);
    }
    if method == "model.bumps.make" {
        return Some(GEOMETRY);
    }
    if matches!(method, "ground.build" | "ground.save") {
        return Some(HIDDEN[4].1);
    }
    if matches!(method, "script.compile" | "script.rename" | "script.undo") {
        return Some(HIDDEN[3].1);
    }
    if matches!(method, "tag.set" | "tag.steer.set" | "tag.reset" | "tag.level.clear" | "tag.level.move" | "tag.own.make" | "tag.own.share" | "tag.take" | "tag.import" | "tag.new_from")
        || matches!(method, "string_id.new" | "string_id.rename" | "string_id.merge")
        || matches!(method, "globals.set" | "globals.back")
        || method.starts_with("tag.block.")
        || matches!(method, "anim.graph.edit" | "effect.edit" | "effect.paste" | "effect.start" | "rig.bones" | "rig.markers" | "model.damage.set" | "model.look.own_health" | "model.start" | "model.file.take" | "model.build" | "shader.edit")
    {
        return Some(HIDDEN[2].1);
    }
    None
}

/// The session's object budget from the game's pool: the free slots the
/// game reports (`limit - used`, with the variant's `objects` already in
/// `used`) are what `Session::budget_for` counts against, so the budget
/// is those free slots plus the objects, and what is left is `limit - used`.
pub fn pool_slots(used: u32, limit: u32, objects: usize) -> (usize, usize) {
    (limit.saturating_sub(used) as usize + objects, objects)
}

/// A field write of the variant as the scenario's block holds it: the
/// field and its value. `Some(None)` is a write the scenario has no field
/// for (a flag's team of a spawner, a property), `None` a tag the map
/// cannot name.
fn scenario_field(
    s: &scenario_edit::Scenario,
    block: BlockKind,
    name: &str,
    value: &FieldValue,
) -> Option<Option<(&'static str, scenario_edit::Value)>> {
    let def = layout::block(block);
    let field = match value {
        FieldValue::Tag(_) => def
            .role(Role::PaletteIndex)
            .or_else(|| def.fields.iter().find(|f| f.ty == layout::FieldType::TagRef)),
        _ => match name {
            "rotation" | "orientation" => def.role(Role::Rotation),
            "facing" => def.role(Role::Facing),
            "position" => def.role(Role::Position),
            other => def.fields.iter().find(|f| f.name == other),
        },
    };
    let Some(field) = field else { return Some(None) };
    let shown = match value {
        FieldValue::Int(i) => scenario_edit::Value::Int(*i),
        FieldValue::Float(f) => scenario_edit::Value::Float(f.get()),
        FieldValue::Vec3(v) => scenario_edit::Value::Vec3(v.map(|f| f.get())),
        FieldValue::Tag(Some(tag)) => tag_value(s, block, field.role == Role::PaletteIndex, tag)?,
        _ => return Some(None),
    };
    Some(Some((field.name, shown)))
}

/// A tag of the variant as the scenario holds it: the palette index of the
/// block's entry that names it, or the reference to it.
fn tag_value(
    s: &scenario_edit::Scenario,
    block: BlockKind,
    palette: bool,
    tag: &forge_doc::TagKey,
) -> Option<scenario_edit::Value> {
    let named = |id| {
        s.tags.get(&id).is_some_and(|info| {
            tags::defs::fourcc_text(info.group).trim() == tag.group.trim()
                && info.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&tag.path))
        })
    };
    if palette {
        let at = s.block(block).palette.iter().position(|r| named(r.id));
        let at = at.or_else(|| Some(palette_slot(s, block, tag)?.index as usize))?;
        Some(scenario_edit::Value::Int(at as i64))
    } else {
        let (id, info) = s.tags.iter().find(|(id, _)| named(**id))?;
        Some(scenario_edit::Value::Tag(scenario_edit::scenario::TagRef { group: info.group, id: *id }))
    }
}

/// How `block`'s palette places `tag`, a tag the level holds: a multiplayer
/// level places its weapons and vehicles by collection, so their palettes
/// are empty and the entry has to come with the piece.
fn palette_slot(s: &scenario_edit::Scenario, block: BlockKind, tag: &forge_doc::TagKey) -> Option<scenario_edit::PaletteSlot> {
    let (id, _) = s.tags.iter().find(|(_, info)| {
        tags::defs::fourcc_text(info.group).trim() == tag.group.trim()
            && info.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&tag.path))
    })?;
    s.palette_slot(*id).filter(|slot| slot.kind == block)
}

/// The palette entry `value` brings to `block` with it, when it is a tag
/// the block's palette does not list yet.
fn palette_op(s: &scenario_edit::Scenario, block: BlockKind, value: &FieldValue) -> Option<scenario_edit::edit::Op> {
    layout::block(block).role(Role::PaletteIndex)?;
    let FieldValue::Tag(Some(tag)) = value else { return None };
    palette_slot(s, block, tag)?.op()
}

/// A document's counts against what a map variant may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Ops the document holds, and the most a document may hold.
    pub ops: usize,
    pub max_ops: usize,
    /// Entries the variant adds, and the most it may add.
    pub adds: usize,
    pub max_adds: usize,
    /// Spawn points and goals (netgame flags) the variant adds or edits.
    pub spawns: usize,
    pub goals: usize,
    /// Entries of the map the variant removes.
    pub removed: usize,
}

/// The budget readout of `doc`.
pub fn budget(doc: &ForgeDoc) -> Budget {
    let limits = Limits::default();
    let rows = things(doc);
    let count = |block: BlockKind| rows.iter().filter(|t| t.block == block && !t.removed).count();
    Budget {
        ops: doc.ops.len(),
        max_ops: limits.max_ops,
        adds: doc
            .ops
            .iter()
            .filter(|op| matches!(op.edit, Edit::Placement(Placement::Add { .. })))
            .count(),
        max_adds: limits.max_adds,
        spawns: count(BlockKind::StartingLocations),
        goals: count(BlockKind::NetgameFlags),
        removed: rows.iter().filter(|t| t.removed).count(),
    }
}

impl Budget {
    pub fn json(&self) -> Value {
        json!({
            "ops": self.ops, "max_ops": self.max_ops,
            "adds": self.adds, "max_adds": self.max_adds,
            "spawns": self.spawns, "goals": self.goals, "removed": self.removed,
        })
    }

    /// The readout's one line.
    pub fn line(&self) -> String {
        format!(
            "{} of {} ops, {} added, {} spawns, {} goals",
            self.ops, self.max_ops, self.adds, self.spawns, self.goals
        )
    }
}

impl App {
    /// Whether Forge mode is on.
    pub fn forge_mode_on(&self) -> bool {
        self.forge_mode.on
    }

    /// Whether the level has unsaved edits of its own. What the mode shows
    /// over it is the variant's.
    pub(crate) fn forge_base_dirty(&self) -> bool {
        if self.forge_mode_on() { self.forge_mode.level_dirty } else { self.level_edited() }
    }

    /// The gate every action passes: in Forge mode a scenario edit is
    /// refused with its reason, a gizmo drag is shown and written to the
    /// variant, a placement past the budget is refused as the game refuses
    /// it, Save writes the variant and Undo and Redo act on it.
    pub(super) fn forge_mode_gate(&mut self, action: Action) -> Option<Action> {
        if !self.forge_mode.on {
            return Some(action);
        }
        if let Some(why) = refusal(&action) {
            self.error(format!("Forge mode: {why}"));
            return None;
        }
        match &action {
            Action::Forge(pick @ (ForgeAction::Select(_) | ForgeAction::ToggleSelection(_))) => {
                self.run_forge(pick.clone());
                let target = self.forge_variants.open.as_ref()
                    .and_then(|o| o.selected.as_deref())
                    .and_then(|key| parse_target(key).ok());
                let entry = target.and_then(|t| self.forge_session_index(t));
                self.pick_entry(entry);
                return None;
            }
            Action::Select(entry) => {
                let key = entry.and_then(|(block, index)| self.forge_target_at(block, index)).map(target_text);
                self.run_forge(ForgeAction::Select(key));
            }
            Action::ToggleSelect((block, index)) => {
                if let Some(target) = self.forge_target_at(*block, *index) {
                    self.run_forge(ForgeAction::ToggleSelection(target_text(target)));
                }
            }
            Action::GestureSet { .. } | Action::GestureSlide { .. } => {
                return self.forge_gesture_begin().then_some(action);
            }
            Action::EndGesture => {
                self.session.end_gesture();
                self.forge_gesture_end();
                return None;
            }
            Action::Forge(place @ (ForgeAction::Place { .. } | ForgeAction::PlaceMarker { .. })) => {
                let block = match place {
                    ForgeAction::Place { block, .. } => Some(*block),
                    ForgeAction::PlaceMarker { marker, .. } => super::forge_variants::marker(marker).map(|m| m.block),
                    _ => None,
                };
                if let Some(full) = block.and_then(|b| self.forge_full(b)) {
                    self.error(full);
                    return None;
                }
                // The new entry is drawn in the World, where the gizmo moves it.
                let place = place.clone();
                self.forge_run_shown(place);
                return None;
            }
            Action::Forge(copy @ ForgeAction::Duplicate { target, .. }) => {
                let source = self.forge_variants.open.as_ref().and_then(|open| {
                    super::forge_variants::duplicate_source(&open.doc, parse_target(target).ok()?)
                });
                if let Some(full) = source.and_then(|thing| self.forge_full(thing.block)) {
                    self.error(full);
                    return None;
                }
                self.forge_run_shown(copy.clone());
                return None;
            }
            Action::Forge(edit @ (ForgeAction::Move { .. } | ForgeAction::Rotate { .. } | ForgeAction::Delete { .. } | ForgeAction::Reset { .. })) => {
                // A move, a turn or a delete from the panel or the API is
                // shown as a drag is.
                let edit = edit.clone();
                self.forge_run_shown(edit);
                return None;
            }
            Action::Undo | Action::UndoDoc(Doc::Forge) => self.forge_mirror(true),
            Action::Redo | Action::RedoDoc(Doc::Forge) => self.forge_mirror(false),
            _ => {}
        }
        Some(match action {
            Action::Save => Action::Forge(ForgeAction::Save),
            Action::Undo => Action::UndoDoc(Doc::Forge),
            Action::Redo => Action::RedoDoc(Doc::Forge),
            other => other,
        })
    }

    /// The first move of a gizmo drag: the selected placement and where it
    /// stands. False when nothing is selected to drag.
    fn forge_gesture_begin(&mut self) -> bool {
        if self.forge_mode.gesture.is_some() {
            return true;
        }
        let (Some((block, index)), Some(t)) = (self.session.selected(), self.session.selected_transform()) else {
            self.error("Forge mode: select a placement to move or turn");
            return false;
        };
        self.forge_mode.gesture = Some(Gesture { block, index, position: t.position, ypr: t.ypr() });
        true
    }

    /// The end of a drag: a move or a turn of the base entry goes into the
    /// variant, and the drag stays shown over the map. A drag the variant
    /// refuses is taken back.
    fn forge_gesture_end(&mut self) {
        let Some(g) = self.forge_mode.gesture.take() else { return };
        let Some(t) = self.session.selected_transform() else { return };
        let target = target_text(self.forge_slots(g.block).get(g.index).copied().unwrap_or(Endpoint::base(g.block, g.index as u32)));
        let before = self.forge_variants.open.as_ref().map_or(0, |o| o.doc.ops.len());
        if t.position != g.position {
            self.run_forge(ForgeAction::Move { target, at: t.position });
        } else if t.ypr() != g.ypr {
            self.run_forge(ForgeAction::Rotate { target, ypr: t.ypr() });
        } else {
            return;
        }
        let after = self.forge_variants.open.as_ref().map_or(0, |o| o.doc.ops.len());
        if after > before {
            self.forge_step(after, None);
        } else {
            self.session.undo();
        }
    }

    /// Run `with` over the level as it is under the variant shown on it, its
    /// palettes with the tags the variant places: the game adds an object
    /// only from the palette of the map it plays.
    #[cfg(feature = "native")]
    pub(crate) fn under_the_variant<T>(&mut self, with: impl FnOnce(&mut Self) -> T) -> T {
        let selected = self.session.selection();
        let mut hidden = 0;
        while hidden < self.forge_mode.shown.len() && self.session.undo() {
            hidden += 1;
        }
        let tried = self.session.try_out();
        let brings = self.forge_brings();
        if !brings.is_empty() {
            let command = scenario_edit::Command { label: "variant palettes".into(), ops: brings, merge: None };
            if let Err(e) = self.session.apply(command) {
                self.info(format!("Forge: an object the variant places has no room in the level: {e}"));
            }
        }
        let out = with(self);
        if let Some(tried) = tried
            && let Err(e) = self.session.take_back(tried)
        {
            self.error(format!("Forge: the level was not put back after the game's copy of it: {e}"));
        }
        for _ in 0..hidden {
            self.session.redo();
        }
        self.session.select_many(selected);
        out
    }

    /// The palette entries the open variant's things need and the level lacks.
    #[cfg(feature = "native")]
    fn forge_brings(&self) -> Vec<scenario_edit::edit::Op> {
        let (Some(open), Some(s)) = (&self.forge_variants.open, self.session.scenario()) else {
            return Vec::new();
        };
        let mut brings = Vec::new();
        // The game goes through every op, a thing placed and deleted too.
        let mut added = std::collections::HashMap::new();
        for op in &open.doc.ops {
            let (block, writes) = match &op.edit {
                Edit::Placement(Placement::Add { block, fields, .. }) => {
                    added.insert(op.id, *block);
                    (*block, fields.as_slice())
                }
                Edit::Placement(Placement::Set { block, write, .. }) => (*block, std::slice::from_ref(write)),
                Edit::Entry(forge_doc::EntryOp::Set { target, write }) => {
                    let block = match target.identity() {
                        Endpoint::Base { block, .. } => Some(block),
                        Endpoint::Added(id) => added.get(&id).copied(),
                    };
                    let Some(block) = block else { continue };
                    (block, std::slice::from_ref(write))
                }
                _ => continue,
            };
            for op in writes.iter().filter_map(|write| palette_op(s, block, &write.value)) {
                if !brings.contains(&op) {
                    brings.push(op);
                }
            }
        }
        brings
    }

    /// Undo or redo of the variant moves the display with it.
    fn forge_mirror(&mut self, undo: bool) {
        let now = self.forge_variants.open.as_ref().map_or(0, |o| o.doc.ops.len());
        if undo {
            if self.forge_mode.shown.last() == Some(&now) {
                self.session.undo();
                let mark = self.forge_mode.shown.pop().unwrap_or(now);
                self.forge_mode.unshown.push(mark);
                if let Some(at) = self.forge_mode.steps.iter().rposition(|(m, _)| *m == mark) {
                    let (m, shape) = self.forge_mode.steps.remove(at);
                    match &shape {
                        Shape::Added { block, .. } => {
                            self.forge_slots(*block).pop();
                        }
                        Shape::Removed { block, at, who } => {
                            let list = self.forge_slots(*block);
                            if *at >= list.len() {
                                list.push(*who);
                            } else {
                                let last = std::mem::replace(&mut list[*at], *who);
                                list.push(last);
                            }
                        }
                    }
                    self.forge_mode.undone.push((m, shape));
                }
            }
        } else if self.forge_mode.unshown.last() == Some(&(now + 1)) {
            self.session.redo();
            let mark = self.forge_mode.unshown.pop().unwrap_or(now + 1);
            self.forge_mode.shown.push(mark);
            if let Some(at) = self.forge_mode.undone.iter().rposition(|(m, _)| *m == mark) {
                let (m, shape) = self.forge_mode.undone.remove(at);
                match &shape {
                    Shape::Added { block, who } => self.forge_slots(*block).push(*who),
                    Shape::Removed { block, at, .. } => {
                        self.forge_slots(*block).swap_remove(*at);
                    }
                }
                self.forge_mode.steps.push((m, shape));
            }
        }
    }

    /// The entries of `block`'s list in the scenario, in order.
    fn forge_slots(&mut self, block: BlockKind) -> &mut Vec<Endpoint> {
        if !self.forge_mode.slots.iter().any(|(b, _)| *b == block) {
            let n = self.session.scenario().map_or(0, |s| s.block(block).len());
            let list = (0..n as u32).map(|i| Endpoint::base(block, i)).collect();
            self.forge_mode.slots.push((block, list));
        }
        let at = self.forge_mode.slots.iter().position(|(b, _)| *b == block).unwrap_or(0);
        &mut self.forge_mode.slots[at].1
    }

    /// Display indices change after a deletion. Only untouched blocks still
    /// have the level's original numbering.
    pub(crate) fn forge_target_at(&self, block: BlockKind, index: usize) -> Option<Endpoint> {
        if let Some((_, slots)) = self.forge_mode.slots.iter().find(|(b, _)| *b == block) {
            return slots.get(index).copied();
        }
        let count = self.session.scenario()?.block(block).len();
        (index < count).then(|| Endpoint::base(block, index as u32))
    }

    /// Where the display holds `target`: its block and its index in the
    /// scenario's list. `None` for an entry the display took out, or does
    /// not hold.
    fn forge_session_index(&mut self, target: Endpoint) -> Option<(BlockKind, usize)> {
        let who = target.identity();
        let block = match who {
            Endpoint::Base { block, .. } => block,
            Endpoint::Added(id) => {
                let known = self.forge_mode.slots.iter().find_map(|(b, l)| l.contains(&who).then_some(*b));
                let _ = id;
                known?
            }
        };
        let at = self.forge_slots(block).iter().position(|e| *e == who)?;
        Some((block, at))
    }

    /// Record a display step: its mark, and the change it made to a list.
    fn forge_step(&mut self, mark: usize, shape: Option<Shape>) {
        self.forge_mode.shown.push(mark);
        self.forge_mode.unshown.clear();
        self.forge_mode.undone.clear();
        if let Some(shape) = shape {
            self.forge_mode.steps.push((mark, shape));
        }
    }

    /// Run a variant edit and show what it made in the World.
    fn forge_run_shown(&mut self, action: ForgeAction) {
        let before = self.forge_variants.open.as_ref().map_or(0, |o| o.doc.ops.len());
        self.run_forge(action);
        let after = self.forge_variants.open.as_ref().map_or(0, |o| o.doc.ops.len());
        if after > before {
            for i in before..after {
                self.forge_show_op(i);
            }
            if let Some(op) = self.forge_variants.open.as_ref().and_then(|o| o.doc.ops.get(before))
                && matches!(&op.edit, Edit::Placement(Placement::Add { .. }))
            {
                let target = Endpoint::Added(op.id);
                self.run_forge(ForgeAction::Select(Some(target_text(target))));
                let entry = self.forge_session_index(target);
                self.pick_entry(entry);
            }
        }
    }

    /// The entry counts of the open map's blocks, as the game's session has
    /// them at its start: without what the display adds or takes out.
    fn forge_limits(&self) -> Limits {
        let mut limits = Limits::default();
        if let Some(s) = self.session.scenario() {
            for def in map::scenario_layout::BLOCKS {
                let mut count = s.block(def.kind).len();
                for (_, shape) in &self.forge_mode.steps {
                    match shape {
                        Shape::Added { block, .. } if *block == def.kind => count = count.saturating_sub(1),
                        Shape::Removed { block, .. } if *block == def.kind => count += 1,
                        _ => {}
                    }
                }
                limits.base_counts.insert(def.kind, count as u32);
            }
        }
        limits
    }

    /// Labels of the variant currently shown on the open level.
    pub(super) fn script_forge_labels(&self) -> Vec<forge_doc::ActiveLabel> {
        let Some(open) = self.forge_variants.open.as_ref().filter(|_| self.forge_mode.on) else {
            return Vec::new();
        };
        let mut counts = self.forge_limits().base_counts;
        // A preview's current placement counts include its adds and deletes.
        // Recover the base counts from the original indices it still tracks.
        for (block, slots) in &self.forge_mode.slots {
            let original = slots.iter().chain(self.forge_mode.gone.iter().map(|(who, _)| who))
                .filter_map(|who| match *who {
                    Endpoint::Base { block: kind, index, .. } if kind == *block => Some(index + 1),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            counts.insert(*block, original);
        }
        open.doc.labels(&counts).map(|labels| labels.active).unwrap_or_default()
    }

    /// What is left to add to each block the engine limits, over the open
    /// variant: `forge::budget_of`, the function the game's session refuses
    /// by. The object pool is the running game's, so only the blocks'
    /// own counts bind here.
    pub fn forge_blocks(&self) -> Vec<(BlockKind, forge::Budget)> {
        let Some(open) = &self.forge_variants.open else { return Vec::new() };
        let limits = self.forge_limits();
        let pool = self.forge_pool();
        map::scenario_layout::BLOCKS
            .iter()
            .filter_map(|def| Some((def.kind, forge::budget_of(&open.doc, &limits, def.kind, pool)?)))
            .collect()
    }

    /// The object pool as the game's session has it: its size, the free
    /// slots the paired game reports (`forge.capacity`) plus the objects the
    /// variant makes, and those objects. `None` with no game in Forge
    /// paired, when the pool is unknown and only the blocks' counts bind.
    pub fn forge_pool(&self) -> Option<(usize, usize)> {
        let open = self.forge_variants.open.as_ref()?;
        if !self.forge_game() {
            return None;
        }
        let (used, limit) = self.forge_variants.live.pool?;
        let objects = things(&open.doc)
            .iter()
            .filter(|t| t.added() && !t.removed && map::scenario_layout::block(t.block).palette.is_some())
            .count();
        Some(pool_slots(used, limit, objects))
    }

    /// Show the variant's op number `i` in the scenario, through the
    /// session's own placements (`add_entry_with`, `Command::set`,
    /// `remove_entry`), the input the World draws and picks from: an entry
    /// added, a field written, an entry deleted, an entry reset to the
    /// map's own values or put back. Each is one undo step of the session,
    /// taken back with the variant's Undo and with the mode (its mark is
    /// the variant's op count). What the map cannot show (a tag its
    /// palette lacks, a block with no room, a delete the engine refuses)
    /// stays in the variant only.
    fn forge_show_op(&mut self, i: usize) {
        let Some(open) = &self.forge_variants.open else { return };
        let Some(op) = open.doc.ops.get(i).cloned() else { return };
        let mut upto = open.doc.clone();
        upto.ops.truncate(i + 1);
        let mark = i + 1;
        match &op.edit {
            Edit::Placement(Placement::Add { .. }) => self.forge_show_added(&upto, op.id, mark),
            Edit::Entry(forge_doc::EntryOp::Set { target, write }) => {
                let Some((block, index)) = self.forge_session_index(*target) else { return };
                let Some(s) = self.session.scenario() else { return };
                match scenario_field(s, block, &write.field, &write.value) {
                    Some(Some((name, value))) => {
                        let mut command = scenario_edit::Command::set(block, index, name, value);
                        command.label = format!("variant {} of {} {index}", write.field, block.noun());
                        command.ops.splice(0..0, palette_op(s, block, &write.value));
                        if self.session.apply(command).is_ok() {
                            self.forge_step(mark, None);
                        }
                    }
                    Some(None) => {}
                    None => self.info("This change is not drawn: the level does not hold that object. It is in the variant"),
                }
            }
            Edit::Entry(forge_doc::EntryOp::Remove { target }) => {
                let who = target.identity();
                let Some((block, index)) = self.forge_session_index(who) else { return };
                // The map's own bytes of the entry, for a Reset.
                let bytes = self.session.scenario().and_then(|s| {
                    let b = s.block(block);
                    match b.placement_id(index) {
                        Some(scenario_edit::scenario::PlacementId::Source(at)) => b.source_entries().get(at).cloned(),
                        _ => b.entry(index).map(<[u8]>::to_vec),
                    }
                });
                if let Err(e) = self.session.remove_entry(block, index) {
                    return self.info(format!("Forge mode: a delete is not drawn: {e}"));
                }
                self.forge_slots(block).swap_remove(index);
                if let (Endpoint::Base { .. }, Some(bytes)) = (who, bytes) {
                    self.forge_mode.gone.push((who, bytes));
                }
                self.forge_step(mark, Some(Shape::Removed { block, at: index, who }));
            }
            Edit::Entry(forge_doc::EntryOp::Reset { target }) => self.forge_show_reset(target.identity(), mark),
            _ => {}
        }
    }

    /// A reset of the map's own entry `who`: its fields back to the map
    /// file's values, or, when the display deleted it, the entry put back
    /// as the map file has it.
    fn forge_show_reset(&mut self, who: Endpoint, mark: usize) {
        let Endpoint::Base { block, .. } = who else { return };
        if let Some((block, index)) = self.forge_session_index(who) {
            let Some(s) = self.session.scenario() else { return };
            let ops: Vec<_> = layout::block(block)
                .fields
                .iter()
                .filter_map(|f| {
                    let shipped = s.shipped(block, index, f.name)?;
                    (s.get(block, index, f.name).ok()? != shipped).then_some(scenario_edit::edit::Op::Set(scenario_edit::SetField {
                        block,
                        index,
                        field: f.name,
                        value: shipped,
                    }))
                })
                .collect();
            if ops.is_empty() {
                return;
            }
            let command = scenario_edit::Command { label: format!("variant reset of {} {index}", block.noun()), ops, merge: None };
            if self.session.apply(command).is_ok() {
                self.forge_step(mark, None);
            }
        } else if let Some(bytes) = self.forge_mode.gone.iter().rev().find(|(w, _)| *w == who).map(|(_, b)| b.clone()) {
            let mut command = scenario_edit::Command::add(block, bytes);
            command.label = format!("variant puts back {}", block.noun());
            if self.session.apply(command).is_ok() {
                self.forge_slots(block).push(who);
                self.forge_step(mark, Some(Shape::Added { block, who }));
            }
        }
    }

    /// Draw the variant's added entry `id` of `doc` (as of its op) in the
    /// scenario.
    fn forge_show_added(&mut self, doc: &ForgeDoc, id: OpId, mark: usize) {
        let Some(thing) = things(doc).into_iter().find(|t| t.target == Endpoint::Added(id)) else { return };
        // An entry is shown once.
        if self.forge_slots(thing.block).contains(&Endpoint::Added(id)) {
            return;
        }
        let Some(s) = self.session.scenario() else { return };
        let mut at = [0.0; 3];
        let mut fields: Vec<(&'static str, scenario_edit::Value)> = Vec::new();
        let brings: Vec<_> = thing.fields.iter().filter_map(|(_, value)| palette_op(s, thing.block, value)).collect();
        for (name, value) in &thing.fields {
            if let (FieldValue::Vec3(v), "position") = (value, name.as_str()) {
                at = v.map(|f| f.get());
                continue;
            }
            match scenario_field(s, thing.block, name, value) {
                Some(Some(field)) => fields.push(field),
                Some(None) => {}
                None => {
                    self.info("This piece is not drawn: the level does not hold that object. It is in the variant");
                    return;
                }
            }
        }
        self.forge_slots(thing.block);
        match self.session.add_entry_bringing(thing.block, at, brings, &fields) {
            Ok(_) => {
                let who = Endpoint::Added(id);
                self.forge_slots(thing.block).push(who);
                self.forge_step(mark, Some(Shape::Added { block: thing.block, who }));
            }
            Err(e) => self.info(format!("Forge mode: an entry is not drawn: {e}")),
        }
    }

    /// The game's refusal sentence for an add to `block`, when it is full.
    fn forge_full(&self, block: BlockKind) -> Option<String> {
        let open = self.forge_variants.open.as_ref()?;
        let budget = forge::budget_of(&open.doc, &self.forge_limits(), block, self.forge_pool())?;
        (budget.left == 0).then(|| budget.full())
    }

    /// The base entries `action` names, with the prints the map's own data
    /// gives them, as the rows `forge.things` would answer: a move, a turn
    /// or a property of a base entry needs one, with no game running.
    pub(super) fn forge_map_prints(&self, action: &ForgeAction) -> Vec<Value> {
        let target = match action {
            ForgeAction::Move { target, .. }
            | ForgeAction::Rotate { target, .. }
            | ForgeAction::Delete { target }
            | ForgeAction::Reset { target }
            | ForgeAction::SetProperty { target, .. } => target,
            _ => return Vec::new(),
        };
        let Some(open) = &self.forge_variants.open else { return Vec::new() };
        let Ok(Endpoint::Base { block, index, .. }) = parse_target(target).map(Endpoint::identity) else {
            return Vec::new();
        };
        if self.session.map_name() != Some(open.map.as_str()) {
            return Vec::new();
        }
        match self.base_print(block, index) {
            Ok(print) => {
                let id = Endpoint::Base { block, index, print: Some(print) };
                vec![json!({ "id": id })]
            }
            Err(_) => Vec::new(),
        }
    }

    /// The print of the open map's entry `index` of `block`, as the map has
    /// it on disk (`forge_build::base_print`).
    #[cfg(feature = "native")]
    pub fn base_print(&self, block: BlockKind, index: u32) -> Result<forge_doc::Print, String> {
        let source = self.session.source().ok_or("no map is open")?;
        let scenario = self.session.scenario().ok_or("no map is open")?;
        let map = source.base().open().map_err(|e| format!("reading the open map: {e}"))?;
        forge_build::base_print(&map, scenario, block, index).map_err(|e| e.to_string())
    }

    /// Level > Forge: the mode on for the open scenario (its variant
    /// document in front), or just the document when the mode is on.
    pub fn open_forge(&mut self) {
        if self.forge_mode_on() {
            return self.open_doc(Doc::Forge);
        }
        if let Err(e) = self.forge_mode_set(true) {
            self.error(format!("Forge: {e}"));
        }
    }

    /// Turn the mode on or off for the open scenario. On makes (or keeps)
    /// the map variant the edits go into; off takes back what the gizmo
    /// showed and leaves the scenario and the variant document as they are.
    pub fn forge_mode_set(&mut self, on: bool) -> Result<(), String> {
        if !on {
            let was_front = self.front_doc() == Some(Doc::Forge);
            if let Some(preview) = self.forge_mode.preview.take() {
                self.session.take_back(*preview).map_err(|why| why.to_string())?;
            }
            self.forge_mode.on = false;
            self.forge_variants.armed = None;
            self.forge_mode.gesture = None;
            self.forge_mode.unshown.clear();
            self.forge_mode.slots.clear();
            self.forge_mode.steps.clear();
            self.forge_mode.undone.clear();
            self.forge_mode.gone.clear();
            self.forge_mode.shown.clear();
            // The status line that said the mode was on goes; the Log keeps
            // both. The tab closes unless the variant has edits to keep.
            self.log.quieten("Forge mode on");
            self.log_only("Forge mode off");
            if !self.doc_dirty(Doc::Forge) {
                self.close_doc(Doc::Forge);
            }
            // The mode's toolbar is the World's: off, the World comes back,
            // also when the variant stays open as a tab.
            self.sync_tabs();
            if was_front && self.tabs.has(Doc::Map) {
                self.focus_doc(Doc::Map);
            }
            return Ok(());
        }
        let map = self.session.map_name().ok_or("Open a level to use Forge mode")?.to_owned();
        // The page reads the map whole for it, and turns the mode on after.
        #[cfg(not(feature = "native"))]
        if self.forge_sum_first()? {
            return Ok(());
        }
        let sha = variant_doc::base_hash(self)?;
        self.forge_mode_begin(&map, sha)
    }

    /// [`Self::forge_mode_set`] on for the map `map`, whose file hashes to
    /// `sha`.
    pub(crate) fn forge_mode_begin(&mut self, map: &str, sha: Sha256) -> Result<(), String> {
        if self.forge_mode.on {
            return Ok(());
        }
        if self.blockout.on {
            return Err("Turn Block-out off before Forge mode".into());
        }
        match &self.forge_variants.open {
            Some(open) if open.map == map => {}
            Some(open) if open.dirty() => {
                return Err(format!(
                    "{} has unsaved edits: save it, or undo them, before Forge mode opens another variant",
                    open.doc.title
                ));
            }
            _ => {
                let title = variant_doc::title("Forge", map);
                let doc = variant_doc::compose(map, sha, &title, "Made in ick's Forge mode.", &Default::default())?;
                let file = super::edit_target::slug_of(&title);
                self.forge_variants.open = Some(Open::new(&file, Origin::Store, doc));
            }
        }
        self.forge_mode.level_dirty = self.level_edited();
        self.forge_mode.preview = Some(Box::new(self.session.try_out().ok_or("Forge mode needs an editable level open")?));
        self.forge_mode.on = true;
        // The variant is shown over the map as it is: every op that adds,
        // moves, turns or deletes an entry, in the order it was made.
        let ops = self.forge_variants.open.as_ref().map_or(0, |o| o.doc.ops.len());
        for i in 0..ops {
            self.forge_show_op(i);
        }
        self.open_doc(Doc::Forge);
        self.info(format!("Forge mode on: edits go into the variant of {map}"));
        Ok(())
    }

    /// The open variant as a file holds it: past the variant checks, and read
    /// back from these bytes.
    pub(super) fn forge_file(&self) -> Result<String, String> {
        let open = self.forge_variants.open.as_ref().ok_or("no Forge variant is open")?;
        let play = forge_doc::play_form(&open.doc);
        play.check_variant().map_err(|e| e.to_string())?;
        let bytes = play.canonical_json().map_err(|e| e.to_string())?;
        ::workspace::read_map_variant(bytes.as_bytes()).map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    /// Write the open variant to `path` as a variant file. The document
    /// must pass the variant checks and read back from the bytes written.
    #[cfg(feature = "native")]
    pub fn forge_export(&mut self, path: &Path) -> Result<PathBuf, String> {
        let bytes = self.forge_file()?;
        let mut path = path.to_path_buf();
        if path.extension().is_none() {
            path.set_extension(store::VARIANT_EXT);
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.info(format!("exported {}", path.display()));
        Ok(path)
    }

    /// The mode as the API states it, short: whether it is on, the open
    /// variant's name and how many things it holds.
    pub fn forge_mode_json(&self) -> Value {
        let open = self.forge_variants.open.as_ref();
        json!({
            "on": self.forge_mode.on,
            "variant": open.map(|o| o.doc.title.clone()),
            "things": open.map_or(0, |o| things(&o.doc).len()),
        })
    }

    /// The limits as `forge.budget` states them: the variant's counts, each
    /// limited block's room, the object pool and what the mode does not offer.
    pub fn forge_budget_json(&self) -> Value {
        let open = self.forge_variants.open.as_ref();
        json!({
            "on": self.forge_mode.on,
            "map": open.map(|o| o.map.clone()),
            "asset": open.map(|o| o.asset()),
            "dirty": open.is_some_and(|o| o.dirty()),
            "budget": open.map(|o| budget(&o.doc).json()),
            "pool": match self.forge_variants.live.pool.filter(|_| self.forge_game()) {
                Some((used, limit)) => json!({ "known": true, "used": used, "limit": limit }),
                None => json!({ "known": false }),
            },
            "blocks": self.forge_blocks().iter().map(|(block, b)| json!({
                "block": block.name(), "left": b.left, "limit": b.limit,
                "binds": match b.binds {
                    forge::Binds::Session => "pool".to_owned(),
                    forge::Binds::Block(k) => k.name().to_owned(),
                },
            })).collect::<Vec<_>>(),
            "hidden": HIDDEN.iter().map(|(area, why)| json!({"area": area, "reason": why})).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::forge_variants::ForgeAction;
    use crate::app::shell_tests::{self, Temp};
    use forge_doc::TagKey;

    fn on(t: &Temp) -> App {
        let mut app = shell_tests::app(&t.0);
        app.set_data_root(t.0.join("data"));
        app.forge_mode_begin("fixture", Sha256::of(b"an invented map")).unwrap();
        app
    }

    fn crate_at(at: [f32; 3]) -> Action {
        Action::Forge(ForgeAction::Place {
            block: BlockKind::Weapons,
            item: TagKey { group: "weap".into(), path: "objects\\invented\\crate".into() },
            at,
        })
    }

    #[test]
    fn selection_survives_a_shift_in_the_display_slots() {
        let t = Temp::new("forge-mode-select");
        let mut app = on(&t);
        let block = BlockKind::Weapons;
        let target = Endpoint::Added(OpId(42));
        *app.forge_slots(block) = vec![Endpoint::base(block, 3), target];
        assert_eq!(app.forge_target_at(block, 1), Some(target));
        app.forge_slots(block).remove(0);
        assert_eq!(app.forge_target_at(block, 0), Some(target));
        assert_eq!(app.forge_session_index(target), Some((block, 0)));
        assert_eq!(app.forge_target_at(block, 1), None);
    }

    #[test]
    fn the_mode_refuses_a_non_variant_edit() {
        let t = Temp::new("forge-mode-refuse");
        let mut app = on(&t);
        for action in [
            Action::Delete,
            Action::Duplicate,
            Action::BuildGround,
            Action::GestureScale(2.0),
            Action::SaveMapAs(t.0.join("x.map")),
            Action::ExportMap(t.0.join("x.map")),
        ] {
            let e = app.perform(action.clone(), true).unwrap_err();
            assert!(e.to_string().starts_with("Forge mode: "), "{action:?}: {e}");
        }
        assert!(!app.session.is_dirty() && !app.session.can_undo());
        assert!(refusal(&crate_at([0.0; 3])).is_none());
        assert!(refusal(&Action::Forge(ForgeAction::Save)).is_none());
        // Every refusal is one line.
        assert!(HIDDEN.iter().all(|(_, why)| !why.contains('\n') && !why.ends_with('.')));
    }

    #[test]
    fn an_edit_lands_in_the_variant_and_not_the_scenario() {
        let t = Temp::new("forge-mode-lands");
        let mut app = on(&t);
        app.perform(crate_at([1.0, 2.0, 3.0]), true).unwrap();
        app.perform(
            Action::Forge(ForgeAction::Rotate { target: "added:1".into(), ypr: [0.5, 0.0, 0.0] }),
            true,
        )
        .unwrap();
        let open = app.forge_variants.open.as_ref().unwrap();
        assert_eq!(open.doc.ops.len(), 2);
        assert!(!app.session.is_dirty() && !app.session.can_undo(), "the scenario is as it was");
        assert_eq!(budget(&open.doc).adds, 1);
        // Undo acts on the variant.
        app.perform(Action::Undo, true).unwrap();
        assert_eq!(app.forge_variants.open.as_ref().unwrap().doc.ops.len(), 1);
        // Off, the scenario is untouched and the variant stays open.
        app.forge_mode_set(false).unwrap();
        assert!(!app.forge_mode_on() && app.forge_variants.open.is_some());
        assert!(!app.session.is_dirty());
    }

    #[test]
    fn turning_the_mode_off_returns_to_the_world() {
        let t = Temp::new("forge-mode-world");
        let mut app = on(&t);
        // An edit keeps the variant open as a tab when the mode ends.
        app.perform(crate_at([1.0, 2.0, 3.0]), true).unwrap();
        app.forge_mode_set(false).unwrap();
        assert_ne!(app.front_doc(), Some(Doc::Forge));
        assert_eq!(app.tool, crate::ToolKind::Scenario);
    }

    /// The level closed from under the mode takes the mode with it: left
    /// on, no level could be opened again. The edits stay in their tab.
    #[test]
    fn closing_the_level_ends_the_mode_and_keeps_the_variant() {
        let t = Temp::new("forge-mode-close-level");
        let mut app = on(&t);
        app.perform(crate_at([1.0, 2.0, 3.0]), true).unwrap();
        assert!(!app.tool_dirty(crate::ToolKind::Scenario), "the level holds nothing of the variant");
        app.close_tool(crate::ToolKind::Scenario);
        app.sync_tabs();
        assert!(!app.forge_mode_on() && !app.session.is_open());
        assert!(app.doc_dirty(Doc::Forge) && app.tabs.has(Doc::Forge));
    }

    #[test]
    fn export_round_trips_through_the_validator() {
        let t = Temp::new("forge-mode-export");
        let mut app = on(&t);
        app.perform(crate_at([1.0, 2.0, 3.0]), true).unwrap();
        let path = app.forge_export(&t.0.join("out/castle")).unwrap();
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some(store::VARIANT_EXT));
        let read = ::workspace::read_map_variant(&std::fs::read(&path).unwrap()).unwrap();
        forge_doc::validate(&read, &Limits::default()).unwrap();
        assert_eq!(read.base.map, "fixture");
        assert_eq!(things(&read).len(), 1);
        read.check_variant().unwrap();
    }

    #[test]
    fn the_pool_is_the_games_free_slots_and_unknown_with_no_game() {
        // The game has 40 slots free with the variant's 3 objects in it: the
        // session would have held 43 and has 40 left.
        assert_eq!(pool_slots(2008, 2048, 3), (43, 3));
        assert_eq!(pool_slots(2048, 2048, 0), (0, 0));
        let t = Temp::new("forge-mode-pool");
        let mut app = on(&t);
        app.forge_variants.live.pool = Some((2008, 2048));
        assert_eq!(app.forge_pool(), None, "no game in Forge is paired");
        assert_eq!(app.forge_budget_json()["pool"]["known"], false);
    }
}
