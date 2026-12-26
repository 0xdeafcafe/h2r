//! The [`App`] as the viewport's stage
//! (docs/apps/studio-web/viewport-desk.md, "Calls each build answers itself").

use std::sync::Arc;

use agent_proto_render::{PickRecord, WorldPick};
use scenario_edit::MapSource;
use scenario_edit::geometry::{Camera, Ray};
use timeline::host_clock::Instant;

use super::App;
use super::tag_browse::AnyMap;
use super::world_pick::{Picked, Source};
use crate::play::presence::CameraMode;
use crate::play::presence::gizmo::GizmoMark;
use crate::play::presence::placements::Placed;
use crate::play::select::{self, Hit};
use crate::viewport::StageAction;
use crate::viewport::mirror::Scene;
use crate::viewport::stage::{Live, LiveScene, MapFiles};

impl MapFiles for App {
    fn shown_name(&self) -> Option<&str> {
        self.shown_map_name()
    }

    fn open_shown(&self) -> Result<AnyMap, String> {
        self.open_shown_map()
    }

    fn shown_raw(&self) -> Result<assets::ResourceFiles, String> {
        self.shown_raw_files()
    }

    fn map(&self, name: &str) -> Option<(String, MapSource)> {
        let source = self.source()?;
        let name = source.map_names().into_iter().find(|n| n.eq_ignore_ascii_case(name))?;
        let (path, region) = source.location(&name).ok()?;
        Some((name, MapSource::region(path, region)))
    }
}

/// Only placements whose block still has the game's index layout can link.
fn linked_kinds(app: &App) -> u32 {
    scenario_edit::layout::BLOCKS
        .iter()
        .filter_map(|def| {
            let kind = u32::try_from(def.object_type?).ok()?;
            app.pairing.placement_matches(&app.session, def.kind).then_some(1 << kind)
        })
        .fold(0, |a, b| a | b)
}

impl Live for App {
    fn scene(&self) -> Option<LiveScene<'_>> {
        let pairing = &self.pairing;
        let sample = pairing.shown.as_ref().filter(|_| select::matching(self))?;
        Some(LiveScene {
            sample,
            selected: select::selected_object(self),
            linked_kinds: linked_kinds(self),
            // They show in every camera mode but Game camera.
            frustums: pairing.camera.mode != CameraMode::Game,
            revision: pairing.display.segment().map(|_| pairing.display.revision()),
            path: &pairing.path.points,
            bounds: &pairing.selection.bounds,
        })
    }

    fn pick(&self, ray: &Ray) -> Option<Hit> {
        select::viewport_pick(self, ray)
    }

    fn pick_action(&self, hit: Hit, extend: bool) -> StageAction {
        select::apply(self, hit, extend)
    }

    fn camera_mode(&self) -> CameraMode {
        self.pairing.camera.mode
    }

    fn in_flight(&self) -> bool {
        self.pairing.flight.is_some()
    }

    fn leave_flight(&mut self) -> Option<Camera> {
        self.pairing.flight.take().map(|flight| flight.leave())
    }

    fn point_ray(&mut self, at: Option<(Ray, u64)>) {
        self.pairing.camera.cursor = at;
    }

    fn show_marks(&mut self, marks: &Arc<Placed>) {
        self.pairing.placements.show(marks, Instant::now());
    }

    fn show_gizmo(&mut self, mark: GizmoMark) {
        self.pairing.gizmo.show(mark, Instant::now());
    }

    fn seen_at(&self, uv: [f32; 2]) -> Option<&PickRecord> {
        self.pairing.world_pick.seen_at(uv)
    }

    fn answer_at(&self, uv: [f32; 2]) -> Option<&WorldPick> {
        self.pairing.world_pick.hover_at(uv)
    }

    fn hover(&mut self, uv: Option<[f32; 2]>) {
        self.pairing.world_pick.point(uv);
    }

    fn hovering(&self) -> bool {
        self.pairing.world_pick.pointer.is_some()
    }

    fn click_at(&mut self, uv: [f32; 2]) {
        self.pairing.world_pick.click = Some(uv);
    }

    fn source_of(&mut self, record: &PickRecord) -> Source {
        self.hover_source(record)
    }

    fn picked(&self) -> Option<&Picked> {
        self.world_picked()
    }

    fn pick_record(&mut self, record: PickRecord, under: Vec<PickRecord>) {
        self.select_world_pick(record, under);
    }

    fn drop_pick(&mut self) {
        self.drop_world_pick();
    }
}

impl Scene {
    /// The paired game's scene as the Live layer shows it.
    pub(crate) fn shown(app: &App) -> Self {
        Live::scene(app).map_or_else(Self::default, |live| Self::of(&app.desk(), &live))
    }
}
