//! The scenario tool's edits of the level that need nothing but the level:
//! what a click selects, a drag's steps, volumes and areas, delete and
//! duplicate a multi-selection, place a new entry where the cursor met the
//! level, frame the selection. The browser build runs the same ones
//! (docs/apps/studio-web/viewport-desk.md, "The shell"); what a build keeps
//! round a selection is its `App::picking`.
use scenario_edit::marker_view::game_markers::Area;
use scenario_edit::nav_view::NavPick;
use scenario_edit::volumes::{Frame, VolumeKind};
use scenario_edit::{BlockKind, Command, LabelKind, Session, Value, layout};

use super::App;

/// An edit's refusal as the status line says it: a refusal that names
/// itself is the sentence alone.
pub(super) fn refusal_text(e: &scenario_edit::Error) -> String {
    match e {
        scenario_edit::Error::Declined(why) => why.clone(),
        other => other.to_string(),
    }
}

/// The `&'static` name of a block's field (commands keep field names
/// static), or why there is none.
pub fn field_name(kind: BlockKind, field: &str) -> Result<&'static str, String> {
    layout::block(kind)
        .fields
        .iter()
        .find(|f| f.name == field)
        .map(|f| f.name)
        .ok_or_else(|| {
            let names: Vec<_> = layout::block(kind).fields.iter().map(|f| f.name).collect();
            format!(
                "{kind:?} has no field {field:?} (fields: {})",
                names.join(", ")
            )
        })
}

impl App {
    /// Select one entry, or nothing. A click on open sky selects nothing
    /// and keeps its pick.
    pub(super) fn pick_entry(&mut self, entry: Option<(BlockKind, usize)>) {
        self.picking(entry.is_some(), |s| {
            s.select(entry);
            Ok(())
        });
        self.set_highlighted_uses(Vec::new());
    }

    pub(super) fn toggle_entry(&mut self, entry: (BlockKind, usize)) {
        self.picking(true, |s| {
            s.toggle_select(entry);
            Ok(())
        });
    }

    pub(super) fn pick_volume(&mut self, index: Option<usize>) {
        let count = self.session.volumes().map_or(0, |v| v.triggers.len());
        if let Some(i) = index.filter(|&i| i >= count) {
            return self.error(format!("no trigger volume {i} (the map has {count})"));
        }
        self.picking(index.is_some(), |s| {
            s.select_volume(index);
            Ok(())
        });
    }

    pub(super) fn pick_surface(&mut self, index: Option<usize>) {
        let count = self.session.collision().map_or(0, |c| c.surfaces.len());
        if let Some(i) = index.filter(|&i| i >= count) {
            return self.error(format!("no collision surface {i} (the map has {count})"));
        }
        self.picking(index.is_some(), |s| {
            s.select_surface(index);
            Ok(())
        });
    }

    pub(super) fn pick_nav(&mut self, pick: Option<NavPick>) {
        if let Some(p) = pick.filter(|&p| !self.session.has_nav(p)) {
            return self.error(format!("no {} {} on this scenario", p.kind(), p.index()));
        }
        self.picking(pick.is_some(), |s| {
            s.select_nav(pick);
            Ok(())
        });
    }

    /// A ready-made structure that stands in the map, by its number.
    pub(super) fn pick_structure(&mut self, id: Option<u32>) {
        self.picking(id.is_some(), |s| {
            s.select_stood(id);
            Ok(())
        });
    }

    /// One frame of a drag, or an error line.
    pub(super) fn gesture<T>(&mut self, step: impl FnOnce(&mut Session) -> scenario_edit::Result<T>) {
        let r = step(&mut self.session);
        self.ok_or_log(r);
    }

    /// Add a trigger volume over `frame`, or where the camera looks;
    /// `kill` makes it one that kills.
    pub(super) fn add_volume(&mut self, frame: Option<Frame>, kill: bool) {
        let made = self.picking(false, |s| if kill { s.make_kill_volume(frame) } else { s.add_volume(frame) });
        if let Some(i) = made {
            let what = if kill { "kill volume" } else { "trigger volume" };
            self.info(format!("added {what} {i}"));
        }
    }

    /// Set a netgame flag's area: a refusal's sentence goes to the status
    /// line and the document stays as it was.
    pub(super) fn set_area(&mut self, index: usize, area: Option<Area>, merge: Option<u64>) {
        if let Err(e) = self.session.set_area(index, area, merge) {
            self.error(refusal_text(&e));
        }
    }

    /// Place a ground label at `at`, facing `facing`.
    pub(super) fn place_label_at(&mut self, kind: LabelKind, at: [f32; 3], facing: f32, team: u8, phase: u16) {
        let r = self.session.add_label_at(kind, at, facing, team, phase);
        if let Some(n) = self.ok_or_log(r) {
            self.info(format!(
                "placed {} on netgame flag {n} at {:.2}, {:.2}, {:.2}",
                kind.text(),
                at[0],
                at[1],
                at[2]
            ));
        }
    }

    /// Delete what is selected: the placements, else the trigger volume.
    pub(super) fn delete_picked(&mut self) {
        #[cfg(feature = "native")]
        if let Some(id) = self.session.selected_stood().map(|s| s.id) {
            return self.run_stand(super::standing::StandAction::Remove(id));
        }
        if self.session.selection().len() > 1 {
            return self.delete_selection();
        }
        match (self.session.selected(), self.session.selected_volume()) {
            (Some((kind, i)), _) => self.delete_entry(kind, i),
            (None, Some(i)) => self.remove_volume(VolumeKind::Trigger, i),
            (None, None) => self.error("select a placement to delete"),
        }
    }

    /// Copy what is selected in place.
    pub(super) fn duplicate_picked(&mut self) {
        #[cfg(feature = "native")]
        if let Some(id) = self.session.selected_stood().map(|s| s.id) {
            return self.run_stand(super::standing::StandAction::Duplicate(id));
        }
        if self.session.selection().len() > 1 {
            return self.duplicate_selection();
        }
        match self.session.selected() {
            Some((kind, i)) => self.duplicate_entry(kind, i),
            None => self.error("select a placement to duplicate"),
        }
    }

    pub(super) fn delete_entry(&mut self, kind: BlockKind, i: usize) {
        let r = self.session.remove_entry(kind, i);
        if self.ok_or_log(r).is_some() {
            self.info(format!("deleted {kind:?} {i}"));
        }
    }

    pub(super) fn duplicate_entry(&mut self, kind: BlockKind, i: usize) {
        let r = self.session.add_entry(kind, Some(i));
        if let Some(n) = self.ok_or_log(r) {
            self.info(format!("duplicated {kind:?} {i} as {n}"));
        }
    }

    pub(super) fn remove_volume(&mut self, kind: VolumeKind, i: usize) {
        let r = self.session.remove_volume(kind, i);
        if self.ok_or_log(r).is_some() {
            self.info(format!("removed {} {i}", kind.noun()));
        }
    }

    /// Delete every selected placement as one undo step.
    pub(super) fn delete_selection(&mut self) {
        let r = self.session.remove_selection();
        if let Some(n) = self.ok_or_log(r) {
            self.info(format!("deleted {n} placements"));
        }
    }

    /// Copy every selected placement in place as one undo step; the copies
    /// are selected.
    pub(super) fn duplicate_selection(&mut self) {
        let r = self.session.duplicate_selection();
        if let Some(copies) = self.ok_or_log(r) {
            self.info(format!("duplicated {} placements", copies.len()));
        }
    }

    /// Add a placement at `at` (snapped by the viewport when snapping is on).
    pub(super) fn place_at(&mut self, kind: BlockKind, like: Option<usize>, at: [f32; 3]) {
        let r = self.session.add_entry_at(kind, like, at);
        if let Some(n) = self.ok_or_log(r) {
            self.info(format!(
                "placed {kind:?} {n} at {:.2}, {:.2}, {:.2}",
                at[0], at[1], at[2]
            ));
        }
    }

    /// Bring the camera round to what is selected, framed to its size (the
    /// viewport glides there).
    pub(super) fn frame_selection(&mut self) {
        #[cfg(feature = "native")]
        if self.mist_frame() {
            return;
        }
        #[cfg(feature = "native")]
        if let Some(target) = self.desk().encounter_in_hand() {
            return self.run_encounter(super::EncounterAction::Frame(target));
        }
        #[cfg(feature = "native")]
        if let Some(pick) = self.desk().creature_in_hand() {
            return self.run_creature(super::CreatureAction::Frame(pick));
        }
        match self.session.selection_sphere() {
            Some((center, radius)) => {
                let to = crate::camera::frame_sphere(self.session.camera(), center, radius);
                *self.session.camera_mut() = to;
            }
            None => self.session.focus_selected(),
        }
    }

    /// [`Action::SetField`].
    pub(super) fn set_field(
        &mut self,
        block: BlockKind,
        index: usize,
        field: &str,
        value: Value,
        merge: Option<u64>,
    ) {
        let field = match field_name(block, field) {
            Ok(f) => f,
            Err(e) => return self.error(e),
        };
        let mut command = Command::set(block, index, field, value);
        if let Some(key) = merge {
            command = command.merging(key);
        }
        if let Err(e) = self.session.apply(command) {
            self.error(e.to_string());
        }
    }

    /// [`Action::ConvertHill`].
    pub(super) fn convert_hill(&mut self, index: usize) {
        match self.session.convert_hill(index) {
            Ok(_) => self.info("converted the hill to one flag with an area"),
            Err(e) => self.error(refusal_text(&e)),
        }
    }

    /// [`Action::SnapToGround`].
    pub(super) fn snap_to_ground(&mut self, align: Option<bool>) {
        let align = align.unwrap_or(self.tool_options.ground_align);
        match self.session.snap_to_ground(align) {
            Ok(moved) => self.info(format!(
                "snapped {} placement{} to the ground",
                moved.len(),
                if moved.len() == 1 { "" } else { "s" }
            )),
            Err(e) => self.error(refusal_text(&e)),
        }
    }

    /// [`Action::FacePoint`]: the camera's eye when no point is given.
    pub(super) fn face_point(&mut self, point: Option<[f32; 3]>) {
        let point = point.unwrap_or_else(|| self.session.camera().eye());
        match self.session.face_point(point) {
            Ok(n) => self.info(format!("turned {n} placement{} to face the point", if n == 1 { "" } else { "s" })),
            Err(e) => self.error(refusal_text(&e)),
        }
    }

    /// Look at the camera's own focus point from `axis` (`camera::axis_pose`).
    pub fn look_from(&mut self, axis: &str) {
        if let Some((yaw, pitch)) = crate::camera::axis_pose(axis) {
            let camera = self.session.camera_mut();
            (camera.yaw, camera.pitch) = (yaw, pitch);
        }
    }
}
