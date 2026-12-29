//! The scenario tool's edits of the level that need nothing but the level:
//! what a click selects, a drag's steps, volumes and areas, delete and
//! duplicate a multi-selection, place a new entry where the cursor met the
//! level, frame the selection. The browser build runs the same ones
//! (docs/apps/studio-web/viewport-desk.md, "The shell"); what a build keeps
//! round a selection is its `App::picking`.
use map::TagId;
use scenario_edit::marker_view::game_markers::Area;
use scenario_edit::nav_view::NavPick;
use scenario_edit::volumes::{Frame, VolumeKind};
use scenario_edit::{BlockKind, Command, LabelKind, Role, Session, Value, layout};

use super::{App, tag_api};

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
                "{} has no field {field:?} (fields: {})",
                kind.noun(),
                names.join(", ")
            )
        })
}

/// The tag whose placements the level's picture outlines
/// ([`App::outline_uses`]), and the level and the revision of its
/// placements they were found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Outlined {
    pub(crate) tag: TagId,
    world: u64,
    placements: u64,
}

impl App {
    /// Outline every placement in the level that `tag` is in, straight or
    /// through another tag. They stay through picks and edits, until
    /// [`Self::stop_outlines`]. How many there are.
    pub(crate) fn outline_uses(&mut self, tag: TagId) -> usize {
        self.sync_tags();
        let found = tag_api::uses(&self.tags, self.session.scenario(), tag).placements;
        self.set_highlighted_uses(found.iter().map(|p| (p.kind, p.index)).collect());
        self.outlined = Some(Outlined { tag, world: self.session.world_rev(), placements: self.session.placement_rev() });
        self.highlighted.len()
    }

    /// Outline nothing any more. Whether something was.
    pub(crate) fn stop_outlines(&mut self) -> bool {
        let any = !self.highlighted.is_empty();
        self.set_highlighted_uses(Vec::new());
        any
    }

    /// Find the outlined tag's placements again after an edit, and let go of
    /// them when the level is another. Called before the World draws.
    pub(crate) fn follow_outlines(&mut self) {
        let Some(was) = self.outlined else { return };
        if was.world != self.session.world_rev() {
            self.stop_outlines();
        } else if was.placements != self.session.placement_rev() {
            self.outline_uses(was.tag);
        }
    }

    /// What the picture outlines, for the status bar.
    pub(crate) fn outlined_words(&self) -> Option<String> {
        let n = match self.highlighted.len() {
            0 => return None,
            1 => "1 placement".to_owned(),
            n => format!("{n} placements"),
        };
        Some(match self.outlined {
            Some(o) => format!("{n} of {} outlined", tag_api::display_name(&self.tags, o.tag)),
            None => format!("{n} outlined"),
        })
    }

    /// Select one entry, or nothing. A click on open sky selects nothing
    /// and keeps its pick. A tag's outlines stay, to go from one to the next.
    pub(super) fn pick_entry(&mut self, entry: Option<(BlockKind, usize)>) {
        self.picking(entry.is_some(), |s| {
            s.select(entry);
            Ok(())
        });
        if self.outlined.is_none() {
            self.set_highlighted_uses(Vec::new());
        }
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

    /// Several of them, the last one picked first.
    pub(super) fn pick_structures(&mut self, ids: &[u32]) {
        self.picking(!ids.is_empty(), |s| {
            s.select_stoods(ids);
            Ok(())
        });
    }

    /// One of them beside those that are selected, or no longer.
    pub(super) fn toggle_structure(&mut self, id: u32) {
        self.picking(true, |s| {
            s.toggle_stood(id);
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
            // The level's document keeps what a flag marks. A map file has
            // no place for it.
            #[cfg(feature = "native")]
            let in_package = matches!(self.save_target(), super::SaveTarget::EditTarget(_));
            #[cfg(not(feature = "native"))]
            let in_package = true;
            let kept = if in_package { "" } else { ". The map's file keeps the flag and not what it marks" };
            self.info(format!(
                "placed {} on netgame flag {n} at {:.2}, {:.2}, {:.2}{kept}",
                kind.text(),
                at[0],
                at[1],
                at[2]
            ));
        }
    }

    /// Delete what is selected: the placements, else the trigger volume.
    pub(super) fn delete_picked(&mut self) {
        if self.session.selected_stood().is_some() {
            return self.run_stand(super::standing::StandAction::RemovePicked);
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
        if self.session.selected_stood().is_some() {
            return self.run_stand(super::standing::StandAction::DuplicatePicked);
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
            self.info(format!("deleted {} {i}", kind.noun()));
        }
    }

    pub(super) fn duplicate_entry(&mut self, kind: BlockKind, i: usize) {
        let r = self.session.add_entry(kind, Some(i));
        if let Some(n) = self.ok_or_log(r) {
            self.info(format!("duplicated {} {i} as {n}", kind.noun()));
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

    /// Why a new one of `kind` can't go down with no object chosen for it: the
    /// entry would be of nothing, which nobody sees and no press finds.
    pub(crate) fn blank_refusal(&self, kind: BlockKind) -> Option<&'static str> {
        let block = self.session.scenario()?.block(kind);
        let blank = kind == BlockKind::NetgameEquipment
            || (block.def.role(Role::PaletteIndex).is_some() && block.palette.is_empty());
        blank.then_some("Choose what goes down first: pick it in the Library or in Place")
    }

    /// Add a placement at `at` (snapped by the viewport when snapping is on).
    pub(super) fn place_at(&mut self, kind: BlockKind, like: Option<usize>, at: [f32; 3]) {
        if like.is_none()
            && let Some(why) = self.blank_refusal(kind)
        {
            self.error(why);
            return;
        }
        let r = self.session.add_entry_at(kind, like, at);
        if let Some(n) = self.ok_or_log(r) {
            self.info(format!(
                "placed {} {n} at {:.2}, {:.2}, {:.2}",
                kind.noun(), at[0], at[1], at[2]
            ));
        }
    }

    /// Bring the camera round to what is selected, framed to its size (the
    /// viewport glides there).
    pub(super) fn frame_selection(&mut self) {
        if self.mist_frame() {
            return;
        }
        if let Some(target) = self.desk().encounter_in_hand() {
            return self.run_encounter(super::EncounterAction::Frame(target));
        }
        if let Some(pick) = self.desk().creature_in_hand() {
            return self.run_creature(super::CreatureAction::Frame(pick));
        }
        match self.session.selection_sphere() {
            Some((center, radius)) => {
                // A lamp hangs by a wall or a ceiling.
                let light = self.session.selected().is_some_and(|(block, _)| block == BlockKind::LightFixtures);
                let to = if light {
                    self.framed_clear(center, radius)
                } else {
                    crate::camera::frame_sphere(self.session.camera(), center, radius)
                };
                *self.session.camera_mut() = to;
            }
            None => self.session.focus_selected(),
        }
    }

    /// Bring the camera to a place that was typed, looking the way it looks.
    pub(crate) fn go_to_place(&mut self, at: [f32; 3]) {
        const RADIUS: f32 = 3.0;
        *self.session.camera_mut() = crate::camera::frame_sphere(self.session.camera(), at, RADIUS);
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

#[cfg(all(test, feature = "native"))]
mod tests {
    use scenario_edit::BlockKind;

    use crate::app::shell_tests::{Temp, level_app};
    use crate::app::{Action, tag_tests::weap_id};

    #[test]
    fn a_tags_outlines_follow_edits_and_stay_until_they_are_stopped() {
        let t = Temp::new("outline-uses");
        let mut app = level_app(&t.0);
        assert_eq!(app.outline_uses(weap_id()), 2);
        assert_eq!(app.outlined_words().as_deref(), Some("2 placements of blaster outlined"));

        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        assert_eq!(app.highlighted.len(), 2, "a pick goes from one to the next");
        app.dispatch(Action::Delete);
        app.follow_outlines();
        assert_eq!(app.outlined_words().as_deref(), Some("1 placement of blaster outlined"));

        // Escape lets go of a pick first, then of the outlines.
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        app.dispatch(Action::StepOut);
        assert_eq!((app.session.selected(), app.highlighted.len()), (None, 1));
        app.dispatch(Action::StepOut);
        assert!(app.highlighted.is_empty() && app.outlined.is_none());
        assert_eq!(app.outlined_words(), None);
    }

    #[test]
    fn a_highlight_of_no_tag_goes_with_the_next_pick() {
        let t = Temp::new("outline-highlight");
        let mut app = level_app(&t.0);
        app.set_highlighted_uses(vec![(BlockKind::Weapons, 1)]);
        assert_eq!(app.outlined_words().as_deref(), Some("1 placement outlined"));
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        assert!(app.highlighted.is_empty());
    }
}
